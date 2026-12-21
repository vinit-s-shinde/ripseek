mod common;

use common::{stderr, stdout, TestDir};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const START: &str = "<!-- ripseek:start -->";
const END: &str = "<!-- ripseek:end -->";

fn ripseek_setup(cwd: &Path, home: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ripseek"));
    command
        .current_dir(cwd)
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("XDG_CONFIG_HOME");
    match stdin {
        Some(input) => {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn().expect("spawn ripseek");
            child
                .stdin
                .take()
                .expect("piped stdin")
                .write_all(input.as_bytes())
                .expect("write stdin");
            child.wait_with_output().expect("wait for ripseek")
        }
        None => command.output().expect("run ripseek"),
    }
}

fn collect_temp_files(dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.contains(".ripseek-") || name.ends_with(".tmp") {
            found.push(path.display().to_string());
        }
        if path.is_dir() {
            collect_temp_files(&path, found);
        }
    }
}

fn assert_no_temp_files(dir: &Path) {
    let mut found = Vec::new();
    collect_temp_files(dir, &mut found);
    assert!(found.is_empty(), "temp files left behind: {found:?}");
}

fn canonical_string(path: &Path) -> String {
    fs::canonicalize(path)
        .expect("canonicalize path")
        .to_string_lossy()
        .into_owned()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).expect("read JSON file")).expect("valid JSON")
}

fn assert_valid_command(value: &Value) -> String {
    let command = value.as_str().expect("command must be a string");
    assert!(
        command == "ripseek" || Path::new(command).is_absolute(),
        "unexpected MCP command: {command}"
    );
    command.to_string()
}

fn dir_names(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .expect("read directory")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn setup_global_detects_installed_agents_and_is_idempotent() {
    let home = TestDir::new();
    let project = TestDir::new();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::create_dir_all(home.path().join(".codex")).unwrap();
    fs::create_dir_all(home.path().join(".config/opencode")).unwrap();
    home.write(".codex/AGENTS.md", "# My Codex rules\n\nKeep this line.\n");

    let first = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--yes"],
        None,
    );
    assert!(first.status.success(), "{}", stderr(&first));
    let first_out = stdout(&first);
    assert!(first_out.contains("created"), "{first_out}");
    assert!(first_out.contains("updated"), "{first_out}");
    assert!(first_out.contains("CLAUDE.md"), "{first_out}");
    assert!(first_out.contains("AGENTS.md"), "{first_out}");

    let claude = fs::read_to_string(home.path().join(".claude/CLAUDE.md")).unwrap();
    assert!(claude.starts_with(START), "{claude}");
    assert!(claude.contains("## Code & File Search (ripseek)"));
    assert!(claude.contains("ripseek -a \"<pattern>\" <file1> <file2>"));
    assert!(claude.contains("ripseek read <file> --skip <N> --limit <N>"));
    assert!(claude.contains("Get-Content <file> | Select-Object"));
    assert!(!claude.contains("Pass one `PATH`"));
    assert!(claude.trim_end().ends_with(END), "{claude}");

    let opencode = fs::read_to_string(home.path().join(".config/opencode/AGENTS.md")).unwrap();
    assert!(opencode.contains(START), "{opencode}");

    let codex = fs::read_to_string(home.path().join(".codex/AGENTS.md")).unwrap();
    assert!(
        codex.starts_with("# My Codex rules\n\nKeep this line.\n\n<!-- ripseek:start -->"),
        "{codex}"
    );
    assert_eq!(codex.matches(START).count(), 1);
    assert_eq!(codex.matches(END).count(), 1);

    // Missing agent directories must not be created.
    assert!(!home.path().join(".gemini").exists());
    assert!(!project.path().join("AGENTS.md").exists());
    assert_no_temp_files(home.path());

    let claude_before = fs::read(home.path().join(".claude/CLAUDE.md")).unwrap();
    let opencode_before = fs::read(home.path().join(".config/opencode/AGENTS.md")).unwrap();
    let codex_before = fs::read(home.path().join(".codex/AGENTS.md")).unwrap();

    let second = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--yes"],
        None,
    );
    assert!(second.status.success(), "{}", stderr(&second));
    let second_out = stdout(&second);
    assert!(second_out.contains("unchanged"), "{second_out}");
    assert_eq!(
        fs::read(home.path().join(".claude/CLAUDE.md")).unwrap(),
        claude_before
    );
    assert_eq!(
        fs::read(home.path().join(".config/opencode/AGENTS.md")).unwrap(),
        opencode_before
    );
    assert_eq!(
        fs::read(home.path().join(".codex/AGENTS.md")).unwrap(),
        codex_before
    );
    assert_no_temp_files(home.path());
}

