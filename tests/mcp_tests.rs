mod common;

use common::TestDir;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SAFE_BUG_REPORTING_RULE: &str = "When a `ripseek` process panics, emits broken `--json`, returns a wrong AST match/edit, or has a severe slowdown, run `ripseek report` to prepare a redacted bug-report draft and show it to the human. After explicit approval, submit it with the available GitHub issue tool or `gh issue create`; never submit without permission.";

const READ_TIMEOUT: Duration = Duration::from_secs(20);

struct McpClient {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    reader: JoinHandle<()>,
    next_id: u64,
}

impl McpClient {
    fn spawn(dir: &Path, extra_args: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ripseek"));
        command
            .current_dir(dir)
            .args(["serve", "--mcp"])
            .args(extra_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("spawn MCP server");
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (tx, lines) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim_end_matches(['\r', '\n']).to_string();
                        if tx.send(trimmed).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Self {
            child,
            stdin: Some(stdin),
            lines,
            reader,
            next_id: 1,
        }
    }

    fn spawn_default(dir: &Path) -> Self {
        Self::spawn(dir, &["--root", "."])
    }

    fn send(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().expect("server stdin open");
        serde_json::to_writer(&mut *stdin, &message).expect("encode JSON-RPC");
        stdin.write_all(b"\n").expect("write newline");
        stdin.flush().expect("flush JSON-RPC");
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }));
        self.read_response(id)
    }

    fn read_response(&mut self, id: u64) -> Value {
        loop {
            let line = self
                .lines
                .recv_timeout(READ_TIMEOUT)
                .unwrap_or_else(|err| panic!("timed out waiting for response id {id}: {err}"));
            if line.trim().is_empty() {
                continue;
            }
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|err| panic!("bad JSON line {line}: {err}"));
            if message.get("id") == Some(&json!(id)) {
                return message;
            }
        }
    }

    fn handshake(&mut self) -> Value {
        let response = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "ripseek-mcp-tests", "version": "0.1"}
            }),
        );
        assert!(
            response.get("error").is_none(),
            "initialize failed: {response}"
        );
        self.notify("notifications/initialized", json!({}));
        response
    }

    fn call_tool_raw(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": name, "arguments": arguments}))
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        let response = self.call_tool_raw(name, arguments);
        assert!(
            response.get("error").is_none(),
            "unexpected protocol error for tool {name}: {response}"
        );
        response
            .get("result")
            .unwrap_or_else(|| panic!("missing tool result for {name}: {response}"))
            .clone()
    }

    fn close(mut self) -> String {
        drop(self.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            match self.child.try_wait().expect("poll MCP server") {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    break self.child.wait().expect("wait for killed MCP server");
                }
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        assert!(status.success(), "MCP server exited with {status}");
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        let _ = self.reader.join();
        stderr
    }
}

