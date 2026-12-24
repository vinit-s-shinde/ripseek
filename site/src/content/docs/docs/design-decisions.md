---
title: Design Decisions
description: Architecture decision records for ripseek — why it is offline with zero required config, parallel with deterministic sorting, byte-oriented and memory-mapped, agent-first, tree-sitter powered, atomically edited, and reproducibly benchmarked.
---

This page records the main design choices behind `ripseek` and the trade-offs each one accepts. It complements [How It Works](/docs/how-it-works/), which describes the mechanics; here the focus is on **why** the mechanics look this way.

## 1. Single binary, zero configuration, offline by design

**Decision:** Ship one native binary with zero required global config. Search, editing and MCP run offline. The CLI-only updater connects to official release endpoints when explicitly invoked. Optional repo-local state under `.ripseek/` is used by the workflows that opt in. The async runtime (`tokio`) exists only inside `src/mcp/` for the local MCP `stdio` transport.

**Why:** Agents and CI need deterministic tool calls that work in air-gapped containers without onboarding. Confining HTTP and TLS to the updater lets normal commands work without network access.

**Trade-off:** There are no user preferences or project overrides; discoverability relies on `--help` and this documentation. Common choices must be passed explicitly on each invocation (or baked into agent instructions). Users who opt into `.ripseek/index.bin`, facts, hooks, undo, or read sessions get explicit repo-local state to manage or ignore via `.gitignore`.

## 2. Parallel traversal with a bounded queue and per-file atomic output

**Decision:** Walk files in parallel across logical CPUs, buffer hits per file, send file batches through a bounded `sync_channel` of capacity `max(4 × workers, 8)`, and let a single consumer thread render to stdout. File-mode hits and stats are only committed after a file is fully classified.

**Why:** Throughput scales with cores, while bounded buffering keeps memory flat on full-drive scans. Per-file batches prevent parallel context groups from interleaving and let binary detection discard a file's results without leaking partial records.

**Trade-off:** Output order in parallel mode is nondeterministic, because files finish in whatever order the OS and workers complete them. Scripts that need stable ordering must use `--sort` or sort the JSONL output themselves. `-j` controls concurrency, but there is no priority scheduling.

## 3. `--sort` is deliberately single-threaded

**Decision:** `--sort` forces one worker thread, collects all hits, sorts by path and line, and then renders. It ignores `-j`.

**Why:** Deterministic output requires global ordering, which requires collecting everything before emitting anything. Running workers in parallel would only add coordination overhead and memory churn without changing the result. A single worker also makes result collection and truncation predictable.

**Trade-off:** `--sort` gives up multi-core throughput and early worker shutdown for `--max-tokens`. A token budget still truncates rendered output, but the scan has already completed, so the budget cannot save scanning work in sorted mode.

## 4. Byte-oriented matching on the hot path

**Decision:** Compile regexes as `regex::bytes::Regex`. Use `memchr`/`memmem` for literal matching (SIMD-backed). Smart-case is the default. Content output validates UTF-8, while count and list modes scan bytes directly.

**Why:** Most searches are literal identifiers or simple regexes over bytes; avoiding UTF-8 decoding and per-line `String` allocation in count/list modes removes the most expensive work. `memchr`/`memmem` literal scans are faster than running a regex engine for `-F`. Smart-case matches user expectations without requiring `-i` on every lowercase query, while uppercase letters opt into case sensitivity.

**Trade-off:** Content searches skip files containing NUL bytes or invalid UTF-8 because they cannot be rendered as UTF-8 text lines; non-UTF-8 files are still searchable with count/list modes where binary bytes are permitted. Non-ASCII case-insensitive literals fall back to a Unicode-aware byte regex instead of the fastest ASCII path. Line-oriented scanning means patterns cannot match across newlines.

## 5. Automatic mmap above 64 KiB with buffered fallback

**Decision:** `searcher.rs` maps files at or above 64 KiB with `memmap2`; smaller files use reusable `BufReader` buffers. If mapping fails, it falls back to buffered reads. Each worker reuses a scratch line buffer that grows to its largest line. `read.rs` similarly memory-maps non-empty files with a buffered fallback.

**Why:** Large files benefit from zero-copy scanning and OS page-cache behavior, while small files avoid mmap setup overhead. Reusing buffers keeps per-file allocation low across threads; newline positions are found with `memchr`.

**Trade-off:** Memory-mapped scanning assumes the file is not truncated or rewritten concurrently; changing a mapped file can produce undefined reads, the same caveat as other mmap-based grep tools. The 64 KiB threshold is a heuristic, not tuned per filesystem.

