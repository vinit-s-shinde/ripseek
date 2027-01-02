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

fn write_pack_project(dir: &TestDir, prefix: &str) {
    dir.write(
        &project_path(prefix, "src/auth/middleware.rs"),
        "pub struct Request {\n    pub token: String,\n}\n\npub struct Response {\n    pub status: u16,\n}\n\npub fn verify_token(token: &str) -> bool {\n    !token.is_empty()\n}\n\npub fn auth_middleware(req: Request) -> Response {\n    if verify_token(&req.token) {\n        Response { status: 200 }\n    } else {\n        Response { status: 401 }\n    }\n}\n\npub fn auth_middleware_legacy(req: Request) -> Response {\n    if verify_token(&req.token) {\n        Response { status: 200 }\n    } else {\n        Response { status: 401 }\n    }\n}\n",
    );
    dir.write(
        &project_path(prefix, "src/auth/entry.rs"),
        "pub fn auth_entrypoint(req: Request) -> Response {\n    auth_middleware(req)\n}\n",
    );
    dir.write(
        &project_path(prefix, "src/auth/boilerplate.rs"),
        "pub fn auth_boilerplate() -> i32 {\n    // ------------------------------------------------------------------------------------------------------------------------------------------------------------\n    0\n}\n",
    );
    dir.write(
        &project_path(prefix, "src/generated/auth_generated.rs"),
        "pub fn auth_middleware_generated() -> bool {\n    true\n}\n",
    );
    dir.write(
        &project_path(prefix, "src/billing.rs"),
        "pub fn calculate_invoice() -> i32 {\n    42\n}\n",
    );
    dir.write(
        &project_path(prefix, "tests/auth_test.rs"),
        "#[test]\nfn auth_middleware_test() {\n    let _ = auth_middleware(Request { token: \"ok\".to_string() });\n}\n",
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

fn pack_args(prefix: &str, query: &str, max_tokens: usize, json: bool) -> Vec<String> {
    let mut args = vec![
        "pack".to_string(),
        "--query".to_string(),
        query.to_string(),
        "--max-tokens".to_string(),
        max_tokens.to_string(),
    ];
    if !prefix.is_empty() {
        args.push(prefix.to_string());
    }
    if json {
        args.push("--json".to_string());
    }
    args
}

fn run_pack(
    dir: &TestDir,
    prefix: &str,
    query: &str,
    max_tokens: usize,
    json: bool,
) -> std::process::Output {
    let args = pack_args(prefix, query, max_tokens, json);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    ripseek(dir.path(), &refs)
}

fn assert_single_json(output: &std::process::Output) -> Value {
    let records = json_lines(output);
    assert_eq!(records.len(), 1, "expected one JSON record: {records:?}");
    records[0].clone()
}

fn estimated_tokens(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        (text.chars().count() + 1).div_ceil(4)
    }
}

fn snippets(record: &Value) -> &Vec<Value> {
    record["snippets"].as_array().expect("snippets array")
}

fn snippet<'a>(record: &'a Value, name: &str) -> Option<&'a Value> {
    snippets(record)
        .iter()
        .find(|snippet| snippet["name"] == name)
}

fn has_path_containing(record: &Value, needle: &str) -> bool {
    snippets(record)
        .iter()
        .any(|snippet| snippet["path"].as_str().unwrap_or("").contains(needle))
}

