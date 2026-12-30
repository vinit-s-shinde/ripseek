---
title: How It Works
description: Under the hood of ripseek — parallel ignore-aware traversal, memchr and memmap2 zero-copy scanning, tree-sitter parsing with built-in and optional grammars, call-graph index/blast radius/packing, atomic rename edits, LOC reports, self-update, error condensing, and bounded output.
---

`ripseek` is built around a small set of design invariants: do byte-level work on the hot path, keep memory bounded, and make agent output compact and predictable. The crate is also a library — `ripseek::execute(Cli)` returns the process exit code (preserving the wrapped command's status for `err`) and `ripseek::run(Cli)` maps any non-zero status to an error.

## Architecture at a glance

| Module | Responsibility |
| --- | --- |
| `main.rs` | Thin entrypoint: parse Clap arguments, call `ripseek::execute`, exit with its status, and map errors to stderr plus exit code `2`. |
| `cli.rs` | Clap flags, subcommands (`map`, `read`, `edit`, `err`, `index`, `impact`, `test`, `pack`, `memory`, `undo`, `report`, `sym`, `diff`, `blame`, `setup`, `lang`, `update`, `serve`), size/thread/depth/token/diffusion parsers, language presets. |
| `lib.rs` | Orchestration and public API: subcommand dispatch (including `serve`/MCP), shared `SearchRequest`/`search_text` engine entrypoint, matcher construction, outline/path inference, mode selection, sorted-walk/worker/queue/stop setup, main-thread rendering, stats, and zero-match diagnostics. |
| `matcher.rs` | `regex::bytes` regexes, `memchr`/`memmem` literal matching, smart-case detection, outline matching. |
| `walker.rs` | Parallel `ignore` traversal with `.gitignore`/`.ignore` support, globs, hidden and symlink handling. |
| `searcher.rs` | Byte-level scanning, automatic mmap fast path, reusable per-worker buffers, binary/UTF-8 checks, caps, stats. |
| `output.rs` | Human, agent (`-a`), and JSONL (`--json`) formatters, token budgets, minified-line truncation, stderr stats. |
| `syntax.rs` | Shared tree-sitter grammar registry (eleven built-in variants across ten language families plus installed optional packs), parsing, signature normalization, syntax-error detection. |
| `map.rs` | Parallel structural walker with per-worker parsers, hard-skip directories, `--max-filesize` cap, full text tree plus outline rendering, JSONL renderer, and fresh-index symbol reuse. |
| `read.rs` | Batch target/range parser, memory-mapped or buffered reading, lazy `memchr` line scanning, human/JSONL output. |
| `edit.rs` | Edit JSON parsing, uniqueness validation, whitespace fallback, conflict reporting, syntax warnings, atomic temp-file writes, guarded diffs. |
| `err.rs` | Child-process capture, byte-based ANSI stripping, noise/warning filtering, error grouping, exit-code passthrough. |
| `index/` | Incremental schema-v4 `rkyv` index build/schema/CSR extract (lexical owners, qualified names, reference spans, edge evidence, sorted symbol-name/file-name/stem postings), validated mmap store, build/health diagnostics, exact-name and qualified graph resolution, `hk-relax` diffusion, impact reports (including changed-diff aggregation), and token-budgeted `pack` with bounded zero-index disk fallback. |
| `tools/` | `read` sessions/facts, linked-test selection/execution (`test`), atomic `edit` with checkpoints/hooks/rollback, `undo`, `memory`, `report`, read-only `git diff`/`blame`, standalone `update`, and `setup`. |
| `loc.rs` | Parallel physical-line counts by extension for `index --loc`/`-c --loc`, plus opt-in `.ripseek/loc-v1.json` snapshots with validation, live-scan fallback, missing-snapshot seeding, and explicit refresh. |
| `lang.rs` | User-scoped optional native grammar packs: offline `list`/`info`/`remove`/trusted-catalog `add`, HTTPS `install`/`update` verification, lazy loading and lookup refresh. |
| `tools/update/transport.rs` | The only HTTP/TLS module (`ureq` + Rustls), shared by the updater and explicit grammar-pack downloads with an official-host allowlist. |
| `mcp/mod.rs` | `serve --mcp` entrypoint: validates `--mcp`, canonicalizes `--root`, switches the process directory to the root, starts a 2-worker Tokio runtime, and serves `rmcp` over stdio until EOF. |
| `mcp/server.rs` | `RipseekServer` + `ToolRouter`: 13 tool handlers, MCP annotations, `initialize` instructions, captured text output, structured `ripseek/recovery` metadata, and tool-level vs protocol error mapping. |
| `mcp/bridge.rs` | `CpuBridge`: sends closures to a dedicated `rayon` pool and awaits completion via a `tokio::sync::oneshot` channel, bounds analysis concurrency with reserved capacity for lightweight `read`/`memory`/`report` work, and propagates read-only cancellation checkpoints. |
| `mcp/cache.rs` | `IndexCache`: per-workspace generation cache of validated `Arc<MappedIndex>` stamped by file size, timestamps, and Unix `(dev, ino)`, sharing one validation per generation through a `OnceLock`, with outside-lock reloads, transient retry attempts, `get_warm`, and explicit invalidation. |
| `mcp/paths.rs` | `Workspace`: canonical root, lexical normalization, nearest-ancestor/symlink escape checks, normalized `/`-separated root-relative path output. |
| `mcp/params.rs` | Typed `Deserialize + JsonSchema` tool parameter structs, defaults, validation, and schema-derived argument recovery hints. |
| `mcp/instructions.rs` | Embedded server instructions plus the exact safe bug-reporting rule verified by tests. |

## Search pipeline

A flat search (`ripseek [OPTIONS] [PATTERN] [PATH]`) runs through these stages:

1. **Parse and resolve.** Clap parses search flags and rejects conflicts (`-f`, `-l`, `-c`, `--files-without-match` are mutually exclusive; `-i` conflicts with `-s`; `--outline` conflicts with `-f`; `--explain-no-match` requires `--json` or `--agent` and conflicts with flat `--loc`). Search flags cannot be combined with subcommands. Clap errors can add an advisory `Hint:` line on stderr for one-edit-away flags/subcommands, missing required arguments, conflicts, invalid enum values, and invalid typed values.
2. **Infer the root for `--outline`.** When `--outline` has no explicit `PATH` and the lone positional argument names an existing file or directory, that argument becomes the search root and the pattern becomes empty. So `ripseek -a --outline src` maps `src`, while `ripseek -a --outline Session src` searches `src` for outlines matching `Session`.
3. **Build the matcher.** Fixed strings use the literal engine; everything else compiles through `regex::bytes::RegexBuilder`. Invalid regexes fail with a diagnostic, a correction hint, and exit code `2`.
4. **Configure the walker.** Globs, type/extension filters, hidden/ignored overrides, symlink following, and file-size limits are applied before scanning. With `--explain-no-match`, missing/non-directory roots are rejected up front and traversal read failures are tracked.
5. **Run workers.** Parallel traversal scans candidates; complete per-file hit batches pass through an `mpsc::sync_channel` with capacity `worker_threads.clamp(1, 8)` (1–8 batches). `worker_threads` is `1` when a sorted walk needs deterministic traversal, otherwise the requested/default thread count. Inside `thread::scope`, a producer thread runs the walk while the main thread consumes batches; there is no dedicated output thread.
6. **Render.** `--sort`, `--shape`, and `--dedup` collect all hits before post-processing and rendering; otherwise the main thread renders each arriving batch and enforces result/token budgets. When the token budget stops output, the main thread sets the shared stop flag and drops the receiver, waking workers blocked on a full queue. After a zero-match scan, `--explain-no-match` emits its structured record unless suppressed by a deliberate zero cap or an exhausted token budget. Stats, if requested, are printed to stderr after the scan.
7. **Exit.** A completed search exits `0` — including zero matches and an `--explain-no-match` zero-result record. Validation, regex/glob errors, diagnostics-enabled unreadable traversal entries, missing diagnostic roots, and output failures exit `2`.

### Parallel `ignore` traversal

- `walker.rs` wraps the `ignore` crate's `WalkBuilder`. `.gitignore`, `.ignore`, global git excludes, parent ignore files, and git excludes are respected by default; hidden files and directories are skipped.
- `--hidden` includes hidden entries; `--no-ignore` disables `.ignore`/`.gitignore` filtering; `--follow` enables symlink traversal (with `ignore`'s loop detection). The overrides are independent.
- `-g, --glob` builds a rooted `OverrideBuilder`. Includes and `!` exclusions are repeatable. On Windows the override matcher is case-insensitive to match the filesystem.
- `-e, --ext` filters against the lowercased file extension (a leading `.` is stripped). `-t, --type` resolves to a list of extensions; repeated `-t` presets are unioned. When both `-e` and `-t` are present, both must pass. Presets are extension-based, not content-based.
- `--max-filesize` skips files whose metadata length exceeds the parsed size before reading. Sizes accept binary suffixes `B`, `K`, `M`, `G` (case-insensitive, plus `KiB`/`MiB`/`GiB`/`KB`/`MB`/`GB`; no decimals).
- Workers default to logical CPUs (`-j` overrides; zero is rejected). `--sort` forces a single worker only when deterministic traversal matters: a finite result cap (`max_results != usize::MAX`, including `-a`'s default `100`), `--follow`, a symlink search root, or multiple overlapping roots whose normalized spellings can compare equal. An uncapped sorted search otherwise scans in parallel and sorts the collected hits afterward.
- `--follow` can leave the search root through links; combined with `--hidden` and `--no-ignore`, scope paths deliberately.
- File-name mode (`-f`) matches `path.to_string_lossy()` against the same matcher instead of opening files.
- With `--explain-no-match`, roots are checked for existence/directory type before scanning, and unreadable traversal entries turn the completed query into a diagnostics error instead of a misleading zero-match record.

### `memchr` + `memmap2` scanning

- **Bytes on the hot path.** Regexes compile as `regex::bytes::Regex`; `-F` builds a literal matcher. Case-sensitive literals use `memchr::memmem::Finder` (SIMD-backed substring search). ASCII case-insensitive literals scan for either case of the first byte with `memchr`/`memchr2` and then compare candidate windows with `eq_ignore_ascii_case`. Non-ASCII case-insensitive literals fall back to an escaped, case-insensitive byte regex.
- **Smart-case by default.** With neither `-i` nor `-s`, a pattern with no unescaped uppercase literal searches case-insensitively; any unescaped uppercase character makes it case-sensitive. Escape pairs (`\S`, `\\`, `\n`) are skipped during detection. `-F` checks uppercase characters directly in the literal. `-i` and `-s` explicitly override the heuristic and conflict with each other.
- **Automatic mmap above 64 KiB.** `searcher.rs` maps files at or above `MMAP_THRESHOLD` (64 KiB) with `memmap2` and falls back to buffered I/O if mapping fails. Smaller files use a reusable `BufReader` buffer. Newline positions are located with `memchr`.
- **Reusable worker state.** Each worker owns a `Scratch` line buffer that grows to the largest line seen and is reused across files. Count, `-l`, and `--files-without-match` scans never allocate a `String` per line. Content mode validates each matching file as UTF-8 and skips NUL-containing binaries; count/list modes can scan arbitrary bytes and skip NUL binaries detected along the way.
- **Per-file atomic output.** Hits and stats for one file accumulate before being committed. Binary detection can discard the file's output without partial records leaking, and parallel context groups never interleave.
- **Early exits.** `-l` stops a file at the first match; `--files-without-match` stops at the first match and reports the file only if none was found; `--max-count N` stops scanning a file after `N` matching lines (content/count modes; `0` suppresses results); `--max-results` claims a slot through a shared atomic counter. Context lines never consume result slots, and after-context following the final match is still emitted.
- **Bounded queue and streaming.** Workers send complete per-file batches through an `mpsc::sync_channel` whose capacity is `worker_threads.clamp(1, 8)` (1–8 batches), keeping memory flat under backpressure. Ordinary CLI search streams those batches to buffered stdout on the main thread inside `thread::scope`; there is no dedicated consumer/output thread. MCP and library callers capture the rendered string instead.
- **Sorted and collecting modes.** `--sort`, `--shape`, and `--dedup` collect all hits during the walk (`collect_hits = sort || shape || dedup`) before sorting by path then line number, deduplicating, shaping, and rendering. An uncapped plain sorted search can scan in parallel; finite-cap or special-walk sorted searches use one worker as described above. Collecting modes cannot stop scanning early when `--max-tokens` is reached — the budget limits only rendered output after the scan.

### Output, token budgets, and stats

- **Human output (default).** Match lines use `path:line:text`; context lines use `-` separators; `--` separates disjoint context groups. A timing footer is printed unless `--agent`, `--json`, or `--max-tokens` is active:

  ```text
  2 matches found in 1.83 ms
  ```

  File modes say `N files found in X ms`; count mode says `N matches found in M files in X ms`.
- **Agent mode (`-a`).** Each line is `path:line:trimmed_text` (context lines use `-`). Surrounding whitespace is trimmed, the footer is dropped, and the result cap defaults to `100` unless `-m` is given. Any text longer than 200 characters is replaced by a window of 200 characters centered on the first match, with `...` markers on whichever ends were cut. JSON output is never truncated — it contains the full source line.
- **Token budget (`--max-tokens N`).** The renderer estimates each record as `ceil((chars + 1) / 4)` (about four characters per token including the newline). A record is written only if it fits entirely within the remaining budget; JSONL objects and lines are never split. In streaming CLI modes, once the budget is reached the renderer sets a shared stop flag that workers observe and the receiver is dropped, abandoning remaining files and waking blocked senders. Collecting modes (`--sort`, `--shape`, `--dedup`) already scanned all files, so the budget truncates only rendered output. The human footer is suppressed whenever `--max-tokens` is set so the budget is never exceeded by it.
- **JSONL (`--json`).** One standalone JSON object per line, no array wrapper, no footer. Search records are `match`/`context` (`path`, `line`, `text`, `type`), `file` (`path`, `type`), and `count` (`path`, `count`, `type`). With `--explain-no-match`, a zero-result completed search adds a `search_no_match` record (`scope`, `mode`, `pattern_mode`, `case_insensitive`, `filters`, `files_scanned`); in `--agent` output the same JSON is prefixed `search_no_match\t`. The record is omitted when matches exist, when `--max-results 0` or `--max-count 0` makes zero results deliberate, or when the token budget suppresses it. See [JSON Output & Tooling Schemas](/docs/json-schemas/).
- **Stats (`--stats`)** go to stderr so stdout/JSONL stays clean:

  ```text
  files scanned: 1931
  files matched: 412
  matching lines: 12910
  bytes searched: 66.71 MiB (69949587 bytes)
  elapsed: 133.07 ms
  ```

  Byte formatting uses binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`). Counters reflect work actually performed: an early exit (for example `-l`) stops reading at the first match, so totals can be lower than a full scan.
- **Result caps.** Content mode claims one of the `--max-results` slots per matching line; file modes (`-f`, `-l`, `--files-without-match`, `-c`) claim one per file. `-m 0` returns nothing. `--max-count` is an independent per-file cap available in content and count modes. Neither deliberate zero cap emits an `--explain-no-match` record.
- **Zero-match diagnostics.** `--explain-no-match` requires `--json` or `--agent`, conflicts with flat `--loc`, and reports only after a completed scan with zero matches and no diagnostics failure. Missing/non-directory roots fail as `invalid_path` for `paths`; unreadable traversal entries fail with `search could not read one or more entries` (`search_execution`).

## `tree-sitter` AST parsing

`syntax.rs` owns a shared registry of eleven grammar variants:

| Variant | Extensions (case-insensitive) | JSON `language` |
| --- | --- | --- |
| Rust | `.rs` | `rust` |
| Java | `.java` | `java` |
| Python | `.py`, `.pyi` | `python` |
| TypeScript | `.ts`, `.mts`, `.cts` | `typescript` |
| TSX | `.tsx` | `tsx` |
| JavaScript | `.js`, `.jsx`, `.mjs`, `.cjs` | `javascript` |
| Go | `.go` | `go` |
| C | `.c`, `.h` | `c` |
| Bash | `.sh`, `.bash` | `bash` |
| Ruby | `.rb`, `.rake`, `.gemspec` | `ruby` |
| PHP | `.php`, `.phtml` | `php` |

### `map` traversal and limits

`map.rs` walks in parallel with one reused `tree_sitter::Parser` per worker.

- **Ignore handling:** `.gitignore`, `.ignore`, global git excludes, parent ignore files, and hidden-file filtering are enabled with `require_git(false)`, so it works outside git repositories too.
- **Hard skips:** directories named `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, or `vendor` are always skipped (case-insensitively below the walk root, never the root itself), even if a custom ignore file would include them. The same hard-skip list is used by `index` builds, `sym`, and `pack`'s disk fallback; LOC live scans filter only `.git` and `.ripseek`.
- **File classification:** `LanguageId::from_path` resolves the ten built-in source language families above first, then any installed optional grammar-pack extensions (lazy-loaded parsers). If no parser handles `.toml`, `.json`, `.md`, or `.astro`, those files are reported as recognized text/config files with `supported: false` and only a line count; all other unsupported extensions are omitted.
- **Size and text checks:** `--max-filesize` (default `2M`) is checked against metadata before reading and rechecked while reading at most `limit + 1` bytes, so files that grow during the read are rejected. Files containing a NUL byte or invalid UTF-8 are skipped.
- **Symbol extraction:** the parser walks the syntax tree collecting the first matching declaration kinds. Function/method names are captured when the grammar exposes a `name` field; signatures collapse runs of whitespace to one line and strip trailing `{`, `;`, and `:` characters. For declarations with a `body` field, the signature spans from the declaration start to the body start, so function bodies are removed. Java records map to `class`. JS/TS `export` wrappers keep the `export` prefix and their `line` points at the `export` statement; `export ... from "..."` re-exports count as imports.
- **Files smaller than the cap but with no symbols** still appear as supported files with `(0 symbols)` / `"supported": true`.
- **Fresh-index reuse:** when mapping a directory with `--max-filesize` at or below the 2 MiB indexed-file cap, `map` opportunistically opens a validated fresh `.ripseek/index.bin` (using the MCP warm cache when available). Entries whose size and modification time still match the index sidecar reuse stored symbols without reparsing; stale, unindexed, or unsupported files are read from disk, and missing/invalid/stale indexes silently fall back to disk parsing. `map` never creates, updates, or repairs `.ripseek/` state.

### Symbol kinds

| Kind | Examples of grammar nodes |
| --- | --- |
| `import` | Rust `use`, Java `import`, Python `import`/`from`, JS/TS `import` and re-exports |
| `class` | Rust/JS/TS/Python classes, Java classes and records |
| `interface` | TypeScript/Java interfaces |
| `struct` | Rust structs |
| `enum` | Rust/Java/JS/TS/Python enums |
| `trait` | Rust traits |
| `impl` | Rust `impl` blocks |
| `function` | Free functions in any supported language |
| `method` | Functions/methods inside `impl`, `trait`, classes, or class bodies; Java methods/constructors; JS/TS method definitions and signatures |

### `map` rendering and prioritization

- Files are sorted by **symbol count descending**, then **modification time descending**, then **display path ascending**. Unsupported files have zero symbols and naturally sort after source files.
- **Text output:** for a non-empty non-file root, text mode first prints a `Project files:` tree of every mapped entry (only files that survived skips/classification), with directories before files alphabetically and the usual `├── ` / `└── ` / `│   ` / `    ` glyphs. A blank line and `Code structure:` heading follow, then the prioritized outline:

  ```text
  Project files:
  ├── src/
  │   └── lib.rs
  └── Cargo.toml

  Code structure:
  src/lib.rs (12 symbols)
    4 | use std::fs;
    18 | pub struct Config
    42 | pub fn run(&self) -> Result<(), String>
  ```

  JSON output, direct single-file roots, and empty roots skip the tree and print only the outline/JSON. For a supported file, the outline starts with `path (N symbols)` followed by one line per symbol; unsupported text/config files print `path (N lines)`. `--max-lines` (default `300`) counts rendered outline lines in text mode — each file header, each symbol, and each `  ... (+M more)` omission marker consumes one line — while the tree and `Code structure:` heading are not counted. `--max-lines 0` prints no outline lines (a non-empty directory root in text mode still prints the tree and heading) and zero JSON objects. `--max-per-file N` (default `0` = unlimited; alias `--max-symbols-per-file`) caps symbols per file; when it omits symbols, text appends `  ... (+M more)` if budget remains and JSON adds `symbols_omitted`/`symbols_total`. Explicit direct-file mappings ignore `--max-per-file` and show the complete outline.
- **JSON output:** one object per file, capped at `--max-lines` file objects (not symbol lines):

  ```json
  {"type":"file","path":"src/lib.rs","language":"rust","line_count":640,"supported":true,"symbols":[{"kind":"import","line":4,"signature":"use std::fs;"},{"kind":"function","line":42,"name":"run","signature":"pub fn run(&self) -> Result<(), String>"}]}
  ```

  `name` is omitted when the grammar does not provide one. `line_count` is the number of lines in the decoded file.

### Shared syntax checks for `edit`

`edit` uses the same `syntax.rs` registry. For each changed file with a supported extension, it parses the original and updated text, collects the 1-based start line of every tree-sitter `ERROR` node, and reports only lines that are new in the updated file. The warning goes to stderr and does not block the write; pre-existing syntax errors are not reported.

## Batch `read` internals

`read.rs` parses each `<TARGET>` as a path plus an optional line selector. It looks at the last `:` in the argument; if everything after it is non-empty and consists only of ASCII digits and `-`, it is treated as a range suffix:

- `path` — all lines
- `path:LINE` — a single line (1-indexed)
- `path:START-END` — inclusive range; `START` and `END` must be non-zero digits with `START <= END`

Paths that are not valid ranges (including Windows drive paths like `C:\work\file.rs`) remain whole paths unless a numeric suffix is attached. Invalid ranges, empty path parts, directories, missing files, and unreadable files are printed to stderr as errors, do not stop later targets, and make the command exit `2`.

For each readable file:

- **Loading:** empty files return an empty buffer; non-empty files are mapped with `memmap2` and fall back to a buffered full read if mapping fails. A single invocation reuses a canonical-path file cache for mapped/buffered bytes, line indexes, and revision hashes while file metadata still matches.
- **Lazy line scanning:** a `RawLines` iterator finds `\n` positions with `memchr` and yields lines on demand. For a ranged target it stops once `line.number >= END`. Only selected lines are decoded as lossy UTF-8. A trailing `\r` is removed from newline-terminated lines (CRLF); a final line without a newline keeps any trailing `\r`, matching `str::lines` semantics.
- **Human output:** blocks start with `== <raw target> ==` and lines print as `LINE | TEXT`, with a blank line between multiple file blocks.
- **JSONL output:** no headers; each selected line emits `{"type":"line","path":"<displayed path>","line":N,"text":"..."}` where `path` omits any range suffix and `type` is always `line`.
- **Range notes:** after scanning, the actual line total is compared with the request. `END` past EOF is clamped and prints `warning: ...; clamped to N`; a `START` past EOF prints `warning: ...: start line X is beyond end of file (N lines)` and emits no lines; an empty file prints a warning. Warnings do not change exit code `0`; only target errors produce exit code `2`.
- **Sessions and concurrency:** explicit `--session`/`--delta` updates serialize the full load/observe/save transaction per session ID, skip saving unchanged state, and keep session state under `.ripseek/sessions/`. Over MCP, implicit `delta: true` reads keep in-memory `SessionState` per connection instead of writing shared session files.

## Atomic `edit` internals

`edit.rs` accepts a JSON array from `--stdin` or `--patch-file PATH`. The payload must be an array of objects with string fields `file`, `search`, and `replace`. `search` must be non-empty; `replace` may be empty (useful for deletions); missing or non-string fields and malformed JSON fail with exit code `2`. An empty array is a no-op.

1. **Group by canonical path.** Each `file` is canonicalized; missing paths are collected as errors. Edits targeting the same canonical file are grouped while preserving input order, and the first display spelling is kept.
2. **Validate and apply in memory.** For each edit in order against a working copy of the file:
   - Find every exact byte occurrence of `search`, including overlapping ones. Exactly one occurrence is replaced.
   - More than one exact occurrence produces a conflict with the total count and matching line numbers.
   - With zero exact occurrences, a whitespace-normalized fallback is built by escaping literal chunks and turning each whitespace run into `\s+`. A single fallback match is replaced; zero or multiple fallback matches produce a conflict (with line numbers for multiple).
3. **All-or-nothing validation.** Missing files, unreadable files, and any conflicts are aggregated. If anything failed, `edit` prints `edit aborted (N problem(s)); no files were modified:` with every problem and exits `2` without creating temporary files or touching targets.
4. **Syntax check.** For each changed supported file, newly introduced tree-sitter `ERROR` lines are printed to stderr as `warning: <file>: edit introduced syntax error(s) at line(s) ...`. These warnings are advisory only.
5. **Staged atomic commit.** Each changed file is written to a unique same-directory temporary file (`.name.ripseek-<pid>-<nonce>.tmp`) opened with `create_new` (retried up to 100 times on collision). The write does `write_all`, `flush`, `sync_all`, and preserves the original permissions via `set_permissions`. Only after every temp file is staged are they renamed over their targets. Failures clean up staged temporary files and return an error (exit `2`). Files that end up unchanged are neither written nor diffed.
6. **Compact unified diff.** Each changed file prints `--- path`, `+++ path`, a single `@@ -oldStart,oldLen +newStart,newLen @@` hunk covering the span between common prefix and suffix, and lines prefixed with ` ` (context), `-` (removed), or `+` (added). If `oldLen * newLen` exceeds 250,000 cells, the LCS matrix is skipped and the changed block is rendered as all removals followed by all additions, keeping memory linear.

Example diff:

```diff
--- src/main.rs
+++ src/main.rs
@@ -10,1 +10,1 @@
-    old_call();
+    new_call();
```

Files are never partially rewritten: the rename makes each replacement atomic, and the in-memory validation phase ensures no target is staged until the whole batch is valid.

## Index diagnostics, timings, and qualified edges

`index` writes schema version `4` `.ripseek/index.bin`: the archived payload adds lexical owners, qualified symbol names, reference spans, and edge evidence alongside sorted symbol-name/file-name/stem postings. Qualified Rust references resolve through scoped imports and paths before bounded name fallback, and each edge carries an optional `Evidence` record (source, target, path, spelling, kind, resolution, heuristic flag, line span, and byte span). Rust package roots are derived from workspace-relative paths so nested workspace crates keep module paths and edges package-scoped, preventing identically named files and test targets across packages from cross-linking. `impact`/`impact --changed` nodes include `qualified` and `evidence`, and `pack` snippets may include both plus a representative edge line.

- **Build diagnostics:** `index --json` includes a `diagnostics` object with the archive `generation` (payload digest hex), `stamp_status`/`metadata_status` (`valid`, `missing`, `unreadable`, `invalid`, `stale`, or `failed`), `skipped_files`, `cache_reuse { metadata, hash }`, `fallback_reason`, and optional `stages` (`discover_ms`, `load_existing_ms`, `read_extract_ms`, `graph_ms`, `save_index_ms`, `save_sidecars_ms`, `total_ms`) when `--timings` is passed.
- **Health and source validation:** `index --stats` and `--check` JSON include `health` (`generation`, `stamp_status`, `metadata_status`, `archive_validation` = `"stamp"` or `"payload_digest"`, `archive_load_ms`, `metadata_load_ms`); `--check` also includes `source_validation` (`metadata_matches`, `contents_checked`, `skipped_candidates`, `walk_ms`, `validation_ms`) or `null` when no usable archive loaded.
- **Tool timings:** `--timings` on `sym`, `map`, `edit`, or search with `--shape` writes one stderr JSONL `type: "timings"` record (`tool`, `index_used`, `generation`, `stamp_status`, `metadata_status`, `fallback_reason`, `stages { open_ms, work_ms, total_ms }`, `counters { indexed_files, indexed_symbols, disk_files, disk_parses, fallbacks }`) without altering stdout. `report --timings` accepts validated timing metadata (inline JSON, `key=value`, or `@FILE`) and embeds it in JSON/Markdown drafts.
- **Rendering and perf:** `index` writes the archive header and payload separately, index traversal reuses ancestor paths, and changed-impact analysis batches its diff and symbol lookups.

## `err` internals

`err` runs the command after `--` with `stdin` set to null, captures stdout and stderr on separate reader threads, merges chunks through a channel, waits for the child, decodes output lossily as UTF-8, and renders one filtered stream to stdout.

### Exit code handling

`err` returns the child's exit code. On Unix, if the child terminated from a signal, the exit code is `128 + signal`. If the command cannot be spawned (missing executable, permission denied), `err` prints an error and exits `2`; an empty command is rejected before spawning.

### ANSI and noise filtering

- **ANSI stripping:** a fast `memchr` check for ESC byte `0x1b` returns the input unchanged (borrowed) when there are no escapes. Otherwise it removes CSI sequences (`ESC [` through the final byte in `0x40..=0x7e`), OSC sequences (`ESC ]` terminated by BEL or ST `ESC \`), and other ESC-prefixed scalar values, preserving UTF-8.
- **Carriage returns:** each `\n`-separated line keeps only the text after its last `\r` and trims trailing whitespace, so progress-bar redraws collapse to their final state.
- **Noise removal:** lines matching build/download/progress patterns are dropped. These include leading `compiling`, `checking`, `building`, `linking`, `finished`, `downloading`/`downloaded`, `fetching`/`fetched`, `extracting`/`extracted`, `unpacking`/`unpacked`, `resolving`, `updating`, `installing`, `running`, `% total` headers, `NN%` progress lines with bracket bars, long bracket bars, and braille spinner characters.

### Warning blocks and deduplication

Lines starting with `warning` or `warn` (optionally `npm warning`/`npm warn`, followed by `[`, `:`, whitespace, or end of line) begin a warning block. Unless `--warnings` is passed, the warning line and its continuation lines (indented lines or lines matching `-->`, `N |`, `|`, `=+`, `--+`, `^+`, `note:`, or `help:`, as long as they are not strong error anchors) are skipped until a blank line or a non-continuation line. Consecutive duplicate lines are collapsed, and leading/trailing blank lines are trimmed.

### Actionable anchors and grouping

Without `--warnings`, a line anchors output if it matches any of:

- `error[E<digits>]` (case-insensitive)
- `^error` followed by a word boundary or `:`
- `\bERROR\b`
- `\bTS<3–5 digits>\b` (TypeScript diagnostics)
- `Exception` (case-insensitive)
- A `file:line` or `file:line:col` pattern, optionally with a Windows drive prefix and an extension, e.g. `src/main.rs:12:5`

With `--warnings`, warning lines also count as anchors. Identical anchor lines are deduplicated, and each first occurrence claims a range of two lines before through two lines after. Overlapping or adjacent ranges merge, each group is trimmed of leading/trailing blank lines, identical groups are deduplicated, and groups are printed separated by a single blank line. If no anchors are found at all, `err` falls back to printing every filtered, deduplicated line so unusual tools still produce useful output.

## Optional native grammar packs

Built-in parsing covers eleven tree-sitter grammar variants across ten language families (Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP). `ripseek lang` manages 23 additional pinned packs listed in `src/grammars.json`:

- **User-scoped cache:** packs and installed metadata live outside repositories under the platform user data directory (or `RIPSEEK_GRAMMAR_DIR`), never under `.ripseek/`.
- **Explicit acquisition:** `lang install` and `lang update` fetch the official `grammars-v1` catalog and assets over HTTPS through the shared `Transport`; `lang add <FILE> [--catalog <PATH>]` verifies a local pack offline against a trusted local catalog. Verification covers catalog/asset identity, target, size, SHA-256, ABI, minimum `ripseek` version, and a sample parse.
- **Lazy loading:** AST tools resolve built-in languages first and consult the embedded optional registry only for other extensions, loading native libraries through the allowlisted `libloading` sites in `src/lang.rs` and retaining loaded modules for the process lifetime. A per-request lookup generation lets a long-lived MCP server notice newly installed, updated, or removed packs without ever downloading them.
- **Graceful absence:** built-in grammars and non-AST commands work with no packs installed. An explicit AST request for a missing parser returns an install hint (or an MCP tool error), while mixed directory scans keep using available languages.

## LOC reports and snapshots

`ripseek index --loc` and flat `ripseek -c PATTERN --loc` count files, code, blank, and total physical lines grouped by lowercased extension (with `(no extension)` for extensionless files):

- **Live scan:** both forms walk ignore-aware roots in parallel, skip NUL-containing files and directories named `.git`/`.ripseek`, and count raw physical lines plus blank/code totals. The flat `-c` form ignores the pattern and honors search filters (`-e`, `-t`, `--glob`, `--max-filesize`, etc.); it uses one worker when `--sort` is set and otherwise defaults to `min(logical CPUs, 8)` workers. `index --loc` scans with default filters and does not build, touch, or require `.ripseek/index.bin`.
- **Snapshot validation:** `--loc-cached` / MCP `loc_cached` reads `.ripseek/loc-v1.json` as a JSON map of extension keys to `{files, code, blank, total}`. A snapshot is rejected if any group has `files == 0`, if `code + blank != total`, or if integer totals overflow. There is no mtime/source-freshness check — a valid snapshot is used until explicitly refreshed.
- **Writes and fallback:** `--loc-refresh` (or MCP `loc_refresh`) always scans live and atomically writes or replaces the snapshot. A cached read with a **missing** snapshot prints `LOC snapshot unavailable (...); scanning live files` to stderr (or includes the warning in MCP output), scans live, and atomically seeds `.ripseek/loc-v1.json` for the next cached read. A cached read with an **existing invalid** snapshot emits the same warning and live-scans without rewriting it; rerun with `--loc-refresh` to replace it. Ordinary `index` builds and `index --loc`/`-c --loc` without these flags never read or write the LOC snapshot.

## Changed-impact analysis and linked tests

`ripseek impact --changed [--staged]` runs a read-only local `git diff` (through the allowlisted `Command::new("git")` site in `src/index/impact.rs`), collects changed line ranges, and maps them to indexed symbols in the validated `.ripseek/index.bin`. It aggregates touched symbols, impacted callers, public API/type/import contracts, and linked tests into one report (`impact_changed` JSON).

Linked test files are annotated from workspace-relative paths and the nearest manifest/config files (reads capped at 512 KiB; project code is never executed): `package` is the package root (`.` for the workspace root), `package_name` comes from the nearest manifest when present, and `framework` selects the adapter (`cargo`, `vitest`, `jest`, `node`, `pytest`, `go`, `maven`, `gradle`, `java`, `rspec`, `minitest`, or `phpunit`). Each linked-test symbol records `heuristic` (true when the shortest caller path uses at least one heuristic graph hop, checked against heuristic-free reachability rather than traversal order) and representative evidence for the first hop toward the changed target (preferring a resolved closer hop).

`ripseek test [--dry-run] [--staged] [--json]` reuses that changed-impact selection and plans commands through framework adapters. Cargo integration tests under a package-relative `tests/` path use `cargo test [--manifest-path <package>/Cargo.toml] --test <stem>`, while other Cargo test symbols use `cargo test [--manifest-path <package>/Cargo.toml] <name>`. The other adapters plan `npx vitest run <path>`, `npx jest <path>`, `node --test <path>`, `python -m pytest <path>`, `go test ./<package> -run ^(<names>)$`, `mvn [-f <package>/pom.xml] [-Dtest=<stem>] test`, `gradle [-p <package>] test [--tests <stem>]`, `java -cp . <path>`, `rspec <path>`, `ruby <path>`, and `phpunit <path>`. Targets are deduplicated and sorted by `(package, framework, command)`, keeping identically named tests such as `smoke` in separate packages distinct; each target exposes representative `evidence`, `heuristic`, `direct`, and linked symbol names. `--dry-run` prints package, framework, command, direct/indirect and resolved/heuristic selection, and evidence without spawning anything. Normal execution runs targets sequentially through the shared command wrapper until the first non-zero exit. `impact --changed` and `test` require a valid index and an active git repository; `pack` does not.

## Verified standalone self-update

`ripseek update [--check | --force]` is CLI-only and runs synchronously:

1. **Metadata:** fetch the latest stable GitHub Release over HTTPS through `src/tools/update/transport.rs`, parse the release tag, and compare semver precedence. It never downgrades, a same-version reinstall requires `--force`, and `--check` reports without downloading.
2. **Refusal and selection:** detect common package-manager/system install locations (Scoop, Homebrew, WinGet, Cargo, and managed system paths) and refuse with the corresponding upgrade command. Select the exact published archive for the running target (Windows x86_64, macOS Apple Silicon, Linux x86_64); other recognized targets report no standalone archive.
3. **Verification and replacement:** download within bounded size, check archive size/content-length and GitHub's SHA-256 digest when supplied (warning when absent), extract only the expected executable, validate its target and executable header, and stage replacement beside the running binary in `.ripseek-update`. Unix uses a recovery hard link, directory sync, and atomic rename; Windows uses `MoveFileExW` swap/backup plus a deferred `powershell.exe` cleanup helper. Close other running `ripseek` processes before updating on Windows and restart MCP servers afterward.

## MCP server internals

`ripseek serve --mcp [--root PATH]` runs a long-lived Model Context Protocol server over newline-delimited JSON-RPC `stdio`. `--root` defaults to the current directory and is canonicalized by `Workspace::new`; the process switches its working directory to that root so shared engine functions and relative-path display match the CLI.

**Startup and transport.** `src/mcp/mod.rs` requires `--mcp` (otherwise it returns an error mapped to exit code `2`), builds a `RipseekServer`, creates a 2-worker `tokio::runtime::Builder::new_multi_thread()` runtime named `ripseek-mcp-async`, and serves `rmcp::transport::stdio()`. `tokio` is used only inside `src/mcp/`.

**CPU bridge.** `CpuBridge` uses asynchronous semaphores to limit jobs submitted to Rayon; analysis concurrency is bounded by `(pool_threads - 1).max(1)` while lightweight `read`/`memory`/`report` calls use reserved capacity. Directory walks reuse the worker running the request. Read-only cancellation removes waiters and signals running work to stop at checkpoints; a `read` request with `session` or `delta: true` mutates session state and is treated as non-read-only.

**Warm index cache.** `IndexCache` selects the current generation of `.ripseek/index.bin` under a mutex.

1. A matching file stamp allows reuse of the validated mapping. The stamp includes size, modified/created timestamps and, on Unix, device and inode.
2. Concurrent misses share a `OnceLock` and load outside the mutex. The cache rechecks the generation and stamp after validation, retrying transient I/O/missing races up to four attempts before reporting an error.
3. Transient I/O failures clear the entry. Validation failures persist for the generation. The server maps `StoreError` through `index::load_failure`: missing indexes report the `index` recovery hint, I/O errors use category `index_io` without a `next_call`, and corrupt/incompatible indexes report the `index --rebuild` hint (`index_corrupt` + `next_call` rebuild). `pack` treats an unavailable/invalid index as a cache miss and falls back to bounded disk scoring without creating one.
4. `index` builds invalidate the cache before and after rebuilding; `--stats`, `--check`, and LOC requests do not invalidate the graph cache (`index --loc` is routed directly to the LOC path). The server never auto-builds the index.
5. `read` with `delta: true` and no explicit `session` keeps in-memory session state per connection so concurrent MCP clients don't share or clobber `.ripseek/sessions/` files; explicit `session` reads still use the on-disk store.

**Tool execution.** `src/mcp/params.rs` defines one `Deserialize + JsonSchema` struct per tool, so schemas and defaults are generated and exposed in `tools/list`. Handlers validate option combinations, resolve and rewrite path arguments through `Workspace` (preserving `read`/`blame` range suffixes and sanitizing `edit` file paths into the JSON payload), and call the shared CLI engines. Warning/fact/stats channels are captured into the returned text; handlers never print to process stdout or stderr. Engine errors (invalid input, missing files, unknown symbols, missing/corrupt index on index-backed tools such as `impact`, aborted edits, index check exit `2`) become `CallToolResult::error` with the diagnostic text; bridge/transport failures become protocol errors. `rmcp`'s `ToolRouter` converts parameter deserialization failures into tool-level errors; the server intercepts them to add recovery hints when the schema mismatch is unique.

**Structured recovery metadata.** Tool errors keep the primary message as the first text block followed by `REPORT_ERROR_HINT`; when a recovery has a suggestion, a separate `Hint: <first suggestion>` text block is added, and `_meta["ripseek/recovery"]` carries `{category, parameter, suggestions, next_call?}`. Metadata is attached whenever a `Failure` carries recovery, even if suggestions are empty. Key behaviors:

- **Unknown tool:** `call_tool` returns an `invalid_params` protocol error (`tool not found`) with `data["ripseek/recovery"]` category `unknown_tool`, parameter `name`, and ``Use tool `<name>`.`` only when exactly one tool name is one edit away; otherwise suggestions are empty.
- **Argument deserialization:** missing required fields use `missing_argument` with ``Supply the required `<name>` argument.``; uniquely identifiable invalid enum/type values use `invalid_argument` on that field with a schema-derived hint; ambiguous multi-field mismatches fall back to `invalid_argument` on `arguments`. Plain parameter validation for `pack` (`query must not be empty`, `max_tokens must be at least 1`) and `index` returns plain tool errors, while `search` validation carries structured `invalid_argument` recovery per field.
- **Tool-specific diagnostics:** `impact` reports `symbol_not_found` with up to three ``Set symbol to `<name>`.`` suggestions or `ambiguous_symbol` (`file`, suggestion only when one file filter selects one definition); Index load failures use `index_missing`/`index_corrupt` with `next_call` (`index` or `index {"rebuild":true}`), I/O failures use `index_io` without a `next_call`, and `index --check` additionally reports stale indexes as `index_stale` with `next_call` `index`; `impact` and `index --stats` do not check freshness. A fresh-index `sym` hit with near-name candidates succeeds with `symbol_not_found` (`name`, ``Set name to `<candidate>`.``) metadata; a miss with no suggestions is a plain `no symbol named '<name>' found` tool error with `symbol_not_found` empty suggestions.
- **MCP search no-match:** `explain_no_match` needs no `json`/`agent` flag and does not enforce the CLI `--loc` conflict. When a completed zero-match search yields a record, the success result keeps normal rendered text as its first block, appends the raw JSON record as a second text block, and sets `structuredContent` to that record. The record is separate from the budgeted rendered text; zero result caps (`max_results: 0` or `max_count: 0`) still suppress it.
- **Path recovery:** `search` roots, `map`/`sym` paths, and `impact --file` use `Workspace::resolve_parameter`, wrapping empty/NUL/escape rejections as `invalid_path` with ``Use a non-empty workspace-relative path in `<parameter>`.``; missing `map`/`sym` targets become `invalid_path` with `Use an existing workspace-relative file or directory in path.`. `read`/`edit`/`diff`/`blame` and `memory check` call `Workspace::resolve` directly and surface plain tool errors without recovery metadata.

**Confinement.** `Workspace::resolve` rejects empty/blank paths and NUL bytes, joins relative inputs to the canonical root, lexically normalizes `.`/`..`, canonicalizes existing targets (or the nearest existing ancestor for new paths), and requires the result to stay under the root. This rejects `..` escapes, absolute paths outside the root, Windows drive/root escapes, and symlinks that point out of the workspace. Results are normalized `/`-separated root-relative strings (`.` for the root). `impact`, `pack`, and `index` always operate on the workspace root; `resolve_parameter` adds recovery metadata to path errors returned by `search`/`map`/`sym`/`impact --file`.

**Annotations and instructions.** Read-only tools set `read_only_hint = true`, `idempotent_hint = true`, `destructive_hint = false`; `edit`/`undo` are destructive; `read` is non-read-only/non-idempotent because of optional sessions; `index`/`memory` are non-destructive mutators and non-idempotent. Every tool sets `open_world_hint = false`. `initialize` returns `ServerConfig` with server info `ripseek` + crate version and embedded workflow instructions, including verbatim the safe bug-reporting rule requiring human permission before filing an issue.

## Read-only by default

Flat search, `map`, `read`, `err`, `sym`, `report`, `diff`, `blame`, `impact`, `test --dry-run`, `index --stats`/`--check`, `index --loc`, `-c --loc`, and `pack` never modify repository source files; index lookups for `map`/`sym`/`search --shape`/`edit`/`pack` also never write `.ripseek/` state. `edit` validates the entire batch before atomically replacing targets and `undo` restores validated checkpoints. Workspace state is written by `index` builds (`.ripseek/index.bin` plus best-effort `index.stamp` and `index.meta`), explicit LOC refresh or a `--loc-cached` missing-snapshot seed (`.ripseek/loc-v1.json`), read sessions, `memory add`, and `edit` checkpoints. `setup` edits agent instruction files, optional grammar packs live in the user-scoped cache, and only explicit CLI `update`, `lang install`, and `lang update` use the network: `update` replaces the running standalone executable. `test` without `--dry-run` runs the selected framework test commands and may write build artifacts, and `err`/hooks run user-controlled commands.
