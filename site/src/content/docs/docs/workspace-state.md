---
title: Workspace State (.ripseek/)
description: Every file under `.ripseek/` — schema-v4 index.bin, index.stamp, index.meta, loc-v1.json, hooks.json, facts.json, sessions/, undo/ — with exact schema and reuse summaries, a recommended `.gitignore` split (commit for the team vs ignore locally), and derived-state cleanup/reset guidance.
---

# Workspace State (`.ripseek/`)

Optional repo-local state and configuration lives explicitly under `.ripseek/`. `ripseek` creates or loads these files only for the workflows that use them; there is no required global config (no `.ripseekrc`), no telemetry, and no background daemon.

## Files under `.ripseek/`

| File / directory | Created by | Purpose |
| --- | --- | --- |
| `.ripseek/index.bin` | `index` | Zero-copy schema-v4 `rkyv` + `memmap2` CSR call-graph index with lexical owners, qualified names, reference spans, per-edge evidence, and sorted symbol-name/file-name/stem postings (required by `impact`/`test`; used by `pack` when fresh with disk fallback, and reused automatically by `sym`/`map`/`search --shape`/`edit` when fresh). |
| `.ripseek/index.stamp` / `.ripseek/index.meta` | `index` | Best-effort sidecars that skip re-hashing unchanged index payloads and enable metadata-first freshness checks; `index.meta` also records per-file grammar-pack digests so cached files are re-extracted after pack changes. |
| `.ripseek/loc-v1.json` | Explicit `index --loc --loc-refresh` (MCP `loc_refresh`), or a cached read whose snapshot is missing | Per-extension line counts; explicit refresh always writes/replaces it, while `--loc-cached`/`loc_cached` validates it, live-scans with a warning on failure, and seeds it only when it did not exist. |
| `.ripseek/hooks.json` | you (hand-edited) | Opt-in pre/post edit quality hooks. |
| `.ripseek/facts.json` | `memory add` | Scoped repository facts auto-attached to matching `read`/`edit` paths. |
| `.ripseek/sessions/<ID>.json` | `read --session` / `--delta` | Read-hash and range coverage tracks for unchanged-stub deduplication, updated under a per-session lock. Implicit MCP `delta: true` reads keep this state in memory per connection instead. |
| `.ripseek/undo/<batch-id>/` | `edit` | Pre-edit checkpoints (`manifest.json` + `files/NNNN.snapshot`) restorable via `undo`. |

### `.ripseek/index.bin`

- **64-byte header:** magic `RIPIDX\0\0`, schema version `4`, flags `0`, payload length, reserved `0`, and SHA-256 digest of the payload.
- **Payload:** zero-copy `rkyv`-archived files, symbols, imports, lexical owners, qualified names, reference spans, per-edge evidence, and forward/reverse CSR call-graph arrays, plus sorted symbol-name, file-name, and stem postings for exact-name and suggestion lookups. The file is mapped via `memmap2`, so the OS page cache handles paging outside heap RSS.
- **Incremental reuse:** a default build loads the existing validated index and its `index.meta` sidecar (bound to the index digest). The unchanged fast path requires strictly sorted candidate paths, equal candidate/archive/meta file counts, and a one-to-one match on path, language, grammar-pack digest, size, nonzero mtime, and content hash; it reports `files_indexed: 0` and `files_reused: <total>` without rewriting `index.bin` or either sidecar. Otherwise files whose recorded grammar-pack digest, size, nonzero mtime, and content hash match are reused without reading, files re-read with an unchanged hash reuse stored stubs without re-extraction, and files whose optional grammar-pack digest changed are re-extracted. Writes are atomic, and `index.stamp`/`index.meta` are best-effort sidecars. Build JSON reports a `diagnostics` object (generation digest, stamp/metadata sidecar status, skipped files, metadata/hash cache-reuse counts, fallback reason, and optional stage timings with `--timings`).
- **Full vs incremental JSON:** `rebuilt` and `full_rebuild` are equal booleans. They are `true` when no existing validated index was loaded into the build (first build, `--rebuild`, or a missing/corrupt/unsupported-schema index that falls back to a full rebuild) and `false` for an incremental update of an existing index.
- **Consumers:** `impact`, `impact --changed`, and `test` require a valid index. `pack` uses a fresh validated index when available and otherwise falls back to bounded Tree-sitter/file-path scoring from disk without creating one. `sym`, `map`, `search --shape`, and `edit` reuse it only when it is proven fresh for the requested scope and silently fall back to disk parsing otherwise. The MCP server keeps one validated mapping warm in memory, shared per generation with a `OnceLock` and revalidated by file size, timestamps, and Unix `dev`/`ino` (retrying transient races up to 4 attempts).
- **Hard-skipped directories:** `map`, `index` builds, `sym`, and `pack`'s disk fallback share the list `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` (case-insensitive below the root, never the root itself). LOC scans filter only `.git` and `.ripseek`.
- **Read-only inspection:** `index --stats` loads the validated index without a freshness check, while `index --check` compares it against current files. Both load read-only and exit `2` when the index is missing or corrupt (`--check` also exits `2` when stale); run `index` (or `index --rebuild`) to build or repair. JSON output includes `health` (`generation`, `stamp_status`, `metadata_status`, `archive_validation`, `archive_load_ms`, `metadata_load_ms`), and `--check` adds `source_validation` (`metadata_matches`, `contents_checked`, `skipped_candidates`, `walk_ms`, `validation_ms`) when a usable archive loaded. MCP `index` builds invalidate the warm cache before and after the operation; `--stats`, `--check`, and LOC requests do not invalidate it.