fn tool_text(result: &Value) -> String {
    result["content"]
        .as_array()
        .unwrap_or_else(|| panic!("tool result has no content array: {result}"))
        .iter()
        .map(|block| block["text"].as_str().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_tool_ok(result: &Value, context: &str) -> String {
    assert_ne!(
        result.get("isError"),
        Some(&json!(true)),
        "{context} returned a tool error: {}",
        tool_text(result)
    );
    tool_text(result)
}

fn assert_tool_error(result: &Value, context: &str) -> String {
    assert_eq!(
        result.get("isError"),
        Some(&json!(true)),
        "{context} should be a tool-level error: {result}"
    );
    tool_text(result)
}

#[test]
fn implicit_delta_is_per_connection_and_named_sessions_are_shared() {
    let dir = TestDir::new();
    dir.write("a.txt", "hello\n");
    let mut first = McpClient::spawn_default(dir.path());
    let mut second = McpClient::spawn_default(dir.path());
    first.handshake();
    second.handshake();
    let read =
        |client: &mut McpClient, args| assert_tool_ok(&client.call_tool("read", args), "read");
    let implicit = json!({"targets": ["a.txt"], "delta": true});
    for client in [&mut first, &mut second] {
        assert!(read(client, implicit.clone()).contains("1 | hello"));
        assert!(read(client, implicit.clone()).contains("unchanged @"));
    }
    let named = json!({"targets": ["a.txt"], "delta": true, "session": "shared"});
    assert!(read(&mut first, named.clone()).contains("1 | hello"));
    assert!(read(&mut second, named).contains("unchanged @"));
    first.close();
    second.close();
}

#[test]
fn named_mcp_session_remains_usable_after_zero_line_read() {
    let dir = TestDir::new();
    dir.write("lines.txt", "alpha\nbeta\n");
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let empty = client.call_tool(
        "read",
        json!({"targets": ["lines.txt"], "limit": 0, "session": "empty-range"}),
    );
    let output = assert_tool_ok(&empty, "zero-line read");
    assert!(output.contains("-- lines 0 of 2 --"), "{output}");

    let args = json!({"targets": ["lines.txt:1"], "session": "empty-range"});
    let first = client.call_tool("read", args.clone());
    let output = assert_tool_ok(&first, "first nonempty read");
    assert!(output.contains("1 | alpha"), "{output}");
    let repeat = client.call_tool("read", args);
    let output = assert_tool_ok(&repeat, "repeated nonempty read");
    assert!(output.contains("unchanged @"), "{output}");
    client.close();
}

#[test]
fn initialize_exposes_instructions_and_exact_tool_schemas() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "pub fn demo() {}\n");
    let mut client = McpClient::spawn_default(dir.path());

    let init = client.handshake();
    let result = &init["result"];
    assert_eq!(result["serverInfo"]["name"], "ripseek");
    assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(result["capabilities"]["tools"].is_object(), "{result}");
    let instructions = result["instructions"]
        .as_str()
        .expect("server instructions");
    assert!(
        instructions.contains(SAFE_BUG_REPORTING_RULE),
        "instructions missing exact safe bug reporting rule: {instructions}"
    );
    assert!(instructions.contains("If the user suggests a feature"));
    assert!(instructions.contains("Never create issues automatically"));
    assert!(instructions.contains("only after explicit permission"));

    let listed = client.request("tools/list", json!({}));
    assert!(listed.get("error").is_none(), "{listed}");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 13, "tool count: {tools:?}");

    let expected = [
        ("search", true, false),
        ("read", false, false),
        ("map", true, false),
        ("sym", true, false),
        ("edit", false, true),
        ("impact", true, false),
        ("pack", true, false),
        ("index", false, false),
        ("diff", true, false),
        ("blame", true, false),
        ("memory", false, false),
        ("report", true, false),
        ("undo", false, true),
    ];
    let by_name = tools
        .iter()
        .map(|tool| (tool["name"].as_str().expect("tool name").to_string(), tool))
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(by_name.len(), expected.len());

    for (name, read_only, destructive) in expected {
        let tool = by_name
            .get(name)
            .unwrap_or_else(|| panic!("missing tool {name}: {tools:?}"));
        let description = tool["description"].as_str().expect("tool description");
        assert!(description.len() > 20, "{name} description too short");
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "{name} schema: {schema}");
        let annotations = &tool["annotations"];
        assert_eq!(annotations["openWorldHint"], false, "{name}: {annotations}");
        assert_eq!(
            annotations["readOnlyHint"], read_only,
            "{name}: {annotations}"
        );
        assert_eq!(
            annotations["destructiveHint"], destructive,
            "{name}: {annotations}"
        );
        assert!(annotations["title"].is_string(), "{name}: {annotations}");
    }

    let search_schema = &by_name["search"]["inputSchema"];
    assert_eq!(search_schema["properties"]["pattern"]["type"], "string");
    assert!(search_schema["properties"]["pattern"]
        .get("default")
        .is_none());
    assert!(!search_schema["required"]
        .as_array()
        .is_some_and(|required| required.contains(&json!("pattern"))));
    assert_eq!(search_schema["if"]["required"], json!(["outline"]));
    assert_eq!(search_schema["if"]["properties"]["outline"]["const"], true);
    assert_eq!(search_schema["else"]["required"], json!(["pattern"]));
    assert!(by_name["read"]["inputSchema"]["required"]
        .as_array()
        .expect("required array")
        .contains(&json!("targets")));
    assert!(by_name["edit"]["inputSchema"]["required"]
        .as_array()
        .expect("required array")
        .contains(&json!("operations")));
    assert!(by_name["impact"]["inputSchema"]["required"]
        .as_array()
        .expect("required array")
        .contains(&json!("symbol")));
    assert!(by_name["pack"]["inputSchema"]["required"]
        .as_array()
        .expect("required array")
        .contains(&json!("query")));

    let edit_props = &by_name["edit"]["inputSchema"]["properties"];
    assert!(edit_props.get("dry_run").is_some(), "{edit_props}");
    assert!(edit_props.get("plan").is_some(), "{edit_props}");
    let edit_schema = &by_name["edit"]["inputSchema"];
    let items = &edit_props["operations"]["items"];
    let operation_schema = if items.get("properties").is_some() {
        items
    } else {
        let reference = items["$ref"].as_str().unwrap_or_else(|| {
            panic!("operation items must inline properties or use $ref: {items}")
        });
        let name = reference
            .rsplit('/')
            .next()
            .unwrap_or_else(|| panic!("unexpected operation schema reference: {reference}"));
        edit_schema
            .get("$defs")
            .and_then(|defs| defs.get(name))
            .or_else(|| {
                edit_schema
                    .get("definitions")
                    .and_then(|defs| defs.get(name))
            })
            .unwrap_or_else(|| {
                panic!("operation schema reference {reference} not found in {edit_schema}")
            })
    };
    let operation_props = &operation_schema["properties"];
    for field in ["expected_hash", "expected_span", "expected_symbol"] {
        assert!(operation_props.get(field).is_some(), "{operation_props}");
    }

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn tool_calls_return_output_and_tool_level_errors() {
    let dir = TestDir::new();
    let original = "pub fn helper() -> i32 {\n    let value = 41;\n    value + 1\n}\n\npub fn caller() -> i32 {\n    helper()\n}\n";
    dir.write("src/lib.rs", original);
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let search = client.call_tool(
        "search",
        json!({"pattern": "helper", "fixed_strings": true, "sort": true}),
    );
    let text = assert_tool_ok(&search, "search");
    assert!(text.contains("helper"), "{text}");
    assert!(text.contains("lib.rs"), "{text}");

    let read = client.call_tool("read", json!({"targets": ["src/lib.rs:1-2"], "json": true}));
    let text = assert_tool_ok(&read, "read");
    assert!(text.contains("\"type\":\"line\""), "{text}");
    assert!(text.contains("\"line\":1"), "{text}");

    let map = client.call_tool("map", json!({"path": "src/lib.rs"}));
    let text = assert_tool_ok(&map, "map");
    assert!(text.contains("helper"), "{text}");

    let sym = client.call_tool("sym", json!({"name": "helper", "path": "src/lib.rs"}));
    let text = assert_tool_ok(&sym, "sym");
    assert!(text.contains("pub fn helper"), "{text}");

    let missing_sym = client.call_tool(
        "sym",
        json!({"name": "definitely_missing", "path": "src/lib.rs"}),
    );
    let text = assert_tool_error(&missing_sym, "missing sym");
    assert!(text.contains("no symbol named"), "{text}");

    let escaped_search =
        client.call_tool("search", json!({"pattern": "x", "paths": ["../outside"]}));
    let text = assert_tool_error(&escaped_search, "search escape");
    assert!(text.contains("escapes the workspace root"), "{text}");

    let escaped_read = client.call_tool("read", json!({"targets": ["../outside.rs:1"]}));
    let text = assert_tool_error(&escaped_read, "read escape");
    assert!(text.contains("escapes the workspace root"), "{text}");

    let escaped_edit = client.call_tool(
        "edit",
        json!({"operations": [{"file": "../outside.rs", "search": "a", "replace": "b"}]}),
    );
    let text = assert_tool_error(&escaped_edit, "edit escape");
    assert!(text.contains("escapes the workspace root"), "{text}");

    let noop = client.call_tool("edit", json!({"operations": []}));
    assert_eq!(assert_tool_ok(&noop, "edit noop"), "no files changed");

    let edited = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "./src/lib.rs",
                "search": "let value = 41;",
                "replace": "let value = 42;"
            }],
            "no_hooks": true
        }),
    );
    let text = assert_tool_ok(&edited, "edit");
    assert!(text.contains("--- src/lib.rs"), "{text}");
    assert!(text.contains("+    let value = 42;"), "{text}");
    assert!(text.contains("checkpoint: "), "{text}");
    let edited_contents = fs::read_to_string(dir.path().join("src/lib.rs")).unwrap();
    assert!(edited_contents.contains("let value = 42;"));

    let list = client.call_tool("undo", json!({"list": true}));
    let text = assert_tool_ok(&list, "undo list");
    assert!(text.contains("edit checkpoints (1)"), "{text}");

    let preview = client.call_tool("undo", json!({"dry_run": true}));
    let text = assert_tool_ok(&preview, "undo preview");
    assert!(text.contains("dry-run: would restore"), "{text}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        edited_contents
    );

    fs::write(dir.path().join("src/lib.rs"), "intervening edit\n").unwrap();
    let conflicted = client.call_tool("undo", json!({}));
    let text = assert_tool_error(&conflicted, "undo conflict");
    assert!(text.contains("conflict"), "{text}");
    assert!(text.contains("checkpoint kept"), "{text}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        "intervening edit\n"
    );

    let restored = client.call_tool("undo", json!({"force": true}));
    let text = assert_tool_ok(&restored, "undo force restore");
    assert!(text.contains("restored checkpoint"), "{text}");
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        original
    );

    let added = client.call_tool(
        "memory",
        json!({"action": "add", "glob": "src/**", "fact": "helper returns 42"}),
    );
    assert_tool_ok(&added, "memory add");
    let read_facts = client.call_tool("read", json!({"targets": ["src/lib.rs:1"]}));
    let text = assert_tool_ok(&read_facts, "read facts");
    assert!(text.contains("== facts =="), "{text}");
    assert!(text.contains("helper returns 42"), "{text}");
    let checked = client.call_tool(
        "memory",
        json!({"action": "check", "paths": ["src/lib.rs"], "json": true}),
    );
    let text = assert_tool_ok(&checked, "memory check");
    assert!(text.contains("\"type\":\"fact_match\""), "{text}");

    let report = client.call_tool(
        "report",
        json!({"command": "ripseek search needle", "notes": "demo note", "json": true}),
    );
    let text = assert_tool_ok(&report, "report");
    assert!(text.contains("\"type\":\"report\""), "{text}");

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn protocol_errors_are_separate_from_tool_errors() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "pub fn demo() {}\n");
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let unknown_method = client.request("ripseek/does-not-exist", json!({}));
    let error = unknown_method
        .get("error")
        .unwrap_or_else(|| panic!("unknown method should be a protocol error: {unknown_method}"));
    assert!(error["code"].is_number(), "{error}");
    assert!(error["message"].is_string(), "{error}");
    assert!(unknown_method.get("result").is_none(), "{unknown_method}");

    let unknown_tool = client.call_tool_raw("no_such_tool", json!({}));
    let error = unknown_tool
        .get("error")
        .unwrap_or_else(|| panic!("unknown tool should be a protocol error: {unknown_tool}"));
    assert!(
        error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("tool not found"),
        "{error}"
    );

    let bad_params = client.call_tool_raw("search", json!({}));
    assert!(
        bad_params.get("error").is_none(),
        "missing search pattern should be a tool error: {bad_params}"
    );
    let text = assert_tool_error(&bad_params["result"], "missing pattern");
    assert!(
        text.contains("pattern is required unless outline is true"),
        "{text}"
    );

    let bad_options = client.call_tool_raw(
        "search",
        json!({"pattern": "x", "ignore_case": true, "case_sensitive": true}),
    );
    assert!(bad_options.get("error").is_none(), "{bad_options}");
    let text = assert_tool_error(&bad_options["result"], "conflicting search options");
    assert!(text.contains("cannot both be true"), "{text}");

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn root_argument_confines_tools_to_the_workspace() {
    let dir = TestDir::new();
    dir.write("outside.rs", "pub fn outside_secret() {}\n");
    dir.write("project/src/lib.rs", "pub fn inside_helper() {}\n");
    let mut client = McpClient::spawn(dir.path(), &["--root", "project"]);
    client.handshake();

    let inside = client.call_tool(
        "search",
        json!({"pattern": "inside_helper", "fixed_strings": true, "sort": true}),
    );
    let text = assert_tool_ok(&inside, "search in rooted workspace");
    assert!(text.contains("lib.rs"), "{text}");
    assert!(!text.contains("outside.rs"), "{text}");

    let outside = client.call_tool(
        "search",
        json!({"pattern": "outside_secret", "paths": ["../outside.rs"]}),
    );
    let text = assert_tool_error(&outside, "search outside root");
    assert!(text.contains("escapes the workspace root"), "{text}");

    let map = client.call_tool("map", json!({}));
    let text = assert_tool_ok(&map, "map root");
    assert!(text.contains("inside_helper"), "{text}");

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn index_tool_reports_live_and_cached_loc_without_a_graph_archive() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "fn f() {}\n\n");
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let fallback = client.call_tool(
        "index",
        json!({"loc": true, "loc_cached": true, "json": true}),
    );
    assert_tool_ok(&fallback, "cached LOC without snapshot");
    let initial: Value =
        serde_json::from_str(fallback["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(initial["type"], "loc");
    assert_eq!(
        initial["extensions"]["rs"],
        json!({"files": 1, "code": 1, "blank": 1, "total": 2})
    );
    assert!(fallback["content"][1]["text"]
        .as_str()
        .unwrap()
        .contains("scanning live files"));
    assert!(dir.path().join(".ripseek/loc-v1.json").is_file());

    let refreshed = client.call_tool(
        "index",
        json!({"loc": true, "loc_refresh": true, "json": true}),
    );
    assert_tool_ok(&refreshed, "refresh LOC snapshot");
    assert!(dir.path().join(".ripseek/loc-v1.json").is_file());
    assert!(!dir.path().join(".ripseek/index.bin").exists());

    dir.write("README.md", "# Heading\n");
    let cached = client.call_tool(
        "index",
        json!({"loc": true, "loc_cached": true, "json": true}),
    );
    let text = assert_tool_ok(&cached, "cached LOC");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), initial);
    let live = client.call_tool("index", json!({"loc": true, "json": true}));
    let text = assert_tool_ok(&live, "live LOC");
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["total"]["files"],
        2
    );

    for params in [
        json!({"loc_cached": true}),
        json!({"loc": true, "stats": true}),
        json!({"loc": true, "loc_cached": true, "loc_refresh": true}),
    ] {
        let invalid = client.call_tool("index", params);
        assert_tool_error(&invalid, "incompatible LOC parameters");
    }
    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn index_tools_keep_warm_cache_and_reload_after_rebuilds() {
    let dir = TestDir::new();
    let first_source =
        "pub fn helper() -> i32 {\n    1\n}\n\npub fn caller() -> i32 {\n    helper()\n}\n";
    dir.write("src/lib.rs", first_source);
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let missing = client.call_tool("impact", json!({"symbol": "helper"}));
    let text = assert_tool_error(&missing, "impact before index");
    assert!(text.contains("index not found"), "{text}");
    assert!(text.contains("ripseek index"), "{text}");

    let fallback_pack = client.call_tool("pack", json!({"query": "helper"}));
    let text = assert_tool_ok(&fallback_pack, "pack before index falls back without index");
    assert!(text.contains("helper"), "{text}");

    let built = client.call_tool("index", json!({}));
    let text = assert_tool_ok(&built, "index build");
    assert!(text.contains("index:"), "{text}");

    let impact = client.call_tool("impact", json!({"symbol": "helper", "json": true}));
    let text = assert_tool_ok(&impact, "impact");
    let record: Value = serde_json::from_str(text.trim()).expect("impact JSON");
    assert_eq!(record["type"], "impact");
    assert_eq!(record["target"]["name"], "helper");
    let callers = record["direct_callers"].as_array().expect("direct callers");
    assert!(
        callers.iter().any(|caller| caller["name"] == "caller"),
        "{record}"
    );

    let pack = client.call_tool("pack", json!({"query": "helper", "json": true}));
    let text = assert_tool_ok(&pack, "pack");
    let record: Value = serde_json::from_str(text.trim()).expect("pack JSON");
    assert_eq!(record["type"], "pack");
    assert!(
        !record["snippets"].as_array().expect("snippets").is_empty(),
        "{record}"
    );

    let fresh = client.call_tool("index", json!({"check": true}));
    let text = assert_tool_ok(&fresh, "index check fresh");
    assert!(text.contains("fresh"), "{text}");

    let second_source =
        format!("{first_source}\npub fn caller_two() -> i32 {{\n    helper()\n}}\n");
    dir.write("src/lib.rs", &second_source);
    let stale = client.call_tool("index", json!({"check": true}));
    let text = assert_tool_error(&stale, "index check stale");
    assert!(text.contains("stale"), "{text}");

    let rebuilt = client.call_tool("index", json!({}));
    assert_tool_ok(&rebuilt, "index incremental build");

    let impact = client.call_tool("impact", json!({"symbol": "helper", "json": true}));
    let text = assert_tool_ok(&impact, "impact after rebuild");
    let record: Value = serde_json::from_str(text.trim()).expect("impact JSON");
    let callers = record["direct_callers"].as_array().expect("direct callers");
    assert!(
        callers.iter().any(|caller| caller["name"] == "caller_two"),
        "{record}"
    );

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn warm_impact_reports_generation_revision_and_stale_after_source_edit() {
    let dir = TestDir::new();
    let source =
        "pub fn helper() -> i32 {\n    1\n}\n\npub fn caller() -> i32 {\n    helper()\n}\n";
    dir.write("src/lib.rs", source);
    for args in [
        vec!["init", "--quiet"],
        vec!["add", "--", "src/lib.rs"],
        vec![
            "-c",
            "user.name=Ripseek",
            "-c",
            "user.email=ripseek@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "baseline",
        ],
    ] {
        let output = Command::new("git")
            .current_dir(dir.path())
            .args(&args)
            .output()
            .expect("run git fixture command");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let built = client.call_tool("index", json!({}));
    assert_tool_ok(&built, "index build");
    let first = client.call_tool("impact", json!({"symbol": "helper", "json": true}));
    let text = assert_tool_ok(&first, "warm impact");
    let record: Value = serde_json::from_str(text.trim()).expect("impact JSON");
    assert_eq!(record["freshness"], "fresh", "{record}");
    let generation = record["generation"]
        .as_str()
        .expect("index generation")
        .to_owned();
    assert_eq!(generation.len(), 64);
    let revision = record["source_revision"]
        .as_str()
        .expect("source revision")
        .to_owned();
    assert_eq!(revision.len(), 40);

    // Edit source externally without touching the archive. The warm mapping is
    // still reused, annotated stale with the same generation and HEAD revision.
    dir.write(
        "src/lib.rs",
        format!("{source}\npub fn later() -> i32 {{\n    helper()\n}}\n"),
    );
    let stale = client.call_tool("impact", json!({"symbol": "helper", "json": true}));
    let text = assert_tool_ok(&stale, "warm stale impact");
    let record: Value = serde_json::from_str(text.trim()).expect("stale impact JSON");
    assert_eq!(record["freshness"], "stale", "{record}");
    assert_eq!(record["generation"], generation);
    assert_eq!(record["source_revision"], revision);

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn corrupt_index_is_a_tool_error_until_rebuilt() {
    let dir = TestDir::new();
    dir.write("src/lib.rs", "pub fn helper() -> i32 {\n    1\n}\n");
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let built = client.call_tool("index", json!({}));
    assert_tool_ok(&built, "index build");

    // No impact/pack call has mapped the index yet, so overwriting it works
    // on Windows as well as Unix.
    fs::write(
        dir.path().join(".ripseek/index.bin"),
        b"corrupt index bytes",
    )
    .unwrap();
    let corrupt = client.call_tool("impact", json!({"symbol": "helper"}));
    let text = assert_tool_error(&corrupt, "impact corrupt index");
    assert!(text.contains("ripseek index --rebuild"), "{text}");
    assert!(!text.contains("panicked"), "{text}");

    let rebuilt = client.call_tool("index", json!({"rebuild": true}));
    let text = assert_tool_ok(&rebuilt, "index rebuild");
    assert!(text.contains("index:"), "{text}");
    let impact = client.call_tool("impact", json!({"symbol": "helper", "json": true}));
    let text = assert_tool_ok(&impact, "impact after corrupt recovery");
    assert!(text.contains("\"type\":\"impact\""), "{text}");

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[test]
fn index_backed_tools_reuse_warm_cache_and_map_per_file_cap() {
    let dir = TestDir::new();
    dir.write(
        "src/lib.rs",
        "pub fn helper() -> i32 {\n    let value = 1;\n    value\n}\n\npub fn caller() -> i32 {\n    helper()\n}\n",
    );
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let built = client.call_tool("index", json!({"json": true}));
    let text = assert_tool_ok(&built, "index build");
    assert!(text.contains("\"type\":\"index\""), "{text}");

    let sym = client.call_tool("sym", json!({"name": "helper", "json": true}));
    let text = assert_tool_ok(&sym, "indexed sym");
    let record: Value = serde_json::from_str(text.trim()).expect("sym JSON");
    assert_eq!(record["type"], "symbol");
    assert_eq!(record["name"], "helper");
    assert_eq!(record["start_line"], 1);
    assert_eq!(record["end_line"], 4);
    assert!(
        record["body"]
            .as_str()
            .is_some_and(|body| body.contains("let value = 1;")),
        "{record}"
    );

    let map = client.call_tool("map", json!({"path": ".", "json": true, "max_per_file": 1}));
    let text = assert_tool_ok(&map, "indexed map with cap");
    let record: Value = serde_json::from_str(text.trim()).expect("map JSON");
    assert!(
        record["path"]
            .as_str()
            .unwrap_or_default()
            .replace('\\', "/")
            .ends_with("src/lib.rs"),
        "{record}"
    );
    let symbols = record["symbols"].as_array().expect("map symbols");
    assert_eq!(symbols.len(), 1, "{record}");
    assert_eq!(record["symbols_total"], 2);
    assert_eq!(record["symbols_omitted"], 1);

    let search = client.call_tool(
        "search",
        json!({
            "pattern": "value",
            "fixed_strings": true,
            "shape": true,
            "sort": true,
            "json": true
        }),
    );
    let text = assert_tool_ok(&search, "indexed shape search");
    let records: Vec<Value> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("search JSON line"))
        .collect();
    assert!(
        records.iter().any(|record| {
            record["type"] == "match"
                && record["symbol"]["kind"] == "function"
                && record["symbol"]["name"] == "helper"
        }),
        "{records:?}"
    );

    let edited = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "src/lib.rs",
                "search": "let value = 1;",
                "replace": "let value = 2;"
            }],
            "no_hooks": true
        }),
    );
    let text = assert_tool_ok(&edited, "indexed edit");
    assert!(text.contains("+    let value = 2;"), "{text}");
    assert!(
        text.contains(
            "warning: src/lib.rs: edit modifies public API symbol 'helper' with 1 caller(s)"
        ),
        "{text}"
    );
    assert!(text.contains("checkpoint: "), "{text}");
    assert!(fs::read_to_string(dir.path().join("src/lib.rs"))
        .unwrap()
        .contains("let value = 2;"));

    let stderr = client.close();
    assert!(stderr.is_empty(), "MCP server wrote stderr: {stderr}");
}

