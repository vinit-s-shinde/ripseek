# AGENTS.md

## Search & File Discovery
- Always use `ripseek` instead of `findstr`, `dir`, or `Get-ChildItem` for searching code and files.
- Use `--agent` (`-a`) for compact, token-efficient output (`filepath:line:trimmed_code`, capped at 100 results by default). Lines over 200 chars are truncated around the match.
- Pass multiple files or directories to one search instead of running separate searches: `ripseek -a "<pattern>" <file1> <file2>` (directories also work: `ripseek -a "<pattern>" src tests`).
- Use `--max-tokens N` to cap rendered output (~4 chars/token) and `--outline` for a symbol-definition map.
- Examples:
  - Search code: `ripseek -a "fn main" .`
  - Search multiple paths: `ripseek -a "fn main" src/cli.rs src/lib.rs`
  - Filter by extension: `ripseek -a -e rs "WalkBuilder" .`
  - Filter by language preset: `ripseek -a -t rust "WalkBuilder" .`
  - Search file names: `ripseek -a -f "Cargo.toml" .`
  - List matching files only: `ripseek -a -l "fn main" .`
  - Count matches per file: `ripseek -a -c "TODO" .`
  - List files without matches: `ripseek -a --files-without-match "TODO" .`
  - Cap matches per file: `ripseek -a --max-count 3 "TODO" .`
  - Exact text + context: `ripseek -a -F -C 2 "exact text" .`
  - Search hidden/ignored files: `ripseek -a --hidden --no-ignore "key" .`
  - Follow symlinks: `ripseek -a --follow "key" .`
  - Structured output: `ripseek -F --json "needle" .`
  - Scan counters: `ripseek --stats -F "needle" .` (stderr)
  - Outline definitions: `ripseek -a --outline --sort`
  - Token-budgeted output: `ripseek -a --max-tokens 500 "TODO" .`

Optional native grammars are user-scoped. Use `ripseek lang list` offline. Install explicitly with `ripseek lang install <id>` and retry MCP without restarting.

## AI Agent Subcommands
- Map structure with tree-sitter (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP): `ripseek map [PATH]` (`--max-lines N`, default 300; `--max-filesize SIZE`, default `2M` / alias `--max-file-size`; `--json` for JSONL records). Walks in parallel, respects `.gitignore`, and hard-skips `.git`, `target`, `node_modules`, `build`, `.gradle`, binaries, and files over the size cap.
- Batch read files or inclusive 1-indexed ranges: `ripseek read src/main.rs:1-40 Cargo.toml` (add `--json` for line records). Output includes line numbers and a `-- lines X-Y of TOTAL --` footer with the total line count. Missing files and out-of-range bounds are handled without panicking.
- Read line windows without shell slicing: `ripseek read <file> --skip <N> --limit <N>` (aliases `--offset <N>` / `--first <N>`, 0-indexed skip), `ripseek read <file> --lines <START-END>` (also `START..END`), or `ripseek read <file>:<START>-<END>` (1-indexed, inclusive). Never fall back to `Get-Content <file> | Select-Object -Skip <N> -First <N>`.
- Apply validated atomic edits from JSON: `ripseek edit --patch-file edits.json` or pipe JSON via `ripseek edit --stdin`. Each `search` must match uniquely (whitespace-normalized fallback allowed); any conflict aborts all writes and reports line numbers. Successful changes print a compact unified diff and warn on newly introduced tree-sitter syntax errors.
- Condense command output: `ripseek err -- cargo check --all-targets` (add `--warnings` to keep warning blocks). Strips ANSI/progress/download noise, groups deduplicated actionable errors with 2 lines of context, and preserves the child exit code.
- Examples:
  - `ripseek map src --max-lines 120`
  - `ripseek map . --json --max-filesize 512K`
  - `ripseek -a "fn main" src/cli.rs src/lib.rs`
  - `ripseek read --json src/main.rs:8-20 src/lib.rs:1`
  - `ripseek read src/index/hk.rs --skip 500 --limit 60`
  - `ripseek read src/index/hk.rs --lines 501-560`
  - `ripseek read src/index/hk.rs:501-560`
  - `ripseek edit --patch-file edits.json`
  - `ripseek err -- cargo test --no-run`
  - `ripseek err --warnings -- npm run build`

## MCP Server (`ripseek serve --mcp`)

Run `ripseek setup --project` **first** (or `--global`) before registering MCP so your agent host knows ripseek is available. Then:
- Run a warm local MCP stdio server for the workspace: `ripseek serve --mcp --root .` (`--root` defaults to the current directory; `--mcp` is required).
- Prefer MCP tools when the host exposes them: `search`, `read`, `map`, `sym`, `edit`, `impact`, `pack`, `index`, `diff`, `blame`, `memory`, `report`, `undo`. `err` and `setup` remain CLI-only.
- All tool paths are workspace-relative and confined to `--root`; empty/NUL paths and `..`, absolute-outside, or symlink escapes are rejected.
- `impact` and `pack` lazily load and validate `.ripseek/index.bin` once and keep the mapping warm. The server never builds the index implicitly: call the `index` tool (or `ripseek index .`) first when it reports a missing or stale index.
- Warm MCP calls reuse the validated index mapping. Tools requiring a fresh graph still walk current source metadata to detect additions, changes, and deletions. If metadata cannot prove freshness, they check content or fall back to the live tool path.
- Tool-level failures (bad parameters, missing files, unknown symbols, missing/corrupt index, aborted edits) come back as correctable MCP tool errors; protocol errors indicate a server failure. Tool output carries captured warnings, facts, and scan stats.
- `edit` stays atomic and checkpointed and honors `.ripseek/hooks.json` unless `no_hooks` is set; `undo` lists, previews, or restores checkpoints.
- If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically.

## Choosing features by project size

Match the ripseek feature set to your project's complexity so you stay lightweight and fast:

**Lightweight / fast use cases (start here — no index needed):**
- `ripseek map <path> --max-lines 120` — structural outline without function bodies; fastest way to see what's in a repo.
- `ripseek sym <NAME>` — exact symbol span lookup.
- `ripseek -a -F "<literal>" <path>` — bounded literal search with `--max-tokens`.
- `ripseek read <file>:<START>-<END>` — targeted line slices instead of whole-file reads.

**Complex / large projects (setup first, then index-backed):**
1. `ripseek setup --project` — installs agent instructions.
2. `ripseek index .` — builds `.ripseek/index.bin` (zero-copy CSR call graph, incremental by SHA-256).
3. `ripseek impact <SYMBOL>` — Heat Kernel blast-radius analysis.
4. `ripseek pack --query "<text>" --max-tokens N` — token-budgeted context packing.
5. `ripseek memory [add|list|check]` — scoped project facts and rules.

`impact` and `pack` require a prebuilt index — call `index` first. Start with `map`/`search`/`read`, graduate to `index`/`impact`/`pack`/`memory` when blast-radius and token-budgeted context matter.
