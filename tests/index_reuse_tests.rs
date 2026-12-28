mod common;

use common::{ripseek, ripseek_with_stdin, stderr, stdout, TestDir};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn ripseek_in(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ripseek"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run ripseek")
}

fn write_reuse_fixture(dir: &TestDir) {
    dir.write(".gitignore", "ignored.rs\n");
    dir.write("README.md", "# Demo\n");
    dir.write("Cargo.toml", "[package]\nname = \"demo\"\n");
    dir.write("config.json", "{\n  \"needle\": true\n}\n");
    dir.write("notes.txt", "needle in notes\n");
    dir.write(
        "src/lib.rs",
        r#"use std::fs;
pub struct Target {
    value: u32,
}
pub fn target(input: u32) -> u32 {
    let hidden = input + 1;
    hidden * 2
}
pub fn search_target() -> u32 {
    let needle = target(1);
    needle
}
"#,
    );
    dir.write(
        "src/app.py",
        r#"import os
class Widget:
    def target(self, value):
        needle = value + 1
        return needle
"#,
    );
    dir.write(
        "src/Service.java",
        r#"import java.util.List;
public class Service {
    public void target() {
        int needle = 1;
    }
}
"#,
    );
    dir.write(
        "src/app.ts",
        r#"import { Foo } from "./foo";
export class User {
    target(): void {
        const needle = 1;
        console.log(needle);
    }
}
export function target(value: number): number {
    return value;
}
"#,
    );
    dir.write(
        "tests/service_test.rs",
        "pub fn check() {\n    let needle = 1;\n}\n",
    );
    dir.write(
        "generated/client.rs",
        "pub fn make_client() {\n    let needle = 1;\n}\n",
    );
    dir.write("ignored.rs", "pub fn target() {\n    let needle = 1;\n}\n");
    dir.write(
        "target/skip.rs",
        "pub fn target() {\n    let needle = 1;\n}\n",
    );
    dir.write("src/binary.rs", [0u8, 1, 2, 3]);
}

fn write_edit_fixture(dir: &TestDir) {
    dir.write(
        "src/lib.rs",
        r#"pub fn helper() -> i32 {
    let value = 1;
    value
}

fn private_helper() -> i32 {
    let private_value = 2;
    private_value
}

pub fn uncalled() -> i32 {
    let uncalled_value = 3;
    uncalled_value
}
"#,
    );
    dir.write(
        "src/main.rs",
        r#"fn main() {
    let _ = helper();
    let _ = private_helper();
}
"#,
    );
}