#[path = "common/builtin_grammars.rs"]
mod builtin_grammars;

#[test]
fn new_grammars_are_available_through_mcp_before_and_after_indexing() {
    for &(path, _, source, name, _, _) in builtin_grammars::FIXTURES {
        let dir = TestDir::new();
        dir.write(path, source);
        let mut client = McpClient::spawn_default(dir.path());
        client.handshake();
        for (tool, args) in [
            ("map", json!({"path": path})),
            ("sym", json!({"name": name, "path": path})),
            (
                "search",
                json!({"pattern": "helper", "paths": [path], "shape": true}),
            ),
            ("pack", json!({"query": name})),
        ] {
            let disk = assert_tool_ok(&client.call_tool(tool, args.clone()), path);
            assert!(disk.contains(name), "{path} {tool}: {disk}");
        }
        assert_tool_ok(&client.call_tool("index", json!({})), path);
        for (tool, args) in [
            ("map", json!({"path": path})),
            ("sym", json!({"name": name, "path": path})),
            (
                "search",
                json!({"pattern": "helper", "paths": [path], "shape": true}),
            ),
            ("impact", json!({"symbol": "helper"})),
            ("pack", json!({"query": name})),
        ] {
            let indexed = assert_tool_ok(&client.call_tool(tool, args), path);
            assert!(indexed.contains(name), "{path} {tool}: {indexed}");
        }
        let edit = client.call_tool(
            "edit",
            json!({"operations": [{
                "file": path, "search": source, "replace": format!("{source}\n)\n"),
            }]}),
        );
        assert!(
            assert_tool_ok(&edit, path)
                .to_lowercase()
                .contains("syntax"),
            "{path}: {edit}"
        );
        client.close();
    }
}

