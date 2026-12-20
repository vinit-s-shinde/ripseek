mod common;

use common::{ripseek, stderr, stdout, TestDir};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Output;

fn edit_patch(dir: &TestDir, edits: Value, extra_args: &[&str]) -> Output {
    dir.write("patch.json", serde_json::to_string(&edits).unwrap());
    let mut args = vec!["edit", "--patch-file", "patch.json"];
    args.extend_from_slice(extra_args);
    ripseek(dir.path(), &args)
}

fn edit_one(dir: &TestDir, file: &str, search: &str, replace: &str, extra: &[&str]) -> Output {
    edit_patch(
        dir,
        json!([{"file": file, "search": search, "replace": replace}]),
        extra,
    )
}

fn write_hooks(dir: &TestDir, config: Value) {
    dir.write(
        ".ripseek/hooks.json",
        serde_json::to_string_pretty(&config).unwrap(),
    );
}

fn checkpoint_count(dir: &TestDir) -> usize {
    let undo = dir.path().join(".ripseek").join("undo");
    let Ok(entries) = fs::read_dir(undo) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("batch-"))
        .count()
}

#[cfg(windows)]
fn script_hook(dir: &TestDir, name: &str, body: &str) -> Vec<String> {
    dir.write(name, format!("@echo off\r\n{body}\r\n"));
    vec!["cmd".to_string(), "/C".to_string(), name.to_string()]
}

#[cfg(not(windows))]
fn script_hook(dir: &TestDir, name: &str, body: &str) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;
    dir.write(name, format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(dir.path().join(name), fs::Permissions::from_mode(0o755)).unwrap();
    vec!["sh".to_string(), name.to_string()]
}

fn failing_lint_script(dir: &TestDir) -> Vec<String> {
    #[cfg(windows)]
    {
        script_hook(
            dir,
            "lint.cmd",
            "echo Compiling demo\r\necho error[E0308]: bad\r\necho   --^> src/main.rs:1:1\r\nexit /b 3",
        )
    }
    #[cfg(not(windows))]
    {
        script_hook(
            dir,
            "lint.sh",
            "printf 'Compiling demo\\nerror[E0308]: bad\\n  --> src/main.rs:1:1\\n'\nexit 3",
        )
    }
}

fn exit_command(code: i32) -> String {
    #[cfg(windows)]
    {
        format!("exit /b {code}")
    }
    #[cfg(not(windows))]
    {
        format!("exit {code}")
    }
}

fn long_error_script(dir: &TestDir) -> Vec<String> {
    let long = format!("error: {}", "x".repeat(160));
    #[cfg(windows)]
    {
        script_hook(dir, "long.cmd", &format!("echo {long}\r\nexit /b 1"))
    }
    #[cfg(not(windows))]
    {
        script_hook(dir, "long.sh", &format!("printf '%s\\n' '{long}'\nexit 1"))
    }
}

fn env_pre_script(dir: &TestDir) -> Vec<String> {
    #[cfg(windows)]
    {
        script_hook(
            dir,
            "env-pre.cmd",
            concat!(
                ">hook-pre-phase.txt echo %RIPSEEK_HOOK_PHASE%\r\n",
                ">hook-pre-root.txt echo %RIPSEEK_ROOT%\r\n",
                ">hook-pre-files.txt set RIPSEEK_FILES"
            ),
        )
    }
    #[cfg(not(windows))]
    {
        script_hook(
            dir,
            "env-pre.sh",
            concat!(
                "printf '%s\\n' \"$RIPSEEK_HOOK_PHASE\" > hook-pre-phase.txt\n",
                "printf '%s\\n' \"$RIPSEEK_ROOT\" > hook-pre-root.txt\n",
                "printf '%s\\n' \"$RIPSEEK_FILES\" > hook-pre-files.txt"
            ),
        )
    }
}

