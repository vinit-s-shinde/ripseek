//! Opt-in physical line counts. The index stores totals for AST files only,
//! so a live scan supplies blank counts and includes files without an AST.

use crate::cli::IndexArgs;
use crate::search::walker::{build_walker, run_walk};
use crate::Cli;
use ignore::{WalkBuilder, WalkState};
use memchr::{memchr, memchr_iter};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default, Deserialize, Serialize)]
struct Counts {
    files: u64,
    code: u64,
    blank: u64,
    total: u64,
}

impl Counts {
    fn add(&mut self, other: &Self) {
        self.files += other.files;
        self.code += other.code;
        self.blank += other.blank;
        self.total += other.total;
    }
}

type Groups = BTreeMap<String, Counts>;

const SNAPSHOT_FILE: &str = "loc-v1.json";

fn read_snapshot(path: &Path) -> Result<Groups, String> {
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    let groups: Groups = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    let mut totals = Counts::default();
    for counts in groups.values() {
        if counts.files == 0 || counts.code.checked_add(counts.blank) != Some(counts.total) {
            return Err("invalid LOC counts".into());
        }
        totals.files = totals
            .files
            .checked_add(counts.files)
            .ok_or("file count overflow")?;
        totals.total = totals
            .total
            .checked_add(counts.total)
            .ok_or("line count overflow")?;
    }
    Ok(groups)
}

struct Worker<'a> {
    buffer: Vec<u8>,
    groups: Groups,
    merged: &'a Mutex<Groups>,
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        if !self.groups.is_empty() {
            let mut merged = self.merged.lock().unwrap();
            for (extension, counts) in std::mem::take(&mut self.groups) {
                merged.entry(extension).or_default().add(&counts);
            }
        }
    }
}

#[derive(Default)]
struct Filters<'a> {
    extension: Option<&'a str>,
    types: Option<Vec<&'static str>>,
    max_size: Option<u64>,
}

pub(crate) fn run_search(cli: &Cli) -> Result<i32, String> {
    for path in &cli.paths {
        if !path.exists() {
            return Err(format!("path does not exist: {}", path.display()));
        }
    }
    let walker = build_walker(
        &cli.paths,
        &cli.globs,
        cli.hidden,
        cli.no_ignore,
        cli.follow,
    )?;
    let threads = if cli.sort {
        1
    } else {
        cli.threads.unwrap_or_else(default_threads)
    };
    let filters = Filters {
        extension: cli.ext.as_deref().map(|ext| ext.trim_start_matches('.')),
        types: crate::resolve_types(&cli.types)?,
        max_size: cli.max_filesize,
    };
    render(collect(walker, threads, &filters), cli.json)
}

pub(crate) fn run_index(args: &IndexArgs) -> Result<i32, String> {
    let mut out = BufWriter::new(io::stdout().lock());
    let warning = run_index_at(
        &args.path,
        args.loc_cached,
        args.loc_refresh,
        args.json,
        &mut out,
    )?;
    flush(&mut out)?;
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    Ok(0)
}

pub(crate) fn snapshot_path(root: &Path) -> PathBuf {
    root.join(crate::index::STATE_DIR).join(SNAPSHOT_FILE)
}

pub(crate) fn run_index_at(
    root: &Path,
    cached: bool,
    refresh: bool,
    json: bool,
    out: &mut impl Write,
) -> Result<Option<String>, String> {
    let path = snapshot_path(root);
    let mut warning = None;
    if cached {
        match read_snapshot(&path) {
            Ok(groups) => {
                render_to(out, &groups, json)?;
                return Ok(None);
            }
            Err(err) => {
                warning = Some(format!(
                    "LOC snapshot unavailable ({err}); scanning live files"
                ))
            }
        }
    }

    let walker = build_walker(&[root.to_path_buf()], &[], false, false, false)?;
    let groups = collect(walker, default_threads(), &Filters::default());
    // A cached read that misses its snapshot has already paid for the live scan.
    // Persist that result so the next cached invocation can use it.
    if refresh || (cached && warning.is_some() && !path.exists()) {
        let state_dir = root.join(crate::index::STATE_DIR);
        let bytes = serde_json::to_vec(&groups)
            .map_err(|err| format!("failed to serialize LOC snapshot: {err}"))?;
        fs::create_dir_all(&state_dir)
            .map_err(|err| format!("failed to create {}: {err}", state_dir.display()))?;
        crate::tools::memory::write_atomic(&path, &bytes)?;
    }
    render_to(out, &groups, json)?;
    Ok(warning)
}

fn default_threads() -> usize {
    crate::default_threads().min(8)
}