fn build_index(dir: &TestDir) {
    let output = ripseek(dir.path(), &["index"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    assert!(dir.path().join(".ripseek").join("index.bin").is_file());
}

fn edit_patch(search: &str, replace: &str) -> String {
    serde_json::json!([
        {"file": "src/lib.rs", "search": search, "replace": replace}
    ])
    .to_string()
}

fn assert_indexed_commands_match_disk(dir: &TestDir, commands: &[&[&str]], label: &str) {
    let mut baselines = Vec::with_capacity(commands.len());
    for command in commands {
        let output = ripseek(dir.path(), command);
        assert!(
            output.status.success(),
            "{label} {command:?}: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).is_empty(),
            "{label} {command:?}: {}",
            stderr(&output)
        );
        baselines.push(stdout(&output));
    }
    assert!(
        !dir.path().join(".ripseek").exists(),
        "{label}: read-only commands must not create .ripseek"
    );

    build_index(dir);

    for (command, baseline) in commands.iter().zip(baselines) {
        let output = ripseek(dir.path(), command);
        assert!(
            output.status.success(),
            "{label} {command:?}: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).is_empty(),
            "{label} {command:?}: {}",
            stderr(&output)
        );
        assert_eq!(
            stdout(&output),
            baseline,
            "{label}: indexed output differs from disk output for {command:?}"
        );
    }
}

#[test]
fn indexed_sym_and_map_output_matches_disk_baseline() {
    let dir = TestDir::new();
    write_reuse_fixture(&dir);

    assert_indexed_commands_match_disk(
        &dir,
        &[
            &["sym", "target", "."],
            &["sym", "target", ".", "--json"],
            &["sym", "target", ".", "--signature-only"],
            &["sym", "target", "src/lib.rs"],
            &["sym", "target", "src/lib.rs", "--json", "--signature-only"],
            &["sym", "target", "src"],
            &["sym", "Widget", "src/app.py"],
            &["sym", "definitely_missing", "."],
            &["map", "."],
            &["map", ".", "--json"],
            &["map", "src"],
            &["map", "src", "--json"],
            &["map", ".", "--max-per-file", "1"],
            &["map", ".", "--json", "--max-per-file", "1"],
            &["map", "src/lib.rs"],
        ],
        "sym/map",
    );
}

#[test]
fn indexed_search_shape_output_matches_disk_baseline_with_partial_fallbacks() {
    let dir = TestDir::new();
    write_reuse_fixture(&dir);

    assert_indexed_commands_match_disk(
        &dir,
        &[
            &["-a", "-F", "--shape", "--sort", "needle", "."],
            &["--json", "-F", "--shape", "--sort", "needle", "."],
            &["-a", "-F", "--shape", "--sort", "needle", "src"],
            // `--no-ignore` reaches ignored/hard-skipped files that cannot be
            // in the index; those hits must fall back to disk parsing while
            // indexed files stay annotated identically.
            &[
                "-a",
                "-F",
                "--shape",
                "--sort",
                "--no-ignore",
                "needle",
                ".",
            ],
        ],
        "shape",
    );
}

#[test]
fn index_discovery_works_for_subdirectory_scopes_and_parent_indexes() {
    let dir = TestDir::new();
    dir.write(
        "src/a.rs",
        "pub fn shared() -> i32 {\n    let needle = 1;\n    needle\n}\n",
    );
    dir.write(
        "other/b.rs",
        "pub fn shared() -> i32 {\n    let needle = 2;\n    needle\n}\n",
    );
    let src_dir = dir.path().join("src");
    let root_commands: &[&[&str]] = &[
        &["sym", "shared", "src"],
        &["map", "src"],
        &["-a", "-F", "--shape", "--sort", "needle", "src"],
    ];
    let subdir_commands: &[&[&str]] = &[
        &["sym", "shared"],
        &["map", "."],
        &["-a", "-F", "--shape", "--sort", "needle", "."],
    ];

    let mut root_baselines = Vec::new();
    for command in root_commands {
        let output = ripseek(dir.path(), command);
        assert!(output.status.success(), "{command:?}: {}", stderr(&output));
        assert!(
            stderr(&output).is_empty(),
            "{command:?}: {}",
            stderr(&output)
        );
        root_baselines.push(stdout(&output));
    }
    let mut subdir_baselines = Vec::new();
    for command in subdir_commands {
        let output = ripseek_in(&src_dir, command);
        assert!(output.status.success(), "{command:?}: {}", stderr(&output));
        assert!(
            stderr(&output).is_empty(),
            "{command:?}: {}",
            stderr(&output)
        );
        subdir_baselines.push(stdout(&output));
    }
    assert!(!dir.path().join(".ripseek").exists());

    build_index(&dir);

    for (command, baseline) in root_commands.iter().zip(root_baselines) {
        let output = ripseek(dir.path(), command);
        assert!(output.status.success(), "{command:?}: {}", stderr(&output));
        assert!(
            stderr(&output).is_empty(),
            "{command:?}: {}",
            stderr(&output)
        );
        assert_eq!(
            stdout(&output),
            baseline,
            "root scope mismatch for {command:?}"
        );
    }
    for (command, baseline) in subdir_commands.iter().zip(subdir_baselines) {
        let output = ripseek_in(&src_dir, command);
        assert!(output.status.success(), "{command:?}: {}", stderr(&output));
        assert!(
            stderr(&output).is_empty(),
            "{command:?}: {}",
            stderr(&output)
        );
        assert_eq!(
            stdout(&output),
            baseline,
            "subdir scope mismatch for {command:?}"
        );
    }
}

#[test]
fn stale_index_falls_back_to_disk_after_source_edits_and_additions() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "pub fn original() -> i32 {\n    1\n}\n");
    build_index(&dir);

    // Modifying an indexed file must invalidate the index and expose new
    // symbols through the regular disk path.
    let updated = "pub fn original() -> i32 {\n    1\n}\n\npub fn later_symbol() -> i32 {\n    let needle = 42;\n    needle\n}\n";
    dir.write("src/lib.rs", updated);
    let sym = ripseek(dir.path(), &["sym", "later_symbol", "."]);
    assert!(sym.status.success(), "{}", stderr(&sym));
    assert!(stderr(&sym).is_empty(), "{}", stderr(&sym));
    let sym_out = stdout(&sym);
    assert!(sym_out.contains("function later_symbol"), "{sym_out}");
    assert!(sym_out.contains("let needle = 42;"), "{sym_out}");

    let map = ripseek(dir.path(), &["map", "."]);
    assert!(map.status.success(), "{}", stderr(&map));
    assert!(stderr(&map).is_empty(), "{}", stderr(&map));
    let map_out = stdout(&map);
    assert!(map_out.contains("later_symbol"), "{map_out}");

    let shaped = ripseek(
        dir.path(),
        &["-a", "-F", "--shape", "--sort", "needle", "."],
    );
    assert!(shaped.status.success(), "{}", stderr(&shaped));
    assert!(stderr(&shaped).is_empty(), "{}", stderr(&shaped));
    let shape_out = stdout(&shaped);
    assert!(
        shape_out.contains("in function later_symbol"),
        "{shape_out}"
    );

    // Adding a new valid source file must also invalidate the index.
    dir.write(
        "src/added.rs",
        "pub fn added_after_index() -> i32 {\n    let needle = 7;\n    needle\n}\n",
    );
    let added = ripseek(dir.path(), &["sym", "added_after_index", "."]);
    assert!(added.status.success(), "{}", stderr(&added));
    assert!(stderr(&added).is_empty(), "{}", stderr(&added));
    assert!(
        stdout(&added).contains("function added_after_index"),
        "{}",
        stdout(&added)
    );

    // Capture outputs while the stale index is still present, then verify
    // removing it produces identical disk-path output.
    let map_after_add = ripseek(dir.path(), &["map", "."]);
    assert!(map_after_add.status.success(), "{}", stderr(&map_after_add));
    assert!(
        stderr(&map_after_add).is_empty(),
        "{}",
        stderr(&map_after_add)
    );
    assert!(
        stdout(&map_after_add).contains("added_after_index"),
        "{}",
        stdout(&map_after_add)
    );
    let stale_outputs = vec![
        stdout(&ripseek(dir.path(), &["sym", "later_symbol", "."])),
        stdout(&map_after_add),
        stdout(&ripseek(
            dir.path(),
            &["-a", "-F", "--shape", "--sort", "needle", "."],
        )),
    ];
    fs::remove_file(dir.path().join(".ripseek").join("index.bin")).unwrap();
    let disk_outputs = vec![
        stdout(&ripseek(dir.path(), &["sym", "later_symbol", "."])),
        stdout(&ripseek(dir.path(), &["map", "."])),
        stdout(&ripseek(
            dir.path(),
            &["-a", "-F", "--shape", "--sort", "needle", "."],
        )),
    ];
    assert_eq!(stale_outputs, disk_outputs);
    assert!(!dir.path().join(".ripseek").join("index.bin").exists());
}