### `.ripseek/loc-v1.json`

A JSON object mapping lowercase extensions (plus `(no extension)`) to physical line counts:

```json
{
  "rs": { "files": 12, "code": 3456, "blank": 456, "total": 3912 },
  "(no extension)": { "files": 1, "code": 10, "blank": 2, "total": 12 }
}
```

- `--loc-refresh` (or MCP `loc_refresh`) always scans live and atomically writes or replaces the snapshot; ordinary `index` builds and `--loc` without these flags never touch it.
- `--loc-cached` / `loc_cached` accepts a snapshot only if it deserializes and every group has `files > 0`, `code + blank == total`, and no overflowing file/line totals. There is no freshness check against source files, so a valid snapshot is used as-is until explicitly refreshed.
- When reading fails, the command prints `LOC snapshot unavailable (...); scanning live files` (or returns the warning in MCP text) and scans live. A **missing** snapshot is then atomically seeded for the next cached read; an **existing invalid** snapshot is left untouched, so rerun with `--loc-refresh` to replace it.

### `.ripseek/hooks.json`

Schema:

```json
{
  "rollback_on_fail": false,
  "max_output_chars": 2000,
  "pre": [
    { "name": "fmt", "command": ["cargo", "fmt"], "strict": true }
  ],
  "post": [
    { "name": "clippy", "command": ["cargo", "clippy"], "strict": false }
  ]
}
```

| Field | Type | Description |
| --- | --- | --- |
| `rollback_on_fail` | boolean | Restore the checkpoint if a strict `post` hook fails (also set via `edit --rollback-on-hook-fail`). |
| `max_output_chars` | number | Hook output compression cap, `1..=1,000,000` (default `2000`). |
| `pre` / `post` | array | Hook objects: `{ "name"?: string, "command": string \| string[], "strict"?: true }`. |

Pre hooks run after validation and before checkpoints/writes; post hooks run after writes and receive `RIPSEEK_BATCH_ID`, `RIPSEEK_HOOK_PHASE`, `RIPSEEK_FILES`, and `RIPSEEK_ROOT`. Hooks are skipped with `edit --no-hooks`.

### `.ripseek/facts.json`

Schema:

```json
{
  "version": 1,
  "facts": [
    { "glob": "src/mcp/**", "fact": "Never write raw diagnostics to process stdout or stderr." }
  ]
}
```

- Patterns accept `*`, `?`, and `**`; patterns without `/` match basenames at any depth.
- Matching facts auto-attach to `read` and `edit` runs (`== facts ==` in human output; `{"type":"fact",...}` records in JSONL).
- `memory add <GLOB> <FACT>` is idempotent on identical pairs. `memory list`/`check` inspect or validate the store.

### `.ripseek/sessions/<ID>.json`

Pretty JSON:

```json
{
  "version": 1,
  "session": "task-1",
  "files": {
    "src/main.rs": {
      "hash": "<sha256 hex>",
      "full": false,
      "ranges": [[1, 80]]
    }
  }
}
```

