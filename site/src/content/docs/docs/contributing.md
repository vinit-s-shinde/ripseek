---
title: Contributing & Development
description: Build ripseek locally, run tests and benchmarks, edit the Astro + Starlight documentation site, and follow the pull-request checklist.
---

Contributions are welcome — bug fixes, new tests, docs, benchmark improvements, and carefully scoped features. The project favors small, focused changes that preserve its zero-config, offline, agent-first design.

## Prerequisites

- **Rust:** a recent stable toolchain (edition 2021).
- **C toolchain / linker:** the tree-sitter grammar crates compile small C sources. macOS needs `xcode-select --install`; Linux needs `gcc` or `clang` (for example `build-essential`); Windows needs the MSVC Build Tools with the C++ workload or a compatible linker setup. See [Installation & Platform Setup](/docs/installation/) and [Troubleshooting & FAQ](/docs/troubleshooting/) if linking fails.
- **Python 3:** for `benches/benchmark.py` (standard library only; use `python` on Windows and `python3` on macOS/Linux).
- **Node.js and npm:** for the documentation site under `site/` (`site/.nvmrc` pins Node `26.13.1`).
- **Git**, and a willingness to keep changes warning-free and tested.

## Quick local loop

```bash
git clone https://github.com/vinit-s-shinde/ripseek.git
cd ripseek

# Build and run the test suite
cargo build
cargo test

# Quality gates
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo bench --no-run
python -m unittest discover -s scripts/tests -v
python scripts/version.py check
python scripts/release_packaging.py validate

# Release binary for benchmarks and manual testing
cargo build --release
```

On Windows the release binary is `target\release\ripseek.exe`; on macOS and Linux it is `target/release/ripseek`. In PowerShell use `.\target\release\ripseek.exe --version`. On macOS/Linux, use `python3` in place of `python` if `python` is not available.

When changing the documentation site under `site/`, also run `npm run build` in `site/` and `python scripts/check_site_links.py --dist site/dist` from the repository root to verify internal links, anchors, and U+FFFD replacement characters.

## Repository layout

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Thin entrypoint: parse arguments, call `ripseek::execute`, exit with its code, map errors to stderr plus exit `2` |
| `src/lib.rs` | Public API and orchestration: dispatch (including `serve`/MCP), shared `SearchRequest`/`search_text`, matcher construction, thread/queue/stop setup, rendering and stats |
| `src/cli.rs` | Clap flags, subcommands (`map`, `read`, `edit`, `err`, `index`, `impact`, `test`, `pack`, `undo`, `memory`, `report`, `sym`, `diff`, `blame`, `setup`, `serve`, `update`, `lang`), size/thread/depth/token/diffusion/LOC parsers, language presets |
| `src/search/` | Ignore-aware traversal, byte matcher, mmap/buffered scanner, output renderers, greedy token budgets, symbol shaping, near-duplicate collapsing |
| `src/ast/` | Shared tree-sitter grammar registry for built-in parsers, syntax errors, parallel structural `map` and exact `sym` extraction |
| `src/lang.rs` | User-scoped optional native grammar packs: offline catalog inspection, trusted local `add`, HTTPS `install`/`update` verification, lazy loading, per-request lookup refresh |
| `src/index/` | `rkyv` schema-v4 index build/schema/CSR extraction (lexical owners, qualified names, reference spans, edge evidence, sorted postings), save/health diagnostics, validated mmap store, `hk-relax` diffusion, `impact`/`--changed` reports, `test` target selection, and token-budgeted `pack` (with zero-index disk fallback) |
| `src/loc.rs` | Ignore-aware physical line counts by extension, live scans, and opt-in `.ripseek/loc-v1.json` snapshots |
| `src/tools/` | `read` sessions, atomic `edit` with checkpoints and hooks, `undo`, `memory`, `setup`, `err`, `report`, git `diff`/`blame`, `test` execution, standalone `update` orchestration/replacement, and SHA-256 helpers |
| `src/mcp/` | `serve --mcp` endpoint: `RipseekServer` tool handlers, bounded Tokio-to-rayon CPU bridge with cancellation checkpoints, shared per-generation warm index cache stamped by size/timestamps/Unix `dev`+`ino`, workspace path confinement, typed parameters, and embedded instructions |
| `tests/` | Integration suites using shared helpers in `tests/common/mod.rs` (including `mcp_tests.rs` for stdio JSON-RPC) |
| `benches/benchmark.py` | Cross-platform mixed-corpus harness (`run` and `merge`) |
| `benches/legacy-benchmarks.json` | Historical 100,000-file results retained only as labeled historical data |
| `benches/search.rs`, `benches/search_bench.rs` | Criterion micro-benchmarks and synthetic walk/CLI comparisons |
| `scripts/version.py` | Thin wrapper around `scripts/release_tools/versioning.py`: version source-of-truth helper (`show`, `sync`, `check`, `bump`) for `Cargo.toml`, `server.json`, tags, and release metadata |
| `scripts/release_packaging.py` | Thin wrapper around `scripts/release_tools/packaging.py`: deterministic release archives (`pack`), Scoop/Homebrew/Winget manifest rendering, and structural/cross-manifest `validate` |
| `scripts/release_prep.py` | Thin wrapper around `scripts/release_tools/release_prep.py`: groups Conventional Commits and idempotently updates release metadata, docs, and changelog for review |
| `scripts/check_site_links.py` | Thin wrapper around `scripts/release_tools/site_links.py`: built-site internal href/src, anchor, and U+FFFD checker |
| `scripts/release_tools/` | Modular release automation helpers (`common.py`, `versioning.py`, `packaging.py`, `site_links.py`, `release_prep.py`, and CLI entrypoints) |
| `scripts/tests/` | Standard-library `unittest` suites for versioning, packaging, release prep, and site-link checks |
| `packaging/` | Generated Scoop (`packaging/scoop/ripseek.json`) and Homebrew (`packaging/homebrew/ripseek.rb`) manifests plus Winget manifests and preflight/publishing notes under `packaging/winget/` |
| `site/` | Astro + Starlight documentation site and shared benchmark/release data |
| `.github/dependabot.yml` | Weekly grouped dependency updates for GitHub Actions, Cargo, and npm |
| `lighthouserc.json` | Advisory Lighthouse CI thresholds for the built static site |
| `.github/workflows/` | Modular CI and automation: `ci.yml`, `rust-build.yml`, `release.yml`, `release-publish.yml`, `winget.yml`, `release-prep.yml`, `packaging.yml`, `site.yml`, `benchmark.yml`, `security.yml`, `triage.yml`, `stale.yml`, and `welcome.yml` |