fn recovery(result: &Value) -> &Value {
    &result["_meta"]["ripseek/recovery"]
}

#[test]
fn search_outline_accepts_omitted_pattern_and_keeps_pattern_validation() {
    let dir = TestDir::new();
    dir.write(
        "src/demo.rs",
        "pub fn demo() {\n    let value = 1;\n}\nstruct Config {}\n",
    );
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let omitted = client.call_tool("search", json!({"outline": true}));
    let outline = assert_tool_ok(&omitted, "outline without pattern");
    assert!(outline.contains("pub fn demo()"), "{outline}");
    assert!(outline.contains("struct Config"), "{outline}");
    assert!(!outline.contains("let value"), "{outline}");

    let empty = client.call_tool("search", json!({"outline": true, "pattern": ""}));
    assert_eq!(
        assert_tool_ok(&empty, "outline with empty pattern"),
        outline
    );

    let filtered = client.call_tool("search", json!({"outline": true, "pattern": "demo"}));
    let filtered = assert_tool_ok(&filtered, "outline with a filter");
    assert!(filtered.contains("pub fn demo()"), "{filtered}");
    assert!(!filtered.contains("struct Config"), "{filtered}");

    let empty = client.call_tool("search", json!({"pattern": ""}));
    let error = assert_tool_error(&empty, "empty ordinary search pattern");
    assert!(error.contains("pattern must not be empty"), "{error}");
    assert_eq!(recovery(&empty)["category"], "invalid_argument");
    assert_eq!(recovery(&empty)["parameter"], "pattern");

    for pattern in [json!(null), json!(42)] {
        let invalid = client.call_tool("search", json!({"outline": true, "pattern": pattern}));
        let error = assert_tool_error(&invalid, "wrong outline pattern type");
        assert!(error.contains("expected a string"), "{error}");
        assert_eq!(recovery(&invalid)["category"], "invalid_argument");
        assert_eq!(recovery(&invalid)["parameter"], "pattern");
        assert_eq!(
            recovery(&invalid)["suggestions"],
            json!(["Supply a JSON value of type `string` for `pattern`."])
        );
    }
    assert!(client.close().is_empty());
}

