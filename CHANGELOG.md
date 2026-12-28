# Changelog

All notable changes to ripseek are documented here. Releases are generated from
Conventional Commits.

## v1.5.0

### Features

- Upgrade the index schema to version `4` with lexical owners, qualified symbol names, reference spans, and per-edge resolution evidence alongside sorted symbol-name/file-name/stem postings; `impact`/`impact --changed` expose `qualified` nodes and `evidence` records, and `pack` surfaces representative evidence edges for qualified Rust references.
- Add structured index diagnostics and health reporting: `index --stats` and `--check` JSON include `health` (generation, stamp/metadata status, archive validation mode and load timings) and `--check` adds `source_validation`; build JSON includes a `diagnostics` object with `generation`, `stamp_status`, `metadata_status`, `skipped_files`, cache reuse counts, `fallback_reason`, and optional stage timings.
- Add opt-in `--timings` output on `sym`, `map`, `edit`, search `--shape`, `index` builds, and `report`: tool commands emit a stderr JSONL `timings` record with index used, generation/cache status, stage durations, and counters; `report --timings` accepts inline JSON, `key=value`, or `@FILE` timing metadata and renders it in JSON and Markdown drafts.
- Improve MCP scheduling, cancellation, and cache validation: bound analysis concurrency with reserved lightweight capacity for `read`/`memory`/`report`, propagate cancellation checkpoints through read-only requests, validate the warm index mapping by size, timestamps, and Unix `dev`/`ino` with shared per-generation validation and bounded reload retries.
- Serialize delta read sessions per session ID, add implicit per-connection in-memory delta sessions for MCP reads, reuse per-invocation read buffers and caches, and skip unchanged session saves.

### Fixes and performance

- Speed up indexing and impact analysis by writing the archive header and payload separately, sharing hit paths and read buffers, reusing traversal ancestors, compacting qualified reference metadata, and batching changed-impact diff and symbol lookups.
- Fix cancellation handling during index reuse validation and ensure implicit delta sessions hash read content.

### Documentation and maintenance

- Remove the Gemini PR review and weekly scout workflows; release prep and benchmark workflows use GitHub App tokens where configured.
- Document schema v4 diagnostics, timings, qualified edges and evidence, and read/MCP concurrency across the README, command and architecture docs, and AI metadata.
- Add and stabilize tests for qualified edges, index reuse validation, timings, and report metadata.

## v1.4.0

### Features

- Report actionable CLI and MCP failures: Clap parse errors, invalid regexes, missing paths, unknown symbols, ambiguous impacts, and missing/stale/corrupt indexes include recovery hints; MCP tool errors carry `_meta["ripseek/recovery"]` with category, parameter, suggestions, and `next_call` guidance where applicable.
- Add opt-in empty-search diagnostics: CLI `--explain-no-match` (with `--json` or `--agent`) emits a `search_no_match` record with scope, mode, pattern mode, case sensitivity, filters, and files scanned; MCP `search` adds `explain_no_match` returning the record as a text block and in `structuredContent`.

### Fixes and performance

- Improve project maps: text-mode `map` prints a sorted project file tree under `Project files:` followed by a `Code structure:` header before the AST outline, with recognized-language and unsupported text/config handling preserved and `--max-lines` limiting outline entries only.
- Improve cached LOC snapshots: `--loc-cached` with a missing snapshot live-scans and seeds `.ripseek/loc-v1.json` for subsequent calls; an existing invalid snapshot warns, live-scans, and is not rewritten. Ordinary index builds still leave snapshots untouched.
- Upgrade the index schema to version `2` with sorted symbol-name postings for exact-name lookup, reuse unchanged archives and sidecars when all file metadata matches, streamline graph/impact/symbol lookups, and validate MCP freshness directly against sorted archive tables without rebuilding per-file path maps.
- Parallelize uncapped sorted searches across workers, stream CLI output per file through bounded batches rendered on the main thread without a dedicated output thread, and keep single-worker selection for finite-capped sorted searches.
- Share per-file scanning and source reuse in `pack`, and bound zero-index fallback seeds and signature candidates while preserving deterministic ranking.

### Documentation and maintenance

- Document recovery hints, opt-in empty-search records, project trees, cached LOC seeding, schema v2 archive reuse, sorted-search streaming, and bounded `pack` fallback across the README, command and architecture docs, and AI metadata.
- Simplify indexed file-scope validation.

## v1.3.0

### Features

- Add optional verified native grammar packs with `ripseek lang` (`list`, `install`, `add`, `update`, `remove`, `info`) for 23 pinned parsers, with trusted-catalog verification, user-scoped caches, lazy loading, per-request MCP refresh, and a four-target `grammars-v1` build/smoke workflow.
- Add Go, C, Bash, Ruby, and PHP as built-in tree-sitter languages, bringing built-in coverage to ten language families and eleven grammar variants.
- Add `ripseek update` for standalone binaries with `--check`/`--force`, archive size and SHA-256 checks, target validation, staged replacement/recovery, and no downgrades.
- Add repository LOC reports and snapshots with `index --loc`, `-c PATTERN --loc`, `--loc-cached`, `--loc-refresh`, `.ripseek/loc-v1.json`, and `loc`/`loc_cached`/`loc_refresh` parameters on the MCP `index` tool.

