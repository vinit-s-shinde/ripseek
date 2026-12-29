mod common;

use common::{ripseek, ripseek_with_stdin, stderr, stdout, TestDir};
use std::fs;

#[test]
fn edit_applies_validated_atomic_patch_and_prints_diff() {
    let dir = TestDir::new();
    dir.write("src/main.rs", "fn main() {\n    old_call();\n}\n");
    dir.write("ws.rs", "fn   alpha() {\n    let x = 1;\n}\n");
    let edits = serde_json::json!([
        {"file": "src/main.rs", "search": "old_call()", "replace": "new_call()"},
        {"file": "ws.rs", "search": "fn alpha() {\n  let x = 1;\n}", "replace": "fn alpha() {}"}
    ]);
    dir.write("patch.json", serde_json::to_string(&edits).unwrap());

    let output = ripseek(dir.path(), &["edit", "--patch-file", "patch.json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let diff = stdout(&output);
    assert!(diff.contains("--- src/main.rs"), "{diff}");
    assert!(diff.contains("+++ src/main.rs"), "{diff}");
    assert!(diff.contains("@@"), "{diff}");
    assert!(diff.contains("-    old_call();"), "{diff}");
    assert!(diff.contains("+    new_call();"), "{diff}");
    assert!(diff.contains("ws.rs"), "{diff}");

    assert_eq!(
        fs::read_to_string(dir.path().join("src/main.rs")).unwrap(),
        "fn main() {\n    new_call();\n}\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("ws.rs")).unwrap(),
        "fn alpha() {}\n"
    );
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("ripseek-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );
}

#[test]
fn edit_aborts_all_writes_on_conflicts_and_reports_lines() {
    let dir = TestDir::new();
    dir.write("good.rs", "fn good() {\n    let unique = 1;\n}\n");
    dir.write("dup.rs", "let x = 1;\nlet y = 2;\nlet x = 3;\n");
    let edits = serde_json::json!([
        {"file": "good.rs", "search": "unique = 1", "replace": "changed = 2"},
        {"file": "dup.rs", "search": "let x", "replace": "let z"},
        {"file": "dup.rs", "search": "does not exist", "replace": "nope"}
    ]);
    dir.write("bad.json", serde_json::to_string(&edits).unwrap());

    let output = ripseek(dir.path(), &["edit", "--patch-file", "bad.json"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let err = stderr(&output);
    assert!(err.contains("aborted"), "{err}");
    assert!(err.contains("no files were modified"), "{err}");
    assert!(err.contains("line(s) 1, 3"), "{err}");
    assert!(err.contains("0 matches"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("good.rs")).unwrap(),
        "fn good() {\n    let unique = 1;\n}\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("dup.rs")).unwrap(),
        "let x = 1;\nlet y = 2;\nlet x = 3;\n"
    );
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("ripseek-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files left behind: {leftovers:?}"
    );
}

#[test]
fn edit_warns_on_introduced_syntax_errors_and_reads_stdin() {
    let dir = TestDir::new();
    dir.write("broken.rs", "fn main() {\n    let x = 1;\n}\n");
    let patch = serde_json::to_string(&serde_json::json!([
        {"file": "broken.rs", "search": "let x = 1;", "replace": "let x = ;"}
    ]))
    .unwrap();

    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("warning"), "{err}");
    assert!(err.to_lowercase().contains("syntax"), "{err}");
    assert!(
        stdout(&output).contains("+    let x = ;"),
        "{}",
        stdout(&output)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("broken.rs")).unwrap(),
        "fn main() {\n    let x = ;\n}\n"
    );

    let invalid = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], "not json");
    assert_eq!(invalid.status.code(), Some(2));
    assert!(stderr(&invalid).contains("invalid edit JSON"));
}

#[test]
fn edit_applies_sequential_edits_across_path_spellings() {
    let dir = TestDir::new();
    dir.write("nested/seq.txt", "alpha\nbeta\n");
    let edits = serde_json::json!([
        {"file": "nested/seq.txt", "search": "alpha", "replace": "beta"},
        {"file": "./nested/../nested/seq.txt", "search": "beta\nbeta", "replace": "gamma"}
    ]);
    dir.write("patch.json", serde_json::to_string(&edits).unwrap());

    let output = ripseek(dir.path(), &["edit", "--patch-file", "patch.json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let diff = stdout(&output);
    assert_eq!(diff.matches("--- ").count(), 1, "{diff}");
    assert!(diff.contains("--- nested/seq.txt"), "{diff}");
    assert!(diff.contains("@@ -1,2 +1,1 @@"), "{diff}");
    assert!(diff.contains("-alpha\n-beta\n+gamma"), "{diff}");
    assert_eq!(
        fs::read_to_string(dir.path().join("nested/seq.txt")).unwrap(),
        "gamma\n"
    );
}

#[test]
fn edit_reports_ambiguous_whitespace_fallback_and_missing_files() {
    let dir = TestDir::new();
    dir.write(
        "ambig.rs",
        "fn a() {\n   value();\n}\n\nfn a() {\n\tvalue();\n}\n",
    );
    let ambiguous = serde_json::json!([
        {"file": "ambig.rs", "search": "fn a() {\n  value();\n}", "replace": "fn a() {}"}
    ]);
    dir.write("ambig.json", serde_json::to_string(&ambiguous).unwrap());

    let output = ripseek(dir.path(), &["edit", "--patch-file", "ambig.json"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let err = stderr(&output);
    assert!(err.contains("whitespace-normalized"), "{err}");
    assert!(err.contains("matched 2 times"), "{err}");
    assert!(err.contains("line(s) 1, 5"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("ambig.rs")).unwrap(),
        "fn a() {\n   value();\n}\n\nfn a() {\n\tvalue();\n}\n"
    );

    dir.write("spaced.rs", "fn   spaced() {\n\tlet value = 1;\n}\n");
    let fallback = serde_json::json!([
        {"file": "spaced.rs", "search": "fn spaced() {\n  let value = 1;\n}", "replace": "fn spaced() {}"}
    ]);
    dir.write("fallback.json", serde_json::to_string(&fallback).unwrap());
    let applied = ripseek(dir.path(), &["edit", "--patch-file", "fallback.json"]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    let diff = stdout(&applied);
    assert!(diff.contains("-fn   spaced() {"), "{diff}");
    assert!(diff.contains("-\tlet value = 1;"), "{diff}");
    assert!(diff.contains("+fn spaced() {}"), "{diff}");
    assert_eq!(
        fs::read_to_string(dir.path().join("spaced.rs")).unwrap(),
        "fn spaced() {}\n"
    );

    dir.write("safe.rs", "fn safe() {\n    let keep = 1;\n}\n");
    let missing = serde_json::json!([
        {"file": "missing-a.rs", "search": "x", "replace": "y"},
        {"file": "safe.rs", "search": "keep = 1", "replace": "keep = 2"},
        {"file": "missing-b.rs", "search": "x", "replace": "y"}
    ]);
    dir.write("missing.json", serde_json::to_string(&missing).unwrap());
    let aborted = ripseek(dir.path(), &["edit", "--patch-file", "missing.json"]);
    assert_eq!(aborted.status.code(), Some(2));
    assert!(stdout(&aborted).is_empty(), "{}", stdout(&aborted));
    let missing_err = stderr(&aborted);
    assert!(missing_err.contains("edit #1"), "{missing_err}");
    assert!(missing_err.contains("missing-a.rs"), "{missing_err}");
    assert!(missing_err.contains("edit #3"), "{missing_err}");
    assert!(missing_err.contains("missing-b.rs"), "{missing_err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("safe.rs")).unwrap(),
        "fn safe() {\n    let keep = 1;\n}\n"
    );
}

#[test]
fn edit_handles_empty_noop_and_preexisting_syntax_errors() {
    let dir = TestDir::new();
    dir.write("noop.txt", "same\n");
    dir.write(
        "preexisting.rs",
        "fn main() {\n    let x = ;\n    let keep = 1;\n}\n",
    );

    let empty = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], "[]");
    assert!(empty.status.success(), "{}", stderr(&empty));
    assert!(stdout(&empty).is_empty(), "{}", stdout(&empty));
    assert!(stderr(&empty).is_empty(), "{}", stderr(&empty));

    let noop_patch = serde_json::to_string(&serde_json::json!([
        {"file": "noop.txt", "search": "same", "replace": "same"}
    ]))
    .unwrap();
    let noop = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &noop_patch);
    assert!(noop.status.success(), "{}", stderr(&noop));
    assert!(stdout(&noop).is_empty(), "{}", stdout(&noop));
    assert!(stderr(&noop).is_empty(), "{}", stderr(&noop));
    assert_eq!(
        fs::read_to_string(dir.path().join("noop.txt")).unwrap(),
        "same\n"
    );

    let preexisting_patch = serde_json::to_string(&serde_json::json!([
        {"file": "preexisting.rs", "search": "let keep = 1;", "replace": "let keep = 2;"}
    ]))
    .unwrap();
    let preexisting = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &preexisting_patch);
    assert!(preexisting.status.success(), "{}", stderr(&preexisting));
    assert!(
        !stderr(&preexisting).contains("warning"),
        "pre-existing syntax errors should not warn: {}",
        stderr(&preexisting)
    );
    assert!(
        stdout(&preexisting).contains("+    let keep = 2;"),
        "{}",
        stdout(&preexisting)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("preexisting.rs")).unwrap(),
        "fn main() {\n    let x = ;\n    let keep = 2;\n}\n"
    );

    dir.write("notes.txt", "plain text\n");
    let plain_patch = serde_json::to_string(&serde_json::json!([
        {"file": "notes.txt", "search": "plain text", "replace": "let broken = ;"}
    ]))
    .unwrap();
    let plain = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &plain_patch);
    assert!(plain.status.success(), "{}", stderr(&plain));
    assert!(stderr(&plain).is_empty(), "{}", stderr(&plain));
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "let broken = ;\n"
    );
}

