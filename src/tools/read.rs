//! `ripseek read`: batch multi-file line reader.

use crate::cli::ReadArgs;
use crate::tools::{hash, memory};
use memmap2::MmapOptions;
use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read, Write};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RangeError {
    Syntax,
    TooLarge,
    InvalidBounds,
}

fn parse_range_components(start_text: &str, end_text: &str) -> Result<(usize, usize), RangeError> {
    if start_text.is_empty()
        || end_text.is_empty()
        || !start_text.bytes().all(|byte| byte.is_ascii_digit())
        || !end_text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(RangeError::Syntax);
    }
    let start: usize = start_text.parse().map_err(|_| RangeError::TooLarge)?;
    let end: usize = end_text.parse().map_err(|_| RangeError::TooLarge)?;
    if start == 0 || end == 0 || start > end {
        return Err(RangeError::InvalidBounds);
    }
    Ok((start, end))
}

/// Parse `--lines` input: `START-END`, `START..END`, or a single `LINE`.
fn parse_line_range(raw: &str) -> Result<(usize, usize), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "invalid line range '{raw}': expected 1-indexed START-END or START..END"
        ));
    }
    if let Some((start_text, end_text)) =
        trimmed.split_once("..").or_else(|| trimmed.split_once('-'))
    {
        return parse_range_components(start_text, end_text).map_err(|err| match err {
            RangeError::Syntax => {
                format!("invalid line range '{raw}': expected 1-indexed START-END or START..END")
            }
            RangeError::TooLarge => format!("invalid line range '{raw}': value is too large"),
            RangeError::InvalidBounds => {
                format!("invalid line range '{raw}': expected 1-indexed range with START <= END")
            }
        });
    }
    if !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "invalid line range '{raw}': expected 1-indexed START-END or START..END"
        ));
    }
    let line: usize = trimmed
        .parse()
        .map_err(|_| format!("invalid line range '{raw}': value is too large"))?;
    if line == 0 {
        return Err(format!("invalid line range '{raw}': lines are 1-indexed"));
    }
    Ok((line, line))
}