#[test]
fn search_explains_zero_results_only_when_requested() {
    let dir = TestDir::new();
    dir.write("src/demo.rs", "pub fn demo() {}\n");
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let legacy = client.call_tool("search", json!({"pattern": "absent", "paths": ["src"]}));
    assert!(assert_tool_ok(&legacy, "legacy no-match search").is_empty());
    assert!(legacy.get("structuredContent").is_none());

    let miss = client.call_tool(
        "search",
        json!({
            "pattern": "absent",
            "paths": ["./src"],
            "mode": "file_names",
            "globs": ["*.rs"],
            "fixed_strings": true,
            "explain_no_match": true
        }),
    );
    assert_tool_ok(&miss, "opt-in no-match search");
    let record = &miss["structuredContent"];
    assert_eq!(record["type"], "search_no_match");
    assert_eq!(record["results"], 0);
    assert_eq!(record["scope"]["paths"], json!(["src"]));
    assert!(std::path::Path::new(record["scope"]["base"].as_str().unwrap()).is_absolute());
    assert_eq!(record["mode"], "file_names");
    assert_eq!(record["pattern_mode"], "literal");
    assert_eq!(record["filters"]["globs"], json!(["*.rs"]));

    for (args, category) in [
        (
            json!({"pattern": "[", "explain_no_match": true}),
            "invalid_pattern",
        ),
        (
            json!({"pattern": "absent", "paths": ["missing"], "explain_no_match": true}),
            "invalid_path",
        ),
        (
            json!({"pattern": "absent", "paths": ["../outside"], "explain_no_match": true}),
            "invalid_path",
        ),
    ] {
        let error = client.call_tool("search", args);
        assert_tool_error(&error, category);
        assert_eq!(recovery(&error)["category"], category);
        assert!(error.get("structuredContent").is_none());
    }
    assert!(client.close().is_empty());
}

