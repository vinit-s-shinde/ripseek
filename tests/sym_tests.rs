mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::Value;

fn normalized_path(record: &Value) -> String {
    record["path"]
        .as_str()
        .unwrap_or_default()
        .replace('\\', "/")
}

fn write_symbol_fixture(dir: &TestDir) {
    dir.write(".gitignore", "ignored.rs\n");
    dir.write(
        "src/lib.rs",
        r#"pub struct Target {
    value: u32,
}

pub fn target(input: u32) -> u32 {
    let hidden = input + 1;
    hidden * 2
}

pub fn target_other() {}
"#,
    );
    dir.write(
        "src/app.py",
        r#"def other():
    return 0


def target(value):
    result = value + 1
    return result
"#,
    );
    dir.write(
        "src/Widget.java",
        r#"public class Widget {
    public int target(int value) {
        return value;
    }
}
"#,
    );
    dir.write(
        "src/app.ts",
        r#"export function target(value: number): number {
  const doubled = value * 2;
  return doubled;
}
"#,
    );
    dir.write("src/ignored.rs", "pub fn target() {}\n");
    dir.write("target/skip.rs", "pub fn target() {}\n");
    dir.write("node_modules/skip.js", "function target() {}\n");
    dir.write("notes.txt", "target\n");
}

#[test]
fn sym_finds_cross_language_definitions_with_exact_spans() {
    let dir = TestDir::new();
    write_symbol_fixture(&dir);

    let output = ripseek(dir.path(), &["sym", "target", ".", "--json"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));

    let records = json_lines(&output);
    assert_eq!(records.len(), 4, "{records:?}");
    for record in &records {
        assert_eq!(record["type"], "symbol");
        assert_eq!(record["name"], "target");
        let path = normalized_path(record);
        assert!(!path.contains("ignored"), "{path}");
        assert!(!path.contains("/target/"), "{path}");
        assert!(!path.contains("node_modules"), "{path}");
        assert!(!path.ends_with("notes.txt"), "{path}");
    }

    let rust = records
        .iter()
        .find(|record| normalized_path(record).ends_with("src/lib.rs"))
        .unwrap_or_else(|| panic!("missing Rust symbol: {records:?}"));
    assert_eq!(rust["kind"], "function");
    assert_eq!(rust["signature"], "pub fn target(input: u32) -> u32");
    assert_eq!(rust["start_line"], 5);
    assert_eq!(rust["end_line"], 8);
    let rust_body = rust["body"].as_str().expect("rust body");
    assert!(rust_body.contains("let hidden = input + 1;"), "{rust_body}");
    assert!(rust_body.contains("hidden * 2"), "{rust_body}");
    assert!(!rust_body.contains("target_other"), "{rust_body}");

    let python = records
        .iter()
        .find(|record| normalized_path(record).ends_with("src/app.py"))
        .unwrap_or_else(|| panic!("missing Python symbol: {records:?}"));
    assert_eq!(python["kind"], "function");
    assert_eq!(python["signature"], "def target(value)");
    assert_eq!(python["start_line"], 5);
    assert_eq!(python["end_line"], 7);
    let python_body = python["body"].as_str().expect("python body");
    assert!(python_body.contains("result = value + 1"), "{python_body}");
    assert!(python_body.contains("return result"), "{python_body}");

    let java = records
        .iter()
        .find(|record| normalized_path(record).ends_with("src/Widget.java"))
        .unwrap_or_else(|| panic!("missing Java symbol: {records:?}"));
    assert_eq!(java["kind"], "method");
    assert_eq!(java["signature"], "public int target(int value)");
    assert_eq!(java["start_line"], 2);
    assert_eq!(java["end_line"], 4);
    let java_body = java["body"].as_str().expect("java body");
    assert!(java_body.contains("return value;"), "{java_body}");

    let typescript = records
        .iter()
        .find(|record| normalized_path(record).ends_with("src/app.ts"))
        .unwrap_or_else(|| panic!("missing TypeScript symbol: {records:?}"));
    assert_eq!(typescript["kind"], "function");
    assert_eq!(
        typescript["signature"],
        "export function target(value: number): number"
    );
    assert_eq!(typescript["start_line"], 1);
    assert_eq!(typescript["end_line"], 4);
    let ts_body = typescript["body"].as_str().expect("typescript body");
    assert!(ts_body.contains("const doubled = value * 2;"), "{ts_body}");
    assert!(ts_body.contains("return doubled;"), "{ts_body}");
}

