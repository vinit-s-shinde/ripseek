mod common;

use common::{stderr, stdout, TestDir};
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