fn env_post_script(dir: &TestDir) -> Vec<String> {
    #[cfg(windows)]
    {
        script_hook(
            dir,
            "env-post.cmd",
            concat!(
                ">hook-post-phase.txt echo %RIPSEEK_HOOK_PHASE%\r\n",
                ">hook-post-root.txt echo %RIPSEEK_ROOT%\r\n",
                ">hook-post-files.txt set RIPSEEK_FILES\r\n",
                ">hook-post-batch.txt echo %RIPSEEK_BATCH_ID%"
            ),
        )
    }
    #[cfg(not(windows))]
    {
        script_hook(
            dir,
            "env-post.sh",
            concat!(
                "printf '%s\\n' \"$RIPSEEK_HOOK_PHASE\" > hook-post-phase.txt\n",
                "printf '%s\\n' \"$RIPSEEK_ROOT\" > hook-post-root.txt\n",
                "printf '%s\\n' \"$RIPSEEK_FILES\" > hook-post-files.txt\n",
                "printf '%s\\n' \"$RIPSEEK_BATCH_ID\" > hook-post-batch.txt"
            ),
        )
    }
}

fn read_trimmed(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
        .trim()
        .to_string()
}

#[test]
fn hooks_never_run_without_configuration() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");

    let output = edit_one(&dir, "a.txt", "old", "new", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stderr(&output).contains("hook["), "{}", stderr(&output));

    write_hooks(&dir, json!({}));
    let output = edit_one(&dir, "a.txt", "new", "newer", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stderr(&output).contains("hook["), "{}", stderr(&output));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "newer\n"
    );
}

#[test]
fn no_hooks_bypasses_malformed_configuration() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");
    dir.write(".ripseek/hooks.json", "{ not valid json");

    let blocked = edit_one(&dir, "a.txt", "old", "new", &[]);
    assert_eq!(blocked.status.code(), Some(2));
    assert!(
        stderr(&blocked).contains("invalid hooks JSON"),
        "{}",
        stderr(&blocked)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "old\n"
    );
    assert_eq!(checkpoint_count(&dir), 0);

    let bypassed = edit_one(&dir, "a.txt", "old", "new", &["--no-hooks"]);
    assert!(bypassed.status.success(), "{}", stderr(&bypassed));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "new\n"
    );
    assert_eq!(checkpoint_count(&dir), 1);
}

#[test]
fn strict_pre_hook_failure_aborts_before_writes_and_checkpoint() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");
    write_hooks(
        &dir,
        json!({"pre": [{"name": "guard", "command": exit_command(3)}]}),
    );

    let output = edit_one(&dir, "a.txt", "old", "new", &[]);
    assert_eq!(output.status.code(), Some(2));
    let err = stderr(&output);
    assert!(
        err.contains("hook[pre:guard] FAIL (exit=3, strict=true)"),
        "{err}"
    );
    assert!(err.contains("no files were modified"), "{err}");
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "old\n"
    );
    assert_eq!(checkpoint_count(&dir), 0);
}

#[test]
fn advisory_pre_hook_failure_reports_but_allows_edit() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");
    write_hooks(
        &dir,
        json!({"pre": [{"name": "guard", "command": exit_command(3), "strict": false}]}),
    );

    let output = edit_one(&dir, "a.txt", "old", "new", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let err = stderr(&output);
    assert!(
        err.contains("hook[pre:guard] FAIL (exit=3, strict=false)"),
        "{err}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "new\n"
    );
    assert_eq!(checkpoint_count(&dir), 1);
}

#[test]
fn post_hook_failure_reports_compressed_diagnostics_and_keeps_changes() {
    let dir = TestDir::new();
    dir.write("main.txt", "old\n");
    let command = failing_lint_script(&dir);
    write_hooks(
        &dir,
        json!({"post": [{"name": "lint", "command": command}]}),
    );

    let output = edit_one(&dir, "main.txt", "old", "new", &[]);
    assert_eq!(output.status.code(), Some(2));
    let err = stderr(&output);
    assert!(
        err.contains("hook[post:lint] FAIL (exit=3, strict=true)"),
        "{err}"
    );
    assert!(err.contains("error[E0308]: bad"), "{err}");
    assert!(err.contains("src/main.rs:1:1"), "{err}");
    assert!(!err.contains("Compiling demo"), "{err}");
    assert!(err.contains("changes kept in checkpoint"), "{err}");
    assert!(stdout(&output).contains("+new"), "{}", stdout(&output));
    assert_eq!(
        fs::read_to_string(dir.path().join("main.txt")).unwrap(),
        "new\n"
    );
    assert_eq!(checkpoint_count(&dir), 1);
}

