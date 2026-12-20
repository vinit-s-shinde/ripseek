mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::Value;

fn project_path(prefix: &str, relative: &str) -> String {
    if prefix.is_empty() {
        relative.to_string()
    } else {
        format!("{prefix}/{relative}")
    }
}

fn write_impact_project(dir: &TestDir, prefix: &str) {
    dir.write(
        &project_path(prefix, "src/lib.rs"),
        "pub struct Session {\n    pub user: String,\n}\n\nfn audit(value: i32) -> i32 {\n    value\n}\n\npub fn helper(session: Session) -> i32 {\n    audit(session.user.len() as i32)\n}\n\npub fn middleware() -> i32 {\n    helper(Session { user: String::new() })\n}\n\npub fn handler() -> i32 {\n    middleware()\n}\n\npub fn entry() -> i32 {\n    handler()\n}\n",
    );
    dir.write(
        &project_path(prefix, "tests/helper_test.rs"),
        "use crate::helper;\nuse crate::Session;\n\n#[test]\nfn helper_direct_test() {\n    let session = Session { user: String::new() };\n    let _ = helper(session);\n}\n",
    );
    dir.write(
        &project_path(prefix, "tests/handler_test.rs"),
        "use crate::handler;\n\n#[test]\nfn handler_flow_test() {\n    let _ = handler();\n}\n",
    );
}

fn build_index(dir: &TestDir, prefix: &str) {
    let output = if prefix.is_empty() {
        ripseek(dir.path(), &["index"])
    } else {
        ripseek(dir.path(), &["index", prefix])
    };
    assert!(output.status.success(), "{}", stderr(&output));
}

fn impact_args(prefix: &str, extra: &[&str]) -> Vec<String> {
    let mut args = vec!["impact".to_string(), "helper".to_string()];
    if !prefix.is_empty() {
        args.push(prefix.to_string());
    }
    args.extend(extra.iter().map(|arg| (*arg).to_string()));
    args
}

fn run_impact(dir: &TestDir, prefix: &str, extra: &[&str]) -> std::process::Output {
    let args = impact_args(prefix, extra);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    ripseek(dir.path(), &refs)
}

fn assert_single_json(output: &std::process::Output) -> Value {
    let records = json_lines(output);
    assert_eq!(records.len(), 1, "expected one JSON record: {records:?}");
    records[0].clone()
}

fn names(record: &Value, key: &str) -> Vec<String> {
    record[key]
        .as_array()
        .unwrap_or_else(|| panic!("expected array at {key}: {record}"))
        .iter()
        .map(|item| {
            item["name"]
                .as_str()
                .unwrap_or_else(|| panic!("expected name in {item}"))
                .to_string()
        })
        .collect()
}

fn test_paths(record: &Value) -> Vec<String> {
    record["linked_tests"]
        .as_array()
        .expect("linked_tests array")
        .iter()
        .map(|test| test["path"].as_str().expect("test path").to_string())
        .collect()
}

fn contract_kinds(record: &Value) -> Vec<String> {
    record["contracts"]
        .as_array()
        .expect("contracts array")
        .iter()
        .map(|contract| {
            contract["kind"]
                .as_str()
                .expect("contract kind")
                .to_string()
        })
        .collect()
}

