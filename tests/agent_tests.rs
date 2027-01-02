mod common;

use common::{json_lines, non_empty_lines, ripseek, stderr, stdout, TestDir};
use std::collections::HashSet;

#[test]
fn context_lines_include_surrounding_lines() {
    let dir = TestDir::new();
    dir.write(
        "ctx.txt",
        "alpha\none\nmatch here\nthree\nfour\nmatch again\nsix\n",
    );

    let output = ripseek(dir.path(), &["-F", "-C", "1", "match", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("ctx.txt-2- one"), "{out}");
    assert!(out.contains("ctx.txt:3: match here"), "{out}");
    assert!(out.contains("ctx.txt-4- three"), "{out}");
    assert!(out.contains("ctx.txt-5- four"), "{out}");
    assert!(out.contains("ctx.txt:6: match again"), "{out}");
    assert!(out.contains("ctx.txt-7- six"), "{out}");
    assert!(!out.contains("--"), "{out}");
    assert!(out.contains("2 matches found"), "{out}");
}

#[test]
fn context_lines_do_not_count_toward_max_results() {
    let dir = TestDir::new();
    dir.write(
        "ctx.txt",
        "alpha\none\nmatch here\nthree\nfour\nmatch again\nsix\n",
    );

    let output = ripseek(dir.path(), &["-F", "-C", "1", "-m", "1", "match", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("ctx.txt:3: match here"), "{out}");
    assert!(out.contains("ctx.txt-4- three"), "{out}");
    assert!(!out.contains("match again"), "{out}");
    assert!(out.contains("1 matches found"), "{out}");
}

#[test]
fn context_groups_are_separated_when_disjoint() {
    let dir = TestDir::new();
    dir.write("ctx.txt", "one\nmatch\ntwo\nthree\nfour\nmatch\nfive\n");

    let output = ripseek(dir.path(), &["-F", "-C", "0", "match", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("--"), "{out}");
}

#[test]
fn agent_mode_context_is_trimmed_and_compact() {
    let dir = TestDir::new();
    dir.write("ctx.txt", "  before  \n   match here   \n  after  \n");

    let output = ripseek(dir.path(), &["-a", "-F", "-C", "1", "match", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("ctx.txt:1-before"), "{out}");
    assert!(out.contains("ctx.txt:2:match here"), "{out}");
    assert!(out.contains("ctx.txt:3-after"), "{out}");
    assert!(!out.contains("matches found"), "{out}");
}

#[test]
fn json_output_is_valid_jsonl() {
    let dir = TestDir::new();
    dir.write("data.txt", "needle\nhaystack needle\n");

    let output = ripseek(dir.path(), &["-F", "--json", "needle", "."]);
    assert!(output.status.success());
    let records = json_lines(&output);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["line"], 1);
    assert_eq!(records[0]["text"], "needle");
    assert_eq!(records[0]["type"], "match");
    assert!(records[0]["path"].as_str().unwrap().ends_with("data.txt"));
    assert_eq!(records[1]["line"], 2);
    assert_eq!(records[1]["text"], "haystack needle");
}

#[test]
fn json_output_marks_context_records() {
    let dir = TestDir::new();
    dir.write("ctx.txt", "before\nneedle\nafter\n");

    let output = ripseek(dir.path(), &["-F", "--json", "-C", "1", "needle", "."]);
    assert!(output.status.success());
    let records = json_lines(&output);
    assert_eq!(records.len(), 3);
    assert_eq!(records[0]["type"], "context");
    assert_eq!(records[0]["text"], "before");
    assert_eq!(records[1]["type"], "match");
    assert_eq!(records[1]["text"], "needle");
    assert_eq!(records[2]["type"], "context");
    assert_eq!(records[2]["text"], "after");
}

#[test]
fn json_output_for_file_hits() {
    let dir = TestDir::new();
    dir.write("main.rs", "fn main() {}\n");

    let output = ripseek(dir.path(), &["-f", "-F", "--json", "main.rs", "."]);
    assert!(output.status.success());
    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["type"], "file");
    assert!(records[0]["path"].as_str().unwrap().ends_with("main.rs"));
}

#[test]
fn max_results_slots_are_released_when_binary_files_are_skipped() {
    let dir = TestDir::new();
    dir.write("a_binary.bin", b"needle\nmore\0binary\n".as_slice());
    dir.write("b_plain.txt", "needle\n");

    let output = ripseek(
        dir.path(),
        &["-a", "-F", "--sort", "-m", "2", "needle", "."],
    );
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("b_plain.txt"), "{out}");
    assert!(!out.contains("a_binary.bin"), "{out}");
    assert_eq!(out.lines().filter(|line| !line.is_empty()).count(), 1);
}

#[test]
fn parallel_context_groups_stay_contiguous_per_file() {
    let dir = TestDir::new();
    for index in 0..12 {
        dir.write(
            &format!("f{index:02}.txt"),
            format!("before {index}\nneedle {index}\nafter {index}\n"),
        );
    }

    let output = ripseek(dir.path(), &["-a", "-F", "-C", "1", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);

    let mut completed = HashSet::new();
    let mut previous_path = "";
    for line in out.lines().filter(|line| !line.is_empty()) {
        let path = line.split(':').next().expect("path prefix");
        if path != previous_path {
            assert!(
                completed.insert(path),
                "file {path} appeared in non-contiguous groups:\n{out}"
            );
            previous_path = path;
        }
    }
    assert_eq!(completed.len(), 12, "{out}");
}

#[test]
fn agent_mode_caps_results_at_one_hundred_by_default() {
    let dir = TestDir::new();
    let contents = "needle\n".repeat(150);
    dir.write("many.txt", contents);

    let output = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    let count = out.lines().filter(|line| !line.is_empty()).count();
    assert_eq!(count, 100, "agent output should be capped at 100 lines");
}

#[test]
fn max_results_early_exit_and_zero_limit() {
    let dir = TestDir::new();
    dir.write("many.txt", "needle\n".repeat(50));

    let capped = ripseek(dir.path(), &["-a", "-F", "-m", "5", "needle", "."]);
    assert!(capped.status.success());
    let capped_out = stdout(&capped);
    assert_eq!(
        capped_out.lines().filter(|line| !line.is_empty()).count(),
        5
    );

    let zero = ripseek(dir.path(), &["-F", "-m", "0", "needle", "."]);
    assert!(zero.status.success());
    let zero_out = stdout(&zero);
    assert!(!zero_out.contains("needle"), "{zero_out}");
    assert!(zero_out.contains("0 matches found"), "{zero_out}");
}

#[test]
fn files_with_matches_prints_each_path_once() {
    let dir = TestDir::new();
    dir.write("a.txt", "needle\nneedle again\n");
    dir.write("b.txt", "nothing here\n");
    dir.write("c.txt", "needle here\n");

    let output = ripseek(dir.path(), &["-a", "-l", "-F", "--sort", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert_eq!(out.matches("a.txt").count(), 1, "{out}");
    assert_eq!(out.matches("c.txt").count(), 1, "{out}");
    assert!(!out.contains("b.txt"), "{out}");
    assert_eq!(
        out.lines().filter(|line| !line.is_empty()).count(),
        2,
        "{out}"
    );

    let human = ripseek(dir.path(), &["-l", "-F", "needle", "."]);
    assert!(human.status.success());
    assert!(
        stdout(&human).contains("2 files found"),
        "{}",
        stdout(&human)
    );

    let json = ripseek(
        dir.path(),
        &["--files-with-matches", "-F", "--json", "needle", "."],
    );
    assert!(json.status.success());
    let records = json_lines(&json);
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| record["type"] == "file"));
}

#[test]
fn files_with_matches_skips_binary_files() {
    let dir = TestDir::new();
    dir.write("binary.bin", b"\0needle\n".as_slice());
    dir.write("plain.txt", "needle\n");

    let output = ripseek(dir.path(), &["-a", "-l", "-F", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("plain.txt"), "{out}");
    assert!(!out.contains("binary.bin"), "{out}");
}

#[test]
fn count_reports_matching_lines_per_file() {
    let dir = TestDir::new();
    dir.write("a.txt", "needle\nhay needle\nnothing\n");
    dir.write("b.txt", "needle\nneedle\nneedle\n");
    dir.write("c.txt", "nothing\n");

    let output = ripseek(dir.path(), &["-a", "-c", "-F", "--sort", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    let lines: Vec<&str> = out.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[0].ends_with("a.txt:2"), "{out}");
    assert!(lines[1].ends_with("b.txt:3"), "{out}");
    assert!(!out.contains("c.txt"), "{out}");

    let human = ripseek(dir.path(), &["-c", "-F", "needle", "."]);
    assert!(human.status.success());
    assert!(
        stdout(&human).contains("5 matches found in 2 files"),
        "{}",
        stdout(&human)
    );

    let json = ripseek(dir.path(), &["-c", "-F", "--json", "needle", "."]);
    assert!(json.status.success());
    let records = json_lines(&json);
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| record["type"] == "count"));
    let total: u64 = records
        .iter()
        .map(|record| record["count"].as_u64().expect("numeric count"))
        .sum();
    assert_eq!(total, 5);
}

#[test]
fn count_skips_binary_files() {
    let dir = TestDir::new();
    dir.write("binary.bin", b"needle\nmore\0binary\n".as_slice());
    dir.write("plain.txt", "needle\nneedle\n");

    let output = ripseek(dir.path(), &["-a", "-c", "-F", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("plain.txt:2"), "{out}");
    assert!(!out.contains("binary.bin"), "{out}");
}

#[test]
fn file_level_modes_cap_records_at_max_results() {
    let dir = TestDir::new();
    for index in 0..5 {
        dir.write(&format!("f{index}.txt"), "needle\n");
    }

    let listed = ripseek(dir.path(), &["-a", "-l", "-F", "-m", "2", "needle", "."]);
    assert!(listed.status.success());
    assert_eq!(
        stdout(&listed)
            .lines()
            .filter(|line| !line.is_empty())
            .count(),
        2,
        "{}",
        stdout(&listed)
    );

    let counted = ripseek(dir.path(), &["-a", "-c", "-F", "-m", "2", "needle", "."]);
    assert!(counted.status.success());
    assert_eq!(
        stdout(&counted)
            .lines()
            .filter(|line| !line.is_empty())
            .count(),
        2,
        "{}",
        stdout(&counted)
    );
}

#[test]
fn files_without_match_lists_non_matching_files() {
    let dir = TestDir::new();
    dir.write("a.txt", "needle\n");
    dir.write("b.txt", "nothing here\n");
    dir.write("c.txt", "also nothing\n");
    dir.write("binary.bin", b"nothing\0here\n".as_slice());

    let output = ripseek(
        dir.path(),
        &["-a", "--files-without-match", "-F", "--sort", "needle", "."],
    );
    assert!(output.status.success());
    let lines = non_empty_lines(&output);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("b.txt")), "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("c.txt")), "{lines:?}");
    assert!(!stdout(&output).contains("a.txt"), "{}", stdout(&output));
    assert!(
        !stdout(&output).contains("binary.bin"),
        "{}",
        stdout(&output)
    );

    let json = ripseek(
        dir.path(),
        &["--files-without-match", "-F", "--json", "needle", "."],
    );
    assert!(json.status.success());
    let records = json_lines(&json);
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| record["type"] == "file"));

    let human = ripseek(dir.path(), &["--files-without-match", "-F", "needle", "."]);
    assert!(human.status.success());
    assert!(
        stdout(&human).contains("2 files found"),
        "{}",
        stdout(&human)
    );

    let conflicting = ripseek(
        dir.path(),
        &["--files-without-match", "-l", "-F", "needle", "."],
    );
    assert!(!conflicting.status.success());
}