## 6. Agent-first output with hard, estimated budgets

**Decision:** `-a` (`--agent`) trims surrounding whitespace, omits the timing footer, defaults `--max-results` to 100, and shortens display lines over 200 characters to a 200-character window centered on the first match with `...` markers. `--max-tokens` estimates `ceil((chars + 1) / 4)` per rendered record, emits only complete records, and signals workers to stop when the budget is reached. JSON output is never truncated, though `-a --json` still uses the agent default cap.

**Why:** Agent context windows are finite and expensive. Minified bundles, lockfiles, and long lines can otherwise flood context with irrelevant text. A token budget that stops scanning also saves CPU and I/O, not just output size. Refusing to split records keeps JSONL valid and line-oriented output parseable.

**Trade-off:** Four characters per token is an estimate, not a model tokenizer; actual token counts differ. The footer is suppressed whenever `--max-tokens` is set so the budget is never exceeded by a summary line. The 200-character window is fixed and intentionally simple. Sorted mode cannot stop scanning early, as noted above. The human and JSON renderers differ: JSON retains full source lines for tools, while `-a` optimizes for model context.

## 7. `--outline` (regex) and `map` (tree-sitter) are separate features

**Decision:** `--outline` adds a lightweight, line-anchored regex filter that selects definition-looking lines and can be AND-ed with a user pattern. `ripseek map` is a separate subcommand that parses supported source files with tree-sitter and emits imports, types, and signatures with bodies stripped.

**Why:** Filtering search results for `fn`/`class`/`def` lines is cheap and useful during ordinary searches; it needs no parser startup and works for any language that follows common declaration syntax. `map` answers a different question — a structural outline of a repository before reading bodies — and needs real syntax trees to strip function bodies, collapse signatures, and handle `export` wrappers, Java records, and method contexts accurately. Keeping them separate avoids slowing down every search with parsing and avoids pretending a regex can build an AST.

**Trade-off:** `--outline` only recognizes line-leading declarations matching its built-in pattern and modifiers; unusual syntax or multiline declarations can be missed. `map` only covers eleven tree-sitter grammar variants and is outline-level, not a symbol or reference index. Users must know which tool fits the question; the docs steer “quick definition filter during search” to `--outline` and “structural overview” to `map`.

## 8. Tree-sitter coverage, signature normalization, and hard skips

**Decision:** Support eleven grammar variants across ten language families (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP) through a shared `syntax.rs` registry reused by `map` and `edit`. The release profile uses `opt-level = 3`, LTO, one codegen unit, and stripping, with `opt-level = "z"` overrides for the tree-sitter grammar packages. `map` hard-skips `.git`, `target`, `node_modules`, `build`, and `.gradle` below the root, reports `.toml`/`.json`/`.md`/`.astro` as `supported: false` with a line count, and omits other extensions. Reuse one parser per worker and cap reads with `--max-filesize` (default `2M`).

**Why:** Those eleven grammar variants cover the core languages the project targets without turning the binary into a multi-hundred-grammar language server. Shared syntax logic keeps `edit` warnings consistent with `map` parse rules. Grammar crates are large relative to the handwritten CLI, so optimizing them for size keeps distribution lean while preserving main-binary speed. Reporting recognized text/config files as unsupported-but-present is more useful than silently omitting Cargo manifests and configs from a repo map. Hard-skipping dependency/build directories prevents huge generated trees from dominating map time even if ignore files are incomplete.

**Trade-off:** C++ and C# remain searchable with `-t` presets. For AST parsing, `.h` uses the C grammar. Signature extraction is syntactic and outline-level; bodies are stripped, enum variants and locals are not listed, and grammar edge cases may produce unexpected signatures. Hard skips cannot be disabled in `map`, which is intentional for safety but less flexible for unusual repository layouts.

**Local release measurement:** On Windows x86-64 with Rust 1.100.1 (GNU LLVM), the stripped release binary grew from 12,565,504 to 17,668,096 bytes (+40.6%). The original clean release build took 264.94 s. Building the expanded version with the original dependencies cached took 142.33 s, including compilation of the five new grammars and relinking. These runs used different cache states and do not establish a clean-build or GitHub Actions time delta. On the same Rust source tree, `map src --max-lines 200` took 44.40 ms before and 44.98 ms after (nine-run medians).

## 9. Batch `read` with suffix-based ranges and warn-vs-error separation

