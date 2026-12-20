//! `ripseek read`: batch multi-file line reader.

use crate::cli::ReadArgs;
use crate::tools::{hash, memory};
use memmap2::MmapOptions;
use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReadTarget {
    raw: String,
    path: PathBuf,
    range: Option<(usize, usize)>,
}

enum FileData {
    Mapped(memmap2::Mmap),
    Buffered(Vec<u8>),
}

impl FileData {
    fn bytes(&self) -> &[u8] {
        match self {
            FileData::Mapped(map) => map,
            FileData::Buffered(data) => data,
        }
    }
}

/// Parse trailing `:START-END` or `:LINE` suffixes while leaving drive-letter
/// and other colon-containing paths alone when the suffix is not numeric.
fn parse_target(raw: &str) -> Result<ReadTarget, String> {
    if let Some(colon) = raw.rfind(':') {
        let suffix = &raw[colon + 1..];
        if !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-')
        {
            let path_part = &raw[..colon];
            if path_part.is_empty() {
                return Err(format!("invalid read target '{raw}': missing path"));
            }
            let range = if let Some((start_text, end_text)) = suffix.split_once('-') {
                if start_text.is_empty()
                    || end_text.is_empty()
                    || !start_text.bytes().all(|byte| byte.is_ascii_digit())
                    || !end_text.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(format!("invalid line range in '{raw}': expected START-END"));
                }
                let start: usize = start_text
                    .parse()
                    .map_err(|_| format!("invalid line range in '{raw}': value is too large"))?;
                let end: usize = end_text
                    .parse()
                    .map_err(|_| format!("invalid line range in '{raw}': value is too large"))?;
                if start == 0 || end == 0 || start > end {
                    return Err(format!(
                        "invalid line range in '{raw}': expected 1-indexed START-END with START <= END"
                    ));
                }
                (start, end)
            } else {
                let line: usize = suffix
                    .parse()
                    .map_err(|_| format!("invalid line number in '{raw}': value is too large"))?;
                if line == 0 {
                    return Err(format!(
                        "invalid line number in '{raw}': lines are 1-indexed"
                    ));
                }
                (line, line)
            };
            return Ok(ReadTarget {
                raw: raw.to_string(),
                path: PathBuf::from(path_part),
                range: Some(range),
            });
        }
    }
    Ok(ReadTarget {
        raw: raw.to_string(),
        path: PathBuf::from(raw),
        range: None,
    })
}

fn load_file(path: &Path) -> Result<FileData, String> {
    let mut file = File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let len = file
        .metadata()
        .map_err(|err| format!("{}: {err}", path.display()))?
        .len();
    if len == 0 {
        return Ok(FileData::Buffered(Vec::new()));
    }
    // Safety: the mapping is only read and the file is not mutated while mapped.
    match unsafe { MmapOptions::new().map(&file) } {
        Ok(mapped) => Ok(FileData::Mapped(mapped)),
        Err(_) => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            Ok(FileData::Buffered(bytes))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RangeNote {
    Empty,
    StartBeyondEnd { start: usize, total: usize },
    EndClamped { requested: usize, total: usize },
}

/// Resolve a requested line range against the actual line count.
/// Returns an inclusive 1-based `(start, end)` pair where `start > end` means
/// no lines are selected.
fn resolve_range(total: usize, range: Option<(usize, usize)>) -> (usize, usize, Vec<RangeNote>) {
    match range {
        None if total == 0 => (1, 0, vec![RangeNote::Empty]),
        None => (1, total, Vec::new()),
        Some((start, end)) => {
            if total == 0 {
                return (1, 0, vec![RangeNote::Empty]);
            }
            if start > total {
                return (
                    start,
                    start - 1,
                    vec![RangeNote::StartBeyondEnd { start, total }],
                );
            }
            let mut notes = Vec::new();
            let clamped_end = if end > total {
                notes.push(RangeNote::EndClamped {
                    requested: end,
                    total,
                });
                total
            } else {
                end
            };
            (start, clamped_end, notes)
        }
    }
}

struct RawLine<'a> {
    number: usize,
    bytes: &'a [u8],
    newline_terminated: bool,
}

impl RawLine<'_> {
    /// Decode one selected line as lossy UTF-8, trimming a CRLF carriage
    /// return. A final line without a newline keeps any trailing `\r`, matching
    /// `str::lines`.
    fn decode(&self) -> Cow<'_, str> {
        let bytes = if self.newline_terminated && self.bytes.last() == Some(&b'\r') {
            &self.bytes[..self.bytes.len() - 1]
        } else {
            self.bytes
        };
        String::from_utf8_lossy(bytes)
    }
}

/// Zero-allocation line scanner over raw file bytes. Newline positions are
/// found with `memchr`; lines are yielded lazily so ranges can stop early.
struct RawLines<'a> {
    bytes: &'a [u8],
    newlines: memchr::Memchr<'a>,
    cursor: usize,
    number: usize,
    finished: bool,
}

