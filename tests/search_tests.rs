mod common;

use common::{json_lines, non_empty_lines, ripseek, stderr, stdout, try_symlink_file, TestDir};

#[test]
fn fixed_strings_bypass_regex_metacharacters() {
    let dir = TestDir::new();
    dir.write("literal.txt", "a.b\naxb\n");

    let literal = ripseek(dir.path(), &["-F", "a.b", "."]);
    assert!(literal.status.success());
    let literal_out = stdout(&literal);
    assert!(literal_out.contains("a.b"), "{literal_out}");
    assert!(!literal_out.contains("axb"), "{literal_out}");
    assert!(literal_out.contains("1 matches found"), "{literal_out}");

    let regex = ripseek(dir.path(), &["a.b", "."]);
    assert!(regex.status.success());
    let regex_out = stdout(&regex);
    assert!(regex_out.contains("a.b"), "{regex_out}");
    assert!(regex_out.contains("axb"), "{regex_out}");
    assert!(regex_out.contains("2 matches found"), "{regex_out}");
}

#[test]
fn smart_case_and_case_overrides() {
    let dir = TestDir::new();
    dir.write("case.txt", "Needle\nNeeDle\nneedle\nNEEDLE\n");

    let smart_lower = ripseek(dir.path(), &["-F", "needle", "--json", "."]);
    assert_eq!(json_lines(&smart_lower).len(), 4);

    let smart_upper = ripseek(dir.path(), &["-F", "Needle", "--json", "."]);
    assert_eq!(json_lines(&smart_upper).len(), 1);

    let ignore_case = ripseek(dir.path(), &["-F", "-i", "Needle", "--json", "."]);
    assert_eq!(json_lines(&ignore_case).len(), 4);

    let case_sensitive = ripseek(dir.path(), &["-F", "-s", "needle", "--json", "."]);
    assert_eq!(json_lines(&case_sensitive).len(), 1);

    let conflicting = ripseek(dir.path(), &["-i", "-s", "needle", "."]);
    assert!(!conflicting.status.success());
}

#[test]
fn max_filesize_skips_large_files() {
    let dir = TestDir::new();
    dir.write("large.txt", "needle plus a lot of padding");

    let skipped = ripseek(
        dir.path(),
        &["-a", "-F", "--max-filesize", "10", "needle", "."],
    );
    assert!(skipped.status.success());
    assert!(stdout(&skipped).is_empty(), "{}", stdout(&skipped));

    let searched = ripseek(
        dir.path(),
        &["-a", "-F", "--max-filesize", "1K", "needle", "."],
    );
    assert!(searched.status.success());
    assert!(stdout(&searched).contains("large.txt"));

    let alias = ripseek(
        dir.path(),
        &["-a", "-F", "--max-file-size", "1K", "needle", "."],
    );
    assert!(alias.status.success());
    assert!(stdout(&alias).contains("large.txt"));

    let invalid = ripseek(dir.path(), &["--max-filesize", "nonsense", "needle", "."]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("invalid size"),
        "{}",
        stderr(&invalid)
    );
}

#[test]
fn glob_include_and_exclude_filters() {
    let dir = TestDir::new();
    dir.write("src/main.rs", "needle\n");
    dir.write("src/lib.rs", "needle\n");
    dir.write("notes.txt", "needle\n");
    dir.write("Cargo.lock", "needle\n");

    let include = ripseek(dir.path(), &["-a", "-F", "-g", "*.rs", "needle", "."]);
    assert!(include.status.success());
    let include_out = stdout(&include);
    assert!(include_out.contains("main.rs"), "{include_out}");
    assert!(include_out.contains("lib.rs"), "{include_out}");
    assert!(!include_out.contains("notes.txt"), "{include_out}");
    assert!(!include_out.contains("Cargo.lock"), "{include_out}");

    let exclude = ripseek(dir.path(), &["-a", "-F", "-g", "!*.lock", "needle", "."]);
    assert!(exclude.status.success());
    let exclude_out = stdout(&exclude);
    assert!(exclude_out.contains("notes.txt"), "{exclude_out}");
    assert!(!exclude_out.contains("Cargo.lock"), "{exclude_out}");

    let subtree = ripseek(dir.path(), &["-a", "-F", "-g", "src/**", "needle", "."]);
    assert!(subtree.status.success());
    let subtree_out = stdout(&subtree);
    assert!(subtree_out.contains("main.rs"), "{subtree_out}");
    assert!(subtree_out.contains("lib.rs"), "{subtree_out}");
    assert!(!subtree_out.contains("notes.txt"), "{subtree_out}");

    let invalid = ripseek(dir.path(), &["-g", "[", "needle", "."]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("Invalid glob"),
        "{}",
        stderr(&invalid)
    );
}