#[test]
fn setup_global_replaces_markers_and_preserves_crlf_content() {
    let home = TestDir::new();
    let project = TestDir::new();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::create_dir_all(home.path().join(".gemini")).unwrap();
    fs::create_dir_all(home.path().join(".config/opencode")).unwrap();

    let existing = format!(
        "# Header\r\n\r\nBefore block\r\n{START}\r\nold instructions\r\n{END}\r\nAfter block\r\n"
    );
    home.write(".claude/CLAUDE.md", &existing);
    home.write(".gemini/GEMINI.md", "# Gemini rules\r\n\r\nKeep this.\r\n");
    home.write(
        ".config/opencode/AGENTS.md",
        format!("prefix\n{START}\nold\n{END}\nsuffix\n"),
    );

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let claude = fs::read_to_string(home.path().join(".claude/CLAUDE.md")).unwrap();
    assert!(
        claude.starts_with("# Header\r\n\r\nBefore block\r\n<!-- ripseek:start -->\r\n"),
        "{claude:?}"
    );
    assert!(
        claude.ends_with("<!-- ripseek:end -->\r\nAfter block\r\n"),
        "{claude:?}"
    );
    assert!(claude.contains("\r\n## Code & File Search (ripseek)\r\n"));
    assert!(!claude.contains("old instructions"));
    assert!(!claude.replace("\r\n", "").contains('\n'), "{claude:?}");
    assert_eq!(claude.matches(START).count(), 1);
    assert_eq!(claude.matches(END).count(), 1);

    let gemini = fs::read_to_string(home.path().join(".gemini/GEMINI.md")).unwrap();
    assert!(
        gemini.starts_with("# Gemini rules\r\n\r\nKeep this.\r\n\r\n<!-- ripseek:start -->\r\n"),
        "{gemini:?}"
    );
    assert!(gemini.ends_with("<!-- ripseek:end -->\r\n"), "{gemini:?}");
    assert!(!gemini.replace("\r\n", "").contains('\n'), "{gemini:?}");

    let opencode = fs::read_to_string(home.path().join(".config/opencode/AGENTS.md")).unwrap();
    assert!(
        opencode.starts_with("prefix\n<!-- ripseek:start -->\n"),
        "{opencode:?}"
    );
    assert!(
        opencode.ends_with("<!-- ripseek:end -->\nsuffix\n"),
        "{opencode:?}"
    );
    assert!(!opencode.contains("old\n"));

    let claude_before = fs::read(home.path().join(".claude/CLAUDE.md")).unwrap();
    let gemini_before = fs::read(home.path().join(".gemini/GEMINI.md")).unwrap();
    let again = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--yes"],
        None,
    );
    assert!(again.status.success(), "{}", stderr(&again));
    assert_eq!(
        fs::read(home.path().join(".claude/CLAUDE.md")).unwrap(),
        claude_before
    );
    assert_eq!(
        fs::read(home.path().join(".gemini/GEMINI.md")).unwrap(),
        gemini_before
    );
    assert_no_temp_files(home.path());
}

