---
title: CLI Reference (Cheat Sheet)
description: 'Crisp quick-lookup reference: command synopsis, command-to-page links, the `--` literal-word rule, size grammar, smart-case rules, the 22 language presets, and the complete exit-code matrix. Detailed flag tables and examples live on the dedicated command pages.'
---

# CLI Reference (Cheat Sheet)

This page is a quick-lookup summary. Detailed flag tables, recipes, examples, edge cases, and exit-code notes for each command live on its dedicated page under [/docs/commands/](/docs/commands/).

## Command synopsis

```
ripseek [OPTIONS] [PATTERN] [PATHS]...
ripseek index [PATH] [--rebuild | --stats | --check | --loc [--loc-cached | --loc-refresh]] [--json] [--timings]
ripseek -c PATTERN [PATHS]... --loc [--json]
ripseek impact <SYMBOL> [PATH] [--file <PATH>] [--depth N] [--time T] [--epsilon EPS] [--json]
ripseek impact --changed [PATH] [--staged] [--depth N] [--time T] [--epsilon EPS] [--json]
ripseek test [--dry-run] [--staged] [--json]
ripseek pack --query <TEXT> [PATH] [--max-tokens N] [--json]
ripseek map [PATH] [--max-lines N] [--max-filesize SIZE] [--max-per-file N] [--json] [--timings]
ripseek read <TARGETS>... [--skip N] [--limit N] [--lines START-END] [--json] [--session <ID>] [--delta]
ripseek edit ((--stdin | --patch-file <PATH>) [--plan <TOKEN>] | --plan <TOKEN>) [--dry-run] [--no-hooks] [--rollback-on-hook-fail] [--timings]
ripseek undo [--list] [--id <BATCH_ID>] [--dry-run] [--force]
ripseek memory [add <GLOB> <FACT> | list [--json] | check [PATHS]... [--json]]
ripseek err [--warnings] -- <COMMAND>...
ripseek setup [--global | --project] [--mcp] [--dry-run] [--yes]
ripseek report [--command <COMMAND>] [--error <TEXT>] [--notes <TEXT>] [--timings <TIMINGS>] [--json]
ripseek sym <NAME>... [PATH] [--json] [--signature-only] [--timings]
ripseek diff [PATH] [--staged] [--stat]
ripseek blame <PATH>[:START-END] [--json]
ripseek serve --mcp [--root PATH]
ripseek update [--check | --force]
ripseek lang list [--installed | --available]
ripseek lang install <LANG>
ripseek lang add <FILE> [--catalog <PATH>]
ripseek lang update [<LANG> | --all]
ripseek lang remove <LANG>
ripseek lang info <LANG>
```

Search flags and subcommands cannot be combined. Use `--` before a literal subcommand word such as `index`, `read`, `serve`, or `update`, or a pattern that starts with `-`. Search accepts one or more `PATHS...` per invocation.

## Command → documentation page