#[test]
fn sort_produces_deterministic_path_order() {
    let dir = TestDir::new();
    dir.write("b.txt", "needle\n");
    dir.write("a.txt", "needle\nneedle\n");
    dir.write("c.txt", "needle\n");

    let mut previous = None;
    for _ in 0..3 {
        let output = ripseek(dir.path(), &["-a", "-F", "--sort", "needle", "."]);
        assert!(output.status.success());
        let out = stdout(&output);
        let a = out.find("a.txt").expect("a.txt result");
        let b = out.find("b.txt").expect("b.txt result");
        let c = out.find("c.txt").expect("c.txt result");
        assert!(a < b && b < c, "unsorted output: {out}");
        if let Some(previous) = &previous {
            assert_eq!(previous, &out, "sorted output changed between runs");
        }
        previous = Some(out);
    }
}

#[test]
fn uncapped_sorted_output_matches_serial_sorted_output() {
    let dir = TestDir::new();
    for index in (0..24).rev() {
        dir.write(
            &format!("d{}/file{index:02}.txt", index % 5),
            "before\nneedle one\nafter\n\nneedle two\n",
        );
    }
    for format in [&[][..], &["--json"][..]] {
        // Suppress the elapsed-time footer in human output.
        let mut args = vec![
            "--sort",
            "-C",
            "1",
            "--max-tokens",
            "10000",
            "-F",
            "needle",
            ".",
            "-j",
            "4",
        ];
        args.extend_from_slice(format);
        let mut serial_args = args.clone();
        // A finite cap forces the deterministic walk, even when it exceeds
        // the number of actual matches.
        serial_args.extend(["-m", "1000"]);
        let serial = ripseek(dir.path(), &serial_args);
        assert!(serial.status.success(), "{}", stderr(&serial));
        assert!(!serial.stdout.is_empty());
        for _ in 0..3 {
            let parallel = ripseek(dir.path(), &args);
            assert!(parallel.status.success(), "{}", stderr(&parallel));
            assert_eq!(parallel.stdout, serial.stdout);
        }
    }
}

#[test]
fn finite_sorted_search_keeps_the_same_subset_in_root_order() {
    let dir = TestDir::new();
    dir.write("a/first.txt", "needle excluded\n");
    dir.write("z/b.txt", "needle also excluded\n");
    dir.write("z/a.txt", "needle first\nneedle second\nneedle third\n");
    for threads in ["1", "4"] {
        let output = ripseek(
            dir.path(),
            &[
                "--sort", "--json", "-j", threads, "-m", "2", "needle", "z", "a",
            ],
        );
        assert!(output.status.success(), "{}", stderr(&output));
        let records = json_lines(&output);
        let text: Vec<_> = records
            .iter()
            .map(|record| record["text"].as_str())
            .collect();
        assert_eq!(text, [Some("needle first"), Some("needle second")]);
    }
}

#[test]
fn cli_and_captured_search_render_the_same_bytes() {
    use clap::Parser;
    use ripseek::{search_text, Cli, SearchRequest};

    let dir = TestDir::new();
    dir.write(
        "sample.rs",
        "fn demo() {\n    before();\n    needle(\"é\");\n    after();\n\n    needle(\"two\");\n}\n",
    );
    let path = dir.path().join("sample.rs");
    let path = path.to_str().unwrap();
    for flags in [
        &[][..],
        &["--json"][..],
        &["--sort", "-C", "1"][..],
        &["--sort", "--json", "-C", "1"][..],
        &["--sort", "--shape", "--dedup", "--json"][..],
    ] {
        let mut args = vec!["-F", "needle", path, "--max-tokens", "1000"];
        args.extend_from_slice(flags);
        let output = ripseek(dir.path(), &args);
        assert!(output.status.success(), "{}", stderr(&output));
        let cli = Cli::parse_from(std::iter::once("ripseek").chain(args.iter().copied()));
        let captured = search_text(&SearchRequest::from_cli(&cli)).unwrap();
        assert!(!captured.rendered.is_empty(), "{flags:?}");
        assert_eq!(output.stdout, captured.rendered.as_bytes(), "{flags:?}");
    }
}

