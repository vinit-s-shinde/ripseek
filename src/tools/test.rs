//! Select and run only test targets linked to the current changes.

use crate::cli::TestArgs;
use crate::index::impact::{self, ImpactOptions, LinkedTest, LinkedTestSymbol};
use crate::tools::err;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;

#[derive(Debug, Clone)]
struct TestTarget {
    path: String,
    package: String,
    package_name: Option<String>,
    framework: String,
    command: Vec<String>,
    representative: Option<LinkedTestSymbol>,
    symbol_names: Vec<String>,
}

impl TestTarget {
    fn new(linked: &LinkedTest, command: Vec<String>) -> Self {
        Self {
            path: linked.path.clone(),
            package: linked.package.clone(),
            package_name: linked.package_name.clone(),
            framework: linked.framework.clone(),
            command,
            representative: None,
            symbol_names: Vec::new(),
        }
    }

    fn add_symbol(&mut self, symbol: &LinkedTestSymbol) {
        if !symbol.name.is_empty() && !self.symbol_names.contains(&symbol.name) {
            self.symbol_names.push(symbol.name.clone());
        }
        let replace = match &self.representative {
            Some(current) => symbol_rank(symbol) < symbol_rank(current),
            None => true,
        };
        if replace {
            self.representative = Some(symbol.clone());
        }
    }

    fn finish(&mut self) {
        self.symbol_names.sort();
        self.symbol_names.dedup();
    }
}

#[derive(Debug)]
struct TestResult {
    target: TestTarget,
    exit_code: i32,
    output: String,
}

/// Run linked tests, or show the selected commands without executing them.
pub fn run(args: TestArgs) -> Result<i32, String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("test could not resolve the current directory: {err}"))?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    run_at(&root, args, &mut out)
}

pub(crate) fn run_at<W: Write>(root: &Path, args: TestArgs, out: &mut W) -> Result<i32, String> {
    let options = ImpactOptions {
        file: None,
        depth: 4,
        time: 2.0,
        epsilon: 0.0001,
    };
    let impact = impact::analyze_changed(root, args.staged, &options)
        .map_err(|err| format!("test could not select linked tests: {err}"))?;
    let targets = select_targets(&impact.linked_tests);
    if targets.is_empty() {
        let output = if args.json {
            json!({
                "type": "test",
                "dry_run": args.dry_run,
                "targets": [],
                "message": "no linked test targets found",
                "exit_code": 0,
            })
            .to_string()
                + "\n"
        } else {
            "test: no linked test targets found\n".to_string()
        };
        out.write_all(output.as_bytes())
            .map_err(|err| format!("failed to write test selection: {err}"))?;
        return Ok(0);
    }

    if args.dry_run {
        let output = render_plan(&targets, args.json);
        out.write_all(output.as_bytes())
            .map_err(|err| format!("failed to write test selection: {err}"))?;
        return Ok(0);
    }

    let mut results = Vec::with_capacity(targets.len());
    for target in targets {
        let (raw, exit_code) = err::run_command(&target.command)?;
        let output = err::render_output(&raw, false);
        if !args.json && !output.is_empty() {
            out.write_all(output.as_bytes())
                .map_err(|err| format!("failed to write test output: {err}"))?;
        }
        results.push(TestResult {
            target,
            exit_code,
            output,
        });
        if exit_code != 0 {
            break;
        }
    }

    let exit_code = results.last().map_or(0, |result| result.exit_code);
    if args.json {
        let targets: Vec<Value> = results
            .iter()
            .map(|result| {
                let mut record = target_json(&result.target);
                if let Value::Object(map) = &mut record {
                    map.insert("exit_code".to_string(), json!(result.exit_code));
                    map.insert("output".to_string(), json!(result.output));
                }
                record
            })
            .collect();
        let record = json!({
            "type": "test",
            "dry_run": false,
            "targets": targets,
            "exit_code": exit_code,
        });
        writeln!(out, "{record}").map_err(|err| format!("failed to write test result: {err}"))?;
    } else if results.iter().all(|result| result.output.is_empty()) {
        for result in &results {
            writeln!(
                out,
                "test: {} exited with status {}",
                display_command(&result.target.command),
                result.exit_code
            )
            .map_err(|err| format!("failed to write test result: {err}"))?;
        }
    }
    Ok(exit_code)
}