**Decision:** `ripseek read` accepts multiple files and inclusive 1-indexed line selectors in one invocation. It finds the **last** `:` and treats the suffix as a selector only if it is non-empty and consists solely of digits and `-`; otherwise the whole argument is a path. Non-empty files are memory-mapped (buffered fallback), lines are scanned lazily with `memchr`, and ranged scans stop at `END`. Out-of-range/empty conditions are warnings on stderr with exit `0`; missing/unreadable/directory/invalid targets are errors on stderr that set exit `2` while other targets still print.

**Why:** Agent loops otherwise spawn many shell reads or load whole files just to see a few lines. One process amortizes startup and lets the caller express a set of needed slices compactly. The last-colon/suffix rule keeps Windows drive paths working. Lazy scanning avoids decoding the rest of huge files for small ranges. Warnings are separated from errors so partial content remains usable, but a caller still learns that some requested slices were not available. Lossy UTF-8 and CRLF trimming match shell `str::lines` expectations without panicking on arbitrary bytes.

**Trade-off:** The suffix parser intentionally accepts only simple numeric selectors; other selector syntaxes are treated as part of the path. A valid file with a range warning still exits `0`, so wrappers must read stderr if warnings matter. Missing targets can coexist with valid output on stdout and exit `2`, requiring callers to check the exit code. The final line without a newline keeps a trailing `\r`, matching `str::lines` rather than stripping all carriage returns.

## 10. `edit`: validate everything first, replace atomically per file

**Decision:** `edit` consumes a JSON array of literal search/replace operations. It canonicalizes and groups files, applies operations in memory in input order, requires each `search` to match **exactly once** (exact bytes include overlaps), and tries a whitespace-normalized fallback only when there are zero exact matches. All errors/conflicts across the batch are collected; any problem aborts with exit `2` before any temp file or write. On success, changed supported files are checked with tree-sitter for **newly introduced** `ERROR` lines (advisory stderr warnings). Changed files are staged to same-directory hidden temp files opened with `create_new` (up to 100 retries), written with `write_all`, `flush`, `sync_all`, and original permissions, then renamed into place. A compact unified diff is printed to stdout; large diffs use a linear fallback instead of an unbounded LCS matrix (threshold: 250,000 cells).

**Why:** Blind agent edits are the riskiest part of a coding loop. Literal, uniqueness-enforced matching makes ambiguous edits fail loudly instead of guessing, while the whitespace fallback handles benign formatting differences (including line-break changes) without weakening uniqueness. Validating the whole batch before writing means schema errors and conflicts never leave a half-applied change. Same-directory temp files enable atomic rename on the same volume; `create_new` avoids clobbering concurrent temp files; syncing before rename protects against partially written replacements. Newly-introduced-only syntax warnings avoid nagging about pre-existing errors while still catching obvious breakage. Unified diff output gives humans and agents an immediate review surface without forcing them to read full files.

**Trade-off:** This is not a regex editor, fuzzy replacer, or type-aware refactoring; repeated or ambiguous text fails and must be made more specific. A syntax warning does not block a write and tree-sitter parses only supported extensions, so compiler/tests remain the source of truth. The design provides all-or-nothing validation and per-file atomic replacement, not a multi-file crash transaction: if an OS rename fails mid-commit, earlier renames are already in place while remaining temp files are cleaned up. Only file contents are synced, not the parent directory. Very large diffs intentionally show less precise all-removals-then-all-additions output to keep memory bounded.

## 11. `err` is a transparent, heuristic wrapper

**Decision:** `ripseek err -- <COMMAND>...` runs the explicit command with `stdin` null, captures stdout/stderr concurrently, merges chunks, strips ANSI escapes and progress/noise lines, drops warning blocks unless `--warnings` is passed, anchors actionable errors with two lines of context, deduplicates, and prints the result to stdout while returning the child's exit code (Unix signals map to `128 + signal`). If no anchors are recognized, it falls back to cleaned, deduplicated output. Spawn failure or empty command exits `2`.

**Why:** Build tools emit color codes, progress bars, download chatter, and repeated warnings around a small set of real errors. Agents and CI logs waste context and attention on noise. Passing through the child's exit code lets `err` replace the original command in scripts without changing failure semantics. Null stdin prevents commands from blocking forever waiting for input that an agent cannot provide. The byte-fast `memchr` ANSI check avoids allocating when output is already clean.

**Trade-off:** Filtering is pattern-based and may hide lines that do not match known anchors, misclassify unusual output, or remove warning blocks a user wanted (use `--warnings`). Interactive tools requiring stdin cannot run. `err` is not a sandbox: the child inherits your environment, working directory, and privileges and may write files. The whole output is captured in memory before filtering; it is designed for build/test logs, not unbounded streams.

