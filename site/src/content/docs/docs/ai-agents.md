---
title: AI Agent Integration
description: Add ripseek to AGENTS.md, GEMINI.md, or CLAUDE.md so OpenCode, Antigravity, Claude Code, and Codex use it automatically — with copy-paste workflows, JSON schemas, and exit-code handling.
---

AI coding agents burn context and time on shell searches, full-file reads, blind writes, and noisy build logs. `ripseek` gives every agent loop step a compact, predictable primitive:

- `ripseek -a` for multi-path search with a hard result cap, `--max-tokens`, `--shape`, and `--dedup`
- `ripseek map` & `ripseek sym` for structural outlines and exact symbol definitions without full-file reads
- `ripseek index`, `ripseek impact` (including `--changed`), `ripseek test`, `ripseek pack`, and `ripseek lang` for local CSR call-graph blast radius, changed-impact test selection/execution, token-budgeted context packing, and optional verified grammar packs
- `ripseek read` for batched line slices, `--skip`/`--limit`/`--lines` windows, and `--session`/`--delta` unchanged stubs
- `ripseek edit` & `ripseek undo` for validated atomic edits, `.ripseek/hooks.json` quality gates, and automatic checkpoints
- `ripseek memory`, `ripseek diff`, `ripseek blame`, `ripseek err --`, and `ripseek report` for scoped facts, compact git views, condensed build errors, and redacted bug drafts
- `ripseek index --loc`, `ripseek lang`, and `ripseek update` for repository line counts/snapshots, optional grammar-pack management, and explicit standalone self-update
- `ripseek serve --mcp` for a warm native MCP `stdio` server exposing 13 tools with a cached index

Agent tools run offline by default. Only explicit `update`, `lang install`, and `lang update` use the network; `lang list`/`info`/`remove` and offline `lang add` work locally. Search, `sym`, `map`, `diff`, `blame`, `impact`, `pack`, `report`, `test --dry-run`, and range-only `read` never modify project files. `edit`, `undo`, `index` (plus explicit LOC refresh), `memory add`, and `read --session`/`--delta` write only to their documented targets or `.ripseek/`; `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache, `test` without `--dry-run` runs Cargo (which may write build artifacts), and `update` replaces the executable.

## Automatic agent setup (`ripseek setup`)

Run `ripseek setup` **first** before using MCP or any index-backed features. It installs ripseek instructions into your agent config so the agent knows to prefer ripseek over shell greps and full-file reads:

```bash
# Preview which installed agent configs would be created or updated
ripseek setup --dry-run

# Configure installed global agent directories (~/.claude, ~/.config/opencode, ~/.gemini, ~/.codex)
ripseek setup

