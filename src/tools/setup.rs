//! `ripseek setup`: safely configure installed AI coding agents to use ripseek.

use crate::cli::SetupArgs;
use serde_json::{json, Map, Value};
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
    "- Optional AST packs: inspect `ripseek lang list` offline. Install explicitly with `ripseek lang install <id>` and retry the tool. Project code stays local.",
    "- Built-in AST languages: Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP. C headers (`.h`) use the C grammar.",
    "- Structure map (tree-sitter, no function bodies): `ripseek map <path> --max-lines 120 [--max-per-file N]` (0 = unlimited; alias `--max-symbols-per-file`; keeps one large file from crowding out the rest)",
    "- Batch read files/ranges (1-indexed inclusive): `ripseek read src/main.rs:1-40 Cargo.toml`",
    "- Read a line window (never fall back to `Get-Content <file> | Select-Object -Skip <N> -First <N>`): `ripseek read <file> --skip <N> --limit <N>` (aliases `--offset`/`--first`), `ripseek read <file> --lines <START-END>` (also `START..END`), or `ripseek read <file>:<START>-<END>`. Output includes line numbers and a `-- lines X-Y of TOTAL --` footer.",
    "- Fetch one or more symbol definitions (signature + body, or `--signature-only`): `ripseek sym <NAME>... [PATH] [--json]` (use `--path PATH` to disambiguate)",
    "- Atomic edits: `ripseek edit --patch-file edits.json` or pipe JSON via",
    "  `ripseek edit --stdin` with `[{\"file\":\"...\",\"search\":\"...\",\"replace\":\"...\"}]`",
    "  (search must match uniquely).",
    "- Condense errors: `ripseek err -- cargo check --all-targets`",
    "- Compact git context: `ripseek diff [PATH] [--staged] [--stat]` and `ripseek blame <PATH>[:START-END] [--json]`",
    "- Warm MCP stdio server (13 tools; paths confined to `--root`): `ripseek serve --mcp --root .`",
    "- Bug report draft (prints to stdout only, never posts): `ripseek report --command \"<cmd>\" --error \"<error>\" [--notes \"<context>\"] [--json]`; use for ripseek defects, not ordinary usage or input errors.",
    "",
    "### Choosing features by project size",
    "",
    "Start lightweight, graduate to index-backed features as the project grows:",
    "",
    "Lightweight / fast (no index needed — run immediately):",
    "- `ripseek map <path> --max-lines 120` — structural outline without function bodies; add `--max-per-file N` for balanced multi-file outlines.",
    "- `ripseek sym <NAME1> <NAME2>...` — batch exact symbol lookups.",
    "- `ripseek pack --query \"<text>\" --max-tokens N` — keyword/AST context packing; uses an index when fresh but does not require one.",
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
    "`impact` requires a prebuilt index — call `index` first (or the MCP `index` tool). `pack` uses its heat-kernel graph path when a fresh index exists and otherwise falls back to keyword and tree-sitter scoring from disk.",
    "Once a fresh `.ripseek/index.bin` exists, `sym`, `map`, `search --shape`, and `edit` reuse it automatically and silently fall back to disk parsing if it is missing, stale, corrupt, or out of scope. Nothing is indexed implicitly.",
    "Rebuild only when files change; unchanged files are reused by SHA-256 content hash.",
    "",
    "### Rules",
    "",
    "- Pass multiple files or directories to one `ripseek` search call (`ripseek -a \"<pattern>\" <file1> <file2>`) instead of running separate searches.",
    "- Use `--` before a literal subcommand word (`map`, `read`, `sym`, `edit`, `err`, `diff`, `blame`, `report`, `serve`) or a pattern starting with `-`.",
    "- Over MCP, paths are workspace-relative and confined to `--root`; `impact` requires the index, while `pack` uses a fresh warm mapping or falls back to disk AST parsing without building one. `sym` remains a single-name tool. Use `edit` for atomic checkpointed changes and `undo` to restore.",
    "- Exit code `0` includes zero matches; inspect stdout or JSON records instead of treating empty output as an error.",
    "- Exit code `2` means invalid arguments, a missing read target, a missing/non-repo git context (for `diff`/`blame`), or (for `edit`) a conflict that aborted the whole batch.",
    "- For ripseek panics, broken `--json`, wrong AST match/edit, severe slowdowns, or MCP parameter deserialization/contract errors, prepare a redacted `ripseek report` draft and show it to the human. Submit through the available GitHub issue tool or `gh issue create` only after explicit approval; do not report routine usage/input errors as bugs.",
    "- If the user suggests a feature but does not ask you to implement it, ask whether they want a GitHub feature-request issue drafted. Show the draft for approval, then submit it with the available GitHub issue tool or `gh issue create` only after explicit permission. Never create issues automatically or use the bug-report command for feature requests. If they ask for implementation, implement it instead of interrupting with an issue prompt.",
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
enum McpSchema {
    /// Standard `mcpServers` object used by Claude Code and generic MCP hosts.
    McpServers,
    /// OpenCode `mcp` object with array-form command.
    OpenCode,
}

