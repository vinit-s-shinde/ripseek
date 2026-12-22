//! `ripseek err`: run a command and print deduplicated actionable errors.

use crate::cli::ErrArgs;
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::thread;

const CONTEXT_LINES: usize = 2;

/// Entry point for `ripseek err -- <COMMAND>...`.
pub fn run(args: ErrArgs) -> Result<i32, String> {
    if args.command.is_empty() {
        return Err("err requires a command after --".to_string());
    }
    let (raw_output, code) = run_command(&args.command)?;
    let rendered = render_output(&raw_output, args.warnings);
    if !rendered.is_empty() {
        let stdout = io::stdout();
        let mut out = stdout.lock();
        out.write_all(rendered.as_bytes())
            .map_err(|err| format!("failed to write output: {err}"))?;
        out.flush()
            .map_err(|err| format!("failed to write output: {err}"))?;
    }
    Ok(code)
}

pub(crate) fn run_command(command: &[String]) -> Result<(String, i32), String> {
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("failed to run '{}': {err}", command[0]))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed to capture child stdout".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "failed to capture child stderr".to_string())?;

    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let stdout_thread = spawn_reader(stdout, tx.clone());
    let stderr_thread = spawn_reader(stderr, tx);

    let mut combined = Vec::new();
    for chunk in rx {
        combined.extend_from_slice(&chunk);
    }
    let _ = stdout_thread.join();
    let _ = stderr_thread.join();

    let status = child
        .wait()
        .map_err(|err| format!("failed to wait for '{}': {err}", command[0]))?;
    let output = String::from_utf8_lossy(&combined).into_owned();
    Ok((output, exit_code(&status)))
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    tx: mpsc::Sender<Vec<u8>>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if tx.send(buffer[..count].to_vec()).is_err() {
                        break;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    })
}

fn exit_code(status: &std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    1
}

/// Remove ANSI escape sequences (CSI colors/cursor movement and OSC strings).
/// Returns a borrowed slice unchanged when the input contains no ESC byte.
fn strip_ansi(input: &str) -> Cow<'_, str> {
    let bytes = input.as_bytes();
    let Some(first_escape) = memchr::memchr(0x1b, bytes) else {
        return Cow::Borrowed(input);
    };

    let mut output = String::with_capacity(input.len());
    let mut copied = 0usize;
    let mut index = first_escape;
    while index < bytes.len() {
        let Some(offset) = memchr::memchr(0x1b, &bytes[index..]) else {
            break;
        };
        let escape = index + offset;
        if escape > copied {
            output.push_str(&input[copied..escape]);
        }
        let sequence_start = escape + 1;
        if sequence_start >= bytes.len() {
            copied = bytes.len();
            break;
        }
        index = match bytes[sequence_start] {
            b'[' => {
                // CSI: consume until the final byte in the 0x40..=0x7e range.
                let mut next = sequence_start + 1;
                while next < bytes.len() {
                    let byte = bytes[next];
                    next += 1;
                    if (b'@'..=b'~').contains(&byte) {
                        break;
                    }
                }
                next
            }
            b']' => {
                // OSC: terminated by BEL or ST (ESC backslash).
                let mut next = sequence_start + 1;
                while next < bytes.len() {
                    if bytes[next] == 0x07 {
                        next += 1;
                        break;
                    }
                    if bytes[next] == 0x1b && next + 1 < bytes.len() && bytes[next + 1] == b'\\' {
                        next += 2;
                        break;
                    }
                    next += 1;
                }
                next
            }
            _ => {
                // Drop ESC and the following scalar value.
                let char_len = input[sequence_start..]
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
                sequence_start + char_len
            }
        };
        copied = index;
    }
    if copied < input.len() {
        output.push_str(&input[copied..]);
    }
    Cow::Owned(output)
}