For deeper internal details, see [How It Works](/docs/how-it-works/).

## Tests

The suite has **248 unit tests** and **188 integration tests** across the binary suites (`search_tests`, `agent_tests`, `map_tests`, `builtin_grammars_tests`, `qualified_edges`, `index_tests`, `index_reuse_tests`, `impact_tests`, `pack_tests`, `loc_tests`, `read_tests`, `edit_tests`, `undo_tests`, `hooks_tests`, `memory_tests`, `err_tests`, `setup_tests`, `report_tests`, `sym_tests`, `git_tests`, and `mcp_tests`) — including 14 `mcp_tests` stdio JSON-RPC tests. The unit tests cover qualified reference resolution/evidence, index diagnostics and stamp/sidecar validation, `--timings` records and `report --timings` parsing, bounded MCP scheduling/cancellation, and serialized/implicit delta sessions alongside the parser, search, AST, edit, undo, hooks, memory, setup, and error-filtering suites.

```bash
# Everything
cargo test

# A single integration suite or unit-test filter
cargo test --test read_tests
cargo test map::tests
```

- **Unit tests** live in `#[cfg(test)]` modules next to the code they cover (parsers, smart-case, matching, scanning, syntax helpers, edit diffing, error filtering, and so on).
- **Integration tests** invoke the compiled binary through helpers in `tests/common/mod.rs` (`ripseek`, `ripseek_with_stdin`, `TestDir`, `json_lines`, `stdout`, `stderr`). They cover real stdout/stderr/exit-code behavior, JSONL schemas, temp-directory files, CRLF and Windows paths, symlinks, binary/invalid UTF-8 files, caps, and atomic edits.
- Add regression tests for every bug fix. Prefer deterministic assertions over timing-sensitive ones; test stderr and exit codes as well as stdout.
- When changing CLI behavior, update [CLI Reference](/docs/cli-reference/) and the relevant guide page in the same pull request.

## Benchmarks and performance work

### Criterion micro-benchmarks