impl McpSchema {
    fn root_key(self) -> &'static str {
        match self {
            McpSchema::McpServers => "mcpServers",
            McpSchema::OpenCode => "mcp",
        }
    }
}

#[derive(Debug, Clone)]
struct McpTarget {
    agent: &'static str,
    path: PathBuf,
    schema: McpSchema,
    create_if_missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    Create,
    Update,
    Unchanged,
    Skip,
}

struct PlannedChange {
    agent: &'static str,
    path: PathBuf,
    action: ActionKind,
    updated: String,
    permissions: Option<fs::Permissions>,
    warning: Option<String>,
}

struct MergeResult {
    rendered: String,
    changed: bool,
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

    let mut targets: Vec<Target> = Vec::new();
    let mut mcp_targets: Vec<McpTarget> = Vec::new();
    let mut mcp_hints: Vec<String> = Vec::new();
    let mut mcp_root: Option<String> = None;

    match mode {
        Mode::Global => {
            let home = home_dir()?;
            targets = detect_global_targets(&home);
            if args.mcp {
                mcp_targets = detect_global_mcp_targets(&home);
                mcp_hints = unsupported_mcp_hints(&home);
                mcp_root = Some(".".to_string());
            }
            if targets.is_empty() && mcp_targets.is_empty() {
                println!(
                    "No installed AI agent configuration directories found under {}; nothing to do.",
                    home.display()
                );
                return Ok(());
            }
        }
        Mode::Project => {
            targets.push(project_target()?);
            if args.mcp {
                let cwd = env::current_dir()
                    .map_err(|err| format!("failed to determine current directory: {err}"))?;
                let canonical_root = fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
                mcp_targets.push(McpTarget {
                    agent: "MCP",
                    path: cwd.join(".mcp.json"),
                    schema: McpSchema::McpServers,
                    create_if_missing: true,
                });
                let opencode = cwd.join("opencode.json");
                if opencode.exists() {
                    mcp_targets.push(McpTarget {
                        agent: "OpenCode MCP",
                        path: opencode,
                        schema: McpSchema::OpenCode,
                        create_if_missing: false,
                    });
                }
                mcp_root = Some(canonical_root.to_string_lossy().into_owned());
            }
        }
    }

    let mut plan = if targets.is_empty() {
        Vec::new()
    } else {
        build_plan(&targets)?
    };

    if !mcp_targets.is_empty() {
        let command = resolve_ripseek_command();
        let root = mcp_root.as_deref().unwrap_or(".");
        for target in &mcp_targets {
            plan.push(plan_mcp_target(target, &command, root));
        }
    }

    if args.dry_run {
        print_plan(&plan, true);
        print_hints(&mcp_hints);
        return Ok(());
    }

