---
title: Troubleshooting & FAQ
description: Fix ripseek install, build, search, map, read, edit, err, index, impact, test, pack, LOC, lang, update, MCP, and benchmark issues with symptom-driven answers.
---

Most `ripseek` surprises come from one of four things: an ignored or hidden file that was skipped on purpose, an agent-mode default cap, a shell quoting/path quirk, or an exit-code convention that differs from `grep`. Use this page to diagnose by symptom.

## Installation and build issues

### `linker 'link.exe' not found` on Windows

The MSVC Rust target needs a working linker. Install **Visual Studio 2022 Build Tools** with the **Desktop development with C++** workload and reopen the terminal. Alternatively, point Cargo at the `rust-lld` linker with a Windows SDK/xwin sysroot for the current session; see [Installation & Platform Setup](/docs/installation/#windows) and the README's [Building on Windows](https://github.com/vinit-s-shinde/ripseek#building-on-windows) section.

`cargo check` and `cargo clippy` can also need linking for build-script dependencies, so apply the same environment to every Cargo command.

### C compiler errors while building tree-sitter grammars

The tree-sitter grammar crates compile small C sources.

- **macOS:** run `xcode-select --install`.
- **Linux (Debian/Ubuntu):** install `build-essential`.
- **Linux (Fedora/RHEL):** install the Development Tools group and `gcc`/`clang`.
- **Windows:** install the MSVC C++ build tools as above, or use a compatible LLVM-MinGW/Mingw toolchain.

### `ripseek` is not recognized / command not found

- Confirm the binary exists: `ripseek --version`.
- Cargo installs into `~/.cargo/bin` (macOS/Linux) or `%USERPROFILE%\.cargo\bin` (Windows). Add that directory to `PATH` and reopen the terminal.
- If you installed with `cargo install --path .`, run the command from a shell where Cargo's bin directory is on `PATH`, or invoke `./target/release/ripseek` directly.
- On Windows, use `ripseek.exe` if your shell does not resolve extensionless names.

### The v1.0.0 release has no Linux prebuilt binary

v1.0.0 release assets target Windows and macOS. Starting with v1.0.1, releases include `ripseek-linux` and `install.sh`; on older releases, build from source on Linux with Cargo and a C compiler. See [Installation & Platform Setup](/docs/installation/#linux).

## Search issues

### The command prints nothing but exits `0`

That is intentional. Unlike `grep`, a completed search exits `0` even when there are zero matches. Inspect stdout or JSONL records instead of checking for exit code `1`.

If you expected matches, check:

1. **Ignore rules:** `.gitignore`, `.ignore`, global git excludes, and parent ignore files are respected, and hidden files are skipped by default. Try `ripseek -a --hidden --no-ignore "needle" .` in a scoped directory.
2. **Smart-case:** a pattern containing an uppercase letter becomes case-sensitive. Use `-i` to force case-insensitive matching.
3. **Regex vs literal:** `-F` treats the pattern as literal text. Without `-F`, characters such as `.`, `(`, `+`, and `?` are regex syntax.
4. **Filters:** `-e`, `-t`, `-g`, and `--max-filesize` must all pass. Language presets are extension-based.
5. **Symlinks:** symlinks are not followed unless you pass `--follow`.
6. **Early exits and caps:** `-l`, `--files-without-match`, `--max-count`, `--max-results`, and `--max-tokens` can stop scanning or hide additional matches. Agent mode caps results at 100 unless you pass `-m`.
7. **Binary/UTF-8 content:** content mode skips files with NUL bytes or invalid UTF-8; count and list modes scan bytes directly. See the exact mode rules in [CLI Reference](/docs/cli-reference/).

### Why is there no `search_no_match` record?

`--explain-no-match` requires `--json` or `--agent`, conflicts with flat `--loc` (`-c PATTERN --loc`), and emits a `search_no_match` record only after a completed zero-result scan. It is intentionally omitted when:

- matches exist;
- `--max-results 0` or `--max-count 0` makes zero results deliberate; or
- the CLI token budget (`--max-tokens`) is exhausted before the record can fit (including `--max-tokens 0`).

With `--explain-no-match` enabled, diagnostics also fail loudly: missing/non-directory search roots or unreadable traversal entries exit `2` instead of producing a record. Over MCP, set `explain_no_match: true` (no `json`/`agent` flag is needed); a zero-result record is returned as a raw JSON text block plus `structuredContent`, separate from the `max_tokens`-budgeted text and still suppressed by zero result caps.

### `ripseek` says a subcommand cannot be used with search flags

`map`, `read`, `edit`, `undo`, `err`, `index`, `impact`, `test`, `pack`, `memory`, `report`, `sym`, `diff`, `blame`, `setup`, `lang`, `update`, and `serve` are subcommands (along with their aliases) and cannot be combined with flat search flags. To search for the literal word `map` (or another subcommand name), use `--`:

```bash
ripseek -a -- "map" .
```

### Invalid regex, glob, type, size, or thread count

These fail fast with exit code `2` and may include a deterministic `Hint:` line on stderr:

- Quote patterns for your shell (`"fn\s+main"` in PowerShell, `'fn\s+main'` in bash/zsh) or use `-F` for literal identifiers. An invalid regex hint suggests correcting it or passing `--fixed-strings (-F)`.
- Use a valid built-in type name (`-t rust`, `-t ts`, etc.); an unknown name exits `2` and lists the valid names.
- Sizes are unsigned integers with an optional case-insensitive suffix: `B`, `K`/`KB`/`KiB`, `M`/`MB`/`MiB`, `G`/`GB`/`GiB`. Decimals are not accepted.
- `-j` must be a positive integer. A sorted search uses one worker only when determinism needs traversal order: a finite result cap (including `-a`'s default `100`), `--follow`, a symlink root, or overlapping roots whose normalized spellings can compare equal. Uncapped sorted searches otherwise scan in parallel and sort afterward.

### Why were files in `node_modules/`, `target/`, or `dist/` skipped?

`search` respects ignore files by default. Use `--no-ignore` and/or `--hidden` when you need those files, and scope the search root so you do not scan an entire dependency tree accidentally. `map`, `index` builds, `sym`, and `pack`'s disk fallback share a hard-skip list below the walk root — `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` (case-insensitive; never the root itself) — even with custom ignore rules. LOC scans filter only `.git` and `.ripseek`.

### Results are in a different order on each run

Parallel streaming searches emit results as workers finish; order is nondeterministic. Use `--sort` for deterministic path/line order. `--sort`, `--shape`, and `--dedup` are collecting modes: hits are held until traversal completes, then sorted/deduplicated/shaped and rendered. A finite result cap, `--follow`, symlink roots, or overlapping roots with differing normalized spellings use one worker so sorted selection/order is deterministic; uncapped sorted searches otherwise scan in parallel and sort before rendering.

### Lines are shortened with `...` in the output

Agent mode (`-a`) trims surrounding whitespace and shortens any display line longer than 200 characters to a window centered on the first match. JSON output always contains the full source line. Drop `-a` to see full lines.

### Counts do not match the number of occurrences I can see

`-c` counts matching **lines**, not every occurrence on a line. `-l` and `--files-without-match` stop reading a file at the first match, so their counters in `--stats` reflect observed work rather than a complete scan. `--max-count` is a per-file cap; `--max-results` is global.

### `--max-tokens` stopped output early or removed the timing footer

That is expected. The budget is an estimate of roughly four characters per token including the trailing newline. Records are emitted whole or not at all. In streaming modes, once the budget is reached the renderer sets a shared stop flag and drops the receiver, waking workers blocked on a full queue and abandoning remaining files. Under collecting modes (`--sort`, `--shape`, `--dedup`) the hits were already collected, so the budget truncates only rendered output and cannot stop scanning early. The human footer is suppressed whenever `--max-tokens` is set. A CLI `--explain-no-match` record also passes through this budget and can be omitted; the MCP `search` no-match record is separate from the rendered text budget.

### `--stats` output is missing from stdout

`--stats` writes its five counter lines to **stderr** so stdout and JSONL stay clean. Redirect stderr separately when you want to capture or display it:

```bash
ripseek --json --stats -F "needle" . > matches.jsonl 2> stats.txt
```

## `map` issues

### A file is missing from the map

`map` only reports files it recognizes:

- **Parsed code:** `LanguageId::from_path` resolves the ten built-in language families first (`.rs`, `.java`, `.py`, `.pyi`, `.ts`, `.mts`, `.cts`, `.tsx`, `.js`, `.jsx`, `.mjs`, `.cjs`, `.go`, `.c`, `.h`, `.sh`, `.bash`, `.rb`, `.rake`, `.gemspec`, `.php`, `.phtml`), then extensions registered by installed optional grammar packs (23 are available via `ripseek lang`; run `ripseek lang list --available`).
- **Text/config (path + line count only):** `.toml`, `.json`, `.md`, `.astro` when no installed optional pack handles them.
- **Omitted:** every other extension, binary files (NUL bytes), invalid UTF-8 files, and files larger than `--max-filesize` (default `2M`; checked before reading and while reading).

Hidden entries and ignored paths follow `ignore` defaults. Directories named `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` below the walk root are always skipped, case-insensitively, even with custom ignore rules; the same list is shared by `index` builds, `sym`, and `pack`'s disk fallback. LOC scans filter only `.git` and `.ripseek`.

### A file appears with `supported: false`

It is a recognized text/config file (`.toml`, `.json`, `.md`, `.astro`) with no installed optional grammar pack for that extension (for example `toml`, `json`, `markdown`, or `astro`). `map` reports its `line_count` and an empty `symbols` array, but does not parse it with tree-sitter; after installing the matching pack (`ripseek lang install <name>` or offline `lang add`), it is parsed as `supported: true` with the pack ID as `language`. `supported: true` files with no declarations also have an empty `symbols` array.

### The map has fewer symbols than expected

Check `--max-lines` (default `300`), `--max-per-file` (default `0` = unlimited), and `--max-filesize` (default `2M`). In text mode, `--max-lines` counts only rendered outline lines — each file header, each symbol line, and each `  ... (+M more)` omission marker — while the project tree and `Code structure:` heading are excluded; `--max-lines 0` prints no outline lines (a non-empty directory root still shows the tree and heading) and zero JSON objects. In JSON mode it caps file objects. When `--max-per-file` omits symbols, text appends `  ... (+M more)` if budget remains and JSON adds `symbols_omitted`/`symbols_total`; direct single-file roots ignore `--max-per-file`. `map` extracts outline-level imports, types, and signatures; it is not a full symbol or reference index. Function/method bodies are intentionally stripped.

### Map text output starts with a `Project files:` tree

For a non-empty directory root in text mode, `map` prints the `Project files:` tree of mapped entries (directories before files, alphabetical at each level), a blank line, then the `Code structure:` outline. JSON output, direct single-file roots, and empty roots stay outline-only (no tree or heading). `--max-lines` limits only the outline, so `--max-lines 0` shows the tree and heading in text mode but no outline lines.

### Does `map` reuse the index or rewrite it?

When mapping a directory with `--max-filesize` at or below the 2 MiB indexed-file cap, `map` opportunistically opens a validated fresh `.ripseek/index.bin` (using the MCP warm cache when available). Files whose recorded grammar-pack digest, size, nonzero mtime, and content hash still match reuse the stored symbols without reparsing; stale, unindexed, or unsupported files are parsed from disk, and missing/invalid/stale indexes silently fall back to disk parsing. `map` never creates, updates, or repairs `.ripseek/` state.

### `findstr` or PowerShell shows definition lines faster than `map`

Those comparisons use a line regex approximation without AST parsing, body stripping, or signature extraction. See [Comparison & When to Use ripseek](/docs/comparison/) for what each tool is actually doing.

## `read` issues

### Warnings appear but the exit code is `0`

Out-of-range and empty-file conditions are warnings, not errors, so valid content still exits `0`:

```text
warning: <path>: file is empty; no lines to print
warning: <path>: start line N is beyond end of file (M lines)
warning: <path>: end line N exceeds file length (M lines); clamped to M
```

A start past EOF prints no lines for that target.

### `read` exits `2` but printed some earlier files

`read` processes targets in argument order. Missing files, directories, unreadable files, and malformed targets are reported on stderr and make the command exit `2`, but valid targets still print. This lets a wrapper show the partial result while surfacing which target failed.

### A Windows path with a range is parsed incorrectly

Ranges are detected only from the **last** `:` and only when the suffix is non-empty digits/dashes (`:LINE` or `:START-END`). A drive path by itself (`C:\work\file.rs`) stays a path. Quote the whole target when it includes a range:

```powershell
ripseek read "C:\work\app\main.rs:2-4"
```

Ranges are 1-indexed and inclusive; `START` must be `>= 1`, `END >= 1`, and `START <= END`.

### Text has weird characters or CRLF line endings

Selected lines are decoded as lossy UTF-8. A trailing `\r` is removed from newline-terminated lines (CRLF); a final line without a newline follows `str::lines` behavior. Human output includes `== target ==` headers and `LINE | TEXT` rows; `--json` omits headers.

## `edit` issues

### `edit aborted (N problem(s)); no files were modified:`

This is the all-or-nothing safety guarantee. No target was written and every problem is listed. Common causes:

- **Conflict: search matched multiple times.** `search` must resolve to exactly one occurrence after earlier edits in the batch are applied. Overlapping occurrences count separately.
- **`search not found (0 matches)`.** The exact literal text was absent and the whitespace-normalized fallback also found no match.
- **Whitespace-normalized fallback matched multiple times.** The fallback turns whitespace runs into `\s+` and can span line breaks; make the search text more specific.
- **Missing or unreadable file.** Paths are canonicalized and grouped; fix the file path and rerun.

### `invalid edit JSON` or schema errors

The payload must be a JSON array of objects with string fields `file`, non-empty `search`, and `replace` (`replace` may be empty to delete text), plus optional `expected_hash`, `expected_span`, and `expected_symbol` guards. Unknown extra fields are ignored. An empty array is a success no-op. Malformed JSON, a non-array root, non-object items, missing/non-string fields, invalid guard values, and empty `search` exit `2` before any write. Provide `--patch-file <PATH>`, `--stdin`, or `--plan <TOKEN>` (`--stdin` and `--patch-file` conflict; `--plan` may be combined with either payload or used alone).

Revision, span, symbol, and plan failures exit `2` without writes and report the latest file revision and affected range; refresh the target and retry, or re-run `--dry-run` to obtain a fresh `plan: rsp1...` token. `--dry-run` never runs hooks, creates checkpoints, or writes files.

### `warning: <file>: edit introduced syntax error(s) at line(s) ...`

The edit was written, but a tree-sitter syntax check found a newly introduced `ERROR` node in a supported file. Original diagnostics are mapped forward through the sequential edits, diagnostics touched by an edited span are not carried over, and moved pre-existing errors are ignored; only newly introduced errors warn. Warnings do not block the write. Review the diff and warnings; fix the edit before running tests.

### No diff is shown for a file

Unchanged files are skipped. If a replacement produces identical content, no temp file is created and no diff is printed.

### Are partial writes possible?

Changed files are staged to unique same-directory temp files (`.name.ripseek-<pid>-<nonce>.tmp`), written, flushed, synced, given the original permissions, and then renamed into place. The whole batch is validated in memory before any staging begins; validation/conflict failures never reach the write phase. On commit failure, staged temp files are cleaned up and the command exits `2`.

## `err` issues

### `failed to run 'npm': ...` on Windows

Windows batch shims such as `npm`, `npx`, and `yarn` must include their `.cmd` extension when spawned directly:

```powershell
ripseek err -- npm.cmd run build
```

Also ensure the command is placed after `--`. Running `ripseek err` with no command exits `2` with `err requires a command after --`.

### The wrapped command failed, but `err` printed nothing

`err` filters progress/build noise and prints output only if something remains. A quiet command or one that emitted only noise produces no stdout, while the child's exit code is still returned. Add `--warnings` if warning blocks were filtered out. Interactive commands that wait on stdin will not work because the child's stdin is set to null.

### Some expected errors are missing, or odd output is missing

`err` groups recognized anchors (`error[E...]`, `error:`/`ERROR`, `TS####`, `Exception`, and `file:line[:col]`) with two lines of context and deduplicates them. If no anchors are recognized, it falls back to the cleaned, deduplicated filtered output. For unusual tool formats, run the original command directly if you need every line.

### The exit code does not match the wrapped command

`err` returns the wrapped command's exit code as reported by the OS. On Unix, signal termination maps to `128 + signal`. Spawn failures, wait failures, and an empty command exit `2`.

## `index`, `impact`, `test`, `pack`, LOC, and grammar-pack issues

### `index not found: ... (run 'ripseek index' to build it)`

`impact`, `impact --changed`, `test`, and read-only `index --stats`/`--check` require an existing loadable, semantically valid `.ripseek/index.bin` and never build it implicitly. `index --check` also verifies freshness and reports `stale`; `impact` and `--stats` do not check freshness. Run `ripseek index [PATH]` (or `ripseek index --rebuild` to repair) first; CLI failures add a deterministic `Hint:` (build for missing/stale, `--rebuild` for corrupt). MCP errors carry `_meta["ripseek/recovery"]` with category `index_missing`/`index_stale`/`index_corrupt` (stale only from `index --check`) or `index_io` for unreadable files, plus a `next_call` (`{"name":"index","arguments":{}}` or `{"name":"index","arguments":{"rebuild":true}}`) except for `index_io`, so call the `index` tool first and retry `impact` (the MCP `impact` tool resolves a symbol only; `impact --changed` is CLI-only). `pack` is the exception: when the index is missing or corrupt, it falls back to bounded Tree-sitter/file-path scoring directly from disk without creating `.ripseek/index.bin`; run `index` first when you want graph-aware packing. The MCP warm cache holds one validated mapping per canonical workspace root, stamped by file size, modified/created timestamps, and Unix `(dev, ino)`, shared per generation through a `OnceLock`. Changed stamps reload outside the lock, retry transient I/O/missing races up to 4 times (otherwise returning the mapping uncached), and `index` builds invalidate the cache before and after. The server never auto-builds the index.

### `index` is corrupt, truncated, or reports an unsupported schema

Index schema version `4` stores lexical owners, qualified names, reference spans, per-edge evidence, and sorted symbol-name/file-name/stem postings alongside files, symbols, imports, raw calls, and forward/reverse CSR edges. A normal `ripseek index [PATH]` build (or `ripseek index --rebuild`) recovers from a corrupt, truncated, checksum-mismatched, or old-schema index by falling back to a full rebuild (`rebuilt: true` / `full_rebuild: true` in JSON). Reuse requires a valid index plus its `index.meta` sidecar: the unchanged fast path returns `files_indexed: 0` without rewriting `index.bin` or the sidecars only when candidate paths are strictly sorted, candidate/archive/meta counts match, and every file matches one-to-one on path, language, grammar-pack digest, size, nonzero mtime, and content hash; missing or corrupt sidecars simply disable metadata fast paths. Build JSON includes a `diagnostics` object (generation, stamp/metadata status, skipped files, cache-reuse counts, fallback reason, and optional stage timings with `--timings`). `--stats` and `--check` load the existing index read-only, so they exit `2` instead of overwriting it (`--stats` does not check freshness); their JSON includes `health` and `--check` adds `source_validation`. Run a default build to repair it. While an index is invalid, `pack` uses disk scoring and AST reuse tools (`sym`, `map`, `search --shape`, `edit`) fall back to disk parsing. See the [CLI Reference](/docs/cli-reference/) for `index` options.

### `impact`, `test`, `sym`, or `pack` reports an unknown, ambiguous, or invalid symbol/query/option

`impact <SYMBOL>` resolves declarations by name; qualify or narrow the lookup when the same name exists in multiple files (`--file` is available for ambiguous names). CLI errors add `Did you mean: ...?` for close unknown names or `--file` guidance for ambiguous names; MCP `impact` returns recovery categories `symbol_not_found` (up to three ``Set symbol to `<name>`.`` suggestions) or `ambiguous_symbol` (parameter `file`). A fresh-index `sym` miss with close non-`impl` candidates is a successful stdout result (`symbol '<name>' not found. Did you mean: ...?` or JSON `symbol_not_found`) and exits `0`; an MCP `sym` miss with candidates succeeds with `symbol_not_found` recovery metadata, while a miss with no suggestions is a plain tool error. `impact --changed` and `test` additionally require an active git repository and read the unstaged diff unless `--staged` is passed; a missing `git` or non-repository exits `2`. `pack --query` is trimmed and must not be empty (stopword-only queries also fail), `--max-tokens` must be at least `1`, and a missing or corrupt index is not an error because `pack` falls back to disk scoring. Indexed packing caps lexical seeds at 8, diffusion seeds at 3, pool size at 260, candidates at 200, and source reads at 2 MiB; the disk fallback performs the same initial 200-candidate scan and replays it once if signatures were truncated, with `pack.stats.diffusion` zeroed. Invalid `--depth`, `--time`, or `--epsilon` values exit `2`. `test` with no linked test targets prints `test: no linked test targets found` and exits `0`; `--dry-run` prints each target's package, framework, command, direct/indirect and resolved/heuristic selection, and evidence without spawning any framework command, while normal execution stops at the first failing target and returns its exit code. Planned targets are keyed by `(package, framework, command)`, so identically named tests such as `smoke` in different packages stay distinct.

### `--check` exits `2` when the index is stale, missing, or corrupt

`--check` is designed as a CI gate: it exits `0` for `fresh` and `2` for `stale`, `missing`, or `corrupt` without writing anything, and reports counts either way. Freshness compares current candidate metadata/content hashes and grammar-pack digests against the index and its sidecars. CLI failures print ``Hint: Run `ripseek index` for the same project root.`` (stale/missing) or ``Hint: Run `ripseek index --rebuild` for the same project root.`` (corrupt); MCP returns those categories with `next_call` metadata. `index --stats` is not a freshness check — it only loads stored counts and exits `2` when the index is missing or corrupt. Run `ripseek index [PATH]` to update a stale index.

### A grammar pack is missing, fails verification, or is not picked up

- `ripseek lang list --available` and `ripseek lang list --installed` work offline and show the 23 pinned packs and which are present; `ripseek lang info <LANG>` reports details offline.
- An explicit AST request for a pack-only extension without its pack returns an install hint such as `ripseek lang install cpp`; MCP returns a tool error. Install from a terminal and retry the request or server.
- `lang install` and `lang update` use HTTPS to the official `grammars-v1` release and verify catalog identity, target, size, SHA-256, ABI, minimum `ripseek` version, and a sample parse; failures exit `2`. For air-gapped setup, download the library and `ripseek-lang-catalog.json` and run `ripseek lang add <file> --catalog <path>`; an untrusted or mismatched catalog/pack fails verification. `lang add`, `list`, `info`, and `remove` make no network calls.
- Packs live in the user-scoped cache (`RIPSEEK_GRAMMAR_DIR` override), which must stay outside repositories and on an executable filesystem on Linux. Loaded modules remain loaded for the process lifetime: running a CLI command again picks up changes, an MCP server refreshes lookups per request for packs not yet loaded but must be restarted to unload/replace an already loaded module, and Windows may keep a loaded DLL locked until processes exit. A manually downloaded macOS library blocked by browser quarantine can be released with `xattr -d com.apple.quarantine /path/to/verified.dylib` after verifying its checksum.

### LOC reports look stale or `--loc-cached` warns

`index --loc` and flat `ripseek -c PATTERN --loc` always scan live files; the flat form ignores the pattern and honors search extension/type/glob/size filters. Both skip NUL-containing files and directories named `.git`/`.ripseek`, and group physical lines by lowercased extension plus `(no extension)`. `--loc-cached` (or MCP `loc_cached`) reads `.ripseek/loc-v1.json` only if it deserializes and every group satisfies `files > 0`, `code + blank == total`, and no overflowing file/line totals; there is no freshness check against source files. `--loc-refresh` (or MCP `loc_refresh`) always scans live and atomically writes or replaces the snapshot, while ordinary `index` builds never touch it. A cached read emits `LOC snapshot unavailable (...); scanning live files` and scans live: a **missing** snapshot is then seeded atomically for the next cached read, but an **existing invalid** snapshot is left untouched. Run `ripseek index . --loc --loc-refresh` to replace it. On MCP, the warning is returned as an extra text block.

### `ripseek update` refuses, reports no archive, or fails verification

`update` is explicit, CLI-only, and standalone-only:

- It refuses package-manager/system installs (Scoop, Homebrew, WinGet, Cargo, managed system paths) and prints the matching upgrade command; use that manager instead.
- Only Windows x86_64, macOS Apple Silicon, and Linux x86_64 standalone archives are published; other recognized targets report that no standalone archive exists.
- `--check` only compares the installed version with the latest stable GitHub Release metadata and never downloads. `--force` permits reinstalling the same version; downgrades are refused.
- Verification checks archive metadata size/content-length plus GitHub's SHA-256 digest when supplied (a warning is emitted when absent), then validates target/architecture and the extracted executable format. Verification or network failures exit `2` without replacing the binary. There are no separately signed update manifests or Authenticode checks.
- Close other running `ripseek` processes before replacing on Windows (a deferred `powershell.exe` helper finishes cleanup), and restart MCP servers afterward so they run the new executable. Replacement is staged beside the executable in `.ripseek-update` and retains recovery information if replacement fails.

## MCP server troubleshooting

### MCP tools say the index is missing or stale

The server never auto-builds `.ripseek/index.bin`. A missing or corrupt index on `impact` or read-only `index --stats`/`--check` — or a stale index on `index --check` (stale is never reported by `impact` or `--stats`) — returns a tool error whose `_meta["ripseek/recovery"]` has category `index_missing`/`index_stale`/`index_corrupt`, `parameter: "index"`, suggestions, and a `next_call` pointing at the `index` tool (`{}` to build, or `{"rebuild": true}` to repair), plus a `Hint:` block. Unreadable index files return `index_io` without a `next_call`. Call the `index` tool (or run `ripseek index [PATH]` in the workspace), then retry. `pack` falls back to bounded disk scoring when no fresh index exists, while `sym`/`map`/`search --shape`/`edit` reuse a fresh validated index and silently fall back to disk parsing when it is missing, stale, or invalid. Grammar lookups refresh per request after a terminal `ripseek lang install`/`lang add`, but the server never downloads or installs packs.

The warm cache holds one validated mapping per canonical workspace root, stamped by the index file's size, modified/created timestamps, and Unix `(dev, ino)`. One validated mapping is shared per generation through a `OnceLock`; a changed stamp reloads outside the lock and retries up to 4 times for transient I/O/missing races (returning the mapping uncached if the stamp keeps changing). `index` builds invalidate the cache before and after running so the next read reloads; `--stats`, `--check`, and LOC requests leave it intact. If you need to see why an index fell back to disk, run `--timings` on `sym`/`map`/`edit`/`search --shape` or inspect `index --stats`/`--check` `health` (stamp/metadata status and generation).

### A tool path is rejected as outside the workspace

Over MCP, `--root` is canonicalized at startup and every path must stay inside it. Paths are lexically normalized and then resolved through the filesystem (existing target, or nearest existing ancestor for new paths), so `..` traversals that escape the root, absolute paths outside the root, symlinks that resolve outside the root, and empty, whitespace-only, or NUL-containing paths are rejected as tool-level errors. Use workspace-relative paths (`.` for the root), and pass an absolute `--root` when the MCP host might launch the server from another directory; run one server per repository.

- **Parameter-aware recovery:** `search` (`parameter: "paths"`), `map` and `sym` (`path`), and `impact` (`file`) return `invalid_path` with ``Use a non-empty workspace-relative path in `<parameter>`.``. A missing `map` or `sym` target adds an existing-workspace-relative-path suggestion.
- **Plain errors:** `read`, `edit`, `diff`, `blame`, and `memory check` resolve path fields through the same workspace check but return plain tool errors without recovery metadata.

### The MCP client cannot connect or the server exits `2`

`ripseek serve --mcp [--root PATH]` is `stdio`-only and requires `--mcp`; there is no HTTP/SSE port to connect to and no daemon to start in the background. Confirm `ripseek` is on the `PATH` the MCP host sees, that `--root` names an existing directory, and that the host launches the process with `serve --mcp`. Client configuration examples are in [AI Agent Integration](/docs/ai-agents/). If the host displays a tool error (`isError: true`) instead of a transport error, the server is working — read the message and correct the arguments.

Protocol errors (JSON-RPC `McpError`) are reserved for transport/server failures and unknown tool names. Calling a tool name that does not exist returns `invalid_params` with message `tool not found` and error data `{"ripseek/recovery": ...}` (`category: "unknown_tool"`, `parameter: "name"`). A ``Use tool `<name>`.`` suggestion is included only when exactly one advertised tool is one ASCII edit away and the supplied name is at least three ASCII characters; otherwise `suggestions` is empty.

### Tool output contains extra warning lines

MCP handlers never write diagnostics to process stdout or stderr because that channel carries JSON-RPC. Warnings (including a `LOC snapshot unavailable (...); scanning live files` fallback), matching facts, `--stats` output, and edit/undo/rollback notices are captured and appended to the returned tool text instead.

- **Tool-level errors** (`isError: true`) include the message plus the report-hint line in the first text block. If recovery suggestions exist, a separate second block repeats the first as `Hint: <suggestion>`, and `_meta["ripseek/recovery"]` is attached even when `suggestions` is empty.
- **Argument deserialization failures** are tool-level errors whose first block begins `failed to deserialize parameters:`; the server inspects the tool schema and supplied arguments to attach `missing_argument` (one missing required argument) or `invalid_argument` (an invalid enum/JSON type, or `arguments` when multiple causes are present).
- **Search no-match records:** setting `explain_no_match: true` on the `search` tool (no `json`/`agent` flag needed) returns the normal rendered output as the first block and, on a completed zero-match scan, a second raw-JSON `search_no_match` block plus `structuredContent`. This record is separate from the `max_tokens`-budgeted text, while `max_results: 0` or `max_count: 0` still suppresses it. Missing/non-directory roots or unreadable traversal entries fail as tool errors when diagnostics are enabled.

### What does `_meta["ripseek/recovery"]` contain?

Recoverable tool errors and some successful near-miss results attach `{ "category", "parameter", "suggestions", "next_call"? }`:

- `category` identifies the fix class, such as `missing_argument`, `invalid_argument`, `invalid_path`, `invalid_pattern`, `pattern_too_large`, `search_execution`, `symbol_not_found`, `ambiguous_symbol`, `index_missing`, `index_stale`, `index_corrupt`, `index_io`, or `unknown_tool`.
- `parameter` names the argument or field to correct (for example `pattern`, `paths`, `path`, `name`, `symbol`, `file`, `index`, or `arguments`).
- `suggestions` holds zero or more human-readable fixes.
- `next_call` is an optional direct tool call `{ "name": ..., "arguments": {...} }` for missing/stale/corrupt index failures.

Plain validation errors from `pack` (`query` empty, `max_tokens: 0`) and `index` mode conflicts (`loc_cached`/`loc_refresh` without `loc`, mutually exclusive flags) do not carry recovery metadata. `search` option validation, invalid regexes, `impact` unknown/ambiguous symbols, `sym` empty names and index-assisted near-name hits, `map`/`sym` path failures, and deserialization errors do. See [`serve --mcp`](/docs/commands/mcp/) for the complete category list and examples.

## `edit`, `read`, and safety FAQ

### Does any command edit files implicitly?

No. Flat search, `map`, `sym`, `read` (without `--session`/`--delta` state writes), `err`, `report`, `diff`, `blame`, `impact` (including `--changed`), `pack`, `index --stats`/`--check`, `test --dry-run`, and `update --check` never write source files or repo state. `edit` is the only command that writes source files, and only after validating the entire batch; `undo` restores checkpointed files. Explicit state-writing helpers write only to their documented locations:

- **`.ripseek/` state:** `read --session`/`--delta` sessions, `memory add` facts (`facts.json`), `edit` checkpoints (`undo/`) and hook/fact updates, `index` for `.ripseek/index.bin` plus best-effort `index.stamp`/`index.meta` sidecars, and `index --loc --loc-refresh` (or MCP `loc_refresh`) for `.ripseek/loc-v1.json`. A cached LOC read whose snapshot is **missing** live-scans and atomically seeds `loc-v1.json` for the next read; an **existing invalid** snapshot is left untouched. Ordinary `index` builds and plain `--loc` never touch `loc-v1.json`. Over MCP, `index` builds also clear the server's in-memory index cache; nothing additional is written to disk.
- **Outside `.ripseek/`:** agent instruction files (`setup`), the user-scoped grammar cache (`lang install`/`add`/`update`/`remove`), and the next to the executable staging directory `.ripseek-update` during `update`.

`test` without `--dry-run` runs the selected framework test commands (Cargo, Vitest/Jest/Node, pytest, Go, Maven/Gradle/Java, RSpec/Minitest, or PHPUnit) and may write build artifacts; `--dry-run` only reads the index, git diff, and bounded project manifests/configs to plan commands. `update` replaces the running standalone executable through the staged `.ripseek-update` directory. (`err` runs the command you explicitly pass after `--`; that child command may write files.)

### Why do concurrent `read --session` calls not overwrite each other?

Explicit read sessions serialize the full load/observe/save transaction under a per-session lock, skip writes when state is unchanged, and reuse per-invocation file buffers, line indexes, and revision hashes. Over MCP, implicit `delta: true` reads keep their delta history in memory per connection and never share `.ripseek/sessions/` state with other clients; pass an explicit `session` when you want on-disk session tracking. Because delta reads mutate session state, a `read` request with `session` or `delta: true` is not treated as read-only and is not cancelled mid-flight.

### Does `ripseek` make network calls or require config files?

Normal commands are offline by default. Only explicit `ripseek update`, `ripseek lang install`, and `ripseek lang update` use HTTPS (through the shared transport module); `lang list`/`info`/`remove` and offline `lang add` stay local. There is no required global config, telemetry, or background polling; optional packs live in a user-scoped grammar cache and opt-in repo state lives under `.ripseek/`. See [Security & Trust Model](/docs/security/).

### How do I get machine-readable output?

Use `--json` for `search`, `map`, `sym`, `read`, `blame`, `index`, `impact` (including `impact --changed`), `test`, `pack`, `memory`, and `report`. `edit` emits unified diff text and takes JSON input; `err`, `diff`, `undo`, `lang`, and `update` emit text. `--timings` adds stderr JSONL timing/reuse diagnostics to `sym`, `map`, `edit`, search `--shape`, and reports build stages in `index` diagnostics; `report --timings` accepts timing metadata for drafts. `impact` nodes and `pack` snippets may include `qualified` names and `evidence` edge details. Field-by-field schemas and exit codes are in [JSON Output & Tooling Schemas](/docs/json-schemas/).

### Why is exit code `2` used instead of `1`?

`1` is reserved for non-error "did not find" conventions in tools like `grep`, but `ripseek` treats a completed search with zero matches as success (`0`). CLI validation (including `--explain-no-match` without `--json`/`--agent` or combined with `--loc`), regex/glob/type/size errors, missing `map` paths, missing/non-directory search roots or unreadable traversal entries when `--explain-no-match` diagnostics are enabled, missing/corrupt indexes where required (`index --stats`/`--check`, `impact`, `test`; `pack` falls back to disk), MCP startup failures, `lang`/`update` verification or network failures, and other target/runtime errors use `2`. Wrapper `err` and executed `test` return the child command's exit code.

## Benchmark and CI FAQ

### Why do the benchmarks only show Windows numbers?

The current mixed-corpus run was measured locally on Windows. The repository includes a manual cross-platform benchmark workflow (`workflow_dispatch`, optional `baseline_ref`) that runs one OS at a time on `windows-latest`, `macos-latest`, and `ubuntu-latest` with Cargo caching and auto-commits the merged report and site data; macOS and Linux stay explicitly marked as pending until that workflow runs. See [Benchmarks](/benchmarks/) and [Project Status & Roadmap](/docs/status/).

### Why are there two sets of benchmark numbers?

The mixed-corpus (`mixed-heavy-v1`) tables use the current 1,931-file / 66.7 MB corpus (sources, configs, ignored dependency trees, 5 MB generated/minified files, deep nesting, and binary blobs). The older 100,000-file Windows/macOS results are kept only as clearly labeled historical data and are not comparable with the current corpus.

### How do I reproduce the benchmarks?

Build a release binary, run `python benches/benchmark.py run --binary target/release/ripseek` (use `python3` where needed), then `python benches/benchmark.py merge --input-dir bench-results`. You can also manually dispatch `.github/workflows/benchmark.yml` (optionally supplying `baseline_ref` for the fanout baseline build, defaulting to the latest reachable `v*` tag), which runs the same harness sequentially on all three operating systems and auto-commits the merged outputs. See [Contributing & Development](/docs/contributing/) for the full workflow.

### Why do OS built-ins look slower on the search table?

`findstr` and PowerShell `Select-String` are not ignore-aware, so their timings scan `node_modules/`, `target/`, and `dist/` too. The `--no-ignore` row in the benchmark tables shows `ripseek` on the same file set for a like-for-like comparison.

Still stuck? Check the [CLI Reference](/docs/cli-reference/) for exact flag behavior and schemas, or open an issue with the command, platform, and full stdout/stderr at [github.com/vinit-s-shinde/ripseek](https://github.com/vinit-s-shinde/ripseek).
