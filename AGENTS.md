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

## AI Agent Subcommands
- Map structure with tree-sitter (Rust, Java, Python, TypeScript, JavaScript): `ripseek map [PATH]` (`--max-lines N`, default 300; `--max-filesize SIZE`, default `2M` / alias `--max-file-size`; `--json` for JSONL records). Walks in parallel, respects `.gitignore`, and hard-skips `.git`, `target`, `node_modules`, `build`, `.gradle`, binaries, and files over the size cap.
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