## 12. Output streams and exit-code conventions

**Decision:** stdout carries only command data (lines, paths, diffs, JSONL, filtered `err` output). Diagnostics, warnings, errors, `--stats`, and edit syntax warnings go to stderr. Search exits `0` even with zero matches. Validation, target, conflict, and fatal I/O errors exit `2`. `err` returns the wrapped command's status. JSONL is one standalone object per line with no array wrapper or footer. The library offers `ripseek::execute` (returns the process exit code) and `ripseek::run` (maps non-zero statuses to errors).

**Why:** Clean stream separation lets pipelines parse stdout without filtering log noise, and `--stats` can augment human runs without corrupting JSONL. Exit `2` for errors distinguishes “completed with zero matches” from “the request was invalid or failed,” which is more useful for agents than grep's “no match = exit 1” convention. Returning child status from `err` preserves CI semantics. The two library entry points serve callers that need the exact status (`execute`) versus those that prefer `Result<(), String>` (`run`).

**Trade-off:** Users accustomed to `grep` exiting `1` on no match must adapt: scripts should inspect output or JSON records rather than checking for exit `1`. Exit `2` is also used by Clap for argument errors, so wrappers should not assume every `2` means the same failure without reading stderr. `err` can return any OS exit code, so callers must not hard-code only `0`/`1`/`2`.

## 13. Reproducible benchmarks with explicit pending platforms and historical separation

**Decision:** Keep a single canonical benchmark summary in `site/src/data/benchmarks.json`, generated by `benches/benchmark.py merge` from per-OS result files, and render both `BENCHMARKS.md` and the site benchmarks page from it. Use a deterministic mixed corpus (`mixed-heavy-v1`) and a sequential (`max-parallel: 1`), manual-only 3-OS GitHub Actions workflow (`windows-latest`, `macos-latest`, `ubuntu-latest`) with Cargo caching and an optional `baseline_ref` fanout baseline (defaulting to the latest reachable `v*` tag) that runs one OS at a time on fresh VMs, merges the results, and auto-commits `BENCHMARKS.md` and the site JSON. Keep older 100,000-file measurements in `benches/legacy-benchmarks.json` under an explicit historical label. Never hand-edit generated benchmark outputs.

**Why:** Copy-pasted benchmark tables drift between README, Markdown, and site. A single JSON source plus typed wrapper guarantees the published numbers and UI agree. The mixed corpus covers realistic repository complexity (sources, configs, ignored dependencies, generated/minified files, binaries, deep nesting) rather than only small synthetic files. Explicit pending rows prevent unmeasured platforms from being silently omitted or invented; the merge job produces one report from all OS artifacts. The legacy dataset preserves history without inviting false comparisons against the new corpus.

**Trade-off:** Published benchmark tables update only when a maintainer manually dispatches the 3-OS workflow; the merge job auto-commits the new `BENCHMARKS.md` and site JSON, so refreshing numbers is a deliberate CI action rather than a per-push or per-tag side effect. The sequential 3-OS workflow takes CI time and the corpus generation/storage adds runtime. The generated Markdown embeds a generation timestamp, so merge output changes at least that line on each run. Benchmark comparisons are only meaningful on the same corpus, flags, and machine class; OS built-ins are not ignore-aware, so `--no-ignore` is shown for like-for-like context.

## 14. Security and CI guardrails are part of the build

**Decision:** Enforce a warning-free Clippy build, weekly `cargo audit` against RustSec, and a static scan forbidding `build.rs`, banned network/HTTP crates, network APIs and `include_bytes!` in `src/`, `Command::new` outside `src/index/impact.rs`, `src/tools/err.rs`, `src/tools/git.rs`, and `src/tools/hooks.rs`, `tokio` usage outside `src/mcp/`, unapproved `unsafe`, accidental secret patterns, and Trojan Source bidirectional control characters. Allowlist only the reviewed `unsafe` sites (`MmapOptions::map` in `searcher.rs`/`read.rs`/`index/store.rs`, `rkyv::access_unchecked` in `index/store.rs` after full load validation, and the outline regex literal in `matcher.rs`).

**Why:** The project's value proposition depends on being safe to put in agent loops and CI. Most of its trust comes from absence of capabilities (no network, no config, minimal deps), which is easy to erode accidentally through a new dependency or helper. Automated checks turn those architectural promises into something reviewers can verify on every pull request and weekly thereafter.