#[test]
fn impact_json_separates_callers_callees_linked_tests_and_contracts() {
    let dir = TestDir::new();
    write_impact_project(&dir, "");
    build_index(&dir, "");

    let output = run_impact(&dir, "", &["--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let record = assert_single_json(&output);

    assert_eq!(record["type"], "impact");
    assert_eq!(record["target"]["name"], "helper");
    assert_eq!(record["target"]["kind"], "function");
    assert_eq!(record["target"]["path"], "src/lib.rs");
    assert_eq!(record["target"]["line"], 9);
    assert_eq!(record["target"]["end_line"], 11);
    assert_eq!(record["target"]["public"], true);
    assert!(
        record["target"]["signature"]
            .as_str()
            .unwrap()
            .contains("pub fn helper(session: Session)"),
        "{record}"
    );

    let direct = names(&record, "direct_callers");
    assert_eq!(direct.len(), 2, "{direct:?}");
    assert!(direct.contains(&"middleware".to_string()), "{direct:?}");
    assert!(
        direct.contains(&"helper_direct_test".to_string()),
        "{direct:?}"
    );
    assert_eq!(record["direct_callers"][0]["distance"], 1);
    assert!(record["direct_callers"][0]["score"].as_f64().unwrap() > 0.0);

    let transitive = names(&record, "transitive_callers");
    assert_eq!(transitive, vec!["handler", "entry", "handler_flow_test"]);
    let handler = record["transitive_callers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == "handler")
        .expect("handler caller");
    assert_eq!(handler["distance"], 2);
    let entry = record["transitive_callers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["name"] == "entry")
        .expect("entry caller");
    assert_eq!(entry["distance"], 3);

    let callees = names(&record, "callees");
    assert_eq!(callees, vec!["audit"]);
    assert_eq!(record["callees"][0]["distance"], 1);
    assert!(record["transitive_callees"].as_array().unwrap().is_empty());

    assert_eq!(
        test_paths(&record),
        vec!["tests/handler_test.rs", "tests/helper_test.rs"]
    );
    let linked_tests = record["linked_tests"].as_array().unwrap();
    let flow_symbol = &linked_tests[0]["symbols"][0];
    assert_eq!(flow_symbol["name"], "handler_flow_test");
    assert_eq!(flow_symbol["kind"], "function");
    assert_eq!(flow_symbol["line"], 4);
    assert_eq!(flow_symbol["distance"], 3);
    assert_eq!(flow_symbol["direct"], false);
    let direct_symbol = &linked_tests[1]["symbols"][0];
    assert_eq!(direct_symbol["name"], "helper_direct_test");
    assert_eq!(direct_symbol["line"], 5);
    assert_eq!(direct_symbol["distance"], 1);
    assert_eq!(direct_symbol["direct"], true);

    let kinds = contract_kinds(&record);
    assert!(kinds.contains(&"public_api".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"type_declaration".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"import".to_string()), "{kinds:?}");
    let contracts = record["contracts"].as_array().unwrap();
    let helper_contract = contracts
        .iter()
        .find(|contract| contract["kind"] == "public_api" && contract["name"] == "helper")
        .expect("public helper contract");
    assert_eq!(helper_contract["path"], "src/lib.rs");
    assert_eq!(helper_contract["line"], 9);
    let session_contract = contracts
        .iter()
        .find(|contract| contract["kind"] == "type_declaration" && contract["name"] == "Session")
        .expect("Session type contract");
    assert_eq!(session_contract["path"], "src/lib.rs");
    let import_contract = contracts
        .iter()
        .find(|contract| contract["kind"] == "import")
        .expect("import contract");
    assert_eq!(import_contract["path"], "tests/helper_test.rs");
    assert!(
        import_contract["signature"]
            .as_str()
            .unwrap()
            .contains("helper"),
        "{import_contract}"
    );
    assert!(contracts
        .iter()
        .any(|contract| contract["kind"] == "public_api" && contract["name"] == "middleware"));

    let counts = &record["counts"];
    assert_eq!(counts["direct_callers"], direct.len());
    assert_eq!(counts["transitive_callers"], transitive.len());
    assert_eq!(counts["callees"], callees.len());
    assert_eq!(counts["transitive_callees"], 0);
    assert_eq!(counts["linked_tests"], linked_tests.len());
    assert_eq!(counts["contracts"], contracts.len());

    let diffusion = &record["diffusion"];
    assert_eq!(diffusion["time"], 2.0);
    assert_eq!(diffusion["epsilon"], 0.0001);
    assert!(diffusion["iterations"].as_u64().unwrap() >= 1);
    assert!(diffusion["visited"].as_u64().unwrap() >= 1);
    assert_eq!(diffusion["truncated"], false);
}

#[test]
fn impact_human_output_and_graph_deps_aliases_agree() {
    let dir = TestDir::new();
    write_impact_project(&dir, "");
    build_index(&dir, "");

    let human = run_impact(&dir, "", &[]);
    assert!(human.status.success(), "{}", stderr(&human));
    assert!(stderr(&human).is_empty(), "{}", stderr(&human));
    let text = stdout(&human);
    assert!(
        text.contains("impact: helper (function) src/lib.rs:9 public"),
        "{text}"
    );
    assert!(text.contains("diffusion: iterations "), "{text}");
    assert!(text.contains("direct callers (2):"), "{text}");
    assert!(text.contains("transitive callers (3):"), "{text}");
    assert!(text.contains("callees (1):"), "{text}");
    assert!(text.contains("linked tests (2):"), "{text}");
    assert!(text.contains("tests/helper_test.rs"), "{text}");
    assert!(text.contains("direct"), "{text}");
    assert!(text.contains("indirect"), "{text}");
    assert!(text.contains("contracts (6):"), "{text}");
    assert!(text.contains("public_api src/lib.rs:9 helper"), "{text}");

    let canonical = assert_single_json(&run_impact(&dir, "", &["--json"]));
    for alias in ["graph", "deps"] {
        let output = ripseek(dir.path(), &[alias, "helper", "--json"]);
        assert!(output.status.success(), "{alias}: {}", stderr(&output));
        let record = assert_single_json(&output);
        assert_eq!(record["type"], "impact");
        assert_eq!(record["target"], canonical["target"], "{alias}");
        assert_eq!(
            record["direct_callers"], canonical["direct_callers"],
            "{alias}"
        );
        assert_eq!(
            record["transitive_callers"], canonical["transitive_callers"],
            "{alias}"
        );
        assert_eq!(record["callees"], canonical["callees"], "{alias}");
        assert_eq!(record["linked_tests"], canonical["linked_tests"], "{alias}");
        assert_eq!(record["contracts"], canonical["contracts"], "{alias}");
        assert_eq!(record["diffusion"], canonical["diffusion"], "{alias}");
    }
}

#[test]
fn impact_depth_limits_and_diffusion_options_change_findings() {
    let dir = TestDir::new();
    write_impact_project(&dir, "");
    build_index(&dir, "");

    let shallow = run_impact(&dir, "", &["--depth", "1", "--json"]);
    assert!(shallow.status.success(), "{}", stderr(&shallow));
    let shallow = assert_single_json(&shallow);
    assert_eq!(
        names(&shallow, "direct_callers"),
        vec!["middleware", "helper_direct_test"]
    );
    assert!(shallow["transitive_callers"].as_array().unwrap().is_empty());
    assert_eq!(names(&shallow, "callees"), vec!["audit"]);
    assert_eq!(test_paths(&shallow), vec!["tests/helper_test.rs"]);
    assert!(shallow["contracts"]
        .as_array()
        .unwrap()
        .iter()
        .all(|contract| contract["name"] != "handler" && contract["name"] != "entry"));

    let medium = run_impact(&dir, "", &["--max-depth", "2", "--json"]);
    assert!(medium.status.success(), "{}", stderr(&medium));
    let medium = assert_single_json(&medium);
    assert_eq!(names(&medium, "transitive_callers"), vec!["handler"]);
    assert_eq!(test_paths(&medium), vec!["tests/helper_test.rs"]);

    let default = assert_single_json(&run_impact(&dir, "", &["--json"]));
    let faster = run_impact(
        &dir,
        "",
        &["--diffusion-time", "0.5", "--tol", "0.01", "--json"],
    );
    assert!(faster.status.success(), "{}", stderr(&faster));
    let faster = assert_single_json(&faster);
    assert_eq!(faster["diffusion"]["time"], 0.5);
    assert_eq!(faster["diffusion"]["epsilon"], 0.01);
    assert!(faster["diffusion"]["iterations"].as_u64().unwrap() >= 1);
    assert!(
        faster["diffusion"]["iterations"].as_u64().unwrap()
            <= default["diffusion"]["iterations"].as_u64().unwrap(),
        "{} vs {}",
        faster["diffusion"]["iterations"],
        default["diffusion"]["iterations"]
    );
    assert_eq!(
        names(&faster, "direct_callers"),
        names(&default, "direct_callers")
    );
    assert_eq!(
        names(&faster, "transitive_callers"),
        names(&default, "transitive_callers")
    );

    let tighter = run_impact(
        &dir,
        "",
        &["--time", "3.0", "--epsilon", "0.000001", "--json"],
    );
    assert!(tighter.status.success(), "{}", stderr(&tighter));
    let tighter = assert_single_json(&tighter);
    assert_eq!(tighter["diffusion"]["time"], 3.0);
    assert_eq!(tighter["diffusion"]["epsilon"], 0.000001);
    assert!(tighter["diffusion"].get("truncated").is_some());

    for invalid in [
        vec!["--depth", "0"],
        vec!["--depth", "65"],
        vec!["--time", "0"],
        vec!["--time", "inf"],
        vec!["--epsilon", "NaN"],
        vec!["--epsilon", "-0.1"],
    ] {
        let output = run_impact(&dir, "", &invalid);
        assert_eq!(
            output.status.code(),
            Some(2),
            "flags {invalid:?}: {}",
            stderr(&output)
        );
        assert!(stdout(&output).is_empty(), "flags {invalid:?}");
        assert!(!stderr(&output).is_empty(), "flags {invalid:?}");
    }
}

#[test]
fn impact_file_filter_disambiguates_and_supports_explicit_path() {
    let dir = TestDir::new();
    let prefix = "app";
    dir.write(
        &project_path(prefix, "src/a.rs"),
        "pub fn dup() -> i32 {\n    1\n}\n\npub fn use_a() -> i32 {\n    dup()\n}\n",
    );
    dir.write(
        &project_path(prefix, "src/b.rs"),
        "pub fn dup() -> i32 {\n    2\n}\n\npub fn use_b() -> i32 {\n    dup()\n}\n",
    );
    build_index(&dir, prefix);

    let ambiguous = ripseek(dir.path(), &["impact", "dup", prefix, "--json"]);
    assert_eq!(ambiguous.status.code(), Some(2));
    assert!(stdout(&ambiguous).is_empty());
    let err = stderr(&ambiguous);
    assert!(err.contains("ambiguous"), "{err}");
    assert!(err.contains("--file"), "{err}");
    assert!(err.contains("src/a.rs:1"), "{err}");
    assert!(err.contains("src/b.rs:1"), "{err}");

    let first = ripseek(
        dir.path(),
        &["impact", "dup", prefix, "--file", "src/a.rs", "--json"],
    );
    assert!(first.status.success(), "{}", stderr(&first));
    let record = assert_single_json(&first);
    assert_eq!(record["target"]["path"], "src/a.rs");
    assert_eq!(record["target"]["line"], 1);
    assert_eq!(names(&record, "direct_callers"), vec!["use_a"]);

    let second = ripseek(
        dir.path(),
        &["graph", "dup", prefix, "--file", "b.rs", "--json"],
    );
    assert!(second.status.success(), "{}", stderr(&second));
    let record = assert_single_json(&second);
    assert_eq!(record["target"]["path"], "src/b.rs");
    assert_eq!(names(&record, "direct_callers"), vec!["use_b"]);

    let wrong_file = ripseek(
        dir.path(),
        &["impact", "dup", prefix, "--file", "src/c.rs", "--json"],
    );
    assert_eq!(wrong_file.status.code(), Some(2));
    let err = stderr(&wrong_file);
    assert!(
        err.contains("not found in index for file 'src/c.rs'"),
        "{err}"
    );

    let nonexistent = ripseek(dir.path(), &["impact", "dup", "missing-root"]);
    assert_eq!(nonexistent.status.code(), Some(2));
    assert!(
        stderr(&nonexistent).contains("does not exist"),
        "{}",
        stderr(&nonexistent)
    );
}

#[test]
fn impact_reports_missing_corrupt_index_and_unknown_symbol_cleanly() {
    let dir = TestDir::new();
    write_impact_project(&dir, "");

    let missing = run_impact(&dir, "", &["--json"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(stdout(&missing).is_empty());
    let err = stderr(&missing);
    assert!(err.contains("index not found"), "{err}");
    assert!(err.contains("ripseek index"), "{err}");

    build_index(&dir, "");
    let unknown = ripseek(dir.path(), &["impact", "does_not_exist", "--json"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stdout(&unknown).is_empty());
    let err = stderr(&unknown);
    assert!(err.contains("not found in index"), "{err}");

    let empty_name = ripseek(dir.path(), &["impact", "", "--json"]);
    assert_eq!(empty_name.status.code(), Some(2));
    assert!(
        stderr(&empty_name).contains("must not be empty"),
        "{}",
        stderr(&empty_name)
    );

    dir.write(".ripseek/index.bin", b"not an index");
    let corrupt = run_impact(&dir, "", &["--json"]);
    assert_eq!(corrupt.status.code(), Some(2));
    assert!(stdout(&corrupt).is_empty());
    let err = stderr(&corrupt);
    assert!(
        err.contains("index is truncated") || err.contains("invalid index"),
        "{err}"
    );
    assert!(err.contains("ripseek index --rebuild"), "{err}");
}
