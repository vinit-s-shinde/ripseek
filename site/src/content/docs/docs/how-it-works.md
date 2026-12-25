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
| `lib.rs` | Orchestration and public API: subcommand dispatch (including `serve`/MCP), shared `SearchRequest`/`search_text` engine entrypoint, matcher construction, outline/path inference, mode selection, thread/queue/stop setup, rendering, stats. |
| `matcher.rs` | `regex::bytes` regexes, `memchr`/`memmem` literal matching, smart-case detection, outline matching. |
| `walker.rs` | Parallel `ignore` traversal with `.gitignore`/`.ignore` support, globs, hidden and symlink handling. |
| `searcher.rs` | Byte-level scanning, automatic mmap fast path, reusable per-worker buffers, binary/UTF-8 checks, caps, stats. |
| `output.rs` | Human, agent (`-a`), and JSONL (`--json`) formatters, token budgets, minified-line truncation, stderr stats. |
| `syntax.rs` | Shared tree-sitter grammar registry (eleven built-in variants across ten language families plus installed optional packs), parsing, signature normalization, syntax-error detection. |
| `map.rs` | Parallel structural walker with per-worker parsers, `--max-filesize` cap, symbol extraction, prioritization, text/JSON renderers. |
| `read.rs` | Batch target/range parser, memory-mapped or buffered reading, lazy `memchr` line scanning, human/JSONL output. |
| `edit.rs` | Edit JSON parsing, uniqueness validation, whitespace fallback, conflict reporting, syntax warnings, atomic temp-file writes, guarded diffs. |
| `err.rs` | Child-process capture, byte-based ANSI stripping, noise/warning filtering, error grouping, exit-code passthrough. |
| `index/` | Incremental `rkyv` index build/schema/CSR extract, validated mmap store, exact-name graph resolution, `hk-relax` diffusion, impact reports (including changed-diff aggregation), and token-budgeted `pack` with zero-index disk fallback. |
| `tools/` | `read` sessions/facts, linked-test selection/execution (`test`), atomic `edit` with checkpoints/hooks/rollback, `undo`, `memory`, `report`, read-only `git diff`/`blame`, standalone `update`, and `setup`. |
| `loc.rs` | Parallel physical-line counts by extension for `index --loc`/`-c --loc`, plus opt-in `.ripseek/loc-v1.json` snapshots with live-scan fallback. |
| `lang.rs` | User-scoped optional native grammar packs: offline `list`/`info`/`remove`/trusted-catalog `add`, HTTPS `install`/`update` verification, lazy loading and lookup refresh. |
| `tools/update/transport.rs` | The only HTTP/TLS module (`ureq` + Rustls), shared by the updater and explicit grammar-pack downloads with an official-host allowlist. |
| `mcp/mod.rs` | `serve --mcp` entrypoint: validates `--mcp`, canonicalizes `--root`, switches the process directory to the root, starts a 2-worker Tokio runtime, and serves `rmcp` over stdio until EOF. |
| `mcp/server.rs` | `RipseekServer` + `ToolRouter`: 13 tool handlers, MCP annotations, `initialize` instructions, captured text output, tool-level vs protocol error mapping. |
| `mcp/bridge.rs` | `CpuBridge`: sends closures to a dedicated `rayon` pool and awaits completion via a `tokio::sync::oneshot` channel. |
| `mcp/cache.rs` | `IndexCache`: per-workspace `RwLock` warm cache of validated `Arc<MappedIndex>` keyed by file length + modification time, with outside-lock reload racing checks and explicit invalidation. |
| `mcp/paths.rs` | `Workspace`: canonical root, lexical normalization, nearest-ancestor/symlink escape checks, normalized `/`-separated root-relative path output. |
| `mcp/params.rs` | Typed `Deserialize + JsonSchema` tool parameter structs, defaults, and validation. |
| `mcp/instructions.rs` | Embedded server instructions plus the exact safe bug-reporting rule verified by tests. |

## Search pipeline

A flat search (`ripseek [OPTIONS] [PATTERN] [PATH]`) runs through these stages:

1. **Parse and resolve.** Clap parses search flags and rejects conflicts (`-f`, `-l`, `-c`, `--files-without-match` are mutually exclusive; `-i` conflicts with `-s`; `--outline` conflicts with `-f`). Search flags cannot be combined with subcommands.
2. **Infer the root for `--outline`.** When `--outline` has no explicit `PATH` and the lone positional argument names an existing file or directory, that argument becomes the search root and the pattern becomes empty. So `ripseek -a --outline src` maps `src`, while `ripseek -a --outline Session src` searches `src` for outlines matching `Session`.
3. **Build the matcher.** Fixed strings use the literal engine; everything else compiles through `regex::bytes::RegexBuilder`. Invalid regexes fail with a diagnostic and exit code `2`.
4. **Configure the walker.** Globs, type/extension filters, hidden/ignored overrides, symlink following, and file-size limits are applied before scanning.
5. **Run workers.** Parallel traversal scans candidates; hits are buffered per file and sent as batches to a consumer thread.
6. **Render.** The consumer writes human, agent, or JSONL records to buffered stdout and enforces result/token budgets. Stats, if requested, are printed to stderr after the scan.
7. **Exit.** A completed search exits `0` — including zero matches. Validation, regex/glob errors, and output failures exit `2`.

### Parallel `ignore` traversal

