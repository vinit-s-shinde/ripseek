mod common;

use common::{json_lines, stderr, stdout, TestDir};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const ISSUE_URL_BASE: &str = "https://github.com/vinit-s-shinde/ripseek/issues/new";

fn ripseek_with_home(dir: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ripseek"))
        .current_dir(dir)
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run ripseek")
}

fn fake_github_token() -> String {
    format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4")
}

fn fake_aws_key() -> String {
    format!("{}{}", "AKIA", "IOSFODNN7EXAMPLE")
}

fn fake_google_key() -> String {
    format!("{}{}", "AIza", "SyA1234567890abcdefghijklmnopqrstuv")
}

fn fake_private_key() -> String {
    [
        "-----BE",
        "GIN RSA ",
        "PRIVATE KEY-----",
        "\nMIIEowIBAAKCAQEAc2VjcmV0\n",
        "-----END RSA ",
        "PRIVATE KEY-----",
    ]
    .concat()
}

#[test]
fn report_prints_safe_markdown_draft_and_prefilled_url() {
    let dir = TestDir::new();
    let home = dir.path().join("secret-home");
    fs::create_dir_all(&home).expect("create fake home");
    let project_file = home.join("project/src/main.rs");
    let token = fake_github_token();
    let command = format!("ripseek -a --token {token} {}", project_file.display());
    let error = format!(
        "thread 'main' panicked at {}: broken JSON output",
        project_file.display()
    );

    let output = ripseek_with_home(
        dir.path(),
        &home,
        &[
            "report",
            "--command",
            &command,
            "--error",
            &error,
            "--notes",
            "timing: 120ms; looked in /home/alice/work/app.py",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));

    let out = stdout(&output);
    for expected in [
        "Draft only: nothing was submitted.",
        "## Environment",
        "- ripseek version: ",
        "- OS: ",
        "- Architecture: ",
        "## Command",
        "## Error / observed behavior",
        "timing: 120ms",
        "## Prefilled GitHub issue URL",
        ISSUE_URL_BASE,
        "[REDACTED]",
        "broken JSON output",
        "main.rs",
    ] {
        assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
    }

    assert!(!out.contains(&token), "{out}");
    assert!(!out.contains("secret-home"), "{out}");
    assert!(!out.contains("alice"), "{out}");
    assert!(!out.contains("/home/alice"), "{out}");
    assert!(
        out.contains('#') && out.contains("[ai-agent] ripseek"),
        "{out}"
    );
    assert!(
        out.contains('~'),
        "home path should be replaced with ~: {out}"
    );

    let url_line = out
        .lines()
        .find(|line| line.starts_with(ISSUE_URL_BASE))
        .unwrap_or_else(|| panic!("missing prefilled URL in:\n{out}"));
    assert!(
        url_line.starts_with(&format!("{ISSUE_URL_BASE}?title=")),
        "{url_line}"
    );
    assert!(url_line.contains("&body="), "{url_line}");
    assert!(!url_line.contains(&token), "{url_line}");
    assert!(!url_line.contains("secret-home"), "{url_line}");
}