#[test]
fn max_tokens_stops_output_within_budget() {
    let dir = TestDir::new();
    let mut contents = String::new();
    for index in 0..50 {
        contents.push_str(&format!("needle line {index:02} with some padding\n"));
    }
    dir.write("many.txt", contents);

    let agent = ripseek(
        dir.path(),
        &["-a", "-F", "--max-tokens", "30", "needle", "."],
    );
    assert!(agent.status.success());
    let agent_out = stdout(&agent);
    let agent_lines = non_empty_lines(&agent);
    assert!(!agent_lines.is_empty(), "{agent_out}");
    assert!(agent_lines.len() < 50, "{agent_out}");
    assert!(
        agent_out.chars().count().div_ceil(4) <= 30,
        "agent output exceeded token budget: {agent_out}"
    );
    assert!(!agent_out.contains("matches found"), "{agent_out}");

    let json = ripseek(
        dir.path(),
        &["--json", "-F", "--max-tokens", "30", "needle", "."],
    );
    assert!(json.status.success());
    let records = json_lines(&json);
    assert!(!records.is_empty());
    assert!(records.len() < 50);
    assert!(
        stdout(&json).chars().count().div_ceil(4) <= 30,
        "JSON output exceeded token budget: {}",
        stdout(&json)
    );

    let human = ripseek(dir.path(), &["-F", "--max-tokens", "1000", "needle", "."]);
    assert!(human.status.success());
    assert!(
        !stdout(&human).contains("matches found"),
        "human summary should be suppressed with a token budget: {}",
        stdout(&human)
    );

    let zero = ripseek(
        dir.path(),
        &["-a", "-F", "--max-tokens", "0", "needle", "."],
    );
    assert!(zero.status.success());
    assert!(stdout(&zero).is_empty(), "{}", stdout(&zero));
}

