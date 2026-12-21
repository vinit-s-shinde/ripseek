//! `ripseek setup`: safely configure installed AI coding agents to use ripseek.

use crate::cli::SetupArgs;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Start marker wrapping the managed ripseek instruction block.
pub const START_MARKER: &str = "<!-- ripseek:start -->";
/// End marker wrapping the managed ripseek instruction block.
pub const END_MARKER: &str = "<!-- ripseek:end -->";

const INSTRUCTION_LINES: &[&str] = &[
    "## Code & File Search (ripseek)",
    "",
    "The `ripseek` CLI is installed on `PATH`. Use it instead of `findstr`,",
    "`grep`, `Select-String`, `Get-ChildItem -Recurse`, or directory-listing shell",
    "commands for code search, file discovery, structure maps, and batch reads.",
    "",
    "### Quick setup (do this first)",
    "",
    "- If you have not run setup yet, run `ripseek setup --project` once to install",
    "  these instructions into this repository's `AGENTS.md`, or `ripseek setup`",
    "  to configure your global agent directories.",
    "- Then register the warm native MCP server: `ripseek serve --mcp --root .`",
    "  (one instance per repository). After setup, prefer MCP `search`/`read`/`map`/`sym`/`edit`",
    "  over shell greps and full-file reads — ripseek tools are available automatically.",
    "- `err` and `setup` remain CLI-only; all other tools (`search`, `read`, `map`, `sym`, `edit`,",
    "  `impact`, `pack`, `index`, `diff`, `blame`, `memory`, `report`, `undo`) work over MCP.",
    "",
    "### Search",
    "",
    "- Regex search (smart-case by default): `ripseek -a \"<pattern>\" <path>`",
    "- Literal string (fastest): `ripseek -a -F \"<text>\" <path>`",
    "- Multiple files or directories: `ripseek -a \"<pattern>\" <file1> <file2>` (directories also work)",
    "- Filter by extension or type: `ripseek -a -e rs \"<pattern>\" .` / `ripseek -a -t rust \"<pattern>\" .`",
    "- Search file names: `ripseek -a -f \"<name>\" .`",
    "- List matching files only: `ripseek -a -l \"<pattern>\" .`",
    "- Count matching lines per file: `ripseek -a -c \"<pattern>\" .`",
    "- Exact text with context: `ripseek -a -F -C 2 \"<text>\" .`",
    "- Cap output: add `--max-tokens 4000` (or `-m 50` for a stricter result cap).",
    "- Shape results: add `--shape` to attach enclosing symbols and group test/mock/generated hits, or `--dedup` to collapse near-duplicate snippets into one canonical hit plus similar locations.",
    "",
    "### Subcommands",
    "",
    "- Structure map (tree-sitter, no function bodies): `ripseek map <path> --max-lines 120 [--max-per-file N]` (0 = unlimited; alias `--max-symbols-per-file`; keeps one large file from crowding out the rest)",
    "- Batch read files/ranges (1-indexed inclusive): `ripseek read src/main.rs:1-40 Cargo.toml`",
    "- Read a line window (never fall back to `Get-Content <file> | Select-Object -Skip <N> -First <N>`): `ripseek read <file> --skip <N> --limit <N>` (aliases `--offset`/`--first`), `ripseek read <file> --lines <START-END>` (also `START..END`), or `ripseek read <file>:<START>-<END>`. Output includes line numbers and a `-- lines X-Y of TOTAL --` footer.",
    "- Fetch one symbol definition (signature + body, or `--signature-only`): `ripseek sym <NAME> [PATH] [--json]`",
    "- Atomic edits: `ripseek edit --patch-file edits.json` or pipe JSON via",
    "  `ripseek edit --stdin` with `[{\"file\":\"...\",\"search\":\"...\",\"replace\":\"...\"}]`",
    "  (search must match uniquely).",
    "- Condense errors: `ripseek err -- cargo check --all-targets`",
    "- Compact git context: `ripseek diff [PATH] [--staged] [--stat]` and `ripseek blame <PATH>[:START-END] [--json]`",
    "- Warm MCP stdio server (13 tools; paths confined to `--root`): `ripseek serve --mcp --root .`",
    "- Bug report draft (prints to stdout only, never posts): `ripseek report --command \"<cmd>\" --error \"<error>\" [--notes \"<context>\"] [--json]`",
    "",
    "### Choosing features by project size",
    "",
    "Start lightweight, graduate to index-backed features as the project grows:",
    "",
    "Lightweight / fast (no index needed — run immediately):",
    "- `ripseek map <path> --max-lines 120` — structural outline without function bodies; add `--max-per-file N` for balanced multi-file outlines.",
    "- `ripseek sym <NAME>` — exact symbol span lookup.",
    "- `ripseek -a -F \"<literal>\" <path>` — bounded literal search with `--max-tokens`.",
    "- `ripseek read <file>:<START>-<END>` — targeted line slices instead of whole-file reads.",
    "",
    "Complex / large projects (setup first, then index-backed):",
    "1. `ripseek setup --project` — installs agent instructions.",
    "2. `ripseek index .` — builds `.ripseek/index.bin` in parallel (zero-copy CSR call graph, incremental by SHA-256, best-effort `.stamp`/`.meta` sidecars).",
    "3. `ripseek impact <SYMBOL>` — Heat Kernel blast-radius analysis.",
    "4. `ripseek pack --query \"<text>\" --max-tokens N` — QUBO/greedy context packing under a token budget.",
    "5. `ripseek memory [add|list|check]` — scoped project facts and rules.",
    "6. `ripseek read --session <ID> --delta` — unchanged stubs for repeated reads.",
    "",
    "`impact` and `pack` require a prebuilt index — call `index` first (or the MCP `index` tool).",
    "Once a fresh `.ripseek/index.bin` exists, `sym`, `map`, `search --shape`, and `edit` reuse it automatically and silently fall back to disk parsing if it is missing, stale, corrupt, or out of scope. Nothing is indexed implicitly.",
    "Rebuild only when files change; unchanged files are reused by SHA-256 content hash.",
    "",
    "### Rules",
    "",
    "- Pass multiple files or directories to one `ripseek` search call (`ripseek -a \"<pattern>\" <file1> <file2>`) instead of running separate searches.",
    "- Use `--` before a literal subcommand word (`map`, `read`, `sym`, `edit`, `err`, `diff`, `blame`, `report`, `serve`) or a pattern starting with `-`.",
    "- Over MCP, paths are workspace-relative and confined to `--root`; `impact`/`pack` use the warm index mapping (shared with indexed `sym`/`map`/`search --shape`/`edit`) and never auto-build it (call the `index` tool first). Use `edit` for atomic checkpointed changes and `undo` to restore.",
    "- Exit code `0` includes zero matches; inspect stdout or JSON records instead of treating empty output as an error.",
    "- Exit code `2` means invalid arguments, a missing read target, a missing/non-repo git context (for `diff`/`blame`), or (for `edit`) a conflict that aborted the whole batch.",
    "- If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically.",
];

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Global,
    Project,
}