#[test]
fn edit_rejects_malformed_schema_and_non_utf8_files_without_partial_writes() {
    let dir = TestDir::new();
    let invalid_payloads = [
        ("{}", "must be an array"),
        ("[1]", "edit #1: expected an object"),
        (
            r#"[{"file":"a.txt","search":"x"}]"#,
            "missing required field 'replace'",
        ),
        (
            r#"[{"file":1,"search":"x","replace":"y"}]"#,
            "'file' must be a string",
        ),
        (
            r#"[{"file":"a.txt","search":"","replace":"y"}]"#,
            "'search' must not be empty",
        ),
    ];
    for (payload, expected) in invalid_payloads {
        let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], payload);
        assert_eq!(output.status.code(), Some(2), "payload: {payload}");
        assert!(stdout(&output).is_empty(), "payload: {payload}");
        assert!(
            stderr(&output).contains(expected),
            "payload {payload}: {}",
            stderr(&output)
        );
    }

    let missing_patch = ripseek(dir.path(), &["edit", "--patch-file", "absent.json"]);
    assert_eq!(missing_patch.status.code(), Some(2));
    assert!(
        stderr(&missing_patch).contains("failed to read edit patch file"),
        "{}",
        stderr(&missing_patch)
    );
    let no_source = ripseek(dir.path(), &["edit"]);
    assert_eq!(no_source.status.code(), Some(2));

    dir.write("good.txt", "keep this\n");
    dir.write("bad.bin", b"valid text\n\xFF\xFE\n".as_slice());
    let mixed_patch = serde_json::to_string(&serde_json::json!([
        {"file": "good.txt", "search": "keep this", "replace": "changed"},
        {"file": "bad.bin", "search": "valid text", "replace": "changed"}
    ]))
    .unwrap();
    let mixed = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &mixed_patch);
    assert_eq!(mixed.status.code(), Some(2));
    assert!(stdout(&mixed).is_empty(), "{}", stdout(&mixed));
    let mixed_err = stderr(&mixed);
    assert!(mixed_err.contains("aborted"), "{mixed_err}");
    assert!(mixed_err.contains("bad.bin"), "{mixed_err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("good.txt")).unwrap(),
        "keep this\n"
    );
    assert_eq!(
        fs::read(dir.path().join("bad.bin")).unwrap(),
        b"valid text\n\xFF\xFE\n"
    );
}