# Or write/update ./AGENTS.md in the current project repository
ripseek setup --project
```

`ripseek setup` only touches directories that already exist on disk in `--global` mode (it never creates folders for tools you haven't installed), wraps instructions in `<!-- ripseek:start -->` / `<!-- ripseek:end -->` markers so re-runs update cleanly in place, and writes atomically via temp-file + rename.

### Setup-then-MCP rule

Before registering the MCP server, complete setup so your agent host knows ripseek is available:

1. Run `ripseek setup --project` (or `--global`) to install the ripseek instruction block into `AGENTS.md`/`CLAUDE.md`/`GEMINI.md`.
2. Then register `ripseek serve --mcp --root .` with your MCP host so the agent can call ripseek tools natively instead of spawning a CLI per call.
3. The agent will then prefer MCP `search`/`read`/`map`/`sym`/`edit` over shell greps and full-file reads automatically.

## Choosing features by project size

Match the ripseek feature set to your project's complexity so you stay lightweight and fast:

### Lightweight / fast use cases (start here)

Use **map-first** for small-to-medium projects or quick orientation:

- `ripseek map <path> --max-lines 120` — structural outline without function bodies; fastest way to see what's in a repo.
- `ripseek sym <NAME>` — exact symbol span lookup.
- `ripseek -a -F "<literal>" <path>` — bounded literal search with `--max-tokens`.
- `ripseek read <file>:<START>-<END>` — targeted line slices instead of whole-file reads.

These never touch `.ripseek/` state, so there's no setup cost — run them immediately.

### Complex / large projects (setup first, then index-backed)

For large or multi-crate workspaces, run setup once, then use the call-graph stack:

1. `ripseek setup --project` — installs agent instructions.
2. `ripseek index .` — builds `.ripseek/index.bin` (zero-copy CSR call graph, incremental by SHA-256); add `--loc` for an immediate repository line-count report or `--loc --loc-refresh` to save `.ripseek/loc-v1.json`.
3. `ripseek impact <SYMBOL>` or `ripseek impact --changed` — Heat Kernel blast-radius analysis (callers, callees, linked tests, contracts) for one symbol or the current git diff.
4. `ripseek test --dry-run` / `ripseek test` — select Rust tests linked to changed symbols, or run them through Cargo.
5. `ripseek pack --query "<text>" --max-tokens N` — QUBO/greedy context packing under a token budget.
6. `ripseek memory [add|list|check]` — scoped project facts and rules.
7. `ripseek read --session <ID> --delta` — unchanged stubs for repeated reads.

`impact`, `impact --changed`, and `test` require a prebuilt index — call `index` first (or the MCP `index` tool). `pack` uses a fresh validated index when available and otherwise falls back to scoring Tree-sitter symbols and file paths directly from disk without creating one. Rebuild only when files change; unchanged files are reused by SHA-256 content hash. Optional grammar packs are installed explicitly with `ripseek lang install <LANG>` or offline `lang add` and loaded lazily.

**Rule of thumb:** start with `map`/`search`/`read` (no index needed). Graduate to `index`/`impact`/`test`/`pack`/`memory` when the project is large enough that blast-radius, linked tests, and token-budgeted context matter; `pack` still works without an index, and `index --loc`/`-c --loc` report line counts independently of the graph index.

## Native MCP server (`ripseek serve --mcp`)

For hosts that speak the Model Context Protocol, run `ripseek` as a warm local `stdio` server instead of spawning a CLI process per call:

```bash
ripseek serve --mcp --root .
```

`--root` defaults to the current directory and is canonicalized at startup; `--mcp` is required (omitting it exits `2`). The server uses the official Rust `rmcp` crate over newline-delimited JSON-RPC `stdio`, keeps the engine and validated `.ripseek/index.bin` mapping warm in memory, and serves one workspace per process.

It exposes 13 tools mirroring the CLI: `search`, `read`, `map`, `sym`, `edit`, `impact`, `pack`, `index`, `diff`, `blame`, `memory`, `report`, and `undo`. `err`, `setup`, `test`, `lang`, and `update` are intentionally CLI-only, and the MCP `impact` tool resolves a single symbol only (`impact --changed`/`--staged` are CLI-only). Read-only tools advertise `read_only_hint`; `edit` and `undo` are marked destructive; all tools set `open_world_hint = false`. Tool parameters are typed JSON objects with schemas generated from the same options as the CLI.

- **Workspace confinement:** every tool path is resolved against the canonical `--root`; empty paths, NUL bytes, `..` escapes, absolute paths outside the root, and symlink escapes are rejected. `read`/`blame` keep their line-range suffix, and `edit` files are normalized before applying.
- **Warm lazy index:** the first `impact` or `pack` call loads and validates `.ripseek/index.bin` once and caches the read-only mapping (checked against file length and modification time). The server never builds the index implicitly: `impact` returns a tool error with the `index` hint when the index is missing or a rebuild hint when corrupt, while `pack` uses a fresh index when available and otherwise falls back to disk AST/path scoring without creating one. `sym`, `map`, `search --shape`, and `edit` also reuse a fresh warm index and fall back to disk otherwise. `index` builds invalidate the warm cache.
- **Optional grammar packs:** built-in parsers cover ten language families / eleven grammar variants; installed optional packs (23 available) load lazily from the user-scoped cache. The server refreshes grammar lookups on each request so a terminal `ripseek lang install`/`lang add` is picked up without restart, but it **never downloads or installs packs** and makes no network calls.
- **Error split:** invalid arguments, missing files, unknown/ambiguous symbols, missing or corrupt indexes where required (`impact`, `index --stats`/`--check`), and aborted edits return normal MCP tool errors (`isError: true`) so the model can self-correct; `pack` falls back to disk when its index is unavailable. Protocol errors are reserved for transport/server failures. Tool handlers never write to process stdout/stderr; warnings, facts, and stats are captured in the tool result.
- **Instructions:** the `initialize` response embeds the tool workflow and the exact safe bug-reporting rule: *"If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically."*
- **Runtime:** `tokio` is used only inside `src/mcp/` for protocol I/O; CPU-bound work runs on a dedicated `rayon` pool via a `tokio::sync::oneshot` bridge so async executor threads never block.
- **Repository line counts:** call the existing `index` tool with `{"loc":true}`. Add `loc_refresh: true` to save a summary or `loc_cached: true` to read the last saved summary; a missing or invalid snapshot falls back to a live scan with a warning and never rewrites state. See [MCP repository line counts](/docs/commands/mcp/#repository-line-counts-with-index).

Register the server with your MCP host:

```bash
# Claude Code CLI
claude mcp add ripseek -- ripseek serve --mcp --root .
```

Generic `mcpServers` JSON (for example `.mcp.json`):

```json
{
  "mcpServers": {
    "ripseek": {
      "command": "ripseek",
      "args": ["serve", "--mcp", "--root", "."]
    }
  }
}
```

OpenCode (`opencode.json`):

```json
{
  "mcp": {
    "ripseek": {
      "type": "local",
      "command": ["ripseek", "serve", "--mcp", "--root", "."],
      "enabled": true
    }
  }
}
```

Use an absolute `--root` when the MCP host may launch the command from a different directory. The server is stdio-only and single-root; launch one instance per repository. `edit` still respects `.ripseek/hooks.json` unless `no_hooks` is set.

## Ready-to-copy instructions snippet

Add the block below to `AGENTS.md` (OpenCode, Codex, and other AGENTS-aware tools), `GEMINI.md` (Antigravity / Gemini CLI), or `CLAUDE.md` (Claude Code). It works as-is for all three; place it in the repository root or in the tool's global instructions file.

````markdown
## Code & File Search (ripseek)

The `ripseek` CLI is installed globally on `PATH`. Use it instead of `findstr`,
`grep`, `Select-String`, `Get-ChildItem -Recurse`, or directory-listing shell
commands for code search, file discovery, structure maps, and batch reads.

### Search

- Regex search (smart-case by default): `ripseek -a "<pattern>" <path>`
- Literal string (fastest): `ripseek -a -F "<text>" <path>`
- Filter by extension or type: `ripseek -a -e rs "<pattern>" .` / `ripseek -a -t rust "<pattern>" .`
- Search file names: `ripseek -a -f "<name>" .`
- List matching files only: `ripseek -a -l "<pattern>" .`
- Count matching lines per file: `ripseek -a -c "<pattern>" .`
- Files without a match: `ripseek -a --files-without-match "<pattern>" .`
- Exact text with context: `ripseek -a -F -C 2 "<text>" .`
- Search hidden/ignored files: `ripseek -a --hidden --no-ignore "<pattern>" .`
- Cap output: add `--max-tokens 4000` (or `-m 50` for a stricter result cap).
- Deterministic order: add `--sort`.
- Stats: add `--stats` (counters go to stderr, stdout stays parseable).
- JSONL for wrappers: add `--json`.

### Subcommands

- Multiple paths in one search: `ripseek -a "<pattern>" <file1> <file2>` (directories also work)
- Exact symbol lookup: `ripseek sym <NAME> [PATH] [--signature-only]`
- Shape & collapse noise: add `--shape` (enclosing symbols + test/generated grouping) or `--dedup` (collapse near-duplicates)
- Structure map (tree-sitter, no function bodies): `ripseek map <path> --max-lines 120`
- Index, changed impact, linked tests, LOC & context pack: `ripseek index .`, `ripseek impact <SYMBOL> [--file <PATH>]`, `ripseek impact --changed [--staged]`, `ripseek test [--dry-run] [--staged]`, `ripseek index . --loc [--loc-refresh | --loc-cached]`, `ripseek pack --query "<text>" --max-tokens 4000` (`impact` and `test` require an index; `pack` uses a fresh index or falls back to disk)
- Optional verified grammar packs (only `install`/`update` use HTTPS; `add` is offline with a trusted catalog): `ripseek lang list [--installed | --available]`, `ripseek lang install <LANG>`, `ripseek lang add <FILE> [--catalog <PATH>]`, `ripseek lang update [<LANG> | --all]`, `ripseek lang info <LANG>`, `ripseek lang remove <LANG>`
- Explicit standalone self-update (CLI-only; no background checks): `ripseek update [--check | --force]`
- Batch/window/delta reads: `ripseek read src/main.rs:1-40 Cargo.toml`, `--skip N --limit M`, `--lines START-END`, `--delta` / `--session <ID>`
- Atomic edits & rollback: `ripseek edit --patch-file edits.json` (or `--stdin`), `ripseek undo [--list | --dry-run]`
- Scoped project facts & compact git: `ripseek memory [add|list|check]`, `ripseek diff [--staged] [--stat]`, `ripseek blame <PATH>[:START-END]`
- Condense errors: `ripseek err -- cargo check --all-targets` (`npm.cmd` on Windows)
- Safe redacted bug draft (never auto-posted): `ripseek report --command "..." --error "..."` (always ask the human before opening an issue)
- Warm MCP stdio server (13 tools; workspace-confined paths, no downloads/self-update):
  `ripseek serve --mcp --root .` (`impact` requires a valid index — call the `index` tool first;
  `pack` uses a fresh index when available and otherwise falls back to disk; grammar lookups refresh per request).

### Rules

- Pass multiple files or directories to one `ripseek` search call (`ripseek -a "<pattern>" <file1> <file2>`) instead of running separate searches.
- Use `--` before a literal subcommand word (`index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `setup`, `lang`, `update`, `report`, `sym`, `diff`, `blame`, `serve`, or aliases `graph`, `deps`, `budget`, `feedback`) or a pattern starting with `-`.
- Prefer `-F` for literal identifiers and punctuation; quote patterns for your shell.
- Exit code `0` includes zero matches. Inspect stdout or JSON records instead of treating
  empty output as an error.