#[derive(Debug, Clone)]
struct Target {
    agent: &'static str,
    path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    Create,
    Update,
    Unchanged,
}

struct PlannedChange {
    agent: &'static str,
    path: PathBuf,
    action: ActionKind,
    updated: String,
    permissions: Option<fs::Permissions>,
}

struct StagedWrite {
    temp: PathBuf,
    target: PathBuf,
}

/// Entry point for `ripseek setup`.
pub fn run(args: SetupArgs) -> Result<(), String> {
    let mode = if args.project {
        Mode::Project
    } else {
        Mode::Global
    };

    let targets = match mode {
        Mode::Global => {
            let home = home_dir()?;
            let targets = detect_global_targets(&home);
            if targets.is_empty() {
                println!(
                    "No installed AI agent configuration directories found under {}; nothing to do.",
                    home.display()
                );
                return Ok(());
            }
            targets
        }
        Mode::Project => vec![project_target()?],
    };

    let plan = build_plan(&targets)?;

    if args.dry_run {
        print_plan(&plan, true);
        return Ok(());
    }

    let changed = plan
        .iter()
        .filter(|change| change.action != ActionKind::Unchanged)
        .count();

    if changed > 0 && !args.yes {
        println!("ripseek setup will modify {changed} file(s):");
        for change in &plan {
            match change.action {
                ActionKind::Create => {
                    println!("  create {} ({})", change.path.display(), change.agent)
                }
                ActionKind::Update => {
                    println!("  update {} ({})", change.path.display(), change.agent)
                }
                ActionKind::Unchanged => {}
            }
        }
        print!("Proceed? [y/N] ");
        io::stdout()
            .flush()
            .map_err(|err| format!("failed to flush prompt: {err}"))?;
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|err| format!("failed to read confirmation: {err}"))?;
        let answer = answer.trim().to_ascii_lowercase();
        if answer != "y" && answer != "yes" {
            println!("Aborted; no files were modified.");
            return Ok(());
        }
    }

    apply_plan(&plan)?;
    print_plan(&plan, false);
    Ok(())
}