#[test]
fn setup_project_creates_updates_and_defaults_to_global() {
    let project = TestDir::new();
    let home = TestDir::new();

    let created = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--yes"],
        None,
    );
    assert!(created.status.success(), "{}", stderr(&created));
    let agents_path = project.path().join("AGENTS.md");
    let first = fs::read_to_string(&agents_path).unwrap();
    assert!(first.starts_with(START), "{first}");
    assert!(first.trim_end().ends_with(END), "{first}");
    assert!(first.ends_with('\n'), "{first:?}");
    assert_eq!(first.matches(START).count(), 1);
    assert_eq!(first.matches(END).count(), 1);
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    assert_no_temp_files(project.path());

    let second = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--yes"],
        None,
    );
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(fs::read_to_string(&agents_path).unwrap(), first);
    assert!(stdout(&second).contains("unchanged"), "{}", stdout(&second));

    let original = "# Project rules\n\nUse tabs.\n";
    project.write("AGENTS.md", original);
    let appended = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--yes"],
        None,
    );
    assert!(appended.status.success(), "{}", stderr(&appended));
    let updated = fs::read_to_string(&agents_path).unwrap();
    assert!(
        updated.starts_with("# Project rules\n\nUse tabs.\n\n<!-- ripseek:start -->"),
        "{updated}"
    );
    assert_eq!(updated.matches(START).count(), 1);
    assert_eq!(updated.matches(END).count(), 1);

    // With neither --global nor --project, setup defaults to --global.
    let default_project = TestDir::new();
    let default_home = TestDir::new();
    fs::create_dir_all(default_home.path().join(".claude")).unwrap();
    let default_run = ripseek_setup(
        default_project.path(),
        default_home.path(),
        &["setup", "-y"],
        None,
    );
    assert!(default_run.status.success(), "{}", stderr(&default_run));
    assert!(default_home.path().join(".claude/CLAUDE.md").exists());
    assert!(!default_project.path().join("AGENTS.md").exists());
}

#[test]
fn setup_dry_run_does_not_create_or_modify_files() {
    let home = TestDir::new();
    let project = TestDir::new();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    home.write(".claude/CLAUDE.md", "# Existing\n");
    project.write("AGENTS.md", "# Project\n");

    let claude_before = fs::read(home.path().join(".claude/CLAUDE.md")).unwrap();
    let agents_before = fs::read(project.path().join("AGENTS.md")).unwrap();

    let global = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--dry-run"],
        None,
    );
    assert!(global.status.success(), "{}", stderr(&global));
    let global_out = stdout(&global);
    assert!(
        global_out.contains("Dry run: no files will be modified."),
        "{global_out}"
    );
    assert!(global_out.contains("would update"), "{global_out}");
    assert!(global_out.contains("CLAUDE.md"), "{global_out}");
    assert!(global_out.contains(START), "{global_out}");
    assert_eq!(
        fs::read(home.path().join(".claude/CLAUDE.md")).unwrap(),
        claude_before
    );

    let project_run = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--dry-run"],
        None,
    );
    assert!(project_run.status.success(), "{}", stderr(&project_run));
    assert!(
        stdout(&project_run).contains("would update"),
        "{}",
        stdout(&project_run)
    );
    assert_eq!(
        fs::read(project.path().join("AGENTS.md")).unwrap(),
        agents_before
    );

    let fresh_project = TestDir::new();
    let missing = ripseek_setup(
        fresh_project.path(),
        home.path(),
        &["setup", "--project", "--dry-run"],
        None,
    );
    assert!(missing.status.success(), "{}", stderr(&missing));
    let missing_out = stdout(&missing);
    assert!(missing_out.contains("would create"), "{missing_out}");
    assert!(missing_out.contains("AGENTS.md"), "{missing_out}");
    assert!(missing_out.contains(START), "{missing_out}");
    assert!(!fresh_project.path().join("AGENTS.md").exists());

    let fresh_home = TestDir::new();
    fs::create_dir_all(fresh_home.path().join(".gemini")).unwrap();
    let global_create = ripseek_setup(
        project.path(),
        fresh_home.path(),
        &["setup", "--global", "--dry-run"],
        None,
    );
    assert!(global_create.status.success(), "{}", stderr(&global_create));
    assert!(
        stdout(&global_create).contains("would create"),
        "{}",
        stdout(&global_create)
    );
    assert!(!fresh_home.path().join(".gemini/GEMINI.md").exists());
    assert_no_temp_files(home.path());
    assert_no_temp_files(project.path());
    assert_no_temp_files(fresh_project.path());
    assert_no_temp_files(fresh_home.path());
}

