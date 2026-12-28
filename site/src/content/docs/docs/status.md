---
title: Project Status & Roadmap
description: Current ripseek v1.5.0 status — verified features including qualified edges and evidence, index health diagnostics, opt-in timings, bounded MCP scheduling and cancellation, serialized read sessions, actionable recovery hints, schema v4 index reuse, optional grammar packs, 10 built-in languages, secure self-update, LOC reports, warm MCP server, test and security posture, measured Windows benchmarks, pending macOS/Linux CI rows, known limitations, and roadmap.
---

**Latest published release:** v1.5.0 (2026-12-28) — Schema v4 qualified edges and per-edge evidence in `impact`/`pack`, index build diagnostics and `--stats`/`--check` health/`source_validation` reporting, opt-in `--timings` across tools and `report`, bounded MCP scheduling with reserved lightweight capacity, read-only cancellation checkpoints, shared size/timestamp/dev+inode index-cache validation with retries, serialized read sessions with implicit per-connection MCP delta state, and indexing/read performance improvements.

**Status page updated:** 2026-12-28.

`ripseek` is usable today on Windows, macOS, and Linux from a release binary or Cargo build. The core search engine, the full subcommand set (including `index`, `impact`, `test`, `pack`, `map`, `read`, `edit`, `undo`, `memory`, `err`, `sym`, `report`, `diff`, `blame`, `setup`, `lang`, `update`, and `serve --mcp`), the test suite, the security checks, and the documentation site are in place. The main open verification item is cross-platform benchmark measurement: Windows has a full mixed-corpus run, while macOS and Linux rows stay explicitly pending until the benchmark workflow runs.

## Status at a glance

