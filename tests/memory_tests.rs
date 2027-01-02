mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::{json, Value};
use std::fs;
use std::process::Output;
use std::time::{Duration, UNIX_EPOCH};

fn read_session_json(dir: &TestDir, session: &str) -> Value {
    let path = dir
        .path()
        .join(".ripseek")
        .join("sessions")
        .join(format!("{session}.json"));
    serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
}

fn session_path(dir: &TestDir, session: &str) -> std::path::PathBuf {
    dir.path()
        .join(".ripseek")
        .join("sessions")
        .join(format!("{session}.json"))
}

fn edit_files(dir: &TestDir, edits: Value) -> Output {
    dir.write("patch.json", serde_json::to_string(&edits).unwrap());
    ripseek(dir.path(), &["edit", "--patch-file", "patch.json"])
}

#[test]
fn concurrent_session_reads_preserve_disjoint_ranges_until_revision_changes() {
    let dir = TestDir::new();
    let content = "line\n".repeat(100);
    dir.write("lines.txt", &content);
    let read = |target: &str| ripseek(dir.path(), &["read", "--session", "shared", target]);
    let targets = ["lines.txt:1-20", "lines.txt:80-100"];
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for target in &targets {
            scope.spawn(|| {
                start.wait();
                let result = read(target);
                assert!(result.status.success(), "{}", stderr(&result));
                assert!(stdout(&result).contains(" | line"));
            });
        }
    });
    for target in targets {
        let result = read(target);
        assert!(result.status.success(), "{}", stderr(&result));
        assert!(
            stdout(&result).contains("unchanged @"),
            "{}",
            stdout(&result)
        );
    }
    dir.write("lines.txt", content.replacen("line", "edit", 1));
    for (target, expected) in targets.into_iter().zip(["1 | edit", "80 | line"]) {
        let result = read(target);
        assert!(result.status.success(), "{}", stderr(&result));
        assert!(stdout(&result).contains(expected), "{}", stdout(&result));
    }
}

