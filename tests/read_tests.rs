mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};

#[test]
fn read_batches_files_ranges_and_handles_edges() {
    let dir = TestDir::new();
    dir.write("alpha.txt", "alpha one\nalpha two\nalpha three\n");
    dir.write("beta.txt", "beta one\nbeta two\n");

    let human = ripseek(dir.path(), &["read", "alpha.txt:2-3", "beta.txt:2"]);
    assert!(human.status.success(), "{}", stderr(&human));
    let human_out = stdout(&human);
    assert!(
        human_out.contains("== alpha.txt:2-3 ==\n2 | alpha two\n3 | alpha three"),
        "{human_out}"
    );
    assert!(!human_out.contains("alpha one"), "{human_out}");
    assert!(
        human_out.contains("== beta.txt:2 ==\n2 | beta two"),
        "{human_out}"
    );
    assert!(!human_out.contains("beta one"), "{human_out}");

    let mixed = ripseek(
        dir.path(),
        &[
            "read",
            "--json",
            "alpha.txt:2-99",
            "missing.txt",
            "beta.txt:1",
        ],
    );
    assert_eq!(mixed.status.code(), Some(2));
    let records = json_lines(&mixed);
    assert_eq!(records.len(), 3, "{}", stdout(&mixed));
    assert_eq!(records[0]["type"], "line");
    assert_eq!(records[0]["path"], "alpha.txt");
    assert_eq!(records[0]["line"], 2);
    assert_eq!(records[0]["text"], "alpha two");
    assert_eq!(records[1]["line"], 3);
    assert_eq!(records[2]["path"], "beta.txt");
    assert_eq!(records[2]["line"], 1);
    let mixed_err = stderr(&mixed);
    assert!(mixed_err.contains("missing.txt"), "{mixed_err}");
    assert!(mixed_err.contains("clamped"), "{mixed_err}");

    let beyond = ripseek(dir.path(), &["read", "beta.txt:9-12"]);
    assert!(beyond.status.success(), "{}", stderr(&beyond));
    assert!(stdout(&beyond).contains("== beta.txt:9-12 =="));
    assert!(!stdout(&beyond).contains("beta one"));
    assert!(stderr(&beyond).contains("beyond end of file"));

    let invalid = ripseek(dir.path(), &["read", "alpha.txt:0-2"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(stderr(&invalid).contains("invalid line range"));
}

#[test]
fn read_handles_empty_single_line_crlf_and_invalid_utf8() {
    let dir = TestDir::new();
    dir.write("empty.txt", "");

    let empty = ripseek(dir.path(), &["read", "empty.txt"]);
    assert!(empty.status.success(), "{}", stderr(&empty));
    assert!(
        stdout(&empty).contains("== empty.txt =="),
        "{}",
        stdout(&empty)
    );
    assert!(
        stderr(&empty).contains("file is empty"),
        "{}",
        stderr(&empty)
    );

    let empty_json = ripseek(dir.path(), &["read", "--json", "empty.txt:1-2"]);
    assert!(empty_json.status.success(), "{}", stderr(&empty_json));
    assert!(json_lines(&empty_json).is_empty());
    assert!(
        stderr(&empty_json).contains("file is empty"),
        "{}",
        stderr(&empty_json)
    );

    dir.write("single.txt", b"one\r\ntwo\r\nthree".as_slice());
    let single = ripseek(dir.path(), &["read", "single.txt:2"]);
    assert!(single.status.success(), "{}", stderr(&single));
    let single_out = stdout(&single);
    assert!(
        single_out.contains("== single.txt:2 ==\n2 | two"),
        "{single_out}"
    );
    assert!(!single_out.contains('\r'), "{single_out:?}");

    let full = ripseek(dir.path(), &["read", "single.txt"]);
    assert!(full.status.success(), "{}", stderr(&full));
    let full_out = stdout(&full);
    assert!(full_out.contains("1 | one"), "{full_out}");
    assert!(full_out.contains("2 | two"), "{full_out}");
    assert!(full_out.contains("3 | three"), "{full_out}");
    assert!(!full_out.contains("4 | "), "{full_out}");

    let beyond = ripseek(dir.path(), &["read", "single.txt:9"]);
    assert!(beyond.status.success(), "{}", stderr(&beyond));
    assert!(stdout(&beyond).contains("== single.txt:9 =="));
    assert!(!stdout(&beyond).contains("three"));
    assert!(stderr(&beyond).contains("beyond end of file"));

    dir.write("invalid.txt", b"hello \xFF world\nsecond\n".as_slice());
    let lossy = ripseek(dir.path(), &["read", "invalid.txt:1-2"]);
    assert!(lossy.status.success(), "{}", stderr(&lossy));
    let lossy_out = stdout(&lossy);
    assert!(lossy_out.contains("hello "), "{lossy_out}");
    assert!(lossy_out.contains("world"), "{lossy_out}");
    assert!(lossy_out.contains("second"), "{lossy_out}");
}

#[test]
fn read_supports_skip_limit_lines_and_inline_windows_with_total_metadata() {
    let dir = TestDir::new();
    let contents: String = (1..=1000).map(|n| format!("alpha line {n}\n")).collect();
    dir.write("big.txt", contents);

    let skip_limit = ripseek(
        dir.path(),
        &["read", "big.txt", "--skip", "500", "--limit", "60"],
    );
    assert!(skip_limit.status.success(), "{}", stderr(&skip_limit));
    let expected = stdout(&skip_limit);
    assert!(expected.contains("== big.txt =="), "{expected}");
    assert!(expected.contains("501 | alpha line 501"), "{expected}");
    assert!(expected.contains("560 | alpha line 560"), "{expected}");
    assert!(!expected.contains("500 | alpha line 500"), "{expected}");
    assert!(!expected.contains("561 | alpha line 561"), "{expected}");
    assert!(
        expected.contains("-- lines 501-560 of 1000 --"),
        "{expected}"
    );

    let aliases = ripseek(
        dir.path(),
        &["read", "big.txt", "--offset", "500", "--first", "60"],
    );
    assert!(aliases.status.success(), "{}", stderr(&aliases));
    assert_eq!(stdout(&aliases), expected);

    let lines_dash = ripseek(dir.path(), &["read", "big.txt", "--lines", "501-560"]);
    assert!(lines_dash.status.success(), "{}", stderr(&lines_dash));
    assert_eq!(stdout(&lines_dash), expected);

    let lines_dots = ripseek(dir.path(), &["read", "big.txt", "--lines", "501..560"]);
    assert!(lines_dots.status.success(), "{}", stderr(&lines_dots));
    assert_eq!(stdout(&lines_dots), expected);

    let inline = ripseek(dir.path(), &["read", "big.txt:501-560"]);
    assert!(inline.status.success(), "{}", stderr(&inline));
    let inline_out = stdout(&inline);
    assert!(
        inline_out.contains("== big.txt:501-560 ==\n501 | alpha line 501"),
        "{inline_out}"
    );
    assert!(inline_out.contains("560 | alpha line 560"), "{inline_out}");
    assert!(
        inline_out.contains("-- lines 501-560 of 1000 --"),
        "{inline_out}"
    );
    assert!(!inline_out.contains("500 | alpha line 500"), "{inline_out}");
    assert!(!inline_out.contains("561 | alpha line 561"), "{inline_out}");

    let inline_dots = ripseek(dir.path(), &["read", "big.txt:501..560"]);
    assert!(inline_dots.status.success(), "{}", stderr(&inline_dots));
    assert!(
        stdout(&inline_dots).contains("== big.txt:501..560 ==\n501 | alpha line 501"),
        "{}",
        stdout(&inline_dots)
    );

    let json = ripseek(
        dir.path(),
        &["read", "--json", "big.txt", "--skip", "500", "--limit", "2"],
    );
    assert!(json.status.success(), "{}", stderr(&json));
    let records = json_lines(&json);
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[0]["line"], 501);
    assert_eq!(records[0]["total_lines"], 1000);
    assert_eq!(records[1]["line"], 502);

    let beyond = ripseek(
        dir.path(),
        &["read", "big.txt", "--skip", "2000", "--limit", "10"],
    );
    assert!(beyond.status.success(), "{}", stderr(&beyond));
    assert!(
        stdout(&beyond).contains("-- lines 0 of 1000 --"),
        "{}",
        stdout(&beyond)
    );
    assert!(stderr(&beyond).contains("beyond end of file"));

    let invalid = ripseek(dir.path(), &["read", "big.txt", "--lines", "5-2"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(stderr(&invalid).contains("invalid line range"));
}

#[test]
fn read_continues_after_invalid_targets_and_directories() {
    let dir = TestDir::new();
    dir.write("good.txt", "one\ntwo\n");
    dir.write("sub/keep.txt", "keep\n");

    let output = ripseek(
        dir.path(),
        &[
            "read",
            "good.txt:1",
            "missing.txt",
            "sub",
            "good.txt:1-",
            "good.txt:3-2",
            "good.txt:0",
            "good.txt:999999999999999999999999",
            "good.txt:2",
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    let out = stdout(&output);
    assert!(out.contains("== good.txt:1 ==\n1 | one"), "{out}");
    assert!(out.contains("== good.txt:2 ==\n2 | two"), "{out}");
    assert_eq!(out.matches("== good.txt").count(), 2, "{out}");

    let err = stderr(&output);
    assert!(err.contains("missing.txt"), "{err}");
    assert!(err.contains("is a directory"), "{err}");
    assert!(err.contains("invalid line range"), "{err}");
    assert!(err.contains("invalid line number"), "{err}");
    assert!(err.contains("value is too large"), "{err}");
}

#[test]
fn read_repeated_slices_from_one_invocation_preserve_request_order() {
    let dir = TestDir::new();
    let contents: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    dir.write("large.txt", contents);

    let output = ripseek(dir.path(), &["read", "large.txt:150-152", "large.txt:2-3"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    let first = out.find("== large.txt:150-152 ==").expect("first block");
    let second = out.find("== large.txt:2-3 ==").expect("second block");
    assert!(first < second, "{out}");
    assert!(
        out.contains("150 | line 150\n151 | line 151\n152 | line 152"),
        "{out}"
    );
    assert!(out.contains("2 | line 2\n3 | line 3"), "{out}");
    assert!(!out.contains("line 1\n"), "{out}");
    assert!(out.contains("-- lines 150-152 of 200 --"), "{out}");
    assert!(out.contains("-- lines 2-3 of 200 --"), "{out}");
}

#[test]
fn read_json_escapes_special_text_and_records_full_files() {
    let dir = TestDir::new();
    dir.write(
        "special.txt",
        "quote \" backslash \\ tab\t end\nsecond \u{2603}\n",
    );

    let output = ripseek(dir.path(), &["read", "--json", "special.txt"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let records = json_lines(&output);
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[0]["type"], "line");
    assert_eq!(records[0]["path"], "special.txt");
    assert_eq!(records[0]["line"], 1);
    assert_eq!(records[0]["text"], "quote \" backslash \\ tab\t end");
    assert_eq!(records[1]["line"], 2);
    assert_eq!(records[1]["text"], "second \u{2603}");

    let only_second = ripseek(dir.path(), &["read", "--json", "special.txt:2"]);
    assert!(only_second.status.success(), "{}", stderr(&only_second));
    let only_records = json_lines(&only_second);
    assert_eq!(only_records.len(), 1, "{only_records:?}");
    assert_eq!(only_records[0]["line"], 2);
    assert_eq!(only_records[0]["text"], "second \u{2603}");
}