- `walker.rs` wraps the `ignore` crate's `WalkBuilder`. `.gitignore`, `.ignore`, global git excludes, parent ignore files, and git excludes are respected by default; hidden files and directories are skipped.
- `--hidden` includes hidden entries; `--no-ignore` disables `.ignore`/`.gitignore` filtering; `--follow` enables symlink traversal (with `ignore`'s loop detection). The overrides are independent.
- `-g, --glob` builds a rooted `OverrideBuilder`. Includes and `!` exclusions are repeatable. On Windows the override matcher is case-insensitive to match the filesystem.
- `-e, --ext` filters against the lowercased file extension (a leading `.` is stripped). `-t, --type` resolves to a list of extensions; repeated `-t` presets are unioned. When both `-e` and `-t` are present, both must pass. Presets are extension-based, not content-based.
- `--max-filesize` skips files whose metadata length exceeds the parsed size before reading. Sizes accept binary suffixes `B`, `K`, `M`, `G` (case-insensitive, plus `KiB`/`MiB`/`GiB`/`KB`/`MB`/`GB`; no decimals).
- Workers default to logical CPUs (`-j` overrides; zero is rejected). `--sort` forces one worker, because sorting requires collecting all hits.
- `--follow` can leave the search root through links; combined with `--hidden` and `--no-ignore`, scope paths deliberately.
- File-name mode (`-f`) matches `path.to_string_lossy()` against the same matcher instead of opening files.

### `memchr` + `memmap2` scanning

- **Bytes on the hot path.** Regexes compile as `regex::bytes::Regex`; `-F` builds a literal matcher. Case-sensitive literals use `memchr::memmem::Finder` (SIMD-backed substring search). ASCII case-insensitive literals scan for either case of the first byte with `memchr`/`memchr2` and then compare candidate windows with `eq_ignore_ascii_case`. Non-ASCII case-insensitive literals fall back to an escaped, case-insensitive byte regex.
- **Smart-case by default.** With neither `-i` nor `-s`, a pattern with no unescaped uppercase literal searches case-insensitively; any unescaped uppercase character makes it case-sensitive. Escape pairs (`\S`, `\\`, `\n`) are skipped during detection. `-F` checks uppercase characters directly in the literal. `-i` and `-s` explicitly override the heuristic and conflict with each other.
- **Automatic mmap above 64 KiB.** `searcher.rs` maps files at or above `MMAP_THRESHOLD` (64 KiB) with `memmap2` and falls back to buffered I/O if mapping fails. Smaller files use a reusable `BufReader` buffer. Newline positions are located with `memchr`.
- **Reusable worker state.** Each worker owns a `Scratch` line buffer that grows to the largest line seen and is reused across files. Count, `-l`, and `--files-without-match` scans never allocate a `String` per line. Content mode validates each matching file as UTF-8 and skips NUL-containing binaries; count/list modes can scan arbitrary bytes and skip NUL binaries detected along the way.
- **Per-file atomic output.** Hits and stats for one file accumulate before being committed. Binary detection can discard the file's output without partial records leaking, and parallel context groups never interleave.
- **Early exits.** `-l` stops a file at the first match; `--files-without-match` stops at the first match and reports the file only if none was found; `--max-count N` stops scanning a file after `N` matching lines (content/count modes; `0` suppresses results); `--max-results` claims a slot through a shared atomic counter. Context lines never consume result slots, and after-context following the final match is still emitted.
- **Bounded queue.** Walkers send complete file batches through a channel with room for at most eight batches. Plain CLI search writes those batches to buffered stdout as they arrive. MCP and library callers capture the rendered result.
- **Sorted mode.** `--sort` collects all hits, sorts by path then line number, and renders after the walk. An uncapped search can scan in parallel. A finite cap uses one worker for consistent selection. `--max-tokens` limits rendering after the scan.

### Output, token budgets, and stats

- **Human output (default).** Match lines use `path:line:text`; context lines use `-` separators; `--` separates disjoint context groups. A timing footer is printed unless `--agent`, `--json`, or `--max-tokens` is active:

  ```text
  2 matches found in 1.83 ms
  ```

  File modes say `N files found in X ms`; count mode says `N matches found in M files in X ms`.
- **Agent mode (`-a`).** Each line is `path:line:trimmed_text` (context lines use `-`). Surrounding whitespace is trimmed, the footer is dropped, and the result cap defaults to `100` unless `-m` is given. Any text longer than 200 characters is replaced by a window of 200 characters centered on the first match, with `...` markers on whichever ends were cut. JSON output is never truncated — it contains the full source line.
- **Token budget (`--max-tokens N`).** The renderer estimates each record as `ceil((chars + 1) / 4)` (about four characters per token including the newline). A record is written only if it fits entirely within the remaining budget; JSONL objects and lines are never split. Once the budget is reached, the renderer sets a shared stop flag that workers observe, abandoning remaining files. The human footer is suppressed so the budget is never exceeded by it. Under `--sort`, results are already collected, so the budget truncates output but cannot save scanning work.
- **JSONL (`--json`).** One standalone JSON object per line, no array wrapper, no footer. Search records are `match`/`context` (`path`, `line`, `text`, `type`), `file` (`path`, `type`), and `count` (`path`, `count`, `type`).
- **Stats (`--stats`)** go to stderr so stdout/JSONL stays clean:

  ```text
  files scanned: 1931
  files matched: 412
  matching lines: 12910
  bytes searched: 66.71 MiB (69949587 bytes)
  elapsed: 133.07 ms
  ```

  Byte formatting uses binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`). Counters reflect work actually performed: an early exit (for example `-l`) stops reading at the first match, so totals can be lower than a full scan.
- **Result caps.** Content mode claims one of the `--max-results` slots per matching line; file modes (`-f`, `-l`, `--files-without-match`, `-c`) claim one per file. `-m 0` returns nothing. `--max-count` is an independent per-file cap available in content and count modes.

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
- **Hard skips:** directories named `.git`, `target`, `node_modules`, `build`, or `.gradle` are always skipped (case-insensitively, at any depth except the walk root), even if a custom ignore file would include them.
- **File classification:** the ten source language families above are parsed. `.toml`, `.json`, `.md`, and `.astro` are recognized as text/config files and reported with `supported: false` and a line count. Every other extension is omitted.
- **Size and text checks:** `--max-filesize` (default `2M`) is checked against metadata before reading and rechecked while reading at most `limit + 1` bytes, so files that grow during the read are rejected. Files containing a NUL byte or invalid UTF-8 are skipped.
- **Symbol extraction:** the parser walks the syntax tree collecting the first matching declaration kinds. Function/method names are captured when the grammar exposes a `name` field; signatures collapse runs of whitespace to one line and strip trailing `{`, `;`, and `:` characters. For declarations with a `body` field, the signature spans from the declaration start to the body start, so function bodies are removed. Java records map to `class`. JS/TS `export` wrappers keep the `export` prefix and their `line` points at the `export` statement; `export ... from "..."` re-exports count as imports.
- **Files smaller than the cap but with no symbols** still appear as supported files with `(0 symbols)` / `"supported": true`.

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
- **Text output:** for a supported file, a header `path (N symbols)` followed by one line per symbol:

  ```text
  src/lib.rs (12 symbols)
    4 | use std::fs;
    18 | pub struct Config
    42 | pub fn run(&self) -> Result<(), String>
  ```

  Unsupported text/config files print `path (N lines)`. `--max-lines` (default `300`) counts rendered lines in text mode — each header and each symbol consumes one line.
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

- **Loading:** empty files return an empty buffer; non-empty files are mapped with `memmap2` and fall back to a buffered full read if mapping fails.
- **Lazy line scanning:** a `RawLines` iterator finds `\n` positions with `memchr` and yields lines on demand. For a ranged target it stops once `line.number >= END`. Only selected lines are decoded as lossy UTF-8. A trailing `\r` is removed from newline-terminated lines (CRLF); a final line without a newline keeps any trailing `\r`, matching `str::lines` semantics.
- **Human output:** blocks start with `== <raw target> ==` and lines print as `LINE | TEXT`, with a blank line between multiple file blocks.
- **JSONL output:** no headers; each selected line emits `{"type":"line","path":"<displayed path>","line":N,"text":"..."}` where `path` omits any range suffix and `type` is always `line`.
- **Range notes:** after scanning, the actual line total is compared with the request. `END` past EOF is clamped and prints `warning: ...; clamped to N`; a `START` past EOF prints `warning: ...: start line X is beyond end of file (N lines)` and emits no lines; an empty file prints a warning. Warnings do not change exit code `0`; only target errors produce exit code `2`.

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

- **Live scan:** both forms walk ignore-aware roots in parallel, skip NUL-containing files and `.git`/`.ripseek`, and count raw physical lines. The flat `-c` form ignores the pattern and honors search filters (`-e`, `-t`, `--glob`, `--max-filesize`, etc.); `index --loc` does not build, touch, or require `.ripseek/index.bin`.
- **Explicit snapshot:** only `index --loc --loc-refresh` (or MCP `index` with `loc_refresh`) serializes the counts to `.ripseek/loc-v1.json` atomically. Ordinary `index` builds do not refresh it.
- **Cached reads:** `--loc-cached` / MCP `loc_cached` validates the snapshot's per-extension counts and renders it; when it is missing or invalid, the command emits a diagnostic warning and falls back to a live scan without rewriting state.

## Changed-impact analysis and linked tests

`ripseek impact --changed [--staged]` runs a read-only local `git diff` (through the allowlisted `Command::new("git")` site in `src/index/impact.rs`), collects changed line ranges, and maps them to indexed symbols in the validated `.ripseek/index.bin`. It aggregates touched symbols, impacted callers, public API/type/import contracts, and linked tests into one report (`impact_changed` JSON).

`ripseek test [--dry-run] [--staged] [--json]` reuses that changed-impact selection, maps linked Rust test files under a `tests/` path to `cargo test --test <stem>` and other linked test symbols to `cargo test <name>`, deduplicates and sorts targets, and runs them sequentially through the shared command wrapper until the first non-zero exit. `impact --changed` and `test` require a valid index and an active git repository; `pack` does not.

## Verified standalone self-update

`ripseek update [--check | --force]` is CLI-only and runs synchronously:

1. **Metadata:** fetch the latest stable GitHub Release over HTTPS through `src/tools/update/transport.rs`, parse the release tag, and compare semver precedence. It never downgrades, a same-version reinstall requires `--force`, and `--check` reports without downloading.
2. **Refusal and selection:** detect common package-manager/system install locations (Scoop, Homebrew, WinGet, Cargo, and managed system paths) and refuse with the corresponding upgrade command. Select the exact published archive for the running target (Windows x86_64, macOS Apple Silicon, Linux x86_64); other recognized targets report no standalone archive.
3. **Verification and replacement:** download within bounded size, check archive size/content-length and GitHub's SHA-256 digest when supplied (warning when absent), extract only the expected executable, validate its target and executable header, and stage replacement beside the running binary in `.ripseek-update`. Unix uses a recovery hard link, directory sync, and atomic rename; Windows uses `MoveFileExW` swap/backup plus a deferred `powershell.exe` cleanup helper. Close other running `ripseek` processes before updating on Windows and restart MCP servers afterward.

## MCP server internals

`ripseek serve --mcp [--root PATH]` runs a long-lived Model Context Protocol server over newline-delimited JSON-RPC `stdio`. `--root` defaults to the current directory and is canonicalized by `Workspace::new`; the process switches its working directory to that root so shared engine functions and relative-path display match the CLI.

**Startup and transport.** `src/mcp/mod.rs` requires `--mcp` (otherwise it returns an error mapped to exit code `2`), builds a `RipseekServer`, creates a 2-worker `tokio::runtime::Builder::new_multi_thread()` runtime named `ripseek-mcp-async`, and serves `rmcp::transport::stdio()`. `tokio` is used only inside `src/mcp/`.

**CPU bridge.** Every tool closure runs through `CpuBridge::run`, which owns a dedicated `rayon::ThreadPool` (`ripseek-mcp-cpu-*`). The closure is submitted to the rayon pool and its `(Result<String, String>)` is sent back over a `tokio::sync::oneshot` channel. The async task awaits that receiver, so the Tokio executor never blocks during mmap reads, tree-sitter parsing, `hk-relax` diffusion, QUBO `pack` solving, or filesystem searches; the pool is sized to logical CPUs.

**Warm index cache.** `IndexCache` wraps `RwLock<Option<CachedIndex>>` for one `.ripseek/index.bin` path. On each `impact` call (and when `pack` looks for a fresh index):

1. Under a shared read lock, it stats the file (`len` + `modified`) and returns `Arc::clone(&mapped)` when the stamp matches.
2. On a miss/change/error, it loads outside the lock via `store::load_index` (header, length, SHA-256, `bytecheck`, and semantic table/CSR validation), capturing the file stamp before and after mapping. If stamps differ (for example a concurrent rebuild), it retries up to 4 times so a mapping is never cached under a stale stamp.
3. Load failures clear the cache entry and map errors through `pack::load_error` (`index not found: ... (run 'ripseek index' to build it)` or a rebuild hint for corrupt indexes) for `impact`; `pack` treats an unavailable index as a cache miss and falls back to disk scoring without creating one. Successful mappings use `MappedIndex::archived_validated()` for zero-revalidation warm lookups under the load invariant.
4. `index` builds invalidate the cache before and after rebuilding; `--stats`/`--check` do not invalidate. The server never auto-builds the index.

**Tool execution.** `src/mcp/params.rs` defines one `Deserialize + JsonSchema` struct per tool, so schemas and defaults are generated and exposed in `tools/list`. Handlers validate option combinations, resolve and rewrite path arguments through `Workspace::resolve` (preserving `read`/`blame` range suffixes and sanitizing `edit` file paths into the JSON payload), and call the shared CLI engines. Warning/fact/stats channels are captured into the returned text; handlers never print to process stdout or stderr. Engine errors (invalid input, missing files, unknown symbols, missing/corrupt index on index-backed tools such as `impact`, aborted edits, index check exit `2`) become `CallToolResult::error` with the diagnostic text; bridge/transport failures become protocol errors. `rmcp`'s `ToolRouter` similarly converts parameter deserialization failures into tool-level errors.

**Confinement.** `Workspace::resolve` rejects empty/blank paths and NUL bytes, joins relative inputs to the canonical root, lexically normalizes `.`/`..`, canonicalizes existing targets (or the nearest existing ancestor for new paths), and requires the result to stay under the root. This rejects `..` escapes, absolute paths outside the root, Windows drive/root escapes, and symlinks that point out of the workspace. Results are normalized `/`-separated root-relative strings (`.` for the root). `impact`, `pack`, and `index` always operate on the workspace root.

**Annotations and instructions.** Read-only tools set `read_only_hint = true`, `idempotent_hint = true`, `destructive_hint = false`; `edit`/`undo` are destructive; `read` is non-read-only/non-idempotent because of optional sessions; `index`/`memory` are non-destructive mutators and non-idempotent. Every tool sets `open_world_hint = false`. `initialize` returns `ServerConfig` with server info `ripseek` + crate version and embedded workflow instructions, including verbatim the safe bug-reporting rule requiring human permission before filing an issue.

## Read-only by default

Flat search, `map`, `read`, `err`, `sym`, `report`, `diff`, `blame`, `impact`, and `pack` never modify repository source files. `edit` validates the entire batch before atomically replacing targets and `undo` restores validated checkpoints. Workspace state is written only by commands that opt in (`index` and explicit LOC refresh, read sessions, `memory add`, and `edit`/`undo`). Only explicit CLI `update`, `lang install`, and `lang update` use the network: `update` replaces the running standalone executable, while optional grammar packs live in a user-scoped cache. `test` without `--dry-run` runs Cargo and may write build artifacts, and `err`/hooks run user-controlled commands.