#[cfg(unix)]
#[test]
fn search_explanation_distinguishes_traversal_failure() {
    let dir = TestDir::new();
    std::os::unix::fs::symlink(".", dir.path().join("loop")).unwrap();
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();
    let error = client.call_tool(
        "search",
        json!({
            "pattern": "absent", "follow": true, "explain_no_match": true
        }),
    );
    assert_tool_error(&error, "failed traversal");
    assert_eq!(recovery(&error)["category"], "search_execution");
    assert!(error.get("structuredContent").is_none());
    assert!(client.close().is_empty());
}

#[test]
fn mcp_recovery_identifies_schema_index_and_symbol_failures() {
    let dir = TestDir::new();
    dir.write("src/demo.rs", "pub fn helper() {}\n");
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let typo = client.call_tool_raw("serch", json!({}));
    assert_eq!(typo["error"]["code"], -32602);
    let metadata = &typo["error"]["data"]["ripseek/recovery"];
    assert_eq!(metadata["category"], "unknown_tool");
    assert_eq!(metadata["suggestions"], json!(["Use tool `search`."]));

    let missing = client.call_tool("search", json!({}));
    assert_tool_error(&missing, "missing pattern");
    assert_eq!(recovery(&missing)["category"], "missing_argument");
    assert_eq!(recovery(&missing)["parameter"], "pattern");

    let invalid = client.call_tool("search", json!({"pattern": 42}));
    assert_tool_error(&invalid, "wrong pattern type");
    assert_eq!(recovery(&invalid)["parameter"], "pattern");
    assert!(recovery(&invalid)["suggestions"][0]
        .as_str()
        .unwrap()
        .contains("string"));

    let missing_index = client.call_tool("impact", json!({"symbol": "helper"}));
    assert_tool_error(&missing_index, "missing index");
    assert_eq!(recovery(&missing_index)["category"], "index_missing");
    assert_eq!(
        recovery(&missing_index)["next_call"],
        json!({"name": "index", "arguments": {}})
    );

    let built = client.call_tool("index", json!({}));
    assert_tool_ok(&built, "index build");
    let impact = client.call_tool("impact", json!({"symbol": "helpr"}));
    assert!(assert_tool_error(&impact, "unknown symbol").contains("Did you mean"));
    assert_eq!(recovery(&impact)["parameter"], "symbol");
    assert_eq!(recovery(&impact)["category"], "symbol_not_found");
    assert_eq!(
        recovery(&impact)["suggestions"],
        json!(["Set symbol to `helper`."])
    );

    let sym = client.call_tool("sym", json!({"name": "helpr", "json": true}));
    let text = assert_tool_ok(&sym, "existing sym hints");
    assert_eq!(
        serde_json::from_str::<Value>(text.trim()).unwrap()["type"],
        "symbol_not_found"
    );
    assert_eq!(recovery(&sym)["parameter"], "name");

    dir.write("src/extra.rs", "pub fn extra() {}\n");
    let stale = client.call_tool("index", json!({"check": true, "json": true}));
    assert_tool_error(&stale, "stale index");
    assert_eq!(recovery(&stale)["category"], "index_stale");
    assert_eq!(
        recovery(&stale)["next_call"],
        json!({"name": "index", "arguments": {}})
    );
    assert!(client.close().is_empty());
}