fn strong_anchor_regex() -> &'static Regex {
    static STRONG: OnceLock<Regex> = OnceLock::new();
    STRONG.get_or_init(|| {
        Regex::new(
            r"(?i:error\[E\d+\])|(?i:^error(?:\b|:))|\bERROR\b|\bTS\d{3,5}\b|(?i:Exception\b)",
        )
        .expect("valid strong error anchor regex")
    })
}

fn file_line_regex() -> &'static Regex {
    static FILE_LINE: OnceLock<Regex> = OnceLock::new();
    FILE_LINE.get_or_init(|| {
        Regex::new(r"(?:[A-Za-z]:)?(?:[^\s:]*[\\/])?[^\s:]*\.[A-Za-z][A-Za-z0-9]*:\d+(?::\d+)?")
            .expect("valid file:line regex")
    })
}

fn warning_regex() -> &'static Regex {
    static WARNING: OnceLock<Regex> = OnceLock::new();
    WARNING.get_or_init(|| {
        Regex::new(r"(?i:^\s*(?:npm\s+)?(?:warning|warn)(?:\[|:|\s|$))")
            .expect("valid warning regex")
    })
}

fn noise_regex() -> &'static Regex {
    static NOISE: OnceLock<Regex> = OnceLock::new();
    NOISE.get_or_init(|| {
        Regex::new(
            r"(?i:^\s*(?:compiling|checking|building|linking|finished|downloading|downloaded|fetching|fetched|extracting|extracted|unpacking|unpacked|resolving|updating|installing|running)\b)|^\s*%\s*total\b|^\s*(?:\[[^\]\r\n]*\]\s*)?\d{1,3}%\s*(?:\[[^\]\r\n]*\])?\s*$|\d{1,3}%\s*\[[^\]]*\]|\[\s*[#=*>.\- ]{4,}\s*\]|[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏]",
        )
        .expect("valid noise regex")
    })
}

fn warning_continuation_regex() -> &'static Regex {
    static CONTINUATION: OnceLock<Regex> = OnceLock::new();
    CONTINUATION.get_or_init(|| {
        Regex::new(r"^\s*(?:-->|\d+\s*\||\||=+|-{2,}|\^+|note:|help:)")
            .expect("valid warning continuation regex")
    })
}

fn is_warning_line(line: &str) -> bool {
    warning_regex().is_match(line)
}

fn is_warning_continuation(line: &str) -> bool {
    line.starts_with([' ', '\t']) || warning_continuation_regex().is_match(line)
}

fn is_noise_line(line: &str) -> bool {
    !line.trim().is_empty() && noise_regex().is_match(line)
}

fn is_strong_anchor(line: &str) -> bool {
    strong_anchor_regex().is_match(line)
}

fn is_anchor(line: &str, include_warnings: bool) -> bool {
    is_strong_anchor(line)
        || file_line_regex().is_match(line)
        || (include_warnings && is_warning_line(line))
}

fn normalize_line(raw: &str) -> String {
    let without_trailing = raw.trim_end_matches('\r');
    let last_segment = without_trailing
        .rsplit('\r')
        .next()
        .unwrap_or(without_trailing);
    last_segment.trim_end().to_string()
}