fn symbol_rank(symbol: &LinkedTestSymbol) -> (bool, usize, bool, u32, &str) {
    (
        symbol.heuristic,
        symbol.distance,
        !symbol.direct,
        symbol.line,
        symbol.name.as_str(),
    )
}

fn select_targets(linked_tests: &[LinkedTest]) -> Vec<TestTarget> {
    let mut targets: BTreeMap<(String, String, Vec<String>), TestTarget> = BTreeMap::new();
    for linked_test in linked_tests {
        for (command, symbols) in framework_commands(linked_test) {
            let key = (
                linked_test.package.clone(),
                linked_test.framework.clone(),
                command.clone(),
            );
            let target = targets
                .entry(key)
                .or_insert_with(|| TestTarget::new(linked_test, command));
            for symbol in symbols {
                target.add_symbol(symbol);
            }
        }
    }
    let mut targets: Vec<TestTarget> = targets.into_values().collect();
    for target in &mut targets {
        target.finish();
    }
    targets
}

/// Return planned commands paired with the linked symbols each command runs.
fn framework_commands(linked: &LinkedTest) -> Vec<(Vec<String>, Vec<&LinkedTestSymbol>)> {
    let all: Vec<&LinkedTestSymbol> = linked.symbols.iter().collect();
    match linked.framework.as_str() {
        "cargo" => cargo_commands(linked),
        "vitest" => vec![(
            string_command(&["npx", "vitest", "run", linked.path.as_str()]),
            all,
        )],
        "jest" => vec![(string_command(&["npx", "jest", linked.path.as_str()]), all)],
        "node" => vec![(
            string_command(&["node", "--test", linked.path.as_str()]),
            all,
        )],
        "pytest" => vec![(
            string_command(&["python", "-m", "pytest", linked.path.as_str()]),
            all,
        )],
        "go" => vec![(go_command(linked), all)],
        "maven" => vec![(maven_command(linked), all)],
        "gradle" => vec![(gradle_command(linked), all)],
        "java" => vec![(
            string_command(&["java", "-cp", ".", linked.path.as_str()]),
            all,
        )],
        "rspec" => vec![(string_command(&["rspec", linked.path.as_str()]), all)],
        "minitest" => vec![(string_command(&["ruby", linked.path.as_str()]), all)],
        "phpunit" => vec![(string_command(&["phpunit", linked.path.as_str()]), all)],
        _ => Vec::new(),
    }
}

fn cargo_commands(linked: &LinkedTest) -> Vec<(Vec<String>, Vec<&LinkedTestSymbol>)> {
    if is_cargo_integration_test(linked) {
        let Some(stem) = Path::new(&linked.path)
            .file_stem()
            .and_then(|name| name.to_str())
        else {
            return Vec::new();
        };
        let mut command = cargo_base(linked);
        command.push("--test".to_string());
        command.push(stem.to_string());
        return vec![(command, linked.symbols.iter().collect())];
    }
    linked
        .symbols
        .iter()
        .filter(|symbol| !symbol.name.is_empty())
        .map(|symbol| {
            let mut command = cargo_base(linked);
            command.push(symbol.name.clone());
            (command, vec![symbol])
        })
        .collect()
}

fn cargo_base(linked: &LinkedTest) -> Vec<String> {
    let mut command = vec!["cargo".to_string(), "test".to_string()];
    if linked.package != "." {
        command.push("--manifest-path".to_string());
        command.push(format!("{}/Cargo.toml", linked.package));
    }
    command
}

