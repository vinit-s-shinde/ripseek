mod common;

use common::{json_lines, stderr, stdout, TestDir};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Sandbox {
    repo: PathBuf,
    home: PathBuf,
    global_config: PathBuf,
    ceiling: PathBuf,
}

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn sandbox(dir: &TestDir) -> Sandbox {
    let repo = dir.path().join("repo");
    let home = dir.path().join("home");
    fs::create_dir_all(&repo).expect("create repo directory");
    fs::create_dir_all(&home).expect("create fake home");
    let global_config = home.join("global.gitconfig");
    fs::write(&global_config, "").expect("write empty global git config");
    Sandbox {
        repo,
        home,
        global_config,
        ceiling: dir.path().to_path_buf(),
    }
}

fn apply_env(command: &mut Command, sandbox: &Sandbox) {
    command
        .current_dir(&sandbox.repo)
        .env("HOME", &sandbox.home)
        .env("USERPROFILE", &sandbox.home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &sandbox.global_config)
        .env("GIT_CEILING_DIRECTORIES", &sandbox.ceiling)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env_remove("XDG_CONFIG_HOME");
}

fn git(sandbox: &Sandbox, args: &[&str]) -> Output {
    let mut command = Command::new("git");
    apply_env(&mut command, sandbox);
    command.args(args).output().expect("run git")
}

fn git_ok(sandbox: &Sandbox, args: &[&str]) -> String {
    let output = git(sandbox, args);
    assert!(
        output.status.success(),
        "git {args:?} failed\nstdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    stdout(&output)
}

fn init_repo(sandbox: &Sandbox) {
    git_ok(sandbox, &["init", "--quiet"]);
    git_ok(sandbox, &["config", "core.autocrlf", "false"]);
    git_ok(sandbox, &["config", "commit.gpgsign", "false"]);
    git_ok(sandbox, &["config", "user.name", "Alice Example"]);
    git_ok(sandbox, &["config", "user.email", "alice@example.com"]);
}

fn write_repo(sandbox: &Sandbox, relative: &str, contents: &str) {
    let path = sandbox.repo.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent directory");
    }
    fs::write(path, contents).expect("write repo file");
}