pub(crate) fn render_output(raw: &str, include_warnings: bool) -> String {
    let cleaned = strip_ansi(raw);
    let raw_lines: Vec<&str> = cleaned.as_ref().split('\n').collect();
    let mut lines: Vec<String> = Vec::new();
    let mut index = 0usize;

    while index < raw_lines.len() {
        let line = normalize_line(raw_lines[index]);
        index += 1;
        if is_noise_line(&line) {
            continue;
        }
        if !include_warnings && is_warning_line(&line) {
            while index < raw_lines.len() {
                let next = normalize_line(raw_lines[index]);
                if is_noise_line(&next) {
                    index += 1;
                    continue;
                }
                if next.trim().is_empty() {
                    index += 1;
                    break;
                }
                if is_warning_line(&next) {
                    index += 1;
                    continue;
                }
                if is_warning_continuation(&next) && !is_strong_anchor(&next) {
                    index += 1;
                    continue;
                }
                break;
            }
            continue;
        }
        if lines.last() == Some(&line) {
            continue;
        }
        lines.push(line);
    }

    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    if let Some(first) = lines.iter().position(|line| !line.trim().is_empty()) {
        lines.drain(..first);
    }
    if lines.is_empty() {
        return String::new();
    }

    let mut seen_anchors: HashSet<String> = HashSet::new();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        if !is_anchor(line, include_warnings) {
            continue;
        }
        if !seen_anchors.insert(line.clone()) {
            continue;
        }
        let start = line_index.saturating_sub(CONTEXT_LINES);
        let end = (line_index + CONTEXT_LINES).min(lines.len() - 1);
        if let Some(last) = ranges.last_mut() {
            if start <= last.1 + 1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        ranges.push((start, end));
    }

    if ranges.is_empty() {
        return format!("{}\n", lines.join("\n"));
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut groups: Vec<String> = Vec::new();
    for (start, end) in ranges {
        let group = trim_group(&lines[start..=end]);
        if group.is_empty() {
            continue;
        }
        if seen.insert(group.clone()) {
            groups.push(group);
        }
    }

    if groups.is_empty() {
        String::new()
    } else {
        format!("{}\n", groups.join("\n\n"))
    }
}

fn trim_group(lines: &[String]) -> String {
    let mut start = 0usize;
    let mut end = lines.len();
    while start < end && lines[start].trim().is_empty() {
        start += 1;
    }
    while end > start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    lines[start..end].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_sequences_without_allocating_clean_input() {
        let clean = strip_ansi("plain output");
        assert!(matches!(clean, Cow::Borrowed("plain output")));
        assert_eq!(clean, "plain output");

        let colored = strip_ansi("\x1b[31merror\x1b[0m: bad");
        assert!(matches!(colored, Cow::Owned(_)));
        assert_eq!(colored, "error: bad");

        let osc_bel = strip_ansi("\x1b]8;;https://example.com\x07link\x1b]8;;\x07");
        assert_eq!(osc_bel, "link");

        let osc_st = strip_ansi("a\x1b]0;title\x1b\\b");
        assert_eq!(osc_st, "ab");

        let unicode = strip_ansi("héllo \x1b[32m世界\x1b[0m");
        assert_eq!(unicode, "héllo 世界");

        let unknown = strip_ansi("a\x1b☃b");
        assert_eq!(unknown, "ab");
        assert_eq!(strip_ansi("a\x1b").as_ref(), "a");
        assert_eq!(strip_ansi("a\x1b[31").as_ref(), "a");
        assert_eq!(strip_ansi("a\x1b]0;unterminated").as_ref(), "a");
    }

    #[test]
    fn recognizes_actionable_anchors() {
        for line in [
            "error[E0308]: mismatched types",
            "ERROR: build failed",
            "src/app.ts(3,1): error TS2307: Cannot find module",
            "Exception in thread \"main\" java.lang.NullPointerException",
            "src/main.rs:12:5: expected expression",
        ] {
            assert!(is_anchor(line, false), "should anchor: {line}");
        }
        for line in [
            "normal output",
            "warning: unused variable",
            "12:34:56 timer tick",
            "finished in 1.2s",
        ] {
            assert!(!is_anchor(line, false), "should not anchor: {line}");
        }
    }

    #[test]
    fn filters_noise_progress_and_warning_blocks() {
        let raw = "\x1b[32mDownloading package.tar.gz\x1b[0m\n\
[=====>    ] 50%\r[==========] 100%\n\
Compiling demo v0.1.0\n\
warning: unused variable: `x`\n\
  --> src/main.rs:2:9\n\
  |\n\
2 |     let x = 1;\n\
  |         ^ help: remove this\n\n\
error[E0308]: mismatched types\n\
 --> src/main.rs:10:5\n\
  |\n\
10 |     let y: u32 = \"no\";\n\
   |                  ^^^^ expected u32\n";
        let rendered = render_output(raw, false);
        assert!(
            rendered.contains("error[E0308]: mismatched types"),
            "{rendered}"
        );
        assert!(rendered.contains("src/main.rs:10:5"), "{rendered}");
        assert!(!rendered.contains("Downloading"), "{rendered}");
        assert!(!rendered.contains("Compiling"), "{rendered}");
        assert!(!rendered.contains("50%"), "{rendered}");
        assert!(!rendered.contains("warning:"), "{rendered}");
        assert!(!rendered.contains("src/main.rs:2:9"), "{rendered}");
    }

    #[test]
    fn includes_warning_blocks_with_warnings_flag() {
        let raw = "warning: unused variable: `x`\n --> src/main.rs:2:9\n  |\n2 | let x = 1;\n\nerror[E0308]: bad\n";
        let rendered = render_output(raw, true);
        assert!(rendered.contains("warning: unused variable"), "{rendered}");
        assert!(rendered.contains("src/main.rs:2:9"), "{rendered}");
        assert!(rendered.contains("error[E0308]: bad"), "{rendered}");
    }

    #[test]
    fn groups_dedupes_and_includes_two_context_lines() {
        let raw = "before1\nbefore2\nbefore3\nerror[E0308]: dup\nmid1\nmid2\n\
other1\nother2\nother3\nerror[E0308]: dup\nend1\nend2\n";
        let rendered = render_output(raw, false);
        assert_eq!(
            rendered.matches("error[E0308]: dup").count(),
            1,
            "{rendered}"
        );
        assert!(!rendered.contains("before1"), "{rendered}");
        assert!(rendered.contains("before2"), "{rendered}");
        assert!(rendered.contains("before3"), "{rendered}");
        assert!(rendered.contains("mid1"), "{rendered}");
        assert!(rendered.contains("mid2"), "{rendered}");
        assert!(!rendered.contains("end1"), "{rendered}");
    }

    #[test]
    fn falls_back_to_filtered_output_when_no_anchors() {
        let rendered = render_output("Downloading x\nhello world\n", false);
        assert_eq!(rendered, "hello world\n");
    }

    #[test]
    fn splits_disjoint_groups_and_removes_crlf() {
        let raw = "error one\r\nline one\r\nline two\r\nline three\r\nline four\r\nline five\r\nerror two\r\nlast\r\n";
        let rendered = render_output(raw, false);
        assert_eq!(
            rendered,
            "error one\nline one\nline two\n\nline four\nline five\nerror two\nlast\n"
        );
        assert!(!rendered.contains('\r'), "{rendered:?}");
    }

    #[test]
    fn rejects_empty_command() {
        let result = run(crate::cli::ErrArgs {
            warnings: false,
            command: Vec::new(),
        });
        assert_eq!(result.unwrap_err(), "err requires a command after --");
    }

    #[cfg(windows)]
    #[test]
    fn runs_command_and_preserves_exit_code() {
        let command = vec![
            "cmd".to_string(),
            "/C".to_string(),
            "echo out & echo err 1>&2 & exit /b 7".to_string(),
        ];
        let (output, code) = run_command(&command).unwrap();
        assert_eq!(code, 7);
        assert!(output.contains("out"), "{output}");
        assert!(output.contains("err"), "{output}");
    }

    #[cfg(unix)]
    #[test]
    fn runs_command_and_preserves_exit_code() {
        let command = vec![
            "sh".to_string(),
            "-c".to_string(),
            "echo out; echo err >&2; exit 7".to_string(),
        ];
        let (output, code) = run_command(&command).unwrap();
        assert_eq!(code, 7);
        assert!(output.contains("out"), "{output}");
        assert!(output.contains("err"), "{output}");
    }
}