#[test]
fn setup_prompt_aborts_unless_confirmed() {
    let project = TestDir::new();
    let home = TestDir::new();

    let declined = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project"],
        Some("n\n"),
    );
    assert!(declined.status.success(), "{}", stderr(&declined));
    assert!(
        stdout(&declined).contains("Aborted; no files were modified."),
        "{}",
        stdout(&declined)
    );
    assert!(!project.path().join("AGENTS.md").exists());

    let empty_answer = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project"],
        Some("\n"),
    );
    assert!(empty_answer.status.success(), "{}", stderr(&empty_answer));
    assert!(!project.path().join("AGENTS.md").exists());

    let eof = ripseek_setup(project.path(), home.path(), &["setup", "--project"], None);
    assert!(eof.status.success(), "{}", stderr(&eof));
    assert!(stdout(&eof).contains("Aborted"), "{}", stdout(&eof));
    assert!(!project.path().join("AGENTS.md").exists());

    let confirmed = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project"],
        Some("y\n"),
    );
    assert!(confirmed.status.success(), "{}", stderr(&confirmed));
    assert!(
        stdout(&confirmed).contains("Proceed? [y/N]"),
        "{}",
        stdout(&confirmed)
    );
    let agents = fs::read_to_string(project.path().join("AGENTS.md")).unwrap();
    assert!(agents.contains(START), "{agents}");
    assert!(agents.contains(END), "{agents}");
    assert_no_temp_files(project.path());
}

#[test]
fn setup_refuses_malformed_markers_without_partial_writes() {
    let home = TestDir::new();
    let project = TestDir::new();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    fs::create_dir_all(home.path().join(".codex")).unwrap();
    let malformed = format!("user content\n{START}\nunfinished\n");
    home.write(".claude/CLAUDE.md", &malformed);

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--yes"],
        None,
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("malformed ripseek markers"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        fs::read_to_string(home.path().join(".claude/CLAUDE.md")).unwrap(),
        malformed
    );
    assert!(!home.path().join(".codex/AGENTS.md").exists());

    project.write("AGENTS.md", format!("{END}\n{START}\n"));
    let project_run = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--yes"],
        None,
    );
    assert_eq!(project_run.status.code(), Some(2));
    assert!(stderr(&project_run).contains("malformed ripseek markers"));
    assert_eq!(
        fs::read_to_string(project.path().join("AGENTS.md")).unwrap(),
        format!("{END}\n{START}\n")
    );

    let conflicting = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--project", "--yes"],
        None,
    );
    assert_eq!(conflicting.status.code(), Some(2));
    assert_no_temp_files(home.path());
    assert_no_temp_files(project.path());
}

#[test]
fn setup_global_with_no_installed_agents_creates_nothing() {
    let home = TestDir::new();
    let project = TestDir::new();

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("No installed AI agent configuration directories found"),
        "{}",
        stdout(&output)
    );
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    assert!(!project.path().join("AGENTS.md").exists());
    assert_no_temp_files(home.path());
}