#[cfg(windows)]
fn home_dir() -> Result<PathBuf, String> {
    for key in ["USERPROFILE", "HOME"] {
        if let Some(value) = env::var_os(key) {
            if !value.is_empty() {
                return Ok(PathBuf::from(value));
            }
        }
    }
    Err("could not determine home directory: set USERPROFILE or HOME".to_string())
}

#[cfg(not(windows))]
fn home_dir() -> Result<PathBuf, String> {
    for key in ["HOME", "USERPROFILE"] {
        if let Some(value) = env::var_os(key) {
            if !value.is_empty() {
                return Ok(PathBuf::from(value));
            }
        }
    }
    Err("could not determine home directory: set HOME or USERPROFILE".to_string())
}

/// Detect agent config files only inside directories that already exist.
/// This never creates directories for tools that are not installed.
fn detect_global_targets(home: &Path) -> Vec<Target> {
    let candidates = [
        ("Claude Code", home.join(".claude"), "CLAUDE.md"),
        (
            "OpenCode",
            home.join(".config").join("opencode"),
            "AGENTS.md",
        ),
        (
            "Gemini CLI / Antigravity",
            home.join(".gemini"),
            "GEMINI.md",
        ),
        ("Codex CLI", home.join(".codex"), "AGENTS.md"),
    ];

    candidates
        .into_iter()
        .filter(|(_, dir, _)| dir.is_dir())
        .map(|(agent, dir, file)| Target {
            agent,
            path: dir.join(file),
        })
        .collect()
}

fn project_target() -> Result<Target, String> {
    let cwd = env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    Ok(Target {
        agent: "Project",
        path: cwd.join("AGENTS.md"),
    })
}

fn build_plan(targets: &[Target]) -> Result<Vec<PlannedChange>, String> {
    let mut plan = Vec::with_capacity(targets.len());
    for target in targets {
        let change = plan_target(target)?;
        plan.push(change);
    }
    Ok(plan)
}

fn plan_target(target: &Target) -> Result<PlannedChange, String> {
    if target.path.exists() {
        if target.path.is_dir() {
            return Err(format!(
                "{} is a directory; refusing to modify it",
                target.path.display()
            ));
        }
        let existing = fs::read_to_string(&target.path).map_err(|err| {
            format!(
                "failed to read {}: {err} (refusing to modify non-UTF-8 files)",
                target.path.display()
            )
        })?;
        let updated = update_contents(Some(&existing))?;
        let action = if updated == existing {
            ActionKind::Unchanged
        } else {
            ActionKind::Update
        };
        let permissions = fs::metadata(&target.path)
            .ok()
            .map(|metadata| metadata.permissions());
        Ok(PlannedChange {
            agent: target.agent,
            path: target.path.clone(),
            action,
            updated,
            permissions,
        })
    } else {
        let parent = target
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if !parent.is_dir() {
            return Err(format!(
                "parent directory {} does not exist; refusing to create directories",
                parent.display()
            ));
        }
        let updated = update_contents(None)?;
        Ok(PlannedChange {
            agent: target.agent,
            path: target.path.clone(),
            action: ActionKind::Create,
            updated,
            permissions: None,
        })
    }
}

fn print_plan(plan: &[PlannedChange], dry_run: bool) {
    if dry_run {
        println!("Dry run: no files will be modified.");
    }
    for change in plan {
        let verb = match change.action {
            ActionKind::Create if dry_run => "would create",
            ActionKind::Update if dry_run => "would update",
            ActionKind::Create => "created",
            ActionKind::Update => "updated",
            ActionKind::Unchanged => "unchanged",
        };
        println!("{verb} {} ({})", change.path.display(), change.agent);
        if dry_run && change.action != ActionKind::Unchanged {
            print!("{}", change.updated);
            if !change.updated.ends_with('\n') {
                println!();
            }
        }
    }
    let created = plan
        .iter()
        .filter(|change| change.action == ActionKind::Create)
        .count();
    let updated = plan
        .iter()
        .filter(|change| change.action == ActionKind::Update)
        .count();
    let unchanged = plan
        .iter()
        .filter(|change| change.action == ActionKind::Unchanged)
        .count();
    if dry_run {
        println!(
            "Dry run complete: {created} file(s) would be created, {updated} updated, {unchanged} unchanged."
        );
    } else {
        println!(
            "Setup complete: {created} file(s) created, {updated} updated, {unchanged} unchanged."
        );
    }
}

