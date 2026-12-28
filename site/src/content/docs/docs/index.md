---
title: Overview & Quick Start
description: Install ripseek with Scoop, Homebrew, GitHub Releases, install scripts, or Cargo, add it to your PATH, and use the search and coding toolkit — including the warm MCP server — on Windows, macOS, and Linux.
---

**ripseek** is a multi-core Rust CLI and coding toolkit for developers and AI coding agents: fast `search` plus `index`, `impact`, `test`, `pack`, `map`, `sym`, `read`, `edit`, `undo`, `memory`, `err`, `report`, `diff`, `blame`, `lang`, `update`, `setup`, and a warm native MCP server (`serve --mcp`). It combines parallel ignore-aware traversal, SIMD-backed literal matching, and automatic memory-mapped scanning with compact, agent-first output.

- **Startup:** 9.28 ms warm startup on the measured Windows machine (vs 418.75 ms for `pwsh` and 1,440.64 ms for Windows PowerShell 5.1).
- **Memory:** 4.84 MB peak working set at startup, 6.4–23.6 MB during search, and 5.07 MB for batch `read` on the measured Windows run.
- **Speed:** 133.07 ms full literal count search across 1,931 files / 66.7 MB — 19.2× faster than `findstr` and 441.8× faster than PowerShell `Select-String`. Batch `read` of 12 targets takes 10.23 ms vs 569.10 ms for PowerShell.
- **Zero required configuration:** works out of the box from flags and files on disk; optional workspace features (`index.bin` plus best-effort `index.stamp`/`index.meta` sidecars, `loc-v1.json`, `hooks.json`, `facts.json`, `sessions/`, `undo/`) live explicitly under `.ripseek/`. Built-in tree-sitter support covers ten language families (11 variants), and 23 pinned optional grammar packs install through `ripseek lang`.
- **Three-OS benchmark workflow:** Windows is measured locally; macOS and Linux rows are pending the manual `windows-latest` / `macos-latest` / `ubuntu-latest` GitHub Actions workflow, which auto-commits merged results.

See [Benchmarks](/benchmarks/) for the full tables, methodology, and clearly labeled historical 100k-file results.

## Install

### Package managers

**Windows (Scoop):**

```powershell
scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json
```

**macOS / Linux (Homebrew):**

```bash
brew install vinit-s-shinde/tap/ripseek
```

### Windows: prebuilt release