#[test]
fn indexed_pack_recovers_body_evidence_and_keeps_it_current() {
    let dir = TestDir::new();
    dir.write(
        "src/request.rs",
        r#"fn process_request() -> usize {
    let cause = "connection_pool_exhausted";
    cause.len()
}
"#,
    );
    dir.write(
        "src/entry.rs",
        "fn forward_request() -> usize { process_request() }\n",
    );
    dir.write(
        "src/jobs.rs",
        "fn run_scheduler() -> bool {\n    let reconcileLedger = true;\n    reconcileLedger\n}\n",
    );
    dir.write("src/api.rs", "fn scheduler_status() -> i32 { 42 }\n");

    let pack = |query| {
        let output = run_pack(&dir, "", query, 4000, true);
        assert!(output.status.success(), "{query}: {}", stderr(&output));
        assert_single_json(&output)
    };
    let queries = [
        (
            "connection_pool_exhausted",
            "process_request",
            "connection_pool_exhausted",
        ),
        ("reconcileLedger", "run_scheduler", "reconcileLedger"),
        ("reconcil", "run_scheduler", "reconcileLedger"),
        ("oncile", "run_scheduler", "reconcileLedger"),
        ("scheduler ledger", "run_scheduler", "reconcileLedger"),
    ];
    let assert_evidence = |record: &Value, name, expected| {
        let found = snippet(record, name).unwrap_or_else(|| panic!("missing {name}: {record}"));
        assert_eq!(found["mode"], "full", "{found}");
        assert!(
            found["body"].as_str().unwrap().contains(expected),
            "{found}"
        );
    };
    for (query, name, expected) in queries {
        assert_evidence(&pack(query), name, expected);
    }

    build_index(&dir, "");
    for (query, name, expected) in queries {
        let record = pack(query);
        assert_evidence(&record, name, expected);
        assert!(snippet(&record, name).unwrap()["qualified"].is_string());
        assert_eq!(pack(query), record, "{query}");
    }
    let literal = pack("connection_pool_exhausted");
    let caller = snippet(&literal, "forward_request").expect("caller discovered from body seed");
    assert_eq!(caller["mode"], "signature", "{caller}");
    assert!(caller["evidence"].is_object(), "{caller}");
    assert!(snippet(&pack("scheduler ledger"), "scheduler_status").is_some());

    dir.write(
        "src/request.rs",
        r#"fn process_request() -> usize {
    let cause = "upstream_connection_refused";
    cause.len()
}
"#,
    );
    for rebuild in [false, true] {
        if rebuild {
            build_index(&dir, "");
        }
        assert_evidence(
            &pack("upstream_connection_refused"),
            "process_request",
            "upstream_connection_refused",
        );
        assert!(snippets(&pack("exhausted")).is_empty());
    }
}

#[test]
fn pack_keeps_distinct_operators_and_literals_in_nearby_bodies() {
    let dir = TestDir::new();
    dir.write(
        "src/timeout.rs",
        r#"pub fn timeout_increase(request_timeout: i32) -> i32 {
    request_timeout + 100
}

pub fn timeout_decrease(request_timeout: i32) -> i32 {
    request_timeout - 100
}

pub fn timeout_extend(request_timeout: i32) -> i32 {
    request_timeout + 500
}
"#,
    );
    for indexed in [false, true] {
        if indexed {
            build_index(&dir, "");
        }
        let output = run_pack(&dir, "", "timeout", 4000, true);
        assert!(output.status.success(), "{}", stderr(&output));
        let record = assert_single_json(&output);
        for (name, expression) in [
            ("timeout_increase", "request_timeout + 100"),
            ("timeout_decrease", "request_timeout - 100"),
            ("timeout_extend", "request_timeout + 500"),
        ] {
            let candidate =
                snippet(&record, name).unwrap_or_else(|| panic!("missing {name}: {record}"));
            assert_eq!(candidate["mode"], "full", "{candidate}");
            assert!(
                candidate["body"].as_str().unwrap().contains(expression),
                "{candidate}"
            );
        }
    }
}