#[test]
fn corrupt_index_silently_falls_back_for_sym_map_and_shape() {
    let dir = TestDir::new();
    write_reuse_fixture(&dir);
    let commands: &[&[&str]] = &[
        &["sym", "target", "."],
        &["sym", "target", ".", "--json"],
        &["map", "."],
        &["map", ".", "--json"],
        &["-a", "-F", "--shape", "--sort", "needle", "."],
        &["--json", "-F", "--shape", "--sort", "needle", "."],
    ];

    build_index(&dir);
    dir.write(".ripseek/index.bin", b"corrupt index bytes");

    let mut corrupt_outputs = Vec::new();
    for command in commands {
        let output = ripseek(dir.path(), command);
        assert!(output.status.success(), "{command:?}: {}", stderr(&output));
        assert!(
            stderr(&output).is_empty(),
            "{command:?}: {}",
            stderr(&output)
        );
        corrupt_outputs.push(stdout(&output));
    }

    fs::remove_file(dir.path().join(".ripseek").join("index.bin")).unwrap();
    for (command, corrupt) in commands.iter().zip(corrupt_outputs) {
        let output = ripseek(dir.path(), command);
        assert!(output.status.success(), "{command:?}: {}", stderr(&output));
        assert!(
            stderr(&output).is_empty(),
            "{command:?}: {}",
            stderr(&output)
        );
        assert_eq!(
            stdout(&output),
            corrupt,
            "corrupt-index fallback differs from disk output for {command:?}"
        );
    }
    assert!(!dir.path().join(".ripseek").join("index.bin").exists());
}

