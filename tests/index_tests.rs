mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::Value;
use std::fs;

fn write_project(dir: &TestDir) {
    dir.write(
        "src/lib.rs",
        "pub fn helper() -> i32 { 1 }\n\npub fn main() { let _ = helper(); }\n",
    );
    dir.write(
        "src/util.py",
        "def greet():\n    return 'hi'\n\ndef run():\n    return greet()\n",
    );
    dir.write(".gitignore", "ignored.rs\n");
    dir.write("ignored.rs", "fn ignored() {}\n");
    dir.write("target/generated.rs", "fn generated() {}\n");
    dir.write("node_modules/pkg/index.js", "function dep() {}\n");
    dir.write("src/binary.rs", [0u8, 1, 2, 3]);
    dir.write("src/notes.txt", "not indexed\n");
    dir.write(".ripseek/cached.rs", "fn cached() {}\n");
}

fn index_file_size(dir: &TestDir) -> u64 {
    fs::metadata(dir.path().join(".ripseek").join("index.bin"))
        .expect("index file metadata")
        .len()
}

fn assert_single_json(output: &std::process::Output) -> Value {
    let records = json_lines(output);
    assert_eq!(records.len(), 1, "expected one JSON record: {records:?}");
    records[0].clone()
}

#[test]
fn build_indexes_supported_sources_with_skip_rules_and_compact_summary() {
    let dir = TestDir::new();
    write_project(&dir);

    let output = ripseek(dir.path(), &["index"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("index: files indexed 2"), "{text}");
    assert!(text.contains("reused 0"), "{text}");
    assert!(text.contains("removed 0"), "{text}");
    assert!(text.contains("symbols 4"), "{text}");
    assert!(text.contains("edges 2"), "{text}");
    assert!(text.contains(" bytes"), "{text}");
    assert!(text.contains("elapsed "), "{text}");
    assert!(text.contains(" ms"), "{text}");
    assert!(stderr(&output).is_empty());

    let index_path = dir.path().join(".ripseek").join("index.bin");
    assert!(index_path.is_file());
    let entries: Vec<String> = fs::read_dir(dir.path().join(".ripseek"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        entries.iter().any(|name| name == "index.bin"),
        "{entries:?}"
    );
    assert!(
        entries.iter().all(|name| !name.ends_with(".tmp")),
        "temp files must be cleaned up: {entries:?}"
    );

    // A second run reuses every unchanged file and still emits one JSON record.
    let second = ripseek(dir.path(), &["index", "--json"]);
    assert!(second.status.success(), "{}", stderr(&second));
    let record = assert_single_json(&second);
    assert_eq!(record["type"], "index");
    assert_eq!(record["files_indexed"], 0);
    assert_eq!(record["files_reused"], 2);
    assert_eq!(record["files_removed"], 0);
    assert_eq!(record["files_total"], 2);
    assert_eq!(record["files_added"], 0);
    assert_eq!(record["files_modified"], 0);
    assert_eq!(record["symbols"], 4);
    assert_eq!(record["imports"], 0);
    assert_eq!(record["edges"], 2);
    assert_eq!(record["index_size"], index_file_size(&dir));
    assert_eq!(record["schema_version"], ripseek::index::SCHEMA_VERSION);
    assert_eq!(record["rebuilt"], false);
    assert_eq!(record["full_rebuild"], false);
    assert!(record["elapsed_ms"].is_number(), "{record}");
}

#[test]
fn incremental_update_reuses_unchanged_parses_changed_and_drops_deleted() {
    let dir = TestDir::new();
    dir.write("src/a.rs", "fn shared() {}\nfn alpha() { shared(); }\n");
    dir.write("src/b.py", "def beta():\n    return 1\n");
    dir.write("src/c.js", "function gamma() { return 2; }\n");

    let first = ripseek(dir.path(), &["index", "--json"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let record = assert_single_json(&first);
    assert_eq!(record["files_indexed"], 3);
    assert_eq!(record["files_reused"], 0);
    assert_eq!(record["files_removed"], 0);
    assert_eq!(record["files_added"], 3);
    assert_eq!(record["files_modified"], 0);
    assert_eq!(record["rebuilt"], true);

    dir.write("src/b.py", "def beta():\n    return 2\n");
    fs::remove_file(dir.path().join("src/c.js")).unwrap();
    dir.write("src/d.ts", "export function delta() { return 3; }\n");

    let second = ripseek(dir.path(), &["index", "--json"]);
    assert!(second.status.success(), "{}", stderr(&second));
    let record = assert_single_json(&second);
    assert_eq!(record["files_indexed"], 2);
    assert_eq!(record["files_reused"], 1);
    assert_eq!(record["files_removed"], 1);
    assert_eq!(record["files_total"], 3);
    assert_eq!(record["files_added"], 1);
    assert_eq!(record["files_modified"], 1);
    assert_eq!(record["symbols"], 4);
    assert_eq!(record["edges"], 1);
    assert_eq!(record["rebuilt"], false);

    // The rewritten index reflects the current file set, not stale entries.
    let stats = ripseek(dir.path(), &["index", "--stats", "--json"]);
    assert!(stats.status.success(), "{}", stderr(&stats));
    let stats = assert_single_json(&stats);
    assert_eq!(stats["type"], "index_stats");
    assert_eq!(stats["files"], 3);
    assert_eq!(stats["symbols"], 4);
    assert_eq!(stats["edges"], 1);

    // Unchanged runs after the incremental update reuse all current files.
    let third = ripseek(dir.path(), &["index", "--json"]);
    assert!(third.status.success(), "{}", stderr(&third));
    let record = assert_single_json(&third);
    assert_eq!(record["files_indexed"], 0);
    assert_eq!(record["files_reused"], 3);
    assert_eq!(record["files_removed"], 0);
}

#[test]
fn rebuild_ignores_existing_cache_and_reports_all_current_files_indexed() {
    let dir = TestDir::new();
    dir.write("src/a.rs", "fn alpha() {}\n");
    dir.write("src/b.rs", "fn beta() { alpha(); }\n");
    let first = ripseek(dir.path(), &["index"]);
    assert!(first.status.success(), "{}", stderr(&first));

    fs::remove_file(dir.path().join("src/a.rs")).unwrap();
    dir.write("src/b.rs", "fn beta() {}\n");

    let rebuilt = ripseek(dir.path(), &["index", "--rebuild", "--json"]);
    assert!(rebuilt.status.success(), "{}", stderr(&rebuilt));
    let record = assert_single_json(&rebuilt);
    assert_eq!(record["type"], "index");
    assert_eq!(record["files_indexed"], 1);
    assert_eq!(record["files_reused"], 0);
    assert_eq!(record["files_removed"], 0);
    assert_eq!(record["files_total"], 1);
    assert_eq!(record["files_added"], 1);
    assert_eq!(record["files_modified"], 0);
    assert_eq!(record["rebuilt"], true);
    assert_eq!(record["full_rebuild"], true);
    assert_eq!(record["symbols"], 1);
    assert_eq!(record["edges"], 0);

    let stats = ripseek(dir.path(), &["index", "--stats"]);
    assert!(stats.status.success(), "{}", stderr(&stats));
    let text = stdout(&stats);
    assert!(text.contains("index: files 1"), "{text}");
    assert!(text.contains("symbols 1"), "{text}");
    assert!(text.contains("edges 0"), "{text}");
}

#[test]
fn index_health_reports_sidecar_fallback_without_changing_freshness() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "fn example() {}\n");
    dir.write("src/binary.rs", [0, 1, 2]);
    let build = ripseek(dir.path(), &["index"]);
    assert!(build.status.success(), "{}", stderr(&build));

    let check = |args| {
        let output = ripseek(dir.path(), args);
        assert!(output.status.success(), "{}", stderr(&output));
        assert_single_json(&output)
    };
    let healthy = check(&["index", "--check", "--json"]);
    assert_eq!(healthy["status"], "fresh");
    assert_eq!(healthy["health"]["stamp_status"], "valid");
    assert_eq!(healthy["health"]["metadata_status"], "valid");
    assert_eq!(healthy["health"]["archive_validation"], "stamp");
    assert_eq!(healthy["source_validation"]["metadata_matches"], 1);
    assert_eq!(healthy["source_validation"]["contents_checked"], 0);
    assert_eq!(healthy["source_validation"]["skipped_candidates"], 1);
    assert!(healthy["health"]["archive_load_ms"].is_number());
    assert!(healthy["source_validation"]["walk_ms"].is_number());

    fs::remove_file(dir.path().join(".ripseek/index.stamp")).unwrap();
    dir.write(".ripseek/index.meta", "broken JSON");
    let fallback = check(&["index", "--check", "--json"]);
    assert_eq!(fallback["status"], "fresh");
    assert_eq!(
        fallback["health"]["generation"],
        healthy["health"]["generation"]
    );
    assert_eq!(fallback["health"]["stamp_status"], "missing");
    assert_eq!(fallback["health"]["metadata_status"], "invalid");
    assert_eq!(fallback["health"]["archive_validation"], "payload_digest");
    assert_eq!(fallback["source_validation"]["metadata_matches"], 0);
    assert_eq!(fallback["source_validation"]["contents_checked"], 1);
    assert_eq!(fallback["source_validation"]["skipped_candidates"], 1);

    dir.write(
        ".ripseek/index.meta",
        r#"{"version":1,"index_digest":"old","files":{}}"#,
    );
    let stats = check(&["index", "--stats", "--json"]);
    assert_eq!(stats["health"]["metadata_status"], "stale");
    assert_eq!(
        stats["health"]["generation"],
        healthy["health"]["generation"]
    );
}

#[test]
fn stats_reports_counts_schema_version_and_size_without_rebuilding() {
    let dir = TestDir::new();
    write_project(&dir);

    let missing = ripseek(dir.path(), &["index", "--stats"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("index not found"),
        "{}",
        stderr(&missing)
    );
    assert!(!dir.path().join(".ripseek").join("index.bin").exists());

    let built = ripseek(dir.path(), &["index"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let before = fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap();
    let size = index_file_size(&dir);

    let human = ripseek(dir.path(), &["index", "--stats"]);
    assert!(human.status.success(), "{}", stderr(&human));
    let text = stdout(&human);
    assert!(text.contains("index: files 2"), "{text}");
    assert!(text.contains("symbols 4"), "{text}");
    assert!(text.contains("imports 0"), "{text}");
    assert!(text.contains("edges 2"), "{text}");
    assert!(
        text.contains(&format!(
            "schema version {}",
            ripseek::index::SCHEMA_VERSION
        )),
        "{text}"
    );
    assert!(text.contains(&format!("size {size} bytes")), "{text}");

    let json = ripseek(dir.path(), &["index", "--stats", "--json"]);
    assert!(json.status.success(), "{}", stderr(&json));
    let record = assert_single_json(&json);
    assert_eq!(record["type"], "index_stats");
    assert_eq!(record["files"], 2);
    assert_eq!(record["symbols"], 4);
    assert_eq!(record["imports"], 0);
    assert_eq!(record["raw_calls"], 2);
    assert_eq!(record["edges"], 2);
    assert_eq!(record["schema_version"], ripseek::index::SCHEMA_VERSION);
    assert_eq!(record["index_size"], size);
    assert!(record["raw_calls"].is_u64());

    let after = fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap();
    assert_eq!(before, after, "--stats must not rewrite the index");

    // Corrupting the file makes stats fail with exit code 2.
    dir.write(".ripseek/index.bin", b"garbage");
    let corrupt = ripseek(dir.path(), &["index", "--stats"]);
    assert_eq!(corrupt.status.code(), Some(2));
    assert!(
        stderr(&corrupt).contains("index is truncated")
            || stderr(&corrupt).contains("invalid index"),
        "{}",
        stderr(&corrupt)
    );
}

#[test]
fn check_reports_missing_fresh_stale_corrupt_and_old_schema_without_writing() {
    let dir = TestDir::new();
    write_project(&dir);

    let missing = ripseek(dir.path(), &["index", "--check", "--json"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("ripseek index"),
        "{}",
        stderr(&missing)
    );
    let record = assert_single_json(&missing);
    assert_eq!(record["type"], "index_check");
    assert_eq!(record["status"], "missing");
    assert_eq!(record["added"], 2);
    assert_eq!(record["modified"], 0);
    assert_eq!(record["removed"], 0);
    assert_eq!(record["files_total"], 2);
    assert!(record["schema_version"].is_null());
    assert_eq!(record["index_size"], 0);
    assert!(!dir.path().join(".ripseek").join("index.bin").exists());

    let built = ripseek(dir.path(), &["index", "--json"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let built_record = assert_single_json(&built);
    assert_eq!(built_record["files_indexed"], 2);
    assert_eq!(built_record["rebuilt"], true);
    let size = index_file_size(&dir);
    let valid_bytes = fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap();

    let fresh = ripseek(dir.path(), &["index", "--check", "--json"]);
    assert_eq!(fresh.status.code(), Some(0));
    let record = assert_single_json(&fresh);
    assert_eq!(record["status"], "fresh");
    assert_eq!(record["added"], 0);
    assert_eq!(record["modified"], 0);
    assert_eq!(record["removed"], 0);
    assert_eq!(record["files_total"], 2);
    assert_eq!(record["schema_version"], ripseek::index::SCHEMA_VERSION);
    assert_eq!(record["index_size"], size);
    assert!(record["message"].is_null());

    let fresh_human = ripseek(dir.path(), &["index", "--check"]);
    assert_eq!(fresh_human.status.code(), Some(0));
    let text = stdout(&fresh_human);
    assert!(text.contains("index: fresh"), "{text}");
    assert!(
        text.contains(&format!(
            "schema version {}",
            ripseek::index::SCHEMA_VERSION
        )),
        "{text}"
    );

    // Change one file, add one, delete one; --check must not rewrite the index.
    dir.write(
        "src/lib.rs",
        "pub fn helper() -> i32 { 2 }\n\npub fn main() { let _ = helper(); }\n",
    );
    dir.write("src/new.rs", "fn added() {}\n");
    fs::remove_file(dir.path().join("src/util.py")).unwrap();

    let stale = ripseek(dir.path(), &["index", "--check", "--json"]);
    assert_eq!(stale.status.code(), Some(2));
    let record = assert_single_json(&stale);
    assert_eq!(record["status"], "stale");
    assert_eq!(record["added"], 1);
    assert_eq!(record["modified"], 1);
    assert_eq!(record["removed"], 1);
    assert_eq!(record["files_total"], 2);
    assert_eq!(record["schema_version"], ripseek::index::SCHEMA_VERSION);
    assert_eq!(
        fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap(),
        valid_bytes,
        "--check must not modify the existing index"
    );

    let stale_human = ripseek(dir.path(), &["index", "--check"]);
    assert_eq!(stale_human.status.code(), Some(2));
    let text = stdout(&stale_human);
    assert!(text.contains("index: stale"), "{text}");
    assert!(text.contains("added 1"), "{text}");
    assert!(text.contains("modified 1"), "{text}");
    assert!(text.contains("removed 1"), "{text}");

    // Corrupt payload/header: check reports corrupt and exits 2.
    dir.write(".ripseek/index.bin", b"not an index");
    let corrupt = ripseek(dir.path(), &["index", "--check", "--json"]);
    assert_eq!(corrupt.status.code(), Some(2));
    let record = assert_single_json(&corrupt);
    assert_eq!(record["status"], "corrupt");
    assert!(record["message"].as_str().is_some(), "{record}");
    assert_eq!(record["index_size"], 12);
    assert_eq!(
        fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap(),
        b"not an index"
    );

    let corrupt_human = ripseek(dir.path(), &["index", "--check"]);
    assert_eq!(corrupt_human.status.code(), Some(2));
    assert!(
        stdout(&corrupt_human).contains("index: corrupt"),
        "{}",
        stdout(&corrupt_human)
    );

    // Default build safely recovers from corruption and performs a full rebuild.
    let recovered = ripseek(dir.path(), &["index", "--json"]);
    assert!(recovered.status.success(), "{}", stderr(&recovered));
    let record = assert_single_json(&recovered);
    assert_eq!(record["rebuilt"], true);
    assert_eq!(record["files_indexed"], 2);
    assert_eq!(record["files_reused"], 0);
    assert_eq!(record["files_removed"], 0);
    let fresh_again = ripseek(dir.path(), &["index", "--check"]);
    assert_eq!(fresh_again.status.code(), Some(0));

    // Older schema version fails safely and is rebuilt by default.
    let mut old_schema = fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap();
    old_schema[8..12].copy_from_slice(&0u32.to_le_bytes());
    dir.write(".ripseek/index.bin", &old_schema);
    let old_check = ripseek(dir.path(), &["index", "--check", "--json"]);
    assert_eq!(old_check.status.code(), Some(2));
    let record = assert_single_json(&old_check);
    assert_eq!(record["status"], "corrupt");
    assert!(
        record["message"]
            .as_str()
            .is_some_and(|message| message.contains("schema version 0")),
        "{record}"
    );
    let old_stats = ripseek(dir.path(), &["index", "--stats", "--json"]);
    assert_eq!(old_stats.status.code(), Some(2));
    assert!(
        stderr(&old_stats).contains("schema version 0"),
        "{}",
        stderr(&old_stats)
    );
    let rebuilt = ripseek(dir.path(), &["index", "--json"]);
    assert!(rebuilt.status.success(), "{}", stderr(&rebuilt));
    let record = assert_single_json(&rebuilt);
    assert_eq!(record["rebuilt"], true);
    assert_eq!(record["files_indexed"], 2);
    let fresh_after_old = ripseek(dir.path(), &["index", "--check"]);
    assert_eq!(fresh_after_old.status.code(), Some(0));
}

#[test]
fn invalid_roots_fail_with_exit_two() {
    let dir = TestDir::new();
    dir.write("file.rs", "fn main() {}\n");

    let missing = ripseek(dir.path(), &["index", "missing-dir"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("path does not exist"),
        "{}",
        stderr(&missing)
    );

    let file = ripseek(dir.path(), &["index", "file.rs"]);
    assert_eq!(file.status.code(), Some(2));
    assert!(
        stderr(&file).contains("not a directory"),
        "{}",
        stderr(&file)
    );

    // A direct file root is also rejected for --stats/--check, and no state is created.
    let check = ripseek(dir.path(), &["index", "--check", "file.rs"]);
    assert_eq!(check.status.code(), Some(2));
    assert!(!dir.path().join(".ripseek").exists());
}

#[test]
fn build_diagnostics_report_sidecars_cache_reuse_and_optional_timings() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "pub fn example() -> i32 { 1 }\n");
    dir.write("src/binary.rs", [0u8, 1, 2]);

    let first = ripseek(dir.path(), &["index", "--json"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let record = assert_single_json(&first);
    let diagnostics = &record["diagnostics"];
    assert_eq!(diagnostics["stamp_status"], "valid");
    assert_eq!(diagnostics["metadata_status"], "valid");
    assert_eq!(diagnostics["skipped_files"], 1);
    assert_eq!(diagnostics["cache_reuse"]["metadata"], 0);
    assert_eq!(diagnostics["cache_reuse"]["hash"], 0);
    assert_eq!(diagnostics["fallback_reason"], "index_missing");
    assert!(diagnostics.get("stages").is_none(), "{diagnostics}");
    let generation = diagnostics["generation"]
        .as_str()
        .expect("generation digest");
    assert_eq!(generation.len(), 64);

    let cached = ripseek(dir.path(), &["index", "--json", "--timings"]);
    assert!(cached.status.success(), "{}", stderr(&cached));
    let cached_record = assert_single_json(&cached);
    assert_eq!(cached_record["files_indexed"], 0);
    assert_eq!(cached_record["files_reused"], 1);
    let cached_diag = &cached_record["diagnostics"];
    assert_eq!(cached_diag["generation"], generation);
    assert_eq!(cached_diag["stamp_status"], "valid");
    assert_eq!(cached_diag["metadata_status"], "valid");
    assert_eq!(cached_diag["skipped_files"], 1);
    assert_eq!(cached_diag["cache_reuse"]["metadata"], 1);
    assert_eq!(cached_diag["cache_reuse"]["hash"], 0);
    assert!(cached_diag["fallback_reason"].is_null(), "{cached_diag}");
    let stages = &cached_diag["stages"];
    for key in [
        "discover_ms",
        "load_existing_ms",
        "read_extract_ms",
        "graph_ms",
        "save_index_ms",
        "save_sidecars_ms",
        "total_ms",
    ] {
        assert!(stages[key].is_number(), "missing stage {key}: {stages}");
    }

    let human = ripseek(dir.path(), &["index", "--rebuild", "--timings"]);
    assert!(human.status.success(), "{}", stderr(&human));
    let text = stdout(&human);
    assert!(text.contains("index diagnostics:"), "{text}");
    assert!(text.contains("fallback rebuild_requested"), "{text}");
    assert!(text.contains("index stages:"), "{text}");

    // Missing metadata sidecar: the build re-reads sources and reports why.
    fs::remove_file(dir.path().join(".ripseek").join("index.meta")).unwrap();
    let missing_meta = ripseek(dir.path(), &["index", "--json"]);
    assert!(missing_meta.status.success(), "{}", stderr(&missing_meta));
    let record = assert_single_json(&missing_meta);
    assert_eq!(record["files_modified"], 1);
    assert_eq!(
        record["diagnostics"]["fallback_reason"],
        "metadata_sidecar_missing"
    );
    assert_eq!(record["diagnostics"]["stamp_status"], "valid");
    assert_eq!(record["diagnostics"]["metadata_status"], "valid");

    // Stale metadata sidecar is detected against the archive digest.
    dir.write(
        ".ripseek/index.meta",
        r#"{"version":1,"index_digest":"stale","files":{}}"#,
    );
    let stale_meta = ripseek(dir.path(), &["index", "--json", "--timings"]);
    assert!(stale_meta.status.success(), "{}", stderr(&stale_meta));
    let record = assert_single_json(&stale_meta);
    assert_eq!(record["files_modified"], 1);
    assert_eq!(
        record["diagnostics"]["fallback_reason"],
        "metadata_sidecar_stale"
    );
    assert!(record["diagnostics"]["stages"]["total_ms"].is_number());

    // Invalid archive forces a full rebuild with a stable reason.
    dir.write(".ripseek/index.bin", b"not an index");
    let corrupt = ripseek(dir.path(), &["index", "--json"]);
    assert!(corrupt.status.success(), "{}", stderr(&corrupt));
    let record = assert_single_json(&corrupt);
    assert_eq!(record["rebuilt"], true);
    assert_eq!(record["files_indexed"], 1);
    assert_eq!(record["diagnostics"]["fallback_reason"], "invalid_archive");
    assert_eq!(record["diagnostics"]["skipped_files"], 1);
    assert_eq!(record["diagnostics"]["cache_reuse"]["metadata"], 0);
}