- Exit code `2` means invalid arguments, a missing read target, a missing/corrupt index where required (`impact`, `index --stats`/`--check`, `test`), a git failure, or (for `edit`) a conflict that aborted the whole batch; no files were modified. `pack` falls back to disk when its index is missing/corrupt. `err` and `test` execution return the underlying command's exit code.
- Use `ripseek edit` only after uniquely identifying the exact text to change, inspect the printed unified diff plus any stderr syntax warnings, and use `ripseek undo` if a batch needs reverting.
- If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically.
````

## Core agent workflow

### 1. Orient with a structural map

```bash
ripseek map src --max-lines 120
```

```bash
# Strict JSONL for a wrapper: one object per file with symbols[] and line numbers
ripseek map . --json --max-filesize 2M
```

Read imports, classes, traits, structs, enums, and signatures without loading function bodies into context. Files sort by symbol count, then recency. `map` covers built-in Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP, plus any installed optional grammar packs (23 available via `ripseek lang`); without a matching pack, `.toml`, `.json`, `.md`, and `.astro` appear with `supported: false` and only a line count.

### 2. Search with a budget

```bash
ripseek -a -t rust --max-tokens 2000 "Session" .
ripseek -a -F -l "old_shared_helper" .
```

Agent mode trims whitespace, drops the summary, caps results at 100, truncates minified lines longer than 200 characters around the match, and stops emitting complete records once the token estimate is reached. Add `-m 40` for a stricter result cap or `-c` for per-file counts.