#[test]
fn edit_preconditions_plans_and_typed_conflicts_are_structured() {
    let dir = TestDir::new();
    let original = "pub fn demo() {\n    let value = 1;\n}\n";
    dir.write("src/lib.rs", original);
    let latest = ripseek::hash::hash_bytes(original.as_bytes());
    let mut client = McpClient::spawn_default(dir.path());
    client.handshake();

    let stale_hash = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "src/lib.rs",
                "search": "let value = 1;",
                "replace": "let value = 2;",
                "expected_hash": "0".repeat(64)
            }],
            "no_hooks": true
        }),
    );
    assert_tool_error(&stale_hash, "edit revision mismatch");
    let structured = &stale_hash["structuredContent"];
    assert_eq!(structured["type"], "edit_conflict", "{structured}");
    let conflict = &structured["conflicts"][0];
    assert_eq!(conflict["type"], "edit_conflict", "{conflict}");
    assert_eq!(conflict["kind"], "revision_mismatch", "{conflict}");
    assert_eq!(conflict["edit"], 1);
    assert_eq!(conflict["file"], "src/lib.rs");
    assert_eq!(conflict["latest_revision"], latest.as_str());
    assert_eq!(conflict["expected_revision"], "0".repeat(64));
    assert_eq!(conflict["affected_range"]["start_line"], 2);
    assert_eq!(conflict["affected_range"]["end_line"], 2);
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        original
    );

    let wrong_span = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "src/lib.rs",
                "search": "let value = 1;",
                "replace": "let value = 2;",
                "expected_span": [0, 3]
            }],
            "no_hooks": true
        }),
    );
    assert_tool_error(&wrong_span, "edit span mismatch");
    let conflict = &wrong_span["structuredContent"]["conflicts"][0];
    assert_eq!(conflict["kind"], "span_mismatch", "{conflict}");
    assert_eq!(conflict["expected_range"]["start_byte"], 0);
    assert_eq!(conflict["expected_range"]["end_byte"], 3);
    assert_eq!(conflict["affected_range"]["start_line"], 2);

    let wrong_symbol = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "src/lib.rs",
                "search": "let value = 1;",
                "replace": "let value = 2;",
                "expected_symbol": "other"
            }],
            "no_hooks": true
        }),
    );
    assert_tool_error(&wrong_symbol, "edit symbol mismatch");
    let conflict = &wrong_symbol["structuredContent"]["conflicts"][0];
    assert_eq!(conflict["kind"], "symbol_mismatch", "{conflict}");
    assert_eq!(conflict["expected_symbol"], "other");
    assert_eq!(conflict["actual_symbol"], "demo");
    assert_eq!(conflict["affected_range"]["start_line"], 2);

    let dry = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "src/lib.rs",
                "search": "let value = 1;",
                "replace": "let value = 2;",
                "expected_hash": &latest[..12],
                "expected_symbol": "demo"
            }],
            "dry_run": true,
            "no_hooks": true
        }),
    );
    let dry_text = assert_tool_ok(&dry, "edit dry-run");
    assert!(dry_text.contains("--- src/lib.rs"), "{dry_text}");
    assert!(dry_text.contains("+    let value = 2;"), "{dry_text}");
    let token = dry_text
        .lines()
        .find_map(|line| line.strip_prefix("plan: "))
        .map(str::trim)
        .filter(|line| line.starts_with("rsp1."))
        .unwrap_or_else(|| panic!("missing plan token in {dry_text}"))
        .to_string();
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        original
    );
    assert!(!dir.path().join(".ripseek/undo").exists());

    let commit = client.call_tool(
        "edit",
        json!({"operations": [], "plan": token, "no_hooks": true}),
    );
    let commit_text = assert_tool_ok(&commit, "edit plan commit");
    assert!(commit_text.contains("--- src/lib.rs"), "{commit_text}");
    assert!(commit_text.contains("+    let value = 2;"), "{commit_text}");
    assert!(commit_text.contains("checkpoint: "), "{commit_text}");
    let updated = "pub fn demo() {\n    let value = 2;\n}\n";
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        updated
    );

    let next_dry = client.call_tool(
        "edit",
        json!({
            "operations": [{
                "file": "src/lib.rs",
                "search": "let value = 2;",
                "replace": "let value = 3;"
            }],
            "dry_run": true,
            "no_hooks": true
        }),
    );
    let next_dry_text = assert_tool_ok(&next_dry, "edit next dry-run");
    let stale_token = next_dry_text
        .lines()
        .find_map(|line| line.strip_prefix("plan: "))
        .map(str::trim)
        .filter(|line| line.starts_with("rsp1."))
        .unwrap_or_else(|| panic!("missing plan token in {next_dry_text}"))
        .to_string();
    let external = "pub fn demo() {\n    let value = 20;\n}\n";
    dir.write("src/lib.rs", external);
    let stale_plan = client.call_tool(
        "edit",
        json!({"operations": [], "plan": stale_token, "no_hooks": true}),
    );
    assert_tool_error(&stale_plan, "stale plan commit");
    let structured = &stale_plan["structuredContent"];
    let conflict = &structured["conflicts"][0];
    assert_eq!(conflict["kind"], "stale_plan", "{conflict}");
    assert_eq!(conflict["cause"], "revision", "{conflict}");
    assert_eq!(conflict["plan"], true);
    assert_eq!(
        conflict["latest_revision"],
        ripseek::hash::hash_bytes(external.as_bytes())
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("src/lib.rs")).unwrap(),
        external
    );

    assert!(client.close().is_empty());
}