#[test]
fn setup_project_mcp_creates_mcp_json_and_registers_opencode_only_when_present() {
    let project = TestDir::new();
    let home = TestDir::new();

    let first = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--yes"],
        None,
    );
    assert!(first.status.success(), "{}", stderr(&first));
    let first_out = stdout(&first);
    assert!(first_out.contains(".mcp.json"), "{first_out}");
    assert!(first_out.contains("created"), "{first_out}");
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);

    let agents = fs::read_to_string(project.path().join("AGENTS.md")).unwrap();
    assert!(agents.contains(START), "{agents}");
    assert!(!project.path().join("opencode.json").exists());

    let mcp_path = project.path().join(".mcp.json");
    let mcp_bytes = fs::read_to_string(&mcp_path).unwrap();
    assert!(mcp_bytes.ends_with('\n'), "{mcp_bytes:?}");
    let mcp = read_json(&mcp_path);
    let entry = &mcp["mcpServers"]["ripseek"];
    assert_valid_command(&entry["command"]);
    let root = canonical_string(project.path());
    assert_eq!(entry["args"], json!(["serve", "--mcp", "--root", root]));
    assert_no_temp_files(project.path());

    let mcp_before = fs::read(&mcp_path).unwrap();
    let agents_before = fs::read(project.path().join("AGENTS.md")).unwrap();
    let second = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--yes"],
        None,
    );
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stdout(&second).contains("unchanged"), "{}", stdout(&second));
    assert_eq!(fs::read(&mcp_path).unwrap(), mcp_before);
    assert_eq!(
        fs::read(project.path().join("AGENTS.md")).unwrap(),
        agents_before
    );
    assert_no_temp_files(project.path());

    let existing_opencode = TestDir::new();
    existing_opencode.write(
        "opencode.json",
        serde_json::to_string_pretty(&json!({
            "theme": "dark",
            "mcp": {
                "other": {
                    "type": "local",
                    "command": ["other"],
                    "enabled": true
                },
                "ripseek": {
                    "type": "local",
                    "command": ["old"],
                    "enabled": false
                }
            }
        }))
        .unwrap(),
    );
    let merged = ripseek_setup(
        existing_opencode.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--yes"],
        None,
    );
    assert!(merged.status.success(), "{}", stderr(&merged));
    let opencode = read_json(&existing_opencode.path().join("opencode.json"));
    assert_eq!(opencode["theme"], "dark");
    assert_eq!(opencode["mcp"]["other"]["command"], json!(["other"]));
    let opencode_entry = &opencode["mcp"]["ripseek"];
    assert_eq!(opencode_entry["type"], "local");
    assert_eq!(opencode_entry["enabled"].as_bool(), Some(true));
    let root = canonical_string(existing_opencode.path());
    let command = opencode_entry["command"].as_array().expect("command array");
    assert_eq!(command.len(), 5);
    assert_valid_command(&command[0]);
    assert_eq!(command[1], "serve");
    assert_eq!(command[2], "--mcp");
    assert_eq!(command[3], "--root");
    assert_eq!(command[4], root);
    let project_mcp = read_json(&existing_opencode.path().join(".mcp.json"));
    assert_eq!(
        project_mcp["mcpServers"]["ripseek"]["args"],
        json!(["serve", "--mcp", "--root", root])
    );

    let opencode_before = fs::read(existing_opencode.path().join("opencode.json")).unwrap();
    let project_mcp_before = fs::read(existing_opencode.path().join(".mcp.json")).unwrap();
    let third = ripseek_setup(
        existing_opencode.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--yes"],
        None,
    );
    assert!(third.status.success(), "{}", stderr(&third));
    assert!(stdout(&third).contains("unchanged"), "{}", stdout(&third));
    assert_eq!(
        fs::read(existing_opencode.path().join("opencode.json")).unwrap(),
        opencode_before
    );
    assert_eq!(
        fs::read(existing_opencode.path().join(".mcp.json")).unwrap(),
        project_mcp_before
    );
    assert_no_temp_files(existing_opencode.path());
}