#[test]
fn sym_signature_only_omits_bodies_and_supports_direct_files() {
    let dir = TestDir::new();
    write_symbol_fixture(&dir);

    let text = ripseek(dir.path(), &["sym", "target", "."]);
    assert!(text.status.success(), "stderr: {}", stderr(&text));
    let out = stdout(&text);
    assert!(out.contains("lib.rs:5-8 (function target) =="), "{out}");
    assert!(out.contains("pub fn target(input: u32) -> u32 {"), "{out}");
    assert!(out.contains("let hidden = input + 1;"), "{out}");
    assert!(out.contains("hidden * 2"), "{out}");
    assert!(out.contains("app.py:5-7 (function target) =="), "{out}");
    assert!(out.contains("result = value + 1"), "{out}");
    assert!(out.contains("return result"), "{out}");
    assert!(!out.contains("target_other"), "{out}");

    let signature_only = ripseek(dir.path(), &["sym", "target", ".", "--signature-only"]);
    assert!(
        signature_only.status.success(),
        "stderr: {}",
        stderr(&signature_only)
    );
    let sig_out = stdout(&signature_only);
    assert!(
        sig_out.contains("lib.rs:5-8 (function target) =="),
        "{sig_out}"
    );
    assert!(
        sig_out.contains("pub fn target(input: u32) -> u32"),
        "{sig_out}"
    );
    assert!(sig_out.contains("def target(value)"), "{sig_out}");
    assert!(
        sig_out.contains("public int target(int value)"),
        "{sig_out}"
    );
    assert!(
        sig_out.contains("export function target(value: number): number"),
        "{sig_out}"
    );
    assert!(!sig_out.contains("let hidden"), "{sig_out}");
    assert!(!sig_out.contains("return result"), "{sig_out}");
    assert!(!sig_out.contains("const doubled"), "{sig_out}");

    let direct = ripseek(
        dir.path(),
        &["sym", "target", "src/lib.rs", "--json", "--signature-only"],
    );
    assert!(direct.status.success(), "stderr: {}", stderr(&direct));
    let records = json_lines(&direct);
    assert_eq!(records.len(), 1, "{records:?}");
    let record = &records[0];
    assert_eq!(record["type"], "symbol");
    assert_eq!(record["name"], "target");
    assert_eq!(record["kind"], "function");
    assert_eq!(record["signature"], "pub fn target(input: u32) -> u32");
    assert_eq!(record["start_line"], 5);
    assert_eq!(record["end_line"], 8);
    assert!(
        record.get("body").is_none(),
        "signature-only JSON must omit body: {record}"
    );
}

#[test]
fn sym_parallel_walk_returns_sorted_deterministic_matches() {
    let dir = TestDir::new();
    for index in 0..24 {
        dir.write(
            &format!("src/mod{index:02}/file.rs"),
            &format!("pub fn target() {{ let value = {index}; }}\n"),
        );
    }

    let first = ripseek(dir.path(), &["sym", "target", ".", "--json"]);
    assert!(first.status.success(), "stderr: {}", stderr(&first));
    let second = ripseek(dir.path(), &["sym", "target", ".", "--json"]);
    assert!(second.status.success(), "stderr: {}", stderr(&second));
    assert_eq!(stdout(&first), stdout(&second));

    let records = json_lines(&first);
    assert_eq!(records.len(), 24, "{records:?}");
    let paths: Vec<String> = records.iter().map(normalized_path).collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted, "matches must be sorted by path");
}

#[test]
fn sym_handles_no_matches_missing_paths_and_bad_arguments() {
    let dir = TestDir::new();
    dir.write("src/app.rs", "pub fn existing() {}\n");

    let no_match = ripseek(dir.path(), &["sym", "does_not_exist", "."]);
    assert!(no_match.status.success(), "stderr: {}", stderr(&no_match));
    assert!(stdout(&no_match).trim().is_empty(), "{}", stdout(&no_match));
    assert!(stderr(&no_match).is_empty(), "{}", stderr(&no_match));

    let missing_path = ripseek(dir.path(), &["sym", "existing", "missing-dir"]);
    assert_eq!(missing_path.status.code(), Some(2));
    assert!(
        stderr(&missing_path).contains("path does not exist"),
        "{}",
        stderr(&missing_path)
    );

    let empty_name = ripseek(dir.path(), &["sym", "", "."]);
    assert_eq!(empty_name.status.code(), Some(2));
    assert!(
        stderr(&empty_name).contains("symbol name must not be empty"),
        "{}",
        stderr(&empty_name)
    );

    let no_name = ripseek(dir.path(), &["sym"]);
    assert_eq!(no_name.status.code(), Some(2));
    assert!(!stderr(&no_name).is_empty(), "{}", stderr(&no_name));
}