### 3. Read only what matters

```bash
ripseek read src/session.rs:40-120 src/lib.rs:1-25
ripseek read --json src/session.rs:40-120 src/lib.rs:1-25
```

One call replaces multiple shell reads and avoids dumping whole files. Ranges are 1-indexed and inclusive; `END` past EOF is clamped with a stderr warning.

### 4. Edit deterministically

Write `edits.json`:

```json
[
  { "file": "src/session.rs", "search": "old_call()", "replace": "new_call()" },
  { "file": "src/lib.rs", "search": "Session::new()", "replace": "Session::with_config(cfg)" }
]
```

```bash
ripseek edit --patch-file edits.json
```

All edits are validated in memory before any write. A missing or ambiguous `search` aborts the whole batch with exit code `2` and reports conflicting line numbers. Successful edits are written via same-directory temp files, fsynced, and atomically renamed; compact unified diffs go to stdout and newly introduced tree-sitter syntax errors are printed as warnings on stderr.

### 5. Verify with condensed errors

```bash
ripseek err -- cargo check --all-targets
ripseek err -- cargo test --no-run
ripseek err --warnings -- npm run build
```

ANSI codes, progress noise, repetitive warnings (unless `--warnings`), and duplicate errors are stripped. Actionable anchors are grouped with two lines of context, and the command's exit code is preserved.

