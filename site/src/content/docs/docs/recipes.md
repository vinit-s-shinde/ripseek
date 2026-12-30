---
title: Recipes & Workflows
description: Copy-paste ripseek recipes for onboarding with index/pack/map, tracing symbols and blast radius, reading delta windows, applying checkpointed edits, git wrappers, MCP, and scripting CI.
---

These recipes are grouped by the task you are trying to finish. They work on Windows PowerShell, macOS, and Linux with shell quoting adjusted. Examples assume `ripseek` is already on `PATH`; see [Installation & Platform Setup](/docs/installation/) if it is not.

Conventions used throughout:

- **`-F` means fixed string.** Use it for identifiers and punctuation-heavy text such as `unwrap()` or `foo.bar(`.
- **Smart-case is automatic.** Lowercase patterns are case-insensitive; an uppercase letter makes the search case-sensitive unless you pass `-i` or `-s`.
- **Multiple `PATHS...` per search.** Pass multiple files or directories in one command (for example `ripseek -a -F "needle" src tests`).
- **`--` protects literal words.** Use it before a pattern that looks like a subcommand (`index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `setup`, `lang`, `update`, `report`, `sym`, `diff`, `blame`, `serve`, or aliases `graph`, `deps`, `budget`, `feedback`) or starts with `-`.

## Onboard to an unfamiliar repository

Start with structure (or build `.ripseek/index.bin` and pack only the highest-value context within a token budget), then read only the relevant slices:

```bash
# 1. Structural outline (tree-sitter; no function bodies)
ripseek map . --max-lines 150

# 2. Optional: build the local call-graph index and pack task context
ripseek index .
ripseek pack --query "entry point session store" --max-tokens 3000

# 3. Or search across specific trees with a bounded output budget
ripseek -a -l -F --max-tokens 2000 "entry_point" src tests

# 4. Read the files and ranges that matter in one call
ripseek read src/main.rs:1-80 src/config.rs:1-60
```

The map shows imports, types, and signatures for Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP (eleven compiled-in grammar variants across ten language families). Supported config files (`.toml`, `.json`, `.md`, `.astro`) show only their path and line count until the matching optional grammar pack is installed with `ripseek lang install` (23 packs available).

## Trace a symbol, its usages, and its blast radius

```bash
# Exact AST symbol definition (full body, or add --signature-only)
ripseek sym SessionStore src

# Definition candidates with line-leading regex filtering
ripseek -a --outline -F "Session" src

# Shaped + deduplicated search across code and tests
ripseek -a --shape --dedup --sort -F "SessionStore" src tests

# Callers, callees, linked tests, and public contracts (requires ripseek index)
ripseek impact SessionStore --file src/session.rs

# Matching-line counts or exact usage with surrounding context
ripseek -a -c -F "SessionStore" src
ripseek -a -F -C 2 "SessionStore::new(" src
```

`sym` fetches the exact tree-sitter symbol span without manually searching line numbers. `--shape` attaches `[in <kind> <name>]` context and separates `test/generated` hits, while `--dedup` collapses near-duplicate hits. `impact` runs Heat Kernel diffusion (`hk-relax`) over `.ripseek/index.bin` to find callers, callees, affected tests, and API contracts.

## Search by language, extension, or glob

```bash
# Built-in language presets are repeatable and OR-ed together
ripseek -a -t rust -t ts "createContext" .

# One extension filter (leading dot optional, case-insensitive)
ripseek -a -e rs "WalkBuilder" .

# Gitignore-style include and exclude globs
ripseek -a -g "*.rs" -g "!target/**" "unsafe" .

# Both -t and -e require both filters to pass (here: TypeScript preset, .tsx only)
ripseek -a -t typescript -e tsx "createContext" .
```

Language presets are extension-based, not content-based. See [Supported Languages & Symbol Maps](/docs/languages/) for all 22 presets and `map` coverage.

## Count markers and find files without a token

```bash
# Count matching lines per file
ripseek -a -c -F "TODO" src

# Files that contain no match (binary files are skipped)
ripseek -a --files-without-match -t rust "copyright" .

# Search file names/paths instead of contents
ripseek -a -f "Cargo.toml" .
ripseek -a -f -t rust "main" .
```

`--files-without-match` stops reading a file at the first match and lists only files where no match was found. `-c` counts matching lines, not every occurrence within a line.

## Search generated, minified, or ignored trees

```bash
# Agent mode truncates lines over 200 characters around the match
ripseek -a -F "API_KEY" dist

# Full lines in JSONL (agent truncation does not modify JSON text)
ripseek --json -F "API_KEY" dist

# Include hidden and ignored paths when the task needs them
ripseek -a --hidden --no-ignore "needle" .
```

`--hidden` includes dot entries; `--no-ignore` disables `.ignore`, `.gitignore`, global git excludes, and parent ignore files. Combined overrides can surface secrets or dependency trees, so scope them deliberately. `map`, `index` builds, `sym`, and `pack`'s disk fallback always hard-skip `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` below the walk root, case-insensitively, even under `--no-ignore`; never the root itself. LOC scans filter only `.git` and `.ripseek`.

## Bound output for an agent

```bash
# Stop once roughly 2,000 output tokens have been emitted
ripseek -a --max-tokens 2000 "unwrap()" src

# Per-file match limit plus a global result cap
ripseek -a --max-count 3 -m 50 "unwrap()" src

# Deterministic path/line order for snapshots and diffs
ripseek -a --sort -t rust "use std" .

# JSONL for wrappers; counters go to stderr
ripseek --json --stats -F "needle" .
```

`-a` trims whitespace, suppresses the human footer, caps results at 100 by default, and shortens display lines longer than 200 characters. `--max-tokens` counts complete rendered records with an estimate of about four characters per token; in streaming modes workers receive a stop signal when the budget is reached. Collecting modes (`--sort`, `--shape`, `--dedup`) complete the scan before rendering, so the budget truncates output but cannot stop the scan early. Add `--explain-no-match` with `--json` or `--agent` to get one `search_no_match` record after a completed zero-result scan (it passes through the same token budget and is suppressed by `--max-results 0`/`--max-count 0`).

## Read slices, windows, and delta sessions

```bash
# Whole files and inclusive, 1-indexed ranges (both - and .. work)
ripseek read src/main.rs:1-40 src/lib.rs:200..260 Cargo.toml

# Line windowing with --skip / --limit or --lines
ripseek read src/lib.rs --skip 100 --limit 50
ripseek read src/lib.rs --lines 101-150

# Track read coverage in a session to skip unchanged re-reads
ripseek read src/main.rs:1-80 --session task-1
ripseek read --delta src/main.rs:1-80

# JSONL records for tooling
ripseek read --json src/main.rs:8-20 src/lib.rs:1
```

Targets can mix whole files, single lines, and `START-END` / `START..END` ranges, and `--skip`/`--limit` or `--lines` apply to whole-file targets. When `--session <ID>` or `--delta` is used, unchanged covered reads return a compact `@<short_hash>` stub; content changes invalidate coverage automatically. Scoped facts in `.ripseek/facts.json` are attached automatically. Out-of-range ends are clamped with a warning; missing, directory, or invalid targets error and make the command exit `2`, while valid targets still print.

On Windows, quote drive paths that carry a range:

```powershell
ripseek read "C:\work\app\src\main.rs:2-4" Cargo.toml
```

## Apply validated edits, hooks, and undo checkpoints

Create `edits.json`:

```json
[
	{ "file": "src/main.rs", "search": "old_call()", "replace": "new_call()" },
	{ "file": "src/lib.rs", "search": "Session::new()", "replace": "Session::with_config(cfg)" }
]
```

Apply it:

```bash
ripseek edit --patch-file edits.json
```

Pipe a payload through stdin when a tool generates it:

```powershell
'[{"file":"src/main.rs","search":"old()","replace":"new()"}]' | ripseek edit --stdin
```

```bash
printf '%s' '[{"file":"src/main.rs","search":"old()","replace":"new()"}]' | ripseek edit --stdin
```

Every edit is checked before any file is written. `search` must match exactly once per file (falling back once to whitespace-normalized matching). Pre hooks in `.ripseek/hooks.json` run before checkpointing and writes; any changed file inside the workspace is snapshotted under `.ripseek/undo/<batch-id>/` (before/after bytes, hashes, and durable journal) before atomic rename, and post hooks receive `RIPSEEK_BATCH_ID`. Commit failures report the checkpoint ID and per-file outcomes and roll back replaced files; `undo` restores only files still at the expected revision and preserves intervening edits unless `--force` is passed.

Guard an operation with expected revision, span, or enclosing symbol, then preview and commit a reusable plan:

```json
[
  {
    "file": "src/main.rs",
    "search": "old_call()",
    "replace": "new_call()",
    "expected_hash": "@<12-or-more-hex-prefix>",
    "expected_span": { "start": 24, "end": 33 },
    "expected_symbol": "main"
  }
]
```

```bash
# Preview without hooks, checkpoints, or writes; stderr prints `plan: rsp1.<payload>.<checksum>`
plan=$(ripseek edit --patch-file edits.json --dry-run 2>&1 >/dev/null | sed -n 's/^plan: //p')

# Revalidate the revision/spans and commit; stale plans abort before any write
ripseek edit --plan "$plan"
```

Conflict failures report typed records with the latest file revision and affected range so an agent can refresh the target and retry; moved pre-existing syntax errors are ignored while newly introduced ones warn on stderr.

Verify or roll back:

```bash
# Condense compiler/test diagnostics
ripseek err -- cargo test --no-run

# Inspect or restore edit checkpoints (preview safely with --dry-run)
ripseek undo --list
ripseek undo --dry-run
ripseek undo
ripseek undo --id batch-2026... --force

# Bypass hooks or auto-rollback if a strict post hook fails
ripseek edit --patch-file edits.json --no-hooks
ripseek edit --patch-file edits.json --rollback-on-hook-fail
```

## Condense build, test, and compiler failures

```powershell
# Rust
ripseek err -- cargo check --all-targets
ripseek err -- cargo test --no-run
ripseek err --warnings -- cargo clippy --all-targets

# Java
ripseek err -- mvn test
ripseek err -- gradle build

# Node (Windows needs the .cmd shim)
ripseek err -- npm.cmd run build
ripseek err --warnings -- npm.cmd test
```

```bash
# macOS / Linux equivalents
ripseek err -- cargo check --all-targets
ripseek err -- mvn test
ripseek err -- npm run build
```

`err` merges stdout and stderr, strips ANSI escapes and common progress/download noise, removes repetitive warning blocks unless `--warnings` is passed, and groups actionable anchors with two lines of context. It returns the wrapped command's exit code, so it works as a drop-in wrapper in CI and agent shells.

## Inspect git history, record project facts, and run MCP

```bash
# Compact diff (changed lines only) and git blame slice
ripseek diff --staged
ripseek diff --stat src
ripseek blame src/lib.rs:10-40

# Persist git-trackable team rules attached to read and edit
ripseek memory add "src/mcp/**" "Never write raw diagnostics to process stdout or stderr."
ripseek memory list
ripseek memory check src/mcp/server.rs

# Generate a redacted local bug report draft if ripseek misbehaves (stdout only)
ripseek report --command "ripseek map ." --error "panic at line 12"

# Start the persistent stdio MCP server for an AI coding host
ripseek serve --mcp --root .
```

## Run the full AI coding loop

```bash
# 1. Build/refresh the index (optional) and pack context
ripseek index .
ripseek pack --query "auth middleware token check" --max-tokens 3000

# 2. Orient with structural map & exact symbol lookup
ripseek map src --max-lines 120
ripseek sym verify_token src

# 3. Search shaped code across multiple roots and delta-read slices
ripseek -a --shape --dedup -t rust --max-tokens 2000 "Session" src tests
ripseek read src/session.rs:40-120 src/lib.rs:1-25 --session task-1

# 4. Assess blast radius, apply checkpointed edits, and verify
ripseek impact verify_token --file src/auth.rs
ripseek edit --patch-file edits.json --rollback-on-hook-fail
ripseek err -- cargo test --no-run
ripseek diff --stat
```

For persistent MCP setups and copy-paste snippets for `AGENTS.md`, `GEMINI.md`, and `CLAUDE.md`, see [AI Agent Integration](/docs/ai-agents/).

## Script and CI recipes

```bash
# Machine-readable search records; keep stderr free for diagnostics
ripseek --json -F "needle" src > matches.jsonl
ripseek --stats -F "needle" src 2> stats.txt > /dev/null

# Deterministic snapshot for diffing
ripseek --sort --json -t rust "use std" . > before.jsonl

# Fail on missing targets in read, but keep valid output
if ! ripseek read src/main.rs:1-20 missing.txt > out.txt; then
	echo "read reported an invalid target"
fi
```

Important wrapper rules:

- Search exits `0` when it completes, **including zero matches**. Inspect stdout or JSONL instead of treating exit code `1` as "no matches".
- `read` exits `2` when any target is invalid, missing, a directory, or unreadable, even if earlier valid targets printed.
- `edit` exits `2` when validation fails or conflicts occur; no files were modified.
- `err` returns the wrapped command's exit code; on Unix a signal termination maps to `128 + signal`.

## Shell cheat sheet

| Task | Windows PowerShell | Windows cmd.exe | macOS / Linux |
| --- | --- | --- | --- |
| Regex search | `ripseek -a "fn\s+main" src` | `ripseek -a "fn\s+main" src` | `ripseek -a 'fn\s+main' src` |
| Literal with punctuation | `ripseek -a -F "foo.bar(" .` | `ripseek -a -F "foo.bar(" .` | `ripseek -a -F 'foo.bar(' .` |
| Literal subcommand word | `ripseek -a -- "map" .` | `ripseek -a -- "map" .` | `ripseek -a -- map .` |
| Wrap a Node build | `ripseek err -- npm.cmd run build` | `ripseek err -- npm.cmd run build` | `ripseek err -- npm run build` |
| Pipe edit JSON | `'<array>' \| ripseek edit --stdin` | `ripseek edit --patch-file edits.json` | `printf '%s' '<array>' \| ripseek edit --stdin` |
| Parse JSONL | `ripseek --json ... \| ForEach-Object { $_ \| ConvertFrom-Json }` | use a JSON tool | `ripseek --json ... \| jq` |

## Related reference

- Every flag, output format, and exit code: [CLI Reference](/docs/cli-reference/)
- JSONL field definitions and edit input schema: [JSON Output & Tooling Schemas](/docs/json-schemas/)
- When something does not work as expected: [Troubleshooting & FAQ](/docs/troubleshooting/)