fn apply_plan(plan: &[PlannedChange]) -> Result<(), String> {
    let mut staged = Vec::new();
    for change in plan {
        if change.action == ActionKind::Unchanged {
            continue;
        }
        match stage_write(&change.path, &change.updated, change.permissions.as_ref()) {
            Ok(write) => staged.push(write),
            Err(err) => {
                cleanup_staged(&staged);
                return Err(err);
            }
        }
    }

    for (index, write) in staged.iter().enumerate() {
        if let Err(err) = fs::rename(&write.temp, &write.target) {
            for remaining in &staged[index..] {
                let _ = fs::remove_file(&remaining.temp);
            }
            return Err(format!(
                "failed to replace {}: {err}",
                write.target.display()
            ));
        }
    }
    Ok(())
}

fn cleanup_staged(staged: &[StagedWrite]) {
    for write in staged {
        let _ = fs::remove_file(&write.temp);
    }
}

fn stage_write(
    target: &Path,
    contents: &str,
    permissions: Option<&fs::Permissions>,
) -> Result<StagedWrite, String> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid target path: {}", target.display()))?;

    let mut last_error = None;
    for _ in 0..100 {
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(
            ".{file_name}.ripseek-{}-{nonce}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(mut file) => {
                let write_result = (|| -> io::Result<()> {
                    file.write_all(contents.as_bytes())?;
                    file.flush()?;
                    file.sync_all()?;
                    if let Some(permissions) = permissions {
                        fs::set_permissions(&temp_path, permissions.clone())?;
                    }
                    Ok(())
                })();
                if let Err(err) = write_result {
                    let _ = fs::remove_file(&temp_path);
                    return Err(format!(
                        "failed to write temporary file for {}: {err}",
                        target.display()
                    ));
                }
                // Close the handle before renaming, especially on Windows.
                drop(file);
                return Ok(StagedWrite {
                    temp: temp_path,
                    target: target.to_path_buf(),
                });
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
            }
            Err(err) => {
                return Err(format!(
                    "failed to create temporary file for {}: {err}",
                    target.display()
                ));
            }
        }
    }
    Err(format!(
        "failed to create a unique temporary file for {}: {}",
        target.display(),
        last_error.map(|err| err.to_string()).unwrap_or_default()
    ))
}

fn detect_eol(content: &str) -> &'static str {
    let bytes = content.as_bytes();
    let mut crlf = 0usize;
    let mut lf = 0usize;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            if index > 0 && bytes[index - 1] == b'\r' {
                crlf += 1;
            } else {
                lf += 1;
            }
        }
    }
    if crlf > lf {
        "\r\n"
    } else {
        "\n"
    }
}

fn render_block(eol: &str) -> String {
    let mut block = String::new();
    block.push_str(START_MARKER);
    block.push_str(eol);
    for line in INSTRUCTION_LINES {
        block.push_str(line);
        block.push_str(eol);
    }
    block.push_str(END_MARKER);
    block
}

fn ends_with_blank_line(content: &str) -> bool {
    let Some(stripped) = content
        .strip_suffix("\r\n")
        .or_else(|| content.strip_suffix('\n'))
    else {
        return false;
    };
    stripped.ends_with('\n')
}

