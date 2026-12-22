//! `ripseek report`: generate a safe, redacted bug report draft and a
//! prefilled GitHub issue URL. This command only prints to stdout; it never
//! posts or otherwise touches the network.

use crate::cli::ReportArgs;
use regex::Regex;
use std::env;
use std::io::{self, Write};
use std::sync::OnceLock;

/// Base URL for prefilled GitHub issues.
pub const ISSUE_URL_BASE: &str = "https://github.com/vinit-s-shinde/ripseek/issues/new";

/// One-line guidance shown when an error may indicate a ripseek defect.
pub const REPORT_ERROR_HINT: &str = "hint: if this looks like a ripseek bug, run `ripseek report --command \"<cmd>\" --error \"<error>\"` for a redacted draft, then ask the user before opening an issue.";

const MAX_COMMAND_CHARS: usize = 500;
const MAX_ERROR_CHARS: usize = 4000;
const MAX_NOTES_CHARS: usize = 2000;
const MAX_TITLE_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReportDraft {
    title: String,
    body: String,
    url: String,
    version: &'static str,
    os: &'static str,
    arch: &'static str,
}

/// Entry point for `ripseek report`.
pub fn run(args: ReportArgs) -> Result<(), String> {
    let draft = build_draft(&args);
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if args.json {
        writeln!(out, "{}", render_json(&draft))
            .map_err(|err| format!("failed to write output: {err}"))?;
    } else {
        write!(out, "{}", render_markdown(&draft))
            .map_err(|err| format!("failed to write output: {err}"))?;
    }
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))
}

/// Render a bug report draft as JSON or Markdown without touching stdout.
pub fn report_text(args: &ReportArgs) -> String {
    let draft = build_draft(args);
    if args.json {
        render_json(&draft)
    } else {
        render_markdown(&draft)
    }
}

fn build_draft(args: &ReportArgs) -> ReportDraft {
    let command = args
        .command
        .as_deref()
        .map(|raw| truncate_chars(&redact(raw.trim()), MAX_COMMAND_CHARS))
        .unwrap_or_default();
    let error = args
        .error
        .as_deref()
        .map(|raw| truncate_chars(&redact(raw.trim()), MAX_ERROR_CHARS))
        .unwrap_or_default();
    let notes = args
        .notes
        .as_deref()
        .map(|raw| truncate_chars(&redact(raw.trim()), MAX_NOTES_CHARS))
        .unwrap_or_default();

    let version = env!("CARGO_PKG_VERSION");
    let os = env::consts::OS;
    let arch = env::consts::ARCH;
    let title = build_title(version, &error, &command);
    let body = build_body(version, os, arch, &command, &error, &notes);
    let url = format!(
        "{ISSUE_URL_BASE}?title={}&body={}",
        percent_encode(&title),
        percent_encode(&body)
    );

    ReportDraft {
        title,
        body,
        url,
        version,
        os,
        arch,
    }
}