#[test]
fn binary_files_are_skipped_without_partial_output() {
    let dir = TestDir::new();
    dir.write(
        "binary.bin",
        b"needle\nmore text\nsome\0binary\nneedle\n".as_slice(),
    );
    dir.write(
        "invalid.txt",
        b"needle\nmore text\n\xFF\xFE\nneedle\n".as_slice(),
    );
    dir.write("plain.txt", "needle\n");

    let output = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("plain.txt"), "{out}");
    assert!(!out.contains("binary.bin"), "{out}");
    assert!(!out.contains("invalid.txt"), "{out}");
}

#[test]
fn crlf_lines_are_trimmed() {
    let dir = TestDir::new();
    dir.write("crlf.txt", b"needle\r\nother\r\n".as_slice());

    let output = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("crlf.txt:1:needle"), "{out}");
    assert!(!out.contains('\r'), "{out}");
}

#[test]
fn files_mode_still_works_with_new_flags() {
    let dir = TestDir::new();
    dir.write("src/main.rs", "fn main() {}\n");
    dir.write("src/lib.rs", "pub fn helper() {}\n");

    let output = ripseek(
        dir.path(),
        &["-a", "-f", "-F", "-i", "-g", "*.rs", "MAIN.RS", "."],
    );
    assert!(output.status.success());
    let out = stdout(&output);
    assert!(out.contains("main.rs"), "{out}");
    assert!(!out.contains("lib.rs"), "{out}");
}

#[test]
fn hidden_files_require_the_hidden_flag() {
    let dir = TestDir::new();
    dir.write(".hidden.txt", "needle\n");
    dir.write("visible.txt", "needle\n");

    let default = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(default.status.success());
    let default_out = stdout(&default);
    assert!(default_out.contains("visible.txt"), "{default_out}");
    assert!(!default_out.contains(".hidden.txt"), "{default_out}");

    let hidden = ripseek(dir.path(), &["-a", "-F", "--hidden", "needle", "."]);
    assert!(hidden.status.success());
    let hidden_out = stdout(&hidden);
    assert!(hidden_out.contains("visible.txt"), "{hidden_out}");
    assert!(hidden_out.contains(".hidden.txt"), "{hidden_out}");
}

#[test]
fn no_ignore_includes_ignored_files() {
    let dir = TestDir::new();
    dir.write(".ignore", "ignored.txt\n");
    dir.write("ignored.txt", "needle\n");
    dir.write("visible.txt", "needle\n");

    let default = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(default.status.success());
    let default_out = stdout(&default);
    assert!(default_out.contains("visible.txt"), "{default_out}");
    assert!(!default_out.contains("ignored.txt"), "{default_out}");

    let no_ignore = ripseek(dir.path(), &["-a", "-F", "--no-ignore", "needle", "."]);
    assert!(no_ignore.status.success());
    let no_ignore_out = stdout(&no_ignore);
    assert!(no_ignore_out.contains("visible.txt"), "{no_ignore_out}");
    assert!(no_ignore_out.contains("ignored.txt"), "{no_ignore_out}");
}