    let changed = plan
        .iter()
        .filter(|change| matches!(change.action, ActionKind::Create | ActionKind::Update))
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
                ActionKind::Unchanged | ActionKind::Skip => {}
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
    print_hints(&mcp_hints);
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

/// Detect supported global JSON MCP configs only for hosts that are already
/// installed. This never creates host directories.
fn detect_global_mcp_targets(home: &Path) -> Vec<McpTarget> {
    let mut targets = Vec::new();

    let opencode_dir = home.join(".config").join("opencode");
    if opencode_dir.is_dir() {
        targets.push(McpTarget {
            agent: "OpenCode MCP",
            path: opencode_dir.join("opencode.json"),
            schema: McpSchema::OpenCode,
            create_if_missing: true,
        });
    }

    let claude_json = home.join(".claude.json");
    let claude_dir = home.join(".claude");
    let claude_mcp = claude_dir.join("mcp.json");
    let has_claude_json = claude_json.is_file();
    let has_claude_mcp = claude_mcp.is_file();
    if has_claude_json {
        targets.push(McpTarget {
            agent: "Claude Code MCP",
            path: claude_json,
            schema: McpSchema::McpServers,
            create_if_missing: false,
        });
    }
    if has_claude_mcp {
        targets.push(McpTarget {
            agent: "Claude Code MCP",
            path: claude_mcp.clone(),
            schema: McpSchema::McpServers,
            create_if_missing: false,
        });
    }
    if !has_claude_json && !has_claude_mcp && claude_dir.is_dir() {
        targets.push(McpTarget {
            agent: "Claude Code MCP",
            path: claude_mcp,
            schema: McpSchema::McpServers,
            create_if_missing: true,
        });
    }

    targets
}

/// Short manual hints for installed hosts with no supported JSON MCP schema.
fn unsupported_mcp_hints(home: &Path) -> Vec<String> {
    let mut hints = Vec::new();
    for (agent, dir) in [
        ("Gemini CLI / Antigravity", home.join(".gemini")),
        ("Codex CLI", home.join(".codex")),
    ] {
        if dir.is_dir() {
            hints.push(format!(
                "hint: {agent} has no supported JSON MCP config; register manually with: ripseek serve --mcp --root ."
            ));
        }
    }
    hints
}

fn ripseek_on_path() -> bool {
    let Some(paths) = env::var_os("PATH") else {
        return false;
    };
    let names: &[&str] = if cfg!(windows) {
        &["ripseek.exe", "ripseek"]
    } else {
        &["ripseek"]
    };
    env::split_paths(&paths).any(|dir| {
        !dir.as_os_str().is_empty()
            && names.iter().any(|name| {
                fs::metadata(dir.join(name))
                    .map(|metadata| metadata.is_file())
                    .unwrap_or(false)
            })
    })
}

/// Prefer `"ripseek"` when it resolves on PATH; otherwise use the absolute
/// path of the current executable so every host gets the same command.
fn resolve_ripseek_command() -> String {
    if ripseek_on_path() {
        return "ripseek".to_string();
    }
    env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| "ripseek".to_string())
}

fn build_mcp_entry(schema: McpSchema, command: &str, root: &str) -> Value {
    match schema {
        McpSchema::McpServers => json!({
            "command": command,
            "args": ["serve", "--mcp", "--root", root],
        }),
        McpSchema::OpenCode => json!({
            "type": "local",
            "command": [command, "serve", "--mcp", "--root", root],
            "enabled": true,
        }),
    }
}

fn merge_mcp_config(
    existing: Option<&str>,
    schema: McpSchema,
    command: &str,
    root: &str,
) -> Result<MergeResult, String> {
    let key = schema.root_key();
    let entry = build_mcp_entry(schema, command, root);

    let (mut document, original) = match existing {
        None => (Map::new(), None),
        Some(text) if text.trim().is_empty() => (Map::new(), Some(text)),
        Some(text) => {
            let value: Value =
                serde_json::from_str(text).map_err(|err| format!("invalid JSON: {err}"))?;
            let object = value
                .as_object()
                .ok_or_else(|| "root must be a JSON object".to_string())?
                .clone();
            (object, Some(text))
        }
    };

    match document.get_mut(key) {
        Some(Value::Object(servers)) => {
            if servers.get("ripseek") == Some(&entry) {
                return Ok(MergeResult {
                    rendered: original.unwrap_or_default().to_string(),
                    changed: false,
                });
            }
            servers.insert("ripseek".to_string(), entry);
        }
        Some(_) => return Err(format!("existing '{key}' must be a JSON object")),
        None => {
            let mut servers = Map::new();
            servers.insert("ripseek".to_string(), entry);
            document.insert(key.to_string(), Value::Object(servers));
        }
    }

    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&Value::Object(document))
            .map_err(|err| format!("failed to serialize JSON: {err}"))?
    );
    Ok(MergeResult {
        rendered,
        changed: true,
    })
}