```bash
cargo bench --bench search        # literal vs regex, count vs content, mmap vs buffered
cargo bench --bench search_bench  # synthetic repo walk and CLI count comparison
cargo bench --no-run              # compile check only
```

Criterion writes reports under `target/criterion/`. `benches/search.rs` generates an 8 MiB corpus; `benches/search_bench.rs` creates a synthetic repository with ignored noise.

### Cross-platform mixed-corpus harness

`benches/benchmark.py` generates or reuses the `mixed-heavy-v1` corpus (1,931 files / 66.7 MB: 601 source files / 1,374,113 lines, 204 configs, 1,101 ignored dependency files, 4 × 5 MB generated/minified files, 20 binary blobs, max depth 25) and measures startup, search, `map`, and `read` against OS baselines.

```powershell
# Build first, then run the full benchmark
cargo build --release
python benches/benchmark.py run --binary target/release/ripseek
```

```bash
# macOS / Linux
cargo build --release
python3 benches/benchmark.py run --binary target/release/ripseek
```

Useful flags for `run`: `--quick` (small smoke corpus), `--corpus-dir`, `--output-dir`, `--runs`, `--startup-runs`, `--timeout`, `--skip-generate`, `--force-generate`, `--source-files-per-language`, `--fanout-baseline-binary <path>` (compare cross-file fanout against a baseline binary), and `--print-markdown`. For example, a smoke check that does not touch `bench-results/`:

```bash
python3 benches/benchmark.py run --binary target/release/ripseek --quick --output-dir /tmp/ripseek-bench-smoke
```

Results are written per OS as `bench-results/<os>.json` and `.md`. Combine all per-OS files into the published report and site data:

```bash
python3 benches/benchmark.py merge \
  --input-dir bench-results \
  --markdown BENCHMARKS.md \
  --site-data site/src/data/benchmarks.json
```

Rules for benchmark changes:

- **Do not hand-edit generated files.** `BENCHMARKS.md` and `site/src/data/benchmarks.json` are produced by `merge`; the site reads the JSON through `site/src/data/benchmarks.ts`. Keep the schema documented and the UI wrapper in sync.
- **Keep historical data clearly labeled.** The old 100,000-file results live in `benches/legacy-benchmarks.json` as `Previous 100,000-file corpus (v1.0.0)` and are **not** comparable with the mixed corpus.
- **Never fabricate missing rows.** macOS and Linux remain explicitly pending until the workflow runs and auto-commits merged results.
- **Report methodology with results.** When claiming a performance improvement, benchmark before and after on the same machine, corpus, binary profile, and flags, and mention the limitation (for example sorted search buffers its hits, and OS baselines are not ignore-aware).
- **Watch memory and caps.** `map` streams with a size cap; `edit` diffing falls back above 250,000 LCS cells; the search queue is bounded. Performance changes should preserve these bounds or document a deliberate trade-off.

### GitHub benchmark workflow

`.github/workflows/benchmark.yml` is manual-only (`workflow_dispatch`, with an optional `baseline_ref` input). A concurrency group allows only one benchmark run at a time, and `max-parallel: 1` runs the three fresh VMs (`windows-latest`, `macos-latest`, `ubuntu-latest`) sequentially. Each job caches Cargo (`Swatinem/rust-cache@v2.9.3`), builds the current release binary, and builds a fanout baseline from `baseline_ref` (defaulting to the latest reachable `v*` tag; skipped when that ref points at `HEAD` or no tag exists). The baseline worktree copies the current `Cargo.lock` (generated by the current release build; the lockfile is intentionally git-ignored) and builds into `target/baseline-target`. Each job runs the full harness (`--runs 3 --startup-runs 10`, adding `--fanout-baseline-binary` when a baseline exists) and uploads per-OS artifacts. A `merge` job downloads all artifacts, regenerates `BENCHMARKS.md` + `site/src/data/benchmarks.json`, uploads the merged report artifact, and auto-commits the updated report and site JSON back to the branch with `GITHUB_TOKEN`. Because `GITHUB_TOKEN` pushes do not trigger new workflow runs, and because `ci.yml`/`security.yml` ignore `site/**`, `README.md`, `CHANGELOG.md`, `BENCHMARKS.md`, `bench-results/**`, and `netlify.toml`, publishing benchmark results never re-runs Rust builds or security scans.

## Documentation site

The docs site is an Astro + Starlight static site under `site/`.

```bash
cd site
npm ci
npm run dev       # local dev server
npm run build     # required before opening a PR that touches site/
npm run preview   # preview the production build
```

