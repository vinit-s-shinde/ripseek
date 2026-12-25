mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use std::collections::HashSet;

#[test]
fn map_extracts_symbols_and_respects_skips_and_limits() {
    let dir = TestDir::new();
    dir.write(".gitignore", "ignored.rs\n");
    dir.write(
        "src/main.rs",
        r#"use std::fs;
pub struct Config { value: u32 }
pub trait Runner { fn run(&self); }
impl Runner for Config { fn run(&self) { let secret = 1; } }
pub fn main() { let hidden_body = 2; }
"#,
    );
    dir.write(
        "src/Service.java",
        r#"import java.util.List;
public class Service {
    public void run() { int hidden = 1; }
}
"#,
    );
    dir.write(
        "src/app.py",
        r#"import os
class Widget:
    def build(self):
        return 1
"#,
    );
    dir.write(
        "src/app.ts",
        r#"import { Foo } from "./foo";
export interface User { id: number; }
export function helper(x: number): number { return x; }
"#,
    );
    dir.write(
        "src/app.js",
        r#"export class Client {
    method(a) { return a; }
}
export function helper(x) { return x; }
"#,
    );
    dir.write("Cargo.toml", "[package]\nname = \"demo\"\n");
    dir.write("README.md", "# Demo\n\nhello\n");
    dir.write("target/skip.rs", "pub fn skipped() {}\n");
    dir.write("node_modules/pkg/skip.js", "function nope() {}\n");
    dir.write("build/skip.py", "def skipped():\n    pass\n");
    dir.write(".gradle/skip.java", "class Skipped {}\n");
    dir.write("ignored.rs", "pub fn ignored() {}\n");
    dir.write("binary.rs", b"pub fn binary() {}\0\xFF".as_slice());

    let output = ripseek(dir.path(), &["map", ".", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let records = json_lines(&output);
    assert!(!records.is_empty());

    let find = |suffix: &str| {
        records.iter().find(|record| {
            record["path"]
                .as_str()
                .unwrap_or_default()
                .replace('\\', "/")
                .ends_with(suffix)
        })
    };

    let main = find("src/main.rs").expect("main.rs record");
    assert_eq!(main["language"], "rust");
    assert_eq!(main["supported"], true);
    let symbols = main["symbols"].as_array().expect("symbols array");
    let kinds: HashSet<&str> = symbols
        .iter()
        .map(|symbol| symbol["kind"].as_str().unwrap())
        .collect();
    for kind in ["import", "struct", "trait", "impl", "function", "method"] {
        assert!(kinds.contains(kind), "missing {kind}: {kinds:?}");
    }
    assert!(
        symbols
            .iter()
            .any(|symbol| symbol["signature"] == "use std::fs;"),
        "{symbols:?}"
    );
    assert!(
        symbols.iter().all(|symbol| {
            let signature = symbol["signature"].as_str().unwrap();
            !signature.contains("hidden_body") && !signature.contains("secret")
        }),
        "bodies must be stripped: {symbols:?}"
    );
    let main_fn = symbols
        .iter()
        .find(|symbol| symbol["signature"] == "pub fn main()")
        .expect("main function symbol");
    assert_eq!(main_fn["line"], 5);
    assert_eq!(main_fn["name"], "main");

    for present in ["src/Service.java", "src/app.py", "src/app.ts", "src/app.js"] {
        assert!(find(present).is_some(), "missing {present}");
    }
    let toml = find("Cargo.toml").expect("Cargo.toml record");
    assert_eq!(toml["supported"], false);
    assert_eq!(toml["line_count"], 2);
    assert!(toml["symbols"].as_array().unwrap().is_empty());
    let readme = find("README.md").expect("README.md record");
    assert_eq!(readme["supported"], false);

    for skipped in [
        "target/skip.rs",
        "node_modules/pkg/skip.js",
        "build/skip.py",
        ".gradle/skip.java",
        "ignored.rs",
        "binary.rs",
    ] {
        assert!(find(skipped).is_none(), "should skip {skipped}");
    }

    assert!(records.windows(2).all(|pair| {
        let left = pair[0]["symbols"].as_array().unwrap().len();
        let right = pair[1]["symbols"].as_array().unwrap().len();
        left >= right
    }));

    let limited = ripseek(dir.path(), &["map", ".", "--max-lines", "2"]);
    assert!(limited.status.success(), "{}", stderr(&limited));
    let limited_out = stdout(&limited);
    assert!(limited_out.contains("Project files:"), "{limited_out}");
    assert!(limited_out.contains("Code structure:"), "{limited_out}");
    let limited_outline = limited_out
        .split_once("Code structure:\n")
        .map(|(_, outline)| outline)
        .expect("code structure section");
    assert!(limited_outline.lines().count() <= 2, "{limited_out}");

    let human = ripseek(dir.path(), &["map", "."]);
    assert!(human.status.success(), "{}", stderr(&human));
    let human_out = stdout(&human);
    assert!(human_out.contains("Project files:\n"), "{human_out}");
    assert!(human_out.contains("├── src/\n"), "{human_out}");
    assert!(human_out.contains("│   └── main.rs\n"), "{human_out}");
    assert!(human_out.contains("Code structure:\n"), "{human_out}");
    assert!(human_out.contains("main.rs (7 symbols)"), "{human_out}");
    assert!(human_out.contains("pub fn main()"), "{human_out}");
    assert!(human_out.contains("Cargo.toml (2 lines)"), "{human_out}");
    assert!(!human_out.contains("hidden_body"), "{human_out}");
}

#[test]
fn map_enforces_max_filesize_and_default_cap() {
    let dir = TestDir::new();
    dir.write("small.rs", "pub fn small() {}\n");
    dir.write("tiny.json", "{\"a\":1}\n");
    dir.write("huge.json", "x".repeat(2 * 1024 * 1024 + 1));

    fn has_suffix(records: &[serde_json::Value], suffix: &str) -> bool {
        records.iter().any(|record| {
            record["path"]
                .as_str()
                .unwrap_or_default()
                .replace('\\', "/")
                .ends_with(suffix)
        })
    }

    let default_run = ripseek(dir.path(), &["map", ".", "--json"]);
    assert!(default_run.status.success(), "{}", stderr(&default_run));
    let records = json_lines(&default_run);
    assert!(has_suffix(&records, "small.rs"), "{records:?}");
    assert!(has_suffix(&records, "tiny.json"), "{records:?}");
    assert!(
        !has_suffix(&records, "huge.json"),
        "default 2M cap should skip huge file: {records:?}"
    );

    let exact_len = "pub fn small() {}\n".len();
    let exact_cap = exact_len.to_string();
    let exact = ripseek(
        dir.path(),
        &["map", ".", "--json", "--max-filesize", exact_cap.as_str()],
    );
    assert!(exact.status.success(), "{}", stderr(&exact));
    let exact_records = json_lines(&exact);
    assert!(has_suffix(&exact_records, "small.rs"), "{exact_records:?}");

    let below_cap = (exact_len - 1).to_string();
    let below = ripseek(
        dir.path(),
        &["map", ".", "--json", "--max-filesize", below_cap.as_str()],
    );
    assert!(below.status.success(), "{}", stderr(&below));
    let below_records = json_lines(&below);
    assert!(!has_suffix(&below_records, "small.rs"), "{below_records:?}");
    assert!(has_suffix(&below_records, "tiny.json"), "{below_records:?}");

    let invalid = ripseek(dir.path(), &["map", "--max-filesize", "not-a-size"]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("invalid size"),
        "{}",
        stderr(&invalid)
    );
}

#[test]
fn map_handles_single_file_empty_file_empty_dir_and_missing_path() {
    let dir = TestDir::new();

    let empty_dir = ripseek(dir.path(), &["map", ".", "--json"]);
    assert!(empty_dir.status.success(), "{}", stderr(&empty_dir));
    assert!(
        stdout(&empty_dir).trim().is_empty(),
        "{}",
        stdout(&empty_dir)
    );
    let empty_human = ripseek(dir.path(), &["map", "."]);
    assert!(empty_human.status.success(), "{}", stderr(&empty_human));
    assert!(
        stdout(&empty_human).trim().is_empty(),
        "{}",
        stdout(&empty_human)
    );

    dir.write("src/one.rs", "pub fn one() {}\npub fn two() {}\n");
    let single = ripseek(dir.path(), &["map", "src/one.rs", "--json"]);
    assert!(single.status.success(), "{}", stderr(&single));
    let records = json_lines(&single);
    assert_eq!(records.len(), 1, "{records:?}");
    assert!(
        records[0]["path"]
            .as_str()
            .unwrap_or_default()
            .replace('\\', "/")
            .ends_with("src/one.rs"),
        "{records:?}"
    );
    assert_eq!(records[0]["line_count"], 2);
    assert_eq!(records[0]["symbols"].as_array().unwrap().len(), 2);

    let human_single = ripseek(dir.path(), &["map", "src/one.rs"]);
    assert!(human_single.status.success(), "{}", stderr(&human_single));
    let human_out = stdout(&human_single);
    assert!(human_out.contains("one.rs (2 symbols)"), "{human_out}");
    assert!(human_out.contains("1 | pub fn one()"), "{human_out}");

    dir.write("empty.rs", "");
    let empty_file = ripseek(dir.path(), &["map", "empty.rs", "--json"]);
    assert!(empty_file.status.success(), "{}", stderr(&empty_file));
    let empty_records = json_lines(&empty_file);
    assert_eq!(empty_records.len(), 1, "{empty_records:?}");
    assert_eq!(empty_records[0]["line_count"], 0);
    assert_eq!(empty_records[0]["supported"], true);
    assert!(empty_records[0]["symbols"].as_array().unwrap().is_empty());

    let human_empty = ripseek(dir.path(), &["map", "empty.rs"]);
    assert!(human_empty.status.success(), "{}", stderr(&human_empty));
    assert!(
        stdout(&human_empty).contains("empty.rs (0 symbols)"),
        "{}",
        stdout(&human_empty)
    );

    dir.write("notes.txt", "not mapped\n");
    let unsupported = ripseek(dir.path(), &["map", "notes.txt", "--json"]);
    assert!(unsupported.status.success(), "{}", stderr(&unsupported));
    assert!(
        stdout(&unsupported).trim().is_empty(),
        "{}",
        stdout(&unsupported)
    );

    let zero = ripseek(dir.path(), &["map", ".", "--max-lines", "0"]);
    assert!(zero.status.success(), "{}", stderr(&zero));
    let zero_out = stdout(&zero);
    assert!(zero_out.contains("Project files:"), "{zero_out}");
    assert!(zero_out.ends_with("Code structure:\n"), "{zero_out}");
    let zero_json = ripseek(dir.path(), &["map", ".", "--json", "--max-lines", "0"]);
    assert!(zero_json.status.success(), "{}", stderr(&zero_json));
    assert!(
        stdout(&zero_json).trim().is_empty(),
        "{}",
        stdout(&zero_json)
    );

    let missing = ripseek(dir.path(), &["map", "does-not-exist"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("path does not exist"),
        "{}",
        stderr(&missing)
    );
}

#[test]
fn map_parallel_collects_many_files_deterministically() {
    let dir = TestDir::new();
    for index in 0..40 {
        let symbol_count = if index % 4 == 0 { 3 } else { 1 };
        let mut source = String::new();
        for symbol in 0..symbol_count {
            source.push_str(&format!("pub fn f{index}_{symbol}() {{}}\n"));
        }
        dir.write(&format!("src/file_{index:02}.rs"), source);
    }

    let first = ripseek(dir.path(), &["map", ".", "--json", "--max-lines", "100"]);
    assert!(first.status.success(), "{}", stderr(&first));
    let second = ripseek(dir.path(), &["map", ".", "--json", "--max-lines", "100"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(
        stdout(&first),
        stdout(&second),
        "map output should be deterministic"
    );

    let records = json_lines(&first);
    assert_eq!(records.len(), 40, "{records:?}");
    let unique: HashSet<&str> = records
        .iter()
        .map(|record| record["path"].as_str().unwrap())
        .collect();
    assert_eq!(unique.len(), 40);
    assert!(records.windows(2).all(|pair| {
        let left = pair[0]["symbols"].as_array().unwrap().len();
        let right = pair[1]["symbols"].as_array().unwrap().len();
        left >= right
    }));
}

#[test]
fn map_hard_skips_directories_case_insensitively() {
    let dir = TestDir::new();
    dir.write("src/keep.rs", "pub fn keep() {}\n");
    dir.write("Target/skip.rs", "pub fn skip() {}\n");
    dir.write("BUILD/skip.rs", "pub fn skip() {}\n");
    dir.write("src/target/nested_skip.rs", "pub fn skip() {}\n");
    dir.write(".git/config.rs", "pub fn skip() {}\n");

    let output = ripseek(dir.path(), &["map", ".", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let records = json_lines(&output);
    let paths: Vec<String> = records
        .iter()
        .map(|record| {
            record["path"]
                .as_str()
                .unwrap_or_default()
                .replace('\\', "/")
        })
        .collect();
    assert!(
        paths.iter().any(|path| path.ends_with("src/keep.rs")),
        "{paths:?}"
    );
    assert!(
        paths.iter().all(|path| !path.contains("skip.rs")),
        "hard-skipped directories leaked into map: {paths:?}"
    );
}

#[test]
fn map_caps_symbols_per_file_and_keeps_single_file_unlimited() {
    let dir = TestDir::new();
    let mut big = String::new();
    for index in 0..8 {
        big.push_str(&format!("pub fn big_{index}() {{}}\n"));
    }
    dir.write("src/big.rs", big);
    let mut medium = String::new();
    for index in 0..4 {
        medium.push_str(&format!("pub fn medium_{index}() {{}}\n"));
    }
    dir.write("src/medium.rs", medium);
    dir.write("src/small.rs", "pub fn small() {}\n");

    let text = ripseek(
        dir.path(),
        &["map", ".", "--max-lines", "10", "--max-per-file", "2"],
    );
    assert!(text.status.success(), "{}", stderr(&text));
    let text_out = stdout(&text);
    assert!(text_out.contains("big.rs (8 symbols)"), "{text_out}");
    assert!(text_out.contains("  ... (+6 more)"), "{text_out}");
    assert!(text_out.contains("medium.rs (4 symbols)"), "{text_out}");
    assert!(text_out.contains("  ... (+2 more)"), "{text_out}");
    assert!(text_out.contains("small.rs (1 symbols)"), "{text_out}");
    let outline = text_out
        .split_once("Code structure:\n")
        .map(|(_, outline)| outline)
        .expect("code structure section");
    assert!(outline.lines().count() <= 10, "{text_out}");

    let alias = ripseek(dir.path(), &["map", ".", "--max-symbols-per-file", "1"]);
    assert!(alias.status.success(), "{}", stderr(&alias));
    let alias_out = stdout(&alias);
    assert!(alias_out.contains("  ... (+7 more)"), "{alias_out}");
    assert!(alias_out.contains("small.rs (1 symbols)"), "{alias_out}");

    let unlimited = ripseek(dir.path(), &["map", ".", "--max-per-file", "0"]);
    assert!(unlimited.status.success(), "{}", stderr(&unlimited));
    let unlimited_out = stdout(&unlimited);
    assert!(!unlimited_out.contains("more)"), "{unlimited_out}");
    assert!(unlimited_out.contains("pub fn big_7()"), "{unlimited_out}");

    let json = ripseek(dir.path(), &["map", ".", "--json", "--max-per-file", "2"]);
    assert!(json.status.success(), "{}", stderr(&json));
    let records = json_lines(&json);
    let big_record = records
        .iter()
        .find(|record| {
            record["path"]
                .as_str()
                .unwrap_or_default()
                .ends_with("big.rs")
        })
        .expect("big.rs record");
    assert_eq!(big_record["symbols"].as_array().unwrap().len(), 2);
    assert_eq!(big_record["symbols_total"], 8);
    assert_eq!(big_record["symbols_omitted"], 6);
    let small_record = records
        .iter()
        .find(|record| {
            record["path"]
                .as_str()
                .unwrap_or_default()
                .ends_with("small.rs")
        })
        .expect("small.rs record");
    assert_eq!(small_record["symbols"].as_array().unwrap().len(), 1);
    assert!(
        small_record.get("symbols_total").is_none(),
        "{small_record}"
    );
    assert!(
        small_record.get("symbols_omitted").is_none(),
        "{small_record}"
    );

    let single_text = ripseek(dir.path(), &["map", "src/big.rs", "--max-per-file", "2"]);
    assert!(single_text.status.success(), "{}", stderr(&single_text));
    let single_out = stdout(&single_text);
    assert!(single_out.contains("big.rs (8 symbols)"), "{single_out}");
    assert!(!single_out.contains("more)"), "{single_out}");
    assert!(single_out.contains("pub fn big_7()"), "{single_out}");

    let single_json = ripseek(
        dir.path(),
        &["map", "src/big.rs", "--json", "--max-per-file", "2"],
    );
    assert!(single_json.status.success(), "{}", stderr(&single_json));
    let single_records = json_lines(&single_json);
    assert_eq!(single_records[0]["symbols"].as_array().unwrap().len(), 8);
    assert!(single_records[0].get("symbols_total").is_none());
}
