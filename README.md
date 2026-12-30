# ripseek

> **Blazing-fast file, symbol, and Tree-sitter AST search & structural editing for developers and AI agents.**

[![License: Apache 2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)

[![Offline by default](https://img.shields.io/badge/local--first-offline_by_default-green)](https://ripseek.netlify.app/docs/languages/)

mcp-name: io.github.vinit-s-shinde/ripseek

**`rip` + `seek`**: `rip` stands for `ripgrep`-class multi-core Rust speed; `seek` stands for precision file, symbol, and Tree-sitter AST node lookup and structural editing.

`ripseek` is a fast, ignore-aware CLI searcher and coding toolkit (`search`, `index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `sym`, `report`, `diff`, `blame`, `update`, `lang`, `setup`, and `serve`) written in Rust. It pairs parallel directory traversal with agent-first output — compact trimmed lines, file lists, per-file counts, and JSONL — plus the flags developers and AI agents actually reach for: token budgets, minified-line truncation, symbol outlines, optional enclosing-symbol shaping and near-duplicate collapsing, language presets, globs, context, hidden-file overrides, deterministic sorting, per-file match limits, and scan statistics. Subcommands add an incremental memory-mapped call-graph index, blast-radius and API/schema contract analysis, changed-impact linked test selection, token-budgeted context packing, repository LOC reports and snapshots, parallel Tree-sitter structure outlines and project trees for ten built-in language families plus 23 optional verified grammar packs, batch line-addressed reads with hash-based delta stubs, validated atomic edits with automatic undo checkpoints and opt-in quality hooks, scoped repository facts, condensed build/compiler errors, exact symbol extraction, redacted bug-report drafts, compact git diff/blame context, actionable CLI/MCP recovery hints, opt-in empty-search records, secure standalone self-updates, a warm native MCP stdio server (`ripseek serve --mcp`), and `ripseek setup` to safely wire the instructions into installed AI coding agents.

Under the hood it scans bytes, reuses per-worker buffers, memory-maps large files, and streams results through a bounded queue so a full-drive search does not balloon memory.

```powershell
ripseek -a "fn main" .
```

One binary (`ripseek`). Use it as a CLI or run it as a warm MCP server (`ripseek serve --mcp`). No required config; optional hooks, facts, and the binary index live in `.ripseek/`. Predictable output.

---

## Why ripseek

Windows developers usually choose between built-in tools that are convenient but limited, and general-purpose search tools that are powerful but produce output an agent has to reshape. `ripseek` sits in the middle: a focused search surface whose defaults are tuned for code agents.

| Need | Windows built-ins | macOS built-ins | ripgrep | **ripseek** |
| --- | --- | --- | --- | --- |
| Multi-core content search | No | No (`grep`/`find` single-threaded) | Yes | **Yes** |
| Ignore-aware traversal (`.gitignore`, `.ignore`) | No | No | Yes | **Yes** |
| Smart-case by default | No | No (`-i` opt-in) | Opt-in | **Yes** |
| Agent-sized, whitespace-trimmed output | No | No | Compose flags | **Built-in `-a`** |
| Minified-line truncation around the match | No | No | No | **Built-in with `-a`** |
| Token-budgeted output | No | No | Compose `--max-count` | **`--max-tokens`** |
| Symbol-definition outline | No | No | No | **`--outline`** |
| File lists / per-file counts | Partial | `grep -l` / `grep -c` | `-l` / `-c` | **`-l` / `-c`** |
| Built-in JSONL records | No | No | Yes | **Yes** |
| Language presets | No | No | `-t` | **`-t`** |
| Context lines | `Select-String` | `grep -C` | `-C` | **`-C`** |
| Deterministic sorted results | `Sort-Object` | Pipe to `sort` | `--sort` | **`--sort`** |
| Worker-thread control | No | No | `-j` | **`-j`** |
| Memory-mapped large files | No | No | `--mmap` opt-in | **Automatic above 64 KiB** |
| Per-file match limit | No | `grep -m` | `-m` | **`--max-count`** |
| Scan statistics | No | No | `--stats` | **`--stats`** |
| Bounded result memory | No | No | Yes | **Bounded queue** |
| Tree-sitter code map | No | No | No | **`map`** |
| Incremental mmap call-graph index | No | No | No | **`index`** |
| Blast-radius, linked tests, and contracts | No | No | No | **`impact` (`graph`/`deps`)** |
| Token-budgeted context packing | No | No | Compose flags | **`pack` (`budget`)** |
| Batch file/range reader | Partial | `sed` / `head` | `-A`/`-B` | **`read`** |
| Validated atomic edits | No | No | `--replace` | **`edit`** (revision/span/symbol guards, dry-run plans) |
| Automatic pre-edit undo checkpoints | No | No | No | **`edit` + `undo`** |
| Opt-in pre/post quality hooks | No | No | No | **`.ripseek/hooks.json`** |
| Delta-aware repeated reads | No | No | No | **`read --session` / `--delta`** |
| Glob-scoped repo facts on read/edit | No | No | No | **`memory`** |
| Deduplicated error filtering | No | No | `--message-format` | **`err`** |
| Enclosing-symbol result shaping | No | No | No | **`--shape`** |
| Near-duplicate result collapsing | No | No | No | **`--dedup`** |
| Exact symbol definition extraction | No | No | No | **`sym`** |
| Safe redacted bug-report draft | No | No | No | **`report`** |
| Compact git diff and blame | No | No | Compose flags | **`diff` / `blame`** |
| Warm native MCP stdio server | No | No | No | **`serve --mcp`** |

Ripgrep remains the benchmark for general-purpose search and is an excellent tool. `ripseek` focuses on the agent loop: the few operations that dominate AI-assisted coding are first-class flags and subcommands, with a compact agent result cap enabled by default and an optional output token budget. See [BENCHMARKS.md](BENCHMARKS.md) for the measured mixed-corpus Windows results, pending macOS/Linux rows, methodology, and clearly labeled historical 100,000-file results.

### Built for token budgets

- `-a` trims whitespace, suppresses the summary footer, and caps results at 100 by default.
- `-a` also shortens lines longer than 200 characters to a match-centered `...snippet...` window, so one minified bundle cannot consume the whole context window.
- `--max-tokens` estimates output at roughly four characters per token and stops after the last complete record that fits. The human summary is suppressed so the budget is not quietly exceeded.
- `--outline` keeps only common definition lines (`fn`, `function`, `class`, `struct`, `interface`, `def`, `export`, `enum`, `trait`) for a quick map of an unfamiliar repository.
- `--shape` attaches the enclosing function/class/type signature and line span to each match and moves predictable test/mock/generated path hits into a summary group.
- `map --max-per-file N` caps symbols emitted per file (`0` = unlimited) so one large file cannot crowd out the rest of an outline: text adds `... (+M more)` when truncated, and JSON adds `symbols_total`/`symbols_omitted` only for truncated files.
- `--dedup` collapses near-duplicate snippets into one canonical hit with the other locations, and down-ranks repetitive or generated lines.
- `impact` (`graph`/`deps`) combines the CSR call graph, diffusion ranks, linked test files, and API/schema contracts without dumping whole files.
- `pack` (`budget`) builds the densest query-relevant slice under a hard `--max-tokens` cap: full bodies for hot targets, signatures for callers, and boilerplate/duplicates dropped.
- `-l` answers *which files contain this symbol?* in one path per file.
- `-c` answers *how many hits per file?* without dumping every matching line.
- `--json` emits one self-contained record per line, ready for a tool call or a pipe.
- Concurrent reads using the same session ID serialize updates. CLI `--delta` uses the persistent `default` session. MCP `delta: true` keeps history in memory for that connection. Supply a session ID to share history across clients or restarts.
- `read --session <ID>` / `--delta` replaces unchanged file content (or already-covered line ranges) with a compact `unchanged @<short-hash>` stub.
- `read --skip` / `--limit`, `--lines START-END` (or `START..END`), and inline `file:START-END` read exact line windows without shell slicing, with line numbers and total line count metadata.
- `memory` attaches only the scoped facts whose globs match the files touched by `read` or `edit`.
- `--max-count` bounds output per file, not just globally.
- `--stats` reports files scanned, files matched, matching lines, bytes searched, and elapsed time on stderr.

### Built for trust

- Binary files are detected by NUL bytes before their results are committed. Content mode also rejects invalid UTF-8 per file; count and list modes scan bytes directly and can search non-UTF-8 text.
- `--sort` produces a deterministic path/line order, which makes snapshots and diffs stable.
- Smart-case behaves the way developers expect: lowercase searches ignore case; a pattern with uppercase letters becomes case-sensitive.
- `edit` operations can carry optional `expected_hash`, `expected_span`, and `expected_symbol` guards, and `--dry-run` emits a checksummed `rsp1.<payload>.<checksum>` plan token that commit revalidates (payload, original revision, resolved span) before hooks, checkpoints, or writes. Conflicts are typed records with the latest full SHA-256 revision and expected/affected ranges (exposed as MCP `structuredContent`), so an agent can refresh and retry; stale plans fail without modifying files.
- Every `edit` batch saves a validated pre-edit checkpoint under `.ripseek/undo/` with original and expected-after snapshots, hashes, and a durable journal; commit preflights live content and reports the checkpoint ID plus per-file outcomes if replacement fails. `undo` checks paths, snapshot sizes, and SHA-256 hashes, restores only files still at the expected revision, preserves intervening edits, and keeps the checkpoint for recovery unless `--force` explicitly overwrites them. When a fresh index is present, `edit` also prints a non-blocking warning when a change touches a public API symbol with callers.
- Quality hooks are opt-in in `.ripseek/hooks.json`, bypassable with `--no-hooks`, and strict post-hook failures can roll back the edit transactionally with `--rollback-on-hook-fail` or `rollback_on_fail`.
- Invalid regexes, globs, types, sizes, and thread counts fail fast with exit code `2`.
- The binary index is validated before use: 64-byte magic/version header, payload SHA-256 digest, safe `bytecheck` archived validation, and semantic table/CSR checks. Schema version `4` stores lexical owners, qualified names, reference spans and edge evidence alongside sorted name postings. Best-effort `index.stamp` / `index.meta` sidecars let repeat loads skip payload re-hashing, unchanged builds skip re-reading when recorded grammar-pack digest, `(size, nonzero mtime)` metadata and content hashes still match, and unchanged version 4 archives plus sidecars be reused without rewriting; corrupt, truncated, or old-schema files fail safely and are rebuilt from scratch by default builds.
- Without an index, every command behaves exactly as before. When a fresh `.ripseek/index.bin` exists, `sym`, `map`, `search --shape`, and `edit` reuse it automatically and silently fall back to the disk/tree-sitter path if it is missing, stale, out of scope, or corrupt; no command builds an index implicitly. Passing `--timings` on `sym`, `map`, `edit`, or search with `--shape` appends one machine-readable `type: "timings"` JSON line to stderr with reuse state, fallback reason, stages, and counters while keeping stdout unchanged; without it, reuse diagnostics remain silent.
- `ripseek serve --mcp` is a single-workspace, stdio-only server that rejects path escapes (including symlink escapes), returns correctable tool errors with structured recovery hints, keeps diagnostics and warnings out of process stdout/stderr, pre-warms its CPU pool in the background, bounds analysis concurrency with an analysis semaphore of `(pool_threads - 1).max(1)` while reserving lightweight capacity for `read`/`memory`/`report`, cancels read-only requests at checkpoints (session/delta reads are non-read-only), and validates the warm index mapping once per file generation through a shared `OnceLock` cache stamped by size, modified/created timestamps, and Unix `(dev, ino)`.

---

## Quick start

### Install

**One-line installer (recommended):**

Windows PowerShell:

```powershell
irm https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.ps1 | iex
```

macOS / Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh | sh
```

The Windows installer places `ripseek.exe` in `%LOCALAPPDATA%\ripseek\bin` and adds it to your user `PATH`. The macOS/Linux installer places the binary at `~/.local/bin/ripseek` and reminds you if `~/.local/bin` is not on `PATH`.

**Scoop (Windows):**

```powershell
scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json
```

**Homebrew (macOS / Linux):**

```bash
brew install vinit-s-shinde/tap/ripseek
```

**cargo-binstall:**

```bash
cargo binstall ripseek
```

**Winget (once published):**

```powershell
winget install ripseek
```

**From GitHub Releases (prebuilt binaries for Windows, macOS, and Linux):**

Download the latest release binary from [GitHub Releases](https://github.com/vinit-s-shinde/ripseek/releases/latest):

- **Windows (`x86_64`):** `ripseek.exe` or `ripseek-windows-x86_64.zip`
- **macOS (Apple Silicon):** `ripseek-macos` or `ripseek-aarch64-apple-darwin.tar.gz`
- **Linux (`x86_64`):** `ripseek-linux` or `ripseek-x86_64-unknown-linux-gnu.tar.gz`

Extract `.tar.gz` archives and place `ripseek` on your `PATH` (`chmod +x ripseek` if needed), or use Scoop/Homebrew above.

### Optional tree-sitter grammars

**Local-first and offline by default.** Only explicit `ripseek lang install`, `ripseek lang update`, and `ripseek update` commands use the network. Project code is never uploaded.

```sh
ripseek lang list --available
ripseek lang install cpp
ripseek lang info cpp
ripseek lang list --installed
ripseek lang update cpp
ripseek lang update --all
ripseek lang remove cpp
```

For offline setup use `ripseek lang add <library> --catalog <trusted-catalog>`. See the [language guide](https://ripseek.netlify.app/docs/languages/) for supported files, storage, and the trust model.

### Update a standalone binary

```sh
ripseek update --check
ripseek update
ripseek update --force
```

`ripseek update` installs the latest stable GitHub release for your platform with no setup. `--check` reports whether a newer release is available without downloading an archive. `--force` also allows a same-version reinstall. GitHub's SHA-256 digest is checked when provided.

Use `brew upgrade ripseek`, `scoop update ripseek`, or `cargo install ripseek --force` for installations managed by those tools. Restart running MCP servers after updating. See the [update guide](https://ripseek.netlify.app/docs/commands/update/) for supported release targets and recovery.

### Build from source

**Prerequisite:** a recent stable Rust toolchain (2021 edition). `ripseek` builds on Windows, macOS, and Linux; macOS and Linux also need a working C compiler (`xcode-select --install`, `gcc`, or `clang`) for the tree-sitter grammar crates. On Windows, install Visual Studio C++ Build Tools with the **Desktop development with C++** workload so the MSVC linker is available — see [Building on Windows](#building-on-windows).

```powershell
# From crates.io (compiles from source)
cargo install ripseek

# Install the latest commit directly from GitHub
cargo install --git https://github.com/vinit-s-shinde/ripseek

# Or build from a local checkout
cargo build --release
.\target\release\ripseek.exe --version

# Or install from a local checkout onto your PATH
cargo install --path .
ripseek --help
```

On macOS and Linux:

```bash
# From crates.io (compiles from source)
cargo install ripseek

# Build and install from a local checkout
cargo install --path .
ripseek --version
```

Run your first search (install first, or use `.\target\release\ripseek.exe` on Windows or `./target/release/ripseek` on macOS/Linux):

```powershell
ripseek -a "fn main" src
```

```text
src\main.rs:3:fn main() {
```

Examples below assume `ripseek` is on `PATH` via `cargo install --path .`. `-a` (`--agent`) is the recommended mode for AI agents and scripts. Drop it for normal human-readable output with a timing summary.

---

## Usage

### Search code

```powershell
# Regex search, smart-case by default
ripseek -a "fn\s+main" .

# Literal search: regex metacharacters are not special
ripseek -a -F "foo.bar(" src

# Force case-insensitive or case-sensitive matching
ripseek -a -i "Needle" .
ripseek -a -s "Needle" .
```

### Show surrounding context

```powershell
ripseek -a -F -C 2 "unwrap()" src
```

Context lines use `-` instead of `:` between the path, line number, and text. Human output inserts `--` between disjoint groups. Context lines do not count against `--max-results`, and after-context following the final match is still printed.

### Find by file name

```powershell
ripseek -a -f "Cargo.toml" .
ripseek -a -f -t rust "main" .
```

### List matching files or count hits

```powershell
# Every matching path exactly once — ideal when an agent only needs the file set
ripseek -a -l "unsafe" .

# Matching-line counts per file
ripseek -a -c -t rust "TODO" .
```

```text
src\lib.rs:2
src\searcher.rs:4
```

`-c` counts matching lines, not every occurrence within a line.

### Find files without matches

```powershell
ripseek -a --files-without-match -t rust "TODO" .
```

This reads each candidate file until the first hit and prints the paths that contain no match. Binary files are skipped. `--files-without-match` conflicts with `-f`, `-l`, and `-c`.

### Limit matches per file

```powershell
ripseek -a --max-count 3 "unwrap()" src
ripseek -a -c --max-count 5 -t java "catch" .
```

`--max-count` stops scanning a file after `N` matching lines and moves to the next file. It applies to content and count modes; `-l` and `--files-without-match` already stop at their first match. `--max-count 0` suppresses content and count results.

Use `--explain-no-match` with `--json` or `--agent` to report a completed search that returned zero results in the selected mode; it conflicts with `--loc`. JSON output emits one `search_no_match` record, and agent output emits one line starting with `search_no_match` and a tab followed by the same JSON object. The record includes `results: 0`, `scope` (`base`, `paths`), `mode` (`content`/`file_names`/`files_with_matches`/`files_without_match`/`count`), `pattern_mode` (`literal`/`regex`), `case_insensitive`, `filters` (`ext`, `types`, `globs`, `max_filesize`, `hidden`, `no_ignore`, `follow`, `outline`), and `files_scanned`. Searches with matches keep their existing output, and zero caps (`--max-results 0`, `--max-count 0`, `--max-tokens 0`) produce no record. If an opt-in search reaches zero results after a traversal or read error, it exits `2` with `search could not read one or more entries` (`search_execution`, parameter `paths`) instead of emitting a zero-result record. The record follows the normal token budget.

### Cap output by token budget

```powershell
# Stop after roughly 2,000 output tokens
ripseek -a --max-tokens 2000 "unwrap()" src

# Keep JSONL parseable inside a token budget
ripseek --json --max-tokens 500 -F "needle" .
```

The estimate uses four characters per token and counts the trailing newline. Records are written whole or not at all, so a JSONL stream never ends mid-object. In streaming modes, once the budget is reached workers receive a stop signal and remaining files are abandoned. Collecting modes (`--sort`, `--shape`, `--dedup`) complete the scan before rendering, so the budget truncates only the output and cannot undo the scan work.

### Truncate minified lines automatically

```powershell
ripseek -a -F "API_KEY" dist
```

In agent mode, any line longer than 200 characters is reduced to a window centered on the match, with `...` on each truncated end. Short lines are only whitespace-trimmed. JSON output always contains the full source line.

### Map definitions with an outline

```powershell
# Every common definition in the repository
ripseek -a --outline

# Only definitions that also match a pattern
ripseek -a --outline -F "Session" src
```

`--outline` recognizes line-leading definitions such as `fn main`, `pub async fn`, `public class Widget`, `private struct Config`, `interface User`, `def run`, `export const`, `enum`, and `trait`. The filter is anchored to the start of the line, so mentions in comments, strings, or ordinary expressions are ignored. When no pattern is supplied, every definition line is shown. A lone argument that names an existing file or directory is treated as the search root, so `ripseek -a --outline src` maps `src`. A supplied pattern is combined with the outline filter using AND; pass an explicit path (for example `ripseek -a --outline class .`) when the first argument is a pattern.

### Shape results with enclosing symbols (`--shape`)

```powershell
# Agent output: each supported-language match gets an enclosing symbol line
ripseek -a --shape --sort "fn main" src

# Human and JSONL output carry the same annotations
ripseek --shape "Session" src
ripseek --json --shape "Session" src
```

`--shape` is opt-in and leaves default, `-a`, and `--json` output unchanged when omitted. For matched files in the tree-sitter languages (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP, up to 2 MiB), it attaches the enclosing function, method, class, struct, interface, or type name, normalized signature, and exact 1-indexed `start_line`..`end_line` span. In text output the annotation appears on an indented line such as `  in function main L12-20: fn main()`. Plain text and unsupported-language hits still appear normally without symbol metadata. When a fresh `.ripseek/index.bin` covers the requested roots, indexed matched files reuse archived symbol ranges instead of being re-parsed; unindexed files still use tree-sitter, and missing, stale, or corrupt indexes silently fall back to disk parsing. Regex/text matching itself always scans disk.

Hits under obviously noisy paths — tests, mocks, fixtures, snapshots, generated/vendored output, and minified or generated-file markers — are moved after source hits behind a `tests / mocks / generated: N hits in M files` summary (or a `group_summary` JSONL record). `--shape` applies only to content searches and conflicts with `-f`, `-l`, `-c`, and `--files-without-match`.

### Collapse near-duplicates (`--dedup`)

```powershell
# Show each distinct match once, with similar locations attached
ripseek -a --dedup --sort "make_user" src

# Deterministic machine-readable deduplication
ripseek --json --dedup --sort "make_user" src
```

`--dedup` is opt-in and applies only to content searches. It tokenizes matched snippets (splitting camelCase/snake_case and dropping language keywords, single characters, and digits), computes Jaccard similarity, and collapses matches at or above `0.6` similarity into one canonical hit plus a `similar_count` / `similar` location list. In text output the canonical line is followed by `  + N similar: path:line, ...` (up to 12 locations, with an overflow count). Low-signal hits — generated paths or lines detected as low-entropy/repetitive boilerplate — are marked `low_signal` / `(low-signal: ...)` and moved after the normal hits while preserving deterministic path/line order under `--sort`. `--dedup` and `--shape` can be combined; `--shape` adds symbol/group metadata and `--dedup` collapses the hits.

### Control threads, symlinks, and diagnostics

```powershell
# Cap concurrency on a busy machine
ripseek -a -j 4 -t java "class" .

# Follow symbolic links (opt-in)
ripseek -a --follow "needle" .

# Counters go to stderr, so JSONL on stdout stays clean
ripseek --json --stats -F "needle" .
```

`-j` defaults to logical CPUs. Sorted searches can use multiple workers when the result count is uncapped; a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal uses a single sorted worker for deterministic selection. `--follow` is off by default to avoid cycles and surprising traversal outside the search root. `--stats` prints:

```text
files scanned: 76701
files matched: 12910
matching lines: 12910312
bytes searched: 1.42 GiB (1524629504 bytes)
elapsed: 184.84 ms
```

Counters reflect work actually performed. `-l` stops a file at its first hit, so its matching-line total counts observed matches, not every occurrence in that file.

### Filter by language, extension, or glob

```powershell
# Built-in language presets (repeatable; types are OR-ed together)
ripseek -a -t rust -t ts "fetch" .

# Single extension filter (leading dot is optional)
ripseek -a -e rs "WalkBuilder" .

# Gitignore-style includes and excludes
ripseek -a -g "*.rs" -g "!target/**" "needle" .
```

`-t` and `-e` can be combined; both filters must pass. Type presets are extension-based, not content-based.

### Search hidden or ignored files

```powershell
ripseek -a --hidden -t ts "apiKey" .
ripseek -a --no-ignore -t rust "generated" .
ripseek -a --hidden --no-ignore "secret" .
```

By default, hidden entries and files matched by `.ignore` / `.gitignore` are skipped. `--hidden` and `--no-ignore` are independent overrides.

### AI-agent subcommands

In addition to flat `ripseek <PATTERN> [PATHS]...` searches, sixteen subcommands cover the rest of the agent loop (`setup` and `serve` are documented separately below). Subcommands cannot be combined with flat search flags; use `--` when searching for a literal subcommand word such as `map`.

```powershell
# 1. Structural code map with tree-sitter (parallel walk; respects .gitignore; skips .git, target, node_modules, build, .gradle, .ripseek, dist, .next, venv, .venv, __pycache__, vendor, binaries; text-mode directory output includes a sorted Project files tree)
ripseek map src --max-lines 120
ripseek map . --json --max-filesize 2M --max-per-file 8

# 2. Batch file and inclusive line-range reader (1-indexed), with optional delta stubs
ripseek read src/main.rs:1-40 Cargo.toml
ripseek read --json src/main.rs:8-20 src/lib.rs:1
ripseek read src/index/hk.rs --skip 500 --limit 60
ripseek read src/index/hk.rs --lines 501-560
ripseek read src/index/hk.rs:501-560
ripseek read --session agent-1 src/main.rs:1-40
ripseek read --delta src/main.rs:1-40

# 3. Validated atomic batch edits from JSON (- or --patch-file), with automatic checkpoints and opt-in hooks
ripseek edit --patch-file edits.json
ripseek edit --patch-file edits.json --dry-run            # stdout diff + stderr `plan: rsp1...`
ripseek edit --plan rsp1.<payload>.<checksum>             # revalidate revision/spans, then commit
ripseek edit --patch-file edits.json --no-hooks
ripseek edit --patch-file edits.json --rollback-on-hook-fail
'[{"file":"src/main.rs","search":"old()","replace":"new()"}]' | ripseek edit --stdin

# 4. Inspect or restore automatic pre-edit checkpoints
ripseek undo --list
ripseek undo --dry-run
ripseek undo
ripseek undo --id batch-2026...
ripseek undo --id batch-2026... --force

# 5. Manage glob-scoped facts attached to matching reads and edits
ripseek memory add "src/auth/**" "auth tokens use UTC seconds"
ripseek memory list
ripseek memory check src/auth/token.rs

# 6. Run a command and show deduplicated actionable errors with 2 lines of context
ripseek err -- cargo check --all-targets
ripseek err --warnings -- npm run build

# 7. Find a symbol definition by exact name (signature + body, or signature only)
ripseek sym SearchConfig src
ripseek sym SearchConfig . --signature-only --json

# 8. Prepare a safe, redacted bug report draft and prefilled issue URL (stdout only; never posts)
ripseek report --command "ripseek --json needle ." --error "broken JSON" --notes "seen with -C 2"
ripseek report --command "ripseek needle ." --error "panic" --json
ripseek feedback --error "broken JSON"

# 9. Compact uncommitted git changes and line ownership
ripseek diff
ripseek diff --staged --stat
ripseek blame src/lib.rs:10-20 --json

# 10. Build or inspect the incremental memory-mapped call-graph index, or count repository lines
ripseek index
ripseek index src --rebuild
ripseek index . --stats
ripseek index . --check --json
ripseek index . --loc
ripseek index . --loc --loc-refresh
ripseek index . --loc --loc-cached --json

# 11. Analyze blast radius, linked tests, and API/schema contracts for a symbol or changed files
ripseek impact helper src --json
ripseek deps helper src --file src/lib.rs
ripseek impact --changed --staged --json

# 12. Run tests linked to the current changes
ripseek test --dry-run
ripseek test --staged --json

# 13. Pack the densest relevant context slice under a hard token budget
ripseek pack --query "auth middleware" --max-tokens 4000
ripseek budget --query "auth middleware" --max-tokens 4000 --json

# 14. Manage optional native grammar packs
ripseek lang list
ripseek lang list --available
ripseek lang install cpp
ripseek lang info cpp
ripseek lang add <pack-file> --catalog <catalog-file>

# 15. Check for or install a secure standalone update
ripseek update --check
ripseek update

# 16. Serve the warm MCP tools over stdio for an MCP client
ripseek serve --mcp --root .
```

- **`map [PATH]`** walks in parallel, reusing one tree-sitter parser per worker, and extracts imports, classes, interfaces, structs, enums, traits, `impl` blocks, and function/method signatures (with bodies stripped) for Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP. For a non-empty directory, normal text output starts with `Project files:` and a sorted ASCII tree (`├──`/`└──`/`│   `), then a blank line and `Code structure:` before the outline; JSON output stays outline-only. Empty directories and direct single-file output remain outline-only. Both tree and outline use the same ignore-aware walk, which hard-skips `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor`. Recognized built-in languages and installed optional grammar packs (see `ripseek lang`) are outlined; unsupported text/config files (`.toml`, `.json`, `.md`, `.astro`) report path, line count, and `supported: false`, while other unsupported extensions are skipped. Files larger than `--max-filesize SIZE` (default `2M`, alias `--max-file-size`) are skipped before reading. Files are prioritized by symbol count, then recency so capped output moves on to the next-highest-priority file; `--max-lines N` (default `300`) caps only outline entries and not the project tree, blank separator, or `Code structure:` header (`--max-lines 0` still shows those in text mode while emitting no JSON records), and `--json` emits one JSON object per file with `symbols`. `--max-per-file N` (alias `--max-symbols-per-file`, default `0` = unlimited; ignored when mapping a single file directly) caps symbols per file: text appends `  ... (+M more)` (counted toward `--max-lines`) when a file is truncated, and JSON adds `symbols_total`/`symbols_omitted` only for truncated files. When a fresh `.ripseek/index.bin` covers `PATH`, `map` reuses archived files, symbols, and imports (unsupported text files are still walked from disk); missing, stale, corrupt, or out-of-scope indexes silently fall back to the disk/tree-sitter path, and `map` never builds an index.
- **`read <TARGETS>... [--skip <N> | --lines <RANGE>] [--limit <N>] [--json] [--session <ID>] [--delta]`** memory-maps non-empty files (with a buffered fallback) and scans lines lazily with `memchr`, printing `== target ==` headers plus `LINE | CONTENT` and a `-- lines X-Y of TOTAL --` footer with the total line count. Targets may be plain paths, inline ranges (`path:START-END`, `path:START..END`, or `path:LINE`; 1-indexed inclusive), or paths combined with `--skip <N>` (alias `--offset`, 0-indexed) and `--limit <N>` (alias `--first`, max lines), or selected globally with `--lines START-END` / `--lines START..END` (1-indexed inclusive; conflicts with `--skip`/`--limit`; inline ranges take precedence). Only selected lines are decoded as lossy UTF-8. `--json` emits `{"type":"line","path","line","text","total_lines"}` records. Missing files are reported on stderr while remaining targets are still read (exit code `2`); out-of-range slices are clamped with a warning without panicking. With `--session <ID>` (or `--delta`, which uses the `default` session), full-file SHA-256 hashes and covered line ranges are saved under `.ripseek/sessions/<ID>.json`; unchanged content and already-covered requests print `== target ==\nunchanged @<12-hex>` (JSON `{"type":"unchanged","path","hash","short_hash","text"}`) instead of repeating lines. Matching facts from `.ripseek/facts.json` are appended to stdout after the content (`== facts ==` or JSON `fact` records).
- **`edit`** validates every edit across all target files before writing anything. Each operation accepts optional guards against the original file: `expected_hash` (full SHA-256 or 12-64 hex prefix, optional `@`/`sha256:`), `expected_span` (0-based half-open original-byte range of the resolved match: `{start,end}`, `{start_byte,end_byte}`, or `[start,end]`), and `expected_symbol` (exact enclosing non-import declaration name). `search` must match exactly once; if there is no exact match, a whitespace-normalized fallback is tried. Zero or multiple matches, failed guards, or stale/mismatched plans abort all writes and report typed conflicts (`revision_mismatch`, `span_mismatch`, `symbol_mismatch`, `stale_plan`, `plan_mismatch`, `ambiguous_match`, `not_found`) carrying the latest full revision and expected/affected ranges; over MCP they are returned as `structuredContent`. `--dry-run` validates, prints the diff, and emits a stateless checksummed `plan: rsp1.<hex-payload>.<checksum>` token on stderr without hooks, checkpoints, or writes; `--plan <TOKEN>` (alone or with the matching payload) revalidates payload, original revisions, and resolved spans before hooks or writes and produces the same diff. Changed files are checked with tree-sitter by mapping original `ERROR` spans forward through the sequential edits, ignoring moved pre-existing errors and warning only on newly introduced syntax errors. After validation and plan replay, configured pre hooks from `.ripseek/hooks.json` run before any checkpoint or write (unless `--no-hooks` is passed); a strict pre failure aborts with no files modified. A changed batch then creates an automatic checkpoint under `.ripseek/undo/<batch-id>/` with original and expected-after snapshots, hashes, and a durable `journal.ndjson`, preflights live content before each replacement, writes atomically via a temp file in the same directory and a rename, and runs configured post hooks. Partial commit failures report the checkpoint ID and per-file outcomes; files replaced before the failure are rolled back, while any rollback conflict keeps the checkpoint for recovery. Kept edits are shown as a compact unified diff on stdout. Strict post-hook failures exit `2` with changes and the checkpoint kept unless `.ripseek/hooks.json` sets `rollback_on_fail` or `--rollback-on-hook-fail` is passed, in which case the checkpoint restores the original files, is removed, and no diff is printed. Matching facts are printed to stderr as `fact [glob] fact`. Large diffs fall back to a linear `-/+` rendering instead of allocating a huge LCS matrix. When a fresh `.ripseek/index.bin` covers changed files, `edit` also prints a non-blocking stderr warning `warning: <file>: edit modifies public API symbol '<name>' with <N> caller(s)` when the changed line range intersects an archived public symbol with callers; insertion-only edits inside a symbol body are detected too. Missing, stale, corrupt, or uncalled/private targets stay silent, and the warning never blocks writes or changes the exit code.
- **`undo [--list] [--id <BATCH_ID>] [--dry-run] [--force]`** lists automatic edit checkpoints or restores original file bytes and permissions. Each version-2 checkpoint manifest records relative paths, before/expected-after SHA-256 hashes, sizes, timestamps, and permissions alongside `files/NNNN.snapshot` and `files/NNNN.after` copies plus an append-only `journal.ndjson` of batch states and per-file outcomes (legacy version-1 manifests remain readable). Restore defaults to the newest checkpoint, validates workspace containment, relative paths, snapshot sizes, and snapshot hashes, refuses symlink/directory targets, and restores only files whose live content still matches the expected after-edit revision (files already at the pre-edit revision are reported unchanged). Intervening edits are preserved and the checkpoint is kept for recovery, while `--force` explicitly overwrites them; `--dry-run` validates and previews without changing files or deleting the checkpoint. Edits targeting files outside the workspace root are rejected before any write because they cannot be checkpointed safely.
- **`memory [add <GLOB> <FACT> | list [--json] | check [PATHS]... [--json]]`** maintains git-trackable `.ripseek/facts.json` (omitting the action defaults to `list`). Globs support `*`, `?`, and `**` path components; patterns without `/` match a basename at any depth. `add` reports when an identical glob/fact pair already exists, `check` validates the store or prints facts matching the given paths, and `read`/`edit` automatically attach matching facts to touched files. Malformed facts are non-fatal warnings for `read`/`edit` but fail `memory` commands with exit code `2`.
- **`err -- <COMMAND>...`** combines stdout and stderr, strips ANSI escape sequences by scanning bytes with `memchr` (borrowing clean output without allocating and copying only when escapes are removed), progress bars, download/build noise, and repetitive warning blocks unless `--warnings` is passed. Actionable lines (`error[E...]`, `ERROR`, `TS####`, `Exception`, and `file:line:col`) are grouped with two lines of context, deduplicated, and printed to stdout. The wrapped command's exit code is preserved.
- **`sym <NAME>... [PATH]`** walks files respecting ignore rules (hard-skipping `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` below the root, plus binaries and files over 2 MiB), parses supported languages with tree-sitter, and returns exact definitions for one or more names in a single traversal. A trailing existing or path-like file/directory is treated as `PATH`; use `--path PATH` to disambiguate. Human output prints `== path:START-END (kind name) ==` followed by the full declaration body; `--signature-only` prints just the normalized signature. `--json` emits newline-delimited symbol records. A fresh-index miss includes up to three close name suggestions in CLI human output or a `symbol_not_found` JSON record. Over MCP, an indexed miss with suggestions returns a successful result carrying the rendered hint and recovery metadata (`parameter: "name"`, suggestion `Set name to ...`), while a rendered miss with no suggestions returns an `isError` tool error `no symbol named ... found` (`symbol_not_found`). A direct file path is accepted. When a fresh `.ripseek/index.bin` covers the requested path, archived symbol lookups and spans are reused instead of re-parsing the tree; missing, stale, corrupt, or out-of-scope indexes silently fall back to the disk walk, and `sym` never builds an index. No matches without a close indexed suggestion remain a successful empty CLI result; missing paths, invalid/empty names, and CLI parse errors exit with code `2` and print recovery hints.
- **`report`** (alias `feedback`) builds a safe Markdown bug-report draft and a prefilled `https://github.com/vinit-s-shinde/ripseek/issues/new?title=...&body=...` URL on stdout; it never posts or accesses the network. Inputs are `--command`, `--error`, `--notes`, `--timings`, and `--json`. Optional `--timings` accepts an inline JSON object (`stages`/`counters`/`timings` nesting or flat names), `key=value` pairs (space/comma/semicolon/pipe separated, optional `ms` suffix and `stages.`/`timing.`/`counters.` prefixes), or `@FILE` (reads at most the first 64 KiB locally). Only fixed allowlisted stage and counter names with finite nonnegative numeric values up to `1e12` are kept; unknown names and string, boolean, negative, or oversized values are dropped. It records the crate version, OS, architecture, and redacts GitHub/AWS/Google tokens, private keys, `Bearer` headers, secret assignments/flags/query parameters, and home-directory paths, then truncates command (500 chars), error (4000), and notes (2000). Markdown appends a `## Timing metadata` section (`### Stages` with `ms` units and `### Counters`) when timings are present; `--json` emits one `type: "report"` record with `title`, `body`, `url`, `version`, `os`, and `arch`, plus `timings` (`stages`, `counters`) when non-empty. The Markdown output clearly states it is a draft only. Review the draft with the human developer before submitting through `.github/ISSUE_TEMPLATE/ai-agent-bug.yml`.
- **`diff [PATH] [--staged] [--stat]`** runs `git diff --no-color --no-ext-diff --no-textconv` (adding `--cached` for `--staged` and `-- <PATH>` for a path filter) and prints a compact per-file summary plus changed lines (`path (+A -D)` with `@@` hunk headers and `-`/`+` lines only, context and `diff --git`/`index`/`---`/`+++` noise removed). `--stat` prints `path +A -D` rows and a total `N files changed, +A -D`. Binary files are labeled `(binary)`.
- **`blame <PATH>[:START-END] [--json]`** parses `git blame --line-porcelain` and prints compact line ownership as `SHORT_SHA YYYY-MM-DD Author path:line: text`, optionally limited by a 1-indexed inclusive `:START-END` range or `:LINE`. `--json` emits `{"type":"blame","path","line","sha","author","date","text"}` records. Both git subcommands are read-only, require `git` on `PATH` and an active repository, and exit with code `2` when git is missing or the directory is not a repository; `blame` also exits `2` for invalid ranges or missing files.
- **`index [PATH] [--rebuild] [--stats] [--check] [--loc ...] [--timings] [--json]`** walks the root respecting `.gitignore` (hard-skipping `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, `vendor`, binaries/NUL bytes, invalid UTF-8, unsupported files, and files over `2 MiB`), parses Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP with tree-sitter, and atomically writes schema version `4` `.ripseek/index.bin` plus best-effort `index.stamp`/`index.meta` sidecars. Builds walk file metadata first, then read, hash, and extract candidates in parallel with one parser per rayon worker; unchanged files are reused by recorded grammar-pack digest, `(size, nonzero mtime)`, and content hash, skipping re-reads when metadata still matches `index.meta` and its stored hash still matches the archive, while `--rebuild` always reads and hashes. When an existing schema v4 archive validates and all candidate files, metadata, and files+meta line up one-to-one in strictly sorted path order, the build reuses the archive and sidecars without rewriting them. Large builds (500+ files to read, TTY stderr only) print periodic progress to stderr. The binary stores normalized forward-slash relative paths with language, line count, and SHA-256 hash; sorted integer-interned symbol-name/file-name/stem postings for exact-name/import lookup; symbol stubs (`function`, `method`, `class`, `struct`, `enum`, `trait`, `interface`, `impl` with name, signature, and 1-indexed inclusive line span); imports; lexical owners, qualified names, typed reference spans and edge evidence; raw body call/reference names; and forward (`callees`) plus reverse (`callers`) CSR adjacency arrays. Unchanged files reuse cached stubs, imports, and raw calls by hash; new/modified files are reparsed, deleted files are dropped, and edges are rebuilt cleanly. Rust references use qualified paths and scoped imports first. Fallback resolution prefers same-file definitions, links names with at most 32 definitions to all matching files, and limits high-fanout names to candidate files referenced by the source file's imports; per-source targets are sorted, deduplicated, and capped at 128. The default build prints a compact summary (`files indexed/reused/removed`, `symbols`, `edges`, `index size`, `elapsed ms`) followed by an `index diagnostics:` line (`generation`, `stamp`/`metadata` sidecar statuses, skipped files, metadata/hash cache-reuse counts, and fallback reason); `--timings` additionally prints `index stages:` and adds a `stages` object to JSON diagnostics. `--rebuild` ignores any existing index; `--stats` inspects the existing valid index (files, symbols, imports, raw calls, edges, schema version, size on disk) without rebuilding or checking freshness; `--check` verifies freshness without writing and exits `0` when fresh or `2` when missing/stale/corrupt; `--json` emits one structured JSON record (`type: "index"` including `diagnostics`, `"index_stats"`, `"index_check"`, or `"loc"`). `--loc` reports physical line counts by extension without building/updating `.ripseek/index.bin` and without writing `.ripseek/` state; add `--loc-refresh` to always scan live and atomically write/replace `.ripseek/loc-v1.json`, or `--loc-cached` to read that snapshot with no freshness check, accepting it only if it deserializes and every group satisfies `files > 0`, `code + blank == total`, and no overflow. A missing or invalid snapshot warns and live-scans; a missing snapshot is seeded for the next cached call, while an existing invalid snapshot is left unchanged. Ordinary builds never touch `.ripseek/loc-v1.json`. Installed optional grammar packs are indexed too, and cached-file reuse checks the pack digest recorded in `index.meta`.
- **`impact <SYMBOL> [PATH] [--file <PATH>] [--depth <N>] [--time <T>] [--epsilon <EPS>] [--json]`** (aliases `graph`, `deps`) loads the validated index for `PATH`, resolves an exact short or qualified Rust symbol name (for example `crate::config::load`; `--file` disambiguates by relative path or path suffix), traverses callers/callees up to `--depth` (1–64, default `4`), and reports separate direct/transitive caller and callee sections, linked test files grouped by path with symbol lines/distances, and API/schema contracts (`public_api`, `type_declaration`, `import`). Nodes include `qualified` names and optional per-edge `evidence` (source/target, path, spelling, kind `call|method|type|identifier`, resolution `import|alias|path|local|receiver|same_file|name|import_stem`, heuristic flag, line and byte spans). `hk-relax` diffusion defaults to `t=2.0` and `epsilon=0.0001` (`--time`/`--diffusion-time`, `--epsilon`/`--tol`), with bounded support and hub damping so scores stay local instead of leaking into generic helpers such as `log`, `Error`, or `String`. `--changed` (optionally `--staged`) analyzes indexed symbols intersecting current git diff hunks instead of a single symbol; each hunk resolves touched symbols from the baseline (old) or current (new) side, and reports changed files/hunks, touched symbols, impacted callers, public API contracts, linked tests, and any unresolved hunks with an explicit reason. Reports include `generation`, `freshness` (`fresh`/`stale`/`unknown` relative to current sources), and `source_revision` (git `HEAD`). `--json` emits one `type: "impact"` record or `type: "impact_changed"` aggregate; human output prints matching sections, a `graph:` line, and diffusion/unresolved-hunk summaries.
- **`pack --query <TEXT> [PATH] [--max-tokens <N>] [--json]`** (alias `budget`) combines lexical query matches, shaped symbol spans, clone/density signals, graph expansion, and bounded `hk-relax` scores to build one dense context slice. The highest-scoring non-generated targets keep full bodies, callers are rendered as signatures, callees and paired/type declarations are pulled in, and generated, low-entropy, or near-duplicate boilerplate is dropped. An Ising/QUBO objective (relevance unary terms, graph/type-reference pair bonuses, duplicate penalties) is solved deterministically with greedy fill plus 2-opt swaps over at most 200 candidates. `pack` uses a fresh validated `.ripseek/index.bin` when available to seed graph expansion and `hk-relax` ranking, and otherwise falls back to scoring Tree-sitter symbols and file-path keywords directly from disk without creating an index. Per-file work shares a one-file source cache and borrowed import tokens, while zero-index fallback bounds diffusion seeds (at most 3), lexical seeds (8), candidates (200), pool entries (260), and source reads (2 MiB), replaying once only when signature truncation could change the true maximum lexical score so deterministic ranking is preserved. `--max-tokens` (default `4000`) is a hard cap enforced on the rendered human or JSON output using a fast four-characters-per-token estimator; tiny budgets return empty output with exit code `0`.

- **`test [--dry-run] [--staged] [--json]`** analyzes changed files like `impact --changed` and selects linked test targets with package and framework metadata plus representative graph evidence. Rust/Cargo integration tests under a package-relative `tests/` path map to `cargo test [--manifest-path <package>/Cargo.toml] --test <stem>` and other linked Cargo test symbols to `cargo test [--manifest-path <package>/Cargo.toml] <name>`; JS/TS files use `npx vitest run <path>`, `npx jest <path>`, or `node --test <path>`; Python uses `python -m pytest <path>`; Go uses `go test ./<package> -run ^(<names>)$`; Java uses Maven (`mvn [-f <package>/pom.xml] [-Dtest=<stem>] test`), Gradle (`gradle [-p <package>] test [--tests <stem>]`), or fallback `java -cp . <path>`; Ruby uses `rspec <path>` (RSpec) or `ruby <path>` (Minitest); and PHP uses `phpunit <path>`. Targets are deduplicated and sorted by `(package, framework, command)` and expose `path`, `package`, `package_name`, `framework`, `command`, `evidence`, `heuristic`, `direct`, and `symbols`. `--dry-run` prints the planned targets and commands without executing (`--json` emits `type: "test"` with `dry_run: true` and full target metadata; human output shows package, framework, command, direct/indirect selection, resolved/heuristic link, and evidence). Without `--dry-run`, targets run sequentially through the shared command wrapper until one exits non-zero, printing compacted output and returning that exit code (JSON records each target plus `exit_code` and `output`). With no linked test targets it prints `test: no linked test targets found` and exits `0`; missing or corrupt indexes, git errors, and spawn failures exit `2`.
- **`lang <list [--installed | --available] | install <LANG> | add <FILE> [--catalog <PATH>] | update [<LANG> | --all] | remove <LANG> | info <LANG>>`** manages optional native tree-sitter grammar packs for 23 pinned languages (`cpp`, `csharp`, `kotlin`, `swift`, `fish`, `html`, `css`, `json`, `yaml`, `toml`, `markdown`, `sql`, `xml`, `scala`, `groovy`, `clojure`, `dart`, `lua`, `zig`, `astro`, `vue`, `scss`, `graphql`). `list`, `info`, and `remove` work offline; `install` and `update` fetch the official `grammars-v1` release catalog over HTTPS and verify catalog identity, target, size, SHA-256, ABI, minimum `ripseek` version, and a sample parse before loading. `add` installs a trusted local pack with its local catalog offline. Packs live in a user-scoped cache (`RIPSEEK_GRAMMAR_DIR` override), are loaded lazily by AST tools, and refresh per MCP request. See [Supported Languages](/docs/languages/#optional-grammar-packs).
- **`update [--check | --force]`** is the CLI-only standalone updater. It queries the latest stable GitHub Release over HTTPS; `--check` compares installed and latest versions without downloading, and `--force` also allows reinstalling the same version. Downloads verify the platform archive size and GitHub-supplied SHA-256 digest when available, validate platform/architecture and the extracted executable, and stage replacement beside the running binary for atomic rename on Unix or a Windows backup/recovery helper. It never downgrades, and package-manager installs should upgrade via Scoop, WinGet, Homebrew, or Cargo instead. See the [`update` command page](/docs/commands/update/).

### Native MCP server (`ripseek serve --mcp`)
[![ripseek MCP server](https://mcprush.com/badge/vinit-s-shinde-ripseek-mcp/card.svg)](https://mcprush.com/to/vinit-s-shinde-ripseek-mcp?ref=badge)

`ripseek serve --mcp [--root PATH]` runs a warm Model Context Protocol server over `stdio` using the official Rust `rmcp` crate (newline-delimited JSON-RPC). `--root` defaults to the current directory; the workspace root is canonicalized at startup. The server keeps one in-memory engine and validated index mapping alive for the whole session instead of paying process and index startup costs on every tool call.

```powershell
# Serve the current repository over stdio (for an MCP host to launch)
ripseek serve --mcp --root .

# --mcp is required; omitting it fails with exit code 2
ripseek serve
```

The server advertises 13 tools. Each tool accepts one typed JSON object whose schema is generated from the same options as the CLI; path parameters are workspace-relative (`.` is the root). `err`, `setup`, `test`, `lang`, and `update` are intentionally not exposed (they run arbitrary commands, edit agent instruction files, execute tests, manage native grammar packs, or replace the binary), and the MCP `impact` tool resolves a single symbol only (`impact --changed`/`--staged` are CLI-only).

| Tool | CLI equivalent | Annotations |
| --- | --- | --- |
| `search` | flat search (`pattern`, `paths`, filters, context, `outline`, `shape`, `dedup`, `json`, `max_tokens`, `stats`, `explain_no_match`) | read-only |
| `read` | `ripseek read` (`targets`, `skip`/`limit`/`lines`, `json`, `session`, `delta`; implicit `delta` without `session` stays in memory per connection) | non-read-only (may write session state) |
| `map` | `ripseek map` (`path`, `max_lines`, `max_filesize`, `max_per_file`, `json`) | read-only |
| `sym` | `ripseek sym` (`name`, `path`, `json`, `signature_only`) | read-only |
| `edit` | `ripseek edit` (`operations` array of `{file, search, replace}` with optional `expected_hash`/`expected_span`/`expected_symbol`, `no_hooks`, `rollback_on_hook_fail`, `dry_run`, `plan`; typed conflicts in `structuredContent`; use `operations: []` for standalone `plan` commits) | destructive |
| `impact` | `ripseek impact` (`symbol`, `file`, `depth`, `time`, `epsilon`, `json`) | read-only |
| `pack` | `ripseek pack` (`query`, `max_tokens`, `json`) | read-only |
| `index` | `ripseek index` (`rebuild`, `stats`, `check`, `loc`, `loc_cached`, `loc_refresh`, `json`) | non-read-only (can build the index or save a LOC snapshot) |
| `diff` | `ripseek diff` (`path`, `staged`, `stat`) | read-only |
| `blame` | `ripseek blame` (`target` with optional `:START-END`, `json`) | read-only |
| `memory` | `ripseek memory` (`action`: `add`/`list`/`check`, `glob`, `fact`, `paths`, `json`) | non-read-only (writes facts on `add`) |
| `report` | `ripseek report` (`command`, `error`, `notes`, `timings`, `json`) | read-only |
| `undo` | `ripseek undo` (`list`, `id`, `dry_run`, `force`) | destructive |

Set `explain_no_match: true` on the MCP `search` tool to receive the `search_no_match` record without `json: true` or `agent`: normal rendered content stays the first text block, a second raw-JSON text block carries the record, and the record is mirrored in `structuredContent`. The record is separate from the `max_tokens`-budgeted rendered text and is suppressed only by `max_results: 0` or `max_count: 0`; missing/non-directory roots or unreadable traversals fail as tool errors. Recoverable tool errors may include `_meta["ripseek/recovery"]` with `category`, `parameter`, `suggestions`, and optional `next_call` (`{"name": "index", "arguments": {}}` for missing/stale indexes and `{"name": "index", "arguments": {"rebuild": true}}` for corrupt indexes; `index_stale` comes only from `index --check`, and `index_io` has no `next_call`), and append a `Hint: <first suggestion>` block when suggestions exist. Unknown tool names return JSON-RPC invalid params (`unknown_tool`) with recovery data in `error.data`, and schema validation failures use `missing_argument` or `invalid_argument` when determinable. CLI parse and runtime failures print recovery hints to stderr so existing JSONL records remain intact, and `index --stats`/`--check` keep their JSON result on stdout while putting the hint on stderr.

All annotations set `open_world_hint = false`; read-only tools also set `read_only_hint = true` and `idempotent_hint = true`. `edit` and `undo` are marked destructive; `index` and `memory` are non-destructive mutators, while `read` is marked non-read-only and non-idempotent because optional sessions persist state. Over MCP, `read` with `delta: true` and no explicit `session` keeps an implicit in-memory `SessionState` per connection instead of writing shared `.ripseek/sessions/` files; an explicit `session` uses the serialized on-disk store.

**CPU scheduling.** All tool handlers, including warm `impact`, send engine work to the pre-warmed Rayon pool. Tokio waits asynchronously for capacity. Analysis is gated by a semaphore sized to `(pool_threads - 1).max(1)`, leaving reserved capacity for lightweight `read`, `memory`, and `report` calls on multi-worker pools. MCP directory walks reuse their assigned worker. The CLI keeps parallel traversal. Cancelling a read-only request drops queued work and signals running scans and graph loops to stop at checkpoints; because `read` with `session` or `delta: true` mutates session state, it is treated as non-read-only. In-progress system calls and shared archive validation can finish first.

**Warm cache.** Concurrent lookups share one validation of `.ripseek/index.bin` per workspace and file generation through a `OnceLock`; the cache is in-memory per server process and never persisted. The stamp checks file size, modified/created timestamps and, on Unix, device and inode. It retries transient I/O/missing races and a racing replacement up to four times, reporting an error if the file does not stabilize. Transient I/O failures are retried on the next call. Optional grammar packs are read from the user-scoped cache and loaded lazily by AST tools; each MCP request refreshes the grammar lookup generation, and the server never downloads or installs packs (use `ripseek lang install` from a terminal or offline `lang add` first).

For reuse tools (`sym`, `map`, `search --shape`, `edit`) a missing, stale, corrupt, or out-of-scope index silently falls back to disk parsing (matching CLI behavior), and `index` builds invalidate the cache before and after rebuilding (while `--stats`, `--check`, and LOC requests leave it intact). `impact` requires a loadable valid index and never builds one implicitly: load failures return a tool error carrying recovery metadata (`index_missing` with an `index` `next_call`, `index_corrupt` with an `index --rebuild` `next_call`, or `index_io` without a `next_call`); stale detection belongs to `index --check`, which reports `index_stale` with an `index` `next_call`. `pack` uses a fresh validated index when available and otherwise falls back to disk AST/path scoring without creating an index or failing. For freshness checks, the warm cache validates sorted archived file tables and metadata directly in table order without building per-file path maps, falling back to full validation for changed, unsorted, or missing-sidecar cases; unsorted archives use a lazily built map, and an explicit file outside the index falls back to disk. Freshness checks still detect added, modified, and deleted files.

Run `python benches/mcp_concurrency.py target/release/ripseek` to measure startup through initialization, first impact, and concurrent impact and read latency (median and p95).

**Errors are split by responsibility.** Invalid tool arguments, missing files, unknown/ambiguous symbols, missing or corrupt indexes where an index is required (`impact`, `index --stats`/`--check`), stale indexes on `index --check`, invalid LOC flag combinations, `sym` misses without suggestions, and aborted edits return `CallToolResult::error` (a normal tool result with `isError: true`) so the AI client can read the message and self-correct (typed edit conflicts also populate `structuredContent` as `{"type":"edit_conflict","conflicts":[...]}`); recoverable failures append their recovery hint and carry `_meta["ripseek/recovery"]` (`category`, `parameter`, `suggestions`, and `next_call` where applicable, while plain `pack`/`index` parameter validation errors carry no recovery metadata). A `sym` indexed miss with close-name suggestions instead returns a successful result carrying the rendered hint and recovery metadata. Only transport/protocol failures (invalid JSON-RPC, unknown method/tool, server shutdown) surface as protocol errors; unknown tool names include recovery metadata in `error.data`. Tool handlers never write to process stdout or stderr: diagnostics, warnings, facts, scan stats, and non-blocking edit public-API warnings are captured into the returned text, and CLI warning paths such as undo or edit rollback warnings are appended to tool output. Parameter deserialization failures are also reported as tool errors.

**Workspace confinement and safety.** At startup `--root` is canonicalized and must be a directory. Every path argument is rejected if empty or containing NUL; relative paths are joined to the root and lexically normalized; existing paths are canonicalized and non-existing paths are checked through their nearest existing ancestor, so `..` traversals, absolute paths outside the root, and symlink escapes are rejected. `read` targets keep their `:START-END`/`:LINE` suffix, `blame` targets keep `:START-END`, and `edit` files are resolved and rewritten before being passed to the edit engine; plan-token operations are also confined to the workspace root. `impact`, `pack`, and `index` always operate on the workspace root. The `initialize` response embeds tool workflow instructions and the exact safe bug-reporting rule: "If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically."

Client configurations:

```bash
# Claude Code CLI: add a local stdio MCP server rooted at this repository
claude mcp add ripseek -- ripseek serve --mcp --root .
```

Generic `mcpServers` JSON (`.mcp.json` or your MCP host's config):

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

Use an absolute `--root` when the MCP host may launch the server from a different working directory. The server is stdio-only and serves one workspace per process; launch one instance per repository. `edit` still honors `.ripseek/hooks.json` unless `no_hooks` is set; `index`/`memory` and explicit `read` sessions write the same `.ripseek/` state as their CLI counterparts, while implicit MCP `delta: true` reads without `session` keep session state in memory per connection.

### Safe edits, hooks, and project memory

Phase 2 state is repo-local under `.ripseek/` and only used by the relevant workflows:

| Path | Purpose | Suggested git handling |
| --- | --- | --- |
| `.ripseek/undo/` | Automatic pre-edit checkpoints (`<batch-id>/manifest.json` + `journal.ndjson` + `files/NNNN.snapshot` / `files/NNNN.after`) | Local/transient; ignore |
| `.ripseek/sessions/` | Per-session content hashes and covered line ranges for delta reads | Agent-local; ignore |
| `.ripseek/hooks.json` | Opt-in pre/post edit hooks | Commit only when the repo intentionally shares trusted hook commands |
| `.ripseek/facts.json` | Glob-scoped repository facts attached to matching reads/edits | Commit to share facts with teammates and agents |
| `.ripseek/index.bin` | Memory-mapped binary stub and call-graph index (`ripseek index`) | Local/transient; ignore |
| `.ripseek/index.stamp` | Best-effort sidecar binding index size/mtime to its payload digest so repeat loads can skip re-hashing | Local/transient; ignore |
| `.ripseek/index.meta` | Best-effort per-file `(size, mtime, hash)` metadata sidecar for fast freshness checks and no-read incremental builds | Local/transient; ignore |
| `.ripseek/loc-v1.json` | Per-extension line counts from the last explicit LOC refresh (`index --loc --loc-refresh` or MCP `loc_refresh`) or a cached live fallback that seeds a missing snapshot | Local/transient; ignore |

**Hooks (`.ripseek/hooks.json`)** never run unless the config file exists, and `--no-hooks` bypasses both loading and execution (useful when a config is broken). `command` may be an argv array executed directly or a string run through `cmd /C` on Windows and `sh -c` elsewhere. `strict` defaults to `true`, `rollback_on_fail` to `false`, and `max_output_chars` to `2000`.

```json
{
  "pre": [
    { "name": "fmt-check", "command": ["cargo", "fmt", "--check"], "strict": true }
  ],
  "post": [
    { "name": "lint", "command": "cargo check", "strict": true }
  ],
  "rollback_on_fail": true,
  "max_output_chars": 2000
}
```

- Pre hooks run after patch validation but before the checkpoint and any file writes; a strict pre failure aborts with no files modified.
- Post hooks run after writes and receive the checkpoint batch ID; a strict post failure prints the diff and exits `2` with changes and the checkpoint kept, unless `rollback_on_fail` or `--rollback-on-hook-fail` restores the original files and removes the checkpoint (rollback prints no diff).
- Hooks run sequentially from the workspace root with stdin closed and receive `RIPSEEK_HOOK_PHASE` (`pre`/`post`), `RIPSEEK_FILES` (newline-separated changed workspace-relative paths), `RIPSEEK_ROOT`, and (post only) `RIPSEEK_BATCH_ID`.
- Diagnostics go to stderr as `hook[<phase>:<name>] PASS` or `hook[<phase>:<name>] FAIL (exit=<n>, strict=<bool>)`, with compressed indented output (ANSI/progress noise stripped using the `err` pipeline, warnings included) capped by `max_output_chars` with a `... (N char(s) truncated)` marker.

**Read sessions (`read --session <ID>` / `--delta`)** store per-file `{hash, full, ranges}` JSON under `.ripseek/sessions/<ID>.json`; `--delta` uses the session ID `default`. Full-file SHA-256 hashes determine whether content changed, and requested ranges are merged when adjacent/overlapping. A read is replaced by `unchanged @<short-hash>` only when the hash matches and the whole file (or requested range) was already covered; new content clears coverage and prints normally. Malformed session JSON and invalid session IDs fail with exit code `2`.

**Scoped facts (`.ripseek/facts.json`)** are managed with `ripseek memory`:

```json
{
  "version": 1,
  "facts": [
    { "glob": "src/auth/**", "fact": "auth tokens use UTC seconds" },
    { "glob": "*.md", "fact": "docs use ASCII arrows" }
  ]
}
```

`memory add <GLOB> <FACT>` appends a fact (exact duplicates are reported without rewriting), `memory list [--json]` prints facts in file order, and `memory check [PATHS]... [--json]` validates the store or shows matching facts per path. Facts must be single-line; malformed or unsupported-version facts files warn non-fatally on `read`/`edit` but fail `memory` with exit code `2`.

### Incremental call-graph index (`ripseek index`)

`ripseek index [PATH]` builds `.ripseek/index.bin` under the target directory (default `.`) and prints a compact summary such as:

```text
index: files indexed 2, reused 0, removed 0, symbols 4, edges 2, size 652 bytes, elapsed 4.21 ms
index diagnostics: generation 0123456789ab, stamp valid, metadata valid, skipped 0, cache reuse 0 metadata/0 hash, fallback index_missing
```

`--timings` adds a third human line, `index stages: discover ..., load ..., read/extract ..., graph ..., save index ..., save sidecars ..., total ... ms`, and a JSON `diagnostics.stages` object (`discover_ms`, `load_existing_ms`, `read_extract_ms`, `graph_ms`, `save_index_ms`, `save_sidecars_ms`, `total_ms`). Without `--timings`, build diagnostics still report archive generation, `index.stamp`/`index.meta` statuses, skipped files, metadata/hash cache reuse counts, and a fallback reason (`rebuild_requested`, `source_changed`, `metadata_sidecar_*`, `stamp_sidecar_*`, `index_missing`, `index_unreadable`, or `invalid_archive`).

Re-running without source changes reports `files indexed 0` and `reused` for every unchanged file; a file can skip re-reading when its recorded grammar-pack digest and `(size, nonzero mtime)` still match `.ripseek/index.meta` and its metadata hash still matches the archived hash. When candidate paths are strictly sorted and candidates, archived files, and metadata line up one-to-one, the build reuses the unchanged archive and sidecars without rewriting them. Editing a file reparses only that file, adding a file indexes it, and deleting a file removes its stubs/imports and any edges that referenced it. Builds walk metadata first and then read, hash, and extract candidates in parallel on the rayon pool with one tree-sitter parser per worker; `--rebuild` ignores the existing cache and always reads and hashes every candidate. When 500 or more files need reading and stderr is a terminal, periodic `ripseek: indexing ...` progress lines go to stderr (never stdout or JSON).

Best-effort sidecars sit next to the index: `index.stamp` records the index size, mtime, schema version, and header payload digest so repeat loads can skip re-hashing when the file metadata still matches while still running safe `rkyv` access and semantic validation; `index.meta` records each indexed file's `(size, mtime, hash)` bound to the index digest so freshness checks and incremental builds can trust unchanged metadata instead of re-reading file contents. When an existing schema v4 archive validates and all candidate files, metadata, and files+meta line up one-to-one in strictly sorted path order, the build reuses the unchanged archive and sidecars without rewriting bytes or mtimes. Only index builds write sidecars (best-effort; failures are reported as `failed` in build diagnostics without failing the build), and deleting or corrupting a sidecar simply falls back to full hash verification. Rust references use qualified paths and scoped imports first. Fallback resolution prefers same-file definitions, links names defined in at most 32 symbols to every matching file, and restricts high-fanout generic names to candidate files referenced by the source file's imports; per-source targets are deduplicated, sorted, and capped at 128 so the CSR tables stay bounded.

The binary file uses a fixed 64-byte header before the archived payload:

| Offset | Size | Field |
| --- | ---: | --- |
| `0` | 8 | Magic `RIPIDX\0\0` |
| `8` | 4 | Schema version (`u32` little-endian, currently `4`) |
| `12` | 4 | Flags (must be `0`) |
| `16` | 8 | Payload length in bytes (`u64` little-endian) |
| `24` | 8 | Reserved (must be `0`) |
| `32` | 32 | SHA-256 digest of the payload |
| `64` | … | `rkyv` 0.8 payload with archived strings, tables, and CSR arrays |

Loads use a read-only `memmap2` mapping, validate the header, payload length, and payload SHA-256 digest (skipped only when the index stamp matches size, mtime, and the header digest), then access the archived index through safe `rkyv::access` + `bytecheck` validation and semantic table/CSR checks before any data is used. After that load-time validation, the MCP warm cache and automatic reuse paths use the internal `archived_validated()` accessor to avoid repeating validation on every call. The only `unsafe` blocks in the index code are the allowlisted `MmapOptions::new().map` and `rkyv::access_unchecked` calls in `src/index/store.rs`. Writes go to a unique temp file in `.ripseek/`, are flushed and synced, then atomically renamed over `index.bin`.

**Automatic index reuse.** A missing index never changes behavior: `sym`, `map`, `search --shape`, and `edit` silently use their disk/tree-sitter path, and nothing builds an index implicitly. When `.ripseek/index.bin` is present, these commands discover an index in the scope directory (or parent directory for a file), the canonical current directory when it contains the scope, or the first ancestor owning an index, and validate it fresh against current files using metadata/hash checks before reading archived data. Explicit file scopes validate only that file, while directory scopes full-validate; batched `search --shape` and `edit` validate only contributing indexed paths and skip non-archived paths to live fallback. Repeated validations reuse a process-global sidecar metadata cache keyed by archive digest and sidecar `(len, mtime)`. Reused data is `sym` exact symbol spans and bodies (bodies sliced from source), `map` file/symbol/import outlines (unsupported text files still walked from disk), `search --shape` enclosing-symbol ranges for indexed matched files (regex/text matching still scans disk; unindexed files still use tree-sitter), and `edit` non-blocking public API caller warnings. Any missing, stale, corrupt, or out-of-scope index silently falls back to the regular path; stale detection catches modified, added, and removed valid source files.

Passing `--timings` to `sym`, `map`, `edit`, or search with `--shape` emits one extra JSONL record of `type: "timings"` to stderr (never stdout) after normal output:

```json
{"type":"timings","tool":"sym","index_used":true,"generation":"...","stamp_status":"valid","metadata_status":"valid","fallback_reason":null,"stages":{"open_ms":1.2,"work_ms":0.4,"total_ms":1.6},"counters":{"indexed_files":2,"indexed_symbols":4,"disk_files":0,"disk_parses":0,"fallbacks":0}}
```

`tool` is `sym`, `map`, `edit`, or `search_shape`. `fallback_reason` is `null`, a full fallback reason (`index_missing`, `index_unreadable`, `invalid_archive`, `source_changed`, `source_metadata_changed`, `source_unreadable`, `out_of_scope`, `index_unavailable`, `metadata_sidecar_*`, `stamp_sidecar_*`), or a partial-fallback reason (`file_not_indexed`, `explicit_file`, `max_filesize`). `metadata_sidecar_*` and `stamp_sidecar_*` expand to `missing`, `unreadable`, `invalid`, `stale`, or `failed`. `stages` reports `open_ms`, `work_ms`, and `total_ms`; `counters` reports `indexed_files`, `indexed_symbols`, `disk_files`, `disk_parses`, and `fallbacks` (including indexable files parsed from disk during partial shape reuse). Without `--timings`, stdout and stderr are unchanged from the disk fallback output.

`--stats` loads and validates the existing index without writing or checking freshness and prints counts, schema version, and file size (missing, corrupt, or unreadable indexes exit `2`). `--check` compares current candidate hashes against the index without writing: it exits `0` for `fresh`, and `2` for `stale` (reporting added/modified/removed counts), `missing`, or `corrupt`. A normal build after a corrupt, truncated, checksum-mismatched, or unsupported-schema index automatically falls back to a full rebuild.

```powershell
ripseek index . --stats --json
# {"type":"index_stats","files":2,"symbols":4,"imports":0,"raw_calls":2,"edges":2,"schema_version":4,"index_size":652,"health":{"generation":"...","stamp_status":"valid","metadata_status":"valid","archive_validation":"stamp","archive_load_ms":0.12,"metadata_load_ms":0.05}}

ripseek index . --check --json
# {"type":"index_check","status":"fresh","added":0,"modified":0,"removed":0,"files_total":2,"schema_version":4,"index_size":652,"message":null,"health":{"generation":"...","stamp_status":"valid","metadata_status":"valid","archive_validation":"stamp","archive_load_ms":0.12,"metadata_load_ms":0.05},"source_validation":{"metadata_matches":2,"contents_checked":0,"skipped_candidates":0,"walk_ms":0.3,"validation_ms":0.1}}
```

### Repository line counts (`--loc`)

```sh
ripseek index . --loc
ripseek -c '\S' . --loc --json
```

Both forms report files, code, blank, and total lines by case-insensitive extension, with a separate group for extensionless files. Code means any nonblank physical line, including comments. Empty files count as files, and files containing NUL bytes are skipped. The `-c` form uses the search scope and file filters while ignoring the pattern. `--json` emits a single record with `extensions` and `total` counts.

By default, LOC reads live files because the index lacks blank counts and covers only files supported by the indexer. Live reporting needs no index and creates no `.ripseek/` state.

```sh
ripseek index . --loc --loc-refresh  # Scan and save the summary
ripseek index . --loc --loc-cached   # Read the saved summary
```

`--loc-refresh` always scans live and atomically writes or replaces `.ripseek/loc-v1.json`; plain `--loc` scans live and writes nothing. Cached reports reflect the last successful refresh and can include files that have since changed or been deleted. `--loc-cached` has no freshness check and accepts `.ripseek/loc-v1.json` only when it deserializes and every group satisfies `files > 0`, `code + blank == total`, and no overflowing file/line totals; when it is missing or invalid, `--loc-cached` warns (`LOC snapshot unavailable (...); scanning live files`) and live-scans. A missing snapshot is seeded for the next cached call, while an existing invalid snapshot is left untouched. Ordinary `index` builds and `--stats` never touch the LOC snapshot and use the graph archive independently.

Over MCP, call the existing `index` tool with `{"loc":true}` for live counts. Add `"loc_refresh":true` to save/replace the snapshot or `"loc_cached":true` to read it with the same structural-only validation (`loc_cached`/`loc_refresh` require `loc` and are mutually exclusive; invalid combinations are plain tool errors). With `"json":true`, the first content block contains the JSON report and any fallback warning appears in a separate content block; ordinary `index` builds never touch `loc-v1.json`.

### Blast-radius & contract analysis (`ripseek impact`)

`ripseek impact <SYMBOL> [PATH]` (aliases `graph` and `deps`) reads `.ripseek/index.bin` built by `ripseek index` and reports what changing one symbol touches. It is strictly read-only: it never edits source files or the index.

**Qualified Rust symbols.** Run `ripseek index` once to replace an older archive with schema 4. It shares qualified path prefixes and derives reference endpoints from the stored spelling, so evidence remains available without opening source files. Use `ripseek impact crate::config::load --json` to select one declaration when several modules define `load`. Use `--file` if the same qualified name occurs in multiple workspace packages.

Rust resolution follows conventional module files, inline modules, `crate`, `self`, `super`, grouped imports and `use ... as ...` aliases. For example, a call to `load_config()` after `use crate::config::load as load_config;` points to `crate::config::load`. A missing explicit path never falls back to unrelated namesakes.

Impact nodes show one incoming or outgoing hop along a shortest path. Indexed pack snippets can include a representative link from graph expansion, counted against the token budget. In JSON, `qualified` identifies the declaration. The `evidence` object gives the directed source and target, reference spelling and kind, caller file, one-based inclusive line range and zero-based half-open byte range. `heuristic: true` marks name-based fallback (`same_file`, `name` or `import_stem`) or a method linked using a simple explicit receiver type annotation (`receiver`). Rust calls on unknown receivers produce no method edge. Other links describe lexical resolution (`local`, `path`, `import` or `alias`). Repeated references share one edge and the archive retains their individual spans.

```powershell
ripseek index src
ripseek impact helper src
ripseek graph helper src --depth 2 --file src/lib.rs --json
ripseek deps helper src --time 1.5 --tol 0.001
```

Human output separates direct callers, transitive callers, callees, transitive callees, linked test files, contracts, and diffusion statistics:

```text
impact: helper (function) src/lib.rs:9 public
diffusion: iterations 9, visited 7, truncated false (t=2, epsilon=0.0001)
direct callers (2):
  middleware (function) src/lib.rs:13 distance 1 score 0.1739
  helper_direct_test (function) tests/helper_test.rs:5 distance 1 score 0.1645
transitive callers (3):
  handler (function) src/lib.rs:17 distance 2 score 0.0516
  entry (function) src/lib.rs:21 distance 3 score 0.0094
  handler_flow_test (function) tests/handler_test.rs:4 distance 3 score 0.0094
callees (1):
  audit (function) src/lib.rs:5 distance 1 score 0.1336
transitive callees (0):
linked tests (2):
  tests/handler_test.rs [package ., framework cargo]
    handler_flow_test (function) L4 distance 3 indirect
      evidence: crate::tests::handler_test::handler_flow_test -> crate::handler [resolved Import Call `handler` tests/handler_test.rs:5 bytes 66..73]
  tests/helper_test.rs [package ., framework cargo]
    helper_direct_test (function) L5 distance 1 direct
      evidence: crate::tests::helper_test::helper_direct_test -> crate::helper [resolved Import Call `helper` tests/helper_test.rs:7 bytes 137..143]
contracts (6):
  public_api src/lib.rs:9 helper pub fn helper(session: Session) -> i32
  public_api src/lib.rs:13 middleware pub fn middleware() -> i32
  public_api src/lib.rs:17 handler pub fn handler() -> i32
  public_api src/lib.rs:21 entry pub fn entry() -> i32
  type_declaration src/lib.rs:1 Session pub struct Session
  import tests/helper_test.rs:1 use crate::helper;
```

- **Resolution and traversal.** `<SYMBOL>` matches an exact short name or a qualified Rust path such as `crate::config::load`; a qualified lookup never falls back to unrelated namesakes. If the name remains defined in multiple places, `impact` exits `2` and lists the matching `path:line` locations; pass `--file <PATH>` (exact relative path, path suffix such as `lib.rs`, or leading `./`) to disambiguate. `--depth <N>` (alias `--max-depth`, 1–64, default `4`) bounds caller/callee breadth-first traversal. Traversal is static over the CSR call graph and uses the index's qualified/lexical edge resolution, so dynamic dispatch and unresolved external calls are not modeled.
- **Local `hk-relax` diffusion.** Scores come from a truncated heat-kernel series `e^-t * Σ (t^k / k!) * P^k * e_seed` over the union of caller and callee edges. Defaults are `t=2.0` (`--time`, alias `--diffusion-time`) and `epsilon=0.0001` (`--epsilon`, alias `--tol`). Transitions below `epsilon` are pruned, active support is capped at 512 entries, iteration count at 64, and the series uses a tail bound once `k + 2 > t`. Runtime and score spread are therefore governed by `t`, `epsilon`, and the support/iteration caps rather than propagating over the whole graph. Degree-heavy hubs (more than 24 neighbors) and generic utility names (`log`, `Error`, `String`, `format`, `unwrap`, etc.) are dampened and are not expanded through unless they are the seed. The `diffusion` object reports `iterations`, `visited`, `truncated`, plus the effective `time` and `epsilon`.
- **Contracts.** `contracts` collects `public_api` declarations (Rust `pub`, Java `public`, Python non-underscore names, TS/JS `export`) in the blast radius or whose signature references the target; `type_declaration` symbols (`class`, `struct`, `enum`, `trait`, `interface`) in the blast radius, referenced by the target signature, or referencing it; and `import` entries whose signature references the target. Results are deduplicated and ordered `public_api`, `type_declaration`, then `import`.
- **Linked tests.** Any caller whose path looks like a test path (`tests/`, `__tests__/`, `spec/`, `test_*`, `*_test.*`, `*.spec.*`, Java/Kotlin/C# test file names) is grouped under `linked_tests` by file. Each file carries `package` (workspace-relative package root, `.` at the root), `package_name` (from the nearest manifest when available), and `framework`; each symbol records `name`, `kind`, `line`, `distance`, `direct` (`distance == 1`), `heuristic` (`true` when the shortest caller path uses at least one heuristic graph hop), and representative `evidence` (the first hop from the test symbol toward the target, preferring a resolved closer hop).
- **Graph metadata.** `impact` and `impact --changed` attach `generation` (SHA-256 of the loaded index), `freshness` recomputed against current workspace sources without rebuilding the loaded archive (`fresh`, `stale`, or `unknown`), and `source_revision` (git `HEAD`, or `null` outside git). Human output adds a `graph: generation ..., freshness ..., source ...` line.
- **Changed-hunk resolution.** `--changed` parses each diff hunk's old/new line bounds. New-side ranges parse the current file (working tree, or index blob for `--staged`) and map symbols back to archived IDs by `(kind, name)` occurrence; old-side deletion ranges use archived spans only when the archived file hash matches the git baseline blob (`HEAD:path` when staged, `:path` when unstaged), tolerating LF/CRLF differences. Modification hunks resolve through the current side; hunks that cannot be resolved are listed with `baseline_unavailable`, `current_unavailable`, or `symbol_not_indexed` and never guess a range.
- **JSON schema.** `impact --json` emits one record: `{type:"impact", generation, freshness, source_revision, target:{id,qualified,name,kind,path,line,end_line,signature,public}, direct_callers, transitive_callers, callees, transitive_callees, linked_tests:[{path,package,package_name,framework,symbols:[{name,kind,line,distance,direct,heuristic,evidence}]}], contracts:[{kind,name,path,line,signature}], diffusion:{time,epsilon,iterations,visited,truncated}, counts:{direct_callers,transitive_callers,callees,transitive_callees,linked_tests,contracts}}`. `impact --changed --json` adds `generation`, `freshness`, and `source_revision` plus per-file `hunks` (`old_start_line`, `old_end_line`, `new_start_line`, `new_end_line`, `status`, `reason`, `symbols`) and top-level `unresolved_hunks` (`path`, bounds, `reason`). Caller/callee nodes carry `{id,qualified,evidence,name,kind,path,line,end_line,distance,score}` with scores rounded to six decimals; `evidence` is `null` for the entry target and otherwise `{source,target,path,spelling,kind,resolution,heuristic,line,end_line,start_byte,end_byte}`. Missing `PATH`, missing/corrupt index, unknown or ambiguous symbols, and invalid depth/`t`/`epsilon` values exit with code `2`.

### Token-budgeted context packing (`ripseek pack`)

`ripseek pack --query <TEXT> [PATH]` (alias `budget`) uses a fresh validated index and its heat-kernel/QUBO ranking when available; without one, it scores Tree-sitter symbols and file-path keywords directly from disk. Both paths return a query-relevant slice within the strict token budget and never modify source files or create an index.

```powershell
ripseek pack --query "auth middleware" --max-tokens 4000
ripseek budget --query "auth middleware" --max-tokens 1200 --json
```

Run `ripseek index .` first when you want the graph-aware ranking path; it is not required for `pack`.

Human output prints a one-line header plus selected blocks ordered by relevance:

```text
pack: query="auth middleware" max_tokens=4000 snippets=6 candidates=7
src/auth/middleware.rs:13-19 function auth_middleware [full] rel=0.965
pub fn auth_middleware(req: Request) -> Response {
    if verify_token(&req.token) {
        Response { status: 200 }
    } else {
        Response { status: 401 }
    }
}
tests/auth_test.rs:2-4 function auth_middleware_test [full] rel=0.949
fn auth_middleware_test() {
    let _ = auth_middleware(Request { token: "ok".to_string() });
}
src/auth/entry.rs:1-3 function auth_entrypoint [signature] rel=0.629
pub fn auth_entrypoint(req: Request) -> Response
...
```

- **Upstream signals.** Query text is tokenized (identifier splitting, stopwords removed) and matched against symbol names, signatures, paths, and imports. The top non-generated lexical hits become hot diffusion seeds and keep full bodies; caller signatures are expanded up to two graph hops, callees and top type declarations are forced to full bodies, and bounded `hk-relax` diffusion (`t=2.0`, `epsilon=0.0001`) scores graph neighbors while damping generic hubs.
- **Boilerplate and duplicates.** Generated paths, empty spans, and low-entropy bodies are dropped and counted in `stats.dropped_boilerplate`. Near-duplicates sharing a render mode (identical trimmed content or identifier-token Jaccard `>= 0.6`) receive a large pairwise penalty and a final dedupe pass, so cloned implementations are not packed together.
- **QUBO/2-opt objective.** Up to 200 candidates are scored as a binary quadratic objective: unary terms reward relevance (`2.0 * relevance`) and penalize noisy paths/generic non-lexical names; pairwise terms add bonuses for graph-connected symbols (`0.18`) and type declarations referenced by another candidate (`0.35`) and a strong duplicate penalty (`-1000`). The solver uses deterministic greedy positive-marginal filling, improving 2-opt add/remove swaps (up to 512 moves), and a removal fallback under the hard capacity constraint.
- **Strict token cap.** Tokens are estimated as `ceil((chars + 1) / 4)`, with empty text counting as zero. The solver reserves the rendered envelope cost (header for human output, JSON object/stat fields for `--json`), computes each candidate's full rendered block cost, and after rendering re-checks the entire output against `--max-tokens` (default `4000`). If needed it drops the least-relevant snippets from the end of the relevance-sorted selection until the exact rendered output fits, and returns empty stdout with exit code `0` when even the empty envelope exceeds the budget. Invalid/empty/stopword-only queries, `--max-tokens 0`, missing roots, and invalid numeric options exit `2`; a missing or corrupt index is not an error because `pack` falls back to bounded disk scoring (at most 200 candidates, 260 pool entries, 80 lexical candidates, 8 lexical seeds, 3 diffusion seeds, 40 diffusion candidates, and 2 MiB source reads), replaying the initial 200-candidate scan once if signatures were truncated and reporting zero diffusion stats.
- **JSON schema.** `pack --json` emits one record: `{type:"pack", query, max_tokens, snippets:[{name,qualified?,evidence?,kind,path,start_line,end_line,mode,relevance,signature,body?,tokens}], stats:{candidates,selected,dropped_boilerplate,duplicate_pairs,swaps,lexical_seeds,diffusion:{iterations,visited,truncated}}}`. `mode` is `full` (with `body`) or `signature` (no `body`); `tokens` is the estimated token count of the snippet content. `lexical_seeds` lists the hot query targets used for diffusion. On the indexed path, snippets include `qualified` and optional graph `evidence`; human output appends the same representative `  source -> target [...]` evidence line after the snippet.

### Configure AI coding agents (`ripseek setup`)

`ripseek setup` adds a managed `ripseek` instructions block to AI coding agent instruction files. It is safe by design: it only targets agent directories that already exist, never creates directories for tools you have not installed, preserves existing content and line endings, and writes atomically.

```powershell
# Global mode (default): configure installed agents under $HOME / %USERPROFILE%
ripseek setup --global
ripseek setup -y                 # default --global, skip confirmation

# Project mode: create or update ./AGENTS.md in the current directory
ripseek setup --project
ripseek setup --project --yes

# Preview exact planned changes without touching any file
ripseek setup --global --dry-run
ripseek setup --project --dry-run
```

Global mode detects and updates only agents whose config directory already exists:

| Agent | Directory (must exist) | File |
| --- | --- | --- |
| Claude Code | `~/.claude` | `CLAUDE.md` |
| OpenCode | `~/.config/opencode` | `AGENTS.md` |
| Gemini CLI / Antigravity | `~/.gemini` | `GEMINI.md` |
| Codex CLI | `~/.codex` | `AGENTS.md` |

Project mode targets `./AGENTS.md`, creating it if missing or updating it if present. Managed instructions are wrapped in `<!-- ripseek:start -->` and `<!-- ripseek:end -->` markers. Re-running setup replaces only the text between those markers, preserving surrounding user content and line endings. Files without markers get the block appended after a blank line, and malformed or duplicated markers are refused with exit code `2` before anything is written. `--yes` / `-y` skips the confirmation prompt; `--dry-run` prints the planned changes and modifies nothing. The managed instructions also tell agents that `ripseek report` only prepares a redacted draft and that they must ask the human developer for permission before opening or submitting an issue.

### Structured output for tooling

```powershell
ripseek -F --json "needle" src
ripseek -l -F --json "needle" .
ripseek -c -F --json "needle" .
```

Each stdout line is a standalone JSON object (JSONL) — no surrounding array, no summary footer.

### Bound the work

```powershell
# Global result cap (agent mode defaults to 100)
ripseek -a -m 50 "needle" .

# Skip files larger than 2 MiB
ripseek -a --max-filesize 2M "binary magic" .

# Deterministic, path-sorted output
ripseek -a --sort -t rust "use std" .

# Per-file cap instead of a global cap
ripseek -a --max-count 2 -t rust "unwrap()" .

# Pin worker threads
ripseek -a -j 8 "needle" .
```

`--sort` collects hits and performs a final path/line sort; `--shape` and `--dedup` also collect hits before rendering. Uncapped sorted searches can run across workers (honoring `-j`), while a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal use one sorted worker so the selected subset stays deterministic. `--max-results` is the global budget; `--max-count` is the per-file budget.

---

## CLI reference

```text
ripseek [OPTIONS] [PATTERN] [PATHS]...
ripseek index [PATH] [--rebuild | --stats | --check | --loc [--loc-cached | --loc-refresh]] [--timings] [--json]
ripseek -c PATTERN [PATHS]... --loc [--json]
ripseek impact <SYMBOL> [PATH] [--file <PATH>] [--depth N] [--time T] [--epsilon EPS] [--json]
ripseek impact --changed [PATH] [--staged] [--depth N] [--time T] [--epsilon EPS] [--json]
ripseek test [--dry-run] [--staged] [--json]
ripseek pack --query <TEXT> [PATH] [--max-tokens N] [--json]
ripseek map [PATH] [--max-lines N] [--max-filesize SIZE] [--max-per-file N] [--timings] [--json]
ripseek read <TARGETS>... [--skip N] [--limit N] [--lines START-END] [--json] [--session <ID>] [--delta]
ripseek edit ((--stdin | --patch-file <PATH>) [--plan <TOKEN>] | --plan <TOKEN>) [--dry-run] [--no-hooks] [--rollback-on-hook-fail] [--timings]
ripseek undo [--list] [--id <BATCH_ID>] [--dry-run] [--force]
ripseek memory [add <GLOB> <FACT> | list [--json] | check [PATHS]... [--json]]
ripseek err [--warnings] -- <COMMAND>...
ripseek setup [--global | --project] [--dry-run] [--yes]
ripseek report [--command <COMMAND>] [--error <TEXT>] [--notes <TEXT>] [--timings <TIMINGS>] [--json]
ripseek sym <NAME>... [PATH] [--path PATH] [--json] [--signature-only] [--timings]
ripseek diff [PATH] [--staged] [--stat]
ripseek blame <PATH>[:START-END] [--json]
ripseek serve --mcp [--root PATH]
ripseek update [--check | --force]
ripseek lang <list [--installed | --available] | install <LANG> | add <FILE> [--catalog <PATH>] | update [<LANG> | --all] | remove <LANG> | info <LANG>>
```

For grep-style search compatibility, `-n` / `--line-number` is accepted as a
no-op because line numbers are always shown. `-A N` / `--after-context N` and
`-B N` / `--before-context N` select context independently; `-C N` /
`--context N` remains symmetric.

| Flag | Default | Description |
| --- | --- | --- |
| `<PATTERN>` | required unless `--outline` | Regex or literal text to search for. |
| `<PATHS>...` | `.` | Directories or files to search (zero, one, or multiple; files and directories can be mixed). With `--outline`, existing paths are inferred as search roots when no pattern is given. |
| `-e, --ext <EXT>` | none | Filter by one file extension (case-insensitive; leading `.` optional). |
| `-t, --type <TYPE>` | none | Filter by built-in language preset. Repeatable; multiple types are OR-ed. |
| `-f, --files` | off | Search file names/paths instead of file contents. Conflicts with `-l`, `-c`, and `--files-without-match`. |
| `-l, --files-with-matches` | off | Print each matching path once. Conflicts with `-f`, `-c`, and `--files-without-match`. |
| `-c, --count` | off | Print matching-line counts per file. Conflicts with `-f`, `-l`, and `--files-without-match`. |
| `--loc` | off | With `-c`, report live line counts by extension for the selected files and ignore the pattern. Conflicts with `--stats`. |
| `--files-without-match` | off | Print paths of files with no match. Conflicts with `-f`, `-l`, and `-c`. |
| `-a, --agent` | off | Compact `path:line:trimmed_text` output, no summary, default cap of 100. Lines over 200 characters are truncated around the match. |
| `--max-tokens <N>` | none | Approximate token budget (~4 chars/token). Emits complete records only, signals workers to stop when reached in streaming modes, suppresses the human summary, and in collecting modes (`--sort`, `--shape`, `--dedup`) truncates only post-scan rendered output. |
| `--outline` | off | Show only line-leading symbol definitions. Pattern is optional; a supplied pattern is AND-ed with the outline filter. Conflicts with `-f`. |
| `--shape` | off | Attach enclosing symbol name/signature/line span and group noisy test/mock/generated path hits. Content mode only; conflicts with `-f`, `-l`, `-c`, `--files-without-match`. |
| `--dedup` | off | Collapse near-duplicate snippets (Jaccard similarity ≥ `0.6`) into one canonical hit plus similar locations, and down-rank low-signal/generated hits. Content mode only; conflicts with `-f`, `-l`, `-c`, `--files-without-match`. |
| `-m, --max-results <N>` | unlimited (100 with `-a`) | Global result cap. Content mode counts matches; file modes count file records. |
| `--max-count <N>` | none | Stop scanning each file after `N` matching lines. Applies to content and count modes. |
| `-j, --threads <N>` | logical CPUs | Worker-thread count. Must be at least 1. Honored by uncapped sorted searches; finite-capped (including `-a`'s default 100), `--follow`, symlink-root, or overlapping-root-spelling sorted runs use one worker. |
| `-F, --fixed-strings` | off | Treat the pattern as a literal string instead of a regex. |
| `-i, --ignore-case` | off | Force case-insensitive search. Conflicts with `-s`. |
| `-s, --case-sensitive` | off | Force case-sensitive search. Conflicts with `-i`. |
| `-C, --context <N>` | `0` | Show `N` lines before and after each match in content mode. |
| `--json` | off | Emit newline-delimited JSON records; suppresses the summary. |
| `--explain-no-match` | off | With `--json` or `--agent`, emit one `search_no_match` record after a completed zero-result search. Conflicts with `--loc`; matches and zero caps produce no record. |
| `--max-filesize <SIZE>` | none | Skip files larger than `SIZE`. Accepts `B`, `K`, `M`, `G` (binary units). Alias: `--max-file-size`. |
| `-g, --glob <GLOB>` | none | Include/exclude glob. Prefix with `!` to exclude. Repeatable. |
| `--hidden` | off | Include hidden files and directories. |
| `--no-ignore` | off | Do not respect `.ignore`, `.gitignore`, global git excludes, or parent ignore files. |
| `--follow` | off | Follow symbolic links during traversal. |
| `--sort` | off | Sort by path and line after collecting hits. Uncapped searches can use multiple workers; a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal use a single worker. |
| `--stats` | off | Print scan counters to stderr. |
| `--timings` | off | With `--shape`, emit one `type: "timings"` JSON line to stderr with reuse state, fallback reason, stages, and counters (stdout unchanged). |
| `-h, --help` | | Print help. |
| `-V, --version` | | Print version. |

Subcommand flags: `map` accepts `--max-lines <N>` (default `300`), `--max-filesize <SIZE>` (default `2M`, alias `--max-file-size`), `--max-per-file <N>` (alias `--max-symbols-per-file`, default `0` = unlimited; ignored for direct single-file mapping), `--timings`, and `--json`; `index` accepts `--rebuild`, `--stats`, `--check`, `--loc`, `--loc-cached`, `--loc-refresh`, `--timings`, and `--json` (`--rebuild` conflicts with `--stats`/`--check`; `--stats` conflicts with `--check`; `--loc` conflicts with `--rebuild`/`--stats`/`--check`, and `--loc-cached`/`--loc-refresh` require `--loc` and conflict with each other; default builds or incrementally updates `.ripseek/index.bin` under `PATH`, default `.`); `impact` (aliases `graph`, `deps`) accepts `--file <PATH>`, `--depth <N>` (alias `--max-depth`, 1–64, default `4`), `--time <T>` (alias `--diffusion-time`, default `2.0`), `--epsilon <EPS>` (alias `--tol`, default `0.0001`), `--changed`, `--staged` (requires `--changed`; `--file` conflicts with `--changed`; `<SYMBOL>` is required unless `--changed`), and `--json`; `pack` (alias `budget`) requires `--query <TEXT>` and accepts `--max-tokens <N>` (default `4000`) and `--json`; `read` accepts `--skip <N>` (alias `--offset <N>`, 0-indexed), `--limit <N>` (alias `--first <N>`, max lines), `--lines <START-END>` / `--lines <START..END>` (1-indexed inclusive, conflicts with `--skip`/`--limit`), inline `file:START-END` / `file:START..END` / `file:LINE`, `--json`, `--session <ID>` (track hashes and emit `unchanged @hash` stubs), and `--delta` (default-session shorthand); `edit` requires `--stdin`, `--patch-file <PATH>`, or `--plan <TOKEN>` (`--stdin` conflicts with `--patch-file`; `--plan` may be combined with either payload) and accepts `--dry-run`, `--no-hooks`, `--rollback-on-hook-fail`, and `--timings`; `undo` accepts `--list`, `--id <BATCH_ID>`, `--dry-run`, and `--force` (`--list` conflicts with `--id` and `--force`); `memory` defaults to `list` and accepts `add <GLOB> <FACT>`, `list [--json]`, and `check [PATHS]... [--json]`; `err` accepts `--warnings` before `-- <COMMAND>...`; `setup` accepts `--global`, `--project`, `--dry-run`, and `-y` / `--yes` (defaults to `--global`); `report` (alias `feedback`) accepts `--command <COMMAND>`, `--error <TEXT>`, `--notes <TEXT>`, `--timings <TIMINGS>`, and `--json`; `sym` accepts `--json`, `--signature-only`, and `--timings`; `diff` accepts `--staged` and `--stat`; `blame` accepts `--json`; `serve` requires `--mcp` and accepts `--root <PATH>` (default: current directory); `test` accepts `--dry-run`, `--staged`, and `--json`; `update` accepts `--check` or `--force` (mutually exclusive); `lang` takes `list [--installed | --available]`, `install <LANG>`, `add <FILE> [--catalog <PATH>]`, `update [<LANG> | --all]`, `remove <LANG>`, or `info <LANG>`. `impact --changed` replaces `<SYMBOL>` (conflicts with `--file`; `--staged` requires `--changed`).

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Search completed (including zero matches), or the subcommand succeeded. |
| `2` | Invalid arguments/flags (including `--explain-no-match` without `--json`/`--agent` or with `--loc`, and invalid LOC flag combinations), regex, glob, language preset, size, session ID, checkpoint ID, or fact; `--explain-no-match` diagnostics-mode missing/non-directory search roots or unreadable traversal entries; a fatal output/edit/setup/undo/memory/hooks error (including malformed markers, hook config, facts store, or tampered checkpoints); `read` encountered a missing file; `sym` received a missing path or empty name; `index` received a missing/non-directory root, `--stats` could not load a valid index, or `--check` reported `stale`/`missing`/`corrupt`; `impact` received a missing/invalid root, missing/corrupt index, empty/unknown/ambiguous symbol, invalid depth/diffusion option, or ambiguous symbol filter; `pack` received a missing/invalid root, empty/stopword-only query, `--max-tokens 0`, or invalid option (a missing/corrupt index falls back to disk); `test` could not run git, load a valid index, or spawn a selected test command; `update` failed to check, download, verify, or replace the executable; `lang` received an unknown/built-in pack, failed catalog/download/verification/ABI/parse checks, or could not manage the grammar cache; `diff`/`blame` could not run (git missing, not a repository, invalid blame range, or missing file); or `serve` failed to start (missing `--mcp`, invalid root, or transport/runtime setup error). |
| child code | `err` exits with the wrapped command's exit code; `test` (without `--dry-run`) returns the first failing selected test command's exit code. |

Unlike `grep`, no matches is still a successful run. Scripts should inspect stdout or JSON records rather than relying on exit code `1`. `edit` conflicts (including precondition, stale-plan, payload/plan mismatch, and search conflicts), invalid plan tokens, and validation failures exit with code `2` and leave all target files untouched; a successful `--dry-run` exits `0` without hooks, checkpoints, or writes. A strict pre-hook failure aborts before the checkpoint and writes. A strict post-hook failure exits `2` after printing the diff and keeping changes and the checkpoint, unless `rollback_on_fail` or `--rollback-on-hook-fail` restores the checkpoint and removes it (rollback prints no diff). `undo` exits `2` for missing, invalid, tampered, or unsafe checkpoints without changing files, and for live-content conflicts where it restores only files still at the expected revision and keeps the checkpoint unless `--force` overwrites intervening edits. `test --dry-run` succeeds even when no linked targets exist; without `--dry-run`, no linked targets exits `0` and the first failing test command's exit code is preserved. `lang list`/`info`/`remove` work offline, while `lang install`/`update` and `update` exit `2` on any network, catalog, verification, or filesystem error. `index --loc-cached` validates only snapshot structure (`files > 0`, `code + blank == total`, no overflow) with no freshness check and falls back to a live scan with the `LOC snapshot unavailable (...); scanning live files` warning when `.ripseek/loc-v1.json` is missing or invalid, seeding a missing snapshot and leaving an existing invalid snapshot unchanged; ordinary `index` builds and plain `--loc` never write it. CLI parse, validation, and runtime failures print `Hint:` recovery guidance to stderr. `index --check`/`--stats` write their human or JSON result to stdout and put recovery hints on stderr; `--check` is the freshness gate and exits `2` for a missing, stale, or corrupt index without writing anything, `--stats` loads without a freshness check, and default `ripseek index` builds recover from an invalid index with a full rebuild.

---

## Output formats

### Human-readable (default)

```text
src\ctx.txt-1- one
src\ctx.txt:2: match
src\ctx.txt-3- two
--
src\ctx.txt-5- four
src\ctx.txt:6: match
src\ctx.txt-7- five

2 matches found in 1.83 ms
```

Matches use `:`, context lines use `-`, and `--` separates disjoint context groups. The footer reports elapsed time and is suppressed in agent and JSON modes. It reads `N matches found` for content searches, `N files found` for `-f` / `-l` / `--files-without-match`, and `N matches found in M files` for `-c`. With `--stats`, a separate counter block is written to stderr.

### Agent (`-a`)

```text
src\ctx.txt:2-one
src\ctx.txt:3:match here
src\ctx.txt:4-three
```

Whitespace around the matched text is trimmed, there is no footer, and results are capped at 100 by default. Raise the cap with an explicit `-m`. Lines longer than 200 characters become `...snippet...` windows centered on the match. Add `--max-tokens` for a second, output-size cap.

### JSONL (`--json`)

```json
{"path":"src\\main.rs","line":3,"text":"fn main() {","type":"match"}
{"path":"src\\main.rs","line":4,"text":"    let cli = ripseek::Cli::parse();","type":"context"}
{"path":"src\\main.rs","type":"file"}
{"path":"src\\main.rs","count":1,"type":"count"}
```

| `type` | Fields | Emitted by |
| --- | --- | --- |
| `match` | `path`, `line`, `text`; with `--shape`/`--dedup`: `group`, optional `symbol` (`kind`, `name`, `signature`, `start_line`, `end_line`), optional `similar_count` + `similar` (`path`, `line`), optional `low_signal` | Content search |
| `context` | `path`, `line`, `text` | Content search with `-C` (plain content searches only; `--shape`/`--dedup` omit context lines) |
| `group_summary` | `group` (`test_or_generated`), `hits`, `files` | `--shape` when noisy path hits are grouped |
| `file` | `path` (`-f`/`-l`/`--files-without-match`); `map --json` emits `path`, `language`, `line_count`, `supported`, `symbols` (`kind`, `line`, optional `name`, `signature`), plus `symbols_total`/`symbols_omitted` when truncated by `--max-per-file` | `-f` file-name search, `-l` files-with-matches, `--files-without-match`, `map --json` |
| `count` | `path`, `count` | `-c` count mode |
| `search_no_match` | `results` (`0`), `scope` (`base`, `paths`), `mode`, `pattern_mode`, `case_insensitive`, `filters` (`ext`, `types`, `globs`, `max_filesize`, `hidden`, `no_ignore`, `follow`, `outline`), `files_scanned` | `search --explain-no-match --json` (agent mode prefixes with `search_no_match\t`) |
| `line` | `path`, `line`, `text`, `total_lines` | `read --json` |
| `unchanged` | `path`, `hash`, `short_hash`, `text` | `read --session` / `--delta` stub |
| `fact` | `glob`, `fact` | `read` with matching facts, `memory list --json` |
| `fact_match` | `path`, `glob`, `fact` (`null` when no match) | `memory check <PATHS>... --json` |
| `check` | `valid`, `facts` | `memory check --json` (validation mode) |
| `symbol` | `path`, `name`, `kind`, `signature`, `start_line`, `end_line`; `body` unless `--signature-only` | `sym` |
| `symbol_not_found` | `name`, `suggestions` | CLI `sym --json` fresh-index miss |
| `report` | `title`, `body`, `url`, `version`, `os`, `arch`; optional `timings` (`stages`, `counters`) | `report` / `feedback` with `--json` |
| `blame` | `path`, `line`, `sha`, `author`, `date`, `text` | `blame --json` |
| `index` | `files_indexed`, `files_reused`, `files_removed`, `files_total`, `files_added`, `files_modified`, `symbols`, `imports`, `edges`, `index_size`, `elapsed_ms`, `schema_version`, `rebuilt`, `full_rebuild`, `diagnostics` (`generation`, `stamp_status`, `metadata_status`, `skipped_files`, `cache_reuse` (`metadata`, `hash`), `fallback_reason`, optional `stages`) | `index --json` |
| `index_stats` | `files`, `symbols`, `imports`, `raw_calls`, `edges`, `schema_version`, `index_size`, `health` | `index --stats --json` |
| `loc` | `extensions` (extension to counts), `total` (grand counts); each count has `files`, `code`, `blank`, `total` | `index --loc --json`, `-c PATTERN --loc --json` |
| `index_check` | `status` (`fresh`/`stale`/`missing`/`corrupt`), `added`, `modified`, `removed`, `files_total`, `schema_version` (`null` when unreadable), `index_size`, `message` (`null` unless corrupt), `health`, `source_validation` | `index --check --json` |
| `timings` | `tool`, `index_used`, `generation`, `stamp_status`, `metadata_status`, `fallback_reason`, `stages` (`open_ms`, `work_ms`, `total_ms`), `counters` (`indexed_files`, `indexed_symbols`, `disk_files`, `disk_parses`, `fallbacks`) | `--timings` on `sym`, `map`, `edit`, and search with `--shape` (JSONL on stderr, not stdout) |
| `impact` | `generation`, `freshness` (`fresh`/`stale`/`unknown`), `source_revision`, `target` (`id`, `qualified`, `name`, `kind`, `path`, `line`, `end_line`, `signature`, `public`), `direct_callers`, `transitive_callers`, `callees`, `transitive_callees` (`id`, `qualified`, `evidence`, `name`, `kind`, `path`, `line`, `end_line`, `distance`, `score`), `linked_tests` (`path`, `package`, `package_name`, `framework`, `symbols`: `name`, `kind`, `line`, `distance`, `direct`, `heuristic`, `evidence`), `contracts` (`kind`, `name`, `path`, `line`, `signature`), `diffusion` (`time`, `epsilon`, `iterations`, `visited`, `truncated`), `counts` | `impact --json` |
| `impact_changed` | `generation`, `freshness`, `source_revision`, `changed_files` (`path`, `ranges`: `side`, `start_line`, `end_line`; `hunks`: `old_start_line`, `old_end_line`, `new_start_line`, `new_end_line`, `status`, `reason`, `symbols`), `unresolved_hunks` (`path`, bounds, `reason`), `symbols` (`id`, `qualified`, `name`, `kind`, `path`, `line`, `end_line`, `signature`, `public`), `callers` (`impact` node fields including `qualified`/`evidence`), `public_api_contracts` (`kind`, `name`, `path`, `line`, `signature`), `linked_tests` (`path`, `package`, `package_name`, `framework`, `symbols`) | `impact --changed --json` |
| `test` | `dry_run`, `targets` (`path`, `package`, `package_name`, `framework`, `command`, `evidence`, `heuristic`, `direct`, `symbols`; plus `exit_code`, `output` when executed), `exit_code`; dry-run targets omit `exit_code`/`output`; no linked targets adds `message` (`"no linked test targets found"`) and `targets: []` | `test --json` |
| `pack` | `query`, `max_tokens`, `snippets` (`name`, `qualified`/`evidence` optional on indexed path, `kind`, `path`, `start_line`, `end_line`, `mode`, `relevance`, `signature`, `body` for `full`, `tokens`), `stats` (`candidates`, `selected`, `dropped_boilerplate`, `duplicate_pairs`, `swaps`, `lexical_seeds`, `diffusion`: `iterations`, `visited`, `truncated`) | `pack --json` |

Index health reports the archive generation, statuses for `index.stamp` and `index.meta`, the archive digest validation path, and load timings. Source validation reports counts for metadata matches, content checks, and skipped candidates, plus walk and validation timings. These diagnostics are `null` in a check without a usable archive. Missing or stale sidecars can make a check slower while the index itself remains fresh. `index --json` build diagnostics instead report the new archive generation, post-save sidecar statuses (`valid`, `missing`, `unreadable`, `invalid`, `stale`, or `failed`), skipped files, metadata/hash cache-reuse counts, a fallback reason when the previous archive could not be fully reused, and optional `stages` with `--timings`. Per-tool `--timings` records are written as JSONL to stderr only when requested; they never alter stdout or the default stderr output.

`text` preserves the source line after newline/CRLF trimming. Agent mode additionally trims leading and trailing whitespace for display. Default `--json` output is unchanged unless `--shape`/`--dedup` is supplied; shaped/grouped records keep the same `type: "match"` for hits so existing consumers still see match lines. `map --json` only adds `symbols_total`/`symbols_omitted` when `--max-per-file` actually truncates a file. In human mode, `read` appends matching facts after an `== facts ==` header, `edit` prints `fact [glob] fact` lines (and any public-API warnings) to stderr, and `read --session` combines the unchanged stub with JSON's full hash and 12-character `short_hash`.

---

## Smart case

Smart-case is the default. No flag is needed for the common case.

| Pattern | Behavior |
| --- | --- |
| `needle` | Case-insensitive |
| `Needle` | Case-sensitive |
| `-i Needle` | Case-insensitive (explicit override) |
| `-s needle` | Case-sensitive (explicit override) |
| `-F needle` | Literal, case-insensitive |
| `-F Needle` | Literal, case-sensitive |

Escaped characters inside regex patterns are ignored when detecting uppercase literals, so constructs such as `\S` do not accidentally force case-sensitive matching. `-i` and `-s` are mutually exclusive.

---

## Language presets

`-t, --type` filters by extension using built-in presets. Multiple `-t` flags are OR-ed; combining `-t` with `-e` requires both filters to pass.

| Preset | Aliases | Extensions |
| --- | --- | --- |
| `rust` | `rs` | `.rs` |
| `java` | | `.java` |
| `python` | `py` | `.py`, `.pyi` |
| `typescript` | `ts` | `.ts`, `.tsx`, `.mts`, `.cts` |
| `javascript` | `js` | `.js`, `.jsx`, `.mjs`, `.cjs` |
| `go` | | `.go` |
| `c` | | `.c`, `.h` |
| `cpp` | `c++`, `cxx` | `.cpp`, `.cc`, `.cxx`, `.hpp`, `.hh`, `.hxx`, `.h` |
| `csharp` | `cs`, `c#` | `.cs` |
| `ruby` | `rb` | `.rb`, `.rake` |
| `php` | | `.php` |
| `kotlin` | `kt` | `.kt`, `.kts` |
| `swift` | | `.swift` |
| `shell` | `sh`, `bash` | `.sh`, `.bash`, `.zsh`, `.fish` |
| `html` | | `.html`, `.htm` |
| `css` | | `.css` |
| `json` | | `.json` |
| `yaml` | `yml` | `.yaml`, `.yml` |
| `toml` | | `.toml` |
| `markdown` | `md` | `.md`, `.markdown` |
| `sql` | | `.sql` |
| `xml` | | `.xml` |

Unknown types fail with exit code `2` and print the list of supported names.

---

## Architecture

```mermaid
flowchart LR
    CLI["cli.rs<br/>flags · parsing · subcommands · type presets"] --> MATCH["search/matcher.rs<br/>bytes regex · memchr · smart-case"]
    CLI --> WALK["search/walker.rs<br/>ignore traversal · globs · threads · symlinks"]
    CLI --> INDEX["index/<br/>mmap validated store · incremental SHA-256 · sidecars · CSR call graph"]
    INDEX --> ANALYSIS["graph.rs · hk.rs · impact.rs · pack.rs<br/>symbol resolution · hk-relax diffusion · impact report · token-budgeted pack"]
    CLI --> AGENT["ast/ · tools/<br/>map · sym · test · read · edit · undo · memory · hooks · err · report · git · setup"]
    CLI --> MCP["mcp/<br/>rmcp stdio · workspace confinement · prewarmed pool · warm index cache"]
    CLI --> LANG["lang.rs · grammars.json<br/>optional native grammar packs · verified catalog"]
    CLI --> LOC["loc.rs<br/>physical line counts · optional snapshot"]
    CLI --> UPDATE["tools/update/<br/>HTTPS Releases · size/SHA-256 checks · staged replace"]
    INDEX -. "fresh index reuse" .-> AGENT
    MCP --> BRIDGE["mcp/bridge.rs<br/>tokio → rayon oneshot · bounded admission"]
    BRIDGE --> SEARCH
    BRIDGE --> AGENT
    BRIDGE --> ANALYSIS
    AGENT --> STATE["tools/hash.rs · undo.rs · hooks.rs · memory.rs<br/>SHA-256 · checkpoints · hooks · session/fact state"]
    SYNTAX["ast/syntax.rs<br/>tree-sitter grammars · shared symbols · error checks · declaration spans"] --> AGENT
    SYNTAX --> INDEX
    LANG -. "lazy native parsers" .-> SYNTAX
    STATE --> INDEX
    SYNTAX --> SHAPE["search/shape.rs · search/dedup.rs<br/>enclosing symbols · grouping · Jaccard collapse"]
    MATCH --> SEARCH["search/searcher.rs<br/>mmap · reusable buffers · byte scans"]
    WALK --> SEARCH
    SEARCH --> QUEUE["bounded per-file queue"]
    QUEUE --> OUT["search/output.rs<br/>human · agent · JSONL · stats"]
    SEARCH -. "--shape / --dedup" .-> SHAPE
    SHAPE --> OUT
```

Source is organized into `src/search/`, `src/ast/`, `src/index/`, `src/tools/`, and `src/mcp/` submodules; `src/lib.rs` exposes those modules and re-exports the original flat module paths (`ripseek::matcher`, `ripseek::searcher`, `ripseek::map`, etc.) for backward compatibility.

| File | Responsibility |
| --- | --- |
| `src/main.rs` | Thin entrypoint: parse arguments, call `ripseek::execute`, exit with its status or map errors to exit code `2`. |
| `src/lib.rs` | Public API and orchestration: grouped module declarations, backward-compatible re-exports, subcommand dispatch (including `index`, `impact`, `test`, `pack`, `undo`, `memory`, `lang`, `update`, and `serve`/MCP), shared `search_text`/`SearchRequest` entrypoint reused by the CLI and MCP, matcher construction, outline/path inference, mode selection, thread/queue/stop setup, `--shape`/`--dedup` post-processing pipeline, rendering, stats, flat `--loc` dispatch; wires `read`/`edit` to sessions, checkpoints, hooks, and facts. |
| `src/cli.rs` | Clap `Cli` struct, subcommands (`index`, `impact`/`graph`/`deps`, `test`, `pack`/`budget`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `setup`, `report`/`feedback`, `sym`, `diff`, `blame`, `update`, `lang`, `serve`), `--loc` and `--changed`/`--staged` flags, size/thread/depth/token/diffusion parsers, language preset lookup. |
| `src/search/matcher.rs` | `regex::bytes` regexes, `memchr`/`memmem` literal matching, match offsets, outline pattern, Unicode case fallback, smart-case detection. |
| `src/search/walker.rs` | `WalkBuilder` + `OverrideBuilder`, parallel/sorted traversal, hidden/ignore handling, symlink following. |
| `src/search/searcher.rs` | Byte-level scanning, mmap fast path, reusable per-worker buffers, outline filtering, binary/UTF-8 checks, context, caps, stats; shaped/grouped hit variants and group labels. |
| `src/search/output.rs` | Human, `--agent`, and `--json` formatters, token budgets, agent truncation, shaped annotations/similar locations/group summaries, human summary, stderr stats. |
| `src/ast/syntax.rs` | Shared tree-sitter grammar registry, parsing, `LineSpan`/`Signature`/`Symbol` helpers, cross-language symbol extraction and declaration body spans, enclosing-symbol lookup, exact-name symbol search, signature normalization (including Python import-name recovery for indexed outlines), error-line detection. |
| `src/index/mod.rs` | `ripseek index` entrypoint, build/stats/check/LOC dispatch, index renderers, exit-code handling. |
| `src/loc.rs` | Parallel physical line counting, per-extension reports, and optional LOC snapshots shared by CLI and MCP, including cached live-fallback seeding for a missing snapshot and warning/live-scan without rewriting an invalid existing snapshot. |
| `src/grammars.json` | Registry of the 23 optional pinned native grammar packs: IDs, extensions, upstream repository/revision, symbol entrypoint, sample parse, and symbol node/name path. |
| `src/lang.rs` | User-scoped optional grammar pack management: offline `lang list`/`info`/`remove`, HTTPS `lang install`/`update` from the official `grammars-v1` catalog with identity/target/size/SHA-256/ABI/minimum-version/sample-parse checks, offline trusted-catalog `lang add`, symlink-safe bounded cache (`RIPSEEK_GRAMMAR_DIR` override), lazy native loading, and per-request MCP lookup refresh. |
| `src/index/schema.rs` | `rkyv` schema-v4 index (files, sorted integer-interned symbol-name/file-name/stem postings, symbols, lexical owners, qualified names, reference spans, per-edge evidence, imports, raw call offsets/names, forward/reverse CSR arrays), owned/archived validation, bounded edge resolution (`callees`/`callers`, qualified Rust resolution and scoped aliases before bounded fallback, 32-definition fanout cap, import-scoped generic names, 128-target per-source cap), CSR rebuild helpers. |
| `src/index/extract.rs` | Per-file tree-sitter extraction of retained declaration kinds, imports, and body call/reference identifiers across Rust/Java/Python/TypeScript/JavaScript, with 1-indexed inclusive spans and declaration traversal order preserved for indexed outlines. |
| `src/index/build.rs` | Ignore-aware metadata-first walk with expanded hard-skip/2 MiB/binary checks, parallel rayon read/hash/extraction with per-worker parsers, metadata cache reuse requiring recorded grammar-pack digest, `(size, nonzero mtime)`, and matching content hash in `index.meta`, unchanged schema v4 archive/sidecar reuse when strictly sorted candidates and metadata match one-to-one, separate header/payload writes, deleted-file pruning, CSR rebuild, best-effort sidecars, build diagnostics and timing stages, `IndexHealth`/`SourceValidation` for freshness `--check`, and read-only `--stats` without freshness checking. |
| `src/index/store.rs` | 64-byte magic/version/flags/length/checksum header, `rkyv` encode/decode, safe `bytecheck` archived validation, `archived_validated` zero-revalidation access under the load invariant, stamp/meta sidecar validation plus process-global per-archive meta cache, read-only `memmap2` load, atomic temp-file flush/sync/rename save, typed `StoreError`. |
| `src/index/reuse.rs` | Shared automatic index reuse and `--timings` diagnostics for `sym`/`map`/`search --shape`/`edit`: scope/index discovery, metadata-first or hashed freshness validation, direct explicit-file validation and contributing-path-only validation for shape/edit, full-workspace freshness checks for impact graph metadata, direct sorted archived-table validation for MCP without per-file path maps with lazy map/full-validation fallback, warm provider trait for MCP, canonical/relative path mapping, symbol body slicing, silent fallback contract. |
| `src/index/graph.rs` | Shared archived-index helpers: owned symbol metadata, exact-name resolution with `--file` path filtering/ambiguity diagnostics, language-aware public/type declaration classification, whole-identifier signature matching. |
| `src/index/hk.rs` | Local heat-kernel diffusion (`hk-relax`) over caller/callee/both CSR adjacency with `t`/`epsilon` truncation, tail bounds, bounded support/iterations, generic-name and degree-hub damping. |
| `src/index/impact.rs` | Blast-radius report builder: qualified-name and optional evidence metadata on targets/nodes, direct/transitive callers and callees, linked-test grouping with package/framework metadata plus heuristic/evidence flags, API/type/import contract collection, changed-files aggregation (`--changed [--staged]`) with batched diff/symbol lookups and baseline/current-side symbol resolution, graph generation/freshness/source-revision metadata, unresolved-hunk diagnostics, diffusion stats, human and JSON record renderers (`impact`, `impact_changed`). |
| `src/index/test_meta.rs` | Bounded package and test-framework detection for linked test files: Rust package roots and Cargo.toml names, nearest JS/Python/Java/Ruby/PHP manifests or configs (512 KiB reads, no code execution), framework inference, and Go package directories. |
| `src/index/pack.rs` | Context packing pipeline: lexical query scoring, shared one-file source cache and borrowed import tokens, role work grouped and sorted by path, hot/seed selection, graph expansion, shaped full/signature spans, qualified/evidence snippet metadata and human evidence lines, bounded zero-index fallback seeds/candidates with deterministic replay, boilerplate/clone filtering, QUBO pair matrix and deterministic greedy+2-opt solver, token estimator, strict rendered-budget trimming. |
| `src/search/shape.rs` | Opt-in `--shape` pass: enclosing-symbol attachment for supported matched files using fresh indexed spans when available with per-file tree-sitter fallback, noisy test/mock/generated path classification (`is_test_path` for linked tests), source-first grouping with `GroupSummary`. |
| `src/search/dedup.rs` | Opt-in `--dedup` pass: identifier tokenization, Jaccard near-duplicate collapsing (`0.6` threshold), low-entropy/generated down-ranking, deterministic output. |
| `src/ast/map.rs` | Parallel ignore-aware structural walker with per-worker parser reuse, `--max-filesize` read cap, `Project files:` sorted tree and `Code structure:` text headers for non-empty directories (outside `--max-lines`, outline-only JSON for zero/empty caps), fresh-index outline reuse with disk fallback, `--max-per-file` per-file symbol caps/truncation markers and JSON `symbols_total`/`symbols_omitted`, `--max-lines` prioritization, text/JSON map renderers. |
| `src/tools/read.rs` | Batch target/range parser, per-invocation canonical-path file cache (bytes/line indexes/revision hashes), `memmap2`/buffered reader, lazy `memchr` line scanner with range early exit, human/JSONL output, serialized session hash/range tracking with `unchanged @hash` stubs and unchanged-save skipping, implicit per-connection MCP delta state, fact attachment. |
| `src/tools/edit.rs` | Edit JSON parsing, unique/whitespace-fallback validation, conflict reporting, tree-sitter warning check, fresh-index non-blocking public API caller warnings, checkpoint/hook/rollback transaction flow, atomic temp-file writes, guarded-LCS/linear-fallback unified diff, fact attachment. |
| `src/tools/hash.rs` | Pure-Rust SHA-256 (one-shot and streaming updates, no extra crates), full/short hex hashes, and `unchanged @<short>` stub formatting shared by undo manifests and read sessions. |
| `src/tools/undo.rs` | Pre-edit checkpoint creation under `.ripseek/undo/<batch-id>/` with version-2 JSON manifests (legacy v1 compatible), original/expected-after snapshots and hashes, durable `journal.ndjson` state/outcome events, listing/newest ordering, workspace containment and relative-path validation, snapshot size/hash checks, live-content conflict detection, expected-revision-only restore with permissions, `--force` override, checkpoint removal, dry-run previews. |
| `src/tools/hooks.rs` | Opt-in `.ripseek/hooks.json` parsing/validation, sequential pre/post hook execution from the workspace root with context environment variables, strict/advisory failure handling, compressed and character-budgeted diagnostics. |
| `src/tools/memory.rs` | Session state (`.ripseek/sessions/<ID>.json`), merged line-range coverage, workspace-relative path keys, glob matcher, git-trackable `.ripseek/facts.json` store, `memory add/list/check` rendering, matching-fact attachment. |
| `src/tools/err.rs` | Child-process capture, byte-based `memchr` ANSI stripping, noise/warning filtering, actionable-error anchoring, context grouping/deduplication, exit-code passthrough, and shared output compression reused by hooks. |
| `src/ast/sym.rs` | Exact-name symbol definition lookup across supported languages, fresh-index exact span/body slicing with silent disk fallback, ignore-aware walker, signature-only/full-body rendering, JSONL `symbol` records, exact line spans. |
| `src/tools/report.rs` | Safe bug-report draft builder: regex redaction of tokens/keys/credentials/private keys/home paths, truncation limits, allowlisted `--timings` parsing (64 KiB cap, silent drop of invalid/unknown entries) and conditional Markdown/JSON timing metadata, Markdown + prefilled GitHub issue URL + single-record JSON output; never touches the network. |
| `src/tools/git.rs` | Read-only `diff`/`blame` wrappers around an allowlisted `Command::new("git")` call site, repository check, compact diff-stat/hunk parser, whitespace/context stripping, blame porcelain parser with short SHA/author/date, JSONL blame output. |
| `src/tools/setup.rs` | Safe installed-agent detection, marker-wrapped instruction block insertion/replacement (including report-draft permission guidance) with preserved line endings, dry-run planning, confirmation prompt, staged atomic writes. |
| `src/tools/test.rs` | Linked-test selection over `impact --changed`: framework adapters (Cargo, Vitest/Jest/Node, pytest, Go, Maven/Gradle/Java, RSpec/Minitest, PHPUnit), package/framework-aware target deduplication by `(package, framework, command)`, representative evidence/heuristic selection, `--dry-run` plans, sequential execution with compacted output and exit-code passthrough, and JSONL `test` records. |
| `src/tools/update/mod.rs` | CLI-only standalone self-update orchestration: official GitHub latest-release HTTPS metadata, semver precedence comparison, `--check`/`--force`, exact asset selection with size bounds per recognized target, package-manager detection, and installed-version reporting. |
| `src/tools/update/install.rs` + `install/windows.rs` | Archive extraction/validation (zip/tar.gz, size and SHA-256 digest when GitHub supplies it, target executable format checks), staged `.ripseek-update` directory beside the running binary, replacement with atomic rename on Unix, Windows `MoveFileExW` swap/backup plus a `powershell.exe` deferred-cleanup helper, and rollback/recovery diagnostics. |
| `src/tools/update/transport.rs` | The only HTTP/TLS client module: `ureq` + `rustls` agent with HTTPS-only requests, closed redirects, and an allowlist of official GitHub API/asset HTTPS authorities; enforced by the security workflow. |
| `src/mcp/mod.rs` | `ripseek serve --mcp` entrypoint: requires `--mcp`, canonicalizes `--root`, switches to the workspace root for engine-relative paths, starts the 2-thread Tokio runtime, and serves `rmcp` over stdio. |
| `src/mcp/server.rs` | `RipseekServer` with 13 `#[tool]` handlers (including `map.max_per_file`, `search.explain_no_match`, `report.timings`, and `index` LOC parameters `loc`/`loc_cached`/`loc_refresh`), read/destructive annotations, `ServerConfig` instructions, per-request grammar lookup refresh, tool-level vs protocol error mapping with recovery metadata/`next_call` and `Hint:` lines, `sym` suggestion hints vs empty-miss errors, `search_no_match` text/`structuredContent`, captured warnings/facts/stats, shared warm-index reuse with direct sorted freshness validation, implicit per-connection delta sessions, read-only cancellation, and per-tool path rewriting/validation. |
| `src/mcp/bridge.rs` | `CpuBridge`: routes CPU-bound closures from the Tokio runtime to a dedicated pre-warmed `rayon` thread pool via `tokio::sync::oneshot`, bounds analysis concurrency with reserved lightweight capacity for `read`/`memory`/`report`, keeps async threads responsive, and checks read-only cancellation checkpoints. |
| `src/mcp/cache.rs` | `IndexCache` implements `WarmIndexProvider`, shares one validation per file generation through a `OnceLock` stamped by size, modified/created timestamps, and Unix `(dev, ino)`, retries transient races up to 4 attempts, and invalidates on explicit builds. |
| `src/mcp/params.rs` | Typed `Deserialize + JsonSchema` parameter structs for all 13 tools, doc-comment schema descriptions, defaults, and validation (mode/flag conflicts, ranges, required fields). |
| `src/mcp/paths.rs` | `Workspace`: canonical root confinement; rejects empty/NUL/escaping paths, normalizes `.`/`..`, checks existing targets and nearest ancestors for symlink escapes, returns `/`-separated root-relative paths. |
| `src/mcp/instructions.rs` | Embedded `ServerConfig` instructions (tool workflow, `map.max_per_file`, automatic index reuse with disk fallback, edit public-API warnings) and the exact safe bug-reporting rule verified by tests. |
| `tests/` | End-to-end binary suites: shared helpers in `common/mod.rs`, plus `search_tests`, `agent_tests` (including `--shape`/`--dedup`), `map_tests`, `qualified_edges` (Rust qualified resolution/evidence), `index_tests`, `index_reuse_tests` (indexed `sym`/`map`/`shape` parity, scope discovery, stale/corrupt fallback, edit public-API warnings), `loc_tests`, `builtin_grammars_tests`, `impact_tests`, `pack_tests`, `read_tests`, `edit_tests`, `undo_tests`, `hooks_tests`, `memory_tests`, `err_tests`, `setup_tests`, `report_tests` (redaction and timing metadata), `sym_tests`, `git_tests`, and `mcp_tests` (14 stdio JSON-RPC tests: initialize/tools/errors/confinement/warm cache/index reuse/LOC/grammar refresh/implicit delta isolation). |
| `benches/search.rs` | Literal vs regex, count vs content, mmap vs buffered. |
| `benches/search_bench.rs` | Synthetic-repo walk and CLI count benchmarks. |

### Design invariants

- **Parallel by default, bounded by design.** Workers spread files across logical CPUs; `-j` caps them. Streaming runs (everything except collecting modes `--sort`, `--shape`, and `--dedup`) send bounded per-file hit batches through an `mpsc::sync_channel` of capacity `workers.clamp(1, 8)` and render on the main thread inside `thread::scope` while workers run; there is no dedicated consumer/output thread, and a full-drive scan does not accumulate one allocation per result in memory. Uncapped sorted searches can parallelize, while a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal select with one sorted worker; collecting modes scan first and truncate only rendered output for `--max-tokens`.
- **Bytes on the hot path.** Regexes are compiled as `regex::bytes::Regex` and literals use `memchr`/`memmem`. Count and list modes never convert lines to `String`; content mode validates UTF-8 only because it must render text.
- **Reusable worker state.** Each walker thread owns a scratch line buffer that grows to the largest line it has seen and is reused for subsequent files. Per-line `String`/`Vec` allocation is eliminated from count, `-l`, and `--files-without-match` scans.
- **Memory-mapped large files.** Files above 64 KiB are scanned through a zero-copy `memmap2` mapping with newline positions found by `memchr`; smaller files use a reusable `BufReader` buffer. Mapping failure falls back to buffered reads.
- **Per-file atomic output.** Hits are buffered per file and sent as one batch, so binary detection can discard a file's results and parallel context groups never interleave.
- **A single result budget.** Results are reserved with an atomic counter. Content mode claims one slot per match; file modes claim one per file. Context lines never consume slots, and trailing context is flushed after the final match. `--max-count` adds an independent per-file cap.
- **Agent-first defaults.** `-a` trims text, drops the summary footer, caps results at 100 unless `-m` is given, and shortens lines over 200 characters to a match-centered window.
- **Bounded subcommand memory.** `map` walks in parallel with one reused tree-sitter parser per worker, skips files above `--max-filesize` before reading, caps in-flight reads at the limit, and can reuse a fresh index instead of reparsing indexed files. `--max-per-file N` caps each file's symbols so one large file cannot consume the whole line budget: text emits `  ... (+M more)` (counted toward `--max-lines`), JSON adds `symbols_total`/`symbols_omitted` only for truncated files, Text-mode directory maps print a sorted `Project files:` tree and `Code structure:` header that do not count toward `--max-lines`, while direct single-file mapping stays unlimited and JSON stays outline-only. `edit`'s unified diff falls back from an LCS matrix to linear `-/+` blocks when `old_len * new_len` exceeds 250,000 cells.
- **Output-aware stopping.** `--max-tokens` is enforced by the renderer on complete records and, in streaming modes, feeds a shared stop flag back to workers (with the dropped receiver waking blocked sends) so a token-capped run does not scan the rest of the tree after the budget is exhausted; collecting modes (`--sort`, `--shape`, `--dedup`) complete their scan first and only truncate rendered output, including the CLI `search_no_match` record.
- **Opt-in result shaping.** Default, `-a`, and `--json` search output is unchanged unless `--shape` or `--dedup` is passed. Both flags force result collection (and stable sorting when `--sort` is set), parse only matched supported-language files up to 2 MiB, and never alter search matching, caps, or exit codes.
- **Safe-by-default reporting, git context, and hooks.** `report` only writes a redacted draft to stdout and never posts or uses the network; `diff` and `blame` are read-only wrappers around the local `git` CLI. Hook commands run only when `.ripseek/hooks.json` is configured and are bypassable with `--no-hooks`. Subprocess spawning is confined to the allowlisted `src/index/impact.rs`, `src/tools/err.rs`, `src/tools/git.rs`, and `src/tools/hooks.rs` sites plus the fixed `powershell.exe` deferred-cleanup helper in `src/tools/update/install/windows.rs`, enforced by the security workflow.
- **Transactional edits with provenance and verified checkpoints.** `edit` operations can require the original file revision hash, resolved byte span, and enclosing declaration name, and `--dry-run` produces a checksummed stateless plan token that commit revalidates before hooks, checkpoints, or writes; conflicts return typed records with the latest full revision and expected/affected ranges. Syntax warning comparison maps original tree-sitter `ERROR` diagnostics forward through sequential edits so moved pre-existing errors are ignored and only newly introduced errors warn. Every changed `edit` batch snapshots target files under `.ripseek/undo/<batch-id>/` before writing, recording relative paths, before/expected-after SHA-256 hashes, sizes, timestamps, permissions, and a durable `journal.ndjson` of batch state and per-file outcomes. Commit preflights live content before replacing each file, rolls back already-replaced files on failure, and reports the checkpoint ID plus per-file outcomes if recovery is still needed. `undo` validates workspace containment, relative paths, sizes, and hashes, refuses symlink/directory targets, restores only files still at the expected revision, preserves intervening edits unless `--force` (MCP `force`) is passed, and removes the checkpoint on success. Pre hooks run before the checkpoint and any writes; strict post-hook failures keep changes by default and roll back transactionally only when configured.
- **Hash-backed project state.** Pure-Rust SHA-256 in `src/tools/hash.rs` drives undo manifests, read sessions, and the incremental binary index. Read sessions store content hashes and merged line ranges under `.ripseek/sessions/<ID>.json`, serialize full load/observe/save transactions per session ID, skip unchanged saves, and reuse a per-invocation canonical-path file cache (bytes, line indexes, revision hashes) while metadata matches. Over MCP, implicit `delta: true` without `session` keeps per-connection in-memory state instead of shared session files. Facts live in git-trackable `.ripseek/facts.json` with glob validation; malformed facts warn non-fatally on `read`/`edit` but fail `memory` with exit code `2`.
- **Validated incremental binary index.** `ripseek index` stores `.ripseek/index.bin` as a 64-byte magic/version/length/SHA-256 header plus a `rkyv` 0.8 archived payload, loaded through a read-only `memmap2` mapping. Loads verify the header/length, SHA-256 digest (recomputed unless `index.stamp` matches size, mtime, and header digest), and safe `bytecheck` + semantic table/CSR invariants before use; corrupt, truncated, checksum-mismatched, or old-schema files fail safely and default builds fall back to a full rebuild. Schema version 4 stores lexical owners, qualified names, reference spans, per-edge evidence, and sorted symbol-name/file-name/stem postings; when all candidate files, metadata, and files+meta match an existing valid schema 4 archive one-to-one, builds reuse the unchanged archive and sidecars without rewriting bytes or mtimes. Build/check diagnostics expose archive generation, sidecar statuses, cache reuse, skipped files, fallback reason, archive/source validation, and optional `--timings` stages (`--stats`/`--check` JSON include `health`; `--check` adds `source_validation`). Builds discover metadata first and read/hash/extract in parallel on the rayon pool; unchanged files reuse cached stubs, imports, and raw calls by SHA-256, can skip re-reading when recorded grammar-pack digest and `(size, nonzero mtime)` metadata still match `index.meta` and the stored hash still matches the archive, and reuse the archive and sidecars without rewriting when all candidate paths are strictly sorted and candidates, archived files, and metadata line up one-to-one; modified/new files are reparsed, deleted files dropped, and forward/reverse CSR call edges rebuilt cleanly with bounded fanout (Rust paths and scoped aliases before same-file fallback, ≤32-definition full linking, import-scoped high-fanout names, ≤128 targets per source). Sidecars are written best-effort only by builds; missing or bad sidecars fall back to slower full validation. Writes use a unique temp file in `.ripseek/`, flush/sync, then atomic rename. Raw `unsafe` code is confined to the allowlisted `MmapOptions::new().map` call sites and reviewed `rkyv::access_unchecked` call in `src/index/store.rs` (used only after load-time validation), verified native grammar loading (`libloading` symbols + `Language::from_raw`) in `src/lang.rs`, and `MoveFileExW`/`GetSystemDirectoryW` in `src/tools/update/install/windows.rs`. Cached-file reuse also requires the recorded grammar pack digest to match the currently installed pack.
- **Automatic, best-effort index reuse.** When `.ripseek/index.bin` is present and fresh, `sym`, `map`, `search --shape`, and `edit` reuse its validated archived spans and tables (with `serve --mcp` sharing the same warm mapping used by `impact`/`pack`), never write `.ripseek/`, and silently fall back to their disk/tree-sitter path when the index is missing, stale, corrupt, or out of scope. Passing `--timings` adds one stderr JSONL record with index reuse state, fallback reason, stages, and counters; `report --timings` embeds allowlisted timing metadata in JSON/Markdown drafts. For MCP freshness checks, sorted archived file tables and metadata are validated directly in table order without building per-file path maps; changed, unsorted, or missing-sidecar cases fall back to full validation, unsorted archives use a lazily built map, explicit files outside the index fall back to disk, and additions, modifications, and deletions are still detected. No command builds an index implicitly. Reuse keeps output identical to the disk path; `edit` additionally emits a non-blocking stderr warning when a changed line range intersects an indexed public API symbol that has callers.
- **Bounded blast-radius analysis.** `ripseek impact` reuses the validated archived index and CSR edges without writing anything. BFS is capped by `--depth` (1–64), while `hk-relax` diffusion prunes transitions below `epsilon`, bounds active support/iterations, and uses a tail bound plus generic-name and degree-hub damping so scores stay close to the target instead of leaking into `log`/`Error`/`String` utilities. Output separates direct/transitive callers and callees, linked test files, contracts, and diffusion stats in both human and JSON forms.
- **Hard-budget context packing.** `ripseek pack` combines lexical query scoring, shaped full/signature spans, clone/density signals, graph expansion, and `hk-relax` relevance into a deterministic QUBO/2-opt selection over at most 200 candidates. The rendered human or JSON output is re-estimated with the four-characters-per-token convention and trimmed from the lowest-relevance end until it fits `--max-tokens`; output is empty (exit `0`) when only the envelope itself exceeds the cap. Generated paths and low-entropy boilerplate are dropped, and clones receive a strong duplicate penalty plus a final dedupe pass. Per-file source work is shared through one retained current file and borrowed import tokens, and zero-index fallback bounds diffusion seeds and signature candidates, replaying only when truncation could change the true maximum lexical score so deterministic ranking is preserved.
- **Two-dimensional filtering.** `--outline` adds an independent, line-anchored definition matcher. The user pattern selects the text to highlight; the outline matcher selects the lines that are eligible.
- **Ignore-aware traversal.** `.gitignore`, `.ignore`, global git excludes, and parent ignore files are respected by default; `--hidden`, `--no-ignore`, and `--follow` opt out independently.
- **One async boundary, one CPU pool.** Tokio exists only inside `src/mcp/` for the `rmcp` stdio transport and is statically restricted to that module by the security workflow. All engine work crosses a `tokio::sync::oneshot` bridge to a dedicated `rayon` pool, so CLI commands stay synchronous and MCP protocol I/O is never blocked by `mmap`, tree-sitter, diffusion, or packing work.
- **Warm, confined MCP engine.** `serve --mcp` binds one canonical workspace root, validates and confines every tool path (including symlink and nearest-ancestor checks), bounds analysis with a `(pool_threads - 1).max(1)` semaphore while reserving lightweight capacity for `read`/`memory`/`report`, cancels read-only requests at checkpoints (session/delta reads are non-read-only), keeps implicit per-connection delta state in memory, loads `.ripseek/index.bin` lazily once and reuses its validated mapping through a per-generation `OnceLock` across `impact`, `pack`, `sym`, `map`, `search --shape`, and `edit`, supports LOC reports and snapshot refresh through `index`'s `loc`/`loc_cached`/`loc_refresh` parameters, supports `search.explain_no_match` records in a second text block and `structuredContent`, attaches `_meta["ripseek/recovery"]` metadata and `Hint:` lines to correctable failures, returns `sym` indexed misses with close-name suggestions as successful hint results while empty misses remain tool-level errors, refreshes grammar lookups per request without ever downloading packs, and never writes diagnostics to process stdout/stderr. The advertised instructions cover `map.max_per_file`, automatic index reuse with disk fallback, non-blocking edit public-API warnings, optional grammar installation from a terminal, and the exact safe bug-reporting rule requiring human permission before filing an issue.
- **Package- and framework-aware linked test selection.** `ripseek test` reuses the changed-files impact graph to choose test targets linked to touched symbols. Linked test files are annotated from workspace-relative paths and bounded (`512 KiB`) nearest manifests/configs without executing project code: `package`/`package_name`, plus a framework adapter for Cargo (nested crates get `--manifest-path <package>/Cargo.toml`; package-relative `tests/` files use `--test <stem>`, unit tests filter by symbol name), Vitest/Jest/Node, pytest, Go, Maven/Gradle/Java, RSpec/Minitest, and PHPUnit. Targets are deduplicated and sorted by `(package, framework, command)` so identical test names such as `smoke` in different packages produce distinct commands, and each target/symbol exposes representative `evidence` plus a `heuristic` flag (true when the shortest link path uses a heuristic graph hop). `--dry-run` renders the plan without spawning anything (package, framework, command, selection kind, and evidence in human output; full metadata in JSON), while execution runs targets sequentially through the shared command wrapper, stops at the first non-zero exit, compacts output, and returns that exit code. It requires a valid index and git diff and exits `2` otherwise; no linked targets prints `test: no linked test targets found` and exits `0`.
- **LOC reports and explicit snapshots.** `index --loc` and flat `-c PATTERN --loc` count files, code, blank, and total lines by extension via parallel physical line scanning; the flat form ignores the pattern and reports live counts for the selected files, and both skip NUL-containing files and filter only directories named `.git`/`.ripseek`. Plain `--loc` scans live and writes nothing; ordinary `index` builds never touch the LOC snapshot. Explicit `--loc-refresh` (or MCP `loc_refresh`) always scans live and atomically writes or replaces `.ripseek/loc-v1.json`; the `--loc-cached` live fallback seeds a missing snapshot after scanning. `--loc-cached` validates only snapshot structure (`files > 0`, `code + blank == total`, no overflow) with no freshness check, warning and scanning live without rewriting when an existing snapshot is invalid. `index --loc` never builds or modifies `.ripseek/index.bin`.
- **Verified optional grammar packs.** 23 pinned native parser packs are managed by `ripseek lang` in a user-scoped cache (`RIPSEEK_GRAMMAR_DIR` override or the platform user data directory, never inside repositories): `install` and `update` fetch the official `grammars-v1` HTTPS catalog and verify catalog identity, target, size, SHA-256, ABI compatibility, minimum `ripseek` version, and a sample parse/extraction before publishing atomically; `add` performs the same checks offline against a trusted local catalog and pack file; `list`, `info`, and `remove` work offline. Packs load lazily via allowlisted `libloading` symbols from the embedded `grammars.json` registry and are retained for the process lifetime, while each CLI/MCP request bumps a lookup generation so newly installed, updated, or removed packs are discovered; built-in grammars and all non-AST commands work without any pack.
- **Local-first, opt-in network.** Only explicit `update`, `lang install`, and `lang update` commands contact the network. `src/tools/update/transport.rs` is the sole module using `ureq`/`rustls`, with HTTPS-only requests, closed timeouts, response-size limits, and redirects permitted only between official GitHub API and release-asset hosts (enforced by the security workflow). Search, indexing, AST tools, MCP, `lang list`/`info`/`remove`, and offline `lang add` require no network, telemetry, or background daemon.
- **Explicit, verified self-update.** `ripseek update` is CLI-only and queries the latest stable GitHub Release over HTTPS, comparing installed and latest versions by semver precedence. It never downgrades and allows a same-version reinstall only with `--force`; `--check` never downloads. It refuses package-manager and system install paths (Scoop, Homebrew, WinGet, Cargo, and standard managed locations) with the matching upgrade command, selects the exact published archive for the current target (Windows x86_64, macOS Apple Silicon, Linux x86_64), verifies metadata size and content-length plus GitHub's SHA-256 digest when supplied (warning when absent), and checks the extracted executable format. Replacement is staged in `.ripseek-update` beside the running executable after rechecking that it has not changed. On Unix it uses a recovery hard link, directory sync, and atomic rename; on Windows it uses `MoveFileExW` swap/backup plus a deferred `powershell.exe` cleanup helper, retaining recovery information if replacement or sync fails.
- **Zero required configuration.** Behavior is determined by flags and the files on disk. Optional `.ripseek/hooks.json` and `.ripseek/facts.json` are opt-in; `.ripseek/undo/`, `.ripseek/sessions/`, `.ripseek/index.bin` plus best-effort `index.stamp`/`index.meta` sidecars, and `.ripseek/loc-v1.json` are created only by the workflows that use them (ordinary `index` builds never touch `loc-v1.json`, and `--loc-cached` seeds it only when missing); and optional grammar packs live in a user-scoped cache created only by explicit `lang` operations. Nothing needs to be configured before searching, mapping, indexing, or serving MCP.

The crate is also a library: `ripseek::run(Cli)` executes a parsed invocation, `ripseek::execute(Cli)` returns the process exit code (preserving wrapped-command status for `err`), and the grouped `search`, `ast`, `index`, and `tools` modules are public for integration or reuse. Backwards-compatible top-level module re-exports (`ripseek::matcher`, `ripseek::searcher`, `ripseek::map`, etc.) keep existing callers working.

---

## Performance and scaling

Benchmark results are generated from the shared `site/src/data/benchmarks.json` summary and published in [BENCHMARKS.md](BENCHMARKS.md) and on the [benchmarks page](site/src/pages/benchmarks/index.astro). The current mixed-corpus run (`mixed-heavy-v1`: 1,931 files / 66.7 MB — 601 source files with 1,374,113 lines, 204 configs, 1,101 ignored dependency files, 4 × 5 MB generated/minified files, 20 binary blobs, max depth 25) was measured locally on Windows 11 (8 logical cores); macOS and Linux remain pending the first run of the cross-platform GitHub Actions matrix.

| Measurement (Windows) | ripseek | OS baseline |
| --- | ---: | ---: |
| Warm startup (`--version`, 10-run median) | 9.28 ms · 4.8 MB | pwsh 418.75 ms (45.1× slower); Windows PowerShell 5.1 1,440.64 ms (155.2× slower) |
| Full literal count (`-c -F`) | 133.07 ms · 23.6 MB | findstr 2,553.41 ms (19.2× slower); pwsh `Select-String` 58,789.44 ms (441.8× slower) |
| Extension-filtered literal count (`-c -e rs -F`) | 46.07 ms · 7.4 MB | — |
| Complex regex count (`-c`) | 170.20 ms · 17.4 MB | pwsh regex 1,532.93 ms (9.0× slower) |
| Agent search (`-a -F`, capped at 100) | 32.43 ms · 6.4 MB | Early exit; not directly comparable to a full count |
| Count without ignore rules (`-c -F --no-ignore`) | 140.99 ms · 19.4 MB | Same file set as the OS baselines |
| Structure map (`map --max-lines 300`) | 2,020.94 ms · 70.5 MB | findstr definition regex 1,809.02 ms (1.1× faster approximation, no AST); pwsh definition regex 18,908.79 ms (9.4× slower); pwsh traversal-only walk 1,511.06 ms |
| Batch read (`read <12 targets>`) | 10.23 ms · 5.1 MB | pwsh `Get-Content` 569.10 ms (55.6× slower); JSONL read 12.34 ms · 5.1 MB |

The OS built-in baselines are not ignore-aware and scan `node_modules/`, `target/`, and `dist/`; the `--no-ignore` row shows the like-for-like file set. The previous 100,000-file Windows/macOS numbers are kept as clearly labeled historical data in [BENCHMARKS.md](BENCHMARKS.md) and are not comparable with the mixed-corpus tables. The implementation gets its throughput from:

- Parallel traversal across logical CPUs using the `ignore` crate, with `-j` to cap concurrency.
- `memchr` / `memmem` SIMD-backed substring search for fixed strings.
- `regex::bytes` for pattern searches without per-line UTF-8 validation in count/list modes.
- Automatic `memmap2` scanning for files above 64 KiB, avoiding `BufReader` copies.
- Reusable per-worker line buffers, so count/list scans allocate no `String` per line.
- Streaming reads for small files and early exits for `-l`, `--files-without-match`, and `--max-count`.
- Bounded per-file hit batches streamed through an `mpsc::sync_channel` sized by `workers.clamp(1, 8)` and rendered on the main thread inside `thread::scope` while workers run (no dedicated output/consumer thread), replacing unbounded result accumulation; collecting modes (`--sort`, `--shape`, `--dedup`) scan before rendering, uncapped sorted searches can parallelize, and finite-capped (including `-a`'s default 100), `--follow`, symlink-root, or overlapping-root-spelling sorted runs use one worker.
- Parallel `map` traversal with a reused tree-sitter parser per worker and `--max-filesize` (default `2M`) to keep oversized generated files out of memory; text-mode directory maps print a sorted `Project files:` tree, fresh-index reuse avoids reparsing indexed files, `--max-lines` caps only outline entries/file objects, and `--max-per-file` keeps one huge file from crowding out the rest of the outline.
- Incremental `index` walks metadata first (reusing ancestor traversal paths), reads/hashes/extracts in parallel, stores schema version 4 lexical owners, qualified names, reference spans, edge evidence, and sorted symbol-name/file-name/stem postings, reuses an unchanged archive and sidecars without rewriting when candidates, archived files, and metadata line up one-to-one in strictly sorted path order, reuses unchanged per-file stubs, imports, and raw calls via SHA-256 hashes (skipping re-reads when `index.meta` records matching grammar-pack digest, `(size, nonzero mtime)`, and hash, and skipping payload re-hashing via `index.stamp` when metadata matches), bounds high-fanout edges, and serves the archived tables and CSR call graph through a validated zero-copy `mmap`. Index writes separate header/payload pieces, changed-impact lookups are batched, and shared `HitPath`/read-buffer/qualified-metadata work keeps memory compact.
- Automatic fresh-index reuse in `sym`, `map`, `search --shape`, and `edit` skips tree-sitter reparsing for indexed files while preserving silent disk fallback; `--timings` can expose reuse state, fallback reason, stages, and counters on stderr.
- MCP pre-warms its CPU pool, bounds analysis at `(pool_threads - 1).max(1)` with reserved capacity for lightweight `read`/`memory`/`report` requests, cancels read-only work at checkpoints, shares one validation per index generation through a `OnceLock` cache stamped by size/timestamps/Unix `(dev, ino)`, and isolates implicit `delta: true` read state per connection.
- A speed-focused release profile (`opt-level = 3`, fat LTO, one codegen unit, stripped) that compiles the tree-sitter grammar crates for size (`opt-level = "z"`).
- `--max-filesize` and `-t` to skip generated, vendored, or binary blobs.

### Benchmark harness

The repository ships two benchmark layers:

**End-to-end cross-platform benchmark** — `benches/benchmark.py` generates a deterministic mixed corpus and measures warm startup, search, `map`, `read`, and peak memory against OS built-ins. `run` writes per-OS JSON and Markdown to `bench-results/`; `merge` combines the per-OS files into the canonical `site/src/data/benchmarks.json` summary and regenerates `BENCHMARKS.md`:

```powershell
# Build the release binary first
cargo build --release

# Full run (use python3 on macOS/Linux; --quick for a smoke run)
python benches/benchmark.py run --binary target/release/ripseek

# Merge per-OS results into BENCHMARKS.md + site/src/data/benchmarks.json
python benches/benchmark.py merge --input-dir bench-results
```

`.github/workflows/benchmark.yml` is manual-only (`workflow_dispatch`, optional `baseline_ref` input). It builds and runs the same harness one OS at a time (`max-parallel: 1`, each on its own fresh `windows-latest`, `macos-latest`, or `ubuntu-latest` VM with `Swatinem/rust-cache`) to reduce cross-job noise, and builds a fanout baseline binary from `baseline_ref` (defaulting to the latest reachable `v*` tag, skipped when that tag points at `HEAD`). Each OS job uploads `bench-results/<os>.json` and `.md`; a merge job downloads all artifacts, renders `BENCHMARKS.md` and `site/src/data/benchmarks.json`, uploads the report artifact, and auto-commits the updated report and site JSON back to the branch so the site deploy picks them up. The commit uses `GITHUB_TOKEN`, so it does not trigger other workflows; CI and security workflows also ignore site-only and benchmark-data-only pushes. Until a platform has run, its environment is kept in the shared JSON as explicitly pending.

**Criterion micro-benchmarks** remain wired into Cargo:

```powershell
# Build benchmarks without running them (useful in CI)
cargo bench --no-run

# Literal vs regex, count vs content, mmap vs buffered
cargo bench --bench search

# Synthetic 1,000-file repository walk and CLI count comparison
cargo bench --bench search_bench
```

`benches/search.rs` generates an 8 MiB corpus under `target/bench-data/` and compares:

| Group | Measurements |
| --- | --- |
| `literal_vs_regex` | `-F`-style literal vs `regex::bytes` search |
| `count_vs_content` | `-c` count-only vs full matching-line construction |
| `mmap_vs_buffered` | forced `memmap2` vs `BufReader` on the same file |

`benches/search_bench.rs` generates a synthetic repository with ignored noise, benchmarks a raw parallel walk, and, when `target/release/ripseek` exists, compares it with a `ripseek -c` CLI invocation. Criterion writes HTML and estimates under `target/criterion/`.

The main trade-offs are explicit: collecting modes (`--sort`, `--shape`, `--dedup`) buffer hits before rendering, and sorted runs use a single worker when a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal could affect deterministic selection (uncapped sorted searches can run in parallel); content mode must validate UTF-8 to render text; `-c` reads each candidate file to the end unless `--max-count` stops it; and memory-mapped scans assume the underlying file is not truncated concurrently, the same trade-off other grep-class tools make.

---

## Testing and quality

The project is expected to stay warning-free and fully tested:

```powershell
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo bench --no-run
python -m unittest discover -s scripts/tests -v
python scripts/version.py check
python scripts/release_packaging.py validate
```

At the time of writing:

- **251 unit tests** cover fresh-index reuse validation and warm-provider consultation, sidecar binding/stamp handling, index diagnostics/health/source validation, qualified reference resolution and edge evidence, `--timings` records and `report --timings` parsing, cross-file edge fanout caps, CPU bridge pre-warm, bounded scheduling and cancellation behavior, Python import-name recovery, size/thread/depth/token/diffusion parser validation, language presets, subcommand/alias parsing (including Phase 2 flags/subcommands, `index` and LOC modes/conflicts, `impact`/`pack` options, `test`, `update`, and `lang` commands), smart-case, literal matching (ASCII, Unicode, invalid UTF-8), match offsets, the outline definition pattern, byte regex matching, extension/type filters, per-file caps, files-without-match, binary/UTF-8 scan behavior, token estimates, agent truncation, byte formatting, tree-sitter parsing/error detection, shared `LineSpan`/`Signature`/`Symbol` extraction across Rust/Java/Python/TypeScript/JavaScript, enclosing-symbol lookup, exact-name symbol lookup, map hard-skip/prioritization, index schema/CSR forward+reverse validation/name resolution, cross-language AST call/import extraction, header magic/schema/truncation/checksum validation, incremental hash reuse and freshness/corruption reporting, read range parsing/clamping/raw line scanning/CRLF lossy decoding, edit validation/conflict/whitespace fallback/revision-span-symbol preconditions/dry-run plans/stale-plan rejection/typed conflicts/diff/large-diff fallback/syntax warnings with shifted-span diagnostic mapping/commit rollback and live-conflict detection/forced checkpoint recovery, pure-Rust SHA-256 vectors/streaming updates/file hashing and stubs, undo UTC timestamps/manifest path and ID validation/checkpoint create-list-restore/journal v2 replay/tamper and traversal rejection/Unix permission bits, hooks config defaults/invalid configs/diagnostic compression and truncation/execution, memory session IDs/session roundtrips/range merging/glob matching/workspace-relative key normalization/facts persistence and matching, error filtering/grouping/CRLF/disjoint groups/empty-command rejection/byte-based ANSI stripping, setup block creation/append/marker replacement/CRLF preservation/malformed-marker refusal/agent-directory detection, `--shape` noisy/test-path classification and source-first grouping, `--dedup` tokenization/Jaccard collapsing/low-entropy and generated down-ranking/empty-token handling, `index`/`graph` symbol resolution/visibility/identifier matching, `hk-relax` diffusion truncation/hub damping/generic-name suppression, `pack` token estimation/QUBO budget/pair bonuses/duplicate penalties/2-opt swaps/query tokenization/clone detection, `report` redaction/truncation/percent-encoding, `sym` cross-language/signature-only/ignore handling, and `git` diff parsing/header-like changes/quoted paths/blame porcelain/date-timezone conversion/blame range parsing; changed-diff hunk parsing and aggregate changed-impact mapping; LOC line counting/snapshot validation; linked-test target selection and dry-run JSON; updater version precedence, asset selection, archive digest/length and executable-format validation, package-manager detection, staged replacement, Unix/Windows swap rollback, and transport URL/redirect allowlists; plus `lang` command/registry closure and official fetch byte-verification checks.
- **189 integration tests** exercise the compiled binary against temporary directories: `qualified_edges` Rust qualified resolution/evidence edge kinds and spans; `report_tests` redacted drafts and allowlisted timing metadata; `index_reuse_tests` fresh-index `sym`/`map`/`shape` parity, scope discovery, stale/corrupt/ignored-scope fallback, and edit public-API warning cases; `loc_tests` extension totals, live edits, snapshot refresh/cached reuse, invalid-snapshot fallback without state rewrites, and warm latency; `builtin_grammars_tests` extension resolution/new-built-in extraction/error detection, aliases, CLI map/sym/shape/pack/index/impact/edit parity, and incremental index reuse when new-language files appear; `map --max-per-file` caps/truncation/single-file behaviour; fixed strings, context grouping, JSONL schemas, binary and non-UTF-8 files, CRLF handling, globs, size limits, max-result early exit, parallel output contiguity, sorted determinism, hidden/ignored overrides, file lists, counts, language presets, `--max-count`, `--files-without-match`, `--stats`, `-j`, `--follow`, the large-file mmap path, `--max-tokens` (including parallel worker shutdown), match-centered agent truncation, patternless/patterned `--outline`, `--shape` symbol attachment/grouping/default-output stability, `--dedup` collapse/down-ranking/determinism/combined `--shape --dedup`, plus `map` extraction/skips/JSON/limits/size caps/parallel determinism/empty-single-missing paths/case-insensitive hard skips; `index` build/skip rules/gitignore/JSON summary, incremental modify+delete+add hash reuse, `--rebuild`, `--stats` human/JSON/missing/corrupt/no-rewrite, `--check` fresh/stale/missing/corrupt/old-schema/corruption recovery/no-write, and invalid roots; `impact` separated callers/callees/linked tests/contracts JSON and human output, `graph`/`deps` aliases, `--depth`/`--max-depth`/`--time`/`--diffusion-time`/`--epsilon`/`--tol` validation and effects, `--file` disambiguation with relative/suffix paths, missing/corrupt index, and unknown/empty/ambiguous symbols; `pack` hot-target full bodies vs caller signatures, paired type inclusion, clone/boilerplate/generated dropping, strict JSON+human budgets (including tiny/quoting cases), `budget` alias, explicit path, relevance filtering/no-match behavior, read-only index verification, and invalid query/option/missing/corrupt-index errors; `read` batching/clamping/missing files/JSON/empty-single-line/CRLF/invalid UTF-8/malformed targets/JSON escaping/session hashes and unchanged stubs/`--delta` default session/merged partial-range coverage/invalid session IDs/malformed-facts warnings; `edit` atomic success/conflict abort/whitespace fallback/stdin/syntax warnings/sequential path spellings/ambiguous whitespace/missing files/empty-noop/preexisting syntax errors/invalid schema/non-UTF-8 abort/automatic checkpoints/outside-workspace rejection/malformed-facts warnings; `undo` manifest contents and hashes/journal events/list ordering/dry-run/stacked latest-then-previous restores/selective `--id` restores/intervening-edit conflict preservation and `--force` recovery/invalid and missing IDs/tampered-snapshot rejection/manifest traversal rejection/workspace-boundary rejection/Unix permission restore; `hooks` no-config no-op/malformed-config blocking and `--no-hooks` bypass/strict pre-hook abort/advisory pre-hook continuation/post-hook compressed diagnostics/output truncation/config and CLI rollback/phase-files-root-and-batch environment; `memory` fact add/list/check and JSON/duplicate detection/glob-scoped attachment on read and edit/malformed and wrong-version facts handling/invalid glob and fact rejection; `err` filtering/deduplication/warnings/exit-code preservation/spawn failure/noise-only output/quiet failures/merged-split groups/stdout+stderr/ANSI-TS-file-line anchors; `setup` global agent detection/idempotency/CRLF marker replacement/project create-update/default-global/dry-run/confirmation prompt/malformed-marker refusal/no-agent no-op; `report` safe Markdown draft/prefilled URL/redaction/truncation/JSON schema/`feedback` alias; `sym` cross-language exact spans/body vs `--signature-only`/direct file paths/JSON/no-match/missing path/bad args; and `git` diff unstaged/staged/stat/path-filter/non-repo/clean-repo plus blame multi-author/line ranges/JSON/invalid ranges/missing files.

- **MCP coverage.** Unit tests cover the Tokio→rayon `CpuBridge` result forwarding, background pre-warming, timer responsiveness while rayon blocks, bounded analysis scheduling with reserved lightweight capacity, read-only cancellation checkpoints and non-read-only session/delta reads, warm `IndexCache` shared per-generation `OnceLock` loads/Arc reuse/invalidation/corruption recovery/stale-entry and transient-race reloads with size/timestamp/Unix `(dev, ino)` stamps, warm-provider reuse across `sym`/`map`/`shape`/`edit`, implicit per-connection delta state, workspace path confinement and symlink/escape rejection, typed parameter validation (including LOC parameter conflicts and `report.timings`), edit/read/blame target rewriting, and the exact instructions/safe-reporting rule. Fourteen stdio JSON-RPC integration tests spawn the compiled binary and verify `initialize` instructions, tool schemas/annotations (including `map.max_per_file` and `index` LOC parameters), successful tool calls (including undo conflict and `force` recovery) and tool-level vs protocol errors, `--root` confinement, live/cached/refresh/fallback LOC behavior, warm index caching with rebuild invalidation, corrupt-index recovery, index-backed tools sharing the warm cache with public-API edit warnings, implicit delta isolation versus named shared sessions, search `explain_no_match` records, recovery metadata, and built-in grammar tools before and after indexing.
- **CI and automation.** `.github/workflows/ci.yml` runs on pushes and pull requests to `master` (ignoring site, docs, and benchmark-output-only changes), calling reusable `rust-build.yml` for 3-OS `cargo test --all-features` and release builds, and running `python -m unittest discover -s scripts/tests -v` plus `python scripts/version.py check`. `grammars.yml` builds and verifies the 23 optional native grammar packs on four targets (Linux x86_64, Linux ARM64, macOS Apple Silicon, Windows x86_64), assembles the catalog and `SHA256SUMS`, and publishes them to the `grammars-v1` prerelease on `master` registry/script changes or manual dispatch; `packaging.yml` validates Scoop, Homebrew, and Winget manifests (structure and cross-manifest version consistency) on packaging/script changes; `site.yml` typechecks and builds the Astro site with npm cached from the committed `site/package-lock.json` (`npm ci`), checks internal links, anchors, and U+FFFD replacement characters with `scripts/check_site_links.py`, uploads `site/dist`, and runs advisory non-blocking Lighthouse CI. `security.yml` runs on pushes/PRs to `master`, version tags, a weekly schedule, and manual dispatch with `cargo audit`, `cargo fmt --check`, strict Clippy, version metadata validation, and the static scan for unexpected build scripts, network APIs (HTTP/TLS confined to `src/tools/update/transport.rs`), secret patterns, unsafe sprawl (allowlisted mmap/`rkyv`, native grammar loading, and Windows updater calls), Trojan Source characters, `tokio` outside `src/mcp/`, and non-allowlisted `Command::new` sites (plus the Windows `powershell.exe` cleanup helper). `.github/workflows/release.yml` is tag-only (`v*`) plus manual dispatch: it validates version metadata and manifests, calls `rust-build.yml`, publishes to `crates.io` (Trusted Publishing via OIDC or `CARGO_REGISTRY_TOKEN`, skipped if the version exists) and the Official MCP Registry via GitHub OIDC, then calls `release-publish.yml` to create the GitHub Release with `git-cliff` notes and raw/archived binaries, render/validate/commit `packaging/scoop/ripseek.json`, `packaging/homebrew/ripseek.rb`, and `packaging/winget/*.yaml` to `master`, and sync `Formula/ripseek.rb` to `vinit-s-shinde/homebrew-tap` when `TAP_GITHUB_TOKEN` or `GH_PAT` is configured. Its `winget.yml` step validates and submits the Winget update when `WINGET_TOKEN`, a `WINGET_FORK_USER/winget-pkgs` fork, the upstream `VinitShinde.ripseek` package directory, and the published `ripseek.exe` asset are available, and otherwise skips with warnings. `.github/workflows/release-prep.yml` manually prepares a reviewable `release-prep/vX.Y.Z` PR from Conventional Commits using `RELEASE_PREP_TOKEN` (or `github.token`). `benchmark.yml` runs manually one OS at a time with an optional `baseline_ref` and auto-commits merged results; `triage.yml`, `stale.yml`, and `welcome.yml` handle GitHub App issue triage, stale issue/PR housekeeping, and first-contributor guidance (welcome skips Dependabot activity and requires a repository Actions event policy allowing `pull_request_target` only for `.github/workflows/welcome.yml`), and `.github/dependabot.yml` checks GitHub Actions, Cargo, and npm dependencies weekly. Site-only and benchmark-data-only pushes are ignored by CI/security where applicable so docs or benchmark output updates do not re-run Rust jobs unnecessarily.

---

## Building on Windows

`ripseek` targets Rust 2021 and builds on Windows, macOS, and Linux. On macOS and Linux the tree-sitter grammar crates compile small C sources, so `xcode-select --install` (macOS) or `gcc`/`clang` (Linux) must be available. On Windows, the MSVC toolchain needs a linker:

```powershell
rustc -Vv
cargo -V
cargo build --release
```

If Cargo reports `linker 'link.exe' not found`:

1. Install **Visual Studio 2022 Build Tools** with the **Desktop development with C++** workload, then reopen the terminal; or
2. Point Cargo at `rust-lld` with a Windows SDK/xwin sysroot by setting `RUSTFLAGS` (`-C linker=...\rust-lld.exe`) and `LIB` (CRT, UCRT, and UM library directories) for the session.

The second option is useful on machines where only the Rust toolchain is installed (including some CI images). It is environment setup, not project configuration — no repository files need to change.

`cargo check` and `cargo clippy` can still require linking for proc-macro build scripts in this dependency set, so verify with the same environment you use for tests.

---

## Project layout

```text
ripseek/
├── README.md
├── BENCHMARKS.md              # generated benchmark report (mixed corpus + historical legacy)
├── Cargo.toml
├── Cargo.lock
├── LICENSE
├── netlify.toml               # Netlify build config for the Astro docs site
├── .github/
│   ├── ISSUE_TEMPLATE/
│   │   └── ai-agent-bug.yml   # structured AI-agent bug report template
│   ├── dependabot.yml         # weekly grouped GitHub Actions, Cargo, and npm updates
│   └── workflows/
│       ├── release.yml        # v* tag/manual release orchestrator (version + manifest checks, builds, crates.io/MCP publish)
│       ├── release-publish.yml # GitHub Release archives/notes, manifest render/commit, Homebrew tap sync
│       ├── winget.yml         # preflighted Winget manifest validation/publish (skips safely when prerequisites are missing)
│       ├── release-prep.yml   # manual release metadata PR from Conventional Commits
│       ├── rust-build.yml     # reusable 3-OS cargo test + release build
│       ├── ci.yml             # reusable Rust build + release-script tests and metadata checks
│       ├── grammars.yml       # 4-target optional grammar pack build/verification + grammars-v1 prerelease publish
│       ├── packaging.yml      # Scoop/Homebrew/Winget manifest validation
│       ├── site.yml           # site typecheck/build, internal link check, advisory Lighthouse CI
│       ├── benchmark.yml      # manual 3-OS benchmark matrix + auto-commit merge job
│       ├── security.yml       # cargo audit, fmt, clippy, static security scan
│       ├── triage.yml         # GitHub App issue triage (labels + native Issue Type)
│       ├── stale.yml          # stale issue/PR maintenance
│       └── welcome.yml        # first-time contributor guidance
├── lighthouserc.json          # advisory Lighthouse CI assertions for the built site
├── packaging/
│   ├── scoop/ripseek.json     # Scoop manifest, auto-updated on releases
│   ├── homebrew/ripseek.rb    # Homebrew formula reference copy (synced to homebrew-tap)
│   └── winget/                # Winget manifests (auto-rendered) and preflight/publishing docs
├── scripts/
│   ├── release_tools/         # modular versioning, packaging, site-link, and release-prep helpers
│   ├── build_grammars.py      # compile pinned optional grammar packs per target
│   ├── check_grammars.py      # native ABI, extraction, integrity, and warm-MCP reload checks
│   ├── release_packaging.py   # build archives, render/validate Scoop/Homebrew/Winget manifests
│   ├── release_prep.py        # Conventional Commit -> release metadata/changelog/prep updates
│   ├── check_site_links.py    # internal link, anchor, and U+FFFD checker for site/dist
│   ├── version.py             # version sync/check/bump for Cargo.toml, server.json, tags, release notes
│   └── tests/                 # Python unit tests for release automation, site links, and the AI agent bridge
├── src/
│   ├── main.rs                # thin CLI entrypoint
│   ├── lib.rs                 # public API, orchestration, backwards-compatible re-exports
│   ├── cli.rs                 # Clap flags, subcommands, sizes, threads, language presets
│   ├── grammars.json          # 23 pinned optional grammar pack definitions
│   ├── lang.rs                # verified user-scoped optional grammar cache + lazy loading
│   ├── loc.rs                 # physical LOC reports + optional .ripseek/loc-v1.json snapshots
│   ├── search/
│   │   ├── mod.rs             # search module exports
│   │   ├── matcher.rs         # bytes regex / literal / smart-case engine
│   │   ├── walker.rs          # ignore-aware traversal, threads, symlinks
│   │   ├── searcher.rs        # mmap/byte scanning, buffers, context, caps, shaped hits
│   │   ├── output.rs          # human / agent / JSONL renderers and stats
│   │   ├── shape.rs           # --shape symbol annotations and noisy-path grouping
│   │   └── dedup.rs           # --dedup Jaccard collapse and low-signal down-ranking
│   ├── ast/
│   │   ├── mod.rs             # AST module exports
│   │   ├── syntax.rs          # tree-sitter registry, shared symbols, enclosing/exact lookup, Python import names
│   │   ├── map.rs             # parallel structural code map (symbols, per-file cap, index reuse, JSON)
│   │   └── sym.rs             # exact-name symbol lookup (indexed spans + disk fallback)
│   ├── index/
│   │   ├── mod.rs             # ripseek index command, summaries, single-record JSON
│   │   ├── schema.rs          # rkyv schema, table/CSR validation, bounded callees/callers resolution
│   │   ├── extract.rs         # per-file symbols, imports, and body call/reference extraction
│   │   ├── build.rs           # metadata-first parallel build, sidecars, stats/check
│   │   ├── store.rs           # 64-byte header, mmap load, SHA-256, stamp/meta sidecars, atomic save
│   │   ├── reuse.rs           # fresh-index validation, scope discovery, warm provider interface
│   │   ├── graph.rs           # symbol metadata, exact resolution, path/visibility/type helpers
│   │   ├── hk.rs              # local hk-relax diffusion, truncation, hub damping
│   │   ├── impact.rs          # blast radius/changed impact, linked tests, contracts, human/JSON output
│   │   ├── test_meta.rs       # package/framework detection from bounded manifests/configs
│   │   └── pack.rs            # lexical+diffusion packing, QUBO/2-opt, hard token budget
│   ├── mcp/
│   │   ├── mod.rs             # serve --mcp entrypoint, root switch, Tokio runtime + rmcp stdio
│   │   ├── server.rs          # RipseekServer, 13 tool handlers (index LOC params), grammar refresh, instructions
│   │   ├── bridge.rs          # CpuBridge: prewarmed Tokio -> rayon thread pool via oneshot
│   │   ├── cache.rs           # IndexCache: warm validated index + reuse provider per workspace
│   │   ├── params.rs          # typed Deserialize + JsonSchema tool parameters
│   │   ├── paths.rs           # Workspace canonical root confinement/normalization
│   │   └── instructions.rs    # ServerConfig instructions + safe bug-reporting rule
│   └── tools/
│       ├── mod.rs             # tools module exports
│       ├── read.rs            # batch file/range line reader with delta sessions and facts
│       ├── edit.rs            # validated atomic edits with checkpoints, hooks, rollback, facts
│       ├── hash.rs            # pure-Rust SHA-256, short hashes, unchanged stubs
│       ├── undo.rs            # automatic edit checkpoints, validation, atomic restore
│       ├── hooks.rs           # opt-in pre/post hooks and compressed diagnostics
│       ├── memory.rs          # read sessions, glob-scoped facts store and attachment
│       ├── err.rs             # filtered, grouped command error output + shared compression
│       ├── git.rs             # compact read-only git diff/blame wrappers
│       ├── setup.rs           # safe AI agent instruction-file setup
│       ├── report.rs          # redacted bug-report draft + prefilled issue URL (stdout only)
│       ├── test.rs            # package/framework-aware linked test selection + execution
│       └── update/
│           ├── mod.rs         # standalone self-update orchestration + semver comparison
│           ├── install.rs     # archive/digest/binary validation + staged replacement
│           ├── transport.rs   # HTTPS-only official GitHub fetch/redirect allowlist
│           └── install/
│               └── windows.rs # MoveFileExW backup/swap + deferred PowerShell cleanup
├── benches/
│   ├── benchmark.py           # cross-platform benchmark harness (run + merge)
│   ├── legacy-benchmarks.json # historical 100k-file results data source
│   ├── search.rs              # literal/regex, count/content, mmap/buffered
│   └── search_bench.rs        # synthetic repo walk and CLI comparison
├── tests/
│   ├── common/
│   │   ├── mod.rs             # shared TestDir and CLI test helpers
│   │   └── builtin_grammars.rs # new built-in grammar fixtures shared by tests
│   ├── search_tests.rs        # core search, filters, traversal, binary handling
│   ├── agent_tests.rs         # agent mode, context, JSON, caps, outline, shape, dedup
│   ├── map_tests.rs           # ripseek map
│   ├── qualified_edges.rs     # Rust qualified reference resolution and edge evidence
│   ├── index_tests.rs         # ripseek index build/incremental/rebuild/stats/check/JSON
│   ├── index_reuse_tests.rs   # indexed sym/map/shape parity, scope discovery, fallback, edit warnings
│   ├── builtin_grammars_tests.rs # new built-in grammar extraction, index reuse, CLI parity
│   ├── loc_tests.rs           # LOC reports, snapshots, cache fallback, latency
│   ├── impact_tests.rs        # ripseek impact/graph/deps blast radius, tests, contracts
│   ├── pack_tests.rs          # ripseek pack/budget relevance, clones, strict token caps
│   ├── read_tests.rs          # ripseek read
│   ├── edit_tests.rs          # ripseek edit
│   ├── undo_tests.rs          # ripseek undo + automatic checkpoints
│   ├── hooks_tests.rs         # .ripseek/hooks.json opt-in pre/post hooks
│   ├── memory_tests.rs        # read sessions + .ripseek/facts.json
│   ├── err_tests.rs           # ripseek err
│   ├── setup_tests.rs         # ripseek setup
│   ├── report_tests.rs        # ripseek report redaction and --timings metadata
│   ├── sym_tests.rs           # ripseek sym
│   ├── git_tests.rs           # ripseek diff / blame
│   └── mcp_tests.rs           # serve --mcp stdio JSON-RPC, errors, confinement, warm cache, LOC, grammars
└── site/                      # Astro + Starlight docs site (shared benchmark JSON + pages)
```

---

## Roadmap

- Publish macOS and Linux mixed-corpus benchmark rows once the cross-platform workflow runs in CI.
- Optional per-file memory cap for pathological single files.
- Additional encodings (UTF-16) behind an opt-in flag.
- Symlink cycle diagnostics and traversal-boundary controls.
- Release provenance and additional CLI targets: the updater verifies archive size and GitHub-supplied SHA-256 digests, but standalone signed update manifests/signatures, extra CLI targets beyond Windows x86_64, macOS Apple Silicon, and Linux x86_64, and additional architectures are not yet offered (grammar packs already cover Linux ARM64).
- Stabilize the public Rust library API before promising semver-stable library compatibility.

---

## Limitations

- **UTF-8 text only for content output.** Content searches skip NUL bytes and invalid UTF-8 without partial results. Count, `-l`, and `--files-without-match` scan raw bytes and can search non-UTF-8 text.
- **Streaming binary detection.** Scanning can stop early: `-l` returns at the first hit, `--max-count` can stop before later bytes, and `--max-results` can end a content scan before a later binary byte is seen. In those cases a file may be reported even though later bytes are binary.
- **Line-oriented.** Patterns cannot match across line boundaries, and `-c` counts matching lines rather than total occurrences.
- **Global cap.** `--max-results` is global, not per file. Agent mode applies a default of 100; use an explicit `-m` to change it. `-m 0` returns no results.
- **Per-file cap.** `--max-count 0` suppresses content/count results. `-l` and `--files-without-match` stop at the first match regardless.
- **Token budgets are estimates.** `--max-tokens` assumes roughly four characters per token and counts complete rendered records, so actual model tokenization can differ. It never splits a line or JSON object to hit the number exactly. Streaming searches signal workers to stop, while collecting modes (`--sort`, `--shape`, `--dedup`) render after collection, so the budget truncates output (including the CLI `search_no_match` record) but cannot stop the scan early.
- **Extension-based type presets.** `-t` does not inspect file contents or shebangs.
- **Symlinks are not followed by default.** Use `--follow`; cycles are handled by the walker, but traversal can leave the search root.
- **Only documented commands write files or replace executables.** Flat search, `impact`, `pack`, `map`, `read`, `err`, `sym`, `report`, `diff`, and `blame` never modify source files. `edit` validates the entire patch before atomically replacing targets and writes `.ripseek/undo/`; `undo` restores checkpointed files; `read --session`/`--delta` writes `.ripseek/sessions/`; `memory add` writes `.ripseek/facts.json`; `index` writes `.ripseek/index.bin` plus best-effort `.ripseek/index.stamp`/`.ripseek/index.meta`; `index --loc --loc-refresh` writes `.ripseek/loc-v1.json`, and `index --loc --loc-cached` also seeds it when missing during its live-scan fallback (an existing invalid snapshot is not rewritten); `setup` only updates agent instruction files; `lang install`/`add`/`update`/`remove` modify the user-scoped grammar cache; `update` replaces the running standalone executable through a staged `.ripseek-update` directory; and `test` (without `--dry-run`) runs selected framework test commands, which may compile code and write framework build artifacts. `sym`, `map`, `search --shape`, and `edit` only read an existing index and never create or update `.ripseek/index.*`; `index --stats`/`--check`/`--loc` never write (except an explicit LOC refresh or missing-snapshot cached seeding); and `impact`/`pack` only read the validated index and source files. Over MCP, the same state files are written by explicit `read` sessions (implicit `delta: true` without `session` stays in memory per connection), `memory` (`add`), `edit` (undo checkpoints), and `index` (index builds/sidecars, LOC refresh, or missing-snapshot LOC seeding); all other MCP tools are read-only, and MCP never downloads or installs grammar packs.
- **Tree-sitter coverage spans ten built-in language families.** `map`, `sym`, `index`, and `--shape` parse eleven built-in grammar variants across Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP; installed optional grammar packs extend the same AST tools to 23 more languages and formats (see `ripseek lang`). Other supported text/config files report only path/line information in `map` and are not symbol-annotated in `sym`/`--shape`. Index-backed reuse covers the same built-ins plus installed optional packs (verified by their recorded pack digest; unindexed files fall back to tree-sitter on disk). Signature extraction is structural but outline-level, and `sym` matches exact names only (up to 2 MiB per file).
- **The call-graph index is heuristic and static.** `index` skips unsupported files, binaries/NUL bytes, invalid UTF-8, and files over 2 MiB, and tries qualified Rust resolution before bounded name matching. For fallback links, same-file definitions win, names with at most 32 definitions link to every matching definition, and high-fanout generic names only link to candidate files referenced by the source file's imports; per-source targets are deduplicated, sorted, and capped at 128. Macro expansion, feature flags, glob imports, re-export chains and receiver type inference remain outside lexical resolution. Raw call names are stored separately from resolved edges. Incremental builds reuse cached stubs/imports/raw calls for unchanged SHA-256 hashes and can skip re-reading files when the recorded grammar-pack digest, `(size, nonzero mtime)`, and stored hash still match `index.meta`; sidecars are best-effort, so a same-size in-place rewrite with a manually preserved mtime can evade metadata freshness checks (delete the index or run `--rebuild` if in doubt). `--check` reports `fresh`/`stale`/`missing`/`corrupt` and exits `2` unless fresh; `--stats` and `--check` never write (`--stats` does not check freshness), default builds recover from corrupt or old-schema files with a full rebuild, and cached reuse checks optional grammar pack digests recorded in `index.meta`.
- **`impact` inherits the call graph's static heuristics.** It requires a valid `.ripseek/index.bin`, resolves exact short or qualified Rust symbol names, and reports up to three close name suggestions for indexed misses. It reports edges and linked tests from the qualified/lexical CSR graph (no dynamic dispatch or external/library calls; name-based fallback edges are marked `heuristic: true`, and `evidence` records individual reference spans). Contract detection is heuristic: visibility comes from signature keywords/path conventions (`pub`, `public`, Python leading `_`, TS/JS `export`), references are whole-identifier matches in retained signatures/imports, and type declarations are limited to indexed classes/structs/enums/traits/interfaces. `hk-relax` scores rank local influence; they are bounded/truncated approximations with hub damping, not calibrated probabilities. Use `--file` when names collide, and consider `truncated: true` or low `visited` counts when interpreting diffusion coverage.
- **`pack` is a deterministic budgeted heuristic, not a global optimizer.** A fresh index enables graph expansion, heat-kernel diffusion, and QUBO scoring; with no fresh index, it falls back to keyword scoring over Tree-sitter symbols on disk without creating `.ripseek/index.bin`. The indexed path reads source files (at most 2 MiB each) to render full spans for hot targets, callees, and type declarations, while callers are signature-only. Selection uses greedy fill plus 2-opt local swaps rather than exhaustive QUBO solving. Boilerplate/clone filtering relies on low-entropy heuristics, generated-path conventions, and identifier-token Jaccard similarity (`0.6`) within the same render mode. The token cap is enforced against the same four-characters-per-token estimate used by `--max-tokens`, so actual model tokenization may differ; the rendered human or JSON output is still guaranteed to stay within `--max-tokens` under that estimator (tiny budgets can yield empty output).
- **`--shape` and `--dedup` are heuristic and content-mode only.** They are opt-in, omit context lines, and apply to supported matched files up to 2 MiB. Path-based noisy grouping follows common test/mock/fixture/generated directory and filename conventions, not project-specific configuration. Deduplication uses identifier-token Jaccard similarity at `0.6` plus a lightweight low-entropy heuristic, so it can occasionally miss a near-duplicate or group look-alike lines; use the reported similar locations to verify. Both conflict with `-f`, `-l`, `-c`, and `--files-without-match`.
- **`test` runs linked tests through framework adapters.** Selection uses the same git-diff/index analysis as `impact --changed` and metadata derived from workspace-relative paths plus bounded nearest manifests/configs (no project code executed). Cargo integration tests under a package-relative `tests/` path map to `cargo test [--manifest-path <package>/Cargo.toml] --test <stem>` and other Cargo test symbols to `cargo test [--manifest-path <package>/Cargo.toml] <name>`; JS/TS selects Vitest/Jest/Node commands, Python uses pytest, Go runs package-scoped `go test ... -run`, Java uses Maven/Gradle/plain `java`, Ruby uses RSpec/Minitest, and PHP uses PHPUnit. Identical test names in different packages produce separate targets keyed by `(package, framework, command)`, and each plan shows package, framework, command, evidence, and heuristic status. It requires a valid `.ripseek/index.bin` and git diff, stops at the first failing command, and runs project code with your user permissions; `--dry-run` only renders the plan. The static call graph can miss dynamically invoked or external tests, manifest/config detection is best-effort, and unrecognized frameworks produce no target.
- **Optional grammar packs are third-party native code.** Packs are dynamic libraries loaded into the ripseek process; install only from the official verified catalog or a trusted local catalog with `lang add`, and review upstream provenance/revisions in `src/grammars.json`. Packs live in a user-scoped cache outside repositories (`RIPSEEK_GRAMMAR_DIR` override) and are only added or removed by explicit `lang` commands. Installed modules remain loaded for the process lifetime, so updates/removals are picked up on a new process while directory lookups refresh on each CLI/MCP request; a missing pack fails AST requests that need it with an install hint, while built-in and unrelated workflows keep working. Official pack downloads are available only for Windows x86_64, macOS Apple Silicon, Linux x86_64, and Linux ARM64.
- **Self-update is standalone-only and non-interactive.** `ripseek update` replaces the running executable beside itself, so it refuses common package-manager/system locations (Scoop, Homebrew, WinGet, Cargo, `/usr/bin`, Program Files, and similar managed paths) with a message naming the correct manager. It only has published CLI archives for Windows x86_64, macOS Apple Silicon, and Linux x86_64 (other target tuples report no standalone update). It relies on GitHub Release HTTPS metadata plus archive size and the GitHub-supplied SHA-256 digest when present (warning and continuing when absent) rather than a separately signed update manifest, never downgrades, and has no background auto-update or multi-version install. Close other ripseek processes if Windows replacement is blocked; running MCP servers pick up the new binary only after restart.
- **LOC reports are physical-line counts; cached snapshots can be stale.** `index --loc` and `-c PATTERN --loc` count files, code, blank, and total lines by extension with the ignore-aware walker; the flat `-c` form ignores the pattern and always scans live files, and both filter only `.git`/`.ripseek` directories and skip NUL-containing files. Plain `--loc` writes nothing, and ordinary `index` builds never touch the snapshot. A `.ripseek/loc-v1.json` snapshot is written by an explicit `--loc-refresh`/MCP `loc_refresh` scan or when `--loc-cached`/MCP `loc_cached` finds it missing and seeds a new snapshot from its live scan. `--loc-cached` validates only snapshot structure (`files > 0`, `code + blank == total`, no overflow) with no freshness check; cached reports reflect that snapshot even if files have since changed or been deleted, and an existing invalid snapshot warns and live-scans without being rewritten.
- **No local CLI command sends code anywhere** except explicit `update`, `lang install`, and `lang update` downloads from GitHub.
- **Bug-report redaction is best-effort.** `ripseek report` redacts common tokens, credentials, private-key blocks, secret flags/assignments/query parameters, and home-directory paths, and truncates long inputs, but no regex scrubber is perfect. Always review the draft with the human developer before submitting; the command itself only writes stdout and never opens an issue or accesses the network.
- **Git context requires the local `git` CLI.** `diff` and `blame` run `git` as a subprocess, are read-only, and return exit code `2` if git is unavailable, the current directory is not inside a repository, a blame range is invalid, or a blamed file is missing.
- **Edit matching is literal and uniqueness-enforced.** The exact search text must occur once; a whitespace-normalized fallback is attempted only when the exact search is absent. `edit` does not apply fuzzy or semantic refactors. Syntax warnings from tree-sitter and public-API caller warnings from a fresh index are advisory and do not block writes; public-API warnings only fire when a changed line range intersects an archived public symbol with callers, and remain silent when the index is missing, stale, or corrupt. Edits targeting files outside the workspace root are rejected before any write because they cannot be checkpointed safely.
- **Undo checkpoints are workspace-local and not auto-pruned.** Checkpoints live under `.ripseek/undo/` until restored; old checkpoints remain until removed manually. Restore requires the original workspace layout and unmodified snapshots, refuses symlink/directory targets, restores only files whose live content matches the expected after-edit revision, and removes the checkpoint only after a successful restore. Live-content conflicts preserve intervening edits and keep the checkpoint unless `--force` (MCP `force`) is explicitly used. Dry-run validates without deleting the checkpoint.
- **Hooks are trusted workspace configuration.** Once `.ripseek/hooks.json` exists, configured commands run with your user permissions from the workspace root; use `--no-hooks` to bypass them. Rollback restores only checkpointed target files, not unrelated side effects a hook may cause. Hook output is compressed and truncated to `max_output_chars`, so important details beyond the budget may need a manual rerun.
- **Read sessions and facts are workspace-scoped.** Sessions use full-file SHA-256 hashes and merged line-range coverage; content changes clear coverage and print the requested lines again. `--session`/`--delta` only stub when the hash matches and the requested range was already covered. Explicit sessions serialize load/observe/save per session ID and skip unchanged saves; implicit MCP `delta: true` without `session` keeps in-memory per-connection state. Facts are single-line, matched with `*`/`?`/`**` globs (patterns without `/` match basenames at any depth), and can be added, listed, or checked via `memory`; removing or rewriting facts requires editing `.ripseek/facts.json` directly, where malformed JSON fails `memory` and warns on `read`/`edit`.
- **`err` filters output heuristically.** It recognizes common compiler/runtime error anchors and strips common build/download/progress noise; unusual command output without recognized anchors falls back to cleaned filtered output. Use `--warnings` to keep warning blocks.
- **Collecting modes buffer hits before rendering.** `--sort` orders hits by path and line, while `--shape` and `--dedup` also collect before grouping/collapsing. Uncapped sorted searches can run in parallel; a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal uses a single worker to pick a consistent subset; collecting modes scan first, so `--max-tokens` truncates only rendered output.
- **Stats use stderr.** `--stats` never contaminates stdout or JSONL.
- **MCP is stdio-only and single-root.** `serve --mcp` serves one canonical `--root` per process over newline-delimited JSON-RPC `stdio` (no HTTP/SSE transport, resources, prompts, or multi-root workspaces). It exposes 13 tools and deliberately omits `err`, `setup`, `test`, `lang`, and `update` (the MCP `impact` tool is symbol-only; `impact --changed` is CLI-only). Tool outputs are captured text (plain or JSONL depending on `json`), correctable tool errors carry recovery hints and `_meta["ripseek/recovery"]` metadata (with `next_call` where applicable), `sym` indexed misses with suggestions return success hints while empty misses are tool errors, and `search.explain_no_match` returns a `search_no_match` record without requiring JSON output. Sorted archive freshness can be validated directly without per-file path maps; unsorted or changed cases fall back to full validation or a lazily built map, and explicit files outside the index fall back to disk. `index --loc-cached`/MCP `loc_cached` seeds a missing snapshot and leaves invalid existing snapshots unchanged. The index is never auto-built: `impact` requires calling the `index` tool first, while `pack` uses a fresh index when available and falls back to disk AST scoring without creating one. The `index` tool accepts `loc`, `loc_cached`, and `loc_refresh` for LOC reports/snapshots. Optional grammar lookups refresh per request, but the server never downloads or installs packs (run `ripseek lang install` or `lang add` first). `sym` remains a single-name MCP tool; `sym`, `map`, `search --shape`, and `edit` reuse a fresh index when present and silently fall back to disk otherwise. All tool paths must stay inside `--root`. Startup/transport failures exit with code `2`.
- **Mmap assumes stable files.** Truncating or rewriting a file during a memory-mapped scan has the same undefined-read caveat as other mmap-based search tools; the same applies if `.ripseek/index.bin` is replaced or truncated while mapped by another process. The MCP cache detects metadata changes between calls, but a rebuild while a mapping is actively in use relies on the same stable-file assumption.

---

**Repository:** [github.com/vinit-s-shinde/ripseek](https://github.com/vinit-s-shinde/ripseek)

## License

Licensed under the [Apache License, Version 2.0](LICENSE). See [LICENSE](LICENSE) for the full text.

Copyright © 2026 the ripseek contributors.

Unless required by applicable law or agreed to in writing, software distributed under the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
