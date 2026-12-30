mod common;

use common::{json_lines, ripseek, stderr, stdout, TestDir};
use serde_json::Value;
use std::process::Command;

fn git(dir: &TestDir, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir.path())
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_baseline(dir: &TestDir) {
    git(dir, &["init", "--quiet"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(dir, &["config", "user.name", "Ripseek Tests"]);
    git(dir, &["config", "user.email", "ripseek@example.invalid"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "--quiet", "-m", "baseline"]);
}

fn build_index(dir: &TestDir) {
    let output = ripseek(dir.path(), &["index", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
}

fn single_json(output: &std::process::Output, context: &str) -> Value {
    let records = json_lines(output);
    assert_eq!(records.len(), 1, "{context}: {records:?}");
    records[0].clone()
}

#[test]
fn multi_package_plan_shows_package_framework_command_and_evidence() {
    let dir = TestDir::new();
    for package in ["alpha", "beta"] {
        dir.write(
            &format!("crates/{package}/Cargo.toml"),
            format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        );
        dir.write(
            &format!("crates/{package}/src/lib.rs"),
            "pub fn entry() -> i32 {\n    1\n}\n",
        );
    }
    dir.write(
        "crates/alpha/tests/smoke.rs",
        "use crate::entry;\n\n#[test]\nfn smoke() {\n    let _ = entry();\n}\n",
    );
    dir.write(
        "crates/beta/tests/smoke.rs",
        "#[test]\nfn smoke() {\n    let _ = entry();\n}\n",
    );
    init_baseline(&dir);
    for package in ["alpha", "beta"] {
        dir.write(
            &format!("crates/{package}/src/lib.rs"),
            "pub fn entry() -> i32 {\n    let value = 1;\n    value\n}\n",
        );
    }
    build_index(&dir);

    let plan_output = ripseek(dir.path(), &["test", "--dry-run", "--json"]);
    assert!(plan_output.status.success(), "{}", stderr(&plan_output));
    assert!(stderr(&plan_output).is_empty(), "{}", stderr(&plan_output));
    let plan = single_json(&plan_output, "dry-run plan");
    assert_eq!(plan["type"], "test");
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["exit_code"], 0);
    let targets = plan["targets"].as_array().expect("targets array");
    assert_eq!(targets.len(), 2, "{plan}");

    let alpha = targets
        .iter()
        .find(|target| target["package"] == "crates/alpha")
        .expect("alpha package target");
    assert_eq!(alpha["path"], "crates/alpha/tests/smoke.rs");
    assert_eq!(alpha["package_name"], "alpha");
    assert_eq!(alpha["framework"], "cargo");
    assert_eq!(
        alpha["command"],
        serde_json::json!([
            "cargo",
            "test",
            "--manifest-path",
            "crates/alpha/Cargo.toml",
            "--test",
            "smoke"
        ])
    );
    assert_eq!(alpha["symbols"], serde_json::json!(["smoke"]));
    assert_eq!(alpha["direct"], true);
    assert_eq!(alpha["heuristic"], false);
    assert_eq!(alpha["evidence"]["heuristic"], false);
    assert_eq!(alpha["evidence"]["resolution"], "import");
    assert_eq!(alpha["evidence"]["path"], "crates/alpha/tests/smoke.rs");

    let beta = targets
        .iter()
        .find(|target| target["package"] == "crates/beta")
        .expect("beta package target");
    assert_eq!(beta["path"], "crates/beta/tests/smoke.rs");
    assert_eq!(beta["package_name"], "beta");
    assert_eq!(beta["framework"], "cargo");
    assert_eq!(
        beta["command"],
        serde_json::json!([
            "cargo",
            "test",
            "--manifest-path",
            "crates/beta/Cargo.toml",
            "--test",
            "smoke"
        ])
    );
    assert_eq!(beta["symbols"], serde_json::json!(["smoke"]));
    assert_eq!(beta["direct"], true);
    assert_eq!(beta["heuristic"], true);
    assert_eq!(beta["evidence"]["heuristic"], true);
    assert_eq!(beta["evidence"]["resolution"], "name");
    assert_eq!(beta["evidence"]["path"], "crates/beta/tests/smoke.rs");

    let human = ripseek(dir.path(), &["test", "--dry-run"]);
    assert!(human.status.success(), "{}", stderr(&human));
    let human = stdout(&human);
    assert!(
        human.contains("test: selected 2 linked target(s)"),
        "{human}"
    );
    assert!(
        human.contains(
            "crates/alpha/tests/smoke.rs [package crates/alpha (alpha), framework cargo]"
        ),
        "{human}"
    );
    assert!(
        human.contains("cargo test --manifest-path crates/alpha/Cargo.toml --test smoke"),
        "{human}"
    );
    assert!(
        human.contains("crates/beta/tests/smoke.rs [package crates/beta (beta), framework cargo]"),
        "{human}"
    );
    assert!(
        human.contains("cargo test --manifest-path crates/beta/Cargo.toml --test smoke"),
        "{human}"
    );
    assert!(human.contains("selection: direct, resolved"), "{human}");
    assert!(human.contains("selection: direct, heuristic"), "{human}");
    assert!(human.contains("evidence: "), "{human}");

    let changed_output = ripseek(dir.path(), &["impact", "--changed", "--json"]);
    assert!(
        changed_output.status.success(),
        "{}",
        stderr(&changed_output)
    );
    let changed = single_json(&changed_output, "changed impact");
    assert_eq!(changed["type"], "impact_changed");
    let linked = changed["linked_tests"].as_array().expect("linked_tests");
    assert_eq!(linked.len(), 2, "{changed}");
    let alpha_test = linked
        .iter()
        .find(|test| test["package"] == "crates/alpha")
        .expect("alpha linked test");
    assert_eq!(alpha_test["framework"], "cargo");
    assert_eq!(alpha_test["package_name"], "alpha");
    assert_eq!(alpha_test["symbols"][0]["name"], "smoke");
    assert_eq!(alpha_test["symbols"][0]["direct"], true);
    assert_eq!(alpha_test["symbols"][0]["heuristic"], false);
    assert_eq!(alpha_test["symbols"][0]["evidence"]["resolution"], "import");
    let beta_test = linked
        .iter()
        .find(|test| test["package"] == "crates/beta")
        .expect("beta linked test");
    assert_eq!(beta_test["framework"], "cargo");
    assert_eq!(beta_test["package_name"], "beta");
    assert_eq!(beta_test["symbols"][0]["name"], "smoke");
    assert_eq!(beta_test["symbols"][0]["direct"], true);
    assert_eq!(beta_test["symbols"][0]["heuristic"], true);
    assert_eq!(beta_test["symbols"][0]["evidence"]["resolution"], "name");

    let changed_human = ripseek(dir.path(), &["impact", "--changed"]);
    assert!(changed_human.status.success(), "{}", stderr(&changed_human));
    let changed_human = stdout(&changed_human);
    assert!(
        changed_human.contains("linked test files (2):"),
        "{changed_human}"
    );
    assert!(
        changed_human.contains(
            "crates/alpha/tests/smoke.rs [package crates/alpha (alpha), framework cargo]"
        ),
        "{changed_human}"
    );
    assert!(
        changed_human
            .contains("crates/beta/tests/smoke.rs [package crates/beta (beta), framework cargo]"),
        "{changed_human}"
    );
    assert!(
        changed_human.contains("direct heuristic"),
        "{changed_human}"
    );
    assert!(changed_human.contains("evidence: "), "{changed_human}");
}

#[test]
fn framework_adapters_plan_vitest_and_pytest_commands_from_changed_files() {
    let dir = TestDir::new();
    dir.write(
        "packages/web/package.json",
        r#"{"name":"web","devDependencies":{"vitest":"^1"}}"#,
    );
    dir.write(
        "packages/web/src/app.ts",
        "export function renderApp() {\n    return 1;\n}\n",
    );
    dir.write(
        "packages/web/src/app.test.ts",
        "import { renderApp } from \"./app\";\n\nexport function testRenders() {\n    renderApp();\n}\n",
    );
    dir.write(
        "packages/py/pyproject.toml",
        "[project]\nname = \"py-service\"\nversion = \"0.1.0\"\n",
    );
    dir.write("packages/py/app.py", "def add_value():\n    return 1\n");
    dir.write(
        "packages/py/tests/test_app.py",
        "from app import add_value\n\ndef test_app():\n    assert add_value() == 1\n",
    );
    init_baseline(&dir);
    dir.write(
        "packages/web/src/app.ts",
        "export function renderApp() {\n    return 2;\n}\n",
    );
    dir.write("packages/py/app.py", "def add_value():\n    return 2\n");
    build_index(&dir);

    let plan_output = ripseek(dir.path(), &["test", "--dry-run", "--json"]);
    assert!(plan_output.status.success(), "{}", stderr(&plan_output));
    let plan = single_json(&plan_output, "polyglot plan");
    let targets = plan["targets"].as_array().expect("targets array");
    assert_eq!(targets.len(), 2, "{plan}");

    let web = targets
        .iter()
        .find(|target| target["package"] == "packages/web")
        .expect("web package target");
    assert_eq!(web["path"], "packages/web/src/app.test.ts");
    assert_eq!(web["package_name"], "web");
    assert_eq!(web["framework"], "vitest");
    assert_eq!(
        web["command"],
        serde_json::json!(["npx", "vitest", "run", "packages/web/src/app.test.ts"])
    );
    assert!(web["evidence"].is_object(), "{web}");

    let python = targets
        .iter()
        .find(|target| target["package"] == "packages/py")
        .expect("python package target");
    assert_eq!(python["path"], "packages/py/tests/test_app.py");
    assert_eq!(python["package_name"], "py-service");
    assert_eq!(python["framework"], "pytest");
    assert_eq!(
        python["command"],
        serde_json::json!(["python", "-m", "pytest", "packages/py/tests/test_app.py"])
    );
    assert!(python["evidence"].is_object(), "{python}");

    let human = ripseek(dir.path(), &["test", "--dry-run"]);
    assert!(human.status.success(), "{}", stderr(&human));
    let human = stdout(&human);
    assert!(
        human.contains(
            "packages/web/src/app.test.ts [package packages/web (web), framework vitest]"
        ),
        "{human}"
    );
    assert!(
        human.contains("npx vitest run packages/web/src/app.test.ts"),
        "{human}"
    );
    assert!(
        human.contains(
            "packages/py/tests/test_app.py [package packages/py (py-service), framework pytest]"
        ),
        "{human}"
    );
    assert!(
        human.contains("python -m pytest packages/py/tests/test_app.py"),
        "{human}"
    );
    assert!(human.contains("evidence: "), "{human}");
}