#[test]
fn type_presets_filter_extensions() {
    let dir = TestDir::new();
    dir.write("main.rs", "needle\n");
    dir.write("app.py", "needle\n");
    dir.write("main.ts", "needle\n");
    dir.write("main.js", "needle\n");
    dir.write("notes.txt", "needle\n");

    let rust = ripseek(dir.path(), &["-a", "-F", "-t", "rust", "needle", "."]);
    assert!(rust.status.success());
    let rust_out = stdout(&rust);
    assert!(rust_out.contains("main.rs"), "{rust_out}");
    assert!(!rust_out.contains("app.py"), "{rust_out}");
    assert!(!rust_out.contains("main.ts"), "{rust_out}");
    assert!(!rust_out.contains("notes.txt"), "{rust_out}");

    let python = ripseek(dir.path(), &["-a", "-F", "-t", "py", "needle", "."]);
    assert!(python.status.success());
    let python_out = stdout(&python);
    assert!(python_out.contains("app.py"), "{python_out}");
    assert!(!python_out.contains("main.rs"), "{python_out}");

    let typescript = ripseek(dir.path(), &["-a", "-F", "-t", "ts", "needle", "."]);
    assert!(typescript.status.success());
    let typescript_out = stdout(&typescript);
    assert!(typescript_out.contains("main.ts"), "{typescript_out}");
    assert!(!typescript_out.contains("main.js"), "{typescript_out}");

    let javascript = ripseek(dir.path(), &["-a", "-F", "-t", "js", "needle", "."]);
    assert!(javascript.status.success());
    let javascript_out = stdout(&javascript);
    assert!(javascript_out.contains("main.js"), "{javascript_out}");
    assert!(!javascript_out.contains("main.ts"), "{javascript_out}");

    let multiple = ripseek(
        dir.path(),
        &[
            "-a", "-F", "-t", "rust", "-t", "python", "--sort", "needle", ".",
        ],
    );
    assert!(multiple.status.success());
    let multiple_out = stdout(&multiple);
    assert!(multiple_out.contains("main.rs"), "{multiple_out}");
    assert!(multiple_out.contains("app.py"), "{multiple_out}");
    assert!(!multiple_out.contains("main.ts"), "{multiple_out}");

    let file_names = ripseek(dir.path(), &["-a", "-f", "-t", "rust", "-F", "main", "."]);
    assert!(file_names.status.success());
    let file_names_out = stdout(&file_names);
    assert!(file_names_out.contains("main.rs"), "{file_names_out}");
    assert!(!file_names_out.contains("main.ts"), "{file_names_out}");

    let unknown = ripseek(dir.path(), &["-t", "cobol", "needle", "."]);
    assert!(!unknown.status.success());
    assert!(
        stderr(&unknown).contains("Unknown type 'cobol'"),
        "{}",
        stderr(&unknown)
    );
}

#[test]
fn max_count_caps_matches_per_file() {
    let dir = TestDir::new();
    dir.write("a.txt", "needle\n".repeat(5));
    dir.write("b.txt", "needle\n".repeat(3));

    let content = ripseek(
        dir.path(),
        &["-a", "-F", "--sort", "--max-count", "2", "needle", "."],
    );
    assert!(content.status.success());
    let out = stdout(&content);
    assert_eq!(out.matches("a.txt").count(), 2, "{out}");
    assert_eq!(out.matches("b.txt").count(), 2, "{out}");

    let counted = ripseek(
        dir.path(),
        &[
            "-a",
            "-c",
            "-F",
            "--sort",
            "--max-count",
            "2",
            "needle",
            ".",
        ],
    );
    assert!(counted.status.success());
    let lines = non_empty_lines(&counted);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].ends_with("a.txt:2"), "{lines:?}");
    assert!(lines[1].ends_with("b.txt:2"), "{lines:?}");

    let zero = ripseek(dir.path(), &["-a", "-F", "--max-count", "0", "needle", "."]);
    assert!(zero.status.success());
    assert!(stdout(&zero).is_empty(), "{}", stdout(&zero));
}

#[test]
fn stats_are_reported_on_stderr_and_do_not_corrupt_json() {
    let dir = TestDir::new();
    dir.write("a.txt", "needle\n");
    dir.write("b.txt", "nothing\n");

    let output = ripseek(dir.path(), &["-F", "--stats", "--json", "needle", "."]);
    assert!(output.status.success());

    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["type"], "match");
    assert!(!stdout(&output).contains("files scanned"));

    let err = stderr(&output);
    assert!(err.contains("files scanned: 2"), "{err}");
    assert!(err.contains("files matched: 1"), "{err}");
    assert!(err.contains("matching lines: 1"), "{err}");
    assert!(err.contains("bytes searched:"), "{err}");
    assert!(err.contains("elapsed:"), "{err}");
}

