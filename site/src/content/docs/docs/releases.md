---
title: Releases & Changelog
description: ripseek v1.2.0, v1.1.1, v1.1.0, v1.0.1, v1.0.0, and v0.1.0 release notes, how tagged releases are built and published, and how to upgrade safely.
---

`ripseek` uses semantic-style version numbers. Release metadata is maintained in `site/src/data/releases.ts`, which drives the [releases overview](/releases/) and per-release pages. This page summarizes those releases and explains how a version is shipped.

## Latest release: v1.2.0 (`master` branch)

The current `master` branch is released as **v1.2.0** across GitHub Releases, `crates.io`, and the Official MCP Registry (`io.github.vinit-s-shinde/ripseek`):

| Version | Date | Theme | Release page |
| --- | --- | --- | --- |
| **v1.2.0** | 2026-12-22 | Fast indexed map, changed-impact tests, batch `sym` & zero-index `pack` | [/releases/v1-2-0/](/releases/v1-2-0/) |
| **v1.1.1** | 2026-12-21 | Index reuse, MCP prewarm, balanced maps & `setup --mcp` | [/releases/v1-1-1/](/releases/v1-1-1/) |
| **v1.1.0** | 2026-12-20 | Warm MCP server, call-graph index & safe edits | [/releases/v1-1-0/](/releases/v1-1-0/) |
| **v1.0.1** | 2026-12-17 | AI agent auto-setup & zero-build installers | [/releases/v1-0-1/](/releases/v1-0-1/) |
| v1.0.0 | 2026-12-16 | 5-in-1 AI coding toolkit | [/releases/v1-0-0/](/releases/v1-0-0/) |
| v0.1.0 | 2026-12-14 | Multi-core search & benchmarks | [/releases/v0-1-0/](/releases/v0-1-0/) |

## v1.2.0 — Fast Indexed Map, Changed-Impact Tests, Batch `sym` & Zero-Index `pack`

Released 2026-12-22. Focuses on indexed `map` speed, change-aware test selection, symbol lookup ergonomics, and search/context compatibility:

- **Fast indexed map:** Indexed `map` now uses a single parallel walk with a per-file symbol cache backed by `index.meta`, avoiding full tree-sitter reparsing for fresh indexed files while preserving byte-identical output.
- **Changed-impact analysis & `ripseek test` (#25):** `impact --changed` (with optional `--staged`) analyzes symbols touched by the current git diff, and `ripseek test` selects or runs linked Rust test targets with `--dry-run` and `--json` support.
- **Batch `sym` lookup & suggestions (#24):** `sym` accepts multiple names in one traversal, supports `--path`, emits JSONL symbol records, and returns up to three close name suggestions on indexed misses; path-like trailing arguments are treated as `PATH`.
- **Grep-style search flags (#24):** `-n`/`--line-number` is accepted as a no-op, while `-A`/`--after-context` and `-B`/`--before-context` select context independently of `-C`/`--context`.
- **Zero-index `pack` fallback (#26):** `pack` now works without `.ripseek/index.bin` by scoring Tree-sitter symbols and file-path keywords from disk, while using the graph-aware ranking path when a fresh index exists.
- **Report guidance & benchmarks:** `report` surfaces safe issue guidance for agents, and the benchmark suite now covers index reuse, indexed tools, impact, pack, delta reads, edits, and MCP across per-OS website benchmark tabs.

## v1.1.1 — Index Reuse, MCP Prewarm, Balanced Maps & `setup --mcp`

Released 2026-12-21. Delivers PR #22 performance, UX, and safety upgrades plus the Official MCP Registry listing:

- **Automatic index reuse (#16):** `sym`, `map`, `search --shape`, and `edit` automatically reuse a fresh `.ripseek/index.bin` (including the shared MCP warm cache) and silently fall back to disk parsing when missing, stale, or corrupt. `edit` emits a non-blocking warning when modifying a public API symbol with callers.
- **Faster, leaner indexing (#20):** Caps cross-file edge fanout for high-fanout generic names (`MAX_CROSS_FILE_FANOUT = 32`, keeping same-file and imported-file edges linked), parallelizes builds with `rayon` and per-worker parsers, writes best-effort `index.stamp` and `index.meta` sidecars for metadata-first freshness checks, expands hard-skip directories, and prints TTY-only progress.
- **MCP cold-start fix (#18):** Pre-warms the `rayon` CPU bridge in the background on startup and routes tiny MCP calls (`memory`, `report`, single-file `sym`, warm `impact`) inline.
- **Balanced `map` outlines (#21):** Added `--max-per-file <N>` (alias `--max-symbols-per-file`, default `0` = unlimited; exposed over MCP as `map.max_per_file`). Text mode adds `... (+M more)` when truncated, JSON adds `symbols_total`/`symbols_omitted`, and single-file maps stay unlimited.
- **Opt-in MCP setup (#17):** Added `ripseek setup --mcp` to safely register `serve --mcp` in `.mcp.json`, existing `opencode.json`, and existing global Claude Code / OpenCode configs while preserving unrelated keys and skipping malformed JSON.
- **Official MCP Registry:** Added `server.json` and the visible `mcp-name: io.github.vinit-s-shinde/ripseek` ownership marker in `README.md`, published as `io.github.vinit-s-shinde/ripseek@1.1.1`.

## v1.1.0 — Warm MCP Server, Call-Graph Index & Safe Edits

Released 2026-12-20. This release upgrades ripseek from a search CLI into a warm, index-backed AI coding toolkit with a native MCP server:

- **Warm Native MCP Server (`ripseek serve --mcp`):** 13 typed tools (`search`, `read`, `map`, `sym`, `edit`, `impact`, `pack`, `index`, `diff`, `blame`, `memory`, `report`, `undo`) over newline-delimited JSON-RPC `stdio` via `rmcp`. `err` and `setup` remain CLI-only. Every tool path is workspace-confined, tool-level failures return correctable MCP errors, and the `.ripseek/index.bin` index loads lazily on first `impact`/`pack` call and stays warm in memory.
- **Call-Graph Index, Blast Radius & Context Packing (`index`, `impact`, `pack`):** Incremental SHA-256 `rkyv` + `memmap2` CSR index at `.ripseek/index.bin`, Heat Kernel (`hk-relax`) caller/callee/test/contract blast-radius analysis (`--depth`/`--time`/`--epsilon`/`--file`), and QUBO/greedy/2-opt token-budgeted context packing (`pack --query --max-tokens`).
- **Delta Read Sessions & Scoped Memory Facts:** `ripseek read --session/--delta` emits unchanged stubs for repeated reads; `ripseek memory add/list/check` records scoped repository facts under `.ripseek/facts.json`.
- **Safe Edits: Automatic Checkpoints & Undo:** `ripseek edit` saves an undo checkpoint under `.ripseek/undo/` before writing, `ripseek undo` restores checkpoints, and `.ripseek/hooks.json` pre/post gates run with optional `--rollback-on-hook-fail`.
- **Git Context & Reporting:** `ripseek diff` and `ripseek blame` provide compact git views; `ripseek report` prepares offline redacted bug drafts (never auto-posted).
- **Search & Symbol Improvements:** Multi-path `[PATHS]...` search, `ripseek sym <NAME>` exact symbol lookup, search `--shape` symbol framing, and search `--dedup` noise collapsing.
- **AI Agent Auto-Setup:** `ripseek setup` installs instructions into `~/.claude/CLAUDE.md`, `~/.config/opencode/AGENTS.md`, `~/.gemini/GEMINI.md`, and `~/.codex/AGENTS.md` (or `./AGENTS.md` with `--project`), wrapping them in `<!-- ripseek:start -->` / `<!-- ripseek:end -->` markers for idempotent updates. The one-line installers now run `setup --global --yes` automatically after installing the binary.

## v1.0.1 — AI Agent Auto-Setup & Zero-Build Installers

Released 2026-12-17. Makes `ripseek` trivial to install without a compiler and adds automatic AI-agent configuration:

- **AI Agent Auto-Setup (`ripseek setup`):** safely detects installed AI coding agent directories (`~/.claude`, `~/.config/opencode`, `~/.gemini`, `~/.codex`) or updates `./AGENTS.md` with `--project`. Wraps instructions in `<!-- ripseek:start -->` / `<!-- ripseek:end -->` markers for idempotent updates, writes atomically via temp-file + rename, and supports `--dry-run` and `--yes`.
- **One-line binary installers:** `install.ps1` (Windows PowerShell) and `install.sh` (macOS/Linux) download the prebuilt binary directly from GitHub Releases and configure `PATH` with zero compiler or Visual Studio dependencies.
- **`cargo-binstall` & Linux releases:** `[package.metadata.binstall]` in `Cargo.toml` lets Rust users install prebuilt binaries via `cargo binstall ripseek`, and `.github/workflows/release.yml` now builds `ripseek-linux` alongside `ripseek.exe` and `ripseek-macos`.

## v1.0.0 — 5-in-1 AI Coding Toolkit

Released 2026-12-16. This is the first release with all five commands: `search`, `map`, `read`, `edit`, and `err`.

- **AST Structure Map (`ripseek map`):** parses Rust, Java, Python, TypeScript/TSX, and JavaScript/JSX with tree-sitter in parallel. It strips function bodies and keeps imports, classes, interfaces, structs, enums, traits, `impl` blocks, and function/method signatures. Text/config files (`.toml`, `.json`, `.md`, `.astro`) are reported with their line count and `supported: false`.
- **Batch Line Reader (`ripseek read`):** reads multiple files and 1-indexed inclusive line ranges in one invocation using memory-mapped reads with a buffered fallback, `memchr` line scanning, range early exits, and optional `--json` JSONL output. On the measured Windows mixed-corpus run, a 12-target read took 10.23 ms vs 569.10 ms for PowerShell `Get-Content` (55.6× slower).
- **Atomic Batch Edit (`ripseek edit`):** validates a JSON array of literal search/replace edits across all files before writing anything, enforces unique matches (with a whitespace-normalized fallback only when no exact match exists), stages changed files to same-directory temp files with flush/sync/permissions, atomically renames them into place, prints a compact unified diff, and reports newly introduced tree-sitter syntax errors as stderr warnings.
- **Error Condenser (`ripseek err`):** wraps `cargo`, `mvn`, `gradle`, `npm`, and other commands, merges stdout/stderr, strips ANSI escapes and build/download noise, drops repetitive warning blocks unless `--warnings` is passed, deduplicates actionable error anchors with two lines of context, and preserves the wrapped command's exit code.
- **Hybrid release profile:** builds the `ripseek` binary at `opt-level = 3` with fat LTO, one codegen unit, and stripping, while compiling tree-sitter grammar crates at `opt-level = "z"` to keep the binary compact.
- **Measured mixed-corpus benchmarks:** the Windows 11 (8 logical cores) run on `mixed-heavy-v1` (1,931 files / 66.7 MB) is published in [BENCHMARKS.md](https://github.com/vinit-s-shinde/ripseek/blob/main/BENCHMARKS.md) and on the [benchmarks page](/benchmarks/). macOS and Linux rows are generated by the cross-platform workflow and remain explicitly pending until that workflow runs.

## v0.1.0 — Multi-Core Search & Benchmarks

Released 2026-12-14. The initial modular Rust CLI introduced the search engine and agent-oriented output:

- **Parallel, ignore-aware traversal:** `.gitignore`, `.ignore`, global git excludes, and parent ignore files are respected by default during a parallel walk across logical CPUs.
- **Byte-oriented matching:** SIMD-backed `memchr` literal matching, `regex::bytes` regexes, smart-case by default, automatic `memmap2` scanning above 64 KiB, reusable worker buffers, and bounded result queues.
- **Agent mode (`-a`):** compact `path:line:trimmed_text` output, no timing footer, a default cap of 100 results, and match-centered truncation for lines over 200 characters.
- **Budgets and filters:** `--max-tokens`, `--max-results` (`-m`), `--max-count`, `--outline`, `--stats`, language presets (`-t`), extension filters (`-e`), globs (`-g`), `--hidden`, `--no-ignore`, `--follow`, and `--sort`.
- **JSONL output:** one standalone JSON object per line for content, context, file, and count records.
- **Historical 100,000-file benchmarks:** measured on Windows/macOS with a different corpus. Those numbers — for example 3,028 ms vs 45,237 ms for `findstr` (14.9× faster) in full count mode, and 11.82 ms for agent-mode search — are kept only as clearly labeled historical data in `BENCHMARKS.md`. They are **not** comparable with the current `mixed-heavy-v1` tables.

## Downloading and upgrading

Prebuilt binaries are attached to tagged releases by `.github/workflows/release.yml`:

| Platform | Release asset / install path |
| --- | --- |
| Windows | `install.ps1`, `ripseek.exe` attached to the GitHub Release, or `cargo binstall ripseek` |
| macOS | `install.sh`, `ripseek-macos` attached to the GitHub Release (rename to `ripseek`), or `cargo binstall ripseek` |
| Linux | `install.sh`, `ripseek-linux` attached to the GitHub Release (rename to `ripseek`), or `cargo binstall ripseek` |

```bash
# Upgrade a Cargo install to the latest source
cargo install --git https://github.com/vinit-s-shinde/ripseek --force
ripseek --version
```

For downloaded binaries, replace the old executable on `PATH` and verify with `ripseek --version`. Platform-specific prerequisites and PATH setup are covered in [Installation & Platform Setup](/docs/installation/).

## Release process (maintainers)

1. **Pick the version.** At 1.x, additive CLI/docs features are minor releases and fixes are patch releases; changing existing CLI flags, JSONL fields, or exit-code semantics is a breaking change and requires a major version.
2. **Update the version and notes.** Set `version` in `Cargo.toml`, refresh `site/src/data/releases.ts` (title, description, highlights, and content used by `/releases/` and `/releases/<slug>/`), and update user-facing docs/README if behavior changed.
3. **Refresh performance data if needed.** Manually dispatch `.github/workflows/benchmark.yml` to run the mixed benchmark on all three operating systems and auto-commit `BENCHMARKS.md` + `site/src/data/benchmarks.json`, or re-run locally with `python benches/benchmark.py run` and regenerate with `benchmark.py merge`. Never hand-edit generated benchmark files and never remove the historical label from legacy numbers.
4. **Verify everything.** Run the checklist in [Contributing & Development](/docs/contributing/): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `cargo bench --no-run`, and `npm run build` in `site/`. Confirm the security scan expectations are met.
5. **Commit and tag.** Commit the version bump and notes, then create and push an annotated tag such as `v1.0.1`.
6. **Let CI publish.** Pushing a `v*` tag triggers `.github/workflows/release.yml`, which runs the test suite and release builds on `windows-latest`, `macos-latest`, and `ubuntu-latest`, attaches `ripseek.exe`, `ripseek-macos`, and `ripseek-linux` to the GitHub Release, and generates release notes. `security.yml` also runs on version tags. The benchmark workflow is manual-only (`workflow_dispatch`) and is not triggered by tags; when dispatched, its merge job auto-commits the updated `BENCHMARKS.md` and `site/src/data/benchmarks.json`.
7. **Post-release check.** Verify the release assets, `/releases/` listing, release detail page, docs links, and that [Project Status & Roadmap](/docs/status/) still reflects measured versus pending platforms.

For the full historical report, see [BENCHMARKS.md](https://github.com/vinit-s-shinde/ripseek/blob/main/BENCHMARKS.md); for current results and methodology, see [Benchmarks](/benchmarks/).
