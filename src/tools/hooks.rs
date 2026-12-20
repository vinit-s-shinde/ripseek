//! `ripseek` quality hooks: opt-in pre/post-edit commands configured in
//! `.ripseek/hooks.json`.
//!
//! Hooks are never executed unless the repository config file exists (and the
//! caller has not passed `--no-hooks`). Captured output is cleaned with the
//! shared ANSI/noise/error trimming helpers from `tools::err` and truncated to
//! a deterministic character budget.

use crate::tools::err;
use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

const HOOKS_DIR: &str = ".ripseek";
const HOOKS_FILE: &str = "hooks.json";
const DEFAULT_MAX_OUTPUT_CHARS: usize = 2000;
const MAX_ALLOWED_OUTPUT_CHARS: usize = 1_000_000;

/// One configured hook command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hook {
    pub name: String,
    pub command: Vec<String>,
    pub strict: bool,
}

/// Parsed `.ripseek/hooks.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookConfig {
    pub pre: Vec<Hook>,
    pub post: Vec<Hook>,
    pub rollback_on_fail: bool,
    pub max_output_chars: usize,
}

impl Default for HookConfig {
    fn default() -> Self {
        Self {
            pre: Vec::new(),
            post: Vec::new(),
            rollback_on_fail: false,
            max_output_chars: DEFAULT_MAX_OUTPUT_CHARS,
        }
    }
}

/// Captured result for one hook execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookResult {
    pub phase: String,
    pub name: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub strict: bool,
    pub output: String,
}

/// Load `.ripseek/hooks.json` if it exists; a missing file means hooks are off.
pub fn load_config(root: &Path) -> Result<Option<HookConfig>, String> {
    let path = root.join(HOOKS_DIR).join(HOOKS_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => parse_config(&text)
            .map(Some)
            .map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("failed to read {}: {err}", path.display())),
    }
}

/// Parse hook config JSON.
pub fn parse_config(json: &str) -> Result<HookConfig, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|err| format!("invalid hooks JSON: {err}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "hooks config must be a JSON object".to_string())?;

    let pre = parse_phase(object, "pre")?;
    let post = parse_phase(object, "post")?;
    let rollback_on_fail = match object.get("rollback_on_fail") {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| "'rollback_on_fail' must be a boolean".to_string())?,
        None => false,
    };
    let max_output_chars = match object.get("max_output_chars") {
        Some(value) => {
            let number = value
                .as_u64()
                .ok_or_else(|| "'max_output_chars' must be a positive integer".to_string())?;
            if number == 0 {
                return Err("'max_output_chars' must be at least 1".to_string());
            }
            if number > MAX_ALLOWED_OUTPUT_CHARS as u64 {
                return Err(format!(
                    "'max_output_chars' must be at most {MAX_ALLOWED_OUTPUT_CHARS}"
                ));
            }
            number as usize
        }
        None => DEFAULT_MAX_OUTPUT_CHARS,
    };
    Ok(HookConfig {
        pre,
        post,
        rollback_on_fail,
        max_output_chars,
    })
}

fn parse_phase(object: &serde_json::Map<String, Value>, key: &str) -> Result<Vec<Hook>, String> {
    let Some(value) = object.get(key) else {
        return Ok(Vec::new());
    };
    let array = value
        .as_array()
        .ok_or_else(|| format!("'{key}' must be an array of hook objects"))?;
    let mut hooks = Vec::with_capacity(array.len());
    for (index, item) in array.iter().enumerate() {
        let default_name = format!("{key}-{}", index + 1);
        hooks.push(parse_hook(item, &default_name, key)?);
    }
    Ok(hooks)
}