fn build_title(version: &str, error: &str, command: &str) -> String {
    let base = format!("[ai-agent] ripseek {version} bug report");
    let detail = error
        .lines()
        .chain(command.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    if detail.is_empty() {
        return base;
    }
    let detail = truncate_plain(&detail, MAX_TITLE_CHARS.saturating_sub(base.len() + 2));
    if detail.is_empty() {
        base
    } else {
        format!("{base}: {detail}")
    }
}

fn build_body(
    version: &str,
    os: &str,
    arch: &str,
    command: &str,
    error: &str,
    notes: &str,
) -> String {
    let mut body = String::new();
    body.push_str(
        "## Summary\n\n<!-- One or two sentences describing what went wrong and what you expected. -->\n\n",
    );
    body.push_str("## Environment\n\n");
    body.push_str(&format!("- ripseek version: {version}\n"));
    body.push_str(&format!("- OS: {os}\n"));
    body.push_str(&format!("- Architecture: {arch}\n"));

    body.push_str("\n## Command\n\n");
    if command.is_empty() {
        body.push_str("_Not provided._\n");
    } else {
        push_fenced(&mut body, "text", command);
    }

    body.push_str("\n## Error / observed behavior\n\n");
    if error.is_empty() {
        body.push_str("_Not provided._\n");
    } else {
        push_fenced(&mut body, "text", error);
    }

    body.push_str("\n## Additional context\n\n");
    if notes.is_empty() {
        body.push_str("_Not provided._\n");
    } else {
        body.push_str(notes);
        body.push('\n');
    }

    body.push_str(
        "\n## Safety checklist\n\n\
- [ ] This is a real bug (panic, broken JSON contract, wrong AST result/edit, or severe slowdown).\n\
- [ ] I removed secrets, private source code, and personal paths.\n\
- [ ] I asked the human developer for permission before opening this issue.\n",
    );
    body
}

fn push_fenced(body: &mut String, info: &str, content: &str) {
    let safe = content.replace("```", "'''");
    body.push_str("```");
    body.push_str(info);
    body.push('\n');
    body.push_str(&safe);
    if !safe.ends_with('\n') {
        body.push('\n');
    }
    body.push_str("```\n");
}

fn render_markdown(draft: &ReportDraft) -> String {
    format!(
        "# {}\n\n> Draft only: nothing was submitted. Review the redacted details and ask the human before opening an issue.\n\n{}\n## Prefilled GitHub issue URL\n\n{}\n",
        draft.title, draft.body, draft.url
    )
}

fn render_json(draft: &ReportDraft) -> String {
    serde_json::json!({
        "type": "report",
        "title": draft.title,
        "body": draft.body,
        "url": draft.url,
        "version": draft.version,
        "os": draft.os,
        "arch": draft.arch,
    })
    .to_string()
}

/// Redact tokens, credentials, private keys, and home directory paths.
pub fn redact(input: &str) -> String {
    let homes: Vec<String> = ["HOME", "USERPROFILE"]
        .into_iter()
        .filter_map(|key| env::var(key).ok())
        .filter(|home| home.len() > 1)
        .collect();
    let home_refs: Vec<&str> = homes.iter().map(String::as_str).collect();
    redact_with_homes(input, &home_refs)
}

fn redact_with_homes(input: &str, homes: &[&str]) -> String {
    let mut text = private_key_regex()
        .replace_all(input, "[REDACTED_PRIVATE_KEY]")
        .into_owned();
    text = bearer_regex()
        .replace_all(&text, "Bearer [REDACTED]")
        .into_owned();
    text = github_token_regex()
        .replace_all(&text, "[REDACTED_TOKEN]")
        .into_owned();
    text = aws_key_regex()
        .replace_all(&text, "[REDACTED_AWS_KEY]")
        .into_owned();
    text = google_key_regex()
        .replace_all(&text, "[REDACTED_API_KEY]")
        .into_owned();
    text = assignment_regex()
        .replace_all(&text, "${1}${2}[REDACTED]")
        .into_owned();
    text = flag_secret_regex()
        .replace_all(&text, "${1}[REDACTED]")
        .into_owned();
    text = query_secret_regex()
        .replace_all(&text, "${1}[REDACTED]")
        .into_owned();

    // Replace the real home directory first, then common home path shapes.
    for home in homes {
        let trimmed = home.trim_end_matches(['\\', '/']);
        if trimmed.len() <= 1 {
            continue;
        }
        for variant in [
            trimmed.to_string(),
            trimmed.replace('\\', "/"),
            trimmed.replace('/', "\\"),
        ] {
            if variant.is_empty() {
                continue;
            }
            let pattern = format!("(?i){}", regex::escape(&variant));
            if let Ok(regex) = Regex::new(&pattern) {
                text = regex.replace_all(&text, "~").into_owned();
            }
        }
    }
    home_path_regex().replace_all(&text, "~").into_owned()
}

fn private_key_regex() -> &'static Regex {
    static PRIVATE_KEY: OnceLock<Regex> = OnceLock::new();
    PRIVATE_KEY.get_or_init(|| {
        Regex::new(
            r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
        )
        .expect("valid private key regex")
    })
}

fn bearer_regex() -> &'static Regex {
    static BEARER: OnceLock<Regex> = OnceLock::new();
    BEARER.get_or_init(|| {
        Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]+").expect("valid bearer regex")
    })
}