/// Compute the new file contents for a target.
///
/// - `None` means the file does not exist yet.
/// - An existing file with both markers has only the marker span replaced.
/// - An existing file without markers gets the block appended after a blank line.
pub fn update_contents(existing: Option<&str>) -> Result<String, String> {
    match existing {
        None => {
            let block = render_block("\n");
            Ok(format!("{block}\n"))
        }
        Some(content) => {
            let start_count = content.matches(START_MARKER).count();
            let end_count = content.matches(END_MARKER).count();

            if start_count == 0 && end_count == 0 {
                let eol = detect_eol(content);
                let block = render_block(eol);
                if content.is_empty() {
                    return Ok(format!("{block}{eol}"));
                }
                let mut updated = String::with_capacity(content.len() + block.len() + 4);
                updated.push_str(content);
                if !ends_with_blank_line(content) {
                    if !content.ends_with('\n') {
                        updated.push_str(eol);
                    }
                    updated.push_str(eol);
                }
                updated.push_str(&block);
                updated.push_str(eol);
                return Ok(updated);
            }

            if start_count != 1 || end_count != 1 {
                return Err(format!(
                    "malformed ripseek markers: expected exactly one '{START_MARKER}' and one '{END_MARKER}'; refusing to modify"
                ));
            }

            let start = content
                .find(START_MARKER)
                .expect("marker count checked above");
            let end = content
                .find(END_MARKER)
                .expect("marker count checked above");
            if end < start + START_MARKER.len() {
                return Err(format!(
                    "malformed ripseek markers: '{END_MARKER}' appears before '{START_MARKER}'; refusing to modify"
                ));
            }

            let eol = detect_eol(content);
            let block = render_block(eol);
            let suffix = &content[end + END_MARKER.len()..];
            let mut updated = String::with_capacity(start + block.len() + suffix.len());
            updated.push_str(&content[..start]);
            updated.push_str(&block);
            updated.push_str(suffix);
            Ok(updated)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_new_file_with_marker_block() {
        let content = update_contents(None).expect("create");
        assert!(content.starts_with(START_MARKER));
        assert!(content.contains("## Code & File Search (ripseek)"));
        assert!(content.ends_with(&format!("{END_MARKER}\n")));
        assert_eq!(content.matches(START_MARKER).count(), 1);
        assert_eq!(content.matches(END_MARKER).count(), 1);
    }

    #[test]
    fn appends_with_blank_line_and_preserves_content() {
        let existing = "# My rules\n\nUse tabs.\n";
        let updated = update_contents(Some(existing)).expect("append");
        assert!(updated.starts_with(existing));
        assert!(
            updated.starts_with("# My rules\n\nUse tabs.\n\n<!-- ripseek:start -->"),
            "{updated}"
        );
        assert_eq!(updated.matches(START_MARKER).count(), 1);

        let no_trailing_newline = update_contents(Some("keep me")).expect("append");
        assert!(
            no_trailing_newline.starts_with("keep me\n\n<!-- ripseek:start -->"),
            "{no_trailing_newline}"
        );

        let already_separated = update_contents(Some("keep me\n\n")).expect("append");
        assert!(
            already_separated.starts_with("keep me\n\n<!-- ripseek:start -->"),
            "{already_separated}"
        );
    }

    #[test]
    fn replaces_only_marker_span_and_is_idempotent() {
        let existing =
            format!("# Header\n\nBefore\n{START_MARKER}\nold instructions\n{END_MARKER}\nAfter\n");
        let updated = update_contents(Some(&existing)).expect("update");
        assert!(updated.starts_with("# Header\n\nBefore\n<!-- ripseek:start -->\n"));
        assert!(updated.ends_with("<!-- ripseek:end -->\nAfter\n"));
        assert!(!updated.contains("old instructions"));
        assert!(updated.contains("## Code & File Search (ripseek)"));
        assert_eq!(updated.matches(START_MARKER).count(), 1);
        assert_eq!(updated.matches(END_MARKER).count(), 1);

        let second = update_contents(Some(&updated)).expect("idempotent");
        assert_eq!(updated, second);
    }

    #[test]
    fn preserves_crlf_line_endings() {
        let existing =
            format!("# Header\r\n\r\nBefore\r\n{START_MARKER}\r\nold\r\n{END_MARKER}\r\nAfter\r\n");
        let updated = update_contents(Some(&existing)).expect("crlf update");
        assert!(updated.starts_with("# Header\r\n\r\nBefore\r\n<!-- ripseek:start -->\r\n"));
        assert!(updated.ends_with("<!-- ripseek:end -->\r\nAfter\r\n"));
        assert!(updated.contains("\r\n## Code & File Search (ripseek)\r\n"));
        assert!(!updated.contains("old\r\n"));

        let appended = update_contents(Some("hello\r\n")).expect("crlf append");
        assert!(
            appended.starts_with("hello\r\n\r\n<!-- ripseek:start -->\r\n"),
            "{appended:?}"
        );
        assert!(appended.ends_with("<!-- ripseek:end -->\r\n"));
        assert!(!appended.contains("\n") || !appended.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn refuses_malformed_markers() {
        let only_start = format!("user\n{START_MARKER}\nbody\n");
        assert!(update_contents(Some(&only_start)).is_err());

        let reversed = format!("user\n{END_MARKER}\nbody\n{START_MARKER}\n");
        assert!(update_contents(Some(&reversed)).is_err());

        let duplicated =
            format!("{START_MARKER}\na\n{END_MARKER}\n{START_MARKER}\nb\n{END_MARKER}\n");
        assert!(update_contents(Some(&duplicated)).is_err());
    }

    #[test]
    fn detect_global_targets_skips_missing_directories() {
        let dir = std::env::temp_dir().join(format!(
            "ripseek-setup-unit-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".claude")).expect("create .claude");
        fs::create_dir_all(dir.join(".config/opencode")).expect("create opencode");

        let targets = detect_global_targets(&dir);
        let names: Vec<_> = targets
            .iter()
            .map(|target| {
                target
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["CLAUDE.md", "AGENTS.md"]);
        assert!(targets
            .iter()
            .all(|target| target.path.parent().unwrap().is_dir()));
        assert!(!dir.join(".gemini").exists());
        assert!(!dir.join(".codex").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
