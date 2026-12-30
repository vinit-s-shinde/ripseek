---
title: AI Agent Integration
description: Add ripseek to AGENTS.md, GEMINI.md, or CLAUDE.md so OpenCode, Antigravity, Claude Code, and Codex use it automatically — with copy-paste workflows, JSON schemas, and exit-code handling.
---

AI coding agents burn context and time on shell searches, full-file reads, blind writes, and noisy build logs. `ripseek` gives every agent loop step a compact, predictable primitive:

- `ripseek -a` for multi-path search with a hard result cap, `--max-tokens`, `--shape`, `--dedup`, and `--explain-no-match` zero-match diagnostics
- `ripseek map` & `ripseek sym` for structural outlines (with a project tree in text mode) and exact symbol definitions without full-file reads
- `ripseek index`, `ripseek impact` (including `--changed`), `ripseek test`, `ripseek pack`, and `ripseek lang` for a schema-v4 CSR call-graph index with qualified names, per-edge evidence, incremental reuse, build/health diagnostics, blast radius, package/framework-aware changed-impact test selection/execution, token-budgeted context packing, and optional verified grammar packs
- `ripseek read` for batched line slices, `--skip`/`--limit`/`--lines` windows, and `--session`/`--delta` unchanged stubs (explicit sessions serialize per ID; implicit MCP delta state stays in memory per connection)
- `--timings` on `sym`/`map`/`edit`/search `--shape`/`index` builds for stderr JSONL reuse diagnostics, and on `report` for validated timing metadata
- `ripseek edit` & `ripseek undo` for validated atomic edits, `.ripseek/hooks.json` quality gates, and automatic checkpoints
- `ripseek memory`, `ripseek diff`, `ripseek blame`, `ripseek err --`, and `ripseek report` for scoped facts, compact git views, condensed build errors, and redacted bug drafts
- `ripseek index --loc`, `ripseek lang`, and `ripseek update` for repository line counts/snapshots, optional grammar-pack management, and explicit standalone self-update
- `ripseek serve --mcp` for a warm native MCP `stdio` server exposing 13 tools with a cached index, structured recovery metadata, and separate search no-match records