#[test]
fn explicit_ignored_file_scope_uses_disk_without_sibling_leakage() {
    let dir = TestDir::new();
    dir.write(".gitignore", "ignored.rs\n");
    dir.write("ignored.rs", "pub fn target() -> i32 {\n    1\n}\n");
    dir.write("src/lib.rs", "pub fn target() -> i32 {\n    2\n}\n");

    let baseline = ripseek(dir.path(), &["sym", "target", "ignored.rs", "--json"]);
    assert!(baseline.status.success(), "{}", stderr(&baseline));
    assert!(stderr(&baseline).is_empty(), "{}", stderr(&baseline));
    let baseline_out = stdout(&baseline);
    assert!(baseline_out.contains("ignored.rs"), "{baseline_out}");
    assert!(!baseline_out.contains("lib.rs"), "{baseline_out}");

    build_index(&dir);

    let indexed = ripseek(dir.path(), &["sym", "target", "ignored.rs", "--json"]);
    assert!(indexed.status.success(), "{}", stderr(&indexed));
    assert!(stderr(&indexed).is_empty(), "{}", stderr(&indexed));
    assert_eq!(stdout(&indexed), baseline_out);
}

fn timing_record(output: &Output) -> serde_json::Value {
    let errors = stderr(output);
    let line = errors
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .unwrap_or_else(|| panic!("missing timings JSON line in stderr:\n{errors}"));
    let record: serde_json::Value =
        serde_json::from_str(line).expect("timings line must be valid JSON");
    assert_eq!(record["type"], "timings", "{record}");
    record
}