## Per-tool setup

### OpenCode

OpenCode reads project `AGENTS.md` and global instructions at `~/.config/opencode/AGENTS.md`. Paste the snippet into either file, or merge it with existing instructions (the "Code & File Search (ripseek)" section).

Copy-paste workflow for an OpenCode task:

```bash
# Discover structure, search candidates, and read only the needed slices
ripseek map . --max-lines 150
ripseek -a -t rust -l "TODO" .
ripseek read src/main.rs:1-120
```

- OpenCode can call the shell for `ripseek` with multiple files or directories in a single call (`ripseek -a "<pattern>" src tests`).
- For scripted tool wrappers, use `ripseek -a --json` and parse each stdout line; add `--stats` only when you want stderr counters.
- On Windows, OpenCode shells should call `ripseek.exe` or `ripseek` on `PATH`, and `npm.cmd`/`npx.cmd` after `err --`.
- For native MCP tools, add the local `mcp` entry shown in the MCP section above to `opencode.json` instead of prompting shell calls.

### Antigravity

Antigravity loads workspace rules from `GEMINI.md` (and global instructions from `~/.gemini/GEMINI.md`). Add the snippet under a rules or instructions section in `GEMINI.md`.

Copy-paste workflow for an Antigravity task:

```bash
ripseek map src --max-lines 120
ripseek -a --max-tokens 3000 "createContext" .
ripseek read src/api/client.ts:1-80 src/api/types.ts:1-60
```

- Keep the guardrail that exit code `0` includes zero matches; the agent should return "no matches" from empty stdout rather than retrying.
- Antigravity's file-edit tool can be used for edits; if you prefer `ripseek edit`, place the JSON payload in a workspace file and run `ripseek edit --patch-file edits.json` so the unified diff is visible.
- For Node builds in `err`, remember `npm.cmd` on Windows and `npm` on macOS/Linux.

### Claude Code

Claude Code reads `CLAUDE.md` from the repository root and `~/.claude/CLAUDE.md` globally. Paste the snippet into `CLAUDE.md`.

Optional `.claude/settings.json` allow-list for read/search commands:

```json
{
  "permissions": {
    "allow": [
      "Bash(ripseek:*)"
    ]
  }
}
```