fn is_cargo_integration_test(linked: &LinkedTest) -> bool {
    package_relative(&linked.path, &linked.package).starts_with("tests/")
}

fn package_relative<'a>(path: &'a str, package: &str) -> &'a str {
    if package == "." {
        return path;
    }
    path.strip_prefix(&format!("{package}/")).unwrap_or(path)
}

fn string_command(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_string()).collect()
}

fn go_command(linked: &LinkedTest) -> Vec<String> {
    let package = if linked.package == "." {
        ".".to_string()
    } else {
        format!("./{}", linked.package)
    };
    let mut command = vec!["go".to_string(), "test".to_string(), package];
    let names: Vec<String> = linked
        .symbols
        .iter()
        .filter(|symbol| !symbol.name.is_empty())
        .map(|symbol| regex::escape(&symbol.name))
        .collect();
    if !names.is_empty() {
        command.push("-run".to_string());
        command.push(format!("^({})$", names.join("|")));
    }
    command
}

fn maven_command(linked: &LinkedTest) -> Vec<String> {
    let mut command = vec!["mvn".to_string()];
    if linked.package != "." {
        command.push("-f".to_string());
        command.push(format!("{}/pom.xml", linked.package));
    }
    if let Some(stem) = Path::new(&linked.path)
        .file_stem()
        .and_then(|name| name.to_str())
    {
        command.push(format!("-Dtest={stem}"));
    }
    command.push("test".to_string());
    command
}

fn gradle_command(linked: &LinkedTest) -> Vec<String> {
    let mut command = vec!["gradle".to_string()];
    if linked.package != "." {
        command.push("-p".to_string());
        command.push(linked.package.clone());
    }
    command.push("test".to_string());
    if let Some(stem) = Path::new(&linked.path)
        .file_stem()
        .and_then(|name| name.to_str())
    {
        command.push("--tests".to_string());
        command.push(stem.to_string());
    }
    command
}

fn target_json(target: &TestTarget) -> Value {
    let representative = target.representative.as_ref();
    json!({
        "path": target.path,
        "package": target.package,
        "package_name": target.package_name,
        "framework": target.framework,
        "command": target.command,
        "evidence": representative.and_then(|symbol| symbol.evidence.as_ref()),
        "heuristic": representative.is_some_and(|symbol| symbol.heuristic),
        "direct": representative.is_some_and(|symbol| symbol.direct),
        "symbols": target.symbol_names,
    })
}

fn package_label(target: &TestTarget) -> String {
    match target.package_name.as_deref() {
        Some(name) => format!("{} ({name})", target.package),
        None => target.package.clone(),
    }
}

fn render_plan(targets: &[TestTarget], json_output: bool) -> String {
    if json_output {
        let record = json!({
            "type": "test",
            "dry_run": true,
            "targets": targets.iter().map(target_json).collect::<Vec<_>>(),
            "exit_code": 0,
        });
        return format!("{record}\n");
    }

    let mut output = format!("test: selected {} linked target(s)\n", targets.len());
    for target in targets {
        let representative = target.representative.as_ref();
        let heuristic = representative.is_some_and(|symbol| symbol.heuristic);
        let direct = representative.is_some_and(|symbol| symbol.direct);
        output.push_str(&format!(
            "  {} [package {}, framework {}]\n",
            target.path,
            package_label(target),
            target.framework
        ));
        output.push_str(&format!(
            "    command: {}\n",
            display_command(&target.command)
        ));
        output.push_str(&format!(
            "    selection: {}{}\n",
            if direct { "direct" } else { "indirect" },
            if heuristic {
                ", heuristic"
            } else {
                ", resolved"
            }
        ));
        match representative.and_then(|symbol| symbol.evidence.as_ref()) {
            Some(evidence) => output.push_str(&format!("    evidence: {evidence}\n")),
            None => output.push_str("    evidence: unavailable\n"),
        }
    }
    output
}

