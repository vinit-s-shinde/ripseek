mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::{json, Value};
use std::fs;
use std::time::Instant;

fn report(dir: &TestDir, args: &[&str]) -> Value {
    let output = ripseek(dir.path(), args);
    assert!(output.status.success(), "{}", stderr(&output));
    let mut records = json_lines(&output);
    assert_eq!(records.len(), 1);
    records.pop().unwrap()
}

fn without_load_timings(mut stats: Value) -> Value {
    if let Some(health) = stats.get_mut("health").and_then(Value::as_object_mut) {
        health.remove("archive_load_ms");
        health.remove("metadata_load_ms");
    }
    stats
}

#[test]
fn both_entry_points_count_live_files_without_an_index() {
    let dir = TestDir::new();
    dir.write("lib.RS", "fn f() {}\r\n\r\n// comment");
    dir.write("empty.rs", "");
    dir.write("README.md", "# Header\n");
    dir.write("Makefile", "all:\n\t\n");
    dir.write("tool.ps1", "# PowerShell\n");
    dir.write("binary.dat", b"header\n\0");
    dir.write(".ignore", "ignored.yml\n");
    dir.write("ignored.yml", "name: ignored\n");
    let indexed = report(&dir, &["index", ".", "--loc", "--json"]);
    assert_eq!(
        indexed,
        report(&dir, &["-c", r"\S", ".", "--loc", "--json"])
    );
    assert_eq!(
        indexed,
        json!({
            "type": "loc",
            "extensions": {
                "rs": {"files": 2, "code": 2, "blank": 1, "total": 3},
                "md": {"files": 1, "code": 1, "blank": 0, "total": 1},
                "ps1": {"files": 1, "code": 1, "blank": 0, "total": 1},
                "(no extension)": {"files": 1, "code": 1, "blank": 1, "total": 2}
            },
            "total": {"files": 5, "code": 5, "blank": 2, "total": 7}
        })
    );
    assert!(!dir.path().join(".ripseek").exists());

    let filtered = report(
        &dir,
        &[
            "-c",
            "unused",
            "--loc",
            "--json",
            "-t",
            "rust",
            "--threads",
            "1",
        ],
    );
    assert_eq!(filtered["total"], indexed["extensions"]["rs"]);
    let text = stdout(&ripseek(dir.path(), &["index", "--loc"]));
    assert_eq!(
        text.lines()
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>(),
        ["Extension", "Files", "Code", "Blank", "Total"]
    );
}

#[test]
fn index_loc_leaves_existing_state_intact_and_counts_live_edits() {
    let dir = TestDir::new();
    dir.write("lib.rs", "fn f() {}\n");
    let built = ripseek(dir.path(), &["index", "."]);
    assert!(built.status.success(), "{}", stderr(&built));
    let index = dir.path().join(".ripseek/index.bin");
    let before = fs::read(&index).unwrap();
    let modified = fs::metadata(&index).unwrap().modified().unwrap();
    let stats = without_load_timings(report(&dir, &["index", "--stats", "--json"]));

    dir.write("lib.rs", "fn f() {}\n\nfn g() {}\n");
    dir.write("settings.json", "{}\n");
    let loc = report(&dir, &["index", "--loc", "--json"]);
    assert_eq!(
        loc["total"],
        json!({"files": 2, "code": 3, "blank": 1, "total": 4})
    );
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::metadata(&index).unwrap().modified().unwrap(), modified);
    assert_eq!(
        without_load_timings(report(&dir, &["index", "--stats", "--json"])),
        stats
    );
}

#[test]
fn cached_loc_reuses_snapshot_until_explicit_refresh() {
    let dir = TestDir::new();
    dir.write("lib.rs", "fn f() {}\n\n");
    dir.write("README.md", "# Heading\n");
    let live = ["index", "--loc", "--json"];
    let cached = ["index", "--loc", "--loc-cached", "--json"];
    let refresh = ["index", "--loc", "--loc-refresh", "--json"];
    let initial = report(&dir, &live);
    assert_eq!(report(&dir, &cached), initial);
    assert!(dir.path().join(".ripseek/loc-v1.json").is_file());
    assert_eq!(report(&dir, &refresh), initial);
    assert!(!dir.path().join(".ripseek/index.bin").exists());

    fs::remove_file(dir.path().join("README.md")).unwrap();
    dir.write("lib.rs", "fn f() {}\nfn g() {}\n");
    dir.write("data.yaml", "a: 1\n\n");
    let updated = report(&dir, &live);
    assert_ne!(updated, initial);
    assert_eq!(report(&dir, &cached), initial);
    assert_eq!(report(&dir, &refresh), updated);
    assert_eq!(report(&dir, &cached), updated);
}

#[test]
fn invalid_loc_snapshot_falls_back_without_rewriting_state() {
    let dir = TestDir::new();
    dir.write("lib.rs", "fn f() {}\n");
    let invalid = r#"{"rs":{"files":1,"code":2,"blank":1,"total":1}}"#;
    dir.write(".ripseek/loc-v1.json", invalid);
    let output = ripseek(dir.path(), &["index", "--loc", "--loc-cached", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("scanning live files"));
    assert_eq!(
        json_lines(&output)[0],
        report(&dir, &["index", "--loc", "--json"])
    );
    assert_eq!(
        fs::read_to_string(dir.path().join(".ripseek/loc-v1.json")).unwrap(),
        invalid
    );
}

#[test]
#[ignore = "opt-in timing probe; use a release build and --nocapture"]
fn loc_latency_reports_warm_cli_median() {
    let dir = TestDir::new();
    let source = "example line\n\n".repeat(10);
    let extensions = ["js", "rs", "py", "md", "yaml"];
    for file in 0..5_000 {
        let extension = extensions[file % extensions.len()];
        dir.write(
            &format!("src/{}/file{file}.{extension}", file % 32),
            &source,
        );
    }
    let expected = json!({"files": 5000, "code": 50000, "blank": 50000, "total": 100000});
    assert_eq!(
        report(&dir, &["index", "--loc", "--loc-refresh", "--json"])["total"],
        expected
    );
    for (mode, args) in [
        ("live", &["index", "--loc", "--json"][..]),
        ("cached", &["index", "--loc", "--loc-cached", "--json"][..]),
    ] {
        assert_eq!(report(&dir, args)["total"], expected);
        let mut samples = Vec::new();
        for _ in 0..9 {
            let started = Instant::now();
            let output = ripseek(dir.path(), args);
            samples.push(started.elapsed());
            assert!(output.status.success(), "{}", stderr(&output));
            assert!(output.stderr.is_empty(), "{}", stderr(&output));
            assert_eq!(json_lines(&output)[0]["total"], expected);
        }
        samples.sort_unstable();
        eprintln!(
            "{mode} LOC median for 5,000 files and 100,000 lines: {:?}",
            samples[samples.len() / 2]
        );
    }
}