#[test]
fn max_tokens_stops_parallel_workers_without_deadlock() {
    let dir = TestDir::new();
    for index in 0..200 {
        dir.write(&format!("f{index:03}.txt"), "needle\n".repeat(5));
    }

    let output = ripseek(
        dir.path(),
        &["-a", "-F", "--max-tokens", "8", "needle", "."],
    );
    assert!(output.status.success());
    let out = stdout(&output);
    let lines = non_empty_lines(&output);
    assert!(!lines.is_empty(), "{out}");
    assert!(lines.len() < 200, "{out}");
    assert!(
        out.chars().count().div_ceil(4) <= 8,
        "parallel output exceeded token budget: {out}"
    );
}

#[test]
fn agent_mode_truncates_long_lines_around_the_match() {
    let dir = TestDir::new();
    let long_line = format!("{}needle{}", "a".repeat(240), "b".repeat(240));
    dir.write("minified.js", format!("{long_line}\nshort needle line\n"));

    let output = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);

    let long_rendered = out
        .lines()
        .find(|line| line.contains("minified.js:1:"))
        .expect("long match line");
    let snippet = long_rendered
        .split_once("minified.js:1:")
        .expect("agent path prefix")
        .1;
    assert!(snippet.starts_with("..."), "{snippet}");
    assert!(snippet.ends_with("..."), "{snippet}");
    assert!(snippet.contains("needle"), "{snippet}");
    assert!(
        snippet.chars().count() <= 206,
        "truncated line is too long: {} chars",
        snippet.chars().count()
    );

    assert!(
        out.lines()
            .any(|line| line.contains("minified.js:2:short needle line")),
        "short lines should stay intact: {out}"
    );
}