fn plan_mcp_target(target: &McpTarget, command: &str, root: &str) -> PlannedChange {
    let skip = |reason: String| PlannedChange {
        agent: target.agent,
        path: target.path.clone(),
        action: ActionKind::Skip,
        updated: String::new(),
        permissions: None,
        warning: Some(reason),
    };

    match fs::metadata(&target.path) {
        Ok(metadata) => {
            if metadata.is_dir() {
                return skip("path is a directory; refusing to modify it".to_string());
            }
            let existing = match fs::read_to_string(&target.path) {
                Ok(text) => text,
                Err(err) => {
                    return skip(format!("failed to read file: {err}; leaving it unchanged"))
                }
            };
            let permissions = Some(metadata.permissions());
            match merge_mcp_config(Some(&existing), target.schema, command, root) {
                Ok(result) if !result.changed => PlannedChange {
                    agent: target.agent,
                    path: target.path.clone(),
                    action: ActionKind::Unchanged,
                    updated: result.rendered,
                    permissions,
                    warning: None,
                },
                Ok(result) => PlannedChange {
                    agent: target.agent,
                    path: target.path.clone(),
                    action: ActionKind::Update,
                    updated: result.rendered,
                    permissions,
                    warning: None,
                },
                Err(reason) => skip(format!("{reason}; leaving file unchanged")),
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if !target.create_if_missing {
                return skip("config file does not exist".to_string());
            }
            let parent = target
                .path
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            if !parent.is_dir() {
                return skip(format!(
                    "parent directory {} does not exist; refusing to create directories",
                    parent.display()
                ));
            }
            match merge_mcp_config(None, target.schema, command, root) {
                Ok(result) => PlannedChange {
                    agent: target.agent,
                    path: target.path.clone(),
                    action: ActionKind::Create,
                    updated: result.rendered,
                    permissions: None,
                    warning: None,
                },
                Err(reason) => skip(format!("{reason}; refusing to create file")),
            }
        }
        Err(err) => skip(format!(
            "failed to inspect file: {err}; leaving it unchanged"
        )),
    }
}

fn print_hints(hints: &[String]) {
    for hint in hints {
        println!("{hint}");
    }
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
            warning: None,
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
            warning: None,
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
            ActionKind::Skip if dry_run => "would skip",
            ActionKind::Create => "created",
            ActionKind::Update => "updated",
            ActionKind::Unchanged => "unchanged",
            ActionKind::Skip => "skip",
        };
        if change.action == ActionKind::Skip {
            let reason = change.warning.as_deref().unwrap_or("skipped");
            println!(
                "{verb} {} ({}): {reason}",
                change.path.display(),
                change.agent
            );
            eprintln!(
                "warning: skipping {} ({}): {reason}",
                change.path.display(),
                change.agent
            );
            continue;
        }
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
    let skipped = plan
        .iter()
        .filter(|change| change.action == ActionKind::Skip)
        .count();
    let skipped_suffix = if skipped > 0 {
        format!(", {skipped} skipped")
    } else {
        String::new()
    };
    if dry_run {
        println!(
            "Dry run complete: {created} file(s) would be created, {updated} updated, {unchanged} unchanged{skipped_suffix}."
        );
    } else {
        println!(
            "Setup complete: {created} file(s) created, {updated} updated, {unchanged} unchanged{skipped_suffix}."
        );
    }
}