#[test]
fn per_tool_timings_trace_fresh_index_reuse_without_changing_stdout() {
    let dir = TestDir::new();
    write_reuse_fixture(&dir);
    build_index(&dir);

    let cases: &[(&[&str], &[&str], &str)] = &[
        (
            &["sym", "target", "."],
            &["sym", "target", ".", "--timings"],
            "sym",
        ),
        (&["map", "."], &["map", ".", "--timings"], "map"),
        (
            &["-a", "-F", "--shape", "--sort", "needle", "src"],
            &[
                "-a",
                "-F",
                "--shape",
                "--sort",
                "--timings",
                "needle",
                "src",
            ],
            "search_shape",
        ),
    ];

    for (plain_args, timed_args, tool) in cases {
        let plain = ripseek(dir.path(), plain_args);
        assert!(plain.status.success(), "{tool}: {}", stderr(&plain));
        assert!(
            stderr(&plain).is_empty(),
            "{tool}: default stderr must stay empty: {}",
            stderr(&plain)
        );

        let timed = ripseek(dir.path(), timed_args);
        assert!(timed.status.success(), "{tool}: {}", stderr(&timed));
        assert_eq!(
            stdout(&timed),
            stdout(&plain),
            "{tool}: --timings must not change stdout"
        );
        let record = timing_record(&timed);
        assert_eq!(record["tool"], *tool, "{record}");
        assert_eq!(record["index_used"], true, "{tool}: {record}");
        assert!(
            record["generation"]
                .as_str()
                .is_some_and(|generation| generation.len() == 64),
            "{tool}: {record}"
        );
        assert_eq!(record["stamp_status"], "valid", "{tool}: {record}");
        assert_eq!(record["metadata_status"], "valid", "{tool}: {record}");
        assert!(record["fallback_reason"].is_null(), "{tool}: {record}");
        assert!(record["stages"]["open_ms"].is_number(), "{record}");
        assert!(record["stages"]["work_ms"].is_number(), "{record}");
        assert!(record["stages"]["total_ms"].is_number(), "{record}");
        assert!(
            record["counters"]["indexed_files"].as_u64().unwrap() > 0,
            "{tool}: {record}"
        );
        assert!(
            record["counters"]["indexed_symbols"].as_u64().unwrap() > 0,
            "{tool}: {record}"
        );
        assert_eq!(record["counters"]["fallbacks"], 0, "{tool}: {record}");
    }

    // Edit validates the fresh index before applying writes and emits its
    // timing record after the diff, preserving stdout and default stderr.
    let plain_dir = TestDir::new();
    write_edit_fixture(&plain_dir);
    build_index(&plain_dir);
    let patch = edit_patch("let private_value = 2;", "let private_value = 4;");
    let plain = ripseek_with_stdin(plain_dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(plain.status.success(), "{}", stderr(&plain));
    assert!(stderr(&plain).is_empty(), "{}", stderr(&plain));

    let timed_dir = TestDir::new();
    write_edit_fixture(&timed_dir);
    build_index(&timed_dir);
    let timed = ripseek_with_stdin(
        timed_dir.path(),
        &["edit", "--stdin", "--no-hooks", "--timings"],
        &patch,
    );
    assert!(timed.status.success(), "{}", stderr(&timed));
    assert_eq!(stdout(&timed), stdout(&plain));
    let record = timing_record(&timed);
    assert_eq!(record["tool"], "edit", "{record}");
    assert_eq!(record["index_used"], true, "{record}");
    assert_eq!(record["stamp_status"], "valid", "{record}");
    assert_eq!(record["metadata_status"], "valid", "{record}");
    assert!(record["fallback_reason"].is_null(), "{record}");
    assert!(record["counters"]["indexed_files"].as_u64().unwrap() >= 1);
}

#[test]
fn timings_report_missing_stale_corrupt_and_changed_index_fallbacks() {
    // Missing index on a fresh workspace.
    let fresh = TestDir::new();
    write_reuse_fixture(&fresh);
    let sym = ripseek(fresh.path(), &["sym", "target", ".", "--timings"]);
    assert!(sym.status.success(), "{}", stderr(&sym));
    let record = timing_record(&sym);
    assert_eq!(record["tool"], "sym");
    assert_eq!(record["index_used"], false);
    assert!(record["generation"].is_null(), "{record}");
    assert!(record["stamp_status"].is_null(), "{record}");
    assert!(record["metadata_status"].is_null(), "{record}");
    assert_eq!(record["fallback_reason"], "index_missing", "{record}");
    assert!(record["counters"]["disk_parses"].as_u64().unwrap() >= 1);
    assert!(record["counters"]["fallbacks"].as_u64().unwrap() >= 1);

    let dir = TestDir::new();
    write_reuse_fixture(&dir);
    build_index(&dir);
    let baseline_sym = stdout(&ripseek(dir.path(), &["sym", "target", "."]));
    let baseline_map = stdout(&ripseek(dir.path(), &["map", "."]));

    // Missing metadata sidecar still reuses FreshIndex callers after full hash
    // validation, reporting the sidecar issue while LoadedIndex callers fall
    // back to disk with the same explicit reason.
    fs::remove_file(dir.path().join(".ripseek").join("index.meta")).unwrap();
    let sym = ripseek(dir.path(), &["sym", "target", ".", "--timings"]);
    assert!(sym.status.success(), "{}", stderr(&sym));
    let record = timing_record(&sym);
    assert_eq!(record["index_used"], true, "{record}");
    assert_eq!(record["metadata_status"], "missing", "{record}");
    assert_eq!(
        record["fallback_reason"], "metadata_sidecar_missing",
        "{record}"
    );
    assert_eq!(stdout(&sym), baseline_sym);

    let map = ripseek(dir.path(), &["map", ".", "--timings"]);
    assert!(map.status.success(), "{}", stderr(&map));
    let record = timing_record(&map);
    assert_eq!(record["tool"], "map");
    assert_eq!(record["index_used"], false, "{record}");
    assert_eq!(record["metadata_status"], "missing", "{record}");
    assert_eq!(
        record["fallback_reason"], "metadata_sidecar_missing",
        "{record}"
    );
    assert_eq!(stdout(&map), baseline_map);

    // Stale metadata sidecar is reported as stale rather than invalid.
    dir.write(
        ".ripseek/index.meta",
        r#"{"version":1,"index_digest":"stale","files":{}}"#,
    );
    let sym = ripseek(dir.path(), &["sym", "target", ".", "--timings"]);
    assert!(sym.status.success(), "{}", stderr(&sym));
    let record = timing_record(&sym);
    assert_eq!(record["index_used"], true, "{record}");
    assert_eq!(record["metadata_status"], "stale", "{record}");
    assert_eq!(
        record["fallback_reason"], "metadata_sidecar_stale",
        "{record}"
    );
    assert_eq!(stdout(&sym), baseline_sym);

    let map = ripseek(dir.path(), &["map", ".", "--timings"]);
    assert!(map.status.success(), "{}", stderr(&map));
    let record = timing_record(&map);
    assert_eq!(record["index_used"], false, "{record}");
    assert_eq!(record["metadata_status"], "stale", "{record}");
    assert_eq!(
        record["fallback_reason"], "metadata_sidecar_stale",
        "{record}"
    );

    // Explicit single-file map never consults the index.
    build_index(&dir);
    let map_file = ripseek(dir.path(), &["map", "src/lib.rs", "--timings"]);
    assert!(map_file.status.success(), "{}", stderr(&map_file));
    let record = timing_record(&map_file);
    assert_eq!(record["index_used"], false, "{record}");
    assert_eq!(record["fallback_reason"], "explicit_file", "{record}");

    // Out-of-scope explicit file reports file_not_indexed.
    let ignored = ripseek(dir.path(), &["sym", "target", "ignored.rs", "--timings"]);
    assert!(ignored.status.success(), "{}", stderr(&ignored));
    let record = timing_record(&ignored);
    assert_eq!(record["index_used"], false, "{record}");
    assert_eq!(record["fallback_reason"], "file_not_indexed", "{record}");

    // Corrupt archive is reported as invalid_archive with no generation/sidecars.
    dir.write(".ripseek/index.bin", b"corrupt index bytes");
    let corrupt = ripseek(dir.path(), &["sym", "target", ".", "--timings"]);
    assert!(corrupt.status.success(), "{}", stderr(&corrupt));
    let record = timing_record(&corrupt);
    assert_eq!(record["index_used"], false, "{record}");
    assert!(record["generation"].is_null(), "{record}");
    assert_eq!(record["fallback_reason"], "invalid_archive", "{record}");

    // Changed source invalidates the fresh index with source_changed.
    build_index(&dir);
    dir.write(
        "src/lib.rs",
        "pub fn target() -> i32 {\n    let needle = 99;\n    needle\n}\n",
    );
    let changed = ripseek(dir.path(), &["sym", "target", ".", "--timings"]);
    assert!(changed.status.success(), "{}", stderr(&changed));
    let record = timing_record(&changed);
    assert_eq!(record["index_used"], false, "{record}");
    assert_eq!(record["metadata_status"], "valid", "{record}");
    assert_eq!(record["fallback_reason"], "source_changed", "{record}");
    assert!(record["counters"]["disk_parses"].as_u64().unwrap() >= 1);

    // Partial shape fallback keeps using the index for covered hits while
    // marking files outside the index with file_not_indexed.
    build_index(&dir);
    let partial = ripseek(
        dir.path(),
        &[
            "-a",
            "-F",
            "--shape",
            "--sort",
            "--no-ignore",
            "--timings",
            "needle",
            ".",
        ],
    );
    assert!(partial.status.success(), "{}", stderr(&partial));
    let record = timing_record(&partial);
    assert_eq!(record["tool"], "search_shape");
    assert_eq!(record["index_used"], true, "{record}");
    assert_eq!(record["fallback_reason"], "file_not_indexed", "{record}");
    assert!(record["counters"]["disk_parses"].as_u64().unwrap() >= 1);
}

#[test]
fn edit_warns_on_public_api_symbol_with_callers_and_still_applies() {
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    build_index(&dir);

    let patch = edit_patch("let value = 1;", "let value = 2;");
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    let diff = stdout(&output);
    assert!(diff.contains("+    let value = 2;"), "{diff}");
    let errors = stderr(&output);
    assert!(
        errors.contains(
            "warning: src/lib.rs: edit modifies public API symbol 'helper' with 1 caller(s)"
        ),
        "{errors}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs"))
            .unwrap()
            .matches("let value = 2;")
            .count(),
        1
    );
}