#[test]
fn hook_output_is_truncated_by_character_budget() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");
    let command = long_error_script(&dir);
    write_hooks(
        &dir,
        json!({
            "post": [{"name": "long", "command": command, "strict": false}],
            "max_output_chars": 40
        }),
    );

    let output = edit_one(&dir, "a.txt", "old", "new", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let err = stderr(&output);
    assert!(
        err.contains("hook[post:long] FAIL (exit=1, strict=false)"),
        "{err}"
    );
    assert!(err.contains("error:"), "{err}");
    assert!(err.contains("char(s) truncated"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "new\n"
    );
}

#[test]
fn config_rollback_restores_original_and_removes_checkpoint() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");
    let command = failing_lint_script(&dir);
    write_hooks(
        &dir,
        json!({
            "post": [{"name": "lint", "command": command}],
            "rollback_on_fail": true
        }),
    );

    let output = edit_one(&dir, "a.txt", "old", "new", &[]);
    assert_eq!(output.status.code(), Some(2));
    let err = stderr(&output);
    assert!(err.contains("hook[post:lint] FAIL"), "{err}");
    assert!(
        err.contains("rollback: restored 1 file(s) from checkpoint"),
        "{err}"
    );
    assert!(
        err.contains("edit rolled back after strict hook failure"),
        "{err}"
    );
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "old\n"
    );
    assert_eq!(checkpoint_count(&dir), 0);
}

#[test]
fn rollback_flag_overrides_config() {
    let dir = TestDir::new();
    dir.write("a.txt", "old\n");
    let command = failing_lint_script(&dir);
    write_hooks(
        &dir,
        json!({
            "post": [{"name": "lint", "command": command}],
            "rollback_on_fail": false
        }),
    );

    let output = edit_one(&dir, "a.txt", "old", "new", &["--rollback-on-hook-fail"]);
    assert_eq!(output.status.code(), Some(2));
    let err = stderr(&output);
    assert!(
        err.contains("rollback: restored 1 file(s) from checkpoint"),
        "{err}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "old\n"
    );
    assert_eq!(checkpoint_count(&dir), 0);
}

#[test]
fn hooks_receive_phase_files_root_and_batch_environment() {
    let dir = TestDir::new();
    dir.write("one.txt", "one\n");
    dir.write("two.txt", "two\n");
    write_hooks(
        &dir,
        json!({
            "pre": [{"name": "env", "command": env_pre_script(&dir)}],
            "post": [{"name": "env", "command": env_post_script(&dir)}]
        }),
    );

    let output = edit_patch(
        &dir,
        json!([
            {"file": "one.txt", "search": "one", "replace": "ONE"},
            {"file": "two.txt", "search": "two", "replace": "TWO"}
        ]),
        &[],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("hook[pre:env] PASS"), "{err}");
    assert!(err.contains("hook[post:env] PASS"), "{err}");

    let root_name = dir.path().file_name().unwrap().to_string_lossy();
    assert_eq!(read_trimmed(&dir.path().join("hook-pre-phase.txt")), "pre");
    assert_eq!(
        read_trimmed(&dir.path().join("hook-post-phase.txt")),
        "post"
    );
    let pre_root = read_trimmed(&dir.path().join("hook-pre-root.txt"));
    assert!(pre_root.ends_with(root_name.as_ref()), "{pre_root}");
    let post_root = read_trimmed(&dir.path().join("hook-post-root.txt"));
    assert!(post_root.ends_with(root_name.as_ref()), "{post_root}");

    let pre_files = read_trimmed(&dir.path().join("hook-pre-files.txt"));
    assert!(pre_files.contains("one.txt"), "{pre_files}");
    assert!(pre_files.contains("two.txt"), "{pre_files}");
    let post_files = read_trimmed(&dir.path().join("hook-post-files.txt"));
    assert!(post_files.contains("one.txt"), "{post_files}");
    assert!(post_files.contains("two.txt"), "{post_files}");

    let batch = read_trimmed(&dir.path().join("hook-post-batch.txt"));
    assert!(batch.starts_with("batch-"), "{batch}");
    assert!(!dir.path().join("hook-pre-batch.txt").exists());
}