| Area | Status | Details |
| --- | --- | --- |
| Core search | Stable | Parallel ignore-aware traversal, byte regex/literal engines, smart-case, all output modes, filters, caps, JSONL, stats, `--outline`/`--shape`/`--dedup`, opt-in `--explain-no-match` records, parallel uncapped sorting, and bounded per-file streaming |
| `ripseek map` / `sym` | Stable | Tree-sitter outlines for ten built-in language families / eleven variants (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, PHP) plus 23 optional native grammar packs; sorted project file tree and `Code structure:` header in text mode; text/config reporting; exact symbol extraction with close-name suggestions/recovery; `--json`/`--signature-only` |
| `ripseek lang` | Stable | 23 pinned optional grammar packs with `list`/`install`/`add`/`update`/`remove`/`info`; HTTPS catalog + size/SHA-256/ABI/minimum-version/sample-parse verification, offline trusted-catalog `add`, user-scoped cache, lazy loading, per-request MCP refresh |
| `ripseek read` | Stable | Batch files/ranges, mmap + lazy line scanning, warnings/errors, JSONL, `--session`/`--delta` hash stubs with per-session serialized transactions, unchanged-save skipping, and per-invocation buffer/line-index/revision-hash cache reuse |
| `ripseek edit` / `undo` | Stable | JSON batch input, unique-match validation, whitespace fallback, atomic temp-file writes, diff, syntax warnings, checkpoints, opt-in hooks, and checkpoint restore |
| `ripseek index` / `impact` / `pack` | Stable | Schema v4 validated incremental `rkyv`/`mmap` index with lexical owners, qualified names, reference spans, per-edge evidence, sorted symbol-name/file-name/stem postings, unchanged archive/sidecar reuse, build diagnostics, `--stats`/`--check` health and `source_validation`, direct sorted MCP freshness checks, `--timings`, changed-impact (`--changed`/`--staged`), blast-radius and contract analysis, `hk-relax` diffusion, token-budgeted context packing with qualified/evidence metadata and bounded zero-index fallback, and LOC reports (`--loc`, `-c --loc`, `--loc-cached`, `--loc-refresh`, `.ripseek/loc-v1.json`) |
| `ripseek test` | Stable | Selects and runs test targets linked from the impact graph with `--dry-run`, `--staged`, and `--json`; CLI runs the underlying test command |
| `ripseek update` | Stable | CLI-only standalone self-update from GitHub Releases with `--check`/`--force`, archive size and SHA-256 verification when supplied, target/executable validation, staged replacement/recovery, and no downgrades |
| `ripseek err` / `report` / `diff` / `blame` | Stable | Command wrapper with condensed errors, redacted bug-report drafts, and compact read-only git diff/blame |
| `ripseek memory` / `setup` / hooks | Stable | Scoped repository facts, managed AI-agent instruction setup, and opt-in `.ripseek/hooks.json` pre/post edit hooks |
| `ripseek serve --mcp` | Stable | Warm `stdio` MCP server (published on Official MCP Registry as `io.github.vinit-s-shinde/ripseek`) with 13 typed tools, pre-warmed CPU bridge bounded to pool capacity with reserved lightweight slots (`read`/`memory`/`report`), read-only cancellation checkpoints, confined paths, shared per-generation lazy index cache stamped by size/timestamps/Unix `dev`/`ino`, isolated per-connection implicit delta read state, recovery metadata and hints, `search.explain_no_match`, `index` LOC params, and per-request grammar refresh |
| Tests | Passing | 248 unit tests + 188 integration tests (including `loc_tests`, `builtin_grammars_tests`, `setup_tests`, `qualified_edges`, `index_reuse_tests`, `report_tests`, and MCP `stdio` tests) plus release-script `unittest` suites (`python -m unittest discover -s scripts/tests`); `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-features` clean |
| Benchmarks | Partial coverage | Mixed-corpus Windows run published; macOS and Linux pending the manual 3-OS GitHub Actions workflow (sequential, Cargo cache, optional `baseline_ref` fanout baseline) |
| Documentation | Built & verified | Astro + Starlight docs site typechecked and built with internal link/anchor/U+FFFD checks (`scripts/check_site_links.py`), guides, reference, benchmarks, v1.5.0 release pages, and AI metadata; advisory Lighthouse CI |
| Security checks | Configured in CI | `ci.yml`/`rust-build.yml` 3-OS tests, `grammars.yml` 4-target grammar pack build/smoke tests, release-script tests, and version metadata validation; `packaging.yml` manifest validation; `site.yml` build/link checks; `security.yml` runs on pushes/PRs to `master`, version tags, weekly schedule, and manual dispatch with `cargo audit`, version validation, `cargo fmt --check`, strict Clippy, and static scan (HTTP/TLS restricted to `src/tools/update/transport.rs` shared by the updater and explicit grammar-pack downloads, `Command::new` allowlist, `unsafe` allowlist for mmap/`rkyv`/grammar loading/Windows helper, `tokio` restricted to `src/mcp/`, Trojan Source, secrets) |
| Release assets | Windows + macOS + Linux | Tagged CLI releases attach `ripseek.exe`, `ripseek-macos`, `ripseek-linux`, and platform archives for Scoop/Homebrew (`ripseek-windows-x86_64.zip`, `ripseek-aarch64-apple-darwin.tar.gz`, `ripseek-x86_64-unknown-linux-gnu.tar.gz`) plus install scripts and `cargo binstall` metadata; `release-publish.yml` commits updated Scoop/Homebrew/Winget manifests and syncs the Homebrew tap when configured, while `winget.yml` submits Winget updates only when the upstream package and credentials are ready; the separate `grammars-v1` prerelease publishes 23 grammar packs for Linux x86_64, Linux ARM64, macOS Apple Silicon, and Windows x86_64 with `ripseek-lang-catalog.json` and `SHA256SUMS` |
| Configuration / network | Local-first, offline by default | Zero required config, no telemetry or background daemons; only explicit `update`, `lang install`, and `lang update` use HTTPS. Optional repo-local `.ripseek/` state (`index.bin`, `index.stamp`/`index.meta`, `loc-v1.json`, `hooks.json`, `facts.json`, `sessions/`, `undo/`), a user-scoped grammar cache (`RIPSEEK_GRAMMAR_DIR` override), and the lazy in-memory index cache inside `serve --mcp` |

## Benchmark coverage

The canonical benchmark corpus is `mixed-heavy-v1`:

- 1,931 files / 66.7 MB total
- 601 source files totaling 1,374,113 lines
- 204 config files
- 1,101 ignored dependency files
- 4 × 5 MB generated/minified files
- 20 binary blobs
- Maximum directory depth 25

**Measured: Windows 11 (8 logical cores).** Highlights from the published run:

| Measurement | ripseek | OS baseline |
| --- | ---: | ---: |
| Warm startup (`--version`, 10-run median) | 9.28 ms · 4.84 MB | `pwsh` 418.75 ms (45.1× slower); Windows PowerShell 5.1 1,440.64 ms (155.2× slower) |
| Full literal count (`-c -F`) | 133.07 ms · 23.62 MB | `findstr` 2,553.41 ms (19.2× slower); `pwsh` `Select-String` 58,789.44 ms (441.8× slower) |
| Extension-filtered literal count (`-c -e rs -F`) | 46.07 ms | — |
| Complex regex count (`-c`) | 170.20 ms | `pwsh` regex 1,532.93 ms (9.0× slower) |
| Agent search (`-a -F`, capped at 100) | 32.43 ms | Early exit; not directly comparable to a full count |
| Count without ignore rules (`-c -F --no-ignore`) | 140.99 ms | Same file set as the OS baselines |
| Structure map (`map --max-lines 300`) | 2,020.94 ms | `findstr` definition regex 1,809.02 ms (1.1× faster approximation, no AST); `pwsh` definition regex 18,908.79 ms (9.4× slower); `pwsh` traversal-only walk 1,511.06 ms |
| Batch read (12 targets) | 10.23 ms | `pwsh` `Get-Content` 569.10 ms (55.6× slower); JSONL read 12.34 ms |