#[test]
fn setup_mcp_dry_run_previews_and_writes_nothing() {
    let project = TestDir::new();
    let home = TestDir::new();

    let project_dry_run = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--dry-run"],
        None,
    );
    assert!(
        project_dry_run.status.success(),
        "{}",
        stderr(&project_dry_run)
    );
    let out = stdout(&project_dry_run);
    assert!(out.contains("Dry run: no files will be modified."), "{out}");
    assert!(out.contains("would create"), "{out}");
    assert!(out.contains(".mcp.json"), "{out}");
    assert!(out.contains("\"mcpServers\""), "{out}");
    assert!(!project.path().join("AGENTS.md").exists());
    assert!(!project.path().join(".mcp.json").exists());
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);

    fs::create_dir_all(home.path().join(".config/opencode")).unwrap();
    home.write(
        ".config/opencode/opencode.json",
        "{\n  \"theme\": \"dark\"\n}\n",
    );
    home.write(".claude.json", "{\n  \"numStartups\": 2\n}\n");
    let opencode_before = fs::read(home.path().join(".config/opencode/opencode.json")).unwrap();
    let claude_before = fs::read(home.path().join(".claude.json")).unwrap();

    let global_dry_run = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--mcp", "--dry-run"],
        None,
    );
    assert!(
        global_dry_run.status.success(),
        "{}",
        stderr(&global_dry_run)
    );
    let out = stdout(&global_dry_run);
    assert!(out.contains("Dry run: no files will be modified."), "{out}");
    assert!(out.contains("would update"), "{out}");
    assert!(out.contains("opencode.json"), "{out}");
    assert!(out.contains(".claude.json"), "{out}");
    assert_eq!(
        fs::read(home.path().join(".config/opencode/opencode.json")).unwrap(),
        opencode_before
    );
    assert_eq!(
        fs::read(home.path().join(".claude.json")).unwrap(),
        claude_before
    );
    assert!(!home.path().join(".config/opencode/AGENTS.md").exists());
    assert!(!home.path().join(".claude/CLAUDE.md").exists());
    assert_no_temp_files(project.path());
    assert_no_temp_files(home.path());
}

#[test]
fn setup_global_mcp_merges_existing_configs_and_hints_unsupported_hosts() {
    let home = TestDir::new();
    let project = TestDir::new();
    fs::create_dir_all(home.path().join(".config/opencode")).unwrap();
    fs::create_dir_all(home.path().join(".gemini")).unwrap();
    fs::create_dir_all(home.path().join(".codex")).unwrap();
    home.write(
        ".config/opencode/opencode.json",
        serde_json::to_string_pretty(&json!({
            "theme": "dark",
            "mcp": {
                "other": {
                    "type": "local",
                    "command": ["other"],
                    "enabled": true
                }
            }
        }))
        .unwrap(),
    );
    home.write(
        ".claude.json",
        serde_json::to_string_pretty(&json!({
            "numStartups": 5,
            "mcpServers": {
                "other": {
                    "command": "other",
                    "args": []
                }
            }
        }))
        .unwrap(),
    );

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--mcp", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("OpenCode MCP"), "{out}");
    assert!(out.contains("Claude Code MCP"), "{out}");
    assert!(out.contains("hint:"), "{out}");
    assert!(out.contains("Gemini CLI / Antigravity"), "{out}");
    assert!(out.contains("Codex CLI"), "{out}");
    assert!(out.contains("manual"), "{out}");

    assert!(!home.path().join(".claude").exists());
    assert_eq!(dir_names(&home.path().join(".gemini")), vec!["GEMINI.md"]);
    assert_eq!(dir_names(&home.path().join(".codex")), vec!["AGENTS.md"]);
    assert!(home.path().join(".config/opencode/AGENTS.md").exists());

    let opencode = read_json(&home.path().join(".config/opencode/opencode.json"));
    assert_eq!(opencode["theme"], "dark");
    assert_eq!(opencode["mcp"]["other"]["command"], json!(["other"]));
    let entry = &opencode["mcp"]["ripseek"];
    assert_eq!(entry["type"], "local");
    assert_eq!(entry["enabled"].as_bool(), Some(true));
    let command = entry["command"].as_array().expect("command array");
    assert_eq!(command.len(), 5);
    assert_valid_command(&command[0]);
    assert_eq!(command[1], "serve");
    assert_eq!(command[2], "--mcp");
    assert_eq!(command[3], "--root");
    assert_eq!(command[4], ".");

    let claude = read_json(&home.path().join(".claude.json"));
    assert_eq!(claude["numStartups"], 5);
    assert_eq!(claude["mcpServers"]["other"]["command"], "other");
    let claude_entry = &claude["mcpServers"]["ripseek"];
    assert_valid_command(&claude_entry["command"]);
    assert_eq!(
        claude_entry["args"],
        json!(["serve", "--mcp", "--root", "."])
    );
    assert_no_temp_files(home.path());

    let opencode_before = fs::read(home.path().join(".config/opencode/opencode.json")).unwrap();
    let claude_before = fs::read(home.path().join(".claude.json")).unwrap();
    let second = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--mcp", "--yes"],
        None,
    );
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stdout(&second).contains("unchanged"), "{}", stdout(&second));
    assert_eq!(
        fs::read(home.path().join(".config/opencode/opencode.json")).unwrap(),
        opencode_before
    );
    assert_eq!(
        fs::read(home.path().join(".claude.json")).unwrap(),
        claude_before
    );
}