#[test]
fn pack_query_keeps_hot_target_full_and_callers_as_signatures() {
    let dir = TestDir::new();
    write_pack_project(&dir, "");
    build_index(&dir, "");

    let output = run_pack(&dir, "", "auth middleware", 4000, true);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let record = assert_single_json(&output);
    assert_eq!(record["type"], "pack");
    assert_eq!(record["query"], "auth middleware");
    assert_eq!(record["max_tokens"], 4000);
    let selected = snippets(&record);
    assert!(!selected.is_empty(), "{record}");

    let middleware = snippet(&record, "auth_middleware").expect("auth_middleware target");
    assert_eq!(middleware["mode"], "full");
    assert_eq!(middleware["kind"], "function");
    assert_eq!(middleware["path"], "src/auth/middleware.rs");
    assert_eq!(middleware["start_line"], 13);
    assert_eq!(middleware["end_line"], 19);
    assert!(middleware["relevance"].as_f64().unwrap() > 0.5);
    let body = middleware["body"].as_str().expect("full body");
    assert!(body.contains("pub fn auth_middleware"), "{body}");
    assert!(body.contains("verify_token"), "{body}");
    assert!(
        middleware["signature"]
            .as_str()
            .unwrap()
            .contains("auth_middleware"),
        "{middleware}"
    );
    assert_eq!(
        middleware["tokens"].as_u64().unwrap() as usize,
        estimated_tokens(body)
    );
    assert_eq!(
        selected[0]["name"], "auth_middleware",
        "highest-relevance target sorts first"
    );

    let caller = snippet(&record, "auth_entrypoint").expect("graph caller as signature");
    assert_eq!(caller["mode"], "signature");
    assert_eq!(caller["path"], "src/auth/entry.rs");
    assert!(
        caller.get("body").is_none(),
        "signature snippets omit body: {caller}"
    );
    assert!(
        caller["signature"]
            .as_str()
            .unwrap()
            .contains("auth_entrypoint"),
        "{caller}"
    );

    let test = snippet(&record, "auth_middleware_test").expect("hot test target");
    assert_eq!(test["mode"], "full");
    assert!(test["body"].as_str().unwrap().contains("auth_middleware"));

    assert!(
        snippet(&record, "auth_middleware_legacy").is_none(),
        "near-duplicate legacy body must be dropped: {record}"
    );
    let request = snippet(&record, "Request").expect("paired Request type");
    let response = snippet(&record, "Response").expect("paired Response type");
    assert_eq!(request["kind"], "struct");
    assert_eq!(response["kind"], "struct");
    assert_eq!(request["mode"], "full");
    assert_eq!(response["mode"], "full");

    assert!(!has_path_containing(&record, "generated"), "{record}");
    assert!(snippet(&record, "auth_boilerplate").is_none(), "{record}");
    assert!(snippet(&record, "calculate_invoice").is_none(), "{record}");

    let stats = &record["stats"];
    assert!(stats["candidates"].as_u64().unwrap() >= 4);
    assert_eq!(stats["selected"], selected.len());
    assert!(
        stats["dropped_boilerplate"].as_u64().unwrap() >= 1,
        "{stats}"
    );
    assert!(stats["duplicate_pairs"].as_u64().unwrap() >= 1, "{stats}");
    assert!(stats["swaps"].is_number(), "{stats}");
    let seeds = stats["lexical_seeds"].as_array().unwrap();
    assert!(
        seeds.iter().any(|seed| seed == "auth_middleware"),
        "{seeds:?}"
    );
    let diffusion = &stats["diffusion"];
    assert!(diffusion["iterations"].as_u64().unwrap() >= 1);
    assert!(diffusion["visited"].as_u64().unwrap() >= 1);
    assert!(diffusion["truncated"].is_boolean());
}

#[test]
fn pack_graph_expansion_renders_callers_as_signatures() {
    let dir = TestDir::new();
    write_pack_project(&dir, "");
    build_index(&dir, "");

    let output = run_pack(&dir, "", "verify token", 4000, true);
    assert!(output.status.success(), "{}", stderr(&output));
    let record = assert_single_json(&output);

    let target = snippet(&record, "verify_token").expect("verify_token target");
    assert_eq!(target["mode"], "full");
    assert!(target["body"].as_str().unwrap().contains("is_empty"));

    let caller = snippet(&record, "auth_middleware").expect("caller signature");
    assert_eq!(caller["mode"], "signature");
    assert!(caller.get("body").is_none(), "{caller}");
    assert!(
        caller["signature"]
            .as_str()
            .unwrap()
            .contains("pub fn auth_middleware"),
        "{caller}"
    );
    let seeds = record["stats"]["lexical_seeds"].as_array().unwrap();
    assert!(seeds.iter().any(|seed| seed == "verify_token"), "{seeds:?}");
    assert!(
        snippet(&record, "auth_middleware_legacy").is_none()
            || snippet(&record, "auth_middleware_legacy").unwrap()["mode"] == "signature"
    );
}

