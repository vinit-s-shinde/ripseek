---
title: Security & Trust Model
description: Why ripseek is safe to put in agent loops and CI — offline by default, no configuration or telemetry, read-only defaults, validated atomic edits, bounded resource use, and supply-chain checks.
---

`ripseek` is a local, single-binary CLI and optional warm MCP `stdio` server with local processing and no background services. Its security model is deliberately small: behavior comes from CLI flags and the files on disk, output contracts are predictable, and only `edit`/`undo` modify source files after validation. Explicit state-writing commands touch only their documented locations (repo-local `.ripseek/` state, agent instruction files, the user-scoped grammar cache, or the updater's staging directory), and `serve --mcp` runs as a single-workspace, path-confined child of the MCP host.

## Posture at a glance

| Area | Guarantee | How it is enforced |
| --- | --- | --- |
| Network | Offline by default | Only explicit `lang install`, `lang update`, and `update` use HTTP/TLS. Project code is never uploaded. The static scan confines HTTP/TLS to `src/tools/update/transport.rs` (shared by `lang` and the updater) and keeps MCP on local `stdio`. |
| Configuration | Zero required config, no env modes or profiles | Behavior is determined by CLI flags and files on disk; optional opt-in `.ripseek/hooks.json`, `facts.json`, `sessions/`, `undo/`, `index.bin` (plus `index.stamp`/`index.meta` sidecars), and `loc-v1.json` live explicitly in the repo |
| Telemetry & caches | No telemetry or background daemon | No network telemetry or persistent daemon; native packs use a user cache. The in-memory validated index mapping inside a running `serve --mcp` process is discarded on exit; `.ripseek/index.bin` is only built by explicit `index`, and ordinary index builds never touch `loc-v1.json` |
| Read-only commands | `search`, `map`, and read-only helpers never modify target files | Files are opened for reading only; content search and `map` skip binary/invalid files where required |
| Writes | Explicit commands own their documented targets | Workspace operations use their `.ripseek/` state, edit targets, or agent instructions. `update` writes only beside the standalone executable it replaces. |
| MCP server | Single-root `stdio`, confined paths, no stdout/stderr pollution | `--root` is canonicalized; tool paths are normalized and checked via the filesystem (including symlink/nearest-ancestor escapes); expected misses are tool errors with `_meta["ripseek/recovery"]`; protocol errors only cover transport/server failures and unknown tool names; handlers capture warnings/facts/stats |
| Child processes | Only allowlisted sites spawn processes | Linked tests, explicit `err` commands, local git reads, opt-in edit hooks, and fixed platform helpers for updates. |
| Build scripts | No `build.rs` | Enforced by the repository security scan |
| `unsafe` code | Minimal, reviewed allowlist | Memory maps, validated `rkyv` access, `libloading` grammar-pack loading in `src/lang.rs`, and Windows updater calls to move files and locate the system cleanup helper. |
| Diagnostics | stdout is data; diagnostics go to stderr (or captured in MCP tool output) | Errors, warnings, `--stats`, recovery `Hint:` blocks/`_meta["ripseek/recovery"]`, and `edit` syntax warnings never mix into stdout; MCP no-match records are separate raw JSON content + `structuredContent` |

## Offline, zero required config, and deterministic

- **Zero required config or hidden state.** There is no global `.ripseekrc` or environment-driven mode switch; behavior is determined by CLI flags and files on disk. Optional workspace features live explicitly under `.ripseek/` (`index.bin` schema v4 with best-effort `index.stamp`/`index.meta` sidecars, `loc-v1.json`, `hooks.json`, `facts.json`, `sessions/`, `undo/`) and are only created or loaded when used. A cached LOC read seeds `loc-v1.json` only when it is missing; an existing invalid snapshot is left untouched. The MCP warm index cache is in-memory per server process and is not persisted; lookups stamp the index by size, modified/created timestamps, and Unix `(dev, ino)`, share one validated mapping per generation through a `OnceLock`, reload changed stamps with up to 4 attempts for transient I/O/missing races (returning uncached if the stamp keeps changing), and index builds invalidate the cache before and after. `--timings` records carry only allowlisted stage/counter names and numbers; `report --timings` silently drops unknown names and non-finite/negative/oversized values and caps input at 64 KiB.
- **No telemetry or background update checks.** Normal commands run offline. Explicit language-pack installation, pack updates, and self-updates connect to official GitHub Releases.
- **Isolated dependencies.** `ureq` and Rustls are restricted to `src/tools/update/transport.rs`, shared only by the updater and explicit grammar-pack installs/updates. `tokio` is used only for local `stdio` MCP and is statically restricted to `src/mcp/`. `rmcp` uses only `base64`, `macros`, `server`, and `transport-io`.

This makes `ripseek` easy to audit and safe to drop into containers, air-gapped CI runners, and agent sandboxes where outbound network access is unavailable.

## Native grammar packs

Optional parsers are executable native libraries. Install only packs from trusted sources. The official catalog is retrieved over HTTPS. Offline installation requires a trusted local copy of the catalog. See [pack verification and storage](/docs/languages/#offline-installation-and-trust).

## Self-update trust model

The updater trusts the official GitHub repository and HTTPS. It checks the archive against the SHA-256 digest supplied by GitHub when available and checks the extracted binary's target and executable header. Managed installations use their original package managers. See [update and recovery](/docs/commands/update/).

## Read-only by default

- **Search** (`ripseek [OPTIONS] [PATTERN] [PATH]`) only opens candidate files for reading and writes output to stdout/stderr.
- **`map`** walks the tree, reads files within `--max-filesize`, parses supported sources with tree-sitter, and writes an outline. It never edits files or writes parser caches. It hard-skips the shared derived/dependency directory list below the root and may read a validated fresh `.ripseek/index.bin` to reuse unchanged outlines, silently parsing from disk otherwise.
- **`read`** memory-maps or buffers requested files and prints selected lines, reusing per-invocation buffers, line indexes, and revision hashes. Without `--session`/`--delta` it writes nothing; with those flags it stores content hashes and covered ranges under `.ripseek/sessions/` under a per-session lock (skipping unchanged saves). Over MCP, implicit `delta: true` reads keep this state in memory per connection and write no shared session files.
- **`err`**, **`diff`**, and **`blame`** launch child processes: `err` runs the explicit command after `--`, while `diff`/`blame` run the local `git` CLI read-only. The `err` child can write build outputs or anything else your user account can write; treat commands passed to `err` as normal command execution and review them before granting an agent permission to run them.
- **`edit`** validates every edit in the batch before writing target files; it also writes undo checkpoints under `.ripseek/undo/` and runs opt-in `.ripseek/hooks.json` commands unless `--no-hooks` is passed. **`undo`** restores checkpointed target files after validating paths, sizes, and hashes.
- **`index`** writes `.ripseek/index.bin` plus best-effort `index.stamp`/`index.meta` sidecars; `--stats` and `--check` are read-only. `index --loc --loc-refresh` writes or replaces `.ripseek/loc-v1.json`; a cached LOC read whose snapshot is missing seeds it, while an existing invalid snapshot is left untouched, and ordinary `index` builds never touch it. **`memory add`** writes `.ripseek/facts.json`; `memory list`/`check` are read-only. **`setup`** only updates agent instruction files and never creates missing agent directories.
- **`serve --mcp`** serves 13 tools over `stdio` for one canonical workspace root. `err`, `setup`, `test`, `lang`, and `update` are CLI-only; every tool path is confined to `--root` (including symlink/nearest-ancestor checks), `edit` honors `.ripseek/hooks.json` unless `no_hooks` is set, and handlers never write diagnostics to process stdout/stderr. The server runs with the same user privileges as the MCP host that launches it and keeps a lazy validated `.ripseek/index.bin` mapping warm in memory; it never builds the index, downloads grammar packs, or uses the network implicitly. Recoverable tool errors and successful `sym` near-name hits carry `_meta["ripseek/recovery"]` with categories, suggestions, and `next_call` where applicable; protocol errors are limited to transport/server failures and unknown tool names.

## `err` child-process contract

`ripseek err -- <COMMAND>...` is a transparent wrapper around an explicit command:

- The program and its arguments are passed separately to the OS; `ripseek` does not build a shell command string. On Windows, pass batch shims with their extension (`npm.cmd`, `npx.cmd`) after `--`.
- The child's `stdin` is set to **null**, so interactive prompts fail fast instead of hanging an agent or CI job. Commands that need terminal input are not suitable for `err`.
- `stdout` and `stderr` are captured concurrently, merged in arrival order, decoded lossily as UTF-8, filtered, and printed to `ripseek`'s stdout.
- The wrapped command's exit code is returned as-is by the OS (on Unix, a signal termination maps to `128 + signal`). An empty command or spawn failure exits `2`.
- The child inherits your environment, working directory, and privileges. `err` is **not** a sandbox or privilege boundary.

## `edit` write-safety lifecycle

`edit` is built to fail before touching files:

1. **Parse and group.** The payload must be a JSON array of objects with string fields `file`, `search` (non-empty), and `replace`. Files are canonicalized and grouped in first-seen order; missing or unreadable paths are recorded as errors.
2. **Validate in memory.** Each operation runs in order against an in-memory copy. Exact literal occurrences include overlaps, and `search` must match **exactly once**. If there are zero exact matches, a whitespace-normalized fallback is attempted; it must also match exactly once. Conflicts list the count and matching line numbers.
3. **Abort or continue.** Any schema, path, or conflict problem across the whole batch aborts the run with exit code `2` and the message `edit aborted (N problem(s)); no files were modified:` — no temporary files are created and no target is touched.
4. **Syntax check in memory.** Changed files with supported code extensions are reparsed with tree-sitter. Only **newly introduced** `ERROR` lines produce a `warning: <file>: edit introduced syntax error(s) at line(s) ...` on stderr. These warnings are advisory and do not block the write; pre-existing syntax errors are ignored.
5. **Stage atomically.** Each changed file is written to a unique same-directory hidden temp file (`.name.ripseek-<pid>-<nonce>.tmp`) opened with `create_new` (retried up to 100 times on collision). The write performs `write_all`, `flush`, and `sync_all`, copies the original permissions, and closes before any rename.
6. **Commit and report.** Only after every temp file is staged are they renamed onto their targets. Unchanged files are skipped and produce no diff. A compact unified diff is printed to stdout; staged temps are cleaned up if staging or renaming fails.

Scope and caveats:

- **All-or-nothing validation, per-file atomic replacement.** Validation never writes, and each rename atomically replaces its target. A mid-commit operating-system error could leave files renamed before the failure in place while remaining staged temp files are cleaned up; keep work in version control and review the diff.
- **Literal, uniqueness-enforced edits.** `edit` is not a regex or semantic refactor. The whitespace fallback can span line breaks; make `search` specific when whitespace is ambiguous.
- **Advisory syntax warnings.** Tree-sitter parsing is best-effort and only checks supported extensions for newly introduced error lines. Always run your compiler and tests (`ripseek err -- cargo test`) after applying edits.
- **No directory fsync.** `sync_all` flushes the temporary file, not the parent directory metadata; the design protects against partial-file replacement, not against every power-loss scenario.

See [JSON Output & Tooling Schemas](/docs/json-schemas/) for the exact input and diff formats.

## Resource bounds and failure containment

| Control | Bound |
| --- | --- |
| `--max-filesize` (search and `map`, default `2M` for `map`) | Files above the limit are skipped before reading; `map` rechecks the cap while reading so a growing file is still rejected |
| `index` / `pack` source reads | Each source file is limited to 2 MiB (checked via metadata and while reading); oversized files are skipped rather than buffered unbounded |
| `-m, --max-results` and `--max-count` | Global and per-file output caps; `-a` defaults the global cap to `100` |
| `--max-tokens` | Complete rendered records only; in streaming modes a shared stop flag and dropped receiver wake workers once the budget is reached, while collecting modes (`--sort`, `--shape`, `--dedup`) truncate output only after scanning; CLI `--explain-no-match` records also obey the budget, while MCP no-match records are returned separately |
| `-j, --threads` | Explicit worker count (`>= 1`); parallel scans send complete file batches through an `mpsc::sync_channel` of capacity `workers.clamp(1, 8)`, rendered on the main thread inside `thread::scope` (no dedicated output thread); sorted finite-cap, `--follow`, symlink-root, or overlapping-root walks use one worker. The MCP server bounds analysis concurrency with a semaphore sized to the Rayon pool, reserves lightweight capacity for `read`/`memory`/`report`, and checks cancellation checkpoints in read-only requests |
| `read` | Memory-maps non-empty files with a buffered fallback and stops ranged scans at `END`; invalid targets are isolated per target |
| `map` | Reused per-worker parser, size cap, NUL/UTF-8 rejection, full hard-skip list shared with `index` builds, `sym`, and `pack`'s disk fallback (`.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, `vendor`, case-insensitive below root), outline-only `--max-lines`, and read-only fresh-index reuse |
| `pack` | Bounded candidates: 200 candidates, pool 260, 80 lexical candidates, 8 lexical seeds, 3 diffusion seeds, 40 diffusion candidates, 512 swaps, 2 MiB per source file; the disk fallback uses the same initial 200-candidate pool and replays at most once |
| LOC snapshot | A cached read accepts `.ripseek/loc-v1.json` only if it deserializes and every group has `files > 0`, `code + blank == total`, and no overflowing totals; there is no freshness check against source files |
| `edit` diff | LCS matrix capped at 250,000 cells, falling back to linear all-removals-then-all-additions rendering |
| MCP workspace | One canonical `--root` per process; path arguments reject empty/whitespace/NUL/outside-root/symlink escapes (`..` is allowed only while the normalized target stays inside); index cache holds one lazily validated read-only mapping per generation checked by size, timestamps, and Unix `dev`/`ino`; recoverable errors include `_meta["ripseek/recovery"]` |

These are output and memory-safety bounds, not a full sandbox. `--hidden`, `--no-ignore`, and `--follow` deliberately widen the scan; `--follow` can traverse outside the search root, and memory-mapped scans assume files are not truncated or rewritten concurrently (the same caveat as other mmap-based grep tools). Scope roots and options deliberately, especially when an agent chooses them.

`ripseek` is also not a secret scanner or output sanitizer: it will faithfully display whatever text matches, including secrets or terminal escape sequences from untrusted files. Use safe log viewers for untrusted content and avoid printing sensitive matches into shared logs.

## Supply-chain and CI checks

Workflows under `.github/workflows/` guard the repository:

- **`ci.yml`** runs on pushes and pull requests to `master` (site-only, README, `CHANGELOG.md`, `BENCHMARKS.md`, benchmark-output-only, and `netlify.toml` changes are ignored) and on manual dispatch. It calls reusable **`rust-build.yml`** for `cargo test --all-features` and release builds on Windows, macOS Apple Silicon, and Linux with Cargo caching, and separately runs the Python release-script unit tests (`python3 -m unittest discover -s scripts/tests -v`) and `python3 scripts/version.py check`.
- **`packaging.yml`** runs `scripts/release_packaging.py validate` (structural checks and cross-manifest version consistency for Scoop, Homebrew, and Winget) plus the packaging unit tests.
- **`site.yml`** typechecks and builds the Astro site from the Node version pinned in `site/.nvmrc` with npm caching keyed by the committed `site/package-lock.json`, runs `scripts/check_site_links.py --dist site/dist` to verify internal links/anchors and reject U+FFFD replacement characters, uploads `site/dist`, and runs advisory non-blocking Lighthouse CI (`continue-on-error`, warn-level assertions in `lighthouserc.json`).
- **`security.yml`** runs on pushes to `master`, `v*` tags, pull requests, weekly on Monday at 06:00 UTC, and on manual dispatch (site-only, README, `CHANGELOG.md`, `BENCHMARKS.md`, `bench-results/`, and `netlify.toml` changes are ignored):
  - **`dependency-audit`** regenerates the lockfile and runs `cargo audit` against the RustSec advisory database.
  - **`static-security-scan`** validates version metadata (`scripts/version.py check`, plus `--release --tag` on tags), runs `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`, and runs a static Python scan over `src`, `tests`, `benches`, and `.github`.
- **`release.yml`** is tag-only (`v*`) plus manual dispatch. It validates version metadata and packaging manifests, calls `rust-build.yml`, publishes to `crates.io` and the Official MCP Registry on tags (idempotently skipping versions that already exist), and calls reusable **`release-publish.yml`** to create the GitHub Release with raw and archived binaries, generate `git-cliff` notes, render/validate/commit `packaging/scoop/ripseek.json`, `packaging/homebrew/ripseek.rb`, and `packaging/winget/*.yaml` to `master`, and sync the Homebrew tap when `TAP_GITHUB_TOKEN` or `GH_PAT` is configured. **`winget.yml`** runs afterward, preflights `WINGET_TOKEN`, the upstream `microsoft/winget-pkgs` package directory, the configured fork, and the published `ripseek.exe` asset, and skips with warnings instead of failing when prerequisites are missing.
- **`release-prep.yml`** (manual dispatch) runs `scripts/release_prep.py` to group Conventional Commits and update release metadata/docs/changelog, validates the prepared metadata and manifests, and opens or updates a reviewable `release-prep/vX.Y.Z` PR using `RELEASE_PREP_TOKEN` (fallback `github.token`).
- **`.github/workflows/benchmark.yml`** is manual-only, runs one OS at a time on fresh runners with Cargo caching and an optional fanout `baseline_ref`, and its merge job auto-commits only `BENCHMARKS.md` and `site/src/data/benchmarks.json` using `GITHUB_TOKEN`; that push is ignored by CI/security and does not re-run Rust builds or scans.
- **`triage.yml`**, **`stale.yml`**, and **`welcome.yml`** handle GitHub App–based issue triage (labels and native Issue Type via `APP_ID`/`APP_PRIVATE_KEY`), stale issue/PR housekeeping, and first-contributor guidance (with a repository Actions event policy allowing `pull_request_target` only for `welcome.yml` and a Dependabot skip), and **`.github/dependabot.yml`** checks GitHub Actions, Cargo, and npm dependencies weekly.

The static scan checks for:

- No root `build.rs` (arbitrary compile-time execution).
- HTTP/TLS usage is limited to `src/tools/update/transport.rs`, shared only by the updater and explicit grammar-pack install/update downloads. Unrelated network crates and raw socket APIs are rejected by the scan.
- `tokio` usage is restricted to `src/mcp/` (the scan rejects `tokio::`/`use tokio` outside that module); `rmcp` features are minimal (`base64`, `macros`, `server`, `transport-io`).
- No Trojan Source bidirectional control characters and no accidental hardcoded secret patterns.
- `include_bytes!` is prohibited in source. `Command::new` is allowlisted only for local `git` reads (`src/tools/git.rs` and changed-impact diffing in `src/index/impact.rs`), `err`, edit hooks, and the fixed `powershell.exe` cleanup helper in the Windows updater.
- The reviewed `unsafe` allowlist covers memory maps, validated archived index access, `libloading`/`Language::from_raw` loading of installed grammar packs in `src/lang.rs`, and the Windows updater's `MoveFileExW`/`GetSystemDirectoryW` calls. The scanner also exempts the word `unsafe` in the generated outline regex literal and comments.

## Hardening checklist for agents and CI

1. **Pin and verify.** Install from a tagged release or a reviewed checkout, and record `ripseek --version` in build logs.
2. **Scope scans.** Prefer a project subdirectory over broad roots; avoid combining `--hidden --no-ignore --follow` unless auditing deliberately. Use `--max-filesize` for generated trees.
3. **Bound output.** Use `-a` with `-m` or `--max-tokens`, and `-j` on shared runners.
4. **Treat `edit` as a code review event.** Inspect the printed unified diff and any stderr syntax warnings, then run tests. Keep edit batches small enough to review.
5. **Treat `err` as command execution.** Grant agents only commands they should already be allowed to run; never interpolate untrusted text into the command after `--`.
6. **Parse structured output.** Read JSONL with a real JSON parser and remember that zero matches exits `0`; do not rely on grep-style exit `1`. Expect stats and warnings on stderr.
7. **Scope MCP servers.** Launch `ripseek serve --mcp --root <repo>` with one repository per process and an explicit root; remember that `edit`, `undo`, `index`, `memory`, and explicit `read` sessions write the same files as their CLI equivalents (including `index.stamp`/`index.meta`, `--loc-refresh`, and seeding a missing `loc-v1.json` on a cached LOC read), while implicit MCP `delta: true` read state stays in memory per connection. MCP tool paths cannot leave the root. Treat `_meta["ripseek/recovery"]` suggestions and `next_call` as advisory and verify arguments before retrying.
8. **Re-audit dependency changes.** Any new crate must pass `cargo audit`, Clippy, and the static scan; update this page and the allowlist only with explicit review. `tokio`/`rmcp` are approved only for the local `stdio` MCP server under `src/mcp/`.

## Reporting vulnerabilities

If you find a security issue, report it privately to the maintainers — for example through GitHub's private vulnerability reporting on [vinit-s-shinde/ripseek](https://github.com/vinit-s-shinde/ripseek) — rather than opening a public issue with exploit details. Include the `ripseek --version` output, platform, minimal reproduction, and potential impact. See [Contributing & Development](/docs/contributing/) for the normal development workflow and [Design Decisions](/docs/design-decisions/) for the rationale behind these constraints.
