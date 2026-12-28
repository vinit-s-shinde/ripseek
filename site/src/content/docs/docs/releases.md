---
title: Releases & Changelog
description: ripseek v1.5.0, v1.4.0, v1.3.0, v1.2.2, v1.2.1, v1.2.0, v1.1.1, v1.1.0, v1.0.1, v1.0.0, and v0.1.0 release notes, how tagged releases are built and published, and how to upgrade safely.
---

`ripseek` uses semantic-style version numbers. Release metadata is maintained in `site/src/data/releases.ts`, which drives the [releases overview](/releases/) and per-release pages. This page summarizes those releases and explains how a version is shipped.

## Latest release: v1.5.0 (`master` branch)

The current `master` branch is released as **v1.5.0** across GitHub Releases, `crates.io`, the Homebrew tap, and the Official MCP Registry (`io.github.vinit-s-shinde/ripseek`). Optional native grammar packs are published separately on the [`grammars-v1` release](https://github.com/vinit-s-shinde/ripseek/releases/tag/grammars-v1):

| Version | Date | Theme | Release page |
| --- | --- | --- | --- |
| **v1.5.0** | 2026-12-28 | Qualified edges & evidence, index health diagnostics, opt-in timings & MCP scheduling | [/releases/v1-5-0/](/releases/v1-5-0/) |
| v1.4.0 | 2026-12-25 | Actionable recovery hints, empty-search records, project trees, schema v2 reuse & speedups | [/releases/v1-4-0/](/releases/v1-4-0/) |
| v1.3.0 | 2026-12-24 | Native grammar packs, 10 built-in languages, secure self-update & LOC reports | [/releases/v1-3-0/](/releases/v1-3-0/) |
| v1.2.2 | 2026-12-23 | Scoop & Homebrew release automation, 3-platform builds & faster reads | [/releases/v1-2-2/](/releases/v1-2-2/) |
| v1.2.1 | 2026-12-22 | Faster unindexed `sym` & automated releases | [/releases/v1-2-1/](/releases/v1-2-1/) |
| **v1.2.0** | 2026-12-22 | Fast indexed map, changed-impact tests, batch `sym` & zero-index `pack` | [/releases/v1-2-0/](/releases/v1-2-0/) |
| **v1.1.1** | 2026-12-21 | Index reuse, MCP prewarm, balanced maps & `setup --mcp` | [/releases/v1-1-1/](/releases/v1-1-1/) |
| **v1.1.0** | 2026-12-20 | Warm MCP server, call-graph index & safe edits | [/releases/v1-1-0/](/releases/v1-1-0/) |
| **v1.0.1** | 2026-12-17 | AI agent auto-setup & zero-build installers | [/releases/v1-0-1/](/releases/v1-0-1/) |
| v1.0.0 | 2026-12-16 | 5-in-1 AI coding toolkit | [/releases/v1-0-0/](/releases/v1-0-0/) |
| v0.1.0 | 2026-12-14 | Multi-core search & benchmarks | [/releases/v0-1-0/](/releases/v0-1-0/) |

## v1.5.0 — Qualified Edges & Evidence, Index Health Diagnostics, Opt-In Timings & MCP Scheduling

Released 2026-12-28. A graph-evidence, diagnostics, and concurrency release:

- **Schema v4 qualified edges and evidence:** `.ripseek/index.bin` schema version `4` adds lexical owners, qualified symbol names, reference spans, and sorted symbol-name/file-name/stem postings. Qualified Rust references resolve through lexical scopes and attach per-edge evidence (`source`, `target`, `path`, `spelling`, `kind`, `resolution`, `heuristic`, `line`, `end_line`, `start_byte`, `end_byte`). `impact` and `impact --changed` nodes include `qualified` and `evidence`; `pack` snippets optionally include both and print a representative edge line.
- **Index build diagnostics and health:** build JSON includes `diagnostics` with `generation`, `stamp_status`, `metadata_status`, `skipped_files`, `cache_reuse` (`metadata`/`hash`), `fallback_reason`, and optional `stages` timings (`discover_ms`, `load_existing_ms`, `read_extract_ms`, `graph_ms`, `save_index_ms`, `save_sidecars_ms`, `total_ms`). `index --stats` and `--check` JSON include `health` (`generation`, `stamp_status`, `metadata_status`, `archive_validation`, `archive_load_ms`, `metadata_load_ms`), and `--check` adds `source_validation` (`metadata_matches`, `contents_checked`, `skipped_candidates`, `walk_ms`, `validation_ms`) when a usable archive was loaded (otherwise `null`).
- **Opt-in `--timings`:** `sym`, `map`, `edit`, search `--shape`, `index` builds, and `report` accept `--timings`. Tool commands emit one stderr JSONL record (`type: "timings"`, `tool`, `index_used`, `generation`, `stamp_status`, `metadata_status`, `fallback_reason`, `stages { open_ms, work_ms, total_ms }`, `counters { indexed_files, indexed_symbols, disk_files, disk_parses, fallbacks }`). `report --timings` accepts inline JSON (including `{"timings":{"stages":...,"counters":...}}`), `key=value` pairs, or `@FILE`, validates allowlisted names and finite non-negative numbers under a 64 KiB cap, and renders `timings` in JSON and a `## Timing metadata` section in Markdown.
- **MCP scheduling, cancellation, and shared cache validation:** analysis calls share Rayon capacity sized to the pool with lightweight `read`/`memory`/`report` work reserved from an analysis semaphore; read-only requests propagate cancellation checkpoints (while `read` with `session` or `delta: true` is treated as non-read-only). The `IndexCache` stamp now includes size, modified/created timestamps, and Unix `(dev, ino)`; one validated mapping is shared per generation via `OnceLock`, and reloads retry transient I/O/missing races up to 4 attempts.
- **Read concurrency and implicit MCP sessions:** explicit read sessions serialize the full load/observe/save transaction per session ID, skip saves when unchanged, and reuse a per-invocation canonical-path file cache (mapped/buffered bytes, line index, revision hash). Implicit MCP `delta: true` reads keep an in-memory `SessionState` per connection instead of writing shared session files, and hash read content for unchanged stubs.
- **Performance and maintenance:** separate index header/payload writes, shared hit paths, traversal ancestor reuse, compact qualified metadata, batched changed-impact diff/symbol lookups, and read buffer reuse reduce indexing/analysis overhead. Gemini PR review and weekly scout workflows were removed; release-prep and benchmark automation remain.

## v1.4.0 — Actionable Recovery Hints, Empty-Search Records, Project Trees & Faster Indexing, Sorting, and Packing

Released 2026-12-25. A diagnostics, mapping, index-reuse, and performance release:

- **Actionable CLI and MCP failures:** CLI validation and runtime failures now print deterministic `Hint:` guidance (Clap parse errors on stderr, invalid regexes suggesting corrected syntax or `--fixed-strings`, missing paths, argument/schema issues, unknown or ambiguous symbols, and missing/stale/corrupt indexes with rebuild guidance). MCP tool errors carry `_meta["ripseek/recovery"]` with `category`, `parameter`, `suggestions`, and optional `next_call` (for example `{"name":"index","arguments":{}}`); unknown tools return JSON-RPC invalid params with recovery data, and missing/invalid schema fields report structured recoveries when determinable.
- **Opt-in empty-search diagnostics:** CLI `--explain-no-match` (requires `--json` or `--agent`, conflicts with `--loc`) emits one `search_no_match` record for a completed zero-result search, including `scope`, `mode`, `pattern_mode`, `case_insensitive`, active `filters`, and `files_scanned`; `--json` prints the JSON record and `--agent` prefixes it with `search_no_match` and a tab. Matches, zero caps (`max_results`, `max_count`, `max_tokens`), and traversal/read failures do not emit that zero-result record (read failures surface a `search_execution` failure). MCP `search.explain_no_match` needs no JSON output and returns normal content plus the JSON record in a second text block and `structuredContent`.
- **Project trees in text `map`:** For directory roots with entries, text-mode `map` prints `Project files:` followed by a sorted ASCII tree (`├──`, `└──`, `│   `), a blank line, and `Code structure:` before the outline. JSON stays outline-only. `--max-lines` limits only outline entries, so `--max-lines 0` still shows the tree and header in text mode while outputting no JSON records. Built-in and installed-pack languages are outlined, `.toml`/`.json`/`.md`/`.astro` fall back to unsupported text/config reporting, other unsupported extensions are skipped, and hard-skip directories include `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor`.
- **Schema v2 index reuse and validation:** `.ripseek/index.bin` schema version `2` adds sorted `symbol_ids_by_name` postings for exact-name `sym` lookups and streamlines graph, impact, and symbol lookups. Incremental builds validate candidate metadata, files, and meta one-to-one and reuse unchanged archives and sidecars without rewriting them. The MCP warm cache validates sorted archived file tables directly for freshness without rebuilding per-file path maps, falls back to a lazily built map only for unsorted archives, and still detects additions, modifications, and deletions.
- **Cached LOC snapshot semantics:** `--loc-cached` accepts `.ripseek/loc-v1.json` only when it deserializes and every group satisfies `files > 0`, `code + blank == total`, and no overflowing totals, with no freshness check. A missing snapshot scans live and seeds a new snapshot for the next cached call; an existing invalid snapshot emits a warning and live-scans without being rewritten. `--loc-refresh` always scans live and writes/replaces it, while plain `--loc` and ordinary index builds never touch the snapshot.
- **Parallel uncapped sorting and bounded CLI streaming:** `--sort`, `--shape`, and `--dedup` collect hits before rendering. Uncapped sorted searches can run across workers (`-j`), while a finite result cap (including `-a`'s default 100), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal force one sorted worker for consistent subset selection. Streaming CLI searches send bounded per-file hit batches through an `mpsc::sync_channel` of capacity `workers.clamp(1, 8)` and render on the main thread inside `thread::scope` while workers run; there is no dedicated output thread. Streaming modes signal workers to stop when `--max-tokens` is exhausted, while collecting modes complete the scan and truncate only rendered output.
- **Pack sharing and bounded fallback:** `pack` retains one current source file in its cache, groups roles by path for source reuse, borrows import tokens instead of cloning them, and bounds zero-index fallback scanning to the top diffusion seeds plus a bounded candidate heap, replaying only when truncation could change the maximum lexical score so deterministic ranking is preserved.

## v1.3.0 — Native Grammar Packs, 10 Built-In Languages, Secure Self-Update & LOC Reports

Released 2026-12-24. A language-coverage, self-update, and reporting release:

- **Optional native grammar packs:** `ripseek lang` manages 23 pinned tree-sitter grammar packs (`cpp`, `csharp`, `kotlin`, `swift`, `fish`, `html`, `css`, `json`, `yaml`, `toml`, `markdown`, `sql`, `xml`, `scala`, `groovy`, `clojure`, `dart`, `lua`, `zig`, `astro`, `vue`, `scss`, `graphql`). `lang list` reports built-ins and packs offline; `lang install` and `lang update` fetch the official catalog over HTTPS and verify catalog identity, target, size, SHA-256, ABI, minimum `ripseek` version, and a sample parse before loading. `lang add <file> [--catalog <path>]` supports offline installation from a trusted local catalog. Packs are stored in a user-scoped cache (`RIPSEEK_GRAMMAR_DIR` override), loaded lazily by AST tools, and refreshed on each MCP request. `.github/workflows/grammars.yml` builds and smoke-tests the 23 packs for Linux x86_64, Linux ARM64, macOS Apple Silicon, and Windows x86_64, and publishes `grammars-v1` separately from CLI releases.
- **Ten built-in language families:** Go, C, Bash, Ruby, and PHP join Rust, Java, Python, TypeScript/TSX, and JavaScript/JSX, bringing the built-in tree-sitter registry to eleven grammar variants across ten language families for `map`, `sym`, `--shape`, `index`/`impact`/`test`/`pack`, and `edit` syntax checks. Normal search, read, diff, blame, report, `test --dry-run`, `lang list`/`info`/`remove`, and offline `lang add` work without network access or installed packs.
- **Secure standalone self-update:** `ripseek update [--check | --force]` checks the latest stable GitHub Release over HTTPS and installs the matching platform archive for standalone binaries. `--check` reports versions without downloading, `--force` permits a same-version reinstall, and the updater never downgrades. It verifies archive size and GitHub's SHA-256 digest when provided, extracts only the expected executable, validates its platform and architecture, and stages beside the running binary for an atomic Unix rename or a Windows backup/recovery helper. `update` is CLI-only.
- **LOC reports and snapshots:** `ripseek index --loc` and `ripseek -c PATTERN --loc` report files, code, blank, and total physical lines by case-insensitive extension. `--loc-refresh` saves `.ripseek/loc-v1.json`; `--loc-cached` reads that snapshot and falls back to a live scan with a diagnostic; ordinary index builds do not refresh it. The MCP `index` tool adds `loc`, `loc_cached`, and `loc_refresh` parameters without adding another tool.
- **Mobile and benchmark site fixes:** Improved mobile download and release navigation, benchmark platform tabs, and installer presentation, and documented MCP setup in the README.

## v1.2.2 — Automated Scoop & Homebrew Releases, 3-Platform Builds & Faster Reads

Released 2026-12-23. A packaging, release-automation, and performance update:

- **Automated Scoop & Homebrew publishing:** Tagged releases now package `ripseek-windows-x86_64.zip`, `ripseek-aarch64-apple-darwin.tar.gz`, and `ripseek-x86_64-unknown-linux-gnu.tar.gz` alongside the raw binaries, render `packaging/scoop/ripseek.json` and `packaging/homebrew/ripseek.rb` from archive checksums, commit the manifests back to `master` with `[skip ci]`, and push `Formula/ripseek.rb` to `vinit-s-shinde/homebrew-tap` using `TAP_GITHUB_TOKEN` (or `GH_PAT`).
- **Install with Scoop and Homebrew:** Documented `scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json` on Windows and `brew install vinit-s-shinde/tap/ripseek` for macOS Apple Silicon and Linux x86_64. The Homebrew formula supports only those two targets.
- **Three supported build targets:** Release workflows build Windows x86_64, macOS Apple Silicon (`aarch64-apple-darwin`), and Linux x86_64 only. The Intel macOS build, Homebrew formula block, and `cargo-binstall` override were removed.
- **Faster session-free reads:** `ripseek read` skips content hashing when no read session is active, avoiding hash overhead for ordinary reads while preserving delta-session behavior.
- **Leaner, faster CI and binaries:** Release builds set `panic = "abort"` to reduce binary size, CI uses `Swatinem/rust-cache`, and crates.io publishing uses `--no-verify` after the build and test jobs pass.

## v1.2.1 — Faster Unindexed `sym` & Automated Releases

Released 2026-12-22. A performance and release-automation update:

- **Faster unindexed `sym`:** Directory lookup for unindexed `sym` calls now runs in parallel, improving fallback and multi-path symbol scans.
- **Single version source of truth:** `Cargo.toml` `[package].version` now drives the website at build time (`__APP_VERSION__` via `site/src/data/version.ts`), and `scripts/version.py` (`show`, `sync`, `check`, `bump`) keeps `server.json` and release metadata in sync.
- **Automated releases:** Tagged `v*` pushes now validate version metadata, build all three platforms, publish to crates.io (Trusted Publishing or `CARGO_REGISTRY_TOKEN`, with duplicate-safe skips), update the Official MCP Registry, and create the GitHub Release only after publishing succeeds.
- **Lean crates.io package:** Added a `[package] include` whitelist so the published crate excludes local index state, manifests, and site assets.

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
- **Measured mixed-corpus benchmarks:** the Windows 11 (8 logical cores) run on `mixed-heavy-v1` (1,931 files / 66.7 MB) is published in [BENCHMARKS.md](https://github.com/vinit-s-shinde/ripseek/blob/master/BENCHMARKS.md) and on the [benchmarks page](/benchmarks/). macOS and Linux rows are generated by the cross-platform workflow and remain explicitly pending until that workflow runs.

## v0.1.0 — Multi-Core Search & Benchmarks

Released 2026-12-14. The initial modular Rust CLI introduced the search engine and agent-oriented output:

- **Parallel, ignore-aware traversal:** `.gitignore`, `.ignore`, global git excludes, and parent ignore files are respected by default during a parallel walk across logical CPUs.
- **Byte-oriented matching:** SIMD-backed `memchr` literal matching, `regex::bytes` regexes, smart-case by default, automatic `memmap2` scanning above 64 KiB, reusable worker buffers, and bounded result queues.
- **Agent mode (`-a`):** compact `path:line:trimmed_text` output, no timing footer, a default cap of 100 results, and match-centered truncation for lines over 200 characters.
- **Budgets and filters:** `--max-tokens`, `--max-results` (`-m`), `--max-count`, `--outline`, `--stats`, language presets (`-t`), extension filters (`-e`), globs (`-g`), `--hidden`, `--no-ignore`, `--follow`, and `--sort`.
- **JSONL output:** one standalone JSON object per line for content, context, file, and count records.
- **Historical 100,000-file benchmarks:** measured on Windows/macOS with a different corpus. Those numbers — for example 3,028 ms vs 45,237 ms for `findstr` (14.9× faster) in full count mode, and 11.82 ms for agent-mode search — are kept only as clearly labeled historical data in `BENCHMARKS.md`. They are **not** comparable with the current `mixed-heavy-v1` tables.

## Downloading and upgrading

Prebuilt binaries are attached to tagged releases by `.github/workflows/release.yml`, which delegates artifact publishing and manifest updates to reusable `release-publish.yml` and Winget submission to `winget.yml`:

| Platform | Release asset / install path |
| --- | --- |
| Windows | `scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json`, `install.ps1`, `ripseek.exe`, `ripseek-windows-x86_64.zip`, or `cargo binstall ripseek` |
| macOS | `brew install vinit-s-shinde/tap/ripseek`, `install.sh`, `ripseek-macos`, `ripseek-aarch64-apple-darwin.tar.gz`, or `cargo binstall ripseek` |
| Linux | `brew install vinit-s-shinde/tap/ripseek`, `install.sh`, `ripseek-linux`, `ripseek-x86_64-unknown-linux-gnu.tar.gz`, or `cargo binstall ripseek` |

```bash
# Upgrade a Cargo install to the latest source
cargo install --git https://github.com/vinit-s-shinde/ripseek --force
ripseek --version
```

Standalone binaries installed from GitHub Releases or the install scripts can update themselves:

```bash
ripseek update --check   # compare installed and latest stable versions
ripseek update           # download, verify, and replace the running executable
ripseek update --force   # also allow a same-version reinstall
```

`ripseek update` never downgrades, verifies archive size and the GitHub-supplied SHA-256 digest, and stages the replacement beside the running binary for atomic replacement or Windows recovery. Package-manager installs (Scoop, WinGet, Homebrew, Cargo) should upgrade through their package manager instead. See the [`update` command page](/docs/commands/update/) for details.

Optional native grammar packs (23 pinned parsers) are published on the separate [`grammars-v1` release](https://github.com/vinit-s-shinde/ripseek/releases/tag/grammars-v1) and installed independently of the CLI binary:

```bash
ripseek lang list --available
ripseek lang install cpp
ripseek lang add <file> --catalog <path>   # offline trusted-catalog install
```

`lang install`, `lang update`, and `update` are the only commands that use the network; all other commands and the 10 built-in language families work offline by default. See [Supported Languages & Symbol Maps](/docs/languages/#optional-grammar-packs) for pack names, verification rules, and offline installation.

## Release process (maintainers)

1. **Pick the version.** At 1.x, additive CLI/docs features are minor releases and fixes are patch releases; changing existing CLI flags, JSONL fields, or exit-code semantics is a breaking change and requires a major version.
2. **Bump the version.** Run `python scripts/version.py bump X.Y.Z` (or edit `version` in `Cargo.toml` and run `python scripts/version.py sync`). `Cargo.toml` `[package].version` is the single source of truth: the script updates `Cargo.toml` and `server.json`, and the website reads the version from `Cargo.toml` at build time (`__APP_VERSION__` via `site/src/data/version.ts`), so current-version links, metadata, and download URLs update automatically.
3. **Prepare editorial release metadata.** Use `.github/workflows/release-prep.yml` (manual dispatch with `version`, plus optional `date`, `title`, `description`, and `since_ref` inputs) or run `python scripts/release_prep.py --version X.Y.Z`. It groups Conventional Commits since the previous reachable `v*` tag into sections and idempotently updates `Cargo.toml`, `server.json`, `site/src/data/releases.ts` (title, description, highlights, and `- **Label**: text` content used by `/releases/` and `/releases/<slug>/`), the latest-release heading/table in `site/src/content/docs/docs/releases.md`, the latest-release line in `site/src/content/docs/docs/status.md`, and `CHANGELOG.md`. The workflow validates with `scripts/version.py check --release --tag` and `scripts/release_packaging.py validate` and opens or updates a branch/PR `release-prep/vX.Y.Z` using `RELEASE_PREP_TOKEN` (or `github.token` fallback). Always review the generated title, description, highlights, and release content before merging; update user-facing docs/README if behavior changed.
4. **Refresh performance data if needed.** Manually dispatch `.github/workflows/benchmark.yml` with an optional `baseline_ref` (defaults to the latest reachable `v*` tag; the baseline build is skipped when that ref points at `HEAD` or no tag exists). It runs the mixed benchmark sequentially on all three operating systems with Cargo caching, builds a fanout baseline from `baseline_ref`, and auto-commits `BENCHMARKS.md` + `site/src/data/benchmarks.json`, or re-run locally with `python benches/benchmark.py run` (optionally `--fanout-baseline-binary <path>`) and regenerate with `benchmark.py merge`. Never hand-edit generated benchmark files and never remove the historical label from legacy numbers.
5. **Verify everything.** Run `python scripts/version.py check --release --tag vX.Y.Z`, `python scripts/release_packaging.py validate --version X.Y.Z`, and `python -m unittest discover -s scripts/tests -v`, plus the checklist in [Contributing & Development](/docs/contributing/): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `cargo bench --no-run`, and `npm run build` in `site/` followed by `python scripts/check_site_links.py --dist site/dist` from the repository root. Confirm the security scan expectations are met.
6. **Commit and tag.** Merge the release-prep PR (or commit the version bump and notes directly on `master`), then create and push an annotated tag such as `v1.5.0`. The tag must match `Cargo.toml` (for example `v1.5.0`).
7. **Let CI publish.** Pushing a `v*` tag triggers `.github/workflows/release.yml` (tag-only, plus manual dispatch): `validate-version` runs `python3 scripts/version.py check --release --tag "$GITHUB_REF_NAME"` and `python3 scripts/release_packaging.py validate` first, then calls reusable `rust-build.yml` to run `cargo test --all-features` and release builds on Windows (`x86_64-pc-windows-msvc`), macOS Apple Silicon, and Linux without creating a release. On tags, after builds pass, `publish-crates` publishes `ripseek` to `crates.io` (skipping cleanly if that version already exists; Trusted Publishing or `CARGO_REGISTRY_TOKEN`) and `publish-mcp` updates the Official MCP Registry listing via GitHub OIDC; only then does `publish-release` call reusable `release-publish.yml` to download artifacts, package the legacy raw binaries plus `ripseek-windows-x86_64.zip` and the macOS/Linux `.tar.gz` archives with `scripts/release_packaging.py pack`, generate Conventional Commit notes with `git-cliff`, and create the GitHub Release. It renders and validates updated Scoop, Homebrew, and Winget manifests from archive checksums/URLs, commits `packaging/scoop/ripseek.json`, `packaging/homebrew/ripseek.rb`, and `packaging/winget/*.yaml` to `master` with `[skip ci]`, and, when `TAP_GITHUB_TOKEN` or `GH_PAT` is configured, syncs `Formula/ripseek.rb` to `vinit-s-shinde/homebrew-tap` (otherwise it emits a warning). Finally `publish-winget` calls reusable `winget.yml`, which preflights the Winget prerequisites, validates the manifests, and submits an update with `vedantmgoyal2009/winget-releaser@v2` only when everything is available. `security.yml` also runs on version tags and validates the same metadata. The benchmark workflow is manual-only (`workflow_dispatch`) and is not triggered by tags; when dispatched, its merge job auto-commits the updated `BENCHMARKS.md` and `site/src/data/benchmarks.json`. Optional grammar packs are built and published by a separate workflow: `.github/workflows/grammars.yml` runs on `master` changes to the grammar registry/scripts or by manual dispatch, builds and smoke-tests the 23 packs for Linux x86_64, Linux ARM64, macOS Apple Silicon, and Windows x86_64, assembles `ripseek-lang-catalog.json` and `SHA256SUMS` from the per-target catalogs, and uploads them to the prerelease `grammars-v1` tag without touching CLI release assets.
8. **One-time authentication and publishing setup.** Configure crates.io Trusted Publishing for crate `ripseek` with GitHub owner `vinit-s-shinde`, repository `ripseek`, workflow `release.yml`, and an empty environment name (the workflow requests an OIDC token via `rust-lang/crates-io-auth-action@v1`). Alternatively, add a `CARGO_REGISTRY_TOKEN` repository secret; if both are configured, the token takes precedence. MCP Registry publishing uses GitHub OIDC and the existing `io.github.vinit-s-shinde/ripseek` namespace with the visible `mcp-name` marker in `README.md`, so it needs no extra secret. To enable automatic Homebrew tap syncs, add a repository secret named `TAP_GITHUB_TOKEN` (or `GH_PAT`) containing a GitHub token with `contents: write` access to `vinit-s-shinde/homebrew-tap`; without it, releases still update `packaging/homebrew/ripseek.rb` and skip the tap push with a warning. To enable Winget updates, add a repository secret `WINGET_TOKEN` with permission to push to a `winget-pkgs` fork and open/update pull requests upstream, and optionally set the repository variable `WINGET_FORK_USER` to the fork owner (defaults to the repository owner). `VinitShinde.ripseek` must already exist in `microsoft/winget-pkgs` (the initial package PR #509517 was still open as of v1.2.2); until the token, fork, upstream package directory, and published `ripseek.exe` release asset are all present, `winget.yml` skips with clear warnings and a step summary instead of failing the release.
9. **Post-release check.** Verify the release assets, `crates.io/crates/ripseek`, the MCP Registry listing, updated Scoop/Homebrew/Winget manifests (and the Homebrew tap / Winget PR when configured), `/releases/` listing, release detail page, docs links, and that [Project Status & Roadmap](/docs/status/) still reflects measured versus pending platforms.

For the full historical report, see [BENCHMARKS.md](https://github.com/vinit-s-shinde/ripseek/blob/master/BENCHMARKS.md); for current results and methodology, see [Benchmarks](/benchmarks/).