On Windows PowerShell, use `npm.cmd` (for example `npm.cmd run build`) when `npm` resolves to a batch shim.

Where things live:

- **Docs pages:** `site/src/content/docs/docs/*.md`. Each page starts with YAML frontmatter containing `title` and `description`.
- **Sidebar:** `site/astro.config.mjs`. The sidebar is explicit; a new Markdown file will build as a route but will not appear in navigation until it is added to a group. Use `{ label: '...', slug: 'docs/<slug>' }` for docs pages and `{ label: 'Benchmarks', link: '/benchmarks/' }` for standalone pages.
- **Shared data:** `site/src/data/benchmarks.json` + `benchmarks.ts` (benchmarks page, landing stats), `site/src/data/releases.ts` (release listing and `/releases/<slug>/` pages), and `site/src/data/version.ts` (`APP_VERSION`/`APP_VERSION_TAG` injected from root `Cargo.toml` via `__APP_VERSION__` at build time). Release pages are generated from `site/src/data/releases.ts` by `site/src/pages/releases/[slug].astro`.
- **Landing page:** `site/src/pages/index.astro`; standalone pages under `site/src/pages/`. Keep the existing visual system (Astro + Starlight, Quantum Violet / Cosmic Dark palette, shared components such as `BenchmarkTable.astro` and `StatsFeature.astro`).
- **Cross-links:** use root-relative URLs such as `/docs/cli-reference/` and `/benchmarks/` so links work from any route.

When adding or editing docs:

1. Create/update the Markdown file with accurate, tested commands for Windows PowerShell, and macOS/Linux where quoting or shim behavior differs.
2. Add the page to the correct sidebar group in `site/astro.config.mjs`.
3. Run `npm run build` and, from the repository root, `python scripts/check_site_links.py --dist site/dist` to check that internal links and anchors resolve and no replacement characters (`U+FFFD`) appear.
4. Keep `README.md`, `BENCHMARKS.md`, and the site consistent when behavior, output formats, or benchmark numbers change.

If a page documents release facts, update `site/src/data/releases.ts` rather than duplicating release pages manually. Maintainers can dispatch `.github/workflows/release-prep.yml` (or run `python scripts/release_prep.py --version X.Y.Z`) to group Conventional Commits since the previous `v*` tag and idempotently update `Cargo.toml`, `server.json`, `site/src/data/releases.ts`, `releases.md`, `status.md`, and `CHANGELOG.md` on a reviewable `release-prep/vX.Y.Z` PR; always review the generated title, description, highlights, and release content before merging. Never hardcode the current version in components or pages — import `APP_VERSION` / `APP_VERSION_TAG` from `~/data/version`. Bump the version with `python scripts/version.py bump X.Y.Z` (it updates `Cargo.toml` and `server.json`), then validate with `python scripts/version.py check --release --tag vX.Y.Z` and `python scripts/release_packaging.py validate` after updating the release notes/docs. Never edit `site/dist/`, `site/node_modules/`, or `bench-results/` into commits; they are ignored build/output directories.

## Continuous integration workflows