#[test]
fn report_json_is_single_record_and_feedback_alias_works() {
    let dir = TestDir::new();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).expect("create fake home");
    let token = fake_github_token();
    let command = format!("ripseek --json --token {token} needle .");

    let output = ripseek_with_home(
        dir.path(),
        &home,
        &[
            "report",
            "--command",
            &command,
            "--error",
            "broken JSON output",
            "--notes",
            "timing 120ms",
            "--json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    assert_eq!(stdout(&output).lines().count(), 1, "{}", stdout(&output));

    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record["type"], "report");
    assert_eq!(record["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(record["os"], std::env::consts::OS);
    assert_eq!(record["arch"], std::env::consts::ARCH);

    let title = record["title"].as_str().expect("title string");
    assert!(title.starts_with("[ai-agent] ripseek"), "{title}");
    assert!(title.contains("broken JSON output"), "{title}");
    assert!(!title.contains(&token), "{title}");

    let body = record["body"].as_str().expect("body string");
    assert!(body.contains("ripseek version: "), "{body}");
    assert!(body.contains("OS: "), "{body}");
    assert!(body.contains("Architecture: "), "{body}");
    assert!(body.contains("broken JSON output"), "{body}");
    assert!(body.contains("timing 120ms"), "{body}");
    assert!(
        body.contains("ripseek --json --token [REDACTED] needle ."),
        "{body}"
    );
    assert!(body.contains("[REDACTED]"), "{body}");
    assert!(!body.contains(&token), "{body}");

    let url = record["url"].as_str().expect("url string");
    assert!(
        url.starts_with(&format!("{ISSUE_URL_BASE}?title=")),
        "{url}"
    );
    assert!(url.contains("&body="), "{url}");
    assert!(url.contains("%5BREDACTED%5D"), "{url}");
    assert!(!url.contains(&token), "{url}");

    let alias = ripseek_with_home(dir.path(), &home, &["feedback", "--json"]);
    assert!(alias.status.success(), "stderr: {}", stderr(&alias));
    let alias_records = json_lines(&alias);
    assert_eq!(alias_records.len(), 1);
    assert_eq!(alias_records[0]["type"], "report");
    let alias_body = alias_records[0]["body"].as_str().expect("alias body");
    assert!(alias_body.contains("_Not provided._"), "{alias_body}");
}

#[test]
fn report_redacts_runtime_credentials_and_truncates_long_error() {
    let dir = TestDir::new();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).expect("create fake home");
    let github = fake_github_token();
    let aws = fake_aws_key();
    let google = fake_google_key();
    let private_key = fake_private_key();
    let bearer_value = format!("{}{}", "abc123", ".def456");
    let long_tail = "z".repeat(4200);
    let error = format!(
        "raw {github} aws={aws} google={google}\napi_key=plainsecret\n--password hunter2\n?token=querysecret\nretry with Bearer {bearer_value}\n{private_key}\n{long_tail}"
    );

    let output = ripseek_with_home(dir.path(), &home, &["report", "--error", &error, "--json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    let title = record["title"].as_str().expect("title");
    let body = record["body"].as_str().expect("body");
    let url = record["url"].as_str().expect("url");

    for raw in [
        &github,
        &aws,
        &google,
        &bearer_value,
        &private_key,
        &"plainsecret".to_string(),
        &"hunter2".to_string(),
        &"querysecret".to_string(),
    ] {
        assert!(!body.contains(raw), "raw secret leaked into body:\n{body}");
        assert!(
            !title.contains(raw),
            "raw secret leaked into title:\n{title}"
        );
        assert!(!url.contains(raw), "raw secret leaked into url:\n{url}");
    }
    assert!(!body.contains("MIIEowIBAAKCAQEAc2VjcmV0"), "{body}");

    for marker in [
        "[REDACTED_TOKEN]",
        "[REDACTED_AWS_KEY]",
        "[REDACTED_API_KEY]",
        "Bearer [REDACTED]",
        "[REDACTED_PRIVATE_KEY]",
        "... [truncated]",
    ] {
        assert!(body.contains(marker), "missing {marker:?} in:\n{body}");
    }
    assert!(!body.contains(&long_tail), "long error was not truncated");
}

#[test]
fn report_timings_accepts_allowlisted_json_pairs_and_file_metadata() {
    let dir = TestDir::new();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).expect("create fake home");

    let inline = format!(
        concat!(
            r#"{{"stages":{{"open_ms":12.5,"graph_ms":-2,"save_index_ms":10000000000000}},"#,
            r#""counters":{{"indexed_files":3}},"symbols":7,"total_ms":40,"unknown":10,"#,
            r#""leaked":"{}"}}"#
        ),
        fake_github_token()
    );
    let output = ripseek_with_home(
        dir.path(),
        &home,
        &[
            "report",
            "--error",
            "slow search",
            "--timings",
            &inline,
            "--json",
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    let timings = &record["timings"];
    assert_eq!(
        timings["stages"]["open_ms"].as_f64(),
        Some(12.5),
        "{timings}"
    );
    assert_eq!(
        timings["stages"]["total_ms"].as_f64(),
        Some(40.0),
        "{timings}"
    );
    assert_eq!(
        timings["counters"]["indexed_files"].as_f64(),
        Some(3.0),
        "{timings}"
    );
    assert_eq!(
        timings["counters"]["symbols"].as_f64(),
        Some(7.0),
        "{timings}"
    );
    assert!(timings["stages"].get("graph_ms").is_none(), "{timings}");
    assert!(
        timings["stages"].get("save_index_ms").is_none(),
        "{timings}"
    );
    assert!(timings.get("unknown").is_none(), "{timings}");
    assert!(timings.get("leaked").is_none(), "{timings}");
    let body = record["body"].as_str().expect("body");
    assert!(body.contains("## Timing metadata"), "{body}");
    assert!(body.contains("### Stages"), "{body}");
    assert!(body.contains("### Counters"), "{body}");
    assert!(body.contains("- open_ms: 12.5 ms"), "{body}");
    assert!(body.contains("- total_ms: 40 ms"), "{body}");
    assert!(body.contains("- indexed_files: 3"), "{body}");
    assert!(body.contains("- symbols: 7"), "{body}");
    assert!(!body.contains("unknown"), "{body}");
    assert!(!body.contains("ghp_"), "{body}");
    assert!(!record["url"].as_str().unwrap().contains("ghp_"));

    let markdown = ripseek_with_home(
        dir.path(),
        &home,
        &["report", "--error", "slow search", "--timings", &inline],
    );
    assert!(markdown.status.success(), "stderr: {}", stderr(&markdown));
    assert!(stderr(&markdown).is_empty(), "{}", stderr(&markdown));
    let text = stdout(&markdown);
    assert!(text.contains("## Timing metadata"), "{text}");
    assert!(text.contains("### Stages"), "{text}");
    assert!(text.contains("### Counters"), "{text}");
    assert!(text.contains("- open_ms: 12.5 ms"), "{text}");
    assert!(text.contains("- indexed_files: 3"), "{text}");
    assert!(!text.contains("ghp_"), "{text}");

    let pairs = concat!(
        "open_ms=5.5ms,indexed_files=2;unknown=1;api_key=plainsecret;",
        "disk_parses=-3;graph_ms=1e13;stages.total_ms=9ms;counters.fallbacks=1"
    );
    let pair_output = ripseek_with_home(
        dir.path(),
        &home,
        &["report", "--error", "slow", "--timings", pairs, "--json"],
    );
    assert!(pair_output.status.success(), "{}", stderr(&pair_output));
    let pair_records = json_lines(&pair_output);
    let pair_record = &pair_records[0];
    let timings = &pair_record["timings"];
    assert_eq!(
        timings["stages"]["open_ms"].as_f64(),
        Some(5.5),
        "{timings}"
    );
    assert_eq!(
        timings["stages"]["total_ms"].as_f64(),
        Some(9.0),
        "{timings}"
    );
    assert_eq!(
        timings["counters"]["indexed_files"].as_f64(),
        Some(2.0),
        "{timings}"
    );
    assert_eq!(
        timings["counters"]["fallbacks"].as_f64(),
        Some(1.0),
        "{timings}"
    );
    assert!(timings["stages"].get("graph_ms").is_none(), "{timings}");
    assert!(
        timings["counters"].get("disk_parses").is_none(),
        "{timings}"
    );
    assert!(timings.get("unknown").is_none(), "{timings}");
    assert!(!pair_record["body"]
        .as_str()
        .unwrap()
        .contains("plainsecret"));
    assert!(!pair_record["body"].as_str().unwrap().contains("api_key"));

    let timings_file = dir.path().join("timings.json");
    fs::write(
        &timings_file,
        r#"{"timings":{"stages":{"work_ms":4},"counters":{"fallbacks":2}}}"#,
    )
    .expect("write timings file");
    let file_arg = format!("@{}", timings_file.display());
    let file_output = ripseek_with_home(
        dir.path(),
        &home,
        &[
            "report",
            "--error",
            "slow search",
            "--timings",
            &file_arg,
            "--json",
        ],
    );
    assert!(file_output.status.success(), "{}", stderr(&file_output));
    let file_records = json_lines(&file_output);
    let timings = &file_records[0]["timings"];
    assert_eq!(
        timings["stages"]["work_ms"].as_f64(),
        Some(4.0),
        "{timings}"
    );
    assert_eq!(
        timings["counters"]["fallbacks"].as_f64(),
        Some(2.0),
        "{timings}"
    );

    let empty_output = ripseek_with_home(
        dir.path(),
        &home,
        &[
            "report",
            "--error",
            "ordinary report",
            "--timings",
            "unknown=1,secret=plainsecret",
            "--json",
        ],
    );
    assert!(empty_output.status.success(), "{}", stderr(&empty_output));
    let empty_records = json_lines(&empty_output);
    let empty_record = &empty_records[0];
    assert!(empty_record.get("timings").is_none(), "{empty_record}");
    let empty_body = empty_record["body"].as_str().unwrap();
    assert!(!empty_body.contains("Timing metadata"), "{empty_body}");
    assert!(!empty_body.contains("plainsecret"), "{empty_body}");
}
