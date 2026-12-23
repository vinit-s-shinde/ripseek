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

# Release binary for benchmarks and manual testing
cargo build --release
```

On Windows the release binary is `target\release\ripseek.exe`; on macOS and Linux it is `target/release/ripseek`. In PowerShell use `.\target\release\ripseek.exe --version`.

## Repository layout

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Thin entrypoint: parse arguments, call `ripseek::execute`, exit with its code, map errors to stderr plus exit `2` |
| `src/lib.rs` | Public API and orchestration: dispatch (including `serve`/MCP), shared `SearchRequest`/`search_text`, matcher construction, thread/queue/stop setup, rendering and stats |
| `src/cli.rs` | Clap flags, subcommands (`map`, `read`, `edit`, `err`, `index`, `impact`, `pack`, `undo`, `memory`, `report`, `sym`, `diff`, `blame`, `setup`, `serve`), size/thread/depth/token/diffusion parsers, language presets |
| `src/search/` | Ignore-aware traversal, byte matcher, mmap/buffered scanner, output renderers, greedy token budgets, symbol shaping, near-duplicate collapsing |
| `src/ast/` | Shared tree-sitter grammar registry, syntax errors, parallel structural `map` and exact `sym` extraction |
| `src/index/` | `rkyv` index build/schema/CSR extraction, validated mmap store, `hk-relax` diffusion, `impact` reports, and token-budgeted `pack` |
| `src/tools/` | `read` sessions, atomic `edit` with checkpoints and hooks, `undo`, `memory`, `setup`, `err`, `report`, git `diff`/`blame`, and SHA-256 helpers |
| `src/mcp/` | `serve --mcp` endpoint: `RipseekServer` tool handlers, Tokio-to-rayon CPU bridge, warm validated index cache, workspace path confinement, typed parameters, and embedded instructions |
| `tests/` | Integration suites using shared helpers in `tests/common/mod.rs` (including `mcp_tests.rs` for stdio JSON-RPC) |
| `benches/benchmark.py` | Cross-platform mixed-corpus harness (`run` and `merge`) |
| `benches/legacy-benchmarks.json` | Historical 100,000-file results retained only as labeled historical data |
| `benches/search.rs`, `benches/search_bench.rs` | Criterion micro-benchmarks and synthetic walk/CLI comparisons |
| `scripts/version.py` | Version source-of-truth helper (`show`, `sync`, `check`, `bump`) for `Cargo.toml`, `server.json`, tags, and release notes |
| `site/` | Astro + Starlight documentation site and shared benchmark/release data |
| `.github/workflows/` | `release.yml`, `benchmark.yml`, and `security.yml` |

For deeper internal details, see [How It Works](/docs/how-it-works/).

## Tests

The suite has **180+ unit tests** and **140+ integration tests** across the binary suites (`search_tests`, `agent_tests`, `map_tests`, `index_tests`, `index_reuse_tests`, `impact_tests`, `pack_tests`, `read_tests`, `edit_tests`, `undo_tests`, `hooks_tests`, `memory_tests`, `err_tests`, `setup_tests`, `report_tests`, `sym_tests`, `git_tests`, and `mcp_tests`).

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

Useful flags for `run`: `--quick` (small smoke corpus), `--corpus-dir`, `--output-dir`, `--runs`, `--startup-runs`, `--timeout`, `--skip-generate`, `--force-generate`, `--source-files-per-language`, and `--print-markdown`. For example, a smoke check that does not touch `bench-results/`:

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
- **Report methodology with results.** When claiming a performance improvement, benchmark before and after on the same machine, corpus, binary profile, and flags, and mention the limitation (for example `--sort` is single-threaded, and OS baselines are not ignore-aware).
- **Watch memory and caps.** `map` streams with a size cap; `edit` diffing falls back above 250,000 LCS cells; the search queue is bounded. Performance changes should preserve these bounds or document a deliberate trade-off.

### GitHub benchmark workflow

`.github/workflows/benchmark.yml` is manual-only (`workflow_dispatch`) and uses a concurrency group so only one benchmark run executes at a time. Each matrix job gets its own fresh VM (`windows-latest`, `macos-latest`, `ubuntu-latest`) and `max-parallel: 1` runs the operating systems one at a time so the three benchmarks do not overlap. It builds a release binary on each OS, runs the full harness (`--runs 3 --startup-runs 10`), and uploads per-OS artifacts. A `merge` job downloads all artifacts, regenerates `BENCHMARKS.md` + `site/src/data/benchmarks.json`, uploads the merged report artifact, and auto-commits the updated report and site JSON back to the branch with `GITHUB_TOKEN`. Because `GITHUB_TOKEN` pushes do not trigger new workflow runs, and because `release.yml`/`security.yml` ignore `site/**`, `README.md`, `BENCHMARKS.md`, `bench-results/**`, and `netlify.toml`, publishing benchmark results never re-runs Rust builds or security scans.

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
3. Run `npm run build` and check that internal links and anchors resolve and no replacement characters (`U+FFFD`) appear.
4. Keep `README.md`, `BENCHMARKS.md`, and the site consistent when behavior, output formats, or benchmark numbers change.

If a page documents release facts, update `site/src/data/releases.ts` rather than duplicating release pages manually. Never hardcode the current version in components or pages — import `APP_VERSION` / `APP_VERSION_TAG` from `~/data/version`. Bump the version with `python scripts/version.py bump X.Y.Z` (it updates `Cargo.toml` and `server.json`), then validate with `python scripts/version.py check --release --tag vX.Y.Z` after updating the release notes/docs. Never edit `site/dist/`, `site/node_modules/`, or `bench-results/` into commits; they are ignored build/output directories.

## Continuous integration workflows

| Workflow | Triggers | What it runs |
| --- | --- | --- |
| `release.yml` | Code/workflow pushes to `main`/`master` or `v*` tags, pull requests, manual dispatch; site-only and benchmark-data-only changes are ignored | `validate-version` (`scripts/version.py check`, plus `--release --tag` on tags); `cargo test` and release build on Windows (`x86_64-pc-windows-msvc`), macOS (`aarch64-apple-darwin` and `x86_64-apple-darwin`), and Linux; uploads artifacts. On `v*` tags, after all builds pass, `publish-crates` publishes to `crates.io` via Trusted Publishing or `CARGO_REGISTRY_TOKEN` (idempotent skip if the version exists), `publish-mcp` updates the Official MCP Registry via GitHub OIDC, and the final `release` job attaches the legacy raw binaries plus platform archives to the GitHub Release with `git-cliff` notes, commits the updated Scoop manifest and Homebrew reference formula to `master`, and syncs `Formula/ripseek.rb` to `vinit-s-shinde/homebrew-tap` when a tap token is configured |
| `benchmark.yml` | Manual dispatch only (concurrency-limited) | Sequential 3-OS release build + mixed-corpus harness (one fresh VM per OS, one OS at a time), per-OS artifact upload, then a merge job that produces and auto-commits `BENCHMARKS.md` + `site/src/data/benchmarks.json` and uploads result JSON artifacts |
| `security.yml` | Code/workflow pushes, pull requests, `v*` tags, weekly schedule (Monday 06:00 UTC), manual dispatch; site-only and benchmark-data-only changes are ignored | `cargo audit` dependency audit and a static security scan: version metadata consistency (`scripts/version.py check`, plus `--release --tag` on tags), strict Clippy, no `build.rs`, banned network/HTTP crates, no network APIs in `src/`, `Command::new` only in `src/tools/err.rs`, `src/tools/git.rs`, and `src/tools/hooks.rs`, `tokio` usage restricted to `src/mcp/`, `unsafe` allowlist (including reviewed `rkyv::access_unchecked` in `src/index/store.rs`), secret patterns, Trojan Source characters |

## Coding rules and security expectations

- **Stay warning-free:** `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` are required. Do not silence lints broadly; fix the cause.
- **Keep the hot path byte-oriented:** compile regexes as `regex::bytes`, use `memchr`/`memmem` for literals, reuse per-worker scratch buffers, avoid per-line `String` allocations in count/list modes, and preserve per-file atomic output.
- **Respect output contracts:** stdout carries only data (lines, paths, diffs, JSONL). Diagnostics, warnings, stats, and edit syntax warnings go to stderr. Preserve exit-code semantics: completed searches exit `0` even with zero matches; validation/runtime errors exit `2`; `err` returns the child's status. MCP handlers capture diagnostics into tool output instead of writing process stdout/stderr, which carry JSON-RPC.
- **No configuration, network, or background state:** keep `ripseek` deterministic and offline. New dependencies must be justified for size, build cost, and security; banned network/HTTP crates are enforced in CI, and `tokio`/`rmcp` are limited to the local `stdio` MCP transport under `src/mcp/`.
- **Security-sensitive code:** `Command::new` belongs only in `src/tools/err.rs`, `src/tools/git.rs`, and `src/tools/hooks.rs`; avoid adding `unsafe`, `include_bytes!`, or network APIs. The existing `unsafe` allowlist (memory mapping, reviewed `rkyv::access_unchecked` in `src/index/store.rs`, and the outline regex literal) is checked by `security.yml`; changing it requires explicit security review. Never add a root `build.rs`.
- **Cross-platform correctness:** handle Windows paths, CRLF/LF line endings, case-insensitive directory skips where documented, and OS-specific `err` exit codes. Update docs examples for PowerShell, `cmd.exe`, and POSIX shells where relevant.
- **Preserve bounded behavior:** `--max-results`, `--max-count`, `--max-tokens`, `--max-filesize`, map read caps, and the edit diff fallback protect memory and agent context. Features should not introduce unbounded buffering without a documented reason.
- **Library and CLI parity:** the crate exposes `ripseek::execute`, `ripseek::run`, and public modules; keep `execute` returning the process exit code (needed for `err`) while `run` maps non-zero statuses to errors.

## Pull request checklist

- [ ] `cargo fmt --check` passes.
- [ ] `cargo clippy --all-targets -- -D warnings` passes.
- [ ] `cargo test` passes (add regression tests for fixes).
- [ ] `cargo bench --no-run` passes if benches or dependencies changed.
- [ ] Release build and mixed-corpus benchmark re-run if performance behavior or benchmark tooling changed; `BENCHMARKS.md`/site JSON regenerated only via `benchmark.py merge`.
- [ ] Docs updated: CLI Reference for new/changed flags, relevant guides, sidebars in `site/astro.config.mjs`, and `README.md` where needed.
- [ ] `npm run build` passes in `site/` when site/content/data changed (verify links and anchors).
- [ ] Security reviewed: no new network/config/build-script code, no unapproved `unsafe` or child-process sites, new crates pass `cargo audit`.
- [ ] Cross-platform impact considered and noted in the PR description.
- [ ] No generated/ignored artifacts (`target/`, `site/dist/`, `site/node_modules/`, `bench-results/`) committed.

## License

`ripseek` is licensed under the [Apache License, Version 2.0](https://github.com/vinit-s-shinde/ripseek/blob/main/LICENSE). Contributions are accepted under the same license. For security reporting and the trust model, see [Security & Trust Model](/docs/security/).