fn parse_hook(item: &Value, default_name: &str, phase: &str) -> Result<Hook, String> {
    let object = item
        .as_object()
        .ok_or_else(|| format!("'{phase}' hook entries must be objects"))?;
    let name = match object.get("name") {
        Some(Value::String(name)) if !name.trim().is_empty() => name.trim().to_string(),
        Some(Value::String(_)) => return Err(format!("'{phase}' hook 'name' must not be empty")),
        Some(_) => return Err(format!("'{phase}' hook 'name' must be a string")),
        None => default_name.to_string(),
    };
    let strict = match object.get("strict") {
        Some(Value::Bool(value)) => *value,
        Some(_) => {
            return Err(format!(
                "'{phase}' hook '{name}': 'strict' must be a boolean"
            ))
        }
        None => true,
    };
    let command_value = object
        .get("command")
        .ok_or_else(|| format!("'{phase}' hook '{name}': missing required 'command'"))?;
    let command = match command_value {
        Value::Array(parts) => {
            if parts.is_empty() {
                return Err(format!(
                    "'{phase}' hook '{name}': 'command' array must not be empty"
                ));
            }
            let mut command = Vec::with_capacity(parts.len());
            for (part_index, part) in parts.iter().enumerate() {
                let text = part.as_str().ok_or_else(|| {
                    format!("'{phase}' hook '{name}': command[{part_index}] must be a string")
                })?;
                if part_index == 0 && text.trim().is_empty() {
                    return Err(format!(
                        "'{phase}' hook '{name}': command executable must not be empty"
                    ));
                }
                command.push(text.to_string());
            }
            command
        }
        Value::String(command) => {
            let trimmed = command.trim();
            if trimmed.is_empty() {
                return Err(format!(
                    "'{phase}' hook '{name}': 'command' must not be empty"
                ));
            }
            shell_command(trimmed)
        }
        _ => {
            return Err(format!(
                "'{phase}' hook '{name}': 'command' must be a string or array of strings"
            ))
        }
    };
    Ok(Hook {
        name,
        command,
        strict,
    })
}

#[cfg(windows)]
fn shell_command(command: &str) -> Vec<String> {
    let shell = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd".to_string());
    vec![shell, "/C".to_string(), command.to_string()]
}

#[cfg(not(windows))]
fn shell_command(command: &str) -> Vec<String> {
    vec!["sh".to_string(), "-c".to_string(), command.to_string()]
}

/// Execute hooks sequentially and capture compressed diagnostics.
pub fn run_hooks(
    root: &Path,
    phase: &str,
    hooks: &[Hook],
    files: &[String],
    batch_id: Option<&str>,
    max_output_chars: usize,
) -> Vec<HookResult> {
    let mut results = Vec::with_capacity(hooks.len());
    let files_env = files.join("\n");
    let root_env = root.display().to_string();

    for hook in hooks {
        let mut command = Command::new(&hook.command[0]);
        command
            .args(&hook.command[1..])
            .current_dir(root)
            .env("RIPSEEK_HOOK_PHASE", phase)
            .env("RIPSEEK_FILES", &files_env)
            .env("RIPSEEK_ROOT", &root_env)
            .stdin(Stdio::null());
        match batch_id {
            Some(id) => {
                command.env("RIPSEEK_BATCH_ID", id);
            }
            None => {
                command.env_remove("RIPSEEK_BATCH_ID");
            }
        }
        match command.output() {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                let mut raw = String::new();
                if !stdout.trim().is_empty() {
                    raw.push_str(&stdout);
                }
                if !stderr.trim().is_empty() {
                    if !raw.is_empty() && !raw.ends_with('\n') {
                        raw.push('\n');
                    }
                    raw.push_str(&stderr);
                }
                results.push(HookResult {
                    phase: phase.to_string(),
                    name: hook.name.clone(),
                    passed: output.status.success(),
                    exit_code: output.status.code(),
                    strict: hook.strict,
                    output: compress_output(&raw, max_output_chars),
                });
            }
            Err(err) => results.push(HookResult {
                phase: phase.to_string(),
                name: hook.name.clone(),
                passed: false,
                exit_code: None,
                strict: hook.strict,
                output: format!("failed to start hook: {err}"),
            }),
        }
    }
    results
}

/// Strip ANSI/noise using `err`'s filtering pipeline and cap output length.
pub fn compress_output(raw: &str, max_output_chars: usize) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    let rendered = err::render_output(raw, true);
    let trimmed = rendered.trim_end();
    if trimmed.is_empty() {
        return String::new();
    }
    let total_chars = trimmed.chars().count();
    if total_chars <= max_output_chars {
        return trimmed.to_string();
    }
    let mut kept = String::new();
    for ch in trimmed.chars().take(max_output_chars) {
        kept.push(ch);
    }
    let omitted = total_chars.saturating_sub(max_output_chars);
    kept.push_str(&format!("\n... ({omitted} char(s) truncated)"));
    kept
}

/// True when at least one failed hook was configured as strict.
pub fn has_strict_failure(results: &[HookResult]) -> bool {
    results.iter().any(|result| !result.passed && result.strict)
}