fn apply_plan(plan: &[PlannedChange]) -> Result<(), String> {
    let mut staged = Vec::new();
    for change in plan {
        if matches!(change.action, ActionKind::Unchanged | ActionKind::Skip) {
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
    fn agent_instructions_prompt_for_approved_bug_and_feature_issues() {
        let instructions = INSTRUCTION_LINES.join("\n");
        assert!(instructions.contains("`ripseek report`"));
        assert!(instructions.contains("only after explicit approval"));
        assert!(
            instructions.contains("ask whether they want a GitHub feature-request issue drafted")
        );
        assert!(instructions.contains("Never create issues automatically"));
        assert!(instructions.contains("implement it instead of interrupting"));
    }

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

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ripseek-setup-unit-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn merge_mcp_config_creates_expected_schemas() {
        let generic =
            merge_mcp_config(None, McpSchema::McpServers, "ripseek", "/workspace").expect("merge");
        assert!(generic.changed);
        assert!(generic.rendered.ends_with('\n'));
        let generic_value: Value = serde_json::from_str(&generic.rendered).expect("valid JSON");
        assert_eq!(
            generic_value["mcpServers"]["ripseek"],
            json!({
                "command": "ripseek",
                "args": ["serve", "--mcp", "--root", "/workspace"],
            })
        );

        let opencode =
            merge_mcp_config(None, McpSchema::OpenCode, "C:\\ripseek.exe", ".").expect("merge");
        assert!(opencode.changed);
        assert!(opencode.rendered.ends_with('\n'));
        let opencode_value: Value = serde_json::from_str(&opencode.rendered).expect("valid JSON");
        assert_eq!(
            opencode_value["mcp"]["ripseek"],
            json!({
                "type": "local",
                "command": ["C:\\ripseek.exe", "serve", "--mcp", "--root", "."],
                "enabled": true,
            })
        );
    }

    #[test]
    fn merge_mcp_config_preserves_unrelated_keys_and_servers() {
        let existing = r#"{
  "theme": "dark",
  "mcpServers": {
    "other": { "command": "other", "args": [] },
    "ripseek": { "command": "old", "args": ["old"] }
  }
}"#;
        let merged = merge_mcp_config(Some(existing), McpSchema::McpServers, "ripseek", "/repo")
            .expect("merge");
        assert!(merged.changed);
        let value: Value = serde_json::from_str(&merged.rendered).expect("valid JSON");
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["mcpServers"]["other"]["command"], "other");
        assert_eq!(
            value["mcpServers"]["ripseek"],
            json!({
                "command": "ripseek",
                "args": ["serve", "--mcp", "--root", "/repo"],
            })
        );

        let opencode_existing = r#"{
  "model": "kept",
  "mcp": {
    "other": { "type": "local", "command": ["other"], "enabled": true }
  }
}"#;
        let opencode = merge_mcp_config(
            Some(opencode_existing),
            McpSchema::OpenCode,
            "ripseek",
            "/repo",
        )
        .expect("merge");
        let value: Value = serde_json::from_str(&opencode.rendered).expect("valid JSON");
        assert_eq!(value["model"], "kept");
        assert_eq!(value["mcp"]["other"]["command"], json!(["other"]));
        assert_eq!(
            value["mcp"]["ripseek"],
            json!({
                "type": "local",
                "command": ["ripseek", "serve", "--mcp", "--root", "/repo"],
                "enabled": true,
            })
        );
    }

    #[test]
    fn merge_mcp_config_is_idempotent_and_accepts_empty_files() {
        let first =
            merge_mcp_config(None, McpSchema::McpServers, "ripseek", ".").expect("initial merge");
        let second = merge_mcp_config(Some(&first.rendered), McpSchema::McpServers, "ripseek", ".")
            .expect("second merge");
        assert!(!second.changed);
        assert_eq!(second.rendered, first.rendered);

        let from_empty =
            merge_mcp_config(Some(" \n\t"), McpSchema::OpenCode, "ripseek", ".").expect("merge");
        assert!(from_empty.changed);
        let value: Value = serde_json::from_str(&from_empty.rendered).expect("valid JSON");
        assert_eq!(value["mcp"]["ripseek"]["enabled"], true);
    }

    #[test]
    fn merge_mcp_config_rejects_malformed_json_and_wrong_shapes() {
        assert!(
            merge_mcp_config(Some("{not json"), McpSchema::McpServers, "ripseek", ".").is_err()
        );
        assert!(merge_mcp_config(Some("[]"), McpSchema::McpServers, "ripseek", ".").is_err());
        assert!(merge_mcp_config(Some("null"), McpSchema::McpServers, "ripseek", ".").is_err());
        assert!(merge_mcp_config(
            Some(r#"{"mcpServers": "not an object"}"#),
            McpSchema::McpServers,
            "ripseek",
            "."
        )
        .is_err());
        assert!(merge_mcp_config(
            Some(r#"{"mcpServers": []}"#),
            McpSchema::McpServers,
            "ripseek",
            "."
        )
        .is_err());
        assert!(merge_mcp_config(
            Some(r#"{"mcp": "not an object"}"#),
            McpSchema::OpenCode,
            "ripseek",
            "."
        )
        .is_err());
    }

    #[test]
    fn plan_mcp_target_skips_malformed_and_plans_without_writing() {
        let dir = temp_dir("mcp-plan");
        let malformed = dir.join("opencode.json");
        fs::write(&malformed, "{broken").expect("write malformed config");
        let target = McpTarget {
            agent: "OpenCode MCP",
            path: malformed.clone(),
            schema: McpSchema::OpenCode,
            create_if_missing: true,
        };
        let change = plan_mcp_target(&target, "ripseek", ".");
        assert_eq!(change.action, ActionKind::Skip);
        assert!(
            change
                .warning
                .as_deref()
                .unwrap_or_default()
                .contains("invalid JSON"),
            "{:?}",
            change.warning
        );
        assert_eq!(fs::read_to_string(&malformed).unwrap(), "{broken");

        let missing = dir.join("new-config.json");
        let target = McpTarget {
            agent: "MCP",
            path: missing.clone(),
            schema: McpSchema::McpServers,
            create_if_missing: true,
        };
        let change = plan_mcp_target(&target, "ripseek", "/workspace");
        assert_eq!(change.action, ActionKind::Create);
        assert!(change.updated.ends_with('\n'));
        let value: Value = serde_json::from_str(&change.updated).expect("valid planned JSON");
        assert_eq!(
            value["mcpServers"]["ripseek"]["args"],
            json!(["serve", "--mcp", "--root", "/workspace"])
        );
        assert!(!missing.exists());

        let target = McpTarget {
            agent: "MCP",
            path: dir.join("missing-parent/config.json"),
            schema: McpSchema::McpServers,
            create_if_missing: true,
        };
        let change = plan_mcp_target(&target, "ripseek", ".");
        assert_eq!(change.action, ActionKind::Skip);
        assert!(!dir.join("missing-parent").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_global_mcp_targets_only_uses_existing_hosts() {
        let dir = temp_dir("mcp-global-detect");
        let targets = detect_global_mcp_targets(&dir);
        assert!(targets.is_empty());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

        fs::create_dir_all(dir.join(".config/opencode")).unwrap();
        let targets = detect_global_mcp_targets(&dir);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].schema, McpSchema::OpenCode);
        assert_eq!(targets[0].path, dir.join(".config/opencode/opencode.json"));
        assert!(targets[0].create_if_missing);
        assert!(!dir.join(".config/opencode/opencode.json").exists());

        fs::create_dir_all(dir.join(".claude")).unwrap();
        let targets = detect_global_mcp_targets(&dir);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[1].schema, McpSchema::McpServers);
        assert_eq!(targets[1].path, dir.join(".claude/mcp.json"));
        assert!(targets[1].create_if_missing);
        assert!(!dir.join(".claude.json").exists());

        let claude_json = dir.join(".claude.json");
        fs::write(&claude_json, "{}").unwrap();
        let targets = detect_global_mcp_targets(&dir);
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().any(|target| target.path == claude_json));
        assert!(!targets
            .iter()
            .any(|target| target.path == dir.join(".claude/mcp.json")));

        let claude_mcp = dir.join(".claude/mcp.json");
        fs::write(&claude_mcp, "{}").unwrap();
        let targets = detect_global_mcp_targets(&dir);
        assert!(targets.iter().any(|target| target.path == claude_json));
        assert!(targets.iter().any(|target| target.path == claude_mcp));

        let _ = fs::remove_dir_all(&dir);
    }
}