**Pending: macOS and Linux.** `.github/workflows/benchmark.yml` is manual-only (`workflow_dispatch`, optional `baseline_ref` defaulting to the latest reachable `v*` tag). It runs the same harness one OS at a time (`max-parallel: 1`) on fresh `windows-latest`, `macos-latest`, and `ubuntu-latest` runners with `Swatinem/rust-cache`, builds a fanout baseline from `baseline_ref` unless that ref points at `HEAD`, and its merge job renders and auto-commits `BENCHMARKS.md` and `site/src/data/benchmarks.json`, so pending rows become measured after a workflow run. Until then, their environments remain explicitly pending in `site/src/data/benchmarks.json` and no macOS/Linux numbers are claimed.

**Historical data is labeled.** The legacy 100,000-file Windows/macOS results live in `benches/legacy-benchmarks.json` and the historical section of `BENCHMARKS.md`. They used a different corpus and are not comparable with `mixed-heavy-v1`.

See [Benchmarks](/benchmarks/) for the full tables and methodology, and [BENCHMARKS.md](https://github.com/vinit-s-shinde/ripseek/blob/master/BENCHMARKS.md) for the generated report.

## Implemented features

- **Search:** regex and fixed-string matching, smart-case, `-e` extension and repeatable `-t` language presets, globs, hidden/ignore/symlink overrides, `--follow`, `--max-filesize`, `--max-count`, `--max-results`, `--sort`, `--outline`, `--shape`, `--dedup`, `--agent`, `--max-tokens`, `--json`, `--stats`, context lines, file-name search, files-with-matches, files-without-match, per-file counts, and opt-in `--explain-no-match` zero-result records.
- **Map & symbols:** parallel tree-sitter symbol extraction for ten built-in language families / eleven grammar variants (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, PHP) plus installed optional grammar packs, bodies stripped, import/class/interface/struct/enum/trait/impl/function/method kinds, text/config reporting (`supported: false`), hard-skipped dependency/build directories, size cap, prioritization, `--max-lines`, and JSONL; text-mode directory maps add a sorted `Project files:` tree and `Code structure:` header. `ripseek sym` extracts exact symbol definitions (or `--signature-only`) with ambiguity handling and close-name suggestions on misses.
- **Optional native grammar packs:** `ripseek lang list [--installed|--available]`, `install <LANG>`, `add <FILE> [--catalog <PATH>]`, `update [<LANG>|--all]`, `remove <LANG>`, and `info <LANG>` manage 23 pinned tree-sitter parsers (`cpp`, `csharp`, `kotlin`, `swift`, `fish`, `html`, `css`, `json`, `yaml`, `toml`, `markdown`, `sql`, `xml`, `scala`, `groovy`, `clojure`, `dart`, `lua`, `zig`, `astro`, `vue`, `scss`, `graphql`). Install/update fetch the official `grammars-v1` catalog over HTTPS and verify catalog identity, target, size, SHA-256, ABI, minimum `ripseek` version, and a sample parse; `add` loads a trusted local pack and catalog offline. Packs live in a user-scoped cache, load lazily for AST tools, and refresh on each MCP request.
- **Read:** batch targets and 1-indexed inclusive ranges, single-line reads, Windows drive-path handling, memory-mapped reads with buffered fallback, lazy line scanning, clamped-range warnings, partial-output error semantics, JSONL, and per-invocation buffer/line-index/revision-hash reuse; optional `--session`/`--delta` state emits `unchanged @hash` stubs for repeated reads, serializes full session transactions per ID, skips unchanged saves, and keeps implicit MCP delta history in memory per connection.
- **Edit, undo, and hooks:** JSON array input via `--stdin` or `--patch-file`, canonical path grouping, exact-match uniqueness, whitespace fallback, aggregated conflict reporting, all-or-nothing validation, tree-sitter syntax warnings, same-directory temp-file staging with flush/sync/permissions, rename commit, unified diff with bounded LCS fallback, automatic undo checkpoints, `undo` list/preview/restore, and opt-in pre/post hooks from `.ripseek/hooks.json` with rollback support.
- **Index, impact, pack, and LOC:** schema v4 incremental `rkyv`/`mmap` binary index with magic/version/SHA-256 header, lexical owners, qualified names, reference spans, per-edge evidence, sorted symbol-name/file-name/stem postings, safe `bytecheck` + semantic validation, atomic writes, unchanged-archive/sidecar reuse, build diagnostics (`generation`, `stamp_status`, `metadata_status`, `skipped_files`, `cache_reuse`, `fallback_reason`, optional `stages`), `--stats`, and `--check` with `health` and `source_validation`; `impact` blast-radius, test, and contract analysis over CSR edges with qualified names, evidence, bounded `hk-relax` diffusion, and `--changed [--staged]` diff analysis; `pack` token-budgeted context selection with strict token caps, JSONL, qualified/evidence metadata for representative edges, shared source reuse, bounded zero-index fallback, and deterministic ranking; opt-in `--timings` on index builds and `sym`/`map`/`edit`/search `--shape`; `index --loc` and `-c PATTERN --loc` report files, code, blank, and total lines by extension, with `--loc-refresh` saving `.ripseek/loc-v1.json`, `--loc-cached` reading it, missing snapshots seeding after a cached live scan, and invalid existing snapshots warning and scanning live without being rewritten.
- **Linked test selection:** `ripseek test [--dry-run] [--staged] [--json]` resolves tests linked to changed symbols from the impact graph, prints the selected test targets/commands, and runs them with passthrough exit code.
- **Self-update:** `ripseek update [--check] [--force]` is CLI-only, compares the installed version with the latest stable GitHub Release over HTTPS, downloads the target archive, verifies size and GitHub's SHA-256 digest when supplied, validates platform/architecture and extracted executable, stages replacement beside the running binary (atomic rename on Unix, backup/recovery helper on Windows), never downgrades, and supports same-version reinstall only with `--force`.
- **Err, report, diff, blame, memory, setup:** explicit command wrapper after `--` with byte-level ANSI stripping, noise/warning filtering, deduplicated error anchors, and exit-code passthrough; redacted read-only bug-report drafts (`report`) with optional validated `--timings` metadata (inline JSON, `key=value`, or `@FILE`) rendered in JSON and Markdown; read-only `git diff`/`git blame` wrappers; scoped repository facts (`memory`); safe marker-wrapped AI-agent instruction setup (`setup`).
- **Native MCP server:** `ripseek serve --mcp [--root PATH]` exposes 13 typed tools over newline-delimited JSON-RPC `stdio` using `rmcp`, bridges `tokio` transport to a dedicated `rayon` CPU pool via oneshot channels with bounded analysis concurrency and reserved lightweight capacity for `read`/`memory`/`report`, propagates cancellation checkpoints through read-only requests, confines every tool path to the canonical workspace root, separates tool-level errors from protocol errors, attaches structured recovery metadata and hints to tool errors, returns `search_no_match` from `search.explain_no_match`, captures diagnostics/warnings out of process stdout/stderr, lazily caches one validated index mapping per workspace per generation with size/timestamp/dev+inode stamps and bounded retries, keeps implicit delta read state in memory per connection, adds `loc`/`loc_cached`/`loc_refresh` to the `index` tool, and refreshes optional grammar lookups per request.
- **Documentation & tooling:** shared benchmark JSON with typed site wrapper, generated `BENCHMARKS.md`, release data/pages, documentation site, cross-platform benchmark harness (`run`/`merge`), Criterion benches, modular release-automation and validation scripts with unit tests, and GitHub Actions workflows for CI, packaging, site validation, releases, grammar packs, benchmarks, security, and issue/PR housekeeping.

## Roadmap

The items below come from the project roadmap. They are directions, not guaranteed delivery dates.

| Item | Status | Notes |
| --- | --- | --- |
| Publish macOS and Linux mixed-corpus rows | Ready for CI | Sequential workflow matrix with Cargo caching, optional `baseline_ref` fanout baseline, merge job, and auto-commit are in place; results must come from real runs |
| Release provenance and additional CLI architectures | Planned | CLI releases publish Windows x86_64, macOS Apple Silicon, and Linux x86_64 archives only; the updater checks archive size and GitHub-supplied SHA-256 digests, but standalone signed update manifests/signatures, extra CLI targets (such as Linux ARM64 and Intel macOS), and additional architectures are not yet offered. Grammar packs already cover Linux ARM64 as well as the three CLI targets |
| Optional per-file memory cap | Exploring | Protects against pathological single files after the global size filter |
| Additional encodings (UTF-16) behind opt-in flag | Exploring | Default remains UTF-8/byte-oriented for speed and safety |
| Symlink cycle diagnostics and traversal-boundary controls | Exploring | `--follow` exists; current behavior relies on walker loop detection |
| Stable public library API | In progress | `ripseek` is published on crates.io, but the public `execute`/`run` and module surface still needs stabilization before promising a semver-stable library API |

## Known limitations

- **UTF-8 text for content output:** content searches skip files with NUL bytes or invalid UTF-8; count/list modes scan raw bytes and binary detection can stop early when a scan exits at the first hit.
- **Line-oriented matching:** patterns cannot span lines, and `-c` counts matching lines, not per-line occurrences.
- **Extension-based presets and grammar selection:** `-t` filters by extension only, and built-in or optional grammar lookup is driven by pinned extension mappings rather than content or shebang sniffing.
- **Map is an outline, not a semantic index:** it covers eleven built-in tree-sitter grammar variants across ten language families plus installed optional grammar packs, strips function bodies, does not follow symlinks, and reports other recognized text/config files only with a line count.
- **Native grammar packs are third-party native code:** optional packs are locally loaded dynamic libraries built from pinned upstream grammars. Install only from the official verified catalog or a trusted local catalog; `lang remove` removes a user pack, and `lang list`/`info` work offline.
- **Edit is literal and uniqueness-enforced:** no regex, fuzzy, or semantic refactoring; tree-sitter syntax warnings are advisory and do not block writes; each rename is atomic but the batch is not a crash-transaction across files.
- **Err is heuristic:** it targets common compiler/runtime/test output formats; `stdin` is null so interactive commands will not work.
- **Sorting buffers hits.** Token budgets cannot stop scanning early under `--sort`. Uncapped sorted searches can run in parallel, while a finite result cap uses one worker to select a consistent subset.
- **Token budgets are estimates:** roughly four characters per token, counted on complete records; records are never split.
- **Self-update is explicit, CLI-only, and standalone-oriented:** `update` has no background daemon or package-manager integration; it requires a published archive for the running target, replaces the executable beside its current path, never downgrades, and relies on GitHub Release HTTPS metadata plus archive size and digest when GitHub supplies them rather than a separate signed update manifest.
- **MCP is stdio-only and single-root:** `serve --mcp` serves one canonical `--root` per process over newline-delimited JSON-RPC `stdio`, exposes 13 tools (`err`, `setup`, `test`, `lang`, and `update` omitted; MCP `impact` is symbol-only and `impact --changed` is CLI-only), rejects path escapes, refreshes installed grammar packs per request, and never auto-builds `.ripseek/index.bin` or downloads/installs grammar packs. `impact` requires an explicit `index` build, while `pack` uses a fresh validated index when available and otherwise falls back to disk AST/path scoring without creating one; install grammar packs from a terminal. There is no HTTP/SSE transport, resources, or prompts support.
- **LOC snapshots are opt-in:** `.ripseek/loc-v1.json` is written by `index --loc --loc-refresh`, explicit LOC refresh requests, or a `--loc-cached` live fallback when the snapshot is missing; cached reads with an existing invalid snapshot warn, scan live, and do not rewrite the file. Ordinary index builds leave it untouched.
- **Mmap assumptions:** memory-mapped scans assume files are not concurrently truncated or rewritten; the same stable-file caveat applies to the cached `.ripseek/index.bin` mapping in a running MCP server.
- **Status page & docs scope:** documentation describes current `master` behavior on Windows/macOS/Linux shells; macOS/Linux benchmark numbers are not yet published.

See [Troubleshooting & FAQ](/docs/troubleshooting/), [Design Decisions](/docs/design-decisions/), and the README limitations section for details.

## How to help

- **Run the benchmark workflow:** maintainers can manually dispatch `.github/workflows/benchmark.yml` with an optional `baseline_ref`; its merge job auto-commits the merged `BENCHMARKS.md` and `site/src/data/benchmarks.json` so pending rows become measured.
- **Report issues with context:** include `ripseek --version`, OS/shell, exact command, stdout/stderr, and exit code. See [Troubleshooting & FAQ](/docs/troubleshooting/) first.
- **Contribute code, tests, or docs:** see [Contributing & Development](/docs/contributing/) for local checks, test layout, site build steps, and the PR checklist.
- **Review security-sensitive changes:** see [Security & Trust Model](/docs/security/) for the offline design, `edit` write lifecycle, `err` child-process contract, and CI checks.
- **Check release history:** [Releases & Changelog](/docs/releases/), [/releases/](/releases/), and the individual release pages for v1.5.0 and earlier.
