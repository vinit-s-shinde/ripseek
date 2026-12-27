//! `ripseek diff` and `ripseek blame`: compact git context through the `git`
//! CLI. All git invocations go through `run_git`, and never use the network.

use crate::cli::{BlameArgs, DiffArgs};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct GitOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct DiffFile {
    path: String,
    additions: usize,
    deletions: usize,
    binary: bool,
    hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DiffHunk {
    header: String,
    changes: Vec<(char, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BlameLine {
    line: usize,
    sha: String,
    author: String,
    date: String,
    text: String,
}

/// Entry point for `ripseek diff [PATH] [--staged] [--stat]`.
pub fn run_diff(args: DiffArgs) -> Result<(), String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let rendered = diff_text(&root, &args)?;
    write_stdout(&rendered)
}

/// Render a compact diff for an explicit repository root.
pub fn diff_text(root: &Path, args: &DiffArgs) -> Result<String, String> {
    ensure_repo(root)?;
    let mut git_args = vec![
        "diff".to_string(),
        "--no-color".to_string(),
        "--no-ext-diff".to_string(),
        "--no-textconv".to_string(),
    ];
    if args.staged {
        git_args.push("--cached".to_string());
    }
    if let Some(path) = &args.path {
        git_args.push("--".to_string());
        git_args.push(path.to_string_lossy().into_owned());
    }

    let output = run_git(root, &git_args)?;
    if !output.success {
        return Err(format!(
            "git diff failed: {}",
            first_error_line(&output.stderr)
        ));
    }
    let files = parse_diff(&output.stdout);
    Ok(render_diff(&files, args.stat))
}

/// Entry point for `ripseek blame <PATH>[:START-END] [--json]`.
pub fn run_blame(args: BlameArgs) -> Result<(), String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let rendered = blame_text(&root, &args)?;
    write_stdout(&rendered)
}

/// Render compact blame output for an explicit repository root.
pub fn blame_text(root: &Path, args: &BlameArgs) -> Result<String, String> {
    let (path, range) = parse_blame_target(&args.target)?;
    ensure_repo(root)?;
    let path_text = clean_display_path(&path);
    let mut git_args = vec!["blame".to_string(), "--line-porcelain".to_string()];
    if let Some((start, end)) = range {
        git_args.push("-L".to_string());
        git_args.push(format!("{start},{end}"));
    }
    git_args.push("--".to_string());
    git_args.push(path.to_string_lossy().into_owned());

    let output = run_git(root, &git_args)?;
    if !output.success {
        return Err(format!(
            "git blame failed for {path_text}: {}",
            first_error_line(&output.stderr)
        ));
    }
    let lines = parse_blame_porcelain(&output.stdout);
    let mut rendered = String::new();
    for line in &lines {
        if args.json {
            let record = serde_json::json!({
                "type": "blame",
                "path": path_text,
                "line": line.line,
                "sha": line.sha,
                "author": line.author,
                "date": line.date,
                "text": line.text,
            });
            rendered.push_str(&record.to_string());
            rendered.push('\n');
        } else {
            rendered.push_str(&format!(
                "{} {} {} {}:{}: {}\n",
                line.sha, line.date, line.author, path_text, line.line, line.text
            ));
        }
    }
    Ok(rendered)
}

fn ensure_repo(root: &Path) -> Result<(), String> {
    let output = run_git(
        root,
        &["rev-parse".to_string(), "--is-inside-work-tree".to_string()],
    )?;
    if !output.success || output.stdout.trim() != "true" {
        return Err("not inside a git repository".to_string());
    }
    Ok(())
}

fn run_git(root: &Path, args: &[String]) -> Result<GitOutput, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            format!("failed to run git: {err}. Install Git and ensure it is available on PATH.")
        })?;
    Ok(GitOutput {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn first_error_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("unknown git error")
        .to_string()
}

fn write_stdout(rendered: &str) -> Result<(), String> {
    if rendered.is_empty() {
        return Ok(());
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    out.write_all(rendered.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))
}

fn clean_display_path(path: &Path) -> String {
    let cleaned = match path.strip_prefix(".") {
        Ok(stripped) if !stripped.as_os_str().is_empty() => stripped,
        _ => path,
    };
    cleaned.to_string_lossy().into_owned()
}

/// Parse `PATH[:START-END]` (or `PATH:LINE`) for blame. Colons that are part
/// of a Windows drive path or file name are left alone unless the suffix is
/// numeric.
fn parse_blame_target(raw: &str) -> Result<(PathBuf, Option<(usize, usize)>), String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("blame requires a path".to_string());
    }

    if let Some(colon) = raw.rfind(':') {
        let suffix = &raw[colon + 1..];
        if !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-')
        {
            let path_part = &raw[..colon];
            if path_part.is_empty() {
                return Err(format!("invalid blame target '{raw}': missing path"));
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
                if start == 0 || start > end {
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
            return Ok((PathBuf::from(path_part), Some(range)));
        }
    }

    Ok((PathBuf::from(raw), None))
}

fn parse_diff(diff: &str) -> Vec<DiffFile> {
    let mut files: Vec<DiffFile> = Vec::new();
    let mut current: Option<DiffFile> = None;
    let mut current_hunk: Option<DiffHunk> = None;

    fn flush_hunk(current: &mut Option<DiffFile>, hunk: &mut Option<DiffHunk>) {
        if let Some(finished) = hunk.take() {
            if let Some(file) = current.as_mut() {
                file.hunks.push(finished);
            }
        }
    }

    fn flush_file(
        files: &mut Vec<DiffFile>,
        current: &mut Option<DiffFile>,
        hunk: &mut Option<DiffHunk>,
    ) {
        flush_hunk(current, hunk);
        if let Some(finished) = current.take() {
            files.push(finished);
        }
    }

    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_file(&mut files, &mut current, &mut current_hunk);
            let path = parse_diff_git_header(rest).unwrap_or_default();
            current = Some(DiffFile {
                path,
                ..DiffFile::default()
            });
            continue;
        }

        if line.starts_with("@@") {
            flush_hunk(&mut current, &mut current_hunk);
            if current.is_none() {
                current = Some(DiffFile::default());
            }
            current_hunk = Some(DiffHunk {
                header: line.to_string(),
                changes: Vec::new(),
            });
            continue;
        }

        if current_hunk.is_some() {
            if let Some(rest) = line.strip_prefix('+') {
                let file = current.get_or_insert_with(DiffFile::default);
                file.additions += 1;
                if let Some(hunk) = current_hunk.as_mut() {
                    hunk.changes.push(('+', rest.to_string()));
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix('-') {
                let file = current.get_or_insert_with(DiffFile::default);
                file.deletions += 1;
                if let Some(hunk) = current_hunk.as_mut() {
                    hunk.changes.push(('-', rest.to_string()));
                }
                continue;
            }
            // Context lines, `\ No newline...`, and other non-change noise
            // are intentionally dropped.
            continue;
        }

        if let Some(rest) = line.strip_prefix("--- ") {
            if let Some(path) = clean_diff_path(rest) {
                let file = current.get_or_insert_with(DiffFile::default);
                file.path = path;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            if let Some(path) = clean_diff_path(rest) {
                let file = current.get_or_insert_with(DiffFile::default);
                file.path = path;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("rename to ") {
            let path = clean_quoted_path(rest);
            if !path.is_empty() {
                let file = current.get_or_insert_with(DiffFile::default);
                file.path = path;
            }
            continue;
        }
        if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            let file = current.get_or_insert_with(DiffFile::default);
            file.binary = true;
            if file.path.is_empty() {
                if let Some(rest) = line.strip_prefix("Binary files ") {
                    if let Some(path) = parse_binary_diff_path(rest) {
                        file.path = path;
                    }
                }
            }
            continue;
        }
    }

    flush_file(&mut files, &mut current, &mut current_hunk);
    files.retain(|file| !file.path.is_empty() || !file.hunks.is_empty());
    files
}

fn parse_diff_git_header(rest: &str) -> Option<String> {
    let rest = rest.trim();
    if rest.starts_with('"') {
        if let Some(index) = rest.find("\" \"") {
            let new_path = &rest[index + 2..];
            let path = clean_quoted_path(new_path);
            let stripped = path.strip_prefix("b/").unwrap_or(&path);
            if !stripped.is_empty() {
                return Some(stripped.to_string());
            }
        }
    }
    if let Some(after_a) = rest.strip_prefix("a/") {
        if let Some(index) = after_a.find(" b/") {
            let new_path = &after_a[index + 3..];
            let path = clean_quoted_path(new_path);
            if !path.is_empty() {
                return Some(path);
            }
        }
    }
    rest.split_whitespace()
        .last()
        .map(clean_quoted_path)
        .filter(|path| !path.is_empty())
}

fn clean_diff_path(raw: &str) -> Option<String> {
    let trimmed = raw.split('\t').next().unwrap_or(raw).trim();
    let path = clean_quoted_path(trimmed);
    if path.is_empty() || path == "/dev/null" {
        return None;
    }
    let stripped = path
        .strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(&path);
    if stripped.is_empty() || stripped == "/dev/null" {
        None
    } else {
        Some(stripped.to_string())
    }
}

fn clean_quoted_path(raw: &str) -> String {
    decode_patch_path(raw.trim())
}

/// Decode Git's C-quoted patch path without trimming filename whitespace.
pub(crate) fn decode_patch_path(raw: &str) -> String {
    let Some(inner) = raw
        .strip_prefix('"')
        .and_then(|path| path.strip_suffix('"'))
    else {
        return raw.to_owned();
    };
    let mut decoded = Vec::with_capacity(inner.len());
    let mut bytes = inner.as_bytes().iter();
    while let Some(byte) = bytes.next().copied() {
        if byte != b'\\' {
            decoded.push(byte);
            continue;
        }
        match bytes.next().copied() {
            Some(b'a') => decoded.push(7),
            Some(b'b') => decoded.push(8),
            Some(b't') => decoded.push(b'\t'),
            Some(b'n') => decoded.push(b'\n'),
            Some(b'v') => decoded.push(11),
            Some(b'f') => decoded.push(12),
            Some(b'r') => decoded.push(b'\r'),
            Some(byte @ (b'\\' | b'"')) => decoded.push(byte),
            Some(first @ b'0'..=b'3') => {
                if let [second @ b'0'..=b'7', third @ b'0'..=b'7', ..] = bytes.as_slice() {
                    decoded.push((first - b'0') * 64 + (second - b'0') * 8 + (third - b'0'));
                    bytes.nth(1);
                } else {
                    decoded.extend_from_slice(&[b'\\', first]);
                }
            }
            Some(other) => decoded.extend_from_slice(&[b'\\', other]),
            None => decoded.push(b'\\'),
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn parse_binary_diff_path(rest: &str) -> Option<String> {
    let rest = rest.trim().strip_suffix(" differ").unwrap_or(rest.trim());
    let left = rest.split(" and ").next()?.trim();
    clean_diff_path(left)
}

fn render_diff(files: &[DiffFile], stat_only: bool) -> String {
    if files.is_empty() {
        return String::new();
    }
    let total_additions: usize = files.iter().map(|file| file.additions).sum();
    let total_deletions: usize = files.iter().map(|file| file.deletions).sum();
    let mut out = String::new();

    if stat_only {
        for file in files {
            if file.binary {
                out.push_str(&format!("{} (binary)\n", file.path));
            } else {
                out.push_str(&format!(
                    "{} +{} -{}\n",
                    file.path, file.additions, file.deletions
                ));
            }
        }
        let suffix = if files.len() == 1 { "" } else { "s" };
        out.push_str(&format!(
            "{} file{suffix} changed, +{total_additions} -{total_deletions}\n",
            files.len()
        ));
        return out;
    }

    for file in files {
        if file.binary {
            out.push_str(&format!("{} (binary)\n", file.path));
            continue;
        }
        out.push_str(&format!(
            "{} (+{} -{})\n",
            file.path, file.additions, file.deletions
        ));
        for hunk in &file.hunks {
            if !hunk.header.is_empty() {
                out.push_str(&hunk.header);
                out.push('\n');
            }
            for (sign, text) in &hunk.changes {
                out.push(*sign);
                out.push_str(text);
                out.push('\n');
            }
        }
    }
    out
}

fn parse_blame_porcelain(output: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut sha = String::new();
    let mut current_line = 0usize;
    let mut author = String::from("Unknown");
    let mut author_time: Option<i64> = None;
    let mut author_tz: Option<i32> = None;

    for raw in output.lines() {
        if let Some(rest) = raw.strip_prefix('\t') {
            if current_line == 0 || sha.is_empty() {
                continue;
            }
            let date = author_time
                .map(|time| format_epoch_date(time, author_tz.unwrap_or(0)))
                .unwrap_or_else(|| "unknown".to_string());
            lines.push(BlameLine {
                line: current_line,
                sha: sha.clone(),
                author: author.clone(),
                date,
                text: rest.to_string(),
            });
            continue;
        }
        if let Some(rest) = raw.strip_prefix("author ") {
            author = rest.to_string();
            continue;
        }
        if let Some(rest) = raw.strip_prefix("author-time ") {
            author_time = rest.trim().parse::<i64>().ok();
            continue;
        }
        if let Some(rest) = raw.strip_prefix("author-tz ") {
            author_tz = parse_tz(rest.trim());
            continue;
        }

        let mut parts = raw.split_whitespace();
        let maybe_sha = parts.next();
        let orig_line = parts.next();
        let final_line = parts.next();
        if let (Some(raw_sha), Some(_), Some(final_text)) = (maybe_sha, orig_line, final_line) {
            let cleaned_sha = raw_sha.trim_start_matches('^');
            if is_hex_sha(cleaned_sha) {
                if let Ok(line_num) = final_text.parse::<usize>() {
                    sha = cleaned_sha.chars().take(7).collect();
                    current_line = line_num;
                    author = String::from("Unknown");
                    author_time = None;
                    author_tz = None;
                }
            }
        }
    }

    lines.sort_by_key(|line| line.line);
    lines
}

fn is_hex_sha(value: &str) -> bool {
    value.len() >= 7 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parse_tz(raw: &str) -> Option<i32> {
    if raw.len() != 5 {
        return None;
    }
    let sign = match raw.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hours: i32 = raw[1..3].parse().ok()?;
    let minutes: i32 = raw[3..5].parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(sign * (hours * 3600 + minutes * 60))
}

fn format_epoch_date(epoch_seconds: i64, tz_offset_seconds: i32) -> String {
    let local_seconds = epoch_seconds + i64::from(tz_offset_seconds);
    let days = local_seconds.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Convert days since 1970-01-01 to a proleptic Gregorian (year, month, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_DIFF: &str = r#"diff --git a/src/app.rs b/src/app.rs
index 1111111..2222222 100644
--- a/src/app.rs
+++ b/src/app.rs
@@ -1,4 +1,4 @@ fn main()
 context line
-let old_value = 1;
+let new_value = 2;
 another context line
diff --git a/src/new.rs b/src/new.rs
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/src/new.rs
@@ -0,0 +1,2 @@
+pub fn added() {}
+pub fn also_added() {}
diff --git a/assets/logo.png b/assets/logo.png
index 4444444..5555555 100644
Binary files a/assets/logo.png and b/assets/logo.png differ
"#;

    #[test]
    fn parses_diff_counts_paths_and_strips_noise() {
        let files = parse_diff(SAMPLE_DIFF);
        assert_eq!(files.len(), 3, "{files:?}");

        let app = &files[0];
        assert_eq!(app.path, "src/app.rs");
        assert_eq!(app.additions, 1);
        assert_eq!(app.deletions, 1);
        assert_eq!(app.hunks.len(), 1);
        assert_eq!(app.hunks[0].changes.len(), 2);

        let added = &files[1];
        assert_eq!(added.path, "src/new.rs");
        assert_eq!(added.additions, 2);
        assert_eq!(added.deletions, 0);

        let binary = &files[2];
        assert_eq!(binary.path, "assets/logo.png");
        assert!(binary.binary);

        let compact = render_diff(&files, false);
        assert!(compact.contains("src/app.rs (+1 -1)"), "{compact}");
        assert!(compact.contains("-let old_value = 1;"), "{compact}");
        assert!(compact.contains("+let new_value = 2;"), "{compact}");
        assert!(!compact.contains("context line"), "{compact}");
        assert!(!compact.contains("diff --git"), "{compact}");
        assert!(!compact.contains("index 1111111"), "{compact}");
        assert!(!compact.contains("--- a/"), "{compact}");
        assert!(!compact.contains("+++ b/"), "{compact}");
        assert!(compact.contains("assets/logo.png (binary)"), "{compact}");

        let stat = render_diff(&files, true);
        assert!(stat.contains("src/app.rs +1 -1"), "{stat}");
        assert!(stat.contains("src/new.rs +2 -0"), "{stat}");
        assert!(stat.contains("assets/logo.png (binary)"), "{stat}");
        assert!(stat.contains("3 files changed, +3 -1"), "{stat}");
        assert!(!stat.contains("let old_value"), "{stat}");
    }

    #[test]
    fn diff_handles_headers_that_look_like_change_lines() {
        let diff = "diff --git a/notes.txt b/notes.txt\nindex 1..2 100644\n--- a/notes.txt\n+++ b/notes.txt\n@@ -1,2 +1,2 @@\n--- looks like a header\n+++ also a header\n keep\n";
        let files = parse_diff(diff);
        assert_eq!(files.len(), 1, "{files:?}");
        let file = &files[0];
        assert_eq!(file.path, "notes.txt");
        assert_eq!(file.deletions, 1);
        assert_eq!(file.additions, 1);
        let changes = &file.hunks[0].changes;
        assert_eq!(changes[0], ('-', "-- looks like a header".to_string()));
        assert_eq!(changes[1], ('+', "++ also a header".to_string()));
    }

    #[test]
    fn parses_blame_porcelain_with_short_sha_author_and_date() {
        let sha = "a".repeat(40);
        let porcelain = format!(
            "{sha} 1 1 1\nauthor Alice Example\nauthor-mail <alice@example.com>\nauthor-time 981173106\nauthor-tz +0000\ncommitter Alice Example\nsummary initial\nfilename src/app.rs\n\tfn main() {{\n{sha} 2 2\n\t    println!(\"hi\");\n"
        );
        let lines = parse_blame_porcelain(&porcelain);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0].line, 1);
        assert_eq!(lines[0].sha, "aaaaaaa");
        assert_eq!(lines[0].author, "Alice Example");
        assert_eq!(lines[0].date, "2001-02-03");
        assert_eq!(lines[0].text, "fn main() {");
        assert_eq!(lines[1].line, 2);
        assert_eq!(lines[1].text, "    println!(\"hi\");");
    }

    #[test]
    fn formats_epoch_dates_utc_and_timezone_adjusted() {
        assert_eq!(format_epoch_date(0, 0), "1970-01-01");
        assert_eq!(format_epoch_date(981_173_106, 0), "2001-02-03");
        assert_eq!(format_epoch_date(981_173_106, -5 * 3600), "2001-02-02");
        assert_eq!(format_epoch_date(951_782_400, 0), "2000-02-29");
        assert_eq!(parse_tz("+0530"), Some(19_800));
        assert_eq!(parse_tz("-0500"), Some(-18_000));
        assert_eq!(parse_tz("UTC"), None);
    }

    #[test]
    fn parses_blame_targets_with_ranges_and_windows_paths() {
        assert_eq!(
            parse_blame_target("src/app.rs:10-20").unwrap(),
            (PathBuf::from("src/app.rs"), Some((10, 20)))
        );
        assert_eq!(
            parse_blame_target("src/app.rs:7").unwrap(),
            (PathBuf::from("src/app.rs"), Some((7, 7)))
        );
        assert_eq!(
            parse_blame_target(r"C:\repo\src\app.rs").unwrap(),
            (PathBuf::from(r"C:\repo\src\app.rs"), None)
        );
        assert_eq!(
            parse_blame_target(r"C:\repo\src\app.rs:3-4").unwrap(),
            (PathBuf::from(r"C:\repo\src\app.rs"), Some((3, 4)))
        );
        assert!(parse_blame_target("src/app.rs:0-2").is_err());
        assert!(parse_blame_target("src/app.rs:5-3").is_err());
        assert!(parse_blame_target("").is_err());
    }

    #[test]
    fn parses_quoted_diff_paths() {
        assert_eq!(
            parse_diff_git_header(r#""a/with space.rs" "b/with space.rs""#),
            Some("with space.rs".to_string())
        );
        assert_eq!(
            parse_diff_git_header("a/plain.rs b/plain.rs"),
            Some("plain.rs".to_string())
        );
    }
}