#[test]
fn setup_global_mcp_updates_claude_mcp_json_and_creates_when_dir_exists() {
    let home = TestDir::new();
    let project = TestDir::new();
    fs::create_dir_all(home.path().join(".claude")).unwrap();
    home.write(
        ".claude/mcp.json",
        serde_json::to_string_pretty(&json!({
            "keep": true,
            "mcpServers": {
                "other": { "command": "other", "args": [] },
                "ripseek": { "command": "old", "args": [] }
            }
        }))
        .unwrap(),
    );

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--mcp", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let claude = read_json(&home.path().join(".claude/mcp.json"));
    assert_eq!(claude["keep"].as_bool(), Some(true));
    assert_eq!(claude["mcpServers"]["other"]["command"], "other");
    assert_valid_command(&claude["mcpServers"]["ripseek"]["command"]);
    assert_eq!(
        claude["mcpServers"]["ripseek"]["args"],
        json!(["serve", "--mcp", "--root", "."])
    );
    assert!(!home.path().join(".claude.json").exists());
    assert!(home.path().join(".claude/CLAUDE.md").exists());

    let fresh_home = TestDir::new();
    let fresh_project = TestDir::new();
    fs::create_dir_all(fresh_home.path().join(".claude")).unwrap();
    let created = ripseek_setup(
        fresh_project.path(),
        fresh_home.path(),
        &["setup", "--global", "--mcp", "--yes"],
        None,
    );
    assert!(created.status.success(), "{}", stderr(&created));
    let claude = read_json(&fresh_home.path().join(".claude/mcp.json"));
    assert_valid_command(&claude["mcpServers"]["ripseek"]["command"]);
    assert_eq!(
        claude["mcpServers"]["ripseek"]["args"],
        json!(["serve", "--mcp", "--root", "."])
    );
    assert!(!fresh_home.path().join(".claude.json").exists());
    assert_no_temp_files(home.path());
    assert_no_temp_files(fresh_home.path());
}

