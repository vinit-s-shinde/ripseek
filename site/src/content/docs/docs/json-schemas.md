---
title: JSON Output & Tooling Schemas
description: Exact JSON and JSONL schemas for search, map, read, sym, blame, index, impact, impact --changed, test, pack, memory, report, edit, stats, timings, .ripseek state files, and exit codes.
---

`ripseek` emits newline-delimited JSON (JSONL) or single-line JSON when `--json` is passed across `search`, `map`, `read`, `sym`, `blame`, `index`, `impact` (including `impact --changed`), `test`, `pack`, `memory`, and `report`, consumes JSON for `edit` and `.ripseek/` config files, and prints condensed text for `diff`, `undo`, `err`, `lang`, and `update`. The stdout contract is consistent: **one standalone JSON object per stdout line**, no surrounding array, no summary footer, and diagnostics on stderr.

Rules that apply across all commands:

- **stdout is data only.** Warnings, errors, `--stats`, `--timings` records, and `edit` syntax warnings go to stderr.
- **JSONL is not an array.** Parse line by line; blank lines are not emitted by `--json`.
- **Field order is not part of the contract.** Parse by key and ignore unknown fields added in future releases.
- **Paths use the platform's display spelling** (`src/main.rs` on Unix, `src\main.rs` on Windows) unless a command strips a leading `./` or range suffix as noted below.
- **Exit codes:** `0` means the command completed (including a search with zero matches); `2` means a validation, argument, target, conflict, or fatal I/O error; `err` returns the wrapped command's exit code, and `test` without `--dry-run` returns the first failing selected test command's exit code. See [Exit codes](#exit-codes).

## Search JSONL (`ripseek --json`)

Each stdout line is one of six record types:

| `type` | Fields | Field types | Emitted by |
| --- | --- | --- | --- |
| `match` | `path`, `line`, `text`, `type` (plus `--shape`/`--dedup` fields below) | string, number (1-based), string, `"match"` | Content searches |
| `context` | `path`, `line`, `text`, `type` | string, number (1-based), string, `"context"` | Content searches with `-C N` where `N > 0` (omitted under `--shape` / `--dedup`) |
| `group_summary` | `group`, `hits`, `files`, `type` | `"test_or_generated"`, number, number, `"group_summary"` | Content searches with `--shape` when test/mock/generated hits exist |
| `file` | `path`, `type` | string, `"file"` | `-f` (file-name search), `-l` (files-with-matches), `--files-without-match` |
| `count` | `path`, `count`, `type` | string, number, `"count"` | `-c` (matching lines per file) |
| `search_no_match` | `results`, `scope`, `mode`, `pattern_mode`, `case_insensitive`, `filters`, `files_scanned`, `type` | `0`, `{base, paths}`, mode string, `"literal"`/`"regex"`, boolean, filter object, number, `"search_no_match"` | `--explain-no-match` (requires `--json` or `--agent`; conflicts with `--loc`) on a completed zero-match search |

```json
{"path":"src/main.rs","line":3,"text":"fn main() {","type":"match"}
{"path":"src/main.rs","line":4,"text":"    let cli = ripseek::Cli::parse();","type":"context"}
{"path":"src/main.rs","type":"file"}
{"path":"src/main.rs","count":1,"type":"count"}
{"type":"search_no_match","results":0,"scope":{"base":"/work/repo","paths":["src"]},"mode":"content","pattern_mode":"literal","case_insensitive":false,"filters":{"ext":"rs","types":[],"globs":[],"max_filesize":null,"hidden":false,"no_ignore":false,"follow":false,"outline":false},"files_scanned":12}
```

When `--shape` or `--dedup` is passed:
- `match` objects also include `group` (`"production"` or `"test_or_generated"`), optional `symbol` (`{kind, name?, signature, start_line, end_line}`), optional `similar_count` and `similar` (`[{"path": ..., "line": ...}]`) for collapsed near-duplicates, and optional `low_signal: true` on low-signal/generated lines.
- Context lines (`-C`) are suppressed whenever `--shape` or `--dedup` is active.

- **`text` is the full source line** with the trailing newline (and a CRLF carriage return) removed. JSON mode does not apply agent-mode 200-character truncation or whitespace trimming; passing `-a --json` still sets the agent default cap of 100 results unless `-m` is supplied, but `text` remains complete.
- **`line`** is 1-based. Content mode validates UTF-8 and skips files containing NUL bytes or invalid UTF-8; count/list modes work on raw bytes with binary detection.
- **`--sort`** emits records in deterministic path-then-line order. Without `--sort`, parallel worker completion order is nondeterministic. Finite caps select hits in traversal order; a finite-capped, `--follow`, symlink-root, or overlapping-root sorted search uses a single worker, while uncapped sorted searches scan in parallel and sort before rendering.
- **`--stats`** writes its counters to stderr, so stdout remains valid JSONL.

### `--explain-no-match` record

With `--explain-no-match`, a completed search that finds zero matches emits one `search_no_match` record instead of any match/context/group/file/count record:

- `results` is always `0`.
- `scope.base` is the process current working directory and `scope.paths` lists the search roots (or the default `.`).
- `mode` is `content`, `file_names`, `files_with_matches`, `files_without_match`, or `count`.
- `pattern_mode` is `"literal"` when `-F` is used and `"regex"` otherwise; `case_insensitive` records the resolved smart-case/explicit setting.
- `filters` contains `ext`, `types`, `globs`, `max_filesize`, `hidden`, `no_ignore`, `follow`, and `outline`.
- `files_scanned` is the scan counter after filters.

In CLI JSON mode the record is an ordinary JSONL object; in agent text mode it is prefixed `search_no_match\t` so it remains distinguishable from matches. A search that finds matches emits no diagnostic record. No record is emitted when `--max-results 0` or `--max-count 0` makes the empty result deliberate, and the record goes through the same budgeted writer as other output (`--max-tokens 0` or a budget too small for the record omits it). With diagnostics enabled, missing or inaccessible roots and unreadable traversal entries exit `2` instead of emitting a misleading zero-match record. Over MCP, `explain_no_match` requires no `json: true`; the record is appended as a second text content block and also exposed as `structuredContent`.

## Map JSONL (`ripseek map --json`)

Each stdout line is one file object; `--max-lines` caps the number of **file objects** in JSON mode (`0` emits zero objects; in text mode it counts outline lines only, excluding the project tree and headers). JSON mode never prints the project tree or `Code structure:` header. A single-file root ignores `--max-per-file`.

| Field | Type | Description |
| --- | --- | --- |
| `type` | `"file"` | Record type. |
| `path` | string | Path with a leading `./` stripped. |
| `language` | string | Built-in language name: `rust`, `java`, `python`, `typescript`, `tsx`, `go`, `c`, `bash`, `ruby`, `php`, or `javascript`; an installed optional pack ID; or a text/config language: `toml`, `json`, `markdown`, `astro`. |
| `line_count` | number | Number of lines in the decoded file. |
| `supported` | boolean | `true` when parsed by tree-sitter; `false` for recognized text/config files with an empty `symbols` array (unless an installed optional pack claims the extension). |
| `symbols` | array | Objects with `kind` (string), `line` (1-based number), optional `name` (string), and `signature` (string). |
| `symbols_omitted` | number (optional) | Present only when `--max-per-file` truncates this file's symbols in directory mode. |
| `symbols_total` | number (optional) | Present with `symbols_omitted`; total symbols available in the file. |

```json
{"type":"file","path":"src/lib.rs","language":"rust","line_count":640,"supported":true,"symbols":[{"kind":"import","line":4,"signature":"use std::fs;"},{"kind":"function","line":42,"name":"run","signature":"pub fn run(&self) -> Result<(), String>"}]}
{"type":"file","path":"Cargo.toml","language":"toml","line_count":42,"supported":false,"symbols":[]}
```

- **`symbols[].kind`** is one of `import`, `class`, `interface`, `struct`, `enum`, `trait`, `impl`, `function`, `method`. See [Supported Languages & Symbol Maps](/docs/languages/) for extraction rules.
- **`symbols[].name` is omitted** when the grammar does not expose a name (for example `import` and `impl`), rather than emitted as `null`.
- **Files are prioritized** by symbol count descending, then modification time descending, then path ascending before truncation.
- **Text/config files** are reported with `"supported": false` and only a path/line count. Other extensions are omitted entirely.
- **Index reuse and skipping:** with a fresh valid `.ripseek/index.bin`, `map` reuses indexed file metadata/symbols and parses only changed or unindexed files; missing, stale, corrupt, or out-of-scope indexes silently fall back to disk. `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` directories are always skipped below a directory root.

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

Session updates are serialized per session ID as a full load/observe/save transaction, so concurrent readers of the same explicit session cannot clobber each other; unchanged state is not rewritten. A single invocation reuses a canonical-path file cache (mapped/buffered bytes, line index, and revision hash) across targets. Over MCP, implicit `delta: true` reads keep `SessionState` in memory per connection and never write shared `.ripseek/sessions/` files; explicit `session` reads still use the on-disk store. A `read` request with `session` or `delta: true` is treated as non-read-only and is not cancellable mid-flight.

## Sym JSONL (`ripseek sym --json`)

Each stdout line is one of two record types:

| `type` | Fields | Description |
| --- | --- | --- |
| `"symbol"` | `path`, `name`, `kind`, `signature`, `start_line`, `end_line`, optional `body` | One extracted symbol definition. `path`, `name`, `kind`, and `signature` are strings; `start_line`/`end_line` are 1-indexed inclusive numbers. `body` is the full symbol body and is omitted when `--signature-only` is passed. |
| `"symbol_not_found"` | `name`, `suggestions` | Fresh-index miss with close candidates. `name` is the requested name and `suggestions` lists up to three deterministic non-`impl` names defined within scope. No symbol records are emitted; exit code is `0`. |

```json
{"type":"symbol","path":"src/lib.rs","name":"run","kind":"function","signature":"pub fn run(&self)","start_line":42,"end_line":58,"body":"pub fn run(&self) { ... }"}
{"type":"symbol_not_found","name":"runn","suggestions":["run","runner"]}
```

In text mode a fresh-index miss with suggestions prints ``symbol '<name>' not found. Did you mean: `<candidate>`, ...?`` and exits `0`. A miss with no suggestions (including disk-only lookup without a fresh index) prints nothing and still exits `0`; empty names and missing paths exit `2`. Over MCP, a miss with suggestions returns normal output plus `_meta["ripseek/recovery"]` (`symbol_not_found`, parameter `name`), while a miss with no suggestions is a tool error.

## Index JSON (`ripseek index --json`)

- **Build (`ripseek index --json`):** `{"type":"index","files_indexed","files_reused","files_removed","files_total","files_added","files_modified","symbols","imports","edges","index_size","elapsed_ms","schema_version","rebuilt","full_rebuild","diagnostics"}`
  - `schema_version` is `4`; older schema versions are rebuilt from source by a normal build.
  - `rebuilt` and `full_rebuild` are equal booleans in build output: both are `true` when no existing mapped archive was loaded for incremental reuse (first build, `--rebuild`, or an unreadable archive), and `false` when an existing archive was loaded (incremental update or unchanged reuse).
  - `diagnostics` is `{"generation","stamp_status","metadata_status","skipped_files","cache_reuse":{"metadata","hash"},"fallback_reason","stages"?}`. `generation` is the payload digest hex; `stamp_status`/`metadata_status` are one of `"valid"`, `"missing"`, `"unreadable"`, `"invalid"`, `"stale"`, `"failed"`; `cache_reuse` counts files reused via metadata fast path vs content hash; `fallback_reason` is a stable reason string or `null`; `skipped_files` counts candidates filtered out before extraction.
  - `stages` is present when `--timings` is passed with `discover_ms`, `load_existing_ms`, `read_extract_ms`, `graph_ms`, `save_index_ms`, `save_sidecars_ms`, and `total_ms`.
  - When every candidate matches the existing version 4 archive and `index.meta` one-to-one (strictly sorted paths; path, language, grammar digest, size, nonzero mtime, and SHA-256 hash), the archive and sidecars are kept byte-for-byte: `files_indexed: 0`, `files_reused: <file count>`, `files_removed: 0`, `files_added: 0`, `files_modified: 0`, existing symbol/import/edge counts, `schema_version: 4`, and `rebuilt`/`full_rebuild: false`.
- **Stats (`ripseek index --stats --json`):** `{"type":"index_stats","files","symbols","imports","raw_calls","edges","schema_version","index_size","health"}`. `health` is `{"generation","stamp_status","metadata_status","archive_validation","archive_load_ms","metadata_load_ms"}`, where `generation` is the payload digest hex and `archive_validation` is `"stamp"` or `"payload_digest"`. Read-only and does not check source freshness; exits `2` only for load failures (missing/corrupt/IO).
- **Freshness check (`ripseek index --check --json`):** `{"type":"index_check","status":"fresh|stale|missing|corrupt","added","modified","removed","files_total","schema_version","index_size","message","health","source_validation"}`. `schema_version` and `message` may be `null` when unavailable; unavailable sizes are `0`. `health` has the same shape as `--stats`; `source_validation` is `{"metadata_matches","contents_checked","skipped_candidates","walk_ms","validation_ms"}` when a usable archive was loaded, or `null` otherwise. `status: "fresh"` exits `0`; `stale`, `missing`, and `corrupt` still emit the JSON record when `--json` is passed and exit `2` with a stderr hint (`ripseek index` or `ripseek index --rebuild` for corrupt). Over MCP, a non-fresh check is a tool error whose first content block ends with `index exited with status 2` and whose `_meta["ripseek/recovery"]` category is `index_missing`, `index_stale`, or `index_corrupt`.

## Repository line counts JSON (`ripseek index --loc --json`)

All repository LOC modes return the same object shape, including CLI `ripseek index --loc [--loc-cached|--loc-refresh]`, search `-c PATTERN --loc`, and MCP `index` with `loc: true, json: true`. `extensions` maps lowercase extensions to counts, using `(no extension)` for files without an extension. Each row and the grand `total` use `files`, `code`, `blank`, and `total` integer fields, where `total == code + blank` and `code` counts all nonblank physical lines (comments included).

```json
{"type":"loc","extensions":{"rs":{"files":2,"code":9,"blank":3,"total":12}},"total":{"files":2,"code":9,"blank":3,"total":12}}
```

- **Live scans** (`index --loc`, search `-c PATTERN --loc`, MCP `loc: true`) group physical lines by case-insensitive extension, skip NUL-containing files, respect ignore rules, and need no graph index. Search `-c --loc` applies search filters before counting; LOC mode hard-filters only `.git` and `.ripseek` directories, not the broader `map`/`index`/`pack` hard-skip list.
- **`--loc-refresh`** always scans live and atomically writes or replaces `.ripseek/loc-v1.json`.
- **`--loc-cached`** returns the saved snapshot only when `.ripseek/loc-v1.json` exists and is structurally valid. A missing snapshot emits warning `LOC snapshot unavailable (<error>); scanning live files` to stderr, returns live counts, and atomically **seeds** a new `.ripseek/loc-v1.json`. An existing malformed/invalid snapshot warns and returns live counts **without rewriting** it; run `--loc-refresh` to replace it. Over MCP, the warning is returned in a second content block and a missing snapshot is likewise seeded while an existing invalid snapshot is left untouched.
- **Snapshot format:** `.ripseek/loc-v1.json` is a JSON object mapping lowercase extension keys (or `(no extension)`) to `{ "files": number, "code": number, "blank": number, "total": number }`. A snapshot is invalid if a group has `files == 0`, `code + blank != total`, or aggregate counts overflow. Snapshots have no source-freshness metadata and reflect the last write; ordinary `index` builds, searches, and reuse tools never read or write them.

## Impact JSON (`ripseek impact <SYMBOL> --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"impact"` |
| `target` | `{id, name, qualified, kind, path, line, end_line, signature, public}` |
| `direct_callers`, `transitive_callers`, `callees`, `transitive_callees` | Arrays of `{id, name, qualified, kind, path, line, end_line, distance, score, evidence}` (scores formatted to 6 decimals). `qualified` is always a string (the lexical owner-qualified name when available); `evidence` is an edge-evidence object or `null`. |
| `linked_tests` | Array of `{path, package, package_name, framework, symbols: [{name, kind, line, distance, direct, heuristic, evidence}]}` grouped by path. `package` is the workspace-relative package root (`.` for the workspace root), `package_name` is the nearest manifest name or `null`, `framework` is the adapter identifier (`cargo`, `vitest`, `jest`, `node`, `pytest`, `go`, `maven`, `gradle`, `java`, `rspec`, `minitest`, `phpunit`, or `unknown`), `heuristic` is true when the shortest caller path uses at least one heuristic graph hop, and `evidence` is the representative first-hop edge-evidence object or `null`. |
| `contracts` | Array of `{kind: "public_api" \| "type_declaration" \| "import", name: string \| null, path, line, signature}`. |
| `diffusion` | `{time, epsilon, iterations, visited, truncated}` |
| `counts` | `{direct_callers, transitive_callers, callees, transitive_callees, linked_tests, contracts}` |

## Changed-impact JSON (`ripseek impact --changed --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"impact_changed"` |
| `changed_files` | Array of `{path, ranges: [{side, start_line, end_line}]}` from the git diff. |
| `symbols` | Array of touched indexed symbols `{id, name, qualified, kind, path, line, end_line, signature, public}`. |
| `callers` | Array of impact nodes `{id, name, qualified, kind, path, line, end_line, distance, score, evidence}`. |
| `public_api_contracts` | Array of `{kind, name, path, line, signature}`. |
| `linked_tests` | Array of `{path, package, package_name, framework, symbols: [{name, kind, line, distance, direct, heuristic, evidence}]}` grouped by path; changed-impact aggregation keeps the preferred representative link (shorter distance, then non-heuristic on ties) and annotates metadata from the workspace root. |

## Test selection JSON (`ripseek test --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"test"` |
| `dry_run` | Boolean matching `--dry-run`. |
| `targets` | Array of `{path, package, package_name, framework, command, evidence, heuristic, direct, symbols}`. `command` is an argv string array; `symbols` lists linked symbol names; `evidence` is the representative first-hop edge-evidence object or `null`; `heuristic`/`direct` describe the representative link. Dry-run targets omit `exit_code`/`output`; executed targets add `exit_code` and compacted `output`. Targets are deduplicated and sorted by `(package, framework, command)`. |
| `exit_code` | `0` for successful selection/dry-run or no linked targets; otherwise the first failing selected command's exit code. |
| `message` | Present only when no linked test targets exist (`"no linked test targets found"`). |

## Pack JSON (`ripseek pack --query ... --json`)

Single JSON object:

| Field | Description |
| --- | --- |
| `type` | `"pack"` |
| `query` | Trimmed query string (the human header separately sanitizes newlines and quotes). |
| `max_tokens` | Positive rendered output token budget. |
| `snippets` | Array of `{name, kind, path, start_line, end_line, mode: "full" \| "signature", relevance, signature, body?, tokens, qualified?, evidence?}` (`body` included only when `mode == "full"`; `qualified` and `evidence` are included when available for the selected symbol). Snippets are ordered by relevance descending, then path/line/name/id. |
| `stats` | `{candidates, selected, dropped_boilerplate, duplicate_pairs, swaps, lexical_seeds, diffusion: {iterations, visited, truncated}}` |

- `stats.candidates` is the bounded candidate pool size (at most 200 QUBO candidates on either path); `stats.selected` matches the final rendered `snippets` count after token trimming. `stats.lexical_seeds` lists up to three seed names considered for diffusion (`hk-relax`), and `stats.diffusion` reports iterations, visited nodes, and truncation (`iterations: 0`, `visited: 0`, `truncated: false` on the disk fallback).
- `stats.dropped_boilerplate` counts generated/boilerplate snippets dropped before optimization; `duplicate_pairs` counts clone pairs found while building the pair matrix; `swaps` counts accepted 2-opt swaps after the greedy fill (up to 512 swaps).
- **Rendered cap:** trailing selected snippets are popped until the complete human or JSON envelope fits `max_tokens` (the empty-envelope check can yield empty output and still exit `0`). The indexed path caps roles at 260, seeds lexical candidates and bounded graph expansion/diffusion, groups reads by path through a one-file source cache, and caps source reads at 2 MiB. The fallback retains top seeds plus a bounded min-max heap of 200 signature candidates, replays the scan once only if the heap overflowed and the final lexical maximum differs from the initial normalizer, then uses the same QUBO/selection/render pipeline without creating an index.
- **Edge evidence:** when an indexed snippet has graph evidence, human output appends an indented representative edge line such as `  crate::a -> crate::b [resolved Import Call \`b\` src/lib.rs:42 bytes 100..101]`; JSON includes the optional `qualified` string and `evidence` object described below.

## Blame, Memory, and Report JSON

- **`ripseek blame --json` (JSONL):** `{"type":"blame","path","line","sha","author","date","text"}` (`date` uses `YYYY-MM-DD` adjusted by the author's timezone).
- **`ripseek memory list --json` (JSONL):** `{"type":"fact","glob","fact"}`
- **`ripseek memory check --json`:** With no paths, emits `{"type":"check","valid":true,"facts":N}`; with paths, emits `{"type":"fact_match","path","glob","fact"}` records (`glob` and `fact` are `null` when a path has no matching facts).
- **`ripseek report --json`:** Single object `{"type":"report","title","body","url","version","os","arch"}` with secrets and home paths redacted; when `--timings` metadata is supplied, `timings: {stages, counters}` is included.

### Edge evidence object

`evidence` on impact nodes, linked-test symbols, test targets, and pack snippets is either `null` or:

| Field | Type | Description |
| --- | --- | --- |
| `source` | string | Source symbol qualified name. |
| `target` | string | Target symbol qualified name (or spelling when unresolved). |
| `path` | string | Display path of the reference site. |
| `spelling` | string | Reference spelling as written in source. |
| `kind` | string | `"call"`, `"method"`, `"type"`, or `"identifier"`. |
| `resolution` | string | Lexical/import resolution: `"import"`, `"alias"`, `"path"`, `"local"`, `"receiver"`, `"same_file"`, `"name"`, or `"import_stem"`. |
| `heuristic` | boolean | `true` for heuristic name/same-file/import-stem matches. |
| `line`, `end_line` | number | 1-based inclusive line span. |
| `start_byte`, `end_byte` | number | 0-based half-open file-relative byte offsets. |

## Tool timings JSONL (`--timings`)

`--timings` is available on `sym`, `map`, `edit`, search with `--shape`, `index` builds, and `report`. For tool commands, stdout stays unchanged and one compact JSONL record is written to **stderr**:

```json
{"type":"timings","tool":"map","index_used":true,"generation":"0f3d...","stamp_status":"valid","metadata_status":"valid","fallback_reason":null,"stages":{"open_ms":0.42,"work_ms":12.7,"total_ms":13.12},"counters":{"indexed_files":180,"indexed_symbols":1240,"disk_files":0,"disk_parses":0,"fallbacks":0}}
```

- `tool` is the command name; `index_used` reports whether a fresh validated index was reused; `generation` is the payload digest hex (`null` when not applicable); `stamp_status`/`metadata_status`/`fallback_reason` mirror index cache diagnostics (`stamp_status`/`metadata_status` are `null` when no index was opened).
- `stages` contains `open_ms`, `work_ms`, and `total_ms` for tool commands; build records use the build stage set (`discover_ms`, `load_existing_ms`, `read_extract_ms`, `graph_ms`, `save_index_ms`, `save_sidecars_ms`, `total_ms`).
- `counters` contains `indexed_files`, `indexed_symbols`, `disk_files`, `disk_parses`, and `fallbacks`.
- `report --timings` does not emit a stderr record; it embeds validated timing metadata in the report as described below.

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

`edit` accepts JSON input from `--stdin` or `--patch-file <PATH>`, or a reusable plan token from `--plan <TOKEN>` (optionally together with the payload); it has no `--json` output flag. `--dry-run` validates, prints the diff, and emits a plan token on stderr without writing files, running hooks, or creating checkpoints.

### Input schema

The payload must be a JSON **array** of objects:

| Field | Type | Constraints |
| --- | --- | --- |
| `file` | string | Required. Path to a readable UTF-8 text file (or symlink target). Missing/unreadable files abort the whole batch. |
| `search` | string | Required and non-empty. Treated as a literal, not a regex. Must match **exactly once** per file after earlier edits in the batch are applied. |
| `replace` | string | Required; may be empty to delete text. |
| `expected_hash` | string (optional) | Expected full-file revision: SHA-256 with 64 hex characters or a unique 12-64 hex prefix, optionally prefixed with `@` or `sha256:`. Mismatch is a `revision_mismatch` conflict. |
| `expected_span` | object/array (optional) | Expected 0-based half-open byte span of the resolved match in the original file: `{"start":N,"end":N}`, `{"start_byte":N,"end_byte":N}`, or `[N,N]`. Mismatch is a `span_mismatch` conflict. |
| `expected_symbol` | string (optional) | Expected exact enclosing non-import declaration name for the resolved match (non-empty). Mismatch is a `symbol_mismatch` conflict. |

```json
[
  { "file": "src/main.rs", "search": "old_call()", "replace": "new_call()" },
  {
    "file": "src/lib.rs",
    "search": "let value = 1;",
    "replace": "let value = 2;",
    "expected_hash": "@<12-or-more-hex-prefix>",
    "expected_span": { "start": 24, "end": 37 },
    "expected_symbol": "demo"
  }
]
```

- Unknown extra fields are ignored and null guard fields are treated as omitted. An empty array is a successful no-op (exit `0`, no output, no file access).
- Malformed JSON, a non-array root, non-object items, missing fields, non-string fields, invalid guard values, and empty `search` fail with exit `2` before any write.
- If no exact match exists, a whitespace-normalized fallback (literal chunks with whitespace runs replaced by `\s+`) is attempted once. It must also match exactly once.
- Guards are checked against the original file before the replacement is applied: `expected_hash` → resolved match/span → `expected_span` → `expected_symbol`.
- All validation errors and conflicts across the batch are collected; on failure, stdout is empty, stderr prints `edit aborted (N problem(s)); no files were modified:` plus each problem, and exit code is `2`.

### Conflicts and plan tokens

Precondition, plan, match, and lookup conflicts are typed records. Over MCP they are attached as `structuredContent`:

```json
{
  "type": "edit_conflict",
  "conflicts": [
    {
      "type": "edit_conflict",
      "kind": "stale_plan",
      "cause": "revision",
      "edit": 1,
      "file": "src/lib.rs",
      "message": "conflict: ...",
      "expected_revision": "<planned full sha256>",
      "latest_revision": "<current full sha256>",
      "expected_range": { "start_byte": 0, "end_byte": 3, "start_line": 1, "end_line": 1 },
      "affected_range": { "start_byte": 24, "end_byte": 37, "start_line": 2, "end_line": 2 },
      "plan": true
    }
  ]
}
```

Each conflict record has `type: "edit_conflict"`, `kind` (`revision_mismatch`, `span_mismatch`, `symbol_mismatch`, `stale_plan`, `plan_mismatch`, `ambiguous_match`, or `not_found`), `edit` (1-based), `file`, and `message`, plus optional `cause`, `expected_revision`, `latest_revision` (full current SHA-256), `expected_range`, `affected_range`, `expected_symbol`, `actual_symbol`, and `plan` (`true` for plan failures). Ranges use `start_byte`/`end_byte` (0-based byte offsets) and `start_line`/`end_line` (1-based inclusive).

A dry-run plan token has the form `rsp1.<hex-encoded JSON plan>.<sha256-checksum>`. The plan stores the ordered operations (`file`, canonical `path_key`, `search`, `replace`, full original `expected_hash`, and resolved original-byte `span`). Committing with `--plan <TOKEN>` revalidates payload match (when payload is also supplied), original revision hashes, and resolved spans before hooks, checkpoints, or writes; stale plans fail before any write. Over MCP, standalone plan commits pass `operations: []` with `plan`, and plan operations are confined to the workspace root.

### Output

On success, changed files print a compact unified diff to stdout; unchanged files print nothing:

```diff
--- src/main.rs
+++ src/main.rs
@@ -10,1 +10,1 @@
-    old_call();
+    new_call();
```

- With `--timings`, a `type: "timings"` JSONL record with `tool: "edit"` is written to stderr; stdout remains the unified diff only.
- `---`/`+++` use the file path spelling from the first edit for each canonical file.
- One hunk covers the changed middle between the common line prefix and suffix. The header uses `@@ -oldStart,oldLen +newStart,newLen @@` (1-based when that side is non-empty).
- Lines start with ` ` (context), `-` (removed), or `+` (added). Very large changed middles (more than 250,000 LCS cells) switch to a linear all-removals-then-all-additions rendering.
- Changed files are reparsed with tree-sitter and original `ERROR` byte/line spans are mapped forward through the sequential edits; diagnostics touched by an edited span are dropped, moved pre-existing errors are ignored, and only newly introduced `ERROR` spans print `warning: <file>: edit introduced syntax error(s) at line(s) ...` to stderr. They do not block the write. Warnings are advisory — run your compiler and tests.
- On `--dry-run`, successful validation prints the same diff to stdout and `plan: rsp1.<payload>.<checksum>` to stderr (over MCP, appended to the tool text), with no hooks, checkpoint, or file writes.
- Matched scoped facts from `.ripseek/facts.json` print to stderr as `fact [<glob>] <fact>`. Hook status and compressed hook output print to stderr as `hook[phase:name] PASS|FAIL (exit=n, strict=bool)`.

## Workspace state & config files (`.ripseek/`)

- **`.ripseek/index.bin`:** 64-byte binary header (`RIPIDX\0\0` magic, schema version `4`, flags `0`, payload length, reserved `0`, SHA-256 checksum) followed by a zero-copy `rkyv`-archived symbol/import/qualified-reference and CSR call-graph payload mapped via `memmap2`, including lexical owners, qualified names, reference spans, and sorted symbol-name/file-name/stem postings for exact lookup without scanning all symbols.
- **`.ripseek/index.stamp` / `.ripseek/index.meta`:** best-effort sidecars that skip re-hashing unchanged index payloads and enable metadata-first freshness checks; `index.meta` records per-file size, nonzero mtime, hash, language, and optional grammar-pack digest so cached files are re-extracted when a pack changes. A strictly sorted unchanged archive matching these sidecars one-to-one is reused byte-for-byte without rewriting either sidecar.
- **`.ripseek/loc-v1.json`:** JSON object mapping lowercase extensions (plus `(no extension)`) to `{ "files": number, "code": number, "blank": number, "total": number }`. Written atomically by `--loc-refresh` (always) or seeded by `--loc-cached` when the snapshot is missing; an existing invalid snapshot is not rewritten by `--loc-cached`. Valid groups require `files > 0`, `code + blank == total`, and no aggregate overflow. No source-freshness metadata is stored.
- **`.ripseek/hooks.json`:** `{ "rollback_on_fail": false, "max_output_chars": 2000, "pre": [...], "post": [...] }` where each hook object is `{ "name"?: string, "command": string | string[], "strict"?: true }`. `max_output_chars` allows `1..=1,000,000`.
- **`.ripseek/facts.json`:** `{ "version": 1, "facts": [{ "glob": string, "fact": string }] }`.
- **`.ripseek/sessions/<ID>.json`:** Pretty JSON `{ "version": 1, "session": "<ID>", "files": { "<key>": { "hash": "<sha256>", "full": bool, "ranges": [[start, end]] } } }`. Explicit sessions are updated under a per-session lock; unchanged saves are skipped and malformed files exit `2`. Implicit MCP `delta: true` reads keep this state in memory per connection instead.
- **`.ripseek/undo/<batch-id>/`:** Stores `manifest.json` (version `2`, batch timestamp, status, and file records with relative paths, permissions, sizes, before/`after_hash` SHA-256 digests, snapshot paths, and per-file outcomes; legacy version `1` remains readable), append-only `journal.ndjson` events (`status` plus `outcomes`), and `files/NNNN.snapshot` / `files/NNNN.after` byte copies. Commit failures record per-file outcomes and roll back replaced files; restore only rewrites files matching the expected after-edit revision and keeps conflicting checkpoints unless `--force` is used.

## MCP recovery metadata

Recoverable MCP tool failures return a normal tool result with `isError: true`. The first text content block contains the error message followed by the report-hint line. If recovery `suggestions` is non-empty, a second text block contains `Hint: <first suggestion>`. Whenever recovery metadata exists (even with zero suggestions), it is attached as `result._meta["ripseek/recovery"]`:

| Field | Type | Description |
| --- | --- | --- |
| `category` | string | Stable machine-readable reason. |
| `parameter` | string | Offending parameter/field to fix (e.g. `path`, `paths`, `pattern`, `symbol`, `file`, `name`, `index`, `arguments`). |
| `suggestions` | string[] | Zero or more human-readable correction hints; the first is repeated in the `Hint:` block. |
| `next_call` | object (optional) | Direct follow-up call `{ "name": string, "arguments": object }`, currently used for missing/stale/corrupt index failures (`index` with `{}` or `{"rebuild": true}`). |

- Categories include `invalid_argument`, `invalid_path`, `missing_argument`, `unknown_tool`, `invalid_pattern`, `pattern_too_large`, `search_execution`, `symbol_not_found` (parameter `symbol` for `impact`, `name` for `sym`), `ambiguous_symbol` (`file`), `index_missing`/`index_stale`/`index_corrupt`/`index_io` (`index`), and `invalid_argument` on `arguments` for ambiguous argument-deserialization failures.
- **Unknown tool** is the exception: it returns an MCP protocol error (`McpError::invalid_params`, message `tool not found`) with error data `{"ripseek/recovery": ...}` rather than a tool result.
- **Argument deserialization** failures are tool-level errors starting `failed to deserialize parameters:`. The server derives recovery from the tool schema only when a single missing required argument, invalid enum value, or invalid JSON type is identifiable; multiple mismatches fall back to `invalid_argument` on `arguments`.
- **Successful near-miss:** an indexed `sym` miss with close candidates succeeds and attaches `symbol_not_found` (`name`) with suggestions ``Set name to `<candidate>`.``; a miss with no suggestions is a tool error. An MCP `search` with `explain_no_match` appends the `search_no_match` JSON record as a second text block and exposes it as `structuredContent` instead of using recovery metadata.
- **Index check/stats:** a non-fresh `index --check` returns a tool error whose first block contains the check output and `index exited with status 2`, with `index_missing`/`index_stale`/`index_corrupt` and the corresponding `next_call`; `index --stats` load failures use `index_missing`/`index_corrupt`/`index_io`.

## Err output (`ripseek err`)

`err` has no JSON mode. It writes condensed, filtered text to stdout (possibly empty) and preserves the wrapped command's exit code. If the spawned command fails to start or the command list is empty, it exits `2` with an error. See [err, diff & blame](/docs/commands/err-and-git/) for the filtering rules.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Command succeeded (`search` including zero matches and `--explain-no-match` zero-result records; `map` including a non-empty directory root at `--max-lines 0`; `read` with optional warnings; empty/no-op, successful dry-run, or applied `edit`; `sym` including zero matches and fresh-index miss suggestions; `diff`/`blame`; `index` build/stats/`--check` fresh/`--loc`/LOC snapshot fallback; `impact` including `--changed`; `pack` including zero-index fallback and too-small budget; `test --dry-run` or no linked targets; `lang`; `update` including `--check`; `undo`; `memory`; `report`; `setup`; `err` wrapping `0`). |
| `2` | CLI parsing/validation error, invalid regex/glob/type/size/threads, `--explain-no-match` without `--json`/`--agent` or combined with `--loc`, invalid `--loc-cached`/`--loc-refresh` combinations, missing/corrupt index where required (`index --stats`/`--check`, `impact`, `test`; `pack` falls back to disk), missing root, unknown/ambiguous symbol, empty/invalid query or token budget, `read` target or malformed session error, `edit` precondition/plan conflict, invalid plan token, search conflict, or strict hook failure, `diff`/`blame` missing `git`/non-repo, `undo`/`memory` tamper or schema error, `lang`/`update` verification or network failure, `test` selection or spawn failure, `serve` startup failure, or `err` spawn failure. |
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

For pipe edits, serialize a list of dictionaries with keys `file`, `search`, and `replace` (plus optional `expected_hash`, `expected_span`, and `expected_symbol` guards) to `subprocess.run(["ripseek", "edit", "--stdin"], input=json.dumps(edits), text=True)` and inspect the returned exit code and diff. For agents that call `ripseek` as a tool, the same schemas are documented in [AI Agent Integration](/docs/ai-agents/); see [CLI Reference](/docs/cli-reference/) for the full flag tables.