Agent tools run offline by default. Only explicit `update`, `lang install`, and `lang update` use the network; `lang list`/`info`/`remove` and offline `lang add` work locally. Search (including `--explain-no-match`), `sym`, `map`, `diff`, `blame`, `impact`, `pack`, `report`, `index --stats`/`--check`, `test --dry-run`, and `read` without session flags never modify source files or repo state; `map` and `sym` may opportunistically read a fresh validated index but never write one. `edit` and `undo` modify/restore source files after validation; `edit` checkpoints, `index` (`.ripseek/index.bin` plus best-effort `index.stamp`/`index.meta`), `index --loc --loc-refresh` (`.ripseek/loc-v1.json`), `memory add`, `read --session`/`--delta`, and `setup` write only to their documented targets or `.ripseek/`. A cached LOC read (`--loc-cached` or MCP `loc_cached`) seeds `loc-v1.json` only when it is missing; an existing invalid snapshot is left untouched. `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache, `test` without `--dry-run` runs the selected framework test commands (which may write build artifacts), and `update` replaces the executable through a staging directory beside it.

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

- `ripseek map <path> --max-lines 120` — structural outline without function bodies; fastest way to see what's in a repo. For a non-empty directory root in text mode it starts with a `Project files:` tree; `--max-lines` limits outline lines only.
- `ripseek sym <NAME>` — exact symbol span lookup (an indexed near-name miss suggests candidates and exits `0`).
- `ripseek -a -F "<literal>" <path>` — bounded literal search with `--max-tokens` (and optional `--explain-no-match`).
- `ripseek read <file>:<START>-<END>` — targeted line slices instead of whole-file reads.

These never write `.ripseek/` state, so there's no setup cost — run them immediately. `map` and `sym` opportunistically reuse a fresh validated index when present but never create or update one.

### Complex / large projects (setup first, then index-backed)

For large or multi-crate workspaces, run setup once, then use the call-graph stack:

1. `ripseek setup --project` — installs agent instructions.
2. `ripseek index .` — builds schema-v4 `.ripseek/index.bin` (zero-copy CSR call graph with lexical owners, qualified names, reference spans, per-edge evidence, sorted symbol-name/file-name/stem postings, incremental by SHA-256 plus `index.stamp`/`index.meta` sidecars); add `--loc` for an immediate live repository line-count report, `--loc --loc-refresh` to atomically write or replace `.ripseek/loc-v1.json`, or `--loc --loc-cached` to read a structurally validated snapshot.
3. `ripseek impact <SYMBOL>` or `ripseek impact --changed` — Heat Kernel blast-radius analysis (callers, callees, linked tests, contracts) for one symbol or the current git diff.
4. `ripseek test --dry-run` / `ripseek test` — select package/framework-aware tests linked to changed symbols with planned commands and evidence, or run them through the matching framework adapter.
5. `ripseek pack --query "<text>" --max-tokens N` — QUBO/greedy context packing under a token budget.
6. `ripseek memory [add|list|check]` — scoped project facts and rules.
7. `ripseek read --session <ID> --delta` — unchanged stubs for repeated reads.

`impact`, `impact --changed`, and `test` require a prebuilt loadable index — call `index` first (or the MCP `index` tool; missing/corrupt MCP load failures carry `_meta["ripseek/recovery"]` with category `index_missing`/`index_corrupt` or `index_io`, suggestions, and a `next_call` pointing at `index` except for `index_io`, while `index --check` also reports stale indexes as `index_stale`). `pack` uses a fresh validated index when available and otherwise falls back to bounded Tree-sitter/file-path scoring directly from disk without creating one; `sym`, `map`, `search --shape`, and `edit` also reuse a fresh validated index opportunistically and silently fall back to disk parsing. Rebuild only when files change; unchanged files are reused by metadata and SHA-256 content hash, and when every file matches the unchanged fast path even the archive and sidecars are left untouched. Optional grammar packs are installed explicitly with `ripseek lang install <LANG>` or offline `lang add` and loaded lazily. `index --loc-cached` validates only snapshot structure (`files > 0`, `code + blank == total`, no overflow) with no freshness check; a missing snapshot is seeded after a warning and live scan, while an existing invalid snapshot is never rewritten.

**Rule of thumb:** start with `map`/`search`/`read` (no index needed). Graduate to `index`/`impact`/`test`/`pack`/`memory` when the project is large enough that blast-radius, linked tests, and token-budgeted context matter; `pack` still works without an index, and `index --loc`/`-c --loc` report line counts independently of the graph index. Add `--explain-no-match` with `--json` or `--agent` to distinguish a completed zero-match scan from a failed one.

## Native MCP server (`ripseek serve --mcp`)

For hosts that speak the Model Context Protocol, run `ripseek` as a warm local `stdio` server instead of spawning a CLI process per call:

```bash
ripseek serve --mcp --root .
```

`--root` defaults to the current directory and is canonicalized at startup; `--mcp` is required (omitting it exits `2`). The server uses the official Rust `rmcp` crate over newline-delimited JSON-RPC `stdio`, keeps the engine and validated `.ripseek/index.bin` mapping warm in memory, and serves one workspace per process.

It exposes 13 tools mirroring the CLI: `search`, `read`, `map`, `sym`, `edit`, `impact`, `pack`, `index`, `diff`, `blame`, `memory`, `report`, and `undo`. `err`, `setup`, `test`, `lang`, and `update` are intentionally CLI-only, and the MCP `impact` tool resolves a single symbol only (`impact --changed`/`--staged` are CLI-only). Read-only tools advertise `read_only_hint`; `edit` and `undo` are marked destructive; all tools set `open_world_hint = false`. Tool parameters are typed JSON objects with schemas generated from the same options as the CLI.

- **Workspace confinement:** every tool path is resolved against the canonical `--root`; empty/whitespace paths, NUL bytes, outside-root `..` escapes, absolute paths outside the root, and symlink escapes are rejected (a `..` that normalizes back inside is allowed). `read`/`blame` keep their line-range suffix, and `edit` files are normalized before applying. `search`, `map`/`sym`, and `impact --file` errors carry parameter-aware `invalid_path` recovery; `read`/`edit`/`diff`/`blame`/`memory check` path errors are plain tool errors.
- **Warm lazy index cache:** lookups stamp `.ripseek/index.bin` by file size, modified/created timestamps, and Unix `(dev, ino)`; one validated mapping is shared per generation through a `OnceLock`, and a missing, changed, or failed entry reloads outside the lock and retries transient I/O/missing races up to 4 times (returning the mapping uncached if the stamp keeps changing). The server never builds the index implicitly: `impact` and `index --stats`/`--check` return tool errors for missing or corrupt indexes (and I/O failures as `index_io` without a `next_call`) carrying `_meta["ripseek/recovery"]` (`index_missing`/`index_corrupt`, suggestions, and `next_call` pointing to `index` with `{}` or `{"rebuild": true}`), and `index --check` also reports stale indexes as `index_stale` with next_call `{}`, while `pack` uses a fresh index when available and otherwise falls back to bounded disk AST/path scoring without creating one. `sym`, `map`, `search --shape`, and `edit` also reuse a fresh validated warm mapping (or load a fresh index) and fall back to disk otherwise. `index` builds invalidate the cache before and after running; `--stats`, `--check`, and LOC requests leave it intact.
- **Optional grammar packs:** built-in parsers cover ten language families / eleven grammar variants; installed optional packs (23 available) load lazily from the user-scoped cache. The server refreshes grammar lookups on each request so a terminal `ripseek lang install`/`lang add` is picked up without restart, but it **never downloads or installs packs** and makes no network calls.
- **Error split, protocol errors, and recovery:** invalid arguments, missing files, unknown/ambiguous symbols, missing or corrupt indexes where required (`impact`, `index --stats`/`--check`), stale indexes on `index --check`, empty `sym` names, aborted edits, and other recoverable failures return normal MCP tool errors (`isError: true`) so the model can self-correct; `pack` falls back to disk when its index is unavailable. Recoverable errors and successful `sym` near-name hits attach `_meta["ripseek/recovery"]` (`category`, `parameter`, `suggestions`, optional `next_call`), and a separate `Hint:` content block repeats the first suggestion when present. Argument deserialization failures (`failed to deserialize parameters:`) are tool errors too, with `missing_argument`/`invalid_argument` recovery when a unique cause is identifiable. Plain `pack`/`index` parameter validation errors carry no recovery metadata. Protocol errors (`McpError`) are reserved for transport/server failures and unknown tool names (`invalid_params`, `tool not found`, `data.ripseek/recovery` category `unknown_tool`, with a suggestion only for a unique one-edit-away tool and input >= 3 ASCII characters). Tool handlers never write to process stdout/stderr; warnings, facts, and stats are captured in the tool result.
- **Search no-match over MCP:** call `search` with `explain_no_match: true` (unlike the CLI, no `json`/`agent` flag is required). On a completed zero-match scan the normal rendered text stays the first block, a second text block contains the raw JSON `search_no_match` record, and `structuredContent` holds the record object. It is separate from the `max_tokens`-budgeted text and is suppressed only by `max_results: 0` or `max_count: 0`; missing/non-directory roots or unreadable traversals fail as tool errors instead.
- **Instructions:** the `initialize` response embeds the tool workflow and the exact safe bug-reporting rule: *"If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically."*
- **Runtime, scheduling, and cancellation:** `tokio` is used only inside `src/mcp/` for protocol I/O; CPU-bound work runs on a dedicated `rayon` pool via a `tokio::sync::oneshot` bridge so async executor threads never block. Analysis concurrency is bounded by a semaphore sized to `(pool_threads - 1).max(1)`, while lightweight `read`/`memory`/`report` calls use reserved capacity; read-only requests propagate cancellation checkpoints through engine work. A `read` request with `session` or `delta: true` is treated as non-read-only.
- **Implicit delta reads:** MCP `read` with `delta: true` and no explicit `session` keeps in-memory `SessionState` per server connection instead of writing shared `.ripseek/sessions/` files, so concurrent clients never clobber each other's delta history.
- **Repository line counts:** call the existing `index` tool with `{"loc": true}` for a live scan. Add `loc_refresh: true` to always scan live and atomically write/replace `.ripseek/loc-v1.json`, or `loc_cached: true` to validate and read the snapshot with no freshness check (`loc_cached`/`loc_refresh` require `loc`, and cannot be combined; those are plain validation errors). A missing or invalid snapshot emits the `LOC snapshot unavailable (...); scanning live files` warning as extra tool text and falls back to a live scan: a missing snapshot is seeded atomically for the next cached read, while an existing invalid snapshot is left untouched. Ordinary `index` builds never touch `loc-v1.json`. See [MCP repository line counts](/docs/commands/mcp/#repository-line-counts-with-index).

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

Use an absolute `--root` when the MCP host may launch the command from a different directory. The server is stdio-only and single-root; launch one instance per repository. It keeps one validated index mapping warm per root (stamped by size, timestamps, and Unix `dev`/`ino`, shared per generation with up to 4 reload attempts for transient races, and invalidated on `index` builds), returns recovery metadata on tool errors, and never builds the index or downloads grammar packs. `edit` still respects `.ripseek/hooks.json` unless `no_hooks` is set.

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
- Deterministic order: add `--sort` (sorts by path, then line; `--sort`, `--shape`, and `--dedup` collect hits before rendering).
- Zero-match diagnostics: add `--explain-no-match` with `--json` or `--agent`; emits a `search_no_match` record only after a completed zero-result scan (suppressed by `--max-results 0`/`--max-count 0` or a tiny token budget).
- Stats: add `--stats` (counters go to stderr, stdout stays parseable).
- JSONL for wrappers: add `--json`.

### Subcommands

- Multiple paths in one search: `ripseek -a "<pattern>" <file1> <file2>` (directories also work)
- Exact symbol lookup: `ripseek sym <NAME> [PATH] [--signature-only]`
- Shape & collapse noise: add `--shape` (enclosing symbols + test/generated grouping) or `--dedup` (collapse near-duplicates)
- Structure map (tree-sitter, no function bodies): `ripseek map <path> --max-lines 120` (text mode for a non-empty directory root prints a `Project files:` tree before `Code structure:`; `--max-lines` limits only outline lines, `--max-per-file N` caps symbols per file)
- Index, changed impact, linked tests, LOC & context pack: `ripseek index .`, `ripseek impact <SYMBOL> [--file <PATH>]`, `ripseek impact --changed [--staged]`, `ripseek test [--dry-run] [--staged]`, `ripseek index . --loc [--loc-refresh | --loc-cached]`, `ripseek pack --query "<text>" --max-tokens 4000` (`impact` and `test` require an index; `pack` uses a fresh index or falls back to disk; `--stats`/`--check` report `health` and `--check` adds `source_validation`; `impact` nodes include `qualified`/`evidence` and linked tests include package/framework metadata plus heuristic/evidence; `test --dry-run` plans package/framework commands with evidence; a cached LOC read seeds only a missing snapshot; ordinary `index` builds never touch `loc-v1.json`)
- Optional verified grammar packs (only `install`/`update` use HTTPS; `add` is offline with a trusted catalog): `ripseek lang list [--installed | --available]`, `ripseek lang install <LANG>`, `ripseek lang add <FILE> [--catalog <PATH>]`, `ripseek lang update [<LANG> | --all]`, `ripseek lang info <LANG>`, `ripseek lang remove <LANG>`
- Explicit standalone self-update (CLI-only; no background checks): `ripseek update [--check | --force]`
- Batch/window/delta reads: `ripseek read src/main.rs:1-40 Cargo.toml`, `--skip N --limit M`, `--lines START-END`, `--delta` / `--session <ID>` (explicit sessions serialize per ID; MCP implicit delta state is per connection)
- Reuse diagnostics & timing metadata: add `--timings` to `sym`, `map`, `edit`, search `--shape`, or `index` builds (stderr JSONL/diagnostics); `ripseek report --timings <json|key=value|@FILE>`
- Atomic edits & rollback: `ripseek edit --patch-file edits.json` (or `--stdin`), optional per-op `expected_hash`/`expected_span`/`expected_symbol` guards, `ripseek edit ... --dry-run` → `ripseek edit --plan rsp1...`, `ripseek undo [--list] [--id <BATCH_ID>] [--dry-run] [--force]`
- Scoped project facts & compact git: `ripseek memory [add|list|check]`, `ripseek diff [--staged] [--stat]`, `ripseek blame <PATH>[:START-END]`
- Condense errors: `ripseek err -- cargo check --all-targets` (`npm.cmd` on Windows)
- Safe redacted bug draft (never auto-posted): `ripseek report --command "..." --error "..."` (always ask the human before opening an issue)
- Warm MCP stdio server (13 tools; workspace-confined paths, recovery metadata, no downloads/self-update):
  `ripseek serve --mcp --root .` (`impact` and `index --stats`/`--check` require a valid index — call the `index` tool
  first; errors carry `_meta["ripseek/recovery"]` with category/suggestions/`next_call`; `pack`, `sym`, `map`,
  `search --shape`, and `edit` reuse a fresh index and fall back to disk otherwise; `search` accepts
  `explain_no_match: true` and returns a separate raw JSON `search_no_match` block + `structuredContent`;
  grammar lookups refresh per request).

### Rules

- Pass multiple files or directories to one `ripseek` search call (`ripseek -a "<pattern>" <file1> <file2>`) instead of running separate searches.
- Use `--` before a literal subcommand word (`index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `setup`, `lang`, `update`, `report`, `sym`, `diff`, `blame`, `serve`, or aliases `graph`, `deps`, `budget`, `feedback`) or a pattern starting with `-`.
- Prefer `-F` for literal identifiers and punctuation; quote patterns for your shell.
- Exit code `0` includes zero matches (and `sym` near-name misses). Inspect stdout or JSON records instead of treating empty output as an error; with `--explain-no-match`, a `search_no_match` record distinguishes a completed zero-result scan.
- Sorting and budgets: `--sort` orders by path then line. A finite result cap (including `-a`'s default `100`), `--follow`, a symlink root, or overlapping roots whose normalized spellings can differ use one sorted worker; uncapped sorted searches scan in parallel. Collecting modes (`--sort`, `--shape`, `--dedup`) complete the scan before rendering, so `--max-tokens` only truncates output there; streaming modes stop early via a shared flag and dropped receiver.
- Hard-skipped directories: `map`, `index` builds, `sym`, and `pack`'s disk fallback skip `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` below the root even with custom ignores; LOC scans filter only `.git` and `.ripseek`.
- Exit code `2` means invalid arguments/flags (including `--explain-no-match` without `--json`/`--agent` or with flat `--loc`), a missing read/map target, missing or non-directory search roots/unreadable entries when `--explain-no-match` diagnostics are enabled, a missing or corrupt index where required (`impact`, `index --stats`/`--check`, `test`), a stale index on `index --check`, invalid LOC flag combinations (an invalid/missing cached snapshot only warns and live-scans), a git failure, or (for `edit`) a conflict that aborted the whole batch; no files were modified. `pack` falls back to disk when its index is missing/corrupt. `err` and `test` execution return the underlying command's exit code.
- Use `Hint:` lines (CLI stderr) and MCP `_meta["ripseek/recovery"]` (`suggestions`, `next_call`) as deterministic fixes; never expect the server to build an index implicitly.
- Use `ripseek edit` only after uniquely identifying the exact text to change, guard risky edits with `expected_hash`/`expected_span`/`expected_symbol` or a `--dry-run` plan token, inspect the printed unified diff plus any stderr syntax warnings (only newly introduced errors warn; moved pre-existing errors are ignored), and use `ripseek undo` if a batch needs reverting. On conflict, read `latest_revision` and `affected_range`, refresh the target, and retry; over MCP typed conflicts are in `structuredContent`.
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

Read imports, classes, traits, structs, enums, and signatures without loading function bodies into context. In text mode, a non-empty directory root prints a `Project files:` tree (directories before files, alphabetical) followed by `Code structure:`; JSON output, direct single-file roots, and empty roots stay outline-only. The outline sorts files by symbol count, then recency; the tree is alphabetical. `--max-lines` limits only outline lines in text (file headers, symbol lines, and `  ... (+M more)` omission markers; it excludes the tree and heading) and file objects in JSON; `--max-lines 0` prints the tree/heading in text with no outline lines and emits zero JSON objects. `--max-per-file N` caps symbols per file (direct single-file roots ignore it) and appends an omission marker in text when budget remains; JSON adds `symbols_omitted`/`symbols_total`. `map` covers built-in Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP, plus any installed optional grammar packs (23 available via `ripseek lang`); without a matching pack, `.toml`, `.json`, `.md`, and `.astro` appear with `supported: false` and only a line count. When `--max-filesize` is at or below the 2 MiB indexed-file cap, `map` opportunistically reuses a fresh validated index for unchanged files (checking grammar digest, size, nonzero mtime, and hash) and parses changed/unindexed files from disk; it never writes `.ripseek/` state. Hard-skipped directories below the root are `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` (case-insensitive; never the root itself).

### 2. Search with a budget

```bash
ripseek -a -t rust --max-tokens 2000 "Session" .
ripseek -a -F -l "old_shared_helper" .
```

Agent mode trims whitespace, drops the summary, caps results at 100, truncates minified lines longer than 200 characters around the match, and stops emitting complete records once the token estimate is reached. In ordinary streaming mode, reaching the budget sets a shared stop flag and drops the receiver, waking workers blocked on the bounded `workers.clamp(1, 8)` batch channel and abandoning remaining files; under collecting modes (`--sort`, `--shape`, `--dedup`) the scan completes first and the budget only truncates rendered output. Add `-m 40` for a stricter result cap or `-c` for per-file counts. Add `--explain-no-match` with `--json`/`--agent` to get a `search_no_match` record after a completed zero-result scan (it also passes through the token budget and is suppressed by zero result caps).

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
ripseek edit --patch-file edits.json --dry-run   # stdout diff + stderr `plan: rsp1...`
ripseek edit --plan rsp1.<payload>.<checksum>    # revalidate revision/spans, then commit
```

All edits are validated in memory before any write. Each operation may add optional `expected_hash` (full SHA-256 or 12-64 hex prefix), `expected_span` (0-based half-open original-file bytes), and `expected_symbol` (exact enclosing declaration name) guards. A missing or ambiguous `search`, failed guard, or stale/mismatched plan aborts the whole batch with exit code `2` and typed conflict records (over MCP, `structuredContent`) carrying the latest full revision and expected/affected ranges; no files are modified. `--dry-run` skips hooks/checkpoints/writes and emits a reusable plan token that commit revalidates before any write, producing the same diff. Successful edits are written via same-directory temp files, fsynced, and atomically renamed; compact unified diffs go to stdout and only newly introduced tree-sitter syntax errors are printed as warnings on stderr (original diagnostics map forward through shifted spans, so moved pre-existing errors are ignored).

### 5. Verify with condensed errors

```bash
ripseek err -- cargo check --all-targets
ripseek err -- cargo test --no-run
ripseek err --warnings -- npm run build
```

ANSI codes, progress noise, repetitive warnings (unless `--warnings`), and duplicate errors are stripped. Actionable anchors are grouped with two lines of context, and the command's exit code is preserved.

### 6. Index, pack, and LOC snapshots

```bash
ripseek index . --json
ripseek index . --check --json
ripseek impact Session --json
ripseek pack --query "session token refresh" --max-tokens 3000
ripseek index . --loc --loc-cached --json
```

`index` builds a schema-v4 zero-copy CSR call graph with lexical owners, qualified names, reference spans, per-edge evidence, sorted symbol-name/file-name/stem postings, and best-effort `index.stamp`/`index.meta` sidecars. Build JSON includes a `diagnostics` object (generation digest, stamp/metadata sidecar status, skipped files, metadata/hash cache-reuse counts, fallback reason, optional `stages` with `--timings`). A default build reuses unchanged files by metadata + SHA-256 hash; if every candidate matches the unchanged fast path (strictly sorted paths, matching counts and one-to-one path/language/grammar/size/nonzero-mtime/hash checks), it reports `files_indexed: 0` / `files_reused` without rewriting the archive or sidecars (`rebuilt: false`). `--stats` loads stored counts read-only without a freshness check and reports `health`; `--check` compares freshness, reports `health` and `source_validation`, and exits `2` on stale/missing/corrupt (hints `ripseek index` or `ripseek index --rebuild`). `impact` and `test` require the valid index; `pack` uses a fresh index when available and otherwise falls back to bounded disk AST/path scoring without creating one. `--loc` reports live counts, `--loc-refresh` always scans live and atomically writes/replaces `.ripseek/loc-v1.json`, and `--loc-cached` accepts a snapshot only if it deserializes and every group has `files > 0`, `code + blank == total`, and no overflow (there is no freshness check). A missing or invalid snapshot emits `LOC snapshot unavailable (...); scanning live files` and live-scans; a missing snapshot is then seeded, while an existing invalid one is left untouched. Ordinary `index` builds and plain `--loc` never touch `loc-v1.json`.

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

- Keep the guardrail that exit code `0` includes zero matches; the agent should return "no matches" from empty stdout rather than retrying (with `--explain-no-match`, look for the `search_no_match` record on stdout).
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

If you want edits to remain approval-gated, omit `Bash(ripseek:*)` from the blanket allow list or deny `ripseek edit`/`undo` explicitly; only `edit` replaces source files (`undo` restores checkpoints; `index` writes `.ripseek/index.bin` plus best-effort `index.stamp`/`index.meta`, `index --loc --loc-refresh` writes or replaces `loc-v1.json`, and a cached LOC read seeds `loc-v1.json` only when missing; `memory add` and `read --session`/`--delta` write `.ripseek/` state; `setup` updates agent instruction files; `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache; `test` without `--dry-run` runs the selected framework test commands; `update` replaces the executable through `.ripseek-update`).