#[test]
fn outline_lists_definitions_only() {
    let dir = TestDir::new();
    dir.write(
        "src/main.rs",
        "pub fn main() {\n    let value = 1;\n}\nstruct Config {\n}\n// fn not_a_definition() {}\n",
    );
    dir.write(
        "src/app.py",
        "class Widget:\n    def run(self):\n        pass\n",
    );
    dir.write(
        "src/api.ts",
        "export interface User {\n}\nexport const API = 1;\nfunction helper() {}\nthis mentions class Fake\n",
    );
    dir.write(
        "notes.txt",
        "the class Foo is mentioned here\nthe fn keyword is prose\n",
    );

    let output = ripseek(dir.path(), &["-a", "--outline", "--sort"]);
    assert!(output.status.success());
    let out = stdout(&output);

    assert!(out.contains("main.rs:1:pub fn main()"), "{out}");
    assert!(out.contains("main.rs:4:struct Config"), "{out}");
    assert!(out.contains("app.py:1:class Widget:"), "{out}");
    assert!(out.contains("app.py:2:def run(self):"), "{out}");
    assert!(out.contains("api.ts:1:export interface User"), "{out}");
    assert!(out.contains("api.ts:3:export const API = 1;"), "{out}");
    assert!(out.contains("api.ts:4:function helper() {}"), "{out}");

    assert!(!out.contains("let value = 1"), "{out}");
    assert!(!out.contains("not_a_definition"), "{out}");
    assert!(!out.contains("mentions class Fake"), "{out}");
    assert!(!out.contains("notes.txt"), "{out}");

    let inferred = ripseek(dir.path(), &["-a", "--outline", "--sort", "src"]);
    assert!(inferred.status.success());
    let inferred_out = stdout(&inferred);
    assert!(
        inferred_out.contains("main.rs:1:pub fn main()"),
        "{inferred_out}"
    );
    assert!(
        inferred_out.contains("app.py:1:class Widget:"),
        "{inferred_out}"
    );
    assert!(!inferred_out.contains("notes.txt"), "{inferred_out}");

    let anded = ripseek(
        dir.path(),
        &["-a", "--outline", "-F", "--sort", "class", "."],
    );
    assert!(anded.status.success());
    let anded_out = stdout(&anded);
    assert!(anded_out.contains("class Widget:"), "{anded_out}");
    assert!(!anded_out.contains("fn main"), "{anded_out}");
    assert!(!anded_out.contains("def run"), "{anded_out}");
}