fn plan_token(stderr_text: &str) -> String {
    stderr_text
        .lines()
        .find_map(|line| line.strip_prefix("plan: "))
        .map(|line| line.trim().to_string())
        .filter(|line| line.starts_with("rsp1."))
        .unwrap_or_else(|| panic!("missing plan token in stderr: {stderr_text}"))
}

#[test]
fn edit_revision_span_and_symbol_preconditions_guard_matches() {
    let dir = TestDir::new();
    let original =
        "pub fn alpha() {\n    let value = 1;\n}\n\npub fn beta() {\n    let value = 2;\n}\n";
    dir.write("src/lib.rs", original);
    let hash = ripseek::hash::hash_bytes(original.as_bytes());

    let stale = serde_json::json!([
        {
            "file": "src/lib.rs",
            "search": "let value = 1;",
            "replace": "let value = 10;",
            "expected_hash": "0".repeat(64),
        }
    ]);
    dir.write("stale.json", serde_json::to_string(&stale).unwrap());
    let failed = ripseek(dir.path(), &["edit", "--patch-file", "stale.json"]);
    assert_eq!(failed.status.code(), Some(2));
    assert!(stdout(&failed).is_empty(), "{}", stdout(&failed));
    let err = stderr(&failed);
    assert!(err.contains("expected revision"), "{err}");
    assert!(err.contains(&hash), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        original
    );

    let start = original.find("let value = 2;").unwrap();
    let end = start + "let value = 2;".len();
    let valid = serde_json::json!([
        {
            "file": "src/lib.rs",
            "search": "let value = 2;",
            "replace": "let value = 3;",
            "expected_hash": format!("@{}", &hash[..12]),
            "expected_span": {"start": start, "end": end},
            "expected_symbol": "beta",
        }
    ]);
    dir.write("valid.json", serde_json::to_string(&valid).unwrap());
    let applied = ripseek(dir.path(), &["edit", "--patch-file", "valid.json"]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert!(stdout(&applied).contains("+    let value = 3;"));
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        original.replace("let value = 2;", "let value = 3;")
    );

    let symbol_start = original.find("let value = 1;").unwrap();
    let symbol_end = symbol_start + "let value = 1;".len();
    let wrong_symbol = serde_json::json!([
        {
            "file": "src/lib.rs",
            "search": "let value = 1;",
            "replace": "let value = 4;",
            "expected_span": [symbol_start, symbol_end],
            "expected_symbol": "beta",
        }
    ]);
    dir.write("symbol.json", serde_json::to_string(&wrong_symbol).unwrap());
    let before = fs::read_to_string(dir.path().join("src/lib.rs")).unwrap();
    let rejected = ripseek(dir.path(), &["edit", "--patch-file", "symbol.json"]);
    assert_eq!(rejected.status.code(), Some(2));
    let err = stderr(&rejected);
    assert!(err.contains("expected enclosing symbol 'beta'"), "{err}");
    assert!(err.contains("'alpha'"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        before
    );

    let wrong_span = serde_json::json!([
        {
            "file": "src/lib.rs",
            "search": "let value = 1;",
            "replace": "let value = 5;",
            "expected_span": {"start_byte": 0, "end_byte": 3},
        }
    ]);
    dir.write("span.json", serde_json::to_string(&wrong_span).unwrap());
    let rejected = ripseek(dir.path(), &["edit", "--patch-file", "span.json"]);
    assert_eq!(rejected.status.code(), Some(2));
    let err = stderr(&rejected);
    assert!(err.contains("expected span 0..3"), "{err}");
    assert!(
        err.contains(&format!("{symbol_start}..{symbol_end}")),
        "{err}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        before
    );
}

#[test]
fn edit_dry_run_plan_commit_agrees_and_stale_plan_fails_before_writes() {
    let dir = TestDir::new();
    let original = "fn demo() {\n    let value = 1;\n}\n";
    dir.write("src/demo.rs", original);
    let patch = serde_json::to_string(&serde_json::json!([
        {"file": "src/demo.rs", "search": "let value = 1;", "replace": "let value = 2;"}
    ]))
    .unwrap();

    let dry = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--dry-run"], &patch);
    assert!(dry.status.success(), "{}", stderr(&dry));
    let dry_diff = stdout(&dry);
    assert!(dry_diff.contains("-    let value = 1;"), "{dry_diff}");
    assert!(dry_diff.contains("+    let value = 2;"), "{dry_diff}");
    let token = plan_token(&stderr(&dry));
    assert_eq!(
        fs::read_to_string(dir.path().join("src/demo.rs")).unwrap(),
        original
    );
    assert!(!dir.path().join(".ripseek/undo").exists());

    let commit = ripseek(dir.path(), &["edit", "--plan", &token]);
    assert!(commit.status.success(), "{}", stderr(&commit));
    assert_eq!(stdout(&commit), dry_diff);
    assert!(dir.path().join(".ripseek/undo").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("src/demo.rs")).unwrap(),
        "fn demo() {\n    let value = 2;\n}\n"
    );

    let next_patch = serde_json::to_string(&serde_json::json!([
        {"file": "src/demo.rs", "search": "let value = 2;", "replace": "let value = 3;"}
    ]))
    .unwrap();
    let next_dry = ripseek_with_stdin(dir.path(), &["edit", "--stdin", "--dry-run"], &next_patch);
    assert!(next_dry.status.success(), "{}", stderr(&next_dry));
    let stale_token = plan_token(&stderr(&next_dry));
    let external = "fn demo() {\n    let value = 20;\n}\n";
    dir.write("src/demo.rs", external);

    let stale = ripseek(dir.path(), &["edit", "--plan", &stale_token]);
    assert_eq!(stale.status.code(), Some(2));
    assert!(stdout(&stale).is_empty(), "{}", stdout(&stale));
    let err = stderr(&stale);
    assert!(err.contains("stale"), "{err}");
    assert!(err.contains("no files were modified"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/demo.rs")).unwrap(),
        external
    );

    let wrong_payload = serde_json::to_string(&serde_json::json!([
        {"file": "src/demo.rs", "search": "let value = 2;", "replace": "let value = 9;"}
    ]))
    .unwrap();
    let mismatch = ripseek_with_stdin(
        dir.path(),
        &["edit", "--stdin", "--plan", &stale_token],
        &wrong_payload,
    );
    assert_eq!(mismatch.status.code(), Some(2));
    assert!(stdout(&mismatch).is_empty(), "{}", stdout(&mismatch));
    assert!(
        stderr(&mismatch).contains("payload does not match the edit plan"),
        "{}",
        stderr(&mismatch)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("src/demo.rs")).unwrap(),
        external
    );
}