fn collect(mut walker: WalkBuilder, threads: usize, filters: &Filters<'_>) -> Groups {
    walker.filter_entry(|entry| {
        !entry.file_type().is_some_and(|kind| kind.is_dir())
            || (entry.file_name() != ".git" && entry.file_name() != crate::index::STATE_DIR)
    });
    let merged = Mutex::new(Groups::new());
    run_walk(
        walker,
        threads == 1,
        threads,
        || Worker {
            buffer: vec![0; 64 * 1024],
            groups: Groups::new(),
            merged: &merged,
        },
        |entry, worker| {
            let Ok(entry) = entry else {
                return WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                return WalkState::Continue;
            }
            let extension = entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("");
            if filters
                .extension
                .is_some_and(|ext| !extension.eq_ignore_ascii_case(ext))
                || filters.types.as_ref().is_some_and(|types| {
                    !types.iter().any(|ext| extension.eq_ignore_ascii_case(ext))
                })
                || filters
                    .max_size
                    .is_some_and(|limit| !entry.metadata().is_ok_and(|meta| meta.len() <= limit))
            {
                return WalkState::Continue;
            }
            if let Ok(Some(counts)) =
                File::open(entry.path()).and_then(|file| count_lines(file, &mut worker.buffer))
            {
                let label = if extension.is_empty() {
                    Cow::Borrowed("(no extension)")
                } else if extension.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    Cow::Owned(extension.to_ascii_lowercase())
                } else {
                    Cow::Borrowed(extension)
                };
                if let Some(group) = worker.groups.get_mut(label.as_ref()) {
                    group.add(&counts);
                } else {
                    worker.groups.insert(label.into_owned(), counts);
                }
            }
            WalkState::Continue
        },
    );
    merged.into_inner().unwrap()
}

fn count_lines(mut input: impl Read, buffer: &mut [u8]) -> io::Result<Option<Counts>> {
    let mut counts = Counts {
        files: 1,
        ..Counts::default()
    };
    let mut has_content = false;
    let mut unfinished = false;
    loop {
        let size = match input.read(buffer) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if size == 0 {
            break;
        }
        let bytes = &buffer[..size];
        if memchr(0, bytes).is_some() {
            return Ok(None);
        }

        let mut start = 0;
        for end in memchr_iter(b'\n', bytes) {
            counts.total += 1;
            counts.code += u64::from(has_content || nonblank(&bytes[start..end]));
            has_content = false;
            start = end + 1;
        }
        unfinished = start < size;
        has_content = has_content || nonblank(&bytes[start..]);
    }
    counts.total += u64::from(unfinished);
    counts.code += u64::from(unfinished && has_content);
    counts.blank = counts.total - counts.code;
    Ok(Some(counts))
}

fn nonblank(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|&byte| !matches!(byte, b' ' | b'\t' | b'\x0b'..=b'\r'))
}

fn render(groups: Groups, json: bool) -> Result<i32, String> {
    let mut out = BufWriter::new(io::stdout().lock());
    render_to(&mut out, &groups, json)?;
    flush(&mut out)?;
    Ok(0)
}

fn flush(out: &mut impl Write) -> Result<(), String> {
    out.flush()
        .map_err(|err| format!("failed to write LOC output: {err}"))
}

fn render_to(out: &mut impl Write, groups: &Groups, json: bool) -> Result<(), String> {
    let mut total = Counts::default();
    for counts in groups.values() {
        total.add(counts);
    }
    write_report(out, json, groups, &total)
        .map_err(|err| format!("failed to write LOC output: {err}"))
}

fn write_report(
    out: &mut impl Write,
    json: bool,
    groups: &Groups,
    total: &Counts,
) -> io::Result<()> {
    if json {
        writeln!(
            out,
            "{}",
            serde_json::json!({"type": "loc", "extensions": groups, "total": total})
        )
    } else {
        let width = groups
            .keys()
            .map(|ext| ext.chars().count())
            .max()
            .unwrap_or(0)
            .max(14);
        writeln!(
            out,
            "{:<width$} {:>8} {:>10} {:>10} {:>10}",
            "Extension", "Files", "Code", "Blank", "Total"
        )?;
        for (extension, counts) in groups
            .iter()
            .map(|(ext, count)| (ext.as_str(), count))
            .chain(std::iter::once(("Total", total)))
        {
            writeln!(
                out,
                "{extension:<width$} {:>8} {:>10} {:>10} {:>10}",
                counts.files, counts.code, counts.blank, counts.total
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{count_lines, run_index_at, snapshot_path};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn cached_miss_seeds_snapshot_for_the_next_read() {
        let root = tempdir().unwrap();
        fs::write(root.path().join("sample.rs"), b"fn main() {}\n\n").unwrap();

        let mut first = Vec::new();
        let warning = run_index_at(root.path(), true, false, true, &mut first).unwrap();
        assert!(warning.is_some());
        assert!(snapshot_path(root.path()).is_file());

        let mut second = Vec::new();
        let warning = run_index_at(root.path(), true, false, true, &mut second).unwrap();
        assert!(warning.is_none());
        assert_eq!(first, second);
    }

    #[test]
    fn counts_empty_blank_crlf_and_unterminated_lines_across_chunks() {
        let cases: &[(&[u8], u64, u64)] = &[
            (b"", 0, 0),
            (b"\n", 0, 1),
            (b"\r\n\t", 0, 2),
            (b"one\r\n \t\r\n\nlast", 2, 2),
            (b"one\nlast\n", 2, 0),
            (b"one\n \x0b\x0c", 1, 1),
        ];
        for &(source, code, blank) in cases {
            for size in 1..=8 {
                let counts = count_lines(source, &mut vec![0; size]).unwrap().unwrap();
                assert_eq!(
                    (counts.files, counts.code, counts.blank, counts.total),
                    (1, code, blank, code + blank)
                );
            }
        }
        assert!(count_lines(&b"text\nmore\0"[..], &mut [0; 2])
            .unwrap()
            .is_none());
    }
}