#[test]
fn shape_attaches_symbols_groups_noisy_paths_and_keeps_default_output_unchanged() {
    let dir = TestDir::new();
    dir.write(
        "src/service.rs",
        "pub fn search_service(query: &str) -> usize {\n    let needle = query.len();\n    let total = query.len() + 1;\n    total\n}\n",
    );
    dir.write(
        "tests/service_test.rs",
        "pub fn test_search() {\n    let needle = 1;\n    let total = 2;\n    total\n}\n",
    );
    dir.write(
        "generated/client.rs",
        "pub fn make_client() {\n    let needle = build();\n    let total = 3;\n    total\n}\n",
    );
    dir.write("notes.txt", "needle\n");

    let plain = ripseek(dir.path(), &["-a", "-F", "--sort", "needle", "."]);
    assert!(plain.status.success());
    let plain_out = stdout(&plain);
    assert!(!plain_out.contains("in function"), "{plain_out}");
    assert!(
        !plain_out.contains("tests / mocks / generated"),
        "{plain_out}"
    );
    assert_eq!(non_empty_lines(&plain).len(), 4, "{plain_out}");

    let shaped = ripseek(
        dir.path(),
        &["-a", "-F", "--shape", "--sort", "needle", "."],
    );
    assert!(shaped.status.success());
    let out = stdout(&shaped).replace('\\', "/");
    assert!(
        out.contains(
            "in function search_service L1-5: pub fn search_service(query: &str) -> usize"
        ),
        "{out}"
    );
    assert!(
        out.contains("service.rs:2:let needle = query.len();"),
        "{out}"
    );
    assert!(
        out.contains("tests / mocks / generated: 2 hits in 2 files"),
        "{out}"
    );
    let service_idx = out
        .find("service.rs:2:")
        .unwrap_or_else(|| panic!("missing service hit: {out}"));
    let notes_idx = out
        .find("notes.txt:1:")
        .unwrap_or_else(|| panic!("missing notes hit: {out}"));
    let summary_idx = out
        .find("tests / mocks / generated: 2 hits in 2 files")
        .unwrap_or_else(|| panic!("missing group summary: {out}"));
    let generated_idx = out
        .find("generated/client.rs:2:")
        .unwrap_or_else(|| panic!("missing generated hit: {out}"));
    let test_idx = out
        .find("tests/service_test.rs:2:")
        .unwrap_or_else(|| panic!("missing test hit: {out}"));
    assert!(
        service_idx < summary_idx && notes_idx < summary_idx,
        "source hits should come before the summary:\n{out}"
    );
    assert!(
        summary_idx < generated_idx && summary_idx < test_idx,
        "noisy hits should come after the summary:\n{out}"
    );

    let human = ripseek(dir.path(), &["-F", "--shape", "--sort", "needle", "."]);
    assert!(human.status.success());
    let human_out = stdout(&human).replace('\\', "/");
    assert!(
        human_out.contains("service.rs:2:     let needle = query.len();"),
        "{human_out}"
    );
    assert!(
        human_out.contains("  in function search_service L1-5:"),
        "{human_out}"
    );
    assert!(
        human_out.contains("tests / mocks / generated: 2 hits in 2 files"),
        "{human_out}"
    );

    let json = ripseek(
        dir.path(),
        &["--json", "-F", "--shape", "--sort", "needle", "."],
    );
    assert!(json.status.success());
    let records = json_lines(&json);
    assert_eq!(records.len(), 5, "{records:?}");
    let summary_pos = records
        .iter()
        .position(|record| record["type"] == "group_summary")
        .unwrap_or_else(|| panic!("missing summary record: {records:?}"));
    let summary = &records[summary_pos];
    assert_eq!(summary["group"], "test_or_generated");
    assert_eq!(summary["hits"], 2);
    assert_eq!(summary["files"], 2);

    let service_pos = records
        .iter()
        .position(|record| {
            record["type"] == "match"
                && record["path"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\\', "/")
                    .ends_with("src/service.rs")
        })
        .unwrap_or_else(|| panic!("missing service record: {records:?}"));
    assert!(service_pos < summary_pos, "{records:?}");
    let service = &records[service_pos];
    assert_eq!(service["group"], "source");
    assert_eq!(service["line"], 2);
    let symbol = &service["symbol"];
    assert_eq!(symbol["kind"], "function");
    assert_eq!(symbol["name"], "search_service");
    assert_eq!(
        symbol["signature"],
        "pub fn search_service(query: &str) -> usize"
    );
    assert_eq!(symbol["start_line"], 1);
    assert_eq!(symbol["end_line"], 5);

    let notes_pos = records
        .iter()
        .position(|record| {
            record["path"]
                .as_str()
                .unwrap_or_default()
                .replace('\\', "/")
                .ends_with("notes.txt")
        })
        .unwrap_or_else(|| panic!("missing notes record: {records:?}"));
    assert!(notes_pos < summary_pos, "{records:?}");
    assert_eq!(records[notes_pos]["group"], "source");
    assert!(
        records[notes_pos].get("symbol").is_none(),
        "plain text hit should not have a symbol: {}",
        records[notes_pos]
    );

    let noisy = &records[summary_pos + 1..];
    assert_eq!(noisy.len(), 2, "{noisy:?}");
    for record in noisy {
        assert_eq!(record["type"], "match");
        assert_eq!(record["group"], "test_or_generated");
    }

    let conflict = ripseek(dir.path(), &["-l", "--shape", "needle", "."]);
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn dedup_collapses_near_duplicates_down_ranks_noise_and_is_deterministic() {
    let dir = TestDir::new();
    dir.write("src/a.rs", "let user = make_user(1);\n");
    dir.write("src/b.rs", "let user = make_user(1);\n");
    dir.write("src/c.rs", "let total = compute_total(items, settings);\n");
    dir.write(
        "src/noise.rs",
        "// ----------------------------------------------------------------\n",
    );
    dir.write(
        "generated/client.rs",
        "let response = fetch_client_payload(request);\n",
    );
    dir.write("generated/wrapper.rs", "let user = make_user(1);\n");

    let plain = ripseek(dir.path(), &["-a", "--sort", ".", "."]);
    assert!(plain.status.success());
    let plain_out = stdout(&plain);
    assert_eq!(non_empty_lines(&plain).len(), 6, "{plain_out}");
    assert!(!plain_out.contains("similar"), "{plain_out}");

    let dedup = ripseek(dir.path(), &["-a", "--dedup", "--sort", ".", "."]);
    assert!(dedup.status.success());
    let out = stdout(&dedup).replace('\\', "/");
    assert_eq!(out.matches("let user = make_user(1);").count(), 1, "{out}");
    assert!(out.contains("+ 2 similar:"), "{out}");
    assert!(
        out.matches("(low-signal: repetitive or generated snippet)")
            .count()
            == 2,
        "{out}"
    );

    let a_idx = out
        .find("src/a.rs:1:")
        .unwrap_or_else(|| panic!("missing canonical a hit: {out}"));
    let similar_idx = out
        .find("+ 2 similar:")
        .unwrap_or_else(|| panic!("missing similar annotation: {out}"));
    let c_idx = out
        .find("src/c.rs:1:")
        .unwrap_or_else(|| panic!("missing normal c hit: {out}"));
    let client_idx = out
        .find("generated/client.rs:1:")
        .unwrap_or_else(|| panic!("missing generated hit: {out}"));
    let noise_idx = out
        .find("src/noise.rs:1:")
        .unwrap_or_else(|| panic!("missing noise hit: {out}"));
    assert!(a_idx < similar_idx && similar_idx < c_idx, "{out}");
    assert!(c_idx < client_idx, "normal hits should come first:\n{out}");
    assert!(c_idx < noise_idx, "normal hits should come first:\n{out}");
    assert!(out.contains("b.rs:1"), "{out}");
    assert!(out.contains("wrapper.rs:1"), "{out}");
    assert!(
        out.find("(low-signal").expect("low-signal note") > c_idx,
        "low-signal hits should be down-ranked:\n{out}"
    );

    let json_args = ["--json", "--dedup", "--sort", ".", "."];
    let json_one = ripseek(dir.path(), &json_args);
    assert!(json_one.status.success());
    let json_two = ripseek(dir.path(), &json_args);
    assert!(json_two.status.success());
    assert_eq!(
        stdout(&json_one),
        stdout(&json_two),
        "dedup output should be deterministic with --sort"
    );

    let records = json_lines(&json_one);
    assert_eq!(records.len(), 4, "{records:?}");
    let idx_by_suffix = |suffix: &str| {
        records
            .iter()
            .position(|record| {
                record["path"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\\', "/")
                    .ends_with(suffix)
            })
            .unwrap_or_else(|| panic!("missing {suffix} in {records:?}"))
    };
    let a_pos = idx_by_suffix("src/a.rs");
    let c_pos = idx_by_suffix("src/c.rs");
    let client_pos = idx_by_suffix("generated/client.rs");
    let noise_pos = idx_by_suffix("src/noise.rs");
    assert!(
        a_pos < c_pos && c_pos < client_pos && c_pos < noise_pos,
        "{records:?}"
    );

    let a_record = &records[a_pos];
    assert_eq!(a_record["type"], "match");
    assert_eq!(a_record["line"], 1);
    assert_eq!(a_record["similar_count"], 2);
    assert!(
        a_record.get("low_signal").is_none(),
        "canonical source hit should not be low-signal: {a_record}"
    );
    let similar = a_record["similar"]
        .as_array()
        .unwrap_or_else(|| panic!("missing similar array: {a_record}"));
    assert_eq!(similar.len(), 2, "{similar:?}");
    let similar_paths: Vec<(String, u64)> = similar
        .iter()
        .map(|location| {
            (
                location["path"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\\', "/"),
                location["line"].as_u64().unwrap_or_default(),
            )
        })
        .collect();
    assert!(
        similar_paths
            .iter()
            .any(|(path, line)| path.ends_with("src/b.rs") && *line == 1),
        "{similar_paths:?}"
    );
    assert!(
        similar_paths
            .iter()
            .any(|(path, line)| path.ends_with("generated/wrapper.rs") && *line == 1),
        "{similar_paths:?}"
    );

    let c_record = &records[c_pos];
    assert!(c_record.get("similar").is_none(), "{c_record}");
    assert!(c_record.get("similar_count").is_none(), "{c_record}");
    assert!(c_record.get("low_signal").is_none(), "{c_record}");
    assert_eq!(records[client_pos]["low_signal"], true);
    assert_eq!(records[noise_pos]["low_signal"], true);

    let conflict = ripseek(dir.path(), &["-c", "--dedup", ".", "."]);
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn dedup_keeps_distinct_operators_literals_and_ambiguous_whitespace() {
    let dir = TestDir::new();
    let source = r##"fn run() {
    let timeout = request_timeout + 100;
    let timeout=request_timeout+100;
    let timeout = request_timeout - 100;
    let timeout = request_timeout + 500;
    let timeout = remaining < 100 && enabled;
    let timeout = remaining <= 100 && enabled;
    let timeout = remaining < 100 || enabled;
    let timeout = remaining < 100 && false;
    let timeout = "enabled  by default";
    let timeout = "enabled by default";
    let timeout = r#"
        timeout + threshold
    "#;
    let fallback = r#"
        timeout+threshold
    "#;
    let timeout = stringify!(
        timeout + limit
    );
    let fallback = stringify!(
        timeout+limit
    );
}
"##;
    dir.write("src/thresholds.rs", source);
    let args = ["--json", "-F", "--dedup", "--sort", "timeout", "."];
    let output = ripseek(dir.path(), &args);
    assert!(output.status.success(), "{}", stderr(&output));
    let records = json_lines(&output);
    let content: Vec<_> = records
        .iter()
        .map(|record| record["text"].as_str().unwrap())
        .collect();
    let expected: Vec<_> = source
        .lines()
        .filter(|line| line.contains("timeout") && !line.contains("timeout=request_timeout"))
        .collect();
    assert_eq!(content, expected, "{records:?}");
    assert_eq!(records[0]["similar_count"], 1, "{records:?}");
    assert_eq!(records[0]["similar"][0]["line"], 3, "{records:?}");
    assert_eq!(stdout(&ripseek(dir.path(), &args)), stdout(&output));
}

#[test]
fn shape_and_dedup_compose_on_the_same_hits() {
    let dir = TestDir::new();
    dir.write(
        "src/main.rs",
        "pub fn run() {\n    let token = make_token(1);\n    let total = 1;\n    total\n}\n",
    );
    dir.write(
        "tests/main_test.rs",
        "fn check() {\n    let token=make_token ( 1 );\n    let total = 2;\n    total\n}\n",
    );

    let output = ripseek(
        dir.path(),
        &["--json", "-F", "--shape", "--dedup", "--sort", "token", "."],
    );
    assert!(output.status.success());
    let records = json_lines(&output);
    assert_eq!(records.len(), 1, "{records:?}");
    let record = &records[0];
    assert_eq!(record["type"], "match");
    assert_eq!(record["group"], "source");
    assert_eq!(record["line"], 2);
    assert_eq!(record["symbol"]["kind"], "function");
    assert_eq!(record["symbol"]["name"], "run");
    assert_eq!(record["symbol"]["start_line"], 1);
    assert_eq!(record["symbol"]["end_line"], 5);
    assert_eq!(record["similar_count"], 1);
    let similar = record["similar"]
        .as_array()
        .unwrap_or_else(|| panic!("missing similar locations: {record}"));
    assert_eq!(similar.len(), 1, "{similar:?}");
    assert!(
        similar[0]["path"]
            .as_str()
            .unwrap_or_default()
            .replace('\\', "/")
            .ends_with("tests/main_test.rs"),
        "{similar:?}"
    );
    assert_eq!(similar[0]["line"], 2);
    assert!(
        records
            .iter()
            .all(|record| record["type"] != "group_summary"),
        "{records:?}"
    );
}