#[test]
fn read_session_saves_hash_and_stubs_unchanged_reads() {
    let dir = TestDir::new();
    dir.write("src/a.txt", "abc");

    let first = ripseek(dir.path(), &["read", "--session", "agent-1", "src/a.txt"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let first_out = stdout(&first);
    assert!(
        first_out.contains("== src/a.txt ==\n1 | abc"),
        "{first_out}"
    );
    assert!(!first_out.contains("unchanged"), "{first_out}");

    let session = read_session_json(&dir, "agent-1");
    assert_eq!(session["version"], 1);
    assert_eq!(session["session"], "agent-1");
    assert_eq!(
        session["files"]["src/a.txt"]["hash"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(session["files"]["src/a.txt"]["full"], true);
    assert_eq!(session["files"]["src/a.txt"]["ranges"], json!([]));

    let second = ripseek(dir.path(), &["read", "--session", "agent-1", "src/a.txt"]);
    assert!(second.status.success(), "{}", stderr(&second));
    let second_out = stdout(&second);
    assert!(
        second_out.contains("== src/a.txt ==\nunchanged @ba7816bf8f01"),
        "{second_out}"
    );
    assert!(!second_out.contains("1 | abc"), "{second_out}");

    let json_stub = ripseek(
        dir.path(),
        &["read", "--session", "agent-1", "--json", "src/a.txt"],
    );
    assert!(json_stub.status.success(), "{}", stderr(&json_stub));
    let records = json_lines(&json_stub);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        records[0],
        json!({
            "type": "unchanged",
            "path": "src/a.txt",
            "hash": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "short_hash": "ba7816bf8f01",
            "text": "unchanged @ba7816bf8f01"
        })
    );

    let other = ripseek(dir.path(), &["read", "--session", "agent-2", "src/a.txt"]);
    assert!(other.status.success(), "{}", stderr(&other));
    assert!(stdout(&other).contains("1 | abc"), "{}", stdout(&other));
    assert!(!stdout(&other).contains("unchanged"), "{}", stdout(&other));
    assert_eq!(
        read_session_json(&dir, "agent-2")["files"]["src/a.txt"]["hash"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let stateless = ripseek(dir.path(), &["read", "src/a.txt"]);
    assert!(stateless.status.success(), "{}", stderr(&stateless));
    assert!(
        stdout(&stateless).contains("1 | abc"),
        "{}",
        stdout(&stateless)
    );
}

#[test]
fn delta_uses_default_session_and_changed_files_reset_stub() {
    let dir = TestDir::new();
    dir.write("a.txt", "abc");

    let first = ripseek(dir.path(), &["read", "--delta", "a.txt"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert!(stdout(&first).contains("1 | abc"), "{}", stdout(&first));
    let default = read_session_json(&dir, "default");
    assert_eq!(
        default["files"]["a.txt"]["hash"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let second = ripseek(dir.path(), &["read", "--delta", "a.txt"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(
        stdout(&second).contains("unchanged @ba7816bf8f01"),
        "{}",
        stdout(&second)
    );

    dir.write("a.txt", "abcd");
    let changed = ripseek(dir.path(), &["read", "--delta", "a.txt"]);
    assert!(changed.status.success(), "{}", stderr(&changed));
    let changed_out = stdout(&changed);
    assert!(changed_out.contains("1 | abcd"), "{changed_out}");
    assert!(!changed_out.contains("unchanged"), "{changed_out}");
    assert_eq!(
        read_session_json(&dir, "default")["files"]["a.txt"]["hash"],
        "88d4266fd4e6338d13b845fcf289579d209c897823b9217da3e161936f031589"
    );

    let refreshed = ripseek(dir.path(), &["read", "--delta", "a.txt"]);
    assert!(refreshed.status.success(), "{}", stderr(&refreshed));
    assert!(
        stdout(&refreshed).contains("unchanged @88d4266fd4e6"),
        "{}",
        stdout(&refreshed)
    );
}

#[test]
fn repeated_session_ranges_share_one_save_and_unchanged_reads_skip_writes() {
    let dir = TestDir::new();
    dir.write("lines.txt", "alpha\nbeta\ngamma\ndelta\nepsilon\n");

    let first = ripseek(
        dir.path(),
        &[
            "read",
            "--session",
            "batch",
            "lines.txt:2-3",
            "lines.txt:4-5",
        ],
    );
    assert!(first.status.success(), "{}", stderr(&first));
    let first_out = stdout(&first);
    assert!(
        first_out.contains("== lines.txt:2-3 ==\n2 | beta\n3 | gamma"),
        "{first_out}"
    );
    assert!(
        first_out.contains("== lines.txt:4-5 ==\n4 | delta\n5 | epsilon"),
        "{first_out}"
    );
    assert_eq!(
        read_session_json(&dir, "batch")["files"]["lines.txt"]["ranges"],
        json!([[2, 5]])
    );

    let path = session_path(&dir, "batch");
    let marker = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    {
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(marker).unwrap();
    }
    let marker = fs::metadata(&path).unwrap().modified().unwrap();
    let bytes_before = fs::read(&path).unwrap();

    let repeated = ripseek(
        dir.path(),
        &[
            "read",
            "--session",
            "batch",
            "lines.txt:2-3",
            "lines.txt:4-5",
        ],
    );
    assert!(repeated.status.success(), "{}", stderr(&repeated));
    let repeated_out = stdout(&repeated);
    assert_eq!(
        repeated_out.matches("unchanged @").count(),
        2,
        "{repeated_out}"
    );
    assert!(!repeated_out.contains("beta"), "{repeated_out}");
    assert!(!repeated_out.contains("epsilon"), "{repeated_out}");
    assert_eq!(
        fs::metadata(&path).unwrap().modified().unwrap(),
        marker,
        "unchanged session read must not rewrite the session file"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes_before);
}

#[test]
fn read_session_detects_same_size_rewrite_with_preserved_mtime() {
    let dir = TestDir::new();
    dir.write("a.txt", "abc");

    let first = ripseek(dir.path(), &["read", "--session", "strong", "a.txt"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let old_session = read_session_json(&dir, "strong");
    let old_hash = old_session["files"]["a.txt"]["hash"]
        .as_str()
        .unwrap()
        .to_string();

    let path = dir.path().join("a.txt");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "xyz").unwrap();
    {
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
    }

    let second = ripseek(dir.path(), &["read", "--session", "strong", "a.txt"]);
    assert!(second.status.success(), "{}", stderr(&second));
    let second_out = stdout(&second);
    assert!(second_out.contains("1 | xyz"), "{second_out}");
    assert!(!second_out.contains("unchanged"), "{second_out}");
    assert!(!second_out.contains("1 | abc"), "{second_out}");
    let new_hash = read_session_json(&dir, "strong")["files"]["a.txt"]["hash"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new_hash, old_hash);
}

#[test]
fn partial_reads_track_merged_ranges_and_stub_only_covered_requests() {
    let dir = TestDir::new();
    dir.write("lines.txt", "alpha\nbeta\ngamma\ndelta\nepsilon\n");
    let read = |target: &str| ripseek(dir.path(), &["read", "--session", "ranges", target]);

    let first = read("lines.txt:2-3");
    assert!(first.status.success(), "{}", stderr(&first));
    let first_out = stdout(&first);
    assert!(first_out.contains("2 | beta\n3 | gamma"), "{first_out}");
    assert!(!first_out.contains("alpha"), "{first_out}");
    let session = read_session_json(&dir, "ranges");
    assert_eq!(session["files"]["lines.txt"]["full"], false);
    assert_eq!(session["files"]["lines.txt"]["ranges"], json!([[2, 3]]));

    let second = read("lines.txt:4-5");
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stdout(&second).contains("4 | delta\n5 | epsilon"));
    let session = read_session_json(&dir, "ranges");
    assert_eq!(session["files"]["lines.txt"]["full"], false);
    assert_eq!(session["files"]["lines.txt"]["ranges"], json!([[2, 5]]));

    let covered = read("lines.txt:3-4");
    assert!(covered.status.success(), "{}", stderr(&covered));
    let covered_out = stdout(&covered);
    assert!(covered_out.contains("unchanged @"), "{covered_out}");
    assert!(!covered_out.contains("gamma"), "{covered_out}");

    let expanded = read("lines.txt:1-2");
    assert!(expanded.status.success(), "{}", stderr(&expanded));
    let expanded_out = stdout(&expanded);
    assert!(
        expanded_out.contains("1 | alpha\n2 | beta"),
        "{expanded_out}"
    );
    assert!(!expanded_out.contains("gamma"), "{expanded_out}");
    let session = read_session_json(&dir, "ranges");
    assert_eq!(session["files"]["lines.txt"]["ranges"], json!([[1, 5]]));

    let full = read("lines.txt");
    assert!(full.status.success(), "{}", stderr(&full));
    let full_out = stdout(&full);
    assert!(full_out.contains("5 | epsilon"), "{full_out}");
    let session = read_session_json(&dir, "ranges");
    assert_eq!(session["files"]["lines.txt"]["full"], true);
    assert_eq!(session["files"]["lines.txt"]["ranges"], json!([]));

    let stub = read("lines.txt");
    assert!(stub.status.success(), "{}", stderr(&stub));
    let stub_out = stdout(&stub);
    assert!(stub_out.contains("unchanged @"), "{stub_out}");
    assert!(!stub_out.contains("alpha"), "{stub_out}");
}

#[test]
fn empty_session_reads_leave_coverage_untouched() {
    let dir = TestDir::new();
    dir.write("lines.txt", "alpha\nbeta\ngamma\n");
    dir.write("empty.txt", "");
    let read = |args: &[&str]| {
        let mut command = vec!["read", "--session", "empty-range"];
        command.extend_from_slice(args);
        let result = ripseek(dir.path(), &command);
        assert!(result.status.success(), "{args:?}: {}", stderr(&result));
        result
    };

    let empty = read(&["--limit", "0", "lines.txt"]);
    assert!(stdout(&empty).contains("-- lines 0 of 3 --"));
    let wrote_empty_session = session_path(&dir, "empty-range").exists();
    let first = read(&["lines.txt:1"]);
    assert!(stdout(&first).contains("1 | alpha"));
    assert!(!wrote_empty_session);

    let coverage = read_session_json(&dir, "empty-range");
    let empty_windows: &[&[&str]] = &[
        &["--limit", "0", "lines.txt"],
        &["--skip", "1", "--limit", "0", "lines.txt"],
        &["--skip", "5", "lines.txt"],
        &["empty.txt"],
        &["empty.txt:1-3"],
    ];
    for args in empty_windows {
        let output = stdout(&read(args));
        assert!(output.contains("-- lines 0 of"), "{output}");
        assert!(!output.contains("unchanged @"), "{output}");
        assert_eq!(read_session_json(&dir, "empty-range"), coverage);
    }

    let clamped = read(&["lines.txt:3-10"]);
    assert!(stdout(&clamped).contains("3 | gamma"));
    assert!(stderr(&clamped).contains("clamped to 3"));
    assert_eq!(
        read_session_json(&dir, "empty-range")["files"]["lines.txt"]["ranges"],
        json!([[1, 1], [3, 3]])
    );
}

#[test]
fn session_reads_recover_legacy_empty_ranges_and_preserve_valid_coverage() {
    let dir = TestDir::new();
    dir.write("lines.txt", "alpha\nbeta\ngamma\n");
    let read = |target| ripseek(dir.path(), &["read", "--session", "legacy", target]);
    let initial = read("lines.txt:3");
    assert!(initial.status.success(), "{}", stderr(&initial));
    let mut session = read_session_json(&dir, "legacy");
    let path = session_path(&dir, "legacy");
    session["files"]["lines.txt"]["ranges"] = json!([[1, 0], [2, 1], [3, 3]]);
    fs::write(&path, session.to_string()).unwrap();

    let covered = read("lines.txt:3");
    assert!(covered.status.success(), "{}", stderr(&covered));
    assert!(stdout(&covered).contains("unchanged @"));
    let uncovered = read("lines.txt:1");
    assert!(uncovered.status.success(), "{}", stderr(&uncovered));
    assert!(stdout(&uncovered).contains("1 | alpha"));
    assert_eq!(
        read_session_json(&dir, "legacy")["files"]["lines.txt"]["ranges"],
        json!([[1, 1], [3, 3]])
    );

    for range in [json!([0, 0]), json!([3, 1])] {
        session["files"]["lines.txt"]["ranges"] = json!([[1, 0], range]);
        fs::write(&path, session.to_string()).unwrap();
        let invalid = read("lines.txt:1");
        assert_eq!(invalid.status.code(), Some(2));
        assert!(
            stderr(&invalid).contains("invalid range"),
            "{}",
            stderr(&invalid)
        );
    }
}

#[test]
fn read_rejects_invalid_session_ids() {
    let dir = TestDir::new();
    dir.write("a.txt", "abc");

    let output = ripseek(dir.path(), &["read", "--session", "../escape", "a.txt"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("invalid session id"),
        "{}",
        stderr(&output)
    );
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    assert!(!dir.path().join(".ripseek").join("sessions").exists());
}

#[test]
fn memory_cli_adds_lists_checks_and_persists_facts() {
    let dir = TestDir::new();
    dir.write("src/auth/token.txt", "token\n");
    dir.write("src/auth/deep/nested.txt", "nested\n");
    dir.write("docs/guide.md", "guide\n");
    dir.write("src/main.rs", "fn main() {}\n");

    let empty = ripseek(dir.path(), &["memory"]);
    assert!(empty.status.success(), "{}", stderr(&empty));
    assert_eq!(stdout(&empty).trim(), "no facts recorded");

    let add_docs = ripseek(
        dir.path(),
        &["memory", "add", "*.md", "docs use ASCII arrows"],
    );
    assert!(add_docs.status.success(), "{}", stderr(&add_docs));
    assert_eq!(
        stdout(&add_docs).trim(),
        "added fact [*.md] docs use ASCII arrows"
    );

    let add_auth = ripseek(
        dir.path(),
        &[
            "memory",
            "add",
            "src/auth/**",
            "auth tokens use UTC seconds",
        ],
    );
    assert!(add_auth.status.success(), "{}", stderr(&add_auth));
    assert_eq!(
        stdout(&add_auth).trim(),
        "added fact [src/auth/**] auth tokens use UTC seconds"
    );

    let duplicate = ripseek(
        dir.path(),
        &["memory", "add", "*.md", "docs use ASCII arrows"],
    );
    assert!(duplicate.status.success(), "{}", stderr(&duplicate));
    assert_eq!(
        stdout(&duplicate).trim(),
        "fact already exists [*.md] docs use ASCII arrows"
    );

    let facts_path = dir.path().join(".ripseek").join("facts.json");
    let stored: Value = serde_json::from_str(&fs::read_to_string(&facts_path).unwrap()).unwrap();
    assert_eq!(
        stored,
        json!({
            "version": 1,
            "facts": [
                {"glob": "*.md", "fact": "docs use ASCII arrows"},
                {"glob": "src/auth/**", "fact": "auth tokens use UTC seconds"}
            ]
        })
    );

    let list = ripseek(dir.path(), &["memory", "list"]);
    assert!(list.status.success(), "{}", stderr(&list));
    assert_eq!(
        stdout(&list),
        "[*.md] docs use ASCII arrows\n[src/auth/**] auth tokens use UTC seconds\n"
    );
    let default_list = ripseek(dir.path(), &["memory"]);
    assert!(default_list.status.success(), "{}", stderr(&default_list));
    assert_eq!(stdout(&default_list), stdout(&list));

    let list_json = ripseek(dir.path(), &["memory", "list", "--json"]);
    assert!(list_json.status.success(), "{}", stderr(&list_json));
    let records = json_lines(&list_json);
    assert_eq!(
        records,
        vec![
            json!({"type": "fact", "glob": "*.md", "fact": "docs use ASCII arrows"}),
            json!({
                "type": "fact",
                "glob": "src/auth/**",
                "fact": "auth tokens use UTC seconds"
            })
        ]
    );

    let validate = ripseek(dir.path(), &["memory", "check"]);
    assert!(validate.status.success(), "{}", stderr(&validate));
    assert_eq!(stdout(&validate).trim(), "2 fact(s) valid");
    let validate_json = ripseek(dir.path(), &["memory", "check", "--json"]);
    assert!(validate_json.status.success(), "{}", stderr(&validate_json));
    assert_eq!(
        json_lines(&validate_json),
        vec![json!({"type": "check", "valid": true, "facts": 2})]
    );

    let check_paths = ripseek(
        dir.path(),
        &[
            "memory",
            "check",
            "src/auth/token.txt",
            "src/auth/deep/nested.txt",
            "docs/guide.md",
            "src/main.rs",
            "src/auth/missing.txt",
            "missing.txt",
        ],
    );
    assert!(check_paths.status.success(), "{}", stderr(&check_paths));
    let expected = "\
src/auth/token.txt:
  [src/auth/**] auth tokens use UTC seconds
src/auth/deep/nested.txt:
  [src/auth/**] auth tokens use UTC seconds
docs/guide.md:
  [*.md] docs use ASCII arrows
src/main.rs: no matching facts
src/auth/missing.txt:
  [src/auth/**] auth tokens use UTC seconds
missing.txt: no matching facts
";
    assert_eq!(stdout(&check_paths), expected);

    let check_json = ripseek(
        dir.path(),
        &["memory", "check", "--json", "docs/guide.md", "missing.txt"],
    );
    assert!(check_json.status.success(), "{}", stderr(&check_json));
    assert_eq!(
        json_lines(&check_json),
        vec![
            json!({
                "type": "fact_match",
                "path": "docs/guide.md",
                "glob": "*.md",
                "fact": "docs use ASCII arrows"
            }),
            json!({
                "type": "fact_match",
                "path": "missing.txt",
                "glob": null,
                "fact": null
            })
        ]
    );
}

#[test]
fn read_and_edit_attach_matching_facts() {
    let dir = TestDir::new();
    dir.write("src/auth/token.txt", "token\n");
    dir.write("docs/guide.md", "guide\n");
    dir.write("src/main.rs", "fn main() {}\n");
    for (glob, fact) in [
        ("*.md", "docs use ASCII arrows"),
        ("src/auth/**", "auth tokens use UTC seconds"),
    ] {
        let add = ripseek(dir.path(), &["memory", "add", glob, fact]);
        assert!(add.status.success(), "{}", stderr(&add));
    }

    let read = ripseek(
        dir.path(),
        &["read", "src/auth/token.txt", "docs/guide.md", "src/main.rs"],
    );
    assert!(read.status.success(), "{}", stderr(&read));
    let out = stdout(&read);
    assert!(out.contains("== src/auth/token.txt ==\n1 | token"), "{out}");
    assert!(out.contains("== docs/guide.md ==\n1 | guide"), "{out}");
    assert!(out.ends_with(
        "== facts ==\n[*.md] docs use ASCII arrows\n[src/auth/**] auth tokens use UTC seconds\n"
    ), "{out}");

    let read_json = ripseek(dir.path(), &["read", "--json", "src/auth/token.txt"]);
    assert!(read_json.status.success(), "{}", stderr(&read_json));
    let records = json_lines(&read_json);
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[0]["type"], "line");
    assert_eq!(
        records[1],
        json!({
            "type": "fact",
            "glob": "src/auth/**",
            "fact": "auth tokens use UTC seconds"
        })
    );

    let edit = edit_files(
        &dir,
        json!([
            {"file": "src/auth/token.txt", "search": "token", "replace": "token2"},
            {"file": "docs/guide.md", "search": "guide", "replace": "guide2"}
        ]),
    );
    assert!(edit.status.success(), "{}", stderr(&edit));
    let err = stderr(&edit);
    assert!(err.contains("fact [*.md] docs use ASCII arrows"), "{err}");
    assert!(
        err.contains("fact [src/auth/**] auth tokens use UTC seconds"),
        "{err}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("src/auth/token.txt")).unwrap(),
        "token2\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("docs/guide.md")).unwrap(),
        "guide2\n"
    );
}

#[test]
fn malformed_facts_warn_on_read_and_edit_but_fail_memory() {
    let dir = TestDir::new();
    dir.write("a.txt", "abc");
    dir.write(
        "patch.json",
        serde_json::to_string(&json!([
            {"file": "a.txt", "search": "abc", "replace": "abcd"}
        ]))
        .unwrap(),
    );
    dir.write(".ripseek/facts.json", "{ not valid json");

    let read = ripseek(dir.path(), &["read", "a.txt"]);
    assert!(read.status.success(), "{}", stderr(&read));
    assert!(stdout(&read).contains("1 | abc"), "{}", stdout(&read));
    let read_err = stderr(&read);
    assert!(read_err.contains("warning:"), "{read_err}");
    assert!(read_err.contains("invalid facts file"), "{read_err}");
    assert!(read_err.contains("invalid facts JSON"), "{read_err}");

    let edit = ripseek(dir.path(), &["edit", "--patch-file", "patch.json"]);
    assert!(edit.status.success(), "{}", stderr(&edit));
    let edit_err = stderr(&edit);
    assert!(edit_err.contains("warning:"), "{edit_err}");
    assert!(edit_err.contains("invalid facts file"), "{edit_err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "abcd"
    );

    for args in [
        vec!["memory", "list"],
        vec!["memory", "check"],
        vec!["memory", "add", "*.txt", "new fact"],
    ] {
        let output = ripseek(dir.path(), &args);
        assert_eq!(output.status.code(), Some(2), "args={args:?}");
        assert!(stdout(&output).is_empty(), "args={args:?}");
        let err = stderr(&output);
        assert!(err.contains("invalid facts file"), "{err}");
        assert!(err.contains("invalid facts JSON"), "{err}");
    }

    dir.write(
        ".ripseek/facts.json",
        serde_json::to_string(&json!({"version": 2, "facts": []})).unwrap(),
    );
    let read_wrong = ripseek(dir.path(), &["read", "a.txt"]);
    assert!(read_wrong.status.success(), "{}", stderr(&read_wrong));
    assert!(
        stderr(&read_wrong).contains("unsupported facts version 2"),
        "{}",
        stderr(&read_wrong)
    );
    let list_wrong = ripseek(dir.path(), &["memory", "list"]);
    assert_eq!(list_wrong.status.code(), Some(2));
    assert!(
        stderr(&list_wrong).contains("unsupported facts version 2"),
        "{}",
        stderr(&list_wrong)
    );
}

#[test]
fn memory_add_rejects_invalid_globs_and_facts() {
    let dir = TestDir::new();

    for (args, expected) in [
        (
            vec!["memory", "add", "../escape", "bad"],
            "invalid fact glob",
        ),
        (
            vec!["memory", "add", "src/**", "   "],
            "fact must not be empty",
        ),
        (
            vec!["memory", "add", "src/**", "line1\nline2"],
            "fact must be a single line",
        ),
    ] {
        let output = ripseek(dir.path(), &args);
        assert_eq!(output.status.code(), Some(2), "args={args:?}");
        let err = stderr(&output);
        assert!(err.contains(expected), "{err}");
        assert!(stdout(&output).is_empty(), "args={args:?}");
        assert!(!dir.path().join(".ripseek").join("facts.json").exists());
    }
}