Download the Windows binary from the [latest GitHub Release](https://github.com/vinit-s-shinde/ripseek/releases/latest), or run the one-line installer `irm https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.ps1 | iex` (see [Installation & Platform Setup](/docs/installation/)):

1. Download `ripseek.exe` from the release assets.
2. Move it to a directory on your `PATH`, for example `C:\Users\<you>\.cargo\bin` or a custom `C:\tools\ripseek` folder.
3. If you use a custom folder, add it to your user `PATH` in PowerShell and reopen your terminal:

```powershell
# Example: add C:\tools\ripseek to your user PATH (run once)
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($userPath -notlike '*C:\tools\ripseek*') {
    [Environment]::SetEnvironmentVariable('Path', "$userPath;C:\tools\ripseek", 'User')
}
```

### macOS: prebuilt binary

Download the macOS binary from the [latest GitHub Release](https://github.com/vinit-s-shinde/ripseek/releases/latest), make it executable, and place it on your `PATH` (or use `curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh | sh`):

```bash
chmod +x ./ripseek
sudo mv ./ripseek /usr/local/bin/ripseek
ripseek --version
```

### Linux

Install with the one-line script or the prebuilt `ripseek-linux` asset from the [latest GitHub Release](https://github.com/vinit-s-shinde/ripseek/releases/latest):

```bash
curl -fsSL https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/install.sh | sh
```

Or build/install from source with Cargo (the cross-platform benchmark workflow also runs on `ubuntu-latest`):

```bash
# Debian / Ubuntu: Rust toolchain plus a C compiler for tree-sitter grammars
sudo apt-get update && sudo apt-get install -y build-essential curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Fedora / RHEL
# sudo dnf groupinstall "Development Tools" && sudo dnf install rust cargo

# Arch
# sudo pacman -S base-devel rust

# Install the ripseek binary
cargo install --git https://github.com/vinit-s-shinde/ripseek
# or from a local checkout:
cargo install --path .
ripseek --version
```

The tree-sitter grammar crates compile small C sources, so a working C compiler (`gcc` or `clang`) is required on Linux and macOS. On macOS, `xcode-select --install` provides it. On Windows, see the linker notes below.

### Install from source with Cargo

If you have a recent stable Rust toolchain (2021 edition), install directly from GitHub or from a local checkout:

```bash
# Install the latest commit from GitHub
cargo install --git https://github.com/vinit-s-shinde/ripseek

# Or build and install from a local checkout
cargo install --path .
```

**Build prerequisites by platform:**

| Platform | Requirements |
| --- | --- |
| Windows (MSVC) | Stable Rust plus a working linker. Install **Visual Studio 2022 Build Tools** with the **Desktop development with C++** workload, or point Cargo at `rust-lld` with a Windows SDK/xwin sysroot. See [Building on Windows](https://github.com/vinit-s-shinde/ripseek#building-on-windows). |
| macOS | Stable Rust and the Xcode Command Line Tools (`xcode-select --install`) for the C compiler. |
| Linux | Stable Rust and a C compiler (`gcc` or `clang`, e.g. `build-essential` on Debian/Ubuntu). |

### Verify the install

```bash
ripseek --version
ripseek --help
```

`ripseek --help` lists the search flags, and each subcommand has its own help:

```bash
ripseek index --help
ripseek impact --help
ripseek test --help
ripseek pack --help
ripseek map --help
ripseek sym --help
ripseek read --help
ripseek edit --help
ripseek undo --help
ripseek memory --help
ripseek diff --help
ripseek blame --help
ripseek err --help
ripseek report --help
ripseek lang --help
ripseek update --help
ripseek setup --help
ripseek serve --help
```

Prebuilt release archives are published for Windows x86_64, macOS Apple Silicon, and Linux x86_64. Standalone binaries can self-update explicitly with `ripseek update` (CLI-only; never automatic), and optional native grammar packs for 23 additional languages install with `ripseek lang install <name>` or offline `ripseek lang add <file> --catalog <path>`.

## Quick start

### Search code

```powershell
# Agent mode: compact path:line:text output, capped at 100 results
ripseek -a "fn main" src

# Literal search (regex metacharacters are not special)
ripseek -a -F "foo.bar(" .

# Plain human output with a timing summary
ripseek "fn\s+main" .
```

```bash
# macOS / Linux: quote regexes in single quotes so the shell leaves them alone
ripseek -a 'fn\s+main' src
ripseek -a -F 'foo.bar(' .
```

### Map, read, edit, and filter errors

```powershell
# 1. Structural outline with tree-sitter (10 built-in language families / 11 variants; 23 optional packs via `ripseek lang`)
ripseek map src --max-lines 120

# 2. Read multiple files and inclusive 1-indexed line ranges in one call
ripseek read src/main.rs:1-40 Cargo.toml

# 3. Apply validated atomic search-and-replace edits from JSON
ripseek edit --patch-file edits.json

# 4. Run a build command and show only deduplicated actionable errors
ripseek err -- cargo check --all-targets
```

On Windows, wrap `.cmd` shims explicitly when using `err`:

```powershell
ripseek err -- npm.cmd run build
```

## Real-world use cases

### 1. Search — find code fast without flooding the agent context

| Task | Command |
| --- | --- |
| Trace where a symbol is used | `ripseek -a -F "SessionStore" src` |
| Inventory files that mention an API | `ripseek -a -l -t rust "unsafe" .` |
| Count TODO/FIXME lines per file | `ripseek -a -c -F "TODO" .` |
| Regex search for a pattern | `ripseek -a "fn\s+handle_\w+" src` |
| Literal search for punctuation-heavy text | `ripseek -a -F "unwrap()" src` |
| Search only certain languages or extensions | `ripseek -a -t ts -t tsx "createContext" .` or `ripseek -a -e rs "WalkBuilder" .` |
| Find files without a symbol | `ripseek -a --files-without-match -t rust "copyright" .` |
| Inspect minified or generated bundles safely | `ripseek -a -F "API_KEY" dist` (lines over 200 chars are truncated around the match) |
| Search hidden or ignored dependency trees | `ripseek -a --hidden --no-ignore "needle" .` |
| Cap output to a token budget | `ripseek -a --max-tokens 2000 "unwrap()" src` |
| Machine-readable output for scripts | `ripseek -a --json -F "needle" src` |
| Deterministic, reproducible ordering | `ripseek -a --sort -t rust "use std" .` |
| Show surrounding context lines | `ripseek -a -F -C 2 "run()" src` |

`-a` (`--agent`) trims line whitespace, suppresses the timing footer, caps results at 100 by default, and shortens lines longer than 200 characters to a match-centered `...snippet...` window. Exit code `0` means the search completed, even when there are zero matches. Add `--explain-no-match` with `--json` or `--agent` (it conflicts with flat `--loc`) to emit one `search_no_match` record describing scope, mode, filters, and `files_scanned` after a completed zero-result scan; zero result caps (`--max-results 0`/`--max-count 0`) or token-budget exhaustion suppress it, while diagnostics failures exit `2`.

### 2. Map — understand an unfamiliar repository before reading bodies

```bash
# Structural outline of a source tree
ripseek map src --max-lines 120

# Map a single file
ripseek map src/lib.rs

# Machine-readable map with one JSON object per file
ripseek map . --json --max-filesize 2M
```

`map` walks in parallel, reuses one tree-sitter parser per worker, and hard-skips `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` below the walk root (case-insensitively, never the root itself), along with binaries, invalid UTF-8, and files over `--max-filesize` (default `2M`). In text mode, a non-empty directory root prints a sorted `Project files:` tree (directories before files, alphabetical), a blank line, and `Code structure:` before the outline; JSON, direct-file roots, and empty roots stay outline-only. Files are prioritized by symbol count, then recency. Supported code files list imports, classes, interfaces, structs, enums, traits, `impl` blocks, and function/method signatures with bodies stripped. Unsupported text/config files (`.toml`, `.json`, `.md`, `.astro`) report only their path and line count (`supported: false`); other unsupported extensions are omitted. `--max-lines` (default `300`) limits only outline lines in text (file headers, symbol lines, and `  ... (+M more)` omission markers; excluding the tree and heading) or file objects in JSON; `--max-lines 0` still shows the tree/heading in text for non-empty roots while emitting no outline lines or JSON objects. `--max-per-file N` caps symbols per file (ignored for direct single-file roots). When `--max-filesize` is at or below the 2 MiB indexed cap, `map` opportunistically reuses a fresh validated `.ripseek/index.bin` for unchanged files and silently falls back to disk parsing otherwise; it never writes `.ripseek/` state.

### 3. Read — batch line-addressed reads in one invocation

```bash
# Whole files plus a line range in one call
ripseek read src/main.rs:1-40 src/lib.rs:200-260 Cargo.toml

# Single line
ripseek read CHANGELOG.md:12

# JSONL for tool wrappers
ripseek read --json src/main.rs:8-20 src/lib.rs:1
```

Targets are separated by arguments, and ranges are 1-indexed and inclusive. Ranges stop scanning once `END` is reached. Missing or invalid targets are reported on stderr while remaining targets are still read, and the command exits with code `2` so callers know part of the request failed. Out-of-range ends are clamped with a warning; out-of-range starts print a warning and no lines. CRLF endings and lossy UTF-8 are handled.

### 4. Edit — validated, atomic batch search-and-replace

Create `edits.json`:

```json
[
  { "file": "src/main.rs", "search": "old_call()", "replace": "new_call()" },
  { "file": "src/lib.rs", "search": "Session::new()", "replace": "Session::with_config(cfg)" }
]
```

Then apply it:

```bash
ripseek edit --patch-file edits.json
```

Or pipe JSON through stdin:

```powershell
'[{"file":"src/main.rs","search":"old()","replace":"new()"}]' | ripseek edit --stdin
```

```bash
printf '%s' '[{"file":"src/main.rs","search":"old()","replace":"new()"}]' | ripseek edit --stdin
```

Every edit in the batch is validated before anything is written. `search` must match **exactly once** per file after prior edits in the batch are applied. If there is no exact match, a whitespace-normalized fallback is tried. Zero or multiple matches abort the entire batch with exit code `2` and leave every file untouched. Successful edits are written to a temporary file in the same directory, flushed and synced, then atomically renamed into place. Newly introduced tree-sitter syntax errors are printed as non-blocking warnings on stderr, and compact unified diffs are printed to stdout.

### 5. Err — condense build, test, and compiler output

```powershell
# Rust
ripseek err -- cargo check --all-targets
ripseek err -- cargo test --no-run

# Java
ripseek err -- mvn test
ripseek err -- gradle build

# Node (Windows needs the .cmd shim)
ripseek err -- npm.cmd run build
ripseek err --warnings -- npm.cmd test
```

```bash
# macOS / Linux
ripseek err -- cargo check --all-targets
ripseek err -- npm run build
ripseek err --warnings -- npm test
```

`err` combines stdout and stderr, strips ANSI escape sequences, removes progress bars and download/build noise, removes repetitive warning blocks unless `--warnings` is passed, recognizes actionable anchors (`error[E...]`, `ERROR`, `TS####`, `Exception`, and `file:line:col`), groups each with two lines of context, deduplicates output, and prints to stdout. The wrapped command's exit code is preserved (on Unix, signals map to `128 + signal`). Spawn failures exit with code `2`.

### 6. Beyond the basics — index, impact, test, pack, sym, undo, LOC, update, lang, and MCP

- Build the local zero-copy CSR index and query blast radius, changed-impact linked tests, or token-budgeted context: `ripseek index .`, `ripseek index . --check`, `ripseek impact <SYMBOL>`, `ripseek impact --changed --staged --json`, `ripseek test --dry-run`, `ripseek pack --query "<text>" --max-tokens 3000`. `index` writes schema-v4 `.ripseek/index.bin` with lexical owners, qualified names, reference spans, per-edge evidence, and sorted symbol-name/file-name/stem postings plus best-effort `index.stamp`/`index.meta` sidecars, reuses unchanged files by metadata and content hash, reports `files_reused`/`rebuilt` and a `diagnostics` object, and leaves the archive and sidecars untouched when every candidate matches the unchanged fast path. `--stats`/`--check` JSON include `health` (and `--check` adds `source_validation`). `impact` nodes include `qualified`/`evidence`, and `--timings` emits stderr reuse diagnostics. `pack` uses a fresh validated index when available and otherwise falls back to bounded disk scoring without creating one.
- Count repository lines and optionally cache a snapshot: `ripseek index . --loc`, `ripseek index . --loc --loc-refresh` (always scans live and atomically writes/replaces `.ripseek/loc-v1.json`), `ripseek index . --loc --loc-cached` (accepts only a structurally valid snapshot with no freshness check, warns and live-scans when missing/invalid, seeds only a missing snapshot), or `ripseek -c PATTERN . --loc`.
- Diagnose empty searches and recover from errors: add `--explain-no-match` with `--json`/`--agent` for a `search_no_match` record; MCP recoverable tool errors and near-name `sym` hits carry `_meta["ripseek/recovery"]` (`category`, `parameter`, `suggestions`, optional `next_call` such as building/rebuilding `index`).
- Extract exact symbol definitions directly: `ripseek sym <NAME> src [--signature-only]`.
- Group/collapse noisy search matches: `ripseek -a --shape --dedup "needle" src tests`.
- Roll back or gate edits: `ripseek undo --list`, `ripseek undo --dry-run`, or configure `.ripseek/hooks.json`.
- Record scoped repo rules and compact git context: `ripseek memory add "<glob>" "<fact>"`, `ripseek diff --staged`, `ripseek blame src/lib.rs:1-40`.
- Check for or install a verified standalone update: `ripseek update --check` / `ripseek update`.
- Manage optional verified grammar packs: `ripseek lang list --available`, `ripseek lang install cpp`, `ripseek lang add <file> --catalog <path>`.
- Run the persistent warm MCP `stdio` server for AI clients: `ripseek serve --mcp --root .`.

## Platform shell notes

| Task | Windows PowerShell | macOS / Linux shell |
| --- | --- | --- |
| Regex pattern | `ripseek -a "fn\s+main" src` | `ripseek -a 'fn\s+main' src` |
| Literal with regex chars | `ripseek -a -F "foo.bar(" .` | `ripseek -a -F 'foo.bar(' .` |
| Literal subcommand word | `ripseek -a -- "map" .` | `ripseek -a -- map .` |
| Search root | `.`, `src`, or multiple files/dirs | `.`, `src`, or multiple files/dirs |
| Err with npm | `ripseek err -- npm.cmd run build` | `ripseek err -- npm run build` |
| Read Windows path + range | `ripseek read "C:\work\app\main.rs:2-4"` | n/a |
| Multiple statements / pipeline | `;` or separate lines | `&&` or `;` |

Notes:

- `ripseek` accepts **multiple `PATHS...`** in search mode (files and directories can be mixed); use a common parent or pass several roots to one call.
- Use `--` before a literal subcommand word (`map`, `read`, `edit`, `err`, `serve`, etc.) so Clap searches for it instead of running the subcommand.
- On Windows, `.cmd` batch shims (`npm`, `npx`, `yarn`, etc.) are not directly spawnable without their extension in some shells; pass `npm.cmd` to `ripseek err`.
- Quote paths containing spaces. On Windows, drive-letter paths with `read` ranges work as `"C:\work\app\main.rs:2-4"` because the suffix parser only treats a trailing `:digits` / `:START-END` as a range.
- Python in docs/CI: use `python` on Windows and `python3` on macOS/Linux.

## What's in the toolkit

| Command | Purpose |
| --- | --- |
| `ripseek [OPTIONS] [PATTERN] [PATH]` | Multi-core content, file-name, count, and list search. `-a` is the agent-first mode. |
| `ripseek map [PATH]` | Parallel tree-sitter structure map with imports, symbols, signatures, and a text-mode project tree. |
| `ripseek read <TARGETS>...` | Batch file and line-range reader with `--json`, `--session`, and `--delta`. |
| `ripseek edit (--stdin \| --patch-file <PATH>)` | Uniqueness-checked, atomic batch edits with checkpoints, hooks, diffs, and syntax warnings. |
| `ripseek undo` | List, preview, or restore automatic edit checkpoints. |
| `ripseek err [--warnings] -- <COMMAND>...` | Wraps build/test commands and condenses errors with context. |
| `ripseek index` / `impact` / `test` / `pack` | Incremental schema-v4 call-graph index with qualified edges and evidence (including diagnostics, `--timings`, and `--loc` reports/snapshots), blast-radius and changed-impact analysis, linked-test selection and execution, and bounded token-budgeted context packing. |
| `ripseek sym` / `diff` / `blame` / `report` | Exact symbol extraction, compact git context, and redacted bug-report drafts. |
| `ripseek lang` / `update` | Optional verified grammar-pack management (23 packs) and explicit standalone self-update (`--check`/`--force`). |
| `ripseek memory` / `setup` | Scoped repository facts and safe AI-agent instruction setup. |
| `ripseek serve --mcp [--root PATH]` | Warm native MCP `stdio` server exposing 13 typed, workspace-confined tools with bounded scheduling, read-only cancellation, a shared per-generation validated index cache, isolated implicit delta reads, and structured recovery metadata. |

## Next steps

- Set up your platform in [Installation & Platform Setup](/docs/installation/).
- Learn the internals in [How It Works](/docs/how-it-works/) and the rationale in [Design Decisions](/docs/design-decisions/).
- Copy task-oriented commands from [Recipes & Workflows](/docs/recipes/); see [Troubleshooting & FAQ](/docs/troubleshooting/) when something does not behave as expected.
- Look up every flag in the [CLI Reference](/docs/cli-reference/), language coverage in [Supported Languages & Symbol Maps](/docs/languages/), and machine-readable output in [JSON Output & Tooling Schemas](/docs/json-schemas/).
- Drop the ready-to-copy snippet from [AI Agent Integration](/docs/ai-agents/) into your agent's instructions file.
- See how `ripseek` complements editors, IDEs, and `ripgrep` in [Comparison & When to Use ripseek](/docs/comparison/).
- Compare the numbers on [Benchmarks](/benchmarks/) and check measured versus pending platforms in [Project Status & Roadmap](/docs/status/).