impl<'a> RawLines<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            newlines: memchr::memchr_iter(b'\n', bytes),
            cursor: 0,
            number: 0,
            finished: false,
        }
    }
}

impl<'a> Iterator for RawLines<'a> {
    type Item = RawLine<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        if let Some(newline) = self.newlines.next() {
            let start = self.cursor;
            self.cursor = newline + 1;
            self.number += 1;
            return Some(RawLine {
                number: self.number,
                bytes: &self.bytes[start..newline],
                newline_terminated: true,
            });
        }
        self.finished = true;
        if self.cursor < self.bytes.len() {
            let start = self.cursor;
            self.cursor = self.bytes.len();
            self.number += 1;
            Some(RawLine {
                number: self.number,
                bytes: &self.bytes[start..],
                newline_terminated: false,
            })
        } else {
            None
        }
    }
}

/// Entry point for `ripseek read`.
pub fn run(args: ReadArgs) -> Result<i32, String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let session_id = match (&args.session, args.delta) {
        (Some(id), _) => {
            memory::validate_session_id(id)?;
            Some(id.clone())
        }
        (None, true) => Some(memory::DEFAULT_SESSION.to_string()),
        (None, false) => None,
    };
    let mut session_state = match &session_id {
        Some(id) => Some(memory::load_session(&root, id)?),
        None => None,
    };
    let facts = match memory::load_facts(&root) {
        Ok(facts) => facts,
        Err(err) => {
            eprintln!("warning: {err}");
            Vec::new()
        }
    };

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let write_error = |err: io::Error| format!("failed to write output: {err}");
    let mut had_error = false;
    let mut human_blocks = 0usize;
    let mut any_success = false;
    let mut touched_paths: Vec<String> = Vec::new();

    for raw in &args.targets {
        let target = match parse_target(raw) {
            Ok(target) => target,
            Err(err) => {
                eprintln!("error: {err}");
                had_error = true;
                continue;
            }
        };

        let display_path = target.path.display().to_string();
        if target.path.is_dir() {
            eprintln!("error: {display_path}: is a directory");
            had_error = true;
            continue;
        }
        let data = match load_file(&target.path) {
            Ok(data) => data,
            Err(err) => {
                eprintln!("error: {err}");
                had_error = true;
                continue;
            }
        };
        any_success = true;
        let file_key = memory::relative_key(&root, &target.path);
        let content_hash = hash::hash_bytes(data.bytes());
        let unchanged = match (session_state.as_mut(), session_id.is_some()) {
            (Some(state), true) => {
                memory::classify_and_record(state, &file_key, &content_hash, target.range)
            }
            _ => false,
        };
        touched_paths.push(file_key);

        if unchanged {
            let stub = hash::unchanged_stub(&content_hash);
            if !args.json {
                if human_blocks > 0 {
                    writeln!(out).map_err(write_error)?;
                }
                writeln!(out, "== {} ==", target.raw).map_err(write_error)?;
                writeln!(out, "{stub}").map_err(write_error)?;
                human_blocks += 1;
            } else {
                let record = serde_json::json!({
                    "type": "unchanged",
                    "path": display_path,
                    "hash": content_hash,
                    "short_hash": hash::short_hash(&content_hash),
                    "text": stub,
                });
                writeln!(out, "{record}").map_err(write_error)?;
            }
            continue;
        }

        if !args.json {
            if human_blocks > 0 {
                writeln!(out).map_err(write_error)?;
            }
            writeln!(out, "== {} ==", target.raw).map_err(write_error)?;
        }

        let (select_start, select_end) = target.range.unwrap_or((1, usize::MAX));
        let mut total = 0usize;
        for line in RawLines::new(data.bytes()) {
            total = line.number;
            if line.number >= select_start && line.number <= select_end {
                let text = line.decode();
                if args.json {
                    let record = serde_json::json!({
                        "type": "line",
                        "path": display_path,
                        "line": line.number,
                        "text": text.as_ref(),
                    });
                    writeln!(out, "{record}").map_err(write_error)?;
                } else {
                    writeln!(out, "{} | {}", line.number, text).map_err(write_error)?;
                }
            }
            if target.range.is_some() && line.number >= select_end {
                break;
            }
        }

        let (_, _, notes) = resolve_range(total, target.range);
        for note in notes {
            match note {
                RangeNote::Empty => {
                    eprintln!("warning: {display_path}: file is empty; no lines to print");
                }
                RangeNote::StartBeyondEnd { start, total } => {
                    eprintln!(
                        "warning: {display_path}: start line {start} is beyond end of file ({total} lines)"
                    );
                }
                RangeNote::EndClamped { requested, total } => {
                    eprintln!(
                        "warning: {display_path}: end line {requested} exceeds file length ({total} lines); clamped to {total}"
                    );
                }
            }
        }

        if !args.json {
            human_blocks += 1;
        }
    }

    if let (Some(id), Some(state)) = (&session_id, &session_state) {
        if any_success {
            memory::save_session(&root, id, state)?;
        }
    }

    let matched = memory::matching_facts(&facts, &touched_paths);
    if !matched.is_empty() {
        if args.json {
            for fact in &matched {
                let record = serde_json::json!({
                    "type": "fact",
                    "glob": fact.glob,
                    "fact": fact.fact,
                });
                writeln!(out, "{record}").map_err(write_error)?;
            }
        } else {
            if human_blocks > 0 {
                writeln!(out).map_err(write_error)?;
            }
            writeln!(out, "== facts ==").map_err(write_error)?;
            for fact in &matched {
                writeln!(out, "[{}] {}", fact.glob, fact.fact).map_err(write_error)?;
            }
        }
    }

    out.flush().map_err(write_error)?;
    Ok(if had_error { 2 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_line_scanner_matches_str_lines_semantics() {
        fn collect(input: &[u8]) -> Vec<(usize, Vec<u8>, bool)> {
            RawLines::new(input)
                .map(|line| (line.number, line.bytes.to_vec(), line.newline_terminated))
                .collect()
        }

        assert!(collect(b"").is_empty());
        assert_eq!(collect(b"\n"), vec![(1, b"".to_vec(), true)]);
        assert_eq!(
            collect(b"one\r\ntwo\n\nthree"),
            vec![
                (1, b"one\r".to_vec(), true),
                (2, b"two".to_vec(), true),
                (3, b"".to_vec(), true),
                (4, b"three".to_vec(), false),
            ]
        );
    }

    #[test]
    fn decodes_selected_line_slices_with_crlf_and_lossy_utf8() {
        let crlf = RawLine {
            number: 1,
            bytes: b"one\r",
            newline_terminated: true,
        };
        let decoded = crlf.decode();
        assert!(matches!(decoded, Cow::Borrowed("one")));
        assert_eq!(decoded, "one");

        let invalid = RawLine {
            number: 2,
            bytes: b"hi \xFF",
            newline_terminated: false,
        };
        assert_eq!(invalid.decode(), "hi \u{FFFD}");

        let final_cr = RawLine {
            number: 3,
            bytes: b"tail\r",
            newline_terminated: false,
        };
        assert_eq!(final_cr.decode(), "tail\r");
    }

    #[test]
    fn parses_plain_paths_and_ranges() {
        let plain = parse_target("src/main.rs").unwrap();
        assert_eq!(plain.path, PathBuf::from("src/main.rs"));
        assert_eq!(plain.range, None);

        let range = parse_target("src/main.rs:10-20").unwrap();
        assert_eq!(range.path, PathBuf::from("src/main.rs"));
        assert_eq!(range.range, Some((10, 20)));

        let single = parse_target("src/main.rs:7").unwrap();
        assert_eq!(single.path, PathBuf::from("src/main.rs"));
        assert_eq!(single.range, Some((7, 7)));

        let windows = parse_target(r"C:\work\app\main.rs:2-4").unwrap();
        assert_eq!(windows.path, PathBuf::from(r"C:\work\app\main.rs"));
        assert_eq!(windows.range, Some((2, 4)));

        let drive_only = parse_target(r"C:\work\app\main.rs").unwrap();
        assert_eq!(drive_only.path, PathBuf::from(r"C:\work\app\main.rs"));
        assert_eq!(drive_only.range, None);
    }

    #[test]
    fn rejects_invalid_ranges() {
        assert!(parse_target("a.rs:0-2").is_err());
        assert!(parse_target("a.rs:5-2").is_err());
        assert!(parse_target("a.rs:1-").is_err());
        assert!(parse_target("a.rs:0").is_err());
        assert!(parse_target(":1-2").is_err());
    }

    #[test]
    fn resolves_ranges_and_reports_notes() {
        assert_eq!(resolve_range(5, None), (1, 5, vec![]));
        assert_eq!(resolve_range(5, Some((2, 4))), (2, 4, vec![]));
        assert_eq!(
            resolve_range(5, Some((2, 9))),
            (
                2,
                5,
                vec![RangeNote::EndClamped {
                    requested: 9,
                    total: 5
                }]
            )
        );
        let (start, end, notes) = resolve_range(5, Some((8, 9)));
        assert!(start > end);
        assert_eq!(
            notes,
            vec![RangeNote::StartBeyondEnd { start: 8, total: 5 }]
        );
        assert_eq!(
            resolve_range(0, Some((1, 3))),
            (1, 0, vec![RangeNote::Empty])
        );
        assert_eq!(resolve_range(0, None), (1, 0, vec![RangeNote::Empty]));
    }
}