| Workflow | Triggers | What it runs |
| --- | --- | --- |
| `ci.yml` | Pushes and pull requests to `master` (site-only, README, `CHANGELOG.md`, `BENCHMARKS.md`, benchmark-data-only, and `netlify.toml` changes are ignored) and manual dispatch | Calls reusable `rust-build.yml` for 3-OS `cargo test --all-features` + release builds without uploading artifacts; runs `python3 -m unittest discover -s scripts/tests -v` and `python3 scripts/version.py check` |
| `rust-build.yml` | Reusable (`workflow_call`) called by `ci.yml` and `release.yml` | Matrix `cargo test --all-features` + `cargo build --release` on `windows-latest`, `macos-latest` (Apple Silicon), and `ubuntu-latest` with `Swatinem/rust-cache@v2.9.3`; renames non-Windows binaries to `ripseek-macos`/`ripseek-linux` and optionally uploads artifacts |
| `release.yml` | `v*` tag pushes and manual dispatch only | Validates version metadata (`scripts/version.py check`, plus `--release --tag "$GITHUB_REF_NAME"` on tags) and packaging manifests, calls `rust-build.yml` with artifact upload, and on `v*` tags publishes to `crates.io` (Trusted Publishing via OIDC or `CARGO_REGISTRY_TOKEN`, skipped if the version exists) and the Official MCP Registry via GitHub OIDC, then calls `release-publish.yml` and `winget.yml` |
| `release-publish.yml` | Reusable (`workflow_call`) from `release.yml` | Downloads build artifacts, packages deterministic archives with `scripts/release_packaging.py pack`, generates `git-cliff` notes, creates the GitHub Release with raw and archived binaries, renders/validates Scoop/Homebrew/Winget manifests from archive hashes and URLs, commits `packaging/scoop/ripseek.json`, `packaging/homebrew/ripseek.rb`, and `packaging/winget/*.yaml` to `master` with `[skip ci]`, and syncs `Formula/ripseek.rb` to `vinit-s-shinde/homebrew-tap` when `TAP_GITHUB_TOKEN` or `GH_PAT` is configured (otherwise warns) |
| `winget.yml` | Reusable (`workflow_call`) from `release.yml` and manual dispatch | Preflights `WINGET_TOKEN`, the upstream `microsoft/winget-pkgs` package directory, the `WINGET_FORK_USER` fork, and the published `ripseek.exe` asset; skips with warnings and a summary when any prerequisite is missing, and otherwise validates and submits the Winget update with `vedantmgoyal2009/winget-releaser@v2` |
| `release-prep.yml` | Manual dispatch (`workflow_dispatch`) with target `version`, optional `date`, `title`, `description`, and `since_ref` | Runs `scripts/release_prep.py` to group Conventional Commits since the previous `v*` tag, updates release metadata/changelog/docs, validates with `scripts/version.py check --release --tag` and `scripts/release_packaging.py validate`, and pushes/opens or updates a `release-prep/vX.Y.Z` PR using `RELEASE_PREP_TOKEN` (fallback `github.token`) |
| `packaging.yml` | Pushes/PRs to `master` touching `packaging/**`, packaging release-script files, or its own workflow; manual dispatch | Runs `scripts/release_packaging.py validate` (structural and cross-manifest version consistency) and the packaging unit tests |
| `site.yml` | Pushes/PRs to `master` touching `site/**`, `Cargo.toml`, site-link script files, `lighthouserc.json`, or its own workflow; manual dispatch | Sets up Node from `site/.nvmrc` with npm caching keyed by `site/package-lock.json`, runs `npm ci`, `npm run typecheck`, `npm run build`, and `scripts/check_site_links.py --dist site/dist`, uploads `site/dist`, and runs advisory `continue-on-error` Lighthouse CI (`lighthouserc.json`, warn-level assertions) |
| `benchmark.yml` | Manual dispatch only (optional `baseline_ref`, concurrency-limited) | Sequential `max-parallel: 1` 3-OS release builds with Cargo cache, optional fanout baseline build from `baseline_ref` (default latest reachable `v*` tag, skipped when it points at `HEAD`), mixed-corpus harness, per-OS artifact upload, then a merge job that produces `BENCHMARKS.md` + `site/src/data/benchmarks.json`, uploads the report artifact, and auto-commits both |
| `security.yml` | Pushes to `master`, `v*` tags, pull requests, weekly schedule (Monday 06:00 UTC), manual dispatch; site-only, README, `CHANGELOG.md`, `BENCHMARKS.md`, `bench-results/**`, and `netlify.toml` changes are ignored | `cargo audit` dependency audit and a static security scan: version metadata validation (`--release --tag` on tags), `cargo fmt --check`, strict Clippy, no `build.rs`, banned network/HTTP crates, no network APIs or `include_bytes!` in `src/`, `Command::new` only in `src/index/impact.rs`, `src/tools/err.rs`, `src/tools/git.rs`, and `src/tools/hooks.rs`, `tokio` restricted to `src/mcp/`, `unsafe` allowlist (including reviewed `rkyv::access_unchecked` in `src/index/store.rs`), secret patterns, and Trojan Source characters |
| `triage.yml` | `issues` opened or reopened | Mints a GitHub App token from `APP_ID`/`APP_PRIVATE_KEY` and uses `actions/github-script@v7` to classify, label, and set the native GitHub Issue Type without posting comments |
| `stale.yml` | Weekly schedule (Monday 05:00 UTC) and manual dispatch | Marks inactive issues/PRs stale and closes them after the grace period, exempting pinned/security/roadmap/work-in-progress labels |
| `welcome.yml` | `issues` and `pull_request_target` opened events | Posts first-interaction guidance for new contributors with local check commands and safe bug-report tips; skips Dependabot activity and requires a repository Actions event policy allowing `pull_request_target` for this workflow file |