#[test]
fn edit_warns_for_insertions_inside_public_api_symbol() {
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    build_index(&dir);

    let patch = edit_patch("let value = 1;", "let value = 1;\n    let extra = 2;");
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    let errors = stderr(&output);
    assert!(
        errors.contains(
            "warning: src/lib.rs: edit modifies public API symbol 'helper' with 1 caller(s)"
        ),
        "{errors}"
    );
}

#[test]
fn edit_public_api_warning_is_silent_for_private_uncalled_missing_stale_and_corrupt_indexes() {
    // Private symbol with a caller in the fresh index.
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    build_index(&dir);
    let patch = edit_patch("let private_value = 2;", "let private_value = 4;");
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));

    // Public symbol with zero callers.
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    build_index(&dir);
    let patch = edit_patch("let uncalled_value = 3;", "let uncalled_value = 5;");
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));

    // Missing index: edits still work and never build an index implicitly.
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    let patch = edit_patch("let value = 1;", "let value = 2;");
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    assert!(!dir.path().join(".ripseek").join("index.bin").exists());

    // Stale index for the file being edited.
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    build_index(&dir);
    let fixture = fs::read_to_string(dir.path().join("src/lib.rs")).unwrap();
    dir.write("src/lib.rs", format!("{fixture}\n// stale comment\n"));
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));

    // Corrupt index.
    let dir = TestDir::new();
    write_edit_fixture(&dir);
    build_index(&dir);
    dir.write(".ripseek/index.bin", b"corrupt index bytes");
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--no-hooks"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
}