fn github_token_regex() -> &'static Regex {
    static GITHUB_TOKEN: OnceLock<Regex> = OnceLock::new();
    GITHUB_TOKEN.get_or_init(|| {
        Regex::new(r"(?i)\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b")
            .expect("valid token regex")
    })
}

fn aws_key_regex() -> &'static Regex {
    static AWS_KEY: OnceLock<Regex> = OnceLock::new();
    AWS_KEY.get_or_init(|| Regex::new(r"\bAKIA[0-9A-Z]{16}\b").expect("valid AWS key regex"))
}

fn google_key_regex() -> &'static Regex {
    static GOOGLE_KEY: OnceLock<Regex> = OnceLock::new();
    GOOGLE_KEY
        .get_or_init(|| Regex::new(r"\bAIza[0-9A-Za-z_-]{30,}\b").expect("valid Google key regex"))
}

fn assignment_regex() -> &'static Regex {
    static ASSIGNMENT: OnceLock<Regex> = OnceLock::new();
    ASSIGNMENT.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(api[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token|token|password|passwd|secret|authorization)\b(\s*[:=]\s*)("[^"]*"|'[^']*'|[^\s"',;]+)"#,
        )
        .expect("valid assignment regex")
    })
}

fn flag_secret_regex() -> &'static Regex {
    static FLAG_SECRET: OnceLock<Regex> = OnceLock::new();
    FLAG_SECRET.get_or_init(|| {
        Regex::new(r"(?i)(--?(?:token|password|passwd|secret|api[-_]?key|auth[-_]?token)\s+)(\S+)")
            .expect("valid flag regex")
    })
}

fn query_secret_regex() -> &'static Regex {
    static QUERY_SECRET: OnceLock<Regex> = OnceLock::new();
    QUERY_SECRET.get_or_init(|| {
        Regex::new(r"(?i)([?&](?:token|key|secret|password|api_key)=)([^&#\s]+)")
            .expect("valid query regex")
    })
}

fn home_path_regex() -> &'static Regex {
    static HOME_PATH: OnceLock<Regex> = OnceLock::new();
    HOME_PATH.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:[A-Z]:[\\/]Users[\\/][^\\/\s"'<>]+|/Users/[^/\s"'<>]+|/home/[^/\s"'<>]+)"#,
        )
        .expect("valid home path regex")
    })
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    let mut truncated: String = input.chars().take(max_chars).collect();
    truncated.push_str("\n... [truncated]");
    truncated
}

fn truncate_plain(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    let mut truncated: String = input.chars().take(max_chars).collect();
    truncated.push_str("...");
    truncated
}