/// Parse trailing `:START-END`, `:START..END`, or `:LINE` suffixes while
/// leaving drive-letter and other colon-containing paths alone when the suffix
/// is not numeric.
fn parse_target(raw: &str) -> Result<ReadTarget, String> {
    if let Some(colon) = raw.rfind(':') {
        let suffix = &raw[colon + 1..];
        if !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-' || byte == b'.')
        {
            let path_part = &raw[..colon];
            if path_part.is_empty() {
                return Err(format!("invalid read target '{raw}': missing path"));
            }
            let range = if suffix.contains('-') || suffix.contains("..") {
                let (start_text, end_text) = suffix
                    .split_once("..")
                    .or_else(|| suffix.split_once('-'))
                    .expect("range suffix contains a separator");
                parse_range_components(start_text, end_text).map_err(|err| match err {
                    RangeError::Syntax => format!(
                        "invalid line range in '{raw}': expected START-END or START..END"
                    ),
                    RangeError::TooLarge => {
                        format!("invalid line range in '{raw}': value is too large")
                    }
                    RangeError::InvalidBounds => format!(
                        "invalid line range in '{raw}': expected 1-indexed START-END with START <= END"
                    ),
                })?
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

fn load_file(path: &Path, display: &Path) -> Result<FileData, String> {
    let mut file = File::open(path).map_err(|err| format!("{}: {err}", display.display()))?;
    let len = file
        .metadata()
        .map_err(|err| format!("{}: {err}", display.display()))?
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
                .map_err(|err| format!("{}: {err}", display.display()))?;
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

/// Count lines using the same semantics as `RawLines` / `str::lines`.
fn count_lines(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = memchr::memchr_iter(b'\n', bytes).count();
    if bytes.last() == Some(&b'\n') {
        newlines
    } else {
        newlines + 1
    }
}

/// Hash file bytes only when a read session needs change detection.
fn content_hash_if_session(session_active: bool, bytes: &[u8]) -> Option<String> {
    if session_active {
        Some(hash::hash_bytes(bytes))
    } else {
        None
    }
}

/// Format human-readable line-window and total-line metadata.
fn line_metadata(total: usize, start: usize, end: usize) -> String {
    if start <= end {
        format!("-- lines {start}-{end} of {total} --")
    } else {
        format!("-- lines 0 of {total} --")
    }
}

/// Captured result of one `read` invocation.
/// Returns a byte-bounded preview of text.
pub fn preview_prefix(text: &str, max_bytes: usize) -> &str {
    &text[..max_bytes]
}

pub struct ReadOutcome {
    pub output: String,
    pub warnings: Vec<String>,
    pub had_error: bool,
}

/// Entry point for `ripseek read`.
pub fn run(args: ReadArgs) -> Result<i32, String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let outcome = read_text(&root, &args, None)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    out.write_all(outcome.output.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    for warning in &outcome.warnings {
        eprintln!("{warning}");
    }
    Ok(if outcome.had_error { 2 } else { 0 })
}

/// Read targets under an explicit root, capturing output and diagnostics.
pub fn read_text(
    root: &Path,
    args: &ReadArgs,
    implicit: Option<&mut memory::SessionState>,
) -> Result<ReadOutcome, String> {
    let global_lines = match args.lines.as_deref() {
        Some(raw) => Some(parse_line_range(raw)?),
        None => None,
    };
    let session_id = args
        .session
        .as_deref()
        .or_else(|| (args.delta && implicit.is_none()).then_some(memory::DEFAULT_SESSION));
    // Serialize the entire load/observe/save transaction, including revision changes.
    let _lock = session_id
        .map(|id| memory::lock_session(root, id))
        .transpose()?;
    let mut persisted = session_id
        .map(|id| memory::load_session(root, id))
        .transpose()?;
    let mut session_state = persisted.as_mut().or(implicit);
    let mut warnings: Vec<String> = Vec::new();
    let facts = match memory::load_facts(root) {
        Ok(facts) => facts,
        Err(err) => {
            warnings.push(format!("warning: {err}"));
            Vec::new()
        }
    };

    let mut out = Vec::new();
    let write_error = |err: io::Error| format!("failed to write output: {err}");
    let mut had_error = false;
    let mut human_blocks = 0usize;
    let mut any_success = false;
    let mut touched_paths: Vec<String> = Vec::new();

    for raw in &args.targets {
        crate::work::checkpoint()?;
        let target = match parse_target(raw) {
            Ok(target) => target,
            Err(err) => {
                warnings.push(format!("error: {err}"));
                had_error = true;
                continue;
            }
        };

        let display_path = target.path.display().to_string();
        let resolved_path = if target.path.is_absolute() {
            target.path.clone()
        } else {
            root.join(&target.path)
        };
        if target.range.is_some() && (args.skip.is_some() || args.limit.is_some()) {
            warnings.push(format!(
                "error: {display_path}: cannot combine an inline line range with --skip/--limit"
            ));
            had_error = true;
            continue;
        }
        if resolved_path.is_dir() {
            warnings.push(format!("error: {display_path}: is a directory"));
            had_error = true;
            continue;
        }
        let data = match load_file(&resolved_path, &target.path) {
            Ok(data) => data,
            Err(err) => {
                warnings.push(format!("error: {err}"));
                had_error = true;
                continue;
            }
        };
        any_success = true;
        let total_lines = count_lines(data.bytes());
        let requested_range = if let Some(range) = target.range {
            Some(range)
        } else if let Some(range) = global_lines {
            Some(range)
        } else if args.skip.unwrap_or(0) == 0 && args.limit.is_none() {
            None
        } else {
            let start = args.skip.unwrap_or(0).saturating_add(1);
            let end = match args.limit {
                Some(0) => start.saturating_sub(1),
                Some(limit) => start.saturating_add(limit - 1),
                None => total_lines,
            };
            Some((start, end))
        };
        let file_key = memory::relative_key(root, &resolved_path);
        let content_hash = content_hash_if_session(session_state.is_some(), data.bytes());
        let unchanged = match (session_state.as_deref_mut(), content_hash.as_deref()) {
            (Some(state), Some(content_hash)) => {
                memory::classify_and_record(state, &file_key, content_hash, requested_range)
            }
            _ => false,
        };
        touched_paths.push(file_key);

        if unchanged {
            let content_hash = content_hash
                .as_deref()
                .expect("unchanged read requires a session content hash");
            let stub = hash::unchanged_stub(content_hash);
            if !args.json {
                if human_blocks > 0 {
                    writeln!(out).map_err(write_error)?;
                }
                writeln!(out, "== {} ==", target.raw).map_err(write_error)?;
                writeln!(out, "{stub}").map_err(write_error)?;
                let (start, end, _) = resolve_range(total_lines, requested_range);
                writeln!(out, "{}", line_metadata(total_lines, start, end)).map_err(write_error)?;
                human_blocks += 1;
            } else {
                let record = serde_json::json!({
                    "type": "unchanged",
                    "path": display_path,
                    "hash": content_hash,
                    "short_hash": hash::short_hash(content_hash),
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

        let (select_start, select_end, notes) = resolve_range(total_lines, requested_range);
        if select_start <= select_end {
            for line in RawLines::new(data.bytes()) {
                crate::work::checkpoint()?;
                if line.number > select_end {
                    break;
                }
                if line.number >= select_start {
                    let text = line.decode();
                    if args.json {
                        let record = serde_json::json!({
                            "type": "line",
                            "path": display_path,
                            "line": line.number,
                            "text": text.as_ref(),
                            "total_lines": total_lines,
                        });
                        writeln!(out, "{record}").map_err(write_error)?;
                    } else {
                        writeln!(out, "{} | {}", line.number, text).map_err(write_error)?;
                    }
                }
            }
        }

        for note in notes {
            match note {
                RangeNote::Empty => {
                    warnings.push(format!(
                        "warning: {display_path}: file is empty; no lines to print"
                    ));
                }
                RangeNote::StartBeyondEnd { start, total } => {
                    warnings.push(format!(
                        "warning: {display_path}: start line {start} is beyond end of file ({total} lines)"
                    ));
                }
                RangeNote::EndClamped { requested, total } => {
                    warnings.push(format!(
                        "warning: {display_path}: end line {requested} exceeds file length ({total} lines); clamped to {total}"
                    ));
                }
            }
        }

        if !args.json {
            writeln!(
                out,
                "{}",
                line_metadata(total_lines, select_start, select_end)
            )
            .map_err(write_error)?;
            human_blocks += 1;
        }
    }

    if let (Some(id), Some(state)) = (session_id, session_state) {
        if any_success {
            memory::save_session(root, id, state)?;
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

    let output = String::from_utf8(out)
        .map_err(|err| format!("read produced invalid UTF-8 output: {err}"))?;
    Ok(ReadOutcome {
        output,
        warnings,
        had_error,
    })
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

        let dotted = parse_target("src/main.rs:10..20").unwrap();
        assert_eq!(dotted.path, PathBuf::from("src/main.rs"));
        assert_eq!(dotted.range, Some((10, 20)));

        let windows = parse_target(r"C:\work\app\main.rs:2-4").unwrap();
        assert_eq!(windows.path, PathBuf::from(r"C:\work\app\main.rs"));
        assert_eq!(windows.range, Some((2, 4)));

        let drive_only = parse_target(r"C:\work\app\main.rs").unwrap();
        assert_eq!(drive_only.path, PathBuf::from(r"C:\work\app\main.rs"));
        assert_eq!(drive_only.range, None);
    }

    #[test]
    fn parses_lines_flag_ranges_and_rejects_bad_values() {
        assert_eq!(parse_line_range("501-560").unwrap(), (501, 560));
        assert_eq!(parse_line_range("501..560").unwrap(), (501, 560));
        assert_eq!(parse_line_range("7").unwrap(), (7, 7));
        assert!(parse_line_range("").is_err());
        assert!(parse_line_range("0-2").is_err());
        assert!(parse_line_range("5-2").is_err());
        assert!(parse_line_range("1-").is_err());
        assert!(parse_line_range("1...3").is_err());
        assert!(parse_line_range("abc").is_err());
    }

    #[test]
    fn counts_lines_with_raw_lines_semantics() {
        assert_eq!(count_lines(b""), 0);
        assert_eq!(count_lines(b"\n"), 1);
        assert_eq!(count_lines(b"one"), 1);
        assert_eq!(count_lines(b"one\n"), 1);
        assert_eq!(count_lines(b"one\ntwo"), 2);
        assert_eq!(count_lines(b"one\r\ntwo\r\n"), 2);
        assert_eq!(count_lines(b"\n\n"), 2);
    }

    #[test]
    fn hashes_only_when_session_is_active() {
        let bytes = b"alpha\nbeta\n";
        assert_eq!(content_hash_if_session(false, bytes), None);
        let expected = hash::hash_bytes(bytes);
        assert_eq!(
            content_hash_if_session(true, bytes).as_deref(),
            Some(expected.as_str())
        );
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