Copy-paste workflow for a Claude Code refactor:

```bash
ripseek -a -l -F "old_shared_helper" .
ripseek read src/a.rs:10-80 src/b.rs:20-90
ripseek edit --patch-file edits.json
ripseek err -- cargo test --no-run
```

- Claude Code's Edit tool is fine for single-file edits; use `ripseek read` ranges when you need several slices in one call, and `ripseek edit` when you want an all-or-nothing multi-file batch with unique-match guarantees.
- Add `--warnings` to `err` only when warning text is actionable for the task.
- Prefer native MCP tools in long sessions: `claude mcp add ripseek -- ripseek serve --mcp --root .` keeps the engine and validated index mapping warm across tool calls (reloading when the index file changes and invalidating on `index` builds). MCP `edit` is checkpointed and can be reverted with the `undo` tool, and tool errors carry `_meta["ripseek/recovery"]` suggestions/`next_call`.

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

- In the default `read-only` sandbox, `search` (including `--explain-no-match`), `map`, `sym`, range-only `read`, `err`, `report`, `diff`, `blame`, `impact` (including `--changed`), `pack`, `test --dry-run`, `index --loc` (plain live scan), `index --stats`/`--check`, and `lang list`/`info` need no workspace writes; `impact`/`test --dry-run` still require git and a valid index, and `map`/`sym` may read a fresh index. `edit`, `undo`, `setup`, index builds (default/`--rebuild`), `index --loc --loc-refresh`, `index --loc --loc-cached` (may seed a missing `.ripseek/loc-v1.json`), `memory add`, and `read --session`/`--delta` require a workspace-write sandbox (or approval) because they replace files or write `.ripseek/` state. `test` without `--dry-run` runs the selected framework test commands and needs child-process and workspace-write permission; `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache; `update` replaces the executable through `.ripseek-update`. Network access is used only by explicit `update`, `lang install`, and `lang update`.
- `err` runs a child command; in a restricted sandbox ensure the wrapped compiler/test command is permitted, and note that `test` without `--dry-run` also spawns the selected framework test command.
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
| `search_no_match` | `{"type":"search_no_match","results":0,"scope":{"base":string,"paths":[string]},"mode":"content"\|"file_names"\|"files_with_matches"\|"files_without_match"\|"count","pattern_mode":"literal"\|"regex","case_insensitive":boolean,"filters":object,"files_scanned":number}` |

With `--explain-no-match` (requires `--json` or `--agent`; conflicts with flat `--loc`), a completed zero-result scan emits one `search_no_match` record instead of match rows; in agent mode it is prefixed `search_no_match\t`. It is omitted when matches exist, when `--max-results 0`/`--max-count 0` makes zero results deliberate, or when the token budget (`--max-tokens`) omits it; with diagnostics enabled, missing/non-directory roots or unreadable entries exit `2`. Over MCP, `explain_no_match: true` returns the record as a second raw-JSON content block plus `structuredContent`, separate from the budgeted text and suppressed only by zero result caps.

### Map (`ripseek map --json ...`)

One JSON object per file (capped at `--max-lines` file objects):

```json
{"type":"file","path":"src/lib.rs","language":"rust","line_count":640,"supported":true,"symbols":[{"kind":"function","line":42,"name":"run","signature":"pub fn run(&self) -> Result<(), String>"}]}
```

- `symbols[].kind`: `import`, `class`, `interface`, `struct`, `enum`, `trait`, `impl`, `function`, or `method`.
- `symbols[].name` is optional; `signature` is always present.
- `supported: false` means the file is text/config (`.toml`, `.json`, `.md`, `.astro`) and has no symbols because no installed optional grammar pack parses that extension; with a matching pack it is parsed as `supported: true` with the pack ID as `language`.
- `--max-lines` caps file objects; `--max-lines 0` emits zero objects. JSON never includes the text-mode `Project files:` tree or `Code structure:` heading.
- `--max-per-file N` adds `symbols_omitted` and `symbols_total` when it truncates symbols in directory mode; direct single-file roots ignore it.
- When `--max-filesize` is at or below the 2 MiB indexed-file cap, `map` may reuse a fresh validated index (matching grammar-pack digest, size, nonzero mtime, and hash) and parse changed/unindexed files from disk; missing, stale, corrupt, or out-of-scope indexes silently fall back to disk, and `map` never writes `.ripseek/` state.

### Read (`ripseek read --json ...`)

One JSON object per selected line (`line`), delta unchanged stub (`unchanged` with `--session`/`--delta`), or attached scoped `fact`, with no headers:

```json
{"type":"line","path":"src/main.rs","line":1,"text":"fn main() {","total_lines":48}
```

### Other JSON subcommands (`sym`, `index`, `impact`, `test`, `pack`, `blame`, `memory`, `report`)

`sym`, `blame`, and `memory list`/`check` emit JSONL (`--json`), while `index`, `impact` (including `impact --changed`), `test`, `pack`, and `report` emit a single structured JSON object per call; `lang`, `update`, `diff`, `undo`, and `err` emit text only. `index` JSON includes `schema_version: 4`, `files_reused`, `rebuilt`/`full_rebuild`, and `diagnostics`; `--stats`/`--check` add `health` (`--check` also `source_validation`). `impact` nodes include `qualified` and optional `evidence`; `pack` snippets may include `qualified`/`evidence`; `--timings` on `sym`/`map`/`edit`/search `--shape` writes one JSONL timing record to stderr, and `report --timings` embeds validated timings. `index --loc --loc-cached` warnings go to stderr while live-scan counts remain on stdout. See [JSON Output & Tooling Schemas](/docs/json-schemas/) for every field definition and `.ripseek/` file format.

### Edit input and output

Input (`--patch-file`, `--stdin`, or `--plan <TOKEN>`): a JSON array of objects with required string fields `file`, non-empty `search`, and `replace` (empty allowed) plus optional `expected_hash`, `expected_span`, and `expected_symbol` guards. An empty array is a no-op. With `--dry-run`, stdout is the unified diff and stderr includes a reusable `plan: rsp1.<payload>.<checksum>` token; no files are written and no hooks or checkpoints run. Commit revalidates plan payload/revision/span and returns typed conflicts (latest revision and expected/affected ranges; MCP `structuredContent`) on failure with no writes. Warnings and abort diagnostics go to stderr.

### Err output

`err` has no JSON flag. Stdout is plain filtered text; stderr is used only by `ripseek` itself for fatal spawn/argument errors. Stats and warnings never contaminate structured output from search/read/map.

### Stats (stderr only)

`--stats` adds five stderr lines: `files scanned`, `files matched`, `matching lines`, `bytes searched: <human> (<N> bytes)`, and `elapsed: <X.XX> ms`. Parse stdout only for data; parse stderr only if you opt into stats.

## Exit-code handling

| Code | When | Wrapper guidance |
| --- | --- | --- |
| `0` | Search finished (even with zero matches, including a `search_no_match` record with `--explain-no-match`), `map` (including a non-empty directory root at `--max-lines 0`), `sym` (including fresh-index near-name suggestions), `read`/`edit`/`undo`/`memory`/`diff`/`blame`, `index` (build, stats, `--check` fresh, or `--loc`, including a cached LOC warning + live scan), `impact` (symbol or `--changed`), `test --dry-run` or no linked targets or all passing, `pack` (including zero-index disk fallback), `report`, `setup`, `lang` list/info/remove and completed install/add/update, or `update` (including `--check` and already up-to-date) succeeded (or `read` had only range/empty warnings), or `err`/`test` child exited `0`. | Success. For search/`sym`, inspect stdout/JSON to distinguish hits from zero matches. |
| `2` | CLI parse/validation error (including `--explain-no-match` without `--json`/`--agent` or with `--loc`, invalid LOC flag combinations), bad regex/glob/type/size/thread, missing `map`/search paths or search diagnostics failures (missing/non-directory roots, unreadable traversal entries with `--explain-no-match`), missing or corrupt index where required (`index --stats`/`--check`, `impact`, `test`), stale index on `index --check` (`pack` falls back to disk), git failure (`impact --changed`/`test`), unknown/ambiguous symbol, `pack` empty/stopword-only query or `--max-tokens 0`, `read` target or malformed session error, `edit` precondition/plan/search conflict or strict hook failure, `undo`/`memory`/`diff`/`blame`/`serve`/`lang`/`update` error, `err`/`test` spawn failure, or output failure. | Failure. Show stderr. Failed `edit` batches leave all targets untouched (or rolled back if `--rollback-on-hook-fail` restored a strict post-hook failure); `read` may have emitted earlier valid targets before exiting `2`. |
| any other non-zero | Only `err` and `test` (without `--dry-run`) return the wrapped/selected command's exit code; on Unix, signal termination becomes `128 + signal`. | Treat as the child command's failure; preserve the code when propagating to CI or the user. |

Important rules for agent wrappers:

- Do not rely on exit code `1` to mean "no matches"; `ripseek` search returns `0` for zero matches, matching the design of a successful query.
- With `--explain-no-match`, inspect stdout for `search_no_match`/`search_no_match\t...`: the record is emitted only after a completed zero-result scan and can be omitted by `--max-results 0`/`--max-count 0` or token-budget exhaustion, while diagnostics failures exit `2`. Over MCP, the record is a separate raw-JSON content block plus `structuredContent` and is independent of `max_tokens`.
- Treat CLI `Hint:` stderr lines and MCP `_meta["ripseek/recovery"]` (`category`, `parameter`, `suggestions`, optional `next_call`) as deterministic corrections. For missing/corrupt index errors (and stale errors from `index --check`), call the suggested `next_call` (or `ripseek index`/`index --rebuild`) before retrying; `index_io` errors have no `next_call`, and never expect implicit index creation.
- For `edit`, exit `2` means no files were modified (including stale plans and failed revision/span/symbol guards). If exit is `0`, show or inspect the stdout diff; a dry-run prints `plan: rsp1...` on stderr; stderr may still contain non-blocking tree-sitter syntax warnings for newly introduced errors only.
- For `read`, exit `2` can include partial valid output from earlier targets; surface stderr to see which target failed.

## Platform tips and guardrails

- **Multiple `PATHS...` per search.** Pass multiple files or directories to a single `ripseek` search call (`ripseek -a "<pattern>" src tests`) instead of splitting them into separate invocations.
- **Subcommand words and leading dashes.** Use `--` before a literal subcommand word (`index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `setup`, `lang`, `update`, `report`, `sym`, `diff`, `blame`, `serve`, or aliases `graph`, `deps`, `budget`, `feedback`) in search mode, and before patterns that begin with `-`.
- **Quoting.** PowerShell uses double quotes around regexes (`"fn\s+main"`); bash/zsh should use single quotes (`'fn\s+main'`). PowerShell backtick escapes differ from shell backslashes, so quote patterns deliberately.
- **Windows `.cmd` shims.** `ripseek err -- npm.cmd run build`; the same applies to `npx.cmd`, `yarn.cmd`, and `gradle.bat`.
- **Windows drive paths with `read`.** Wrap in quotes: `ripseek read "C:\work\app\main.rs:2-4"`. The suffix parser only consumes a trailing numeric range.
- **Prefer `-F` for identifiers.** Literal search avoids regex escaping, uses the `memchr` fast path, and is safest for symbols with `.`, `(`, `[`, or `$`.
- **Use `--max-tokens` with `-a`.** It bounds context growth; in streaming mode the stop flag and dropped receiver wake workers blocked on the bounded queue and abandon remaining files, while under collecting modes (`--sort`, `--shape`, `--dedup`) scans still complete first and only rendered output is truncated. The CLI `--explain-no-match` record also obeys this budget; MCP's no-match record is separate.
- **`--stats` goes to stderr.** It never breaks JSONL on stdout.
- **`--sort` orders output for snapshots and diffs.** `--sort`, `--shape`, and `--dedup` collect hits before rendering, then sort/dedup/shape deterministically. A finite result cap (including `-a`'s default `100`), `--follow`, any symlink root, or overlapping roots whose normalized spellings can compare equal use one sorted worker; uncapped sorted searches scan in parallel and sort afterward.
- **Cap concurrency on shared machines.** `-j 4` limits worker threads while builds or tests run; parallel traversal sends complete file batches through an `mpsc::sync_channel` of capacity `workers.clamp(1, 8)` and ordinary CLI rendering happens on the main thread inside `thread::scope` (no dedicated output thread).
- **Scope hidden/ignored overrides.** `--hidden --no-ignore` can surface secrets and dependency trees; use only when the task requires it.
- **`map`, `sym`, and index coverage.** Eleven built-in grammar variants are parsed (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP), plus any of the 23 optional packs installed with `ripseek lang`; binary/unknown files are skipped, and `.toml`/`.json`/`.md`/`.astro` show only line counts in `map` until a matching pack is installed. `map` prints a `Project files:` tree only for non-empty directory roots in text mode; `--max-lines` limits outline lines only (text) or file objects (JSON), `--max-lines 0` shows the tree/heading with zero outline lines (zero JSON objects), and `--max-per-file` caps symbols per file. Hard-skipped directories below the root (shared by `map`, `index` builds, `sym`, and `pack`'s disk fallback, case-insensitive, never the root itself) are `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor`; LOC scans filter only `.git` and `.ripseek`.
- **Index schema, reuse, and LOC state.** `index` writes schema-v4 `.ripseek/index.bin` with lexical owners, qualified names, reference spans, per-edge evidence, and sorted symbol-name/file-name/stem postings plus best-effort `index.stamp`/`index.meta`. A build reuses unchanged files by recorded metadata (grammar digest, size, nonzero mtime) and hash; when every candidate matches the strict unchanged fast path, it reports `files_indexed: 0`/`files_reused` and rewrites neither archive nor sidecars. Missing/corrupt/old-schema indexes fall back to a full rebuild (`rebuilt: true`/`full_rebuild: true`). Build JSON has a `diagnostics` object; `index --stats` loads read-only with no freshness check and reports `health`, while `index --check` reports `health`/`source_validation` and exits `2` when stale/missing/corrupt. A fresh validated index is reused opportunistically by `sym`, `map`, `search --shape`, `edit`, and `pack` (with disk fallback). LOC state: `--loc` scans live and writes nothing; `--loc-refresh` scans live and always writes/replaces `.ripseek/loc-v1.json`; `--loc-cached` accepts only a structurally valid snapshot (`files > 0`, `code + blank == total`, no overflow; no freshness check), warns and live-scans when missing/invalid, seeds only a missing snapshot, and never rewrites an invalid existing snapshot.
- **`edit`, checkpoints, and hooks.** Search text must be unique; the whitespace-normalized fallback runs only after an exact miss and can span line breaks. Optional `expected_hash`/`expected_span`/`expected_symbol` guards and `--dry-run` plan tokens are checked before hooks, checkpoints, or writes; conflicts return typed records with latest revision and affected range. Changed files inside the workspace are checkpointed under `.ripseek/undo/<batch-id>/` (before/after snapshots, hashes, and durable journal) before writing; live content is preflighted, partial failures report the checkpoint ID and per-file outcomes and roll back replaced files, and `.ripseek/hooks.json` pre/post hooks run unless `--no-hooks` is set. `undo` restores only files still at the expected revision, preserves intervening edits unless `--force` is passed, and keeps conflicting checkpoints for recovery.
- **`read` semantics.** Ranges are inclusive and 1-indexed (`-` or `..`), and whole-file targets also accept `--skip`/`--limit` or `--lines`. `END` past EOF is clamped with a warning; `START` past EOF emits nothing with a warning. `--session <ID>` and `--delta` track read hashes/ranges in `.ripseek/sessions/` (explicit sessions serialize their full load/observe/save transaction under a per-session lock and skip unchanged saves) and emit unchanged stubs when nothing changed; over MCP, implicit `delta: true` reads keep in-memory session state per connection, while explicit `session` uses the on-disk store. Missing/invalid files set exit code `2` while valid targets still print.
- **`err` semantics.** The child's stdin is null, so interactive commands that wait for input will not work. Filtering is heuristic: recognized anchors get two lines of context; output without recognized anchors falls back to cleaned filtered lines. Use `--warnings` to keep warning blocks, and preserve the returned exit code.
- **MCP semantics.** `serve --mcp` is single-root and stdio-only. Every tool path must stay inside `--root` (empty/whitespace/NUL and escape attempts are rejected). Analysis concurrency is bounded by a semaphore sized to the pool with reserved capacity for lightweight `read`/`memory`/`report` calls, and read-only requests check cancellation checkpoints (`read` with `session` or `delta: true` is non-read-only). `impact` and `index --stats`/`--check` require a loadable valid index, with `index --check` also checking freshness (call `index` first; errors carry `_meta["ripseek/recovery"]` with category/suggestions and a `next_call` pointing at `index`, except `index_io`), and `impact` resolves one symbol only (`impact --changed` is CLI-only), while `pack` uses a fresh index or falls back to disk scoring; `sym`, `map`, `search --shape`, and `edit` reuse a fresh warm index and fall back to disk otherwise. The warm cache stamps by size, timestamps, and Unix `dev`/`ino`, shares one validated mapping per generation via `OnceLock`, retries transient races up to 4 times (returning uncached if the stamp keeps changing), and `index` builds invalidate it before and after. The server never builds indexes, downloads grammar packs, or uses the network. Implicit MCP `delta: true` read state is in-memory per connection. Expected failures and deserialization errors are tool errors (`isError: true`) with `_meta["ripseek/recovery"]` when recoverable; protocol errors are limited to transport/server failures and unknown tool names (`invalid_params`, `tool not found`, `data.ripseek/recovery` category `unknown_tool`). `search` with `explain_no_match: true` returns a second raw-JSON `search_no_match` block plus `structuredContent`, separate from `max_tokens` and suppressed only by zero result caps. `err`, `setup`, `test`, `lang`, and `update` are CLI-only; `edit` honors `.ripseek/hooks.json` unless `no_hooks` is set, supports `dry_run`/`plan` (standalone plan commits use `operations: []`), confines plan operations to the workspace root, and returns typed conflicts in `structuredContent`. Use an absolute `--root` in host configs and launch one server per repository.
- **Offline by default.** Only explicit `ripseek update`, `ripseek lang install`, and `ripseek lang update` use HTTPS; `lang add` is offline with a trusted catalog. `report` drafts URLs locally without posting. State lives purely in CLI flags, optional workspace files under `.ripseek/` (`index.bin`, `index.stamp`/`index.meta`, `loc-v1.json` including missing-snapshot seeding on a cached read, `hooks.json`, `facts.json`, `sessions/`, `undo/`), the user-scoped grammar cache, and the updater's `.ripseek-update` staging directory.