#[test]
fn edit_tracks_moved_preexisting_syntax_errors_and_new_ones() {
    let dir = TestDir::new();
    let original = "fn bad() {\n    let broken = ;\n}\n\nfn good() {\n    let keep = 1;\n}\n";
    dir.write("source.rs", original);
    let patch = serde_json::to_string(&serde_json::json!([
        {"file": "source.rs", "search": "fn bad() {\n", "replace": "fn bad() {\n    let added = 1;\n"},
        {"file": "source.rs", "search": "let keep = 1;", "replace": "let keep = ;"}
    ]))
    .unwrap();
    let output = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &patch);
    assert!(output.status.success(), "{}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("warning"), "{err}");
    assert!(err.contains("introduced syntax error"), "{err}");
    assert!(err.contains("line(s) 7"), "{err}");
    assert!(!err.contains("line(s) 3"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("source.rs")).unwrap(),
        "fn bad() {\n    let added = 1;\n    let broken = ;\n}\n\nfn good() {\n    let keep = ;\n}\n"
    );

    let moved_only = "fn bad() {\n    let broken = ;\n}\n";
    dir.write("moved.rs", moved_only);
    let move_patch = serde_json::to_string(&serde_json::json!([
        {"file": "moved.rs", "search": "fn bad() {\n", "replace": "fn bad() {\n    let added = 1;\n"}
    ]))
    .unwrap();
    let moved = ripseek_with_stdin(dir.path(), &["edit", "--stdin"], &move_patch);
    assert!(moved.status.success(), "{}", stderr(&moved));
    assert!(
        !stderr(&moved).contains("warning"),
        "moved pre-existing error should not warn: {}",
        stderr(&moved)
    );
}