#[test]
fn setup_mcp_skips_malformed_json_and_non_object_containers() {
    let project = TestDir::new();
    let home = TestDir::new();
    let bad_mcp = "{ definitely not json\n";
    project.write(".mcp.json", bad_mcp);
    project.write("opencode.json", "[]\n");

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("skip"), "{out}");
    assert!(out.contains("invalid JSON"), "{out}");
    assert!(out.contains("JSON object"), "{out}");
    assert!(stderr(&output).contains("warning"), "{}", stderr(&output));
    assert_eq!(
        fs::read_to_string(project.path().join(".mcp.json")).unwrap(),
        bad_mcp
    );
    assert_eq!(
        fs::read_to_string(project.path().join("opencode.json")).unwrap(),
        "[]\n"
    );
    assert!(project.path().join("AGENTS.md").exists());
    assert_no_temp_files(project.path());

    let project = TestDir::new();
    let wrong_container = "{\n  \"keep\": 1,\n  \"mcpServers\": \"nope\"\n}\n";
    let wrong_opencode = "{\n  \"keep\": 2,\n  \"mcp\": [1, 2]\n}\n";
    project.write(".mcp.json", wrong_container);
    project.write("opencode.json", wrong_opencode);

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--project", "--mcp", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("skip"), "{out}");
    assert!(out.contains("must be a JSON object"), "{out}");
    assert_eq!(
        fs::read_to_string(project.path().join(".mcp.json")).unwrap(),
        wrong_container
    );
    assert_eq!(
        fs::read_to_string(project.path().join("opencode.json")).unwrap(),
        wrong_opencode
    );
    assert!(project.path().join("AGENTS.md").exists());
    assert_no_temp_files(project.path());
}

#[test]
fn setup_global_mcp_never_creates_missing_host_directories() {
    let home = TestDir::new();
    let project = TestDir::new();

    let output = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--mcp", "--yes"],
        None,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("No installed AI agent configuration directories found"),
        "{}",
        stdout(&output)
    );
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    assert!(!project.path().join("AGENTS.md").exists());
    assert_no_temp_files(home.path());

    home.write(".claude.json", "{\n  \"keep\": true\n}\n");
    let file_only = ripseek_setup(
        project.path(),
        home.path(),
        &["setup", "--global", "--mcp", "--yes"],
        None,
    );
    assert!(file_only.status.success(), "{}", stderr(&file_only));
    let claude = read_json(&home.path().join(".claude.json"));
    assert_eq!(claude["keep"].as_bool(), Some(true));
    assert_valid_command(&claude["mcpServers"]["ripseek"]["command"]);
    assert_eq!(
        claude["mcpServers"]["ripseek"]["args"],
        json!(["serve", "--mcp", "--root", "."])
    );
    assert!(!home.path().join(".claude").exists());
    assert!(!home.path().join(".config").exists());
    assert!(!home.path().join(".gemini").exists());
    assert!(!home.path().join(".codex").exists());

    let opencode_home = TestDir::new();
    fs::create_dir_all(opencode_home.path().join(".config/opencode")).unwrap();
    let opencode_project = TestDir::new();
    let created = ripseek_setup(
        opencode_project.path(),
        opencode_home.path(),
        &["setup", "--global", "--mcp", "--yes"],
        None,
    );
    assert!(created.status.success(), "{}", stderr(&created));
    assert!(opencode_home
        .path()
        .join(".config/opencode/AGENTS.md")
        .exists());
    let opencode = read_json(&opencode_home.path().join(".config/opencode/opencode.json"));
    let command = opencode["mcp"]["ripseek"]["command"]
        .as_array()
        .expect("command array");
    assert_eq!(command.len(), 5);
    assert_valid_command(&command[0]);
    assert_eq!(command[1], "serve");
    assert_eq!(command[2], "--mcp");
    assert_eq!(command[3], "--root");
    assert_eq!(command[4], ".");
    assert!(!opencode_home.path().join(".claude").exists());
    assert!(!opencode_home.path().join(".claude.json").exists());
    assert!(!opencode_home.path().join(".gemini").exists());
    assert!(!opencode_home.path().join(".codex").exists());
    assert_no_temp_files(home.path());
    assert_no_temp_files(opencode_home.path());
}