#[test]
fn pack_drops_low_entropy_boilerplate_and_generated_paths() {
    let dir = TestDir::new();
    write_pack_project(&dir, "");
    build_index(&dir, "");

    let boilerplate = run_pack(&dir, "", "auth boilerplate", 4000, true);
    assert!(boilerplate.status.success(), "{}", stderr(&boilerplate));
    let record = assert_single_json(&boilerplate);
    assert!(snippet(&record, "auth_boilerplate").is_none(), "{record}");
    assert!(
        record["stats"]["dropped_boilerplate"].as_u64().unwrap() >= 1,
        "{record}"
    );

    let generated = run_pack(&dir, "", "auth generated", 4000, true);
    assert!(generated.status.success(), "{}", stderr(&generated));
    let record = assert_single_json(&generated);
    assert!(!has_path_containing(&record, "generated"), "{record}");
    assert!(
        snippet(&record, "auth_middleware_generated").is_none(),
        "{record}"
    );
    assert!(
        record["stats"]["dropped_boilerplate"].as_u64().unwrap() >= 1,
        "{record}"
    );
}

#[test]
fn pack_enforces_hard_token_budget_in_json_and_human_output() {
    let dir = TestDir::new();
    write_pack_project(&dir, "");
    build_index(&dir, "");

    for budget in [1usize, 10, 40, 80, 140, 220, 400, 1200] {
        let output = run_pack(&dir, "", "auth middleware", budget, true);
        assert!(
            output.status.success(),
            "budget {budget}: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).is_empty(),
            "budget {budget}: {}",
            stderr(&output)
        );
        let text = stdout(&output);
        assert!(
            estimated_tokens(&text) <= budget,
            "JSON budget {budget} exceeded: {} tokens in {text}",
            estimated_tokens(&text)
        );
        if !text.is_empty() {
            let record = assert_single_json(&output);
            assert_eq!(record["type"], "pack");
            assert_eq!(record["max_tokens"], budget);
            assert_eq!(
                record["stats"]["selected"].as_u64().unwrap() as usize,
                snippets(&record).len()
            );
            for item in snippets(&record) {
                assert!(item["tokens"].as_u64().unwrap() >= 1, "{item}");
                if item["mode"] == "full" {
                    assert!(item["body"].is_string(), "{item}");
                } else {
                    assert_eq!(item["mode"], "signature", "{item}");
                    assert!(item.get("body").is_none(), "{item}");
                }
            }
        }
        if budget == 400 {
            assert!(
                !text.is_empty(),
                "400-token JSON budget should fit snippets"
            );
            let record = assert_single_json(&output);
            assert!(!snippets(&record).is_empty(), "{record}");
            assert!(snippet(&record, "auth_middleware").is_some(), "{record}");
        }
    }

    for budget in [1usize, 20, 50, 80, 120, 160, 300] {
        let output = run_pack(&dir, "", "auth middleware", budget, false);
        assert!(
            output.status.success(),
            "budget {budget}: {}",
            stderr(&output)
        );
        let text = stdout(&output);
        assert!(
            estimated_tokens(&text) <= budget,
            "human budget {budget} exceeded: {} tokens in {text}",
            estimated_tokens(&text)
        );
        if !text.is_empty() {
            assert!(
                text.starts_with("pack: query=\"auth middleware\""),
                "{text}"
            );
        }
        if budget == 160 {
            assert!(text.contains("src/auth/middleware.rs"), "{text}");
            assert!(text.contains("[full]"), "{text}");
        }
    }

    let quoted = run_pack(&dir, "", "auth \"middleware\"", 200, false);
    assert!(quoted.status.success(), "{}", stderr(&quoted));
    let text = stdout(&quoted);
    assert!(estimated_tokens(&text) <= 200);
    assert!(
        text.lines()
            .next()
            .unwrap_or("")
            .contains("query=\"auth 'middleware'\""),
        "{text}"
    );
    assert!(!text.contains("query=\"auth \"middleware\"\""), "{text}");
}