## Coding rules and security expectations

- **Stay warning-free:** `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` are required. Do not silence lints broadly; fix the cause.
- **Keep the hot path byte-oriented:** compile regexes as `regex::bytes`, use `memchr`/`memmem` for literals, reuse per-worker scratch buffers, avoid per-line `String` allocations in count/list modes, and preserve per-file atomic output.
- **Respect output contracts:** stdout carries only data (lines, paths, diffs, JSONL). Diagnostics, warnings, stats, and edit syntax warnings go to stderr. Preserve exit-code semantics: completed searches exit `0` even with zero matches; validation/runtime errors exit `2`; `err` and executed `test` return the child's status. MCP handlers capture diagnostics into tool output instead of writing process stdout/stderr, which carry JSON-RPC.
- **No configuration or background state; opt-in network only:** keep normal commands deterministic and offline. Only explicit `update`, `lang install`, and `lang update` may use HTTPS through the shared transport in `src/tools/update/transport.rs`. New dependencies must be justified for size, build cost, and security; banned network/HTTP crates are enforced in CI, and `tokio`/`rmcp` are limited to the local `stdio` MCP transport under `src/mcp/`.
- **Security-sensitive code:** `Command::new` belongs only in `src/index/impact.rs`, `src/tools/err.rs`, `src/tools/git.rs`, and `src/tools/hooks.rs`, plus the allowlisted `powershell.exe` cleanup call in `src/tools/update/install/windows.rs`. The existing `unsafe` allowlist (memory mapping, reviewed `rkyv::access_unchecked` in `src/index/store.rs`, the outline regex literal, optional grammar dynamic loading/JIT symbol call, and Windows path helpers) is checked by `security.yml`; changing it requires explicit security review. Never add a root `build.rs` or use `include_bytes!`.
- **Cross-platform correctness:** handle Windows paths, CRLF/LF line endings, case-insensitive directory skips where documented, and OS-specific `err` exit codes. Update docs examples for PowerShell, `cmd.exe`, and POSIX shells where relevant.
- **Preserve bounded behavior:** `--max-results`, `--max-count`, `--max-tokens`, `--max-filesize`, map read caps, and the edit diff fallback protect memory and agent context. Features should not introduce unbounded buffering without a documented reason.
- **Library and CLI parity:** the crate exposes `ripseek::execute`, `ripseek::run`, and public modules; keep `execute` returning the process exit code (needed for `err`) while `run` maps non-zero statuses to errors.

## Pull request checklist

- [ ] `cargo fmt --check` passes.
- [ ] `cargo clippy --all-targets -- -D warnings` passes.
- [ ] `cargo test` passes (add regression tests for fixes).
- [ ] `cargo bench --no-run` passes if benches or dependencies changed.
- [ ] `python -m unittest discover -s scripts/tests -v` passes when release automation changes.
- [ ] `python scripts/version.py check` and `python scripts/release_packaging.py validate` pass when version metadata, manifests, or release scripts change.
- [ ] Release build and mixed-corpus benchmark re-run if performance behavior or benchmark tooling changed; `BENCHMARKS.md`/site JSON regenerated only via `benchmark.py merge` (or `benchmark.yml`, optionally with `baseline_ref` for fanout comparisons).
- [ ] Docs updated: CLI Reference for new/changed flags, relevant guides, sidebars in `site/astro.config.mjs`, and `README.md` where needed.
- [ ] `npm run build` and `python scripts/check_site_links.py --dist site/dist` pass when site/content/data changed (verify links, anchors, and no U+FFFD replacement characters).
- [ ] Security reviewed: no unapproved network/config/build-script code, `unsafe`, or child-process sites; new crates pass `cargo audit`.
- [ ] Cross-platform impact considered and noted in the PR description.
- [ ] No generated/ignored artifacts (`target/`, `site/dist/`, `site/node_modules/`, `bench-results/`, `__pycache__/`) committed.

## License

`ripseek` is licensed under the [Apache License, Version 2.0](https://github.com/vinit-s-shinde/ripseek/blob/master/LICENSE). Contributions are accepted under the same license. For security reporting and the trust model, see [Security & Trust Model](/docs/security/).
