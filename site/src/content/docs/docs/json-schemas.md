---
title: JSON Output & Tooling Schemas
description: Exact JSON and JSONL schemas for search, map, read, sym, blame, index, impact, impact --changed, test, pack, memory, report, edit, stats, .ripseek state files, and exit codes.
---

`ripseek` emits newline-delimited JSON (JSONL) or single-line JSON when `--json` is passed across `search`, `map`, `read`, `sym`, `blame`, `index`, `impact` (including `impact --changed`), `test`, `pack`, `memory`, and `report`, consumes JSON for `edit` and `.ripseek/` config files, and prints condensed text for `diff`, `undo`, `err`, `lang`, and `update`. The stdout contract is consistent: **one standalone JSON object per stdout line**, no surrounding array, no summary footer, and diagnostics on stderr.

Rules that apply across all commands:

- **stdout is data only.** Warnings, errors, `--stats`, and `edit` syntax warnings go to stderr.
- **JSONL is not an array.** Parse line by line; blank lines are not emitted by `--json`.
- **Field order is not part of the contract.** Parse by key and ignore unknown fields added in future releases.
- **Paths use the platform's display spelling** (`src/main.rs` on Unix, `src\main.rs` on Windows) unless a command strips a leading `./` or range suffix as noted below.
- **Exit codes:** `0` means the command completed (including a search with zero matches); `2` means a validation, argument, target, conflict, or fatal I/O error; `err` returns the wrapped command's exit code, and `test` without `--dry-run` returns the first failing selected test command's exit code. See [Exit codes](#exit-codes).

## Search JSONL (`ripseek --json`)

Each stdout line is one of five record types:

| `type` | Fields | Field types | Emitted by |
| --- | --- | --- | --- |
| `match` | `path`, `line`, `text`, `type` (plus `--shape`/`--dedup` fields below) | string, number (1-based), string, `"match"` | Content searches |
| `context` | `path`, `line`, `text`, `type` | string, number (1-based), string, `"context"` | Content searches with `-C N` where `N > 0` (omitted under `--shape` / `--dedup`) |
| `group_summary` | `group`, `hits`, `files`, `type` | `"test_or_generated"`, number, number, `"group_summary"` | Content searches with `--shape` when test/mock/generated hits exist |
| `file` | `path`, `type` | string, `"file"` | `-f` (file-name search), `-l` (files-with-matches), `--files-without-match` |
| `count` | `path`, `count`, `type` | string, number, `"count"` | `-c` (matching lines per file) |

```json
{"path":"src/main.rs","line":3,"text":"fn main() {","type":"match"}
{"path":"src/main.rs","line":4,"text":"    let cli = ripseek::Cli::parse();","type":"context"}
{"path":"src/main.rs","type":"file"}
{"path":"src/main.rs","count":1,"type":"count"}
```

When `--shape` or `--dedup` is passed:
- `match` objects also include `group` (`"production"` or `"test_or_generated"`), optional `symbol` (`{kind, name?, signature, start_line, end_line}`), optional `similar_count` and `similar` (`[{"path": ..., "line": ...}]`) for collapsed near-duplicates, and optional `low_signal: true` on low-signal/generated lines.
- Context lines (`-C`) are suppressed whenever `--shape` or `--dedup` is active.

- **`text` is the full source line** with the trailing newline (and a CRLF carriage return) removed. JSON mode does not apply agent-mode 200-character truncation or whitespace trimming; passing `-a --json` still sets the agent default cap of 100 results unless `-m` is supplied, but `text` remains complete.
- **`line`** is 1-based. Content mode validates UTF-8 and skips files containing NUL bytes or invalid UTF-8; count/list modes work on raw bytes with binary detection.
- **`--sort`** emits records in deterministic path-then-line order. Without `--sort`, parallel worker completion order is nondeterministic.
- **`--stats`** writes its counters to stderr, so stdout remains valid JSONL.

## Map JSONL (`ripseek map --json`)

Each stdout line is one file object; `--max-lines` caps the number of **file objects** in JSON mode (not symbol lines, unlike text mode).

| Field | Type | Description |
| --- | --- | --- |
| `type` | `"file"` | Record type. |
| `path` | string | Path with a leading `./` stripped. |
| `language` | string | Built-in language name: `rust`, `java`, `python`, `typescript`, `tsx`, `go`, `c`, `bash`, `ruby`, `php`, or `javascript`; an installed optional pack ID; or a text/config language: `toml`, `json`, `markdown`, `astro`. |
| `line_count` | number | Number of lines in the decoded file. |
| `supported` | boolean | `true` when parsed by tree-sitter; `false` for recognized text/config files with an empty `symbols` array. |
| `symbols` | array | Objects with `kind` (string), `line` (1-based number), optional `name` (string), and `signature` (string). |

```json
{"type":"file","path":"src/lib.rs","language":"rust","line_count":640,"supported":true,"symbols":[{"kind":"import","line":4,"signature":"use std::fs;"},{"kind":"function","line":42,"name":"run","signature":"pub fn run(&self) -> Result<(), String>"}]}
{"type":"file","path":"Cargo.toml","language":"toml","line_count":42,"supported":false,"symbols":[]}
```

- **`symbols[].kind`** is one of `import`, `class`, `interface`, `struct`, `enum`, `trait`, `impl`, `function`, `method`. See [Supported Languages & Symbol Maps](/docs/languages/) for extraction rules.
- **`symbols[].name` is omitted** when the grammar does not expose a name (for example `import` and `impl`), rather than emitted as `null`.
- **Files are prioritized** by symbol count descending, then modification time descending, then path ascending before truncation.
- **Text/config files** are reported with `"supported": false` and only a path/line count. Other extensions are omitted entirely.

## Read JSONL (`ripseek read --json`)

Each stdout line is a `line` record, an `unchanged` delta stub (with `--session` / `--delta`), or an attached `fact` record from `.ripseek/facts.json`. `--json` omits `== target ==` headers and blank separators.

| Field | Type | Description |
| --- | --- | --- |
| `type` | `"line"` \| `"unchanged"` \| `"fact"` | Record type. |
| `path` | string | Displayed path (`line`, `unchanged`) with any range suffix removed. |
| `line` | number | 1-based line number (`line`). |
| `text` | string | Decoded line text or unchanged stub text (`line`, `unchanged`). |
| `total_lines` | number | Total line count in the file (`line`). |
| `hash` / `short_hash` | string | Full SHA-256 hex / 12-char short hash (`unchanged`). |
| `glob` / `fact` | string | Matched rule glob and fact text (`fact`). |

```json
{"type":"line","path":"src/main.rs","line":1,"text":"fn main() {","total_lines":48}
{"type":"line","path":"src/main.rs","line":2,"text":"    run();","total_lines":48}
{"type":"unchanged","path":"src/main.rs","hash":"e3b0c44298fc...","short_hash":"e3b0c44298fc","text":"unchanged @e3b0c44298fc"}
```

Targets are parsed by looking at the **last** `:`: a non-empty suffix of ASCII digits with `-` or `..` is a line or range selector (`path:LINE`, `path:START-END`, or `path:START..END`). Otherwise the whole argument is treated as a path, so `C:\work\file.rs` works; quote `"C:\work\app\main.rs:2-4"` on Windows for a drive path plus range. Whole-file targets also accept `--skip` (`--offset`) and `--limit` (`--first`), or `--lines START-END`.

Warnings (empty file, start beyond EOF, end clamped, malformed `facts.json`) go to stderr and still exit `0`. Invalid, missing, unreadable, directory, or malformed-session targets print `error:` to stderr, skip that target, continue with valid targets, and make the command exit `2`. Partial JSONL from valid targets may still be on stdout, so check the exit code as well as parsing.

## Sym JSONL (`ripseek sym --json`)

| Field | Type | Description |
| --- | --- | --- |
| `type` | `"symbol"` | Record type. |
| `path`, `name`, `kind`, `signature` | string | File path, exact symbol name, AST symbol kind, and collapsed signature. |
| `start_line`, `end_line` | number | 1-indexed inclusive line span. |
| `body` | string (optional) | Full symbol body; omitted when `--signature-only` is passed. |

## Index JSON (`ripseek index --json`)

- **Build (`ripseek index --json`):** `{"type":"index","files_indexed","files_reused","files_removed","files_total","files_added","files_modified","symbols","imports","edges","index_size","elapsed_ms","schema_version","rebuilt","full_rebuild"}`
- **Stats (`ripseek index --stats --json`):** `{"type":"index_stats","files","symbols","imports","raw_calls","edges","schema_version","index_size"}`
- **Freshness check (`ripseek index --check --json`):** `{"type":"index_check","status":"fresh|stale|missing|corrupt","added","modified","removed","files_total","schema_version","index_size","message"}`

## Repository line counts JSON (`--loc --json`)

Both CLI forms and the MCP `index` tool with `loc: true, json: true` return the same object. `extensions` maps lowercase extensions to counts, using `(no extension)` for files without an extension. Each row and the grand `total` use `files`, `code`, `blank`, and `total` integer fields.

```json
{"type":"loc","extensions":{"rs":{"files":2,"code":9,"blank":3,"total":12}},"total":{"files":2,"code":9,"blank":3,"total":12}}
```

## Impact JSON (`ripseek impact <SYMBOL> --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"impact"` |
| `target` | `{id, name, kind, path, line, end_line, signature, public}` |
| `direct_callers`, `transitive_callers`, `callees`, `transitive_callees` | Arrays of `{id, name, kind, path, line, end_line, distance, score}` (scores formatted to 6 decimals). |
| `linked_tests` | Array of `{path, symbols: [{name, kind, line, distance, direct}]}` grouped by path. |
| `contracts` | Array of `{kind: "public_api" \| "type_declaration" \| "import", name: string \| null, path, line, signature}`. |
| `diffusion` | `{time, epsilon, iterations, visited, truncated}` |
| `counts` | `{direct_callers, transitive_callers, callees, transitive_callees, linked_tests, contracts}` |

## Changed-impact JSON (`ripseek impact --changed --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"impact_changed"` |
| `changed_files` | Array of `{path, ranges: [{side, start_line, end_line}]}` from the git diff. |
| `symbols` | Array of touched indexed symbols `{id, name, kind, path, line, end_line, signature, public}`. |
| `callers` | Array of impact nodes `{id, name, kind, path, line, end_line, distance, score}`. |
| `public_api_contracts` | Array of `{kind, name, path, line, signature}`. |
| `linked_tests` | Array of `{path, symbols: [{name, kind, line, distance, direct}]}` grouped by path. |

## Test selection JSON (`ripseek test --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"test"` |
| `dry_run` | Boolean matching `--dry-run`. |
| `targets` | Array of `{path, command, exit_code?, output?}`. Dry-run targets contain only `path` and `command`; executed targets add `exit_code` and compacted `output`. |
| `exit_code` | `0` for successful selection/dry-run or no linked targets; otherwise the first failing selected command's exit code. |
| `message` | Present only when no linked Rust test targets exist (`"no linked Rust test targets found"`). |

## Pack JSON (`ripseek pack --query ... --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"pack"` |
| `query` | Sanitized query string. |
| `max_tokens` | Positive rendered output token budget. |
| `snippets` | Array of `{name, kind, path, start_line, end_line, mode: "full" \| "signature", relevance, signature, body?, tokens}` (`body` included only when `mode == "full"`). |
| `stats` | `{candidates, selected, dropped_boilerplate, duplicate_pairs, swaps, lexical_seeds, diffusion: {iterations, visited, truncated}}` |

## Blame, Memory, and Report JSON

- **`ripseek blame --json` (JSONL):** `{"type":"blame","path","line","sha","author","date","text"}` (`date` uses `YYYY-MM-DD` adjusted by the author's timezone).
- **`ripseek memory list --json` (JSONL):** `{"type":"fact","glob","fact"}`
- **`ripseek memory check --json`:** With no paths, emits `{"type":"check","valid":true,"facts":N}`; with paths, emits `{"type":"fact_match","path","glob","fact"}` records (`glob` and `fact` are `null` when a path has no matching facts).
- **`ripseek report --json`:** Single object `{"type":"report","title","body","url","version","os","arch"}` with secrets and home paths redacted.

## Stats on stderr (`--stats`)

`--stats` is available on flat search and always writes five plain-text lines to **stderr** after rendering:

| Line | Meaning |
| --- | --- |
| `files scanned: <N>` | Candidate files that passed filters and were opened/scanned. |
| `files matched: <N>` | Files with at least one reported match. |
| `matching lines: <N>` | Matching lines observed (matching lines, not per-line occurrences). |
| `bytes searched: <human> (<bytes> bytes)` | Bytes scanned; `<human>` uses binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`, two decimals above bytes). |
| `elapsed: <X.XX> ms` | Wall-clock time for the whole search. |

```text
files scanned: 1931
files matched: 412
matching lines: 12910
bytes searched: 66.71 MiB (69949587 bytes)
elapsed: 133.07 ms
```

Counters reflect work actually performed. Early exits (`-l`, `--files-without-match`, `--max-count`, `--max-results`, `--max-tokens`) stop scanning a file or the walk sooner, so totals can be lower than a full scan.

## Edit input and output (`ripseek edit`)

`edit` accepts JSON input from exactly one of `--stdin` or `--patch-file <PATH>`; it has no `--json` output flag.

### Input schema

The payload must be a JSON **array** of objects:

| Field | Type | Constraints |
| --- | --- | --- |
| `file` | string | Required. Path to a readable UTF-8 text file (or symlink target). Missing/unreadable files abort the whole batch. |
| `search` | string | Required and non-empty. Treated as a literal, not a regex. Must match **exactly once** per file after earlier edits in the batch are applied. |
| `replace` | string | Required; may be empty to delete text. |

```json
[
  { "file": "src/main.rs", "search": "old_call()", "replace": "new_call()" },
  { "file": "src/lib.rs", "search": "Session::new()", "replace": "Session::with_config(cfg)" }
]
```

- Unknown extra fields are ignored. An empty array is a successful no-op (exit `0`, no output, no file access).
- Malformed JSON, a non-array root, non-object items, missing fields, non-string fields, and empty `search` fail with exit `2` before any write.
- If no exact match exists, a whitespace-normalized fallback (literal chunks with whitespace runs replaced by `\s+`) is attempted once. It must also match exactly once.
- All validation errors and conflicts across the batch are collected; on failure, stdout is empty, stderr prints `edit aborted (N problem(s)); no files were modified:` plus each problem, and exit code is `2`.

### Output

On success, changed files print a compact unified diff to stdout; unchanged files print nothing:

```diff
--- src/main.rs
+++ src/main.rs
@@ -10,1 +10,1 @@
-    old_call();
+    new_call();
```

- `---`/`+++` use the file path spelling from the first edit for each canonical file.
- One hunk covers the changed middle between the common line prefix and suffix. The header uses `@@ -oldStart,oldLen +newStart,newLen @@` (1-based when that side is non-empty).
- Lines start with ` ` (context), `-` (removed), or `+` (added). Very large changed middles (more than 250,000 LCS cells) switch to a linear all-removals-then-all-additions rendering.
- Newly introduced tree-sitter syntax errors for supported files print `warning: <file>: edit introduced syntax error(s) at line(s) ...` to stderr; they do not block the write. Warnings are advisory — run your compiler and tests.
- Matched scoped facts from `.ripseek/facts.json` print to stderr as `fact [<glob>] <fact>`. Hook status and compressed hook output print to stderr as `hook[phase:name] PASS|FAIL (exit=n, strict=bool)`.

## Workspace state & config files (`.ripseek/`)

- **`.ripseek/index.bin`:** 64-byte binary header (`RIPIDX\0\0` magic, schema version `2`, flags `0`, payload length, reserved `0`, SHA-256 checksum) followed by a zero-copy `rkyv`-archived symbol and CSR call-graph payload mapped via `memmap2`.
- **`.ripseek/index.stamp` / `.ripseek/index.meta`:** best-effort sidecars that skip re-hashing unchanged index payloads and enable metadata-first freshness checks; `index.meta` records per-file size/mtime/hash metadata and optional grammar-pack digests so cached files are re-extracted when a pack changes.
- **`.ripseek/loc-v1.json`:** JSON object mapping lowercase extensions (plus `(no extension)`) to `{ "files": number, "code": number, "blank": number, "total": number }` from the last explicit LOC refresh.
- **`.ripseek/hooks.json`:** `{ "rollback_on_fail": false, "max_output_chars": 2000, "pre": [...], "post": [...] }` where each hook object is `{ "name"?: string, "command": string | string[], "strict"?: true }`. `max_output_chars` allows `1..=1,000,000`.
- **`.ripseek/facts.json`:** `{ "version": 1, "facts": [{ "glob": string, "fact": string }] }`.
- **`.ripseek/sessions/<ID>.json`:** Pretty JSON `{ "version": 1, "session": "<ID>", "files": { "<key>": { "hash": "<sha256>", "full": bool, "ranges": [[start, end]] } } }`.
- **`.ripseek/undo/<batch-id>/`:** Stores `manifest.json` (version `1`, batch timestamp, file records with original relative paths, permissions, sizes, and SHA-256 digests) alongside `files/NNNN.snapshot`.

## Err output (`ripseek err`)

`err` has no JSON mode. It writes condensed, filtered text to stdout (possibly empty) and preserves the wrapped command's exit code. If the spawned command fails to start or the command list is empty, it exits `2` with an error. See [err, diff & blame](/docs/commands/err-and-git/) for the filtering rules.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Command succeeded (`search` including zero matches; `map`; `read` with optional warnings; empty/no-op or applied `edit`; `sym` including zero matches; `diff`/`blame`; `index` build/stats/`--check` fresh/`--loc`; `impact` including `--changed`; `pack` including zero-index fallback and too-small budget; `test --dry-run` or no linked targets; `lang`; `update` including `--check`; `undo`; `memory`; `report`; `setup`; `err` wrapping `0`). |
| `2` | CLI parsing/validation error, invalid regex/glob/type/size/threads, missing/corrupt index where required (`index --stats`/`--check`, `impact`, `test`; `pack` falls back to disk), missing root, unknown/ambiguous symbol, empty/invalid query or token budget, `read` target or malformed session error, `edit` conflict or strict hook failure, `diff`/`blame` missing `git`/non-repo, `undo`/`memory` tamper or schema error, `lang`/`update` verification or network failure, `test` selection or spawn failure, `serve` startup failure, or `err` spawn failure. |
| Child code | `err` returns the wrapped command's exit code as reported by the OS (Windows: full process exit code; Unix: signal termination maps to `128 + signal`); `test` without `--dry-run` returns the first failing selected test command's exit code. |

Unlike `grep`, zero matches does **not** exit `1`. Scripts and agents should parse stdout (or JSONL) and reserve exit `2` for “the command could not complete as requested.”

## Parsing recipes

### PowerShell

```powershell
# Parse JSONL into objects and format matches
ripseek --json -F "needle" src |
  ForEach-Object { $_ | ConvertFrom-Json } |
  Where-Object type -eq 'match' |
  ForEach-Object { "{0}:{1}: {2}" -f $_.path, $_.line, $_.text }

# Capture stats from stderr while keeping stdout as JSONL
ripseek --json --stats -F "needle" src > matches.jsonl 2> stats.txt

# Map symbols from JSONL
ripseek map . --json |
  ForEach-Object { $_ | ConvertFrom-Json } |
  Where-Object supported |
  ForEach-Object { $f = $_; $f.symbols | ForEach-Object { "{0}:{1} {2} {3}" -f $f.path, $_.line, $_.kind, $_.signature } }

# Pipe an edit payload through stdin
'[{"file":"src/main.rs","search":"old()","replace":"new()"}]' | ripseek edit --stdin
```

### jq (macOS / Linux)

```bash
# Matches as path:line:text
ripseek --json -F 'needle' src |
  jq -r 'select(.type == "match") | "\(.path):\(.line):\(.text)"'

# Sum matching-line counts across count records
ripseek -c --json -F 'TODO' . |
  jq -s 'map(.count) | add // 0'

# Flatten map symbols
ripseek map . --json |
  jq -r '. as $f | $f.symbols[] | "\($f.path):\(.line) \(.kind) \(.signature)"'

# Read lines
ripseek read --json src/main.rs:8-20 src/lib.rs:1 |
  jq -r '"\(.path):\(.line): \(.text)"'
```

### Python

```python
import json
import subprocess

result = subprocess.run(
    ["ripseek", "--json", "-F", "needle", "src"],
    capture_output=True,
    text=True,
    check=True,
)
for line in result.stdout.splitlines():
    record = json.loads(line)
    if record["type"] == "match":
        print(f"{record['path']}:{record['line']}: {record['text']}")
```

For pipe edits, serialize a list of dictionaries with keys `file`, `search`, and `replace` to `subprocess.run(["ripseek", "edit", "--stdin"], input=json.dumps(edits), text=True)` and inspect the returned exit code and diff. For agents that call `ripseek` as a tool, the same schemas are documented in [AI Agent Integration](/docs/ai-agents/); see [CLI Reference](/docs/cli-reference/) for the full flag tables.