/// Render structured pass/fail diagnostics for stderr.
pub fn render_diagnostics(results: &[HookResult]) -> String {
    let mut rendered = String::new();
    for result in results {
        let status = if result.passed {
            "PASS".to_string()
        } else if let Some(code) = result.exit_code {
            format!("FAIL (exit={code}, strict={})", result.strict)
        } else {
            format!("FAIL (spawn error, strict={})", result.strict)
        };
        rendered.push_str(&format!(
            "hook[{}:{}] {status}\n",
            result.phase, result.name
        ));
        if !result.output.is_empty() {
            for line in result.output.lines() {
                rendered.push_str("  ");
                rendered.push_str(line);
                rendered.push('\n');
            }
        }
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> std::path::PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ripseek-hooks-unit-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn parses_config_defaults_and_commands() {
        let config = parse_config(
            r#"{
                "pre": [{"name": "fmt", "command": ["cargo", "fmt", "--check"], "strict": false}],
                "post": [{"command": "cargo check"}],
                "rollback_on_fail": true,
                "max_output_chars": 120
            }"#,
        )
        .unwrap();
        assert_eq!(config.pre.len(), 1);
        assert_eq!(config.pre[0].name, "fmt");
        assert_eq!(config.pre[0].command, vec!["cargo", "fmt", "--check"]);
        assert!(!config.pre[0].strict);
        assert_eq!(config.post.len(), 1);
        assert_eq!(config.post[0].name, "post-1");
        assert!(config.post[0].strict);
        assert!(!config.post[0].command[0].is_empty());
        assert_eq!(
            config.post[0].command[1],
            if cfg!(windows) { "/C" } else { "-c" }
        );
        assert_eq!(config.post[0].command[2], "cargo check");
        assert!(config.rollback_on_fail);
        assert_eq!(config.max_output_chars, 120);

        let empty = parse_config("{}").unwrap();
        assert!(empty.pre.is_empty() && empty.post.is_empty());
        assert_eq!(empty.max_output_chars, DEFAULT_MAX_OUTPUT_CHARS);
    }

    #[test]
    fn rejects_invalid_configs() {
        for bad in [
            "[]",
            r#"{"pre": {}}"#,
            r#"{"pre": [{}]}"#,
            r#"{"pre": [{"command": []}]}"#,
            r#"{"pre": [{"command": ""}]}"#,
            r#"{"pre": [{"command": [1]}]}"#,
            r#"{"pre": [{"name": "", "command": ["x"]}]}"#,
            r#"{"post": [{"command": ["x"], "strict": "yes"}]}"#,
            r#"{"rollback_on_fail": 1}"#,
            r#"{"max_output_chars": 0}"#,
        ] {
            assert!(parse_config(bad).is_err(), "should reject {bad}");
        }
    }

    #[test]
    fn compresses_noise_ansi_and_truncates_by_chars() {
        let raw = "\x1b[32mCompiling demo\x1b[0m\nerror[E0308]: bad\n  --> src/main.rs:1:1\n";
        let compressed = compress_output(raw, 2000);
        assert!(compressed.contains("error[E0308]: bad"), "{compressed}");
        assert!(compressed.contains("src/main.rs:1:1"), "{compressed}");
        assert!(!compressed.contains("Compiling"), "{compressed}");
        assert!(!compressed.contains("\x1b"), "{compressed:?}");

        let long = format!("error: {}", "é".repeat(120));
        let truncated = compress_output(&long, 40);
        assert!(truncated.contains("truncated"), "{truncated}");
        assert!(truncated.chars().count() <= 40 + 32, "{truncated}");
        assert!(!truncated.contains('\u{FFFD}'), "{truncated}");
        assert_eq!(compress_output("   \n", 10), "");
    }

    #[test]
    fn runs_hooks_and_renders_diagnostics() {
        let root = temp_root();
        let ok = Hook {
            name: "echo".to_string(),
            command: shell_command("echo hook-ok"),
            strict: true,
        };
        #[cfg(windows)]
        let fail_command = shell_command("echo error[E0308]: bad & exit /b 3");
        #[cfg(not(windows))]
        let fail_command = shell_command("echo 'error[E0308]: bad'; exit 3");
        let fail = Hook {
            name: "check".to_string(),
            command: fail_command,
            strict: true,
        };
        let results = run_hooks(
            &root,
            "post",
            &[ok, fail],
            &["src/main.rs".to_string()],
            Some("batch-test"),
            2000,
        );
        assert!(results[0].passed, "{:?}", results[0]);
        assert!(results[0].output.contains("hook-ok"), "{:?}", results[0]);
        assert!(!results[1].passed);
        assert_eq!(results[1].exit_code, Some(3));
        assert!(results[1].output.contains("error[E0308]: bad"));
        assert!(has_strict_failure(&results));
        let rendered = render_diagnostics(&results);
        assert!(rendered.contains("hook[post:echo] PASS"), "{rendered}");
        assert!(
            rendered.contains("hook[post:check] FAIL (exit=3, strict=true)"),
            "{rendered}"
        );
        assert!(rendered.contains("  error[E0308]: bad"), "{rendered}");
        let _ = fs::remove_dir_all(&root);
    }
}