**Trade-off:** The static scan is pattern-based and can produce false positives (for example a comment mentioning a banned API); allowlist maintenance and occasional documentation updates are required. Banned crates limit implementation options, and Clippy strictness adds contributor friction, but both are intentional for a security-sensitive developer tool.

## 15. Static documentation site with shared data

**Decision:** Build the docs site with Astro + Starlight under `site/`, consuming the same `site/src/data/benchmarks.json` and `site/src/data/releases.ts` used to generate reports and release pages. Keep the sidebar explicit in `site/astro.config.mjs`, use reusable components (`BenchmarkTable.astro`, `StatsFeature.astro`), and serve a static build (also configured for Netlify in `netlify.toml`).

**Why:** A static site needs no backend, fits the offline/lightweight ethos of the CLI, and can embed structured benchmark data with typed wrappers rather than duplicating prose tables. Starlight provides docs navigation, search indexing, and theming out of the box while preserving the project's custom visual palette.

**Trade-off:** Contributors need Node.js/npm to verify site changes and must remember to add new docs pages to the sidebar explicitly; a page without a sidebar entry still builds as a route but is not discoverable in navigation. The site build output and `node_modules` must stay out of commits (ignored via `.gitignore`).

## 16. Native MCP server behind a single async boundary

**Decision:** Ship `ripseek serve --mcp [--root PATH]` as a separate `src/mcp/` module using `rmcp` with minimal features (`base64`, `macros`, `server`, `transport-io`) and a 2-worker Tokio runtime only for newline-delimited JSON-RPC `stdio`. Bridge every CPU-bound operation to a dedicated `rayon` pool through `tokio::sync::oneshot`. Expose 13 typed tools (`search`, `read`, `map`, `sym`, `edit`, `impact`, `pack`, `index`, `diff`, `blame`, `memory`, `report`, `undo`), confine all paths to the canonical `--root`, load `.ripseek/index.bin` lazily once into an `RwLock`-guarded `Arc<MappedIndex>` cache, return expected misses as `CallToolResult::error`, and reserve protocol errors for infrastructure failures. Embed workflow instructions (including the exact safe bug-reporting rule) in the `initialize` response.

**Why:** MCP hosts launch one long-lived server process and issue many small tool calls; re-launching `ripseek` and revalidating the `mmap` index on every call wastes startup time and memory. Keeping Tokio strictly at the transport edge preserves synchronous CLI engines and prevents async executor threads from blocking on file I/O, tree-sitter, diffusion, or packing. Typed `Deserialize + JsonSchema` parameters give clients accurate schemas and make bad input a correctable tool-level error rather than a transport failure. Canonical root confinement prevents a tool call from reading or editing outside the workspace even via `..` or symlinks, and capturing warnings/facts/stats into tool output keeps `stdout` reserved for JSON-RPC.

**Trade-off:** `tokio`, `rmcp`, `rayon`, `serde`, and `schemars` enlarge the dependency tree and binary slightly, so the security workflow restricts Tokio to `src/mcp/` and keeps the `rmcp` feature set minimal. The server is stdio-only, single-root, and does not expose `err` or `setup`; `impact`/`pack` require an explicit `index` build instead of auto-building on first use. The warm index mapping has the same stable-file mmap caveat as the CLI and is invalidated on `index` builds.

## Summary of guiding principles

- **Deterministic where it matters, parallel where it pays:** bounded queues and per-file atomic output by default; explicit single-threaded `--sort` when reproducibility is required.
- **Bytes first, text when needed:** avoid decoding and allocation on hot paths; validate UTF-8 only where text must be rendered.
- **Bounds everywhere:** result caps, per-file caps, token budgets, file-size limits, bounded channels, capped diff matrices, and size-checked reads.
- **Fail loudly before writing:** `edit` validates the entire batch before staging; read warnings are separated from errors; search zero matches is a successful run.
- **Offline with zero required config:** no network, no telemetry, no daemons, no hidden cache; only explicit repo-local `.ripseek/` state (`index.bin`, `hooks.json`, `facts.json`, `sessions/`, `undo/`) and the in-memory MCP index mapping.
- **One async boundary:** `tokio` stays inside `src/mcp/` for local `stdio`; CPU work runs on `rayon`, and CLI commands remain synchronous.
- **Evidence over claims:** benchmarks come from a reproducible harness with explicit methodology and pending-platform honesty; historical data stays clearly historical.

See [Security & Trust Model](/docs/security/) for how these decisions are enforced, [Comparison & When to Use ripseek](/docs/comparison/) for how they relate to IDEs and ripgrep, and [Contributing & Development](/docs/contributing/) for the checks that protect them.
