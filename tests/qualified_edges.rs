mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::Value;

fn run(dir: &TestDir, args: &[&str]) -> Value {
    let out = ripseek(dir.path(), args);
    assert!(out.status.success(), "{args:?}: {}", stderr(&out));
    json_lines(&out).remove(0)
}

fn impact(dir: &TestDir, name: &str) -> Value {
    run(dir, &["impact", name, "--json"])
}

fn single_edge(report: &Value) -> &Value {
    let nodes = report["callees"].as_array().unwrap();
    assert_eq!(nodes.len(), 1, "{report}");
    &nodes[0]["evidence"]
}

#[test]
fn alias_selects_only_the_imported_definition_and_survives_reindexing() {
    let dir = TestDir::new();
    let source="mod config;\nmod database;\nuse crate::config::load as load_config;\npub fn bootstrap() -> usize { /* λ */ load_config() }\n";
    dir.write("src/lib.rs", source);
    dir.write("src/database.rs", "pub fn load() -> usize { 99 }\n");
    dir.write("src/config.rs", "pub fn load() -> usize { 42 }\n");
    run(&dir, &["index", "--json"]);
    let report = impact(&dir, "bootstrap");
    let edge = single_edge(&report);
    assert_eq!(edge["source"], "crate::bootstrap");
    assert_eq!(edge["target"], "crate::config::load");
    assert_eq!(edge["kind"], "call");
    assert_eq!(edge["resolution"], "alias");
    assert_eq!(edge["heuristic"], false);
    assert_eq!(edge["line"], 4);
    assert_eq!(edge["path"], "src/lib.rs");
    let start = edge["start_byte"].as_u64().unwrap() as usize;
    let end = edge["end_byte"].as_u64().unwrap() as usize;
    assert_eq!(&source[start..end], "load_config");
    assert_eq!(
        impact(&dir, "crate::config::load")["direct_callers"][0]["evidence"],
        *edge
    );
    assert_eq!(
        impact(&dir, "crate::database::load")["direct_callers"],
        serde_json::json!([])
    );
    let text = stdout(&ripseek(dir.path(), &["impact", "bootstrap"]));
    assert!(
        text.contains("resolved") && text.contains("load_config"),
        "{text}"
    );
    let pack = run(
        &dir,
        &[
            "pack",
            "--query",
            "bootstrap",
            "--max-tokens",
            "4000",
            "--json",
        ],
    );
    assert!(
        pack["snippets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["evidence"] == *edge),
        "{pack}"
    );
    // Shift every dense ID while reusing the original source stubs.
    dir.write("src/aaa.rs", "fn load() {}\n");
    run(&dir, &["index", "--json"]);
    assert_eq!(single_edge(&impact(&dir, "bootstrap")), edge);
    dir.write("src/config.rs", "pub fn renamed() -> usize { 42 }\n");
    run(&dir, &["index", "--json"]);
    assert_eq!(impact(&dir, "bootstrap")["callees"], serde_json::json!([]));
}

#[test]
fn compressed_keys_preserve_multiline_utf8_sites_across_reuse() {
    let dir = TestDir::new();
    let source="mod données {\r\n pub fn lire() {}\r\n pub fn start() { crate::données::\r\n   lire(); }\r\n}\r\n";
    dir.write("src/lib.rs", source);
    run(&dir, &["index", "--json"]);
    let first = impact(&dir, "crate::données::start");
    let edge = single_edge(&first);
    assert_eq!(edge["line"], 3);
    assert_eq!(edge["end_line"], 4);
    assert_eq!(edge["target"], "crate::données::lire");
    let start = edge["start_byte"].as_u64().unwrap() as usize;
    let end = edge["end_byte"].as_u64().unwrap() as usize;
    assert_eq!(&source[start..end], "crate::données::\r\n   lire");
    dir.write("src/aaa.rs", "fn lire() {}\n");
    run(&dir, &["index", "--json"]);
    assert_eq!(single_edge(&impact(&dir, "crate::données::start")), edge);
}

#[test]
fn nested_paths_import_groups_and_block_aliases_are_lexically_scoped() {
    let dir = TestDir::new();
    dir.write(
        "src/lib.rs",
        r#"
mod left { pub fn load() {} }
mod right { pub fn load() {} }
use crate::left::{self as cfg, load as pick};
fn outer() { pick(); }
fn upstream() { outer(); }
fn inner() { use crate::right::load as pick; pick(); }
fn via_module() { cfg::load(); }
fn exact() { crate::right::load(); }
fn absent() { crate::missing::load(); }
fn parameter(pick: fn()) { pick(); }
fn variable() { let pick = || {}; pick(); }
fn callback() { let _callback = pick; }
mod child {
    use super::right::load;
    fn nested() { load(); }
    fn relative() { super::left::load(); }
}
"#,
    );
    run(&dir, &["index", "--json"]);
    for (caller, module, resolution) in [
        ("outer", "left", "alias"),
        ("inner", "right", "alias"),
        ("via_module", "left", "alias"),
        ("exact", "right", "path"),
        ("nested", "right", "import"),
        ("relative", "left", "path"),
    ] {
        let report = impact(&dir, caller);
        let edge = single_edge(&report);
        assert_eq!(edge["target"], format!("crate::{module}::load"), "{caller}");
        assert_eq!(edge["resolution"], resolution, "{caller}");
        assert_eq!(edge["heuristic"], false);
    }
    for caller in ["absent", "parameter", "variable"] {
        assert_eq!(
            impact(&dir, caller)["callees"],
            serde_json::json!([]),
            "{caller}"
        );
    }
    let callback = impact(&dir, "callback");
    assert_eq!(single_edge(&callback)["kind"], "identifier");
    let report = impact(&dir, "upstream");
    let hop = &report["transitive_callees"][0]["evidence"];
    assert_eq!(hop["source"], "crate::outer");
    assert_eq!(hop["target"], "crate::left::load");
    let callers = impact(&dir, "crate::left::load");
    let hop = &callers["transitive_callers"][0]["evidence"];
    assert_eq!(hop["source"], "crate::upstream");
    assert_eq!(hop["target"], "crate::outer");
}

#[test]
fn module_files_and_lexical_owners_do_not_cross_package_boundaries() {
    let dir = TestDir::new();
    for package in ["one", "two"] {
        dir.write(&format!("{package}/src/io/mod.rs"), "pub fn read() {}\n");
    }
    dir.write(
        "one/src/lib.rs",
        r#"
mod io;
fn entry() { io::read(); }
fn read() {}
fn nested() { read(); fn read() {} }
struct Worker;
impl Worker { fn start() { Self::next(); } fn next() {} }
"#,
    );
    run(&dir, &["index", "--json"]);
    let report = impact(&dir, "entry");
    assert_eq!(single_edge(&report)["target"], "crate::io::read");
    assert_eq!(report["callees"][0]["path"], "one/src/io/mod.rs");
    assert_eq!(
        single_edge(&impact(&dir, "nested"))["target"],
        "crate::nested::read"
    );
    assert_eq!(
        single_edge(&impact(&dir, "crate::Worker::start"))["target"],
        "crate::Worker::next"
    );
    assert_eq!(impact(&dir, "crate::Worker")["target"]["kind"], "struct");
}

#[test]
fn nested_package_tests_resolve_within_their_package_and_disambiguate_with_file() {
    let dir = TestDir::new();
    for package in ["one", "two"] {
        dir.write(
            &format!("crates/{package}/Cargo.toml"),
            format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\n"),
        );
        dir.write(
            &format!("crates/{package}/src/lib.rs"),
            "pub fn entry() {}\nfn helper() { entry(); }\n",
        );
    }
    dir.write(
        "crates/one/tests/smoke.rs",
        "use crate::entry;\n\n#[test]\nfn smoke() {\n    entry();\n}\n",
    );
    dir.write(
        "crates/two/tests/smoke.rs",
        "#[test]\nfn smoke() {\n    entry();\n}\n",
    );
    run(&dir, &["index", "--json"]);

    let one = run(
        &dir,
        &[
            "impact",
            "entry",
            "--file",
            "crates/one/src/lib.rs",
            "--json",
        ],
    );
    assert_eq!(one["target"]["path"], "crates/one/src/lib.rs");
    let callers = one["direct_callers"].as_array().unwrap();
    assert!(callers
        .iter()
        .any(|node| node["path"] == "crates/one/src/lib.rs" && node["name"] == "helper"));
    assert!(callers
        .iter()
        .any(|node| node["path"] == "crates/one/tests/smoke.rs" && node["name"] == "smoke"));
    assert!(callers
        .iter()
        .all(|node| !node["path"].as_str().unwrap().starts_with("crates/two/")));
    let tests = one["linked_tests"].as_array().unwrap();
    assert_eq!(tests.len(), 1, "{one}");
    assert_eq!(tests[0]["path"], "crates/one/tests/smoke.rs");
    assert_eq!(tests[0]["package"], "crates/one");
    assert_eq!(tests[0]["package_name"], "one");
    assert_eq!(tests[0]["framework"], "cargo");
    assert_eq!(tests[0]["symbols"][0]["name"], "smoke");
    assert_eq!(tests[0]["symbols"][0]["heuristic"], false);
    assert_eq!(tests[0]["symbols"][0]["evidence"]["resolution"], "import");

    let two = run(
        &dir,
        &[
            "impact",
            "entry",
            "--file",
            "crates/two/src/lib.rs",
            "--json",
        ],
    );
    assert_eq!(two["target"]["path"], "crates/two/src/lib.rs");
    let callers = two["direct_callers"].as_array().unwrap();
    assert!(callers
        .iter()
        .any(|node| node["path"] == "crates/two/tests/smoke.rs" && node["name"] == "smoke"));
    assert!(callers
        .iter()
        .all(|node| !node["path"].as_str().unwrap().starts_with("crates/one/")));
    let tests = two["linked_tests"].as_array().unwrap();
    assert_eq!(tests.len(), 1, "{two}");
    assert_eq!(tests[0]["path"], "crates/two/tests/smoke.rs");
    assert_eq!(tests[0]["package"], "crates/two");
    assert_eq!(tests[0]["framework"], "cargo");
    assert_eq!(tests[0]["symbols"][0]["name"], "smoke");
    assert_eq!(tests[0]["symbols"][0]["heuristic"], true);
    assert_eq!(tests[0]["symbols"][0]["evidence"]["resolution"], "name");
}

#[test]
fn receiver_and_unqualified_fallbacks_are_distinct_from_known_owners() {
    let dir = TestDir::new();
    dir.write(
        "src/lib.rs",
        r#"
struct Alpha;
struct Beta;
impl Alpha {
    fn load(&self) {}
    fn run(&self) { self.load(); }
}
impl Beta { fn load(&self) {} }
fn dynamic(item: &Alpha) { item.load(); }
fn unknown() { let item = external(); item.load(); }
fn guess() { legacy(); }
"#,
    );
    dir.write("src/other.rs", "fn legacy() {}\n");
    run(&dir, &["index", "--json"]);
    let own = impact(&dir, "crate::Alpha::run");
    assert_eq!(single_edge(&own)["target"], "crate::Alpha::load");
    assert_eq!(single_edge(&own)["kind"], "method");
    let dynamic = impact(&dir, "dynamic");
    assert_eq!(single_edge(&dynamic)["target"], "crate::Alpha::load");
    assert_eq!(single_edge(&dynamic)["resolution"], "receiver");
    assert_eq!(single_edge(&dynamic)["heuristic"], true);
    assert_eq!(impact(&dir, "unknown")["callees"], serde_json::json!([]));
    let guess = impact(&dir, "guess");
    assert_eq!(single_edge(&guess)["resolution"], "name");
    assert_eq!(single_edge(&guess)["heuristic"], true);
}
