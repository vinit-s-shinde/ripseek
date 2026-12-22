//! Select and run only test targets linked to the current changes.

use crate::cli::TestArgs;
use crate::index::impact::{self, ImpactOptions, LinkedTest};
use crate::tools::err;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Component, Path};

#[derive(Debug, Clone)]
struct TestTarget {
    path: String,
    command: Vec<String>,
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
                "message": "no linked Rust test targets found",
                "exit_code": 0,
            })
            .to_string()
                + "\n"
        } else {
            "test: no linked Rust test targets found\n".to_string()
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
        let record = json!({
            "type": "test",
            "dry_run": false,
            "targets": results.iter().map(|result| json!({
                "path": result.target.path,
                "command": result.target.command,
                "exit_code": result.exit_code,
                "output": result.output,
            })).collect::<Vec<_>>(),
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

fn select_targets(linked_tests: &[LinkedTest]) -> Vec<TestTarget> {
    let mut targets = BTreeMap::<Vec<String>, TestTarget>::new();
    for linked_test in linked_tests {
        let path = Path::new(&linked_test.path);
        if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
            continue;
        }
        if is_integration_test(path) {
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            let command = vec![
                "cargo".to_string(),
                "test".to_string(),
                "--test".to_string(),
                name.to_string(),
            ];
            targets
                .entry(command.clone())
                .or_insert_with(|| TestTarget {
                    path: linked_test.path.clone(),
                    command,
                });
        } else {
            for symbol in &linked_test.symbols {
                if symbol.name.is_empty() {
                    continue;
                }
                let command = vec!["cargo".to_string(), "test".to_string(), symbol.name.clone()];
                targets
                    .entry(command.clone())
                    .or_insert_with(|| TestTarget {
                        path: linked_test.path.clone(),
                        command,
                    });
            }
        }
    }
    targets.into_values().collect()
}

fn is_integration_test(path: &Path) -> bool {
    path.components().any(
        |component| matches!(component, Component::Normal(name) if name.to_str() == Some("tests")),
    )
}

fn render_plan(targets: &[TestTarget], json_output: bool) -> String {
    if json_output {
        let record = json!({
            "type": "test",
            "dry_run": true,
            "targets": targets.iter().map(|target| json!({
                "path": target.path,
                "command": target.command,
            })).collect::<Vec<_>>(),
            "exit_code": 0,
        });
        return format!("{record}\n");
    }

    let mut output = format!("test: selected {} linked target(s)\n", targets.len());
    for target in targets {
        output.push_str(&format!(
            "  {} -> {}\n",
            target.path,
            display_command(&target.command)
        ));
    }
    output
}

fn display_command(command: &[String]) -> String {
    command.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::impact::LinkedTestSymbol;

    #[test]
    fn dry_run_renders_only_selected_test_targets() {
        let linked = vec![LinkedTest {
            path: "tests/auth.rs".to_string(),
            symbols: vec![LinkedTestSymbol {
                name: "auth_works".to_string(),
                kind: "function".to_string(),
                line: 8,
                distance: 1,
                direct: true,
            }],
        }];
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
    }
}