#[test]
fn thread_count_is_configurable_and_validated() {
    let dir = TestDir::new();
    for index in 0..50 {
        dir.write(&format!("f{index:02}.txt"), "needle\n".repeat(4));
    }

    for threads in ["1", "4"] {
        let output = ripseek(
            dir.path(),
            &["-a", "-c", "-F", "-j", threads, "needle", "."],
        );
        assert!(output.status.success());
        let lines = non_empty_lines(&output);
        assert_eq!(lines.len(), 50, "-j {threads}: {lines:?}");
        assert!(lines.iter().all(|line| line.ends_with(":4")));
    }

    let sorted = ripseek(
        dir.path(),
        &["-a", "-c", "-F", "--sort", "-j", "4", "needle", "."],
    );
    assert!(sorted.status.success());
    assert_eq!(non_empty_lines(&sorted).len(), 50);

    let invalid = ripseek(dir.path(), &["-j", "0", "needle", "."]);
    assert!(!invalid.status.success());
    assert!(
        stderr(&invalid).contains("invalid thread count"),
        "{}",
        stderr(&invalid)
    );
}

#[test]
fn follow_flag_controls_symlink_traversal() {
    let dir = TestDir::new();
    dir.write("payload.txt", "needle\n");
    dir.write("scan/keep.txt", "nothing\n");

    let link = dir.path().join("scan").join("link.txt");
    if !try_symlink_file(&dir.path().join("payload.txt"), &link) {
        // Windows may require Developer Mode or elevation for symlinks.
        return;
    }

    let default = ripseek(dir.path(), &["-a", "-F", "needle", "scan"]);
    assert!(default.status.success());
    assert!(!stdout(&default).contains("needle"), "{}", stdout(&default));

    let followed = ripseek(dir.path(), &["-a", "-F", "--follow", "needle", "scan"]);
    assert!(followed.status.success());
    assert!(
        stdout(&followed).contains("needle"),
        "{}",
        stdout(&followed)
    );
}

#[test]
fn large_files_scan_through_the_mmap_path() {
    let dir = TestDir::new();
    let mut contents = String::with_capacity(160 * 1024);
    while contents.len() < 128 * 1024 {
        contents.push_str("padding line padding line padding\n");
    }
    contents.push_str("needle at the end\n");
    assert!(contents.len() as u64 > 64 * 1024);
    dir.write("large.txt", &contents);

    let count = ripseek(dir.path(), &["-a", "-c", "-F", "needle", "."]);
    assert!(count.status.success());
    assert!(stdout(&count).contains("large.txt:1"), "{}", stdout(&count));

    let content = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(content.status.success());
    assert!(
        stdout(&content).contains("needle at the end"),
        "{}",
        stdout(&content)
    );

    let mut binary = vec![b'a'; 96 * 1024];
    binary[80 * 1024] = 0;
    binary.extend_from_slice(b"\nneedle\n");
    dir.write("large.bin", binary);

    let binary_output = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(binary_output.status.success());
    assert!(
        !stdout(&binary_output).contains("large.bin"),
        "{}",
        stdout(&binary_output)
    );
}

#[test]
fn count_and_list_modes_scan_non_utf8_text() {
    let dir = TestDir::new();
    dir.write("invalid.txt", b"needle\n\xFF\nneedle\n".as_slice());

    let counted = ripseek(dir.path(), &["-a", "-c", "-F", "needle", "."]);
    assert!(counted.status.success());
    assert!(
        stdout(&counted).contains("invalid.txt:2"),
        "{}",
        stdout(&counted)
    );

    let listed = ripseek(dir.path(), &["-a", "-l", "-F", "needle", "."]);
    assert!(listed.status.success());
    assert!(
        stdout(&listed).contains("invalid.txt"),
        "{}",
        stdout(&listed)
    );

    let content = ripseek(dir.path(), &["-a", "-F", "needle", "."]);
    assert!(content.status.success());
    assert!(
        !stdout(&content).contains("invalid.txt"),
        "{}",
        stdout(&content)
    );
}