fn percent_encode(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_hint_points_to_redacted_draft_and_requires_permission() {
        assert!(REPORT_ERROR_HINT.contains("ripseek report"));
        assert!(REPORT_ERROR_HINT.contains("redacted draft"));
        assert!(REPORT_ERROR_HINT.contains("ask the user before opening an issue"));
    }

    fn fake_private_key() -> String {
        [
            "-----BE",
            "GIN RSA ",
            "PRIVATE KEY-----\nMIIEowIBAAKCAQEAtest\n-----END RSA ",
            "PRIVATE KEY-----",
        ]
        .concat()
    }

    #[test]
    fn redacts_tokens_keys_and_authorization() {
        let github = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4");
        let aws = format!("{}{}", "AKIA", "IOSFODNN7EXAMPLE");
        let google = format!("{}{}", "AIza", "SyA1234567890abcdefghijklmnopqrstuv");
        let bearer = format!("{} {}", "Bearer", "abc123.def456");
        let private_key = fake_private_key();
        let input = format!(
            "cmd --token={github} {aws} {google} Authorization: {bearer} token=hunter2\n{private_key}"
        );

        let redacted = redact_with_homes(&input, &[]);
        assert!(!redacted.contains(&github), "{redacted}");
        assert!(!redacted.contains(&aws), "{redacted}");
        assert!(!redacted.contains(&google), "{redacted}");
        assert!(!redacted.contains("abc123.def456"), "{redacted}");
        assert!(!redacted.contains("hunter2"), "{redacted}");
        assert!(!redacted.contains("MIIEowIBAAKCAQEAtest"), "{redacted}");
        assert!(redacted.contains("cmd --token=[REDACTED]"), "{redacted}");
        assert!(redacted.contains("[REDACTED_AWS_KEY]"), "{redacted}");
        assert!(redacted.contains("[REDACTED_API_KEY]"), "{redacted}");
        assert!(redacted.contains("Authorization: [REDACTED]"), "{redacted}");
        assert!(redacted.contains("[REDACTED_PRIVATE_KEY]"), "{redacted}");
    }

    #[test]
    fn redacts_home_paths_and_secret_flags() {
        let windows_input = r"C:\Users\alice\project\src\main.rs --password hunter2";
        let redacted = redact_with_homes(windows_input, &[r"C:\Users\alice"]);
        assert!(!redacted.contains("alice"), "{redacted}");
        assert!(!redacted.contains("hunter2"), "{redacted}");
        assert!(redacted.starts_with(r"~\project\src\main.rs"), "{redacted}");

        let unix_input = "/home/bob/work/app.py?token=abc123&x=1";
        let redacted = redact_with_homes(unix_input, &["/home/bob"]);
        assert!(!redacted.contains("bob"), "{redacted}");
        assert!(!redacted.contains("abc123"), "{redacted}");
        assert!(redacted.starts_with("~/work/app.py"), "{redacted}");
    }

    #[test]
    fn builds_redacted_draft_with_prefilled_url() {
        let github = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4");
        let args = ReportArgs {
            command: Some(format!(
                r"ripseek -a --token {github} C:\Users\alice\private\app.rs"
            )),
            error: Some(format!(
                "thread 'main' panicked at C:\\Users\\alice\\app.rs: {github}"
            )),
            notes: Some("timing: 1200 ms; OS: windows".to_string()),
            json: false,
        };
        let draft = build_draft(&args);
        assert!(draft.body.contains(draft.version), "{}", draft.body);
        assert!(draft.body.contains(draft.os), "{}", draft.body);
        assert!(draft.body.contains(draft.arch), "{}", draft.body);
        assert!(draft.body.contains("timing: 1200 ms"), "{}", draft.body);
        assert!(!draft.body.contains(&github), "{}", draft.body);
        assert!(!draft.body.contains("alice"), "{}", draft.body);
        assert!(!draft.title.contains(&github), "{}", draft.title);
        assert!(draft.url.starts_with(ISSUE_URL_BASE), "{}", draft.url);
        assert!(draft.url.contains("title="), "{}", draft.url);
        assert!(draft.url.contains("body="), "{}", draft.url);
        assert!(!draft.url.contains(&github), "{}", draft.url);

        let markdown = render_markdown(&draft);
        assert!(markdown.contains("Draft only: nothing was submitted."));
        assert!(markdown.contains("## Prefilled GitHub issue URL"));
        assert!(markdown.contains(&draft.url));
    }

    #[test]
    fn json_record_has_safe_metadata_fields() {
        let args = ReportArgs {
            command: Some("ripseek --json needle .".to_string()),
            error: Some("broken JSON output".to_string()),
            notes: None,
            json: true,
        };
        let draft = build_draft(&args);
        let record: serde_json::Value =
            serde_json::from_str(&render_json(&draft)).expect("valid JSON report");
        assert_eq!(record["type"], "report");
        assert_eq!(record["version"], draft.version);
        assert_eq!(record["os"], draft.os);
        assert_eq!(record["arch"], draft.arch);
        assert_eq!(record["title"], draft.title);
        assert_eq!(record["body"], draft.body);
        assert_eq!(record["url"], draft.url);
    }

    #[test]
    fn truncates_long_inputs_on_char_boundaries() {
        let long_error = "😀".repeat(MAX_ERROR_CHARS + 25);
        let args = ReportArgs {
            command: None,
            error: Some(long_error),
            notes: None,
            json: false,
        };
        let draft = build_draft(&args);
        assert!(draft.body.contains("... [truncated]"), "{}", draft.body);
        assert!(draft.title.chars().count() <= MAX_TITLE_CHARS + 5);
    }

    #[test]
    fn percent_encoding_handles_url_reserved_characters() {
        assert_eq!(percent_encode("a b&c=d#e"), "a%20b%26c%3Dd%23e");
        assert_eq!(percent_encode("safe-._~09AZ"), "safe-._~09AZ");
    }
}