#[test]
fn pack_supports_aliases_explicit_path_and_relevance_filtering() {
    let dir = TestDir::new();
    let prefix = "app";
    write_pack_project(&dir, prefix);
    build_index(&dir, prefix);

    let canonical = run_pack(&dir, prefix, "auth middleware", 4000, true);
    assert!(canonical.status.success(), "{}", stderr(&canonical));
    let canonical = assert_single_json(&canonical);

    let alias = ripseek(
        dir.path(),
        &[
            "budget",
            "--query",
            "auth middleware",
            "--max-tokens",
            "4000",
            prefix,
            "--json",
        ],
    );
    assert!(alias.status.success(), "{}", stderr(&alias));
    let alias = assert_single_json(&alias);
    assert_eq!(alias["type"], "pack");
    assert_eq!(alias["snippets"], canonical["snippets"]);
    assert_eq!(alias["stats"], canonical["stats"]);

    let billing = run_pack(&dir, prefix, "calculate invoice", 4000, true);
    assert!(billing.status.success(), "{}", stderr(&billing));
    let billing = assert_single_json(&billing);
    let first = &snippets(&billing)[0];
    assert_eq!(first["name"], "calculate_invoice");
    assert_eq!(first["mode"], "full");
    assert!(first["body"].as_str().unwrap().contains("42"));
    assert!(snippet(&billing, "auth_middleware").is_none(), "{billing}");

    let no_matches = run_pack(&dir, prefix, "no_such_symbol_xyz", 4000, true);
    assert!(no_matches.status.success(), "{}", stderr(&no_matches));
    let record = assert_single_json(&no_matches);
    assert!(snippets(&record).is_empty(), "{record}");
    assert_eq!(record["stats"]["candidates"], 0);
    assert_eq!(record["stats"]["selected"], 0);
    assert!(record["stats"]["lexical_seeds"]
        .as_array()
        .unwrap()
        .is_empty());

    let human_empty = run_pack(&dir, prefix, "no_such_symbol_xyz", 4000, false);
    assert!(human_empty.status.success(), "{}", stderr(&human_empty));
    let text = stdout(&human_empty);
    assert!(text.contains("snippets=0 candidates=0"), "{text}");
}

#[test]
fn pack_rejects_invalid_queries_options_and_missing_or_corrupt_indexes() {
    let dir = TestDir::new();
    write_pack_project(&dir, "");

    let missing = run_pack(&dir, "", "auth middleware", 4000, true);
    assert!(missing.status.success(), "{}", stderr(&missing));
    let fallback: Value = serde_json::from_str(stdout(&missing).trim()).expect("fallback json");
    assert_eq!(fallback["type"], "pack");
    assert!(
        !fallback["snippets"].as_array().unwrap().is_empty(),
        "fallback should return matching snippets: {fallback}"
    );

    build_index(&dir, "");
    let before = std::fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap();

    for query in ["", "   ", "the of and"] {
        let output = run_pack(&dir, "", query, 4000, true);
        assert_eq!(output.status.code(), Some(2), "query {query:?}");
        assert!(stdout(&output).is_empty(), "query {query:?}");
        let err = stderr(&output);
        assert!(
            err.contains("query must not be empty") || err.contains("searchable term"),
            "query {query:?}: {err}"
        );
    }

    for args in [
        vec!["pack"],
        vec!["pack", "--query", "auth", "--max-tokens", "0"],
        vec!["pack", "--query", "auth", "--max-tokens", "-5"],
        vec!["pack", "--query", "auth", "--max-tokens", "nope"],
        vec!["budget", "--max-tokens", "100"],
    ] {
        let output = ripseek(dir.path(), &args);
        assert_eq!(output.status.code(), Some(2), "args {args:?}");
        assert!(!stderr(&output).is_empty(), "args {args:?}");
    }

    let missing_root = ripseek(dir.path(), &["pack", "--query", "auth", "missing-root"]);
    assert_eq!(missing_root.status.code(), Some(2));
    assert!(
        stderr(&missing_root).contains("does not exist"),
        "{}",
        stderr(&missing_root)
    );

    let ok = run_pack(&dir, "", "auth middleware", 4000, true);
    assert!(ok.status.success(), "{}", stderr(&ok));
    let after = std::fs::read(dir.path().join(".ripseek").join("index.bin")).unwrap();
    assert_eq!(before, after, "pack must not modify the index");

    dir.write(".ripseek/index.bin", b"not an index");
    let corrupt = run_pack(&dir, "", "auth middleware", 4000, true);
    assert!(corrupt.status.success(), "{}", stderr(&corrupt));
    let fallback: Value = serde_json::from_str(stdout(&corrupt).trim()).expect("fallback json");
    assert_eq!(fallback["type"], "pack");
}