#[test]
fn root_search_accepts_multiple_files_and_directories() {
    let dir = TestDir::new();
    dir.write("src/cli.rs", "pub fn parse() {}\nlet needle = 1;\n");
    dir.write("src/lib.rs", "pub fn execute() {}\nlet needle = 2;\n");
    dir.write("src/ignored.rs", "let needle = 3;\n");
    dir.write("extra/module.rs", "let needle = 4;\n");

    let multi_file = ripseek(
        dir.path(),
        &["-a", "-F", "--sort", "needle", "src/cli.rs", "src/lib.rs"],
    );
    assert!(multi_file.status.success(), "{}", stderr(&multi_file));
    let out = stdout(&multi_file).replace('\\', "/");
    assert!(out.contains("src/cli.rs:2:let needle = 1;"), "{out}");
    assert!(out.contains("src/lib.rs:2:let needle = 2;"), "{out}");
    assert!(!out.contains("src/ignored.rs"), "{out}");
    assert!(!out.contains("matches found"), "{out}");

    let mixed = ripseek(
        dir.path(),
        &["-a", "-F", "--sort", "needle", "src/cli.rs", "extra"],
    );
    assert!(mixed.status.success(), "{}", stderr(&mixed));
    let mixed_out = stdout(&mixed).replace('\\', "/");
    assert!(
        mixed_out.contains("src/cli.rs:2:let needle = 1;"),
        "{mixed_out}"
    );
    assert!(
        mixed_out.contains("extra/module.rs:1:let needle = 4;"),
        "{mixed_out}"
    );
    assert!(!mixed_out.contains("src/lib.rs"), "{mixed_out}");
    assert!(!mixed_out.contains("src/ignored.rs"), "{mixed_out}");

    let single = ripseek(dir.path(), &["-a", "-F", "--sort", "needle", "src/lib.rs"]);
    assert!(single.status.success(), "{}", stderr(&single));
    let single_out = stdout(&single).replace('\\', "/");
    assert!(
        single_out.contains("src/lib.rs:2:let needle = 2;"),
        "{single_out}"
    );
    assert!(!single_out.contains("src/cli.rs"), "{single_out}");

    let outlined = ripseek(
        dir.path(),
        &["-a", "--outline", "--sort", "src/cli.rs", "src/lib.rs"],
    );
    assert!(outlined.status.success(), "{}", stderr(&outlined));
    let outlined_out = stdout(&outlined).replace('\\', "/");
    assert!(
        outlined_out.contains("src/cli.rs:1:pub fn parse() {}"),
        "{outlined_out}"
    );
    assert!(
        outlined_out.contains("src/lib.rs:1:pub fn execute() {}"),
        "{outlined_out}"
    );
    assert!(!outlined_out.contains("ignored.rs"), "{outlined_out}");
}