If you want edits to remain approval-gated, omit `Bash(ripseek:*)` from the blanket allow list or deny `ripseek edit` explicitly; only `edit` replaces source files (`undo` restores checkpoints, `index`/explicit LOC refresh/`memory add`/`read --session` only write `.ripseek/` state, `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache, `test` without `--dry-run` runs Cargo, and `update` replaces the executable).

Copy-paste workflow for a Claude Code refactor:

```bash
ripseek -a -l -F "old_shared_helper" .
ripseek read src/a.rs:10-80 src/b.rs:20-90
ripseek edit --patch-file edits.json
ripseek err -- cargo test --no-run
```

- Claude Code's Edit tool is fine for single-file edits; use `ripseek read` ranges when you need several slices in one call, and `ripseek edit` when you want an all-or-nothing multi-file batch with unique-match guarantees.
- Add `--warnings` to `err` only when warning text is actionable for the task.
- Prefer native MCP tools in long sessions: `claude mcp add ripseek -- ripseek serve --mcp --root .` keeps the engine and index warm across tool calls. MCP `edit` is checkpointed and can be reverted with the `undo` tool.

### Codex CLI

Codex CLI reads `AGENTS.md` (repository root or nested directories) and global instructions at `~/.codex/AGENTS.md`. Paste the snippet into `AGENTS.md`.

Copy-paste workflow for Codex CLI:

```bash
ripseek map src --max-lines 120
ripseek -a -F "SessionStore" src --max-tokens 3000
ripseek read src/session.rs:1-140
ripseek edit --patch-file edits.json
ripseek err -- cargo check --all-targets
```

- In the default `read-only` sandbox, `search`, `map`, `sym`, range-only `read`, `err`, `report`, `diff`, `blame`, `impact` (including `--changed`), `pack`, `test --dry-run`, `index --loc`, `index --stats`/`--check`, and `lang list`/`info` need no workspace writes; `impact`/`test --dry-run` still require git and a valid index. `edit`, `undo`, index builds (default/`--rebuild`), `index --loc --loc-refresh`, `memory add`, and `read --session`/`--delta` require a workspace-write sandbox (or approval) because they replace files or write `.ripseek/` state. `test` without `--dry-run` runs Cargo and needs child-process and workspace-write permission; `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache; `update` replaces the executable. Network access is used only by explicit `update`, `lang install`, and `lang update`.
- `err` runs a child command; in a restricted sandbox ensure the wrapped compiler/test command is permitted, and note that `test` without `--dry-run` also spawns Cargo.
- Use `--` after `err` and before `npm.cmd` on Windows.

### Human developers on Windows, macOS, and Linux

**Windows PowerShell**

```powershell
ripseek map src --max-lines 120
ripseek -a -F "TODO" src
ripseek read src\main.rs:1-40 Cargo.toml
ripseek edit --patch-file edits.json
ripseek err -- cargo check --all-targets
ripseek err -- npm.cmd run build
```

**Windows cmd.exe**

```bat
ripseek map src --max-lines 120
ripseek -a -F "TODO" src
ripseek read src\main.rs:1-40 Cargo.toml
ripseek edit --patch-file edits.json
ripseek err -- npm.cmd run build
```

**macOS / Linux (bash, zsh)**

```bash
ripseek map src --max-lines 120
ripseek -a -F 'TODO' src
ripseek read src/main.rs:1-40 Cargo.toml
ripseek edit --patch-file edits.json
ripseek err -- cargo check --all-targets
```

For detailed installation by platform, see [Overview & Quick Start](/docs/), and for every flag and schema see the [CLI Reference](/docs/cli-reference/).

## JSON schemas for wrappers

### Search (`ripseek --json ...`)

One JSON object per line, no footer (footer is suppressed for JSON):

| `type` | Fields |
| --- | --- |
| `match` | `{"path": string, "line": number, "text": string, "type": "match"}` (plus optional `group`, `symbol`, `similar_count`, `similar`, `low_signal` under `--shape`/`--dedup`) |
| `context` | `{"path": string, "line": number, "text": string, "type": "context"}` |
| `group_summary` | `{"group": "test_or_generated", "hits": number, "files": number, "type": "group_summary"}` |
| `file` | `{"path": string, "type": "file"}` |
| `count` | `{"path": string, "count": number, "type": "count"}` |

### Map (`ripseek map --json ...`)

One JSON object per file (capped at `--max-lines` file objects):

```json
{"type":"file","path":"src/lib.rs","language":"rust","line_count":640,"supported":true,"symbols":[{"kind":"function","line":42,"name":"run","signature":"pub fn run(&self) -> Result<(), String>"}]}
```

- `symbols[].kind`: `import`, `class`, `interface`, `struct`, `enum`, `trait`, `impl`, `function`, or `method`.
- `symbols[].name` is optional; `signature` is always present.
- `supported: false` means the file is text/config (`.toml`, `.json`, `.md`, `.astro`) and has no symbols because no installed optional grammar pack parses that extension; with a matching pack it is parsed as `supported: true` with the pack ID as `language`.

### Read (`ripseek read --json ...`)

One JSON object per selected line (`line`), delta unchanged stub (`unchanged` with `--session`/`--delta`), or attached scoped `fact`, with no headers:

```json
{"type":"line","path":"src/main.rs","line":1,"text":"fn main() {","total_lines":48}
```

### Other JSON subcommands (`sym`, `index`, `impact`, `test`, `pack`, `blame`, `memory`, `report`)

`sym`, `blame`, and `memory list`/`check` emit JSONL (`--json`), while `index`, `impact` (including `impact --changed`), `test`, `pack`, and `report` emit a single structured JSON object per call; `lang`, `update`, `diff`, `undo`, and `err` emit text only. See [JSON Output & Tooling Schemas](/docs/json-schemas/) for every field definition and `.ripseek/` file format.

### Edit input and output

Input (`--patch-file` or `--stdin`): a JSON array of objects with required string fields `file`, non-empty `search`, and `replace` (empty allowed). An empty array is a no-op. Output on stdout is unified diff text (`---`, `+++`, `@@`, and `-`/`+`/context lines); warnings and abort diagnostics go to stderr.

### Err output

`err` has no JSON flag. Stdout is plain filtered text; stderr is used only by `ripseek` itself for fatal spawn/argument errors. Stats and warnings never contaminate structured output from search/read/map.

### Stats (stderr only)

`--stats` adds five stderr lines: `files scanned`, `files matched`, `matching lines`, `bytes searched: <human> (<N> bytes)`, and `elapsed: <X.XX> ms`. Parse stdout only for data; parse stderr only if you opt into stats.

## Exit-code handling

| Code | When | Wrapper guidance |
| --- | --- | --- |
| `0` | Search finished (even with zero matches), `map`/`sym`/`read`/`edit`/`undo`/`memory`/`diff`/`blame`/`index` (build, stats, `--check` fresh, or `--loc`)/`impact` (symbol or `--changed`)/`test --dry-run` or no linked targets or all passing/`pack` (including zero-index fallback)/`report`/`setup`/`lang` list, info, remove, and completed install/add/update/`update` (including `--check` and already up-to-date) succeeded (or `read` had only range/empty warnings), or `err`/`test` child exited `0`. | Success. For search/`sym`, inspect stdout/JSON to distinguish hits from zero matches. |
| `2` | CLI parse/validation error, bad regex/glob/type/size/thread, missing/corrupt index where required (`index --stats`/`--check`, `impact`, `test`; `pack` falls back to disk), git failure (`impact --changed`/`test`), unknown/ambiguous symbol, `pack` empty/stopword-only query or `--max-tokens 0`, `read` target or malformed session error, `edit` conflict or strict hook failure, `undo`/`memory`/`diff`/`blame`/`serve`/`lang`/`update` error, `err`/`test` spawn failure, or output failure. | Failure. Show stderr. Failed `edit` batches leave all targets untouched (or rolled back if `--rollback-on-hook-fail` restored a strict post-hook failure); `read` may have emitted earlier valid targets before exiting `2`. |
| any other non-zero | Only `err` and `test` (without `--dry-run`) return the wrapped/selected command's exit code; on Unix, signal termination becomes `128 + signal`. | Treat as the child command's failure; preserve the code when propagating to CI or the user. |

Important rules for agent wrappers:

- Do not rely on exit code `1` to mean "no matches"; `ripseek` search returns `0` for zero matches, matching the design of a successful query.
- For `edit`, exit `2` means no files were modified. If exit is `0`, show or inspect the stdout diff; stderr may still contain non-blocking tree-sitter syntax warnings.
- For `read`, exit `2` can include partial valid output from earlier targets; surface stderr to see which target failed.

## Platform tips and guardrails

- **Multiple `PATHS...` per search.** Pass multiple files or directories to a single `ripseek` search call (`ripseek -a "<pattern>" src tests`) instead of splitting them into separate invocations.
- **Subcommand words and leading dashes.** Use `--` before a literal subcommand word (`index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `setup`, `lang`, `update`, `report`, `sym`, `diff`, `blame`, `serve`, or aliases `graph`, `deps`, `budget`, `feedback`) in search mode, and before patterns that begin with `-`.
- **Quoting.** PowerShell uses double quotes around regexes (`"fn\s+main"`); bash/zsh should use single quotes (`'fn\s+main'`). PowerShell backtick escapes differ from shell backslashes, so quote patterns deliberately.
- **Windows `.cmd` shims.** `ripseek err -- npm.cmd run build`; the same applies to `npx.cmd`, `yarn.cmd`, and `gradle.bat`.
- **Windows drive paths with `read`.** Wrap in quotes: `ripseek read "C:\work\app\main.rs:2-4"`. The suffix parser only consumes a trailing numeric range.
- **Prefer `-F` for identifiers.** Literal search avoids regex escaping, uses the `memchr` fast path, and is safest for symbols with `.`, `(`, `[`, or `$`.
- **Use `--max-tokens` with `-a`.** It bounds context growth and signals workers to stop once the budget is reached. Under `--sort`, the budget truncates output but scans still complete first.
- **`--stats` goes to stderr.** It never breaks JSONL on stdout.
- **`--sort` orders output for snapshots and diffs.** Agent mode has a finite result cap by default, so sorted agent searches use one worker.
- **Cap concurrency on shared machines.** `-j 4` limits worker threads while builds or tests run.
- **Scope hidden/ignored overrides.** `--hidden --no-ignore` can surface secrets and dependency trees; use only when the task requires it.
- **`map`, `sym`, and index coverage.** Eleven built-in grammar variants are parsed (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP), plus any of the 23 optional packs installed with `ripseek lang`; binary/unknown files are skipped, and `.toml`/`.json`/`.md`/`.astro` show only line counts in `map` until a matching pack is installed. Hard-skipped directories (`.git`, `target`, `node_modules`, `build`, `.gradle`, and `.ripseek` for indexing) are excluded.
- **`edit`, checkpoints, and hooks.** Search text must be unique; the whitespace-normalized fallback runs only after an exact miss and can span line breaks. Changed files inside the workspace are checkpointed under `.ripseek/undo/<batch-id>/` before writing, and `.ripseek/hooks.json` pre/post hooks run unless `--no-hooks` is set.
- **`read` semantics.** Ranges are inclusive and 1-indexed (`-` or `..`), and whole-file targets also accept `--skip`/`--limit` or `--lines`. `END` past EOF is clamped with a warning; `START` past EOF emits nothing with a warning. `--session <ID>` and `--delta` track read hashes/ranges in `.ripseek/sessions/` and emit unchanged stubs when nothing changed. Missing/invalid files set exit code `2` while valid targets still print.
- **`err` semantics.** The child's stdin is null, so interactive commands that wait for input will not work. Filtering is heuristic: recognized anchors get two lines of context; output without recognized anchors falls back to cleaned filtered lines. Use `--warnings` to keep warning blocks, and preserve the returned exit code.
- **MCP semantics.** `serve --mcp` is single-root and stdio-only. Every tool path must stay inside `--root`; `impact` requires a valid index (call `index` first) and resolves one symbol only (`impact --changed` is CLI-only), while `pack` uses a fresh index when present and falls back to disk scoring otherwise; the server never builds indexes, downloads grammar packs, or uses the network. `err`, `setup`, `test`, `lang`, and `update` are CLI-only. Expected failures arrive as tool errors rather than protocol errors. Use an absolute `--root` in host configs. Launch one server per repository.
- **Offline by default.** Only explicit `ripseek update`, `ripseek lang install`, and `ripseek lang update` use HTTPS; `lang add` is offline with a trusted catalog. `report` drafts URLs locally without posting. State lives purely in CLI flags, optional workspace files under `.ripseek/` (`index.bin`, `index.stamp`/`index.meta`, `loc-v1.json`, `hooks.json`, `facts.json`, `sessions/`, `undo/`), and the user-scoped grammar cache.