| Command | Aliases | Dedicated page |
| --- | --- | --- |
| `ripseek [OPTIONS] [PATTERN] [PATHS]...` (flat search) | — | [search](/docs/commands/search/) |
| `ripseek map [PATH]` | — | [map & sym](/docs/commands/map/) |
| `ripseek sym <NAME> [PATH]` | — | [map & sym](/docs/commands/map/) |
| `ripseek read <TARGETS>...` | — | [read](/docs/commands/read/) |
| `ripseek edit` | — | [edit & undo](/docs/commands/edit/) |
| `ripseek undo` | — | [edit & undo](/docs/commands/edit/) |
| `ripseek err -- <COMMAND>...` | — | [err, diff & blame](/docs/commands/err-and-git/) |
| `ripseek diff [PATH]` | — | [err, diff & blame](/docs/commands/err-and-git/) |
| `ripseek blame <PATH>[:START-END]` | — | [err, diff & blame](/docs/commands/err-and-git/) |
| `ripseek memory` | — | [memory, setup & report](/docs/commands/memory-setup-report/) |
| `ripseek setup` | — | [memory, setup & report](/docs/commands/memory-setup-report/) |
| `ripseek report` | `feedback` | [memory, setup & report](/docs/commands/memory-setup-report/) |
| `ripseek index [PATH]` | — | [index, impact & pack](/docs/commands/) |
| `ripseek impact <SYMBOL>` / `impact --changed` | `graph`, `deps` (`--changed` included) | [index, impact & pack](/docs/commands/) |
| `ripseek test [--dry-run]` | — | [index, impact & pack](/docs/commands/) |
| `ripseek pack --query <TEXT>` | `budget` | [index, impact & pack](/docs/commands/) |
| `ripseek serve --mcp` | — | [serve --mcp](/docs/commands/mcp/) |
| `ripseek update` | — | [update](/docs/commands/update/) |
| `ripseek lang <list\|install\|add\|update\|remove\|info>` | — | [optional grammar packs](/docs/languages/#optional-grammar-packs) |

`err`, `setup`, `test`, `lang`, and `update` are CLI-only, and the MCP `impact` tool resolves a single symbol only (`impact --changed`/`--staged` are CLI-only). See [optional grammar packs](/docs/languages/#optional-grammar-packs). `serve --mcp` starts the server that exposes the 13 MCP tools.

## `--` literal-word rule

In flat search mode, Clap treats the first positional argument as a subcommand when it matches a known subcommand name. To search for the literal word `map`, `read`, `edit`, `err`, `serve`, etc. (or any pattern beginning with `-`), place `--` before it:

```bash
ripseek -a -- "map" .
ripseek -a -- "-weird-flag" .
```

## Size grammar

An unsigned integer (no decimals or negatives) followed by an optional case-insensitive suffix:

| Suffix | Meaning |
| --- | --- |
| none / `B` | bytes (`×1`) |
| `K` / `KB` / `KiB` | ×1024 |
| `M` / `MB` / `MiB` | ×1024² |
| `G` / `GB` / `GiB` | ×1024³ |

Whitespace before the suffix is allowed (`1 KiB`). Invalid or overflowing values exit `2`. Used by `--max-filesize` (search: no default; map: default `2M`).

## Smart-case rules

Smart-case is the default for regex and fixed-string searches:

| Pattern | Behavior |
| --- | --- |
| `needle` | Case-insensitive |
| `Needle` | Case-sensitive |
| `-i Needle` | Case-insensitive (explicit override) |
| `-s needle` | Case-sensitive (explicit override) |
| `-F needle` | Literal, case-insensitive |
| `-F Needle` | Literal, case-sensitive |

`-i` and `-s` conflict. Escaped characters inside regex patterns are skipped when detecting uppercase literals, so `\S` does not force case-sensitive matching while `\\S` does.

## 22 language presets (`-t, --type`)

Multiple `-t` flags are OR-ed; combining `-t` with `-e` requires both filters to pass. Names and aliases are case-insensitive; unknown names exit `2`.

| Preset | Aliases | Extensions |
| --- | --- | --- |
| `rust` | `rs` | `.rs` |
| `java` | — | `.java` |
| `python` | `py` | `.py`, `.pyi` |
| `typescript` | `ts` | `.ts`, `.tsx`, `.mts`, `.cts` |
| `javascript` | `js` | `.js`, `.jsx`, `.mjs`, `.cjs` |
| `go` | — | `.go` |
| `c` | — | `.c`, `.h` |
| `cpp` | `c++`, `cxx` | `.cpp`, `.cc`, `.cxx`, `.hpp`, `.hh`, `.hxx`, `.h` |
| `csharp` | `cs`, `c#` | `.cs` |
| `ruby` | `rb` | `.rb`, `.rake` |
| `php` | — | `.php` |
| `kotlin` | `kt` | `.kt`, `kts` |
| `swift` | — | `.swift` |
| `shell` | `sh`, `bash` | `.sh`, `.bash`, `.zsh`, `.fish` |
| `html` | — | `.html`, `.htm` |
| `css` | — | `.css` |
| `json` | — | `.json` |
| `yaml` | `yml` | `.yaml`, `.yml` |
| `toml` | — | `.toml` |
| `markdown` | `md` | `.md`, `.markdown` |
| `sql` | — | `.sql` |
| `xml` | — | `.xml` |

Tree-sitter parsing (`map`, `sym`, `search --shape`, `index`/`impact`/`test`/`pack`, and `edit` syntax checks) covers ten built-in language families / eleven grammar variants: Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP. 23 additional languages and formats (`cpp`, `csharp`, `kotlin`, `swift`, `fish`, `html`, `css`, `json`, `yaml`, `toml`, `markdown`, `sql`, `xml`, `scala`, `groovy`, `clojure`, `dart`, `lua`, `zig`, `astro`, `vue`, `scss`, `graphql`) are available as optional verified grammar packs via `ripseek lang`. See [Supported Languages & Symbol Maps](/docs/languages/).

## Exit-code matrix

| Code | Meaning |
| --- | --- |
| `0` | Command succeeded — including a search with zero matches or an `--explain-no-match` zero-result record, `map` (including a non-empty directory root at `--max-lines 0`), `read` (with optional warnings), empty/no-op or applied `edit`, `sym` (including zero matches and fresh-index near-name suggestions), `diff`/`blame`, `index` build/stats/`--check` fresh/LOC (live, cached, seeded fallback, or refresh), `impact` (single symbol or `--changed`), `test` (dry-run, no targets, or passing targets), `pack` (including zero-index fallback and a budget too small for the envelope), `undo`, `memory`, `report`, `setup`, `lang` list/info/remove and completed install/add/update, `update` (including `--check` and already-up-to-date), and `err` wrapping a `0` child. |
| `2` | CLI/validation error — bad flags/threads/size/type/glob/regex, `--explain-no-match` without `--json`/`--agent` or combined with `--loc`, invalid `--loc-cached`/`--loc-refresh` combinations, missing path/file, `read` invalid range or malformed session, `edit` conflict or strict hook failure, missing/corrupt index where required (`index --stats`/`--check`, `impact`, `test`; `pack` falls back to disk scoring), git failure (`impact --changed`/`test`), unknown/ambiguous or empty symbol, empty/stopword-only `pack --query` or `--max-tokens 0`, `diff`/`blame` missing `git` or non-repo, `undo`/`memory` tamper or schema error, `lang` invalid or unverified pack/catalog/fetch failure, `update` network/verification/package-manager refusal, `serve` startup failure, `err`/`test` spawn failure, or, with `--explain-no-match`, a missing/non-directory search root or unreadable traversal entry. |
| Child code (OS-defined) | `err` returns the wrapped command's exit code; `test` returns the first failing selected target's exit code. On Windows the full process exit code is preserved; on Unix signal termination maps to `128 + signal` (for example `SIGKILL` → `137`). |

Notable consequences:

- Unlike `grep`, **no matches is exit code `0`**. Scripts should inspect stdout or JSONL records rather than relying on exit code `1`.
- `edit` conflicts and validation failures exit `2` and leave all target files untouched.
- `err` uses stdout for rendered errors and preserves the child's status, so it composes directly in CI and agent tool calls.

## Zero-match diagnostics (`--explain-no-match`)

`--explain-no-match` requires `--json` or `--agent` and conflicts with flat `--loc` (`-c PATTERN --loc`). When a completed search finds zero matches, it emits one `search_no_match` JSON record describing the root scope, mode, literal/regex setting, smart-case result, active filters, and `files_scanned` (full schema in [JSON Output & Tooling Schemas](/docs/json-schemas/)).

- **`--json`:** the record is an ordinary JSONL line on stdout.
- **`--agent`:** the record is prefixed `search_no_match\t` so wrappers can distinguish it from matches.
- **Suppression:** no record is emitted when matches exist, when `--max-results 0` or `--max-count 0` makes zero results deliberate, or when the token budget (`--max-tokens 0` or too small for the record) suppresses it.
- **Diagnostics fail loudly:** with diagnostics enabled, missing or non-directory search roots and unreadable traversal entries exit `2` instead of producing a misleading zero-match record. Missing roots fail with parameter `paths`; unreadable entries fail as a search execution error.

## Reuse timings and index health (`--timings`)

`--timings` is opt-in and never changes stdout:

- **Tool commands (`sym`, `map`, `edit`, search with `--shape`):** write one JSONL `type: "timings"` record to stderr with `tool`, `index_used`, `generation`, `stamp_status`, `metadata_status`, `fallback_reason`, `stages { open_ms, work_ms, total_ms }`, and `counters { indexed_files, indexed_symbols, disk_files, disk_parses, fallbacks }`.
- **`index` builds:** include an optional `stages` object in the JSON `diagnostics` (or print an `index stages:` line in text mode) with `discover_ms`, `load_existing_ms`, `read_extract_ms`, `graph_ms`, `save_index_ms`, `save_sidecars_ms`, and `total_ms`. `index --stats` and `--check` report `health` (`generation`, `stamp_status`, `metadata_status`, `archive_validation`, load timings), and `--check` also reports `source_validation`.
- **`report --timings <TIMINGS>`:** accepts inline JSON (including `{"timings":{"stages":{...},"counters":{...}}}`), `key=value` pairs (whitespace/comma/semicolon separated, optional `stages.`/`counters.` prefixes and `ms` suffix), or `@FILE` (read up to 64 KiB). Only allowlisted stage/counter names and finite non-negative numbers up to `1e12` are kept; unknown or malformed entries are silently ignored, and if nothing valid remains the report omits timing metadata. JSON reports include `timings`, and Markdown reports add a `## Timing metadata` section with `### Stages` and `### Counters`.

Full field lists are in [JSON Output & Tooling Schemas](/docs/json-schemas/).

## Error hints and correction metadata

On a CLI error, the message goes to stderr followed by the report hint and exit code `2`. In addition, `ripseek` prints advisory `Hint:` lines when a deterministic correction is available; stdout stays data-only.

- **Path hints:** `map` appends `Hint: Supply an existing file or directory for PATH.`; `index`, `impact`, and `pack` append `Hint: Supply an existing directory for PATH.`; `sym` appends `Hint: Supply an existing file or directory for --path.` These appear only when the underlying error is `path does not exist: ...` or `path is not a directory: ...`.
- **Argument hints:** Clap errors print a unique `Hint:` for a one-edit-away long flag or subcommand, a missing required argument, conflicting flags, invalid enum values (`Use one of ... for ...`), and invalid typed values such as `--threads`, `--max-filesize`, `read --lines`, `impact --depth`/`--time`/`--epsilon`, or `pack --max-tokens`.
- **Search regex hints:** an invalid search regex appends `Hint: Correct the regex, or pass --fixed-strings (-F) to search for the pattern literally.`
- **Index check hints:** `index --check` prints ``Hint: Run `ripseek index` for the same project root.`` for missing/stale indexes, or ``Hint: Run `ripseek index --rebuild` for the same project root.`` for corrupt indexes.
- **Symbol suggestions:** `impact` prints `Did you mean: ...?` for close unknown names and `use --file <PATH>` guidance for ambiguous names directly in the error message. A fresh-index `sym` miss with close candidates is a successful result on stdout (see [map & sym](/docs/commands/map/)).

## Output modes

| Mode | Flag(s) | Output |
| --- | --- | --- |
| Human (default) | none | `path:line:text` matches, `path-line-text` context, timing footer |
| Agent | `-a, --agent` | Compact `path:line:trimmed_text`, no footer, cap 100, 200-char line truncation |
| JSONL | `--json` | One standalone JSON object per line; no array, no footer; `--stats` goes to stderr |

`--explain-no-match` adds a `search_no_match` record in JSONL or agent mode when a completed search has zero results.

## Traversal, ordering, and budget bounds

- **Bounded parallel pipeline:** workers default to logical CPUs (`-j` overrides, must be `>= 1`). Parallel traversal sends complete per-file batches through an `mpsc::sync_channel` of capacity `workers.clamp(1, 8)` (1–8 batches). Ordinary CLI search renders those batches on the main thread inside `thread::scope` as they arrive — there is no dedicated output thread — and dropping the receiver on a token-budget stop wakes blocked workers.
- **`--sort`:** sorts hits by path then line number. A finite result cap (including `-a`'s default `100`), `--follow`, any symlink search root, or overlapping roots whose normalized spellings can compare equal force a single-worker sorted walk for deterministic selection/order. Otherwise an uncapped sorted search scans in parallel and sorts before rendering.
- **Collecting modes:** `--sort`, `--shape`, and `--dedup` collect hits before rendering. In those modes `--max-tokens` truncates rendered output after the scan but cannot stop scanning early; ordinary streaming modes observe the shared stop flag.
- **LOC snapshot behavior:** `index --loc` and `-c PATTERN --loc` scan live and never write the graph index. `index --loc --loc-refresh` always writes or replaces `.ripseek/loc-v1.json`; `index --loc --loc-cached` reads a structurally valid snapshot, or warns and live-scans when it is missing or invalid. A missing snapshot is seeded atomically from the fallback scan, while an existing invalid snapshot is left untouched (rerun with `--loc-refresh` to replace it). Ordinary `index` builds never read or write the LOC snapshot. See [index, impact & pack](/docs/commands/#repository-line-counts).

## Where the detail lives

- [search](/docs/commands/search/) — multi-path search, smart-case, `--shape`/`--dedup`, `--timings`, `--max-tokens`, `--outline`, `--stats`, full JSONL schema
- [map & sym](/docs/commands/map/) — tree-sitter outlines, symbol kinds, `sym <NAME>`
- [read](/docs/commands/read/) — line windows, `--session`/`--delta`, `@<short_hash>` stubs, facts
- [edit & undo](/docs/commands/edit/) — atomic batch edits, `.ripseek/hooks.json`, undo checkpoints
- [err, diff & blame](/docs/commands/err-and-git/) — error condensing, compact git views
- [index, impact & pack](/docs/commands/) — `.ripseek/index.bin`, LOC reports, Heat Kernel, changed impact, linked tests, context packing
- [memory, setup & report](/docs/commands/memory-setup-report/) — scoped facts, agent setup, bug reports
- [serve --mcp](/docs/commands/mcp/) — 13 MCP tools over stdio, warm index cache, LOC snapshot parameters, grammar refresh
- [Supported Languages](/docs/languages/) — built-in AST coverage, 23 optional grammar packs, `ripseek lang`
- [Workspace State (.ripseek/)](/docs/workspace-state/) — `.ripseek/` files and `.gitignore` guidance
- [JSON Output & Tooling Schemas](/docs/json-schemas/) — complete JSONL field definitions