fn commit(sandbox: &Sandbox, message: &str, name: &str, email: &str, date: &str) {
    git_ok(sandbox, &["add", "-A"]);
    let mut command = Command::new("git");
    apply_env(&mut command, sandbox);
    command
        .args(["commit", "--quiet", "-m", message])
        .env("GIT_AUTHOR_NAME", name)
        .env("GIT_AUTHOR_EMAIL", email)
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_NAME", name)
        .env("GIT_COMMITTER_EMAIL", email)
        .env("GIT_COMMITTER_DATE", date);
    let output = command.output().expect("run git commit");
    assert!(
        output.status.success(),
        "git commit failed\nstdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
}

fn ripseek_git(sandbox: &Sandbox, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ripseek"));
    apply_env(&mut command, sandbox);
    command.args(args).output().expect("run ripseek")
}

fn short_sha(sandbox: &Sandbox, revision: &str) -> String {
    git_ok(sandbox, &["rev-parse", revision])
        .trim()
        .chars()
        .take(7)
        .collect()
}

fn require_git() -> bool {
    if git_available() {
        true
    } else {
        eprintln!("skipping git integration test because `git` is not available");
        false
    }
}

#[test]
fn diff_shows_compact_unstaged_staged_stat_and_path_filtered_changes() {
    if !require_git() {
        return;
    }
    let dir = TestDir::new();
    let sandbox = sandbox(&dir);
    init_repo(&sandbox);
    write_repo(
        &sandbox,
        "src/app.rs",
        "fn main() {\n    let old_value = 1;\n    println!(\"old\");\n}\n",
    );
    write_repo(
        &sandbox,
        "src/other.rs",
        "pub fn other() {\n    let value = 1;\n}\n",
    );
    commit(
        &sandbox,
        "initial",
        "Alice Example",
        "alice@example.com",
        "2001-02-03T04:05:06Z",
    );

    write_repo(
        &sandbox,
        "src/app.rs",
        "fn main() {\n    let new_value = 2;\n    println!(\"new\");\n    let extra = 3;\n}\n",
    );
    write_repo(
        &sandbox,
        "src/other.rs",
        "pub fn other() {\n    let value = 2;\n}\n",
    );

    let unstaged = ripseek_git(&sandbox, &["diff"]);
    assert!(unstaged.status.success(), "stderr:\n{}", stderr(&unstaged));
    let out = stdout(&unstaged);
    assert!(out.contains("src/app.rs (+3 -2)"), "{out}");
    assert!(out.contains("src/other.rs (+1 -1)"), "{out}");
    assert!(out.contains("-    let old_value = 1;"), "{out}");
    assert!(out.contains("+    let new_value = 2;"), "{out}");
    assert!(out.contains("-    println!(\"old\");"), "{out}");
    assert!(out.contains("+    println!(\"new\");"), "{out}");
    assert!(out.contains("+    let extra = 3;"), "{out}");
    assert!(!out.contains("diff --git"), "{out}");
    assert!(!out.contains("index "), "{out}");
    assert!(!out.contains("--- a/"), "{out}");
    assert!(!out.contains("+++ b/"), "{out}");
    assert!(
        out.lines().all(|line| !line.starts_with(' ')),
        "context lines should be omitted:\n{out}"
    );

    let stat = ripseek_git(&sandbox, &["diff", "--stat"]);
    assert!(stat.status.success(), "stderr:\n{}", stderr(&stat));
    let stat_out = stdout(&stat);
    assert!(stat_out.contains("src/app.rs +3 -2"), "{stat_out}");
    assert!(stat_out.contains("src/other.rs +1 -1"), "{stat_out}");
    assert!(stat_out.contains("2 files changed, +4 -3"), "{stat_out}");
    assert!(!stat_out.contains("old_value"), "{stat_out}");
    assert!(!stat_out.contains("@@"), "{stat_out}");

    let filtered = ripseek_git(&sandbox, &["diff", "src/app.rs"]);
    assert!(filtered.status.success(), "stderr:\n{}", stderr(&filtered));
    let filtered_out = stdout(&filtered);
    assert!(
        filtered_out.contains("src/app.rs (+3 -2)"),
        "{filtered_out}"
    );
    assert!(!filtered_out.contains("src/other.rs"), "{filtered_out}");

    git_ok(&sandbox, &["add", "src/other.rs"]);

    let unstaged_after = ripseek_git(&sandbox, &["diff"]);
    assert!(unstaged_after.status.success());
    let unstaged_after_out = stdout(&unstaged_after);
    assert!(
        unstaged_after_out.contains("src/app.rs (+3 -2)"),
        "{unstaged_after_out}"
    );
    assert!(
        !unstaged_after_out.contains("src/other.rs"),
        "{unstaged_after_out}"
    );

    let staged = ripseek_git(&sandbox, &["diff", "--staged"]);
    assert!(staged.status.success(), "stderr:\n{}", stderr(&staged));
    let staged_out = stdout(&staged);
    assert!(staged_out.contains("src/other.rs (+1 -1)"), "{staged_out}");
    assert!(staged_out.contains("-    let value = 1;"), "{staged_out}");
    assert!(staged_out.contains("+    let value = 2;"), "{staged_out}");
    assert!(!staged_out.contains("src/app.rs"), "{staged_out}");

    let staged_stat = ripseek_git(&sandbox, &["diff", "--staged", "--stat"]);
    assert!(
        staged_stat.status.success(),
        "stderr:\n{}",
        stderr(&staged_stat)
    );
    let staged_stat_out = stdout(&staged_stat);
    assert!(
        staged_stat_out.contains("src/other.rs +1 -1"),
        "{staged_stat_out}"
    );
    assert!(
        staged_stat_out.contains("1 file changed, +1 -1"),
        "{staged_stat_out}"
    );
    assert!(!staged_stat_out.contains("src/app.rs"), "{staged_stat_out}");
    assert!(!staged_stat_out.contains("let value"), "{staged_stat_out}");
}

#[test]
fn diff_and_blame_fail_with_exit_two_outside_a_repository() {
    if !require_git() {
        return;
    }
    let dir = TestDir::new();
    let sandbox = sandbox(&dir);

    let diff = ripseek_git(&sandbox, &["diff"]);
    assert_eq!(diff.status.code(), Some(2));
    assert!(
        stderr(&diff).contains("not inside a git repository"),
        "{}",
        stderr(&diff)
    );

    let blame = ripseek_git(&sandbox, &["blame", "src/app.rs"]);
    assert_eq!(blame.status.code(), Some(2));
    assert!(
        stderr(&blame).contains("not inside a git repository"),
        "{}",
        stderr(&blame)
    );
}

#[test]
fn diff_is_empty_on_a_clean_repository() {
    if !require_git() {
        return;
    }
    let dir = TestDir::new();
    let sandbox = sandbox(&dir);
    init_repo(&sandbox);
    write_repo(&sandbox, "src/lib.rs", "pub fn clean() {}\n");
    commit(
        &sandbox,
        "clean",
        "Alice Example",
        "alice@example.com",
        "2001-02-03T04:05:06Z",
    );

    let diff = ripseek_git(&sandbox, &["diff"]);
    assert!(diff.status.success(), "stderr:\n{}", stderr(&diff));
    assert!(
        stdout(&diff).is_empty(),
        "expected empty diff:\n{}",
        stdout(&diff)
    );

    let stat = ripseek_git(&sandbox, &["diff", "--stat"]);
    assert!(stat.status.success(), "stderr:\n{}", stderr(&stat));
    assert!(
        stdout(&stat).is_empty(),
        "expected empty diff stat:\n{}",
        stdout(&stat)
    );
}

#[test]
fn blame_reports_compact_ownership_ranges_and_json() {
    if !require_git() {
        return;
    }
    let dir = TestDir::new();
    let sandbox = sandbox(&dir);
    init_repo(&sandbox);
    write_repo(
        &sandbox,
        "src/story.rs",
        "line one by alice\nline two by alice\n",
    );
    commit(
        &sandbox,
        "alice commit",
        "Alice Example",
        "alice@example.com",
        "2001-02-03T04:05:06Z",
    );
    let alice_sha = short_sha(&sandbox, "HEAD");

    write_repo(
        &sandbox,
        "src/story.rs",
        "line one by alice\nline two changed by bob\nline three added by bob\n",
    );
    commit(
        &sandbox,
        "bob commit",
        "Bob Builder",
        "bob@example.com",
        "2002-03-04T05:06:07Z",
    );
    let bob_sha = short_sha(&sandbox, "HEAD");
    assert_ne!(alice_sha, bob_sha);

    let text = ripseek_git(&sandbox, &["blame", "src/story.rs"]);
    assert!(text.status.success(), "stderr:\n{}", stderr(&text));
    let out = stdout(&text);
    assert!(
        out.contains(&format!(
            "{alice_sha} 2001-02-03 Alice Example src/story.rs:1: line one by alice"
        )),
        "{out}"
    );
    assert!(
        out.contains(&format!(
            "{bob_sha} 2002-03-04 Bob Builder src/story.rs:2: line two changed by bob"
        )),
        "{out}"
    );
    assert!(
        out.contains(&format!(
            "{bob_sha} 2002-03-04 Bob Builder src/story.rs:3: line three added by bob"
        )),
        "{out}"
    );
    assert_eq!(out.lines().count(), 3, "{out}");

    let range = ripseek_git(&sandbox, &["blame", "src/story.rs:2-3"]);
    assert!(range.status.success(), "stderr:\n{}", stderr(&range));
    let range_out = stdout(&range);
    assert!(!range_out.contains("line one by alice"), "{range_out}");
    assert!(
        range_out.contains("src/story.rs:2: line two changed by bob"),
        "{range_out}"
    );
    assert!(
        range_out.contains("src/story.rs:3: line three added by bob"),
        "{range_out}"
    );
    assert_eq!(range_out.lines().count(), 2, "{range_out}");

    let single = ripseek_git(&sandbox, &["blame", "src/story.rs:1"]);
    assert!(single.status.success(), "stderr:\n{}", stderr(&single));
    let single_out = stdout(&single);
    assert!(
        single_out.contains("src/story.rs:1: line one by alice"),
        "{single_out}"
    );
    assert!(!single_out.contains("line two"), "{single_out}");
    assert_eq!(single_out.lines().count(), 1, "{single_out}");

    let json = ripseek_git(&sandbox, &["blame", "src/story.rs", "--json"]);
    assert!(json.status.success(), "stderr:\n{}", stderr(&json));
    assert!(stderr(&json).is_empty(), "{}", stderr(&json));
    let records = json_lines(&json);
    assert_eq!(records.len(), 3, "{records:?}");
    assert_eq!(records[0]["type"], "blame");
    assert_eq!(records[0]["path"], "src/story.rs");
    assert_eq!(records[0]["line"], 1);
    assert_eq!(records[0]["sha"], alice_sha);
    assert_eq!(records[0]["author"], "Alice Example");
    assert_eq!(records[0]["date"], "2001-02-03");
    assert_eq!(records[0]["text"], "line one by alice");
    assert_eq!(records[1]["line"], 2);
    assert_eq!(records[1]["sha"], bob_sha);
    assert_eq!(records[1]["author"], "Bob Builder");
    assert_eq!(records[1]["date"], "2002-03-04");
    assert_eq!(records[1]["text"], "line two changed by bob");
    assert_eq!(records[2]["line"], 3);
    assert_eq!(records[2]["sha"], bob_sha);
    assert_eq!(records[2]["text"], "line three added by bob");

    let json_range = ripseek_git(&sandbox, &["blame", "src/story.rs:2-3", "--json"]);
    assert!(
        json_range.status.success(),
        "stderr:\n{}",
        stderr(&json_range)
    );
    let range_records = json_lines(&json_range);
    assert_eq!(range_records.len(), 2, "{range_records:?}");
    assert_eq!(range_records[0]["line"], 2);
    assert_eq!(range_records[1]["line"], 3);
}

#[test]
fn blame_rejects_bad_ranges_and_missing_files_with_exit_two() {
    if !require_git() {
        return;
    }
    let dir = TestDir::new();
    let sandbox = sandbox(&dir);
    init_repo(&sandbox);
    write_repo(&sandbox, "src/story.rs", "only line\n");
    commit(
        &sandbox,
        "initial",
        "Alice Example",
        "alice@example.com",
        "2001-02-03T04:05:06Z",
    );

    for bad in ["src/story.rs:0-2", "src/story.rs:3-1", "src/story.rs:1-"] {
        let output = ripseek_git(&sandbox, &["blame", bad]);
        assert_eq!(output.status.code(), Some(2), "{bad}: {}", stdout(&output));
        assert!(
            stderr(&output).contains("invalid line range"),
            "{bad}: {}",
            stderr(&output)
        );
    }

    let missing = ripseek_git(&sandbox, &["blame", "src/missing.rs"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("git blame failed"),
        "{}",
        stderr(&missing)
    );
}