- `read --session <ID>` (or `--delta` for the `default` session) tracks read hashes and ranges.
- When content and range coverage are unchanged, `read` emits a compact `@<short_hash>` unchanged stub instead of re-sending lines.
- Content changes invalidate coverage automatically; the per-invocation file cache reuses mapped/buffered bytes, line indexes, and revision hashes only when file metadata still matches.
- Full load/observe/save transactions are serialized per session ID, so concurrent readers do not clobber each other, and unchanged sessions are not rewritten. Malformed session files exit `2`; IDs start with `[A-Za-z0-9_]` followed by `[A-Za-z0-9_.-]`, max 128 chars.
- Implicit MCP `delta: true` reads isolate their `SessionState` in memory per connection instead of writing `sessions/` files; an explicit MCP `session` still uses the on-disk store.

### `.ripseek/undo/<batch-id>/`

Created by `edit` before writing any changed workspace file:

```
.ripseek/undo/<batch-id>/
  manifest.json        # version 2: batch timestamp, status, file records (relative paths, permissions, sizes, before/after SHA-256 digests, snapshot paths, outcomes)
  journal.ndjson       # append-only batch state and per-file outcome events (prepared, partial, committed, rolled_back)
  files/
    0000.snapshot      # original bytes of the first changed file
    0000.after         # expected post-edit bytes of the first changed file
    0001.snapshot      # ...
    0001.after         # ...
```

- `undo` lists, previews (`--dry-run`), or restores (`--id <BATCH_ID>`) checkpoints, defaulting to the newest; `--force` explicitly overwrites intervening changes.
- Validates manifest version `2` (legacy version `1` manifests remain readable), journal events, batch IDs, relative paths, SHA-256 hashes, snapshot sizes, and workspace containment before restoring original bytes and permissions.
- Restore applies only to files whose live content still matches the expected after-edit revision (files already at the pre-edit revision are reported unchanged). Intervening edits are preserved and the checkpoint is kept with per-file outcomes; `--force` overrides conflicts. The checkpoint is removed only after a successful restore.

## Recommended `.gitignore` split

**Commit for the whole team** (these are small, text, and reproducible-but-intentional):

```
# ripseek: commit team-level agent config and memory
/.ripseek/hooks.json
/.ripseek/facts.json
```

**Ignore locally** (machine-specific, derived, or potentially large):

```
# ripseek: local state — do not commit
/.ripseek/index.bin
/.ripseek/index.stamp
/.ripseek/index.meta
/.ripseek/loc-v1.json
/.ripseek/sessions/
/.ripseek/undo/
```

Rationale:

- `hooks.json` and `facts.json` are team-level rules worth sharing in version control.
- `index.bin`, `index.stamp`, and `index.meta` are derived build artifacts (rebuildable with `ripseek index`) and `index.bin` can be large; ignore them and let each machine/CI build on demand.
- `loc-v1.json` is a regenerable line-count snapshot tied to one checkout's ignore/file state; ignore it so cached reads refresh per machine.
- `sessions/` and `undo/` are per-machine, per-session working state; ignore them.

If you prefer zero `.ripseek/` files in version control, add the whole directory:

```
# ripseek: ignore all workspace state
/.ripseek/
```

## Cleanup & reset

| Goal | Command |
| --- | --- |
| Rebuild the index from scratch | `ripseek index --rebuild` |
| Check index freshness (CI gate) | `ripseek index --check` (exit `0` fresh, `2` otherwise) |
| Refresh or drop the LOC snapshot | `ripseek index --loc --loc-refresh` to refresh; delete `.ripseek/loc-v1.json` to reset (the next `--loc-cached` read warns, live-scans, and seeds a fresh snapshot; plain `--loc` never seeds) |
| Remove all undo checkpoints | Delete `.ripseek/undo/` (checkpoints are also removed individually as they are restored) |
| Drop session tracking | Delete `.ripseek/sessions/` |
| Disable hooks for one edit | `ripseek edit --no-hooks ...` |
| Reset derived state only | Delete `.ripseek/index.bin`, `.ripseek/index.stamp`, `.ripseek/index.meta`, `.ripseek/loc-v1.json`, `.ripseek/sessions/`, and `.ripseek/undo/` — keep committed `hooks.json`/`facts.json` — then run `ripseek index .` to rebuild the index on demand |

None of these commands modify source files except `edit`/`undo` (source writes) and `setup` (agent instruction files outside `.ripseek/`).