### Fixes and performance

- Reuse grammar lookups across files and refresh user grammar packs on each MCP request.
- Fix mobile download and release navigation, benchmark platform tabs, and installer details on the website.
- Refresh dependency and CI baselines, and confine updater/grammar transport and `unsafe` usage to reviewed allowlists.

### Documentation and maintenance

- Document optional grammar packs, offline trusted catalogs, self-update recovery, and LOC snapshots.
- Refresh README MCP documentation and update release automation scripts and tests for validation, packaging, site links, and release prep.

## v1.2.2

### Features

- Automate Scoop manifest and Homebrew formula updates on tagged releases, committing generated manifests back to `master` and syncing `Formula/ripseek.rb` to `vinit-s-shinde/homebrew-tap` with `TAP_GITHUB_TOKEN` (or `GH_PAT`).
- Package deterministic platform archives for Scoop and Homebrew alongside the raw release binaries.

### Fixes and performance

- Skip content hashing in `read` when no read session is active.
- Speed up CI with `Swatinem/rust-cache` and shrink release binaries with `panic = "abort"`.
- Drop Intel macOS from builds, the Homebrew formula, and `cargo-binstall` metadata; supported targets are Windows x86_64, macOS Apple Silicon, and Linux x86_64.

### Documentation and maintenance

- Document Scoop and Homebrew installs, package updates, and three-platform release assets in the README and website docs.

## v1.2.1

### Features

- Add automated release publishing to crates.io and the Official MCP Registry on `v*` tags.

### Fixes and performance

- Parallelize unindexed `sym` directory lookup for faster fallback and multi-path symbol scans.

### Documentation and maintenance

- Make `Cargo.toml` the version source of truth for the website and add `scripts/version.py` (`show`, `sync`, `check`, `bump`).
- Add a `[package] include` whitelist to keep crates.io packages lean.

## v1.2.0

### Features

- Add changed-impact analysis (`impact --changed`) and `ripseek test` to run tests linked to current changes.
- Add batch `sym` lookup with `--path`, JSONL output, and close-name suggestions on indexed misses.
- Add grep-compatible `-n`/`--line-number`, `-A`/`--after-context`, and `-B`/`--before-context` search flags.
- Add a zero-index `pack` fallback using disk Tree-sitter symbols and keyword scoring.
- Expand the cross-platform benchmark suite and redesign the website benchmarks page.

### Fixes and performance

- Use the index as a per-file symbol cache for fast indexed `map`.
- Surface safe issue-report guidance to agents and treat path-like trailing `sym` arguments as paths.

## v1.1.1

### Features

- Add opt-in MCP host config registration with `ripseek setup --mcp`.
- Reuse a fresh index in `sym`, `map`, `search --shape`, and `edit`.
- Add a per-file symbol cap to map outlines.

### Fixes and performance

- Prewarm the MCP CPU bridge and bypass Rayon for tiny tool calls.
- Cap cross-file index edge fanout to speed up builds and validation.

### Documentation and maintenance

- Document index reuse, sidecars, map caps, MCP prewarming, and setup.
- Apply rustfmt to map-cap and fanout tests.
- Add the MCP registry `server.json`.

## v1.1.0

### Features

- Add Tree-sitter declaration body spans for index extraction.
- Add an rkyv schema, CSR call-graph validation, per-file AST extraction, and a
  validated memory-mapped index.
- Add incremental index building, index stats/check, impact analysis, and
  token-budgeted context packing.
- Add the warm stdio MCP server and `ripseek serve`.
- Add multi-path search and flexible read line windows.
- Add delta-aware memory reads, automatic edit checkpoints and undo, quality
  hooks, and git diff/blame tools.
- Add symbol lookup, enclosing-symbol shaping, deduplication, and redacted
  report drafts.

### Documentation and maintenance

- Document the new commands, MCP server, project-size guidance, and workspace
  state.
- Update installers, setup behavior, website guides, and v1.1.0 release pages.
- Organize Rust modules for AST, search, and tools.

## v1.0.1

### Features and maintenance

- Rename fastfind to ripseek and add installers, cargo-binstall metadata, and a
  winget template.
- Add the initial website, installation guidance, and setup documentation.

### Performance and documentation

- Add a cross-platform benchmark suite and update benchmark results.
- Update the README and website for the v1.0.0 tools and v1.0.1 installers.

## v1.0.0

### Features

- Add the Tree-sitter AST map and the `read`, `edit`, and `err` subcommands.
- Expand outline modifiers and add atomic token-budget separators.

### CI and documentation

- Add cross-platform benchmark workflows and 100,000-file benchmark results.
- Add the security and supply-chain audit workflow.
- Split integration tests and document the new commands and benchmark results.

## v0.1.0

### Features

- Initialize the Rust crate and implement the multi-core file-search CLI.
- Add memory mapping, zero-allocation byte scanning, and search flags.

### CI and documentation

- Add Windows and macOS release workflows and Criterion benchmarks.
- Add the README, license, and Cargo package metadata.
- Resolve matcher and output unit test issues.