fn display_command(command: &[String]) -> String {
    command.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::references::Evidence;

    fn symbol(name: &str, distance: usize, direct: bool, heuristic: bool) -> LinkedTestSymbol {
        LinkedTestSymbol {
            name: name.to_string(),
            kind: "function".to_string(),
            line: 8,
            distance,
            direct,
            heuristic,
            evidence: Some(Evidence {
                source: format!("tests::{}", name),
                target: "crate::helper".to_string(),
                path: "tests/auth.rs".to_string(),
                spelling: name.to_string(),
                kind: crate::index::references::Kind::Call,
                resolution: crate::index::references::Resolution::Name,
                heuristic,
                line: 8,
                end_line: 8,
                start_byte: 0,
                end_byte: 1,
            }),
        }
    }

    fn linked(
        path: &str,
        package: &str,
        package_name: Option<&str>,
        framework: &str,
        symbols: Vec<LinkedTestSymbol>,
    ) -> LinkedTest {
        LinkedTest {
            path: path.to_string(),
            package: package.to_string(),
            package_name: package_name.map(str::to_string),
            framework: framework.to_string(),
            symbols,
        }
    }

    #[test]
    fn dry_run_renders_only_selected_test_targets() {
        let linked = vec![linked(
            "tests/auth.rs",
            ".",
            Some("root"),
            "cargo",
            vec![symbol("auth_works", 1, true, false)],
        )];
        let targets = select_targets(&linked);
        assert_eq!(targets.len(), 1);
        assert_eq!(
            targets[0].command,
            vec![
                "cargo".to_string(),
                "test".to_string(),
                "--test".to_string(),
                "auth".to_string()
            ]
        );
        let rendered = render_plan(&targets, true);
        let record: serde_json::Value =
            serde_json::from_str(rendered.trim()).expect("valid JSON plan");
        assert_eq!(record["type"], "test");
        assert_eq!(record["dry_run"], true);
        assert_eq!(record["targets"][0]["path"], "tests/auth.rs");
        assert_eq!(record["targets"][0]["command"][3], "auth");
        assert_eq!(record["targets"][0]["package"], ".");
        assert_eq!(record["targets"][0]["package_name"], "root");
        assert_eq!(record["targets"][0]["framework"], "cargo");
        assert_eq!(record["targets"][0]["heuristic"], false);
        assert_eq!(record["targets"][0]["evidence"]["heuristic"], false);
    }

    #[test]
    fn duplicate_smoke_names_in_packages_produce_distinct_plan_targets() {
        let linked = vec![
            linked(
                "crates/alpha/tests/smoke.rs",
                "crates/alpha",
                Some("alpha"),
                "cargo",
                vec![symbol("smoke", 1, true, false)],
            ),
            linked(
                "crates/beta/tests/smoke.rs",
                "crates/beta",
                Some("beta"),
                "cargo",
                vec![symbol("smoke", 2, false, true)],
            ),
        ];
        let targets = select_targets(&linked);
        assert_eq!(targets.len(), 2);
        assert_eq!(
            targets[0].command,
            string_command(&[
                "cargo",
                "test",
                "--manifest-path",
                "crates/alpha/Cargo.toml",
                "--test",
                "smoke"
            ])
        );
        assert_eq!(
            targets[1].command,
            string_command(&[
                "cargo",
                "test",
                "--manifest-path",
                "crates/beta/Cargo.toml",
                "--test",
                "smoke"
            ])
        );
        let rendered = render_plan(&targets, true);
        let record: serde_json::Value = serde_json::from_str(rendered.trim()).unwrap();
        assert_eq!(record["targets"][0]["package"], "crates/alpha");
        assert_eq!(record["targets"][0]["heuristic"], false);
        assert_eq!(record["targets"][1]["package"], "crates/beta");
        assert_eq!(record["targets"][1]["heuristic"], true);
        let human = render_plan(&targets, false);
        assert!(human.contains("package crates/alpha (alpha)"), "{human}");
        assert!(human.contains("package crates/beta (beta)"), "{human}");
        assert!(human.contains("framework cargo"), "{human}");
        assert!(human.contains("heuristic"), "{human}");
        assert!(human.contains("evidence:"), "{human}");
    }

    #[test]
    fn framework_adapters_plan_workspace_relative_commands() {
        let linked = vec![
            linked(
                "packages/web/src/app.test.ts",
                "packages/web",
                Some("web"),
                "vitest",
                vec![symbol("renders", 1, true, false)],
            ),
            linked(
                "packages/py/tests/test_app.py",
                "packages/py",
                Some("py"),
                "pytest",
                vec![symbol("test_app", 1, true, false)],
            ),
            linked(
                "services/api/server_test.go",
                "services/api",
                None,
                "go",
                vec![symbol("TestSmoke", 1, true, false)],
            ),
        ];
        let targets = select_targets(&linked);
        assert_eq!(targets.len(), 3);
        let find = |path: &str| {
            targets
                .iter()
                .find(|target| target.path == path)
                .unwrap_or_else(|| panic!("missing target {path}"))
        };
        assert_eq!(
            find("packages/web/src/app.test.ts").command,
            string_command(&["npx", "vitest", "run", "packages/web/src/app.test.ts"])
        );
        assert_eq!(
            find("packages/py/tests/test_app.py").command,
            string_command(&["python", "-m", "pytest", "packages/py/tests/test_app.py"])
        );
        assert_eq!(
            find("services/api/server_test.go").command,
            string_command(&["go", "test", "./services/api", "-run", "^(TestSmoke)$"])
        );
    }

    #[test]
    fn remaining_framework_adapters_plan_commands() {
        let cases = [
            (
                "js/src/a.test.js",
                "js",
                Some("web"),
                "jest",
                string_command(&["npx", "jest", "js/src/a.test.js"]),
            ),
            (
                "node/src/a.test.mjs",
                "node",
                Some("cli"),
                "node",
                string_command(&["node", "--test", "node/src/a.test.mjs"]),
            ),
            (
                "java/src/test/java/AppTest.java",
                "java",
                Some("app"),
                "maven",
                string_command(&["mvn", "-f", "java/pom.xml", "-Dtest=AppTest", "test"]),
            ),
            (
                "gradle/src/test/java/AppTest.java",
                "gradle",
                None,
                "gradle",
                string_command(&["gradle", "-p", "gradle", "test", "--tests", "AppTest"]),
            ),
            (
                "plain/AppTest.java",
                "plain",
                None,
                "java",
                string_command(&["java", "-cp", ".", "plain/AppTest.java"]),
            ),
            (
                "ruby/spec/app_spec.rb",
                "ruby",
                None,
                "rspec",
                string_command(&["rspec", "ruby/spec/app_spec.rb"]),
            ),
            (
                "ruby/test/app_test.rb",
                "ruby",
                None,
                "minitest",
                string_command(&["ruby", "ruby/test/app_test.rb"]),
            ),
            (
                "php/tests/AppTest.php",
                "php",
                Some("vendor/app"),
                "phpunit",
                string_command(&["phpunit", "php/tests/AppTest.php"]),
            ),
            (
                "crates/a/src/lib.rs",
                "crates/a",
                Some("a"),
                "cargo",
                string_command(&[
                    "cargo",
                    "test",
                    "--manifest-path",
                    "crates/a/Cargo.toml",
                    "unit_smoke",
                ]),
            ),
        ];
        for (path, package, package_name, framework, expected) in cases {
            let linked = vec![linked(
                path,
                package,
                package_name,
                framework,
                vec![symbol("unit_smoke", 1, true, false)],
            )];
            let targets = select_targets(&linked);
            assert_eq!(targets.len(), 1, "{path}");
            assert_eq!(targets[0].command, expected, "{path}");
            assert_eq!(targets[0].framework, framework, "{path}");
        }
    }
}
