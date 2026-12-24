---
title: Workspace State (.ripseek/)
description: Every file under `.ripseek/` — index.bin, hooks.json, facts.json, sessions/, undo/ — with exact schema summaries, a recommended `.gitignore` split (commit for the team vs ignore locally), and cleanup/reset guidance.
---

# Workspace State (`.ripseek/`)

Optional repo-local state and configuration lives explicitly under `.ripseek/`. `ripseek` creates or loads these files only for the workflows that use them; there is no required global config (no `.ripseekrc`), no telemetry, and no background daemon.

## Files under `.ripseek/`

| File / directory | Created by | Purpose |
| --- | --- | --- |
| `.ripseek/index.bin` | `index` | Zero-copy `rkyv` + `memmap2` CSR call-graph index (used by `impact`/`pack` and reused automatically by `sym`/`map`/`search --shape`/`edit` when fresh). |
| `.ripseek/index.stamp` / `.ripseek/index.meta` | `index` | Best-effort sidecars that skip re-hashing unchanged index payloads and enable metadata-first freshness checks. |
| `.ripseek/loc-v1.json` | `index --loc --loc-refresh` or the MCP `index` LOC refresh | Per-extension line counts from the last explicit refresh, read by `--loc-cached` or `loc_cached`. |
| `.ripseek/hooks.json` | you (hand-edited) | Opt-in pre/post edit quality hooks. |
| `.ripseek/facts.json` | `memory add` | Scoped repository facts auto-attached to matching `read`/`edit` paths. |
| `.ripseek/sessions/<ID>.json` | `read --session` / `--delta` | Read-hash and range coverage tracks for unchanged-stub deduplication. |
| `.ripseek/undo/<batch-id>/` | `edit` | Pre-edit checkpoints (`manifest.json` + `files/NNNN.snapshot`) restorable via `undo`. |

### `.ripseek/index.bin`

- **64-byte header:** magic `RIPIDX\0\0`, schema version `1`, flags `0`, payload length, reserved `0`, SHA-256 checksum.
- **Payload:** zero-copy `rkyv`-archived symbol and CSR call-graph data, mapped via `memmap2` so the OS page cache handles paging outside heap RSS.
- **Incremental builds:** unchanged files are reused by SHA-256 content hash; only changed files are re-parsed.
- **Hard-skipped directories:** `.git`, `target`, `node_modules`, `build`, `.gradle`, and `.ripseek` itself.
- `index --stats` / `--check` load read-only; they exit `2` on stale/missing/corrupt instead of overwriting. Run `index` (or `index --rebuild`) to build or repair.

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
- Content changes invalidate coverage automatically. Malformed session files exit `2`; IDs start with `[A-Za-z0-9_]` followed by `[A-Za-z0-9_.-]`, max 128 chars.

### `.ripseek/undo/<batch-id>/`

Created by `edit` before writing any changed workspace file:

```
.ripseek/undo/<batch-id>/
  manifest.json        # version 1, batch timestamp, file records (original relative paths, permissions, sizes, SHA-256 digests)
  files/
    0000.snapshot      # original bytes of the first changed file
    0001.snapshot      # ...
```

- `undo` lists, previews (`--dry-run`), or restores (`--id <BATCH_ID>`) checkpoints, defaulting to the newest.
- Validates manifest version `1`, batch IDs, relative paths, SHA-256 hashes, snapshot sizes, and workspace containment before restoring original bytes and permissions, then removes the restored checkpoint.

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
/.ripseek/sessions/
/.ripseek/undo/
```

Rationale:

- `hooks.json` and `facts.json` are team-level rules worth sharing in version control.
- `index.bin` is a derived build artifact (rebuildable with `ripseek index`) and can be large; ignore it and let each machine/CI build on demand.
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
| Remove all undo checkpoints | Delete `.ripseek/undo/` (checkpoints are also removed individually as they are restored) |
| Drop session tracking | Delete `.ripseek/sessions/` |
| Disable hooks for one edit | `ripseek edit --no-hooks ...` |
| Full reset of derived state | `rm -rf .ripseek` then `ripseek index .` to rebuild on demand |

None of these commands modify source files except `edit`/`undo` (source writes) and `setup` (agent instruction files outside `.ripseek/`).