#[test]
fn explain_no_match_reports_the_effective_search_and_preserves_default_output() {
    let dir = TestDir::new();
    dir.write("src/demo.rs", "pub fn demo() {}\n");
    assert!(stdout(&ripseek(dir.path(), &["--json", "absent", "src"])).is_empty());
    assert!(stdout(&ripseek(dir.path(), &["-a", "absent", "src"])).is_empty());

    let output = ripseek(
        dir.path(),
        &[
            "--json",
            "--explain-no-match",
            "-F",
            "-t",
            "rust",
            "-e",
            ".RS",
            "--hidden",
            "absent",
            "src",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record["type"], "search_no_match");
    assert_eq!(record["results"], 0);
    assert_eq!(record["scope"]["paths"], serde_json::json!(["src"]));
    assert!(std::path::Path::new(record["scope"]["base"].as_str().unwrap()).is_absolute());
    assert_eq!(record["mode"], "content");
    assert_eq!(record["pattern_mode"], "literal");
    assert_eq!(record["case_insensitive"], true);
    assert_eq!(record["filters"]["ext"], "rs");
    assert_eq!(record["filters"]["types"], serde_json::json!(["rust"]));
    assert_eq!(record["filters"]["hidden"], true);
    assert_eq!(record["files_scanned"], 1);

    let agent = ripseek(
        dir.path(),
        &["-a", "-f", "--explain-no-match", "absent", "src"],
    );
    assert!(agent.status.success(), "{}", stderr(&agent));
    let text = stdout(&agent);
    let payload = text
        .strip_prefix("search_no_match\t")
        .expect("agent marker");
    let record: serde_json::Value = serde_json::from_str(payload).expect("agent JSON payload");
    assert_eq!(record["mode"], "file_names");

    let hit = ripseek(dir.path(), &["--json", "--explain-no-match", "demo", "src"]);
    assert!(hit.status.success(), "{}", stderr(&hit));
    let records = json_lines(&hit);
    assert_eq!(records.len(), 1);
    assert_ne!(records[0]["type"], "search_no_match");

    for limit in [
        ["--max-results", "0"],
        ["--max-count", "0"],
        ["--max-tokens", "0"],
    ] {
        let limited = ripseek(
            dir.path(),
            &[
                "--json",
                "--explain-no-match",
                limit[0],
                limit[1],
                "demo",
                "src",
            ],
        );
        assert!(limited.status.success(), "{}", stderr(&limited));
        assert!(!stdout(&limited).contains("search_no_match"));
    }
}

#[test]
fn no_match_record_is_absent_for_invalid_requests() {
    let dir = TestDir::new();
    for mode in ["--json", "--agent"] {
        let bad_regex = ripseek(dir.path(), &[mode, "--explain-no-match", "[", "."]);
        assert_eq!(bad_regex.status.code(), Some(2));
        assert!(stdout(&bad_regex).is_empty());
        assert!(
            stderr(&bad_regex).contains("--fixed-strings"),
            "{}",
            stderr(&bad_regex)
        );

        let bad_path = ripseek(
            dir.path(),
            &[mode, "--explain-no-match", "needle", "missing"],
        );
        assert_eq!(bad_path.status.code(), Some(2));
        assert!(stdout(&bad_path).is_empty());
        assert!(
            stderr(&bad_path).contains("existing file or directory"),
            "{}",
            stderr(&bad_path)
        );
    }
}

#[cfg(unix)]
#[test]
fn no_match_record_is_absent_when_traversal_fails() {
    let dir = TestDir::new();
    std::os::unix::fs::symlink(".", dir.path().join("loop")).unwrap();
    for mode in ["--json", "--agent"] {
        let output = ripseek(
            dir.path(),
            &[mode, "--explain-no-match", "--follow", "needle", "."],
        );
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stdout(&output).is_empty());
        assert!(stderr(&output).contains("could not read one or more entries"));
    }
}

#[test]
fn cli_recovery_uses_the_selected_command_and_preserves_stdout() {
    let dir = TestDir::new();
    for (args, hint) in [
        (&["map", "--max-line", "7", "."][..], "Use `--max-lines`"),
        (
            &["map", "missing", "--json"][..],
            "existing file or directory",
        ),
        (&["impact", "symbol", "--depth", "0"][..], "--depth 4"),
    ] {
        let output = ripseek(dir.path(), args);
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stdout(&output).is_empty());
        assert!(stderr(&output).contains(hint), "{}", stderr(&output));
    }

    let unrelated = ripseek(dir.path(), &["map", "--zzzzzz"]);
    assert_eq!(unrelated.status.code(), Some(2));
    assert!(!stderr(&unrelated).contains("Hint:"));
}

#[test]
fn stale_index_check_keeps_jsonl_and_puts_recovery_on_stderr() {
    let dir = TestDir::new();
    dir.write("src/demo.rs", "pub fn demo() {}\n");
    let built = ripseek(dir.path(), &["index", "."]);
    assert!(built.status.success(), "{}", stderr(&built));
    dir.write("src/extra.rs", "pub fn extra() {}\n");

    let output = ripseek(dir.path(), &["index", "--check", "--json"]);
    assert_eq!(output.status.code(), Some(2));
    let records = json_lines(&output);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["status"], "stale");
    assert!(stderr(&output).contains("ripseek index"));
}
