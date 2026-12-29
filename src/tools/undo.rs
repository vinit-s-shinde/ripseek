//! `ripseek undo`: lightweight pre-edit snapshots and safe atomic restore.
//!
//! Before `edit` replaces files it writes the original and expected updated
//! bytes, permissions, hashes, and a durable journal under
//! `.ripseek/undo/<batch-id>/` with a small JSON manifest. This module lists
//! those checkpoints, previews a restore, or atomically restores the
//! latest/specified batch after validating paths, snapshot hashes, and live
//! content so intervening edits are preserved unless explicitly forced.

use crate::cli::UndoArgs;
use crate::tools::hash;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const STATE_DIR: &str = ".ripseek";
const UNDO_DIR: &str = "undo";
const MANIFEST_VERSION: u32 = 2;
const LEGACY_MANIFEST_VERSION: u32 = 1;
const JOURNAL_FILE: &str = "journal.ndjson";

pub(crate) const STATUS_PREPARED: &str = "prepared";
pub(crate) const STATUS_COMMITTED: &str = "committed";
pub(crate) const STATUS_PARTIAL: &str = "partial";
pub(crate) const STATUS_ROLLED_BACK: &str = "rolled_back";

pub(crate) const OUTCOME_PENDING: &str = "pending";
pub(crate) const OUTCOME_REPLACED: &str = "replaced";
pub(crate) const OUTCOME_RESTORED: &str = "restored";
pub(crate) const OUTCOME_UNCHANGED: &str = "unchanged";
pub(crate) const OUTCOME_CONFLICT: &str = "conflict";
pub(crate) const OUTCOME_FAILED: &str = "failed";
const OUTCOME_LEGACY: &str = "legacy";

static BATCH_COUNTER: AtomicU64 = AtomicU64::new(0);
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Input for one file snapshot when an edit batch is about to commit.
pub struct SnapshotEntry<'a> {
    pub path: &'a Path,
    pub contents: &'a [u8],
    pub updated: &'a [u8],
    pub permissions: &'a fs::Permissions,
}

/// One file recorded in a checkpoint manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub hash: String,
    pub after_hash: Option<String>,
    pub snapshot: String,
    pub after_snapshot: Option<String>,
    pub size: u64,
    pub readonly: bool,
    pub mode: Option<u32>,
    pub outcome: String,
}

/// Checkpoint manifest stored as `.ripseek/undo/<id>/manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub created_at: String,
    pub created_at_unix_ms: u64,
    pub status: String,
    pub files: Vec<ManifestFile>,
}

/// Entry point for `ripseek undo`.
pub fn run(args: UndoArgs) -> Result<(), String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let mut warnings = Vec::new();
    let result = run_text_collecting(&root, args, &mut warnings);
    for warning in &warnings {
        eprintln!("{warning}");
    }
    let output = result?;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(output.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    Ok(())
}

/// Testable entry point with an explicit workspace root and no process
/// stream writes. Non-fatal diagnostics are collected into `warnings` so
/// callers can decide how to surface them (CLI stderr or MCP tool text).
pub(crate) fn run_text_collecting(
    root: &Path,
    args: UndoArgs,
    warnings: &mut Vec<String>,
) -> Result<String, String> {
    let write_error = |err: io::Error| format!("failed to write output: {err}");
    let mut out = Vec::new();

    if args.list {
        let checkpoints = list_checkpoints_collecting(root, warnings)?;
        if checkpoints.is_empty() {
            writeln!(out, "no edit checkpoints").map_err(write_error)?;
        } else {
            writeln!(out, "edit checkpoints ({}):", checkpoints.len()).map_err(write_error)?;
            for manifest in &checkpoints {
                writeln!(
                    out,
                    "{}  {}  {} file(s)",
                    manifest.id,
                    manifest.created_at,
                    manifest.files.len()
                )
                .map_err(write_error)?;
                for file in &manifest.files {
                    writeln!(out, "  {} @{}", file.path, hash::short_hash(&file.hash))
                        .map_err(write_error)?;
                }
            }
        }
    } else {
        let id = match args.id {
            Some(id) => {
                validate_batch_id(&id)?;
                id
            }
            None => match list_checkpoints_collecting(root, warnings)?
                .into_iter()
                .next()
            {
                Some(manifest) => manifest.id,
                None => return Err("no edit checkpoints available to undo".to_string()),
            },
        };
        let manifest =
            restore_checkpoint_collecting(root, &id, args.dry_run, args.force, warnings)?;
        let prefix = if args.dry_run {
            "dry-run: would restore"
        } else {
            "restored"
        };
        writeln!(
            out,
            "{prefix} checkpoint {} ({} file(s)):",
            manifest.id,
            manifest.files.len()
        )
        .map_err(write_error)?;
        for file in &manifest.files {
            writeln!(out, "  {} @{}", file.path, hash::short_hash(&file.hash))
                .map_err(write_error)?;
        }
    }

    String::from_utf8(out).map_err(|err| format!("undo produced invalid UTF-8 output: {err}"))
}

/// Save original contents and permissions for a batch of changed files and
/// return the generated batch ID.
pub fn create_checkpoint(root: &Path, entries: &[SnapshotEntry<'_>]) -> Result<String, String> {
    if entries.is_empty() {
        return Err("cannot create an empty undo checkpoint".to_string());
    }
    let root_canon = canonical_root(root);
    let undo_dir = root_canon.join(STATE_DIR).join(UNDO_DIR);
    fs::create_dir_all(&undo_dir)
        .map_err(|err| format!("failed to create {}: {err}", undo_dir.display()))?;

    for _ in 0..100 {
        let id = next_batch_id();
        let final_dir = undo_dir.join(&id);
        if final_dir.exists() {
            continue;
        }
        let temp_dir = undo_dir.join(format!(".tmp-{id}"));
        let _ = fs::remove_dir_all(&temp_dir);
        if let Err(err) = write_checkpoint(&temp_dir, &id, &root_canon, entries) {
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(err);
        }
        match fs::rename(&temp_dir, &final_dir) {
            Ok(()) => return Ok(id),
            Err(err) => {
                let _ = fs::remove_dir_all(&temp_dir);
                if final_dir.exists() {
                    continue;
                }
                return Err(format!(
                    "failed to finalize undo checkpoint {}: {err}",
                    final_dir.display()
                ));
            }
        }
    }
    Err("failed to allocate a unique undo checkpoint id".to_string())
}

fn write_checkpoint(
    temp_dir: &Path,
    id: &str,
    root_canon: &Path,
    entries: &[SnapshotEntry<'_>],
) -> Result<(), String> {
    let files_dir = temp_dir.join("files");
    fs::create_dir_all(&files_dir)
        .map_err(|err| format!("failed to create {}: {err}", files_dir.display()))?;

    let mut seen_paths = HashSet::new();
    let mut manifest_files = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let relative = relative_workspace_path(root_canon, entry.path)?;
        if !seen_paths.insert(relative.clone()) {
            return Err(format!(
                "duplicate file in undo checkpoint: {}",
                entry.path.display()
            ));
        }
        let snapshot = format!("files/{index:04}.snapshot");
        let after_snapshot = format!("files/{index:04}.after");
        write_snapshot_file(temp_dir, &snapshot, entry.contents)?;
        write_snapshot_file(temp_dir, &after_snapshot, entry.updated)?;

        manifest_files.push(ManifestFile {
            path: relative,
            hash: hash::hash_bytes(entry.contents),
            after_hash: Some(hash::hash_bytes(entry.updated)),
            snapshot,
            after_snapshot: Some(after_snapshot),
            size: entry.contents.len() as u64,
            readonly: entry.permissions.readonly(),
            mode: permission_mode(entry.permissions),
            outcome: OUTCOME_PENDING.to_string(),
        });
    }

    let unix_ms = now_unix_ms();
    let manifest = Manifest {
        version: MANIFEST_VERSION,
        id: id.to_string(),
        created_at: format_utc(unix_ms),
        created_at_unix_ms: unix_ms,
        status: STATUS_PREPARED.to_string(),
        files: manifest_files,
    };
    write_manifest_file(temp_dir, &manifest)?;
    append_journal(temp_dir, &manifest)?;
    Ok(())
}

fn write_snapshot_file(temp_dir: &Path, relative: &str, contents: &[u8]) -> Result<(), String> {
    let snapshot_path = temp_dir.join(relative);
    let mut snapshot_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&snapshot_path)
        .map_err(|err| {
            format!(
                "failed to create snapshot {}: {err}",
                snapshot_path.display()
            )
        })?;
    snapshot_file
        .write_all(contents)
        .and_then(|_| snapshot_file.flush())
        .and_then(|_| snapshot_file.sync_all())
        .map_err(|err| {
            format!(
                "failed to write snapshot {}: {err}",
                snapshot_path.display()
            )
        })
}

fn write_manifest_file(batch_dir: &Path, manifest: &Manifest) -> Result<(), String> {
    let manifest_path = batch_dir.join("manifest.json");
    let mut manifest_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&manifest_path)
        .map_err(|err| {
            format!(
                "failed to write checkpoint manifest {}: {err}",
                manifest_path.display()
            )
        })?;
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&manifest_to_json(manifest))
            .map_err(|err| format!("failed to serialize checkpoint manifest: {err}"))?
    );
    manifest_file
        .write_all(rendered.as_bytes())
        .and_then(|_| manifest_file.flush())
        .and_then(|_| manifest_file.sync_all())
        .map_err(|err| {
            format!(
                "failed to write checkpoint manifest {}: {err}",
                manifest_path.display()
            )
        })
}

fn append_journal(batch_dir: &Path, manifest: &Manifest) -> Result<(), String> {
    validate_checkpoint_status(&manifest.status)?;
    let outcomes: Vec<&str> = manifest
        .files
        .iter()
        .map(|file| file.outcome.as_str())
        .collect();
    for outcome in &outcomes {
        validate_checkpoint_outcome(outcome)?;
    }
    let journal_path = batch_dir.join(JOURNAL_FILE);
    let mut journal_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&journal_path)
        .map_err(|err| {
            format!(
                "failed to open checkpoint journal {}: {err}",
                journal_path.display()
            )
        })?;
    let line = serde_json::to_string(&json!({
        "status": manifest.status,
        "outcomes": outcomes,
    }))
    .map_err(|err| format!("failed to serialize checkpoint journal event: {err}"))?;
    journal_file
        .write_all(line.as_bytes())
        .and_then(|_| journal_file.write_all(b"\n"))
        .and_then(|_| journal_file.flush())
        .and_then(|_| journal_file.sync_all())
        .map_err(|err| {
            format!(
                "failed to append checkpoint journal {}: {err}",
                journal_path.display()
            )
        })
}

/// Persist the current batch state and per-file outcomes to the durable journal.
pub(crate) fn record_checkpoint_state(
    root: &Path,
    id: &str,
    status: &str,
    outcomes: &[String],
) -> Result<(), String> {
    validate_checkpoint_status(status)?;
    let mut manifest = load_manifest(root, id)?;
    apply_checkpoint_state(&mut manifest, status, outcomes)?;
    let batch_dir = checkpoint_dir(root, id)?;
    append_journal(&batch_dir, &manifest)
}

fn apply_checkpoint_state(
    manifest: &mut Manifest,
    status: &str,
    outcomes: &[String],
) -> Result<(), String> {
    if outcomes.len() != manifest.files.len() {
        return Err(format!(
            "checkpoint '{}': expected {} file outcome(s), found {}",
            manifest.id,
            manifest.files.len(),
            outcomes.len()
        ));
    }
    for outcome in outcomes {
        validate_checkpoint_outcome(outcome)?;
    }
    manifest.status = status.to_string();
    for (file, outcome) in manifest.files.iter_mut().zip(outcomes.iter()) {
        file.outcome = outcome.clone();
    }
    Ok(())
}

/// Remove a checkpoint directory after a completed rollback.
pub(crate) fn remove_checkpoint(root: &Path, id: &str) -> Result<(), String> {
    let batch_dir = checkpoint_dir(root, id)?;
    if batch_dir.exists() {
        fs::remove_dir_all(&batch_dir)
            .map_err(|err| format!("failed to remove checkpoint {}: {err}", batch_dir.display()))?;
    }
    Ok(())
}

fn validate_checkpoint_status(status: &str) -> Result<(), String> {
    if matches!(
        status,
        STATUS_PREPARED | STATUS_COMMITTED | STATUS_PARTIAL | STATUS_ROLLED_BACK
    ) {
        Ok(())
    } else {
        Err(format!("invalid checkpoint status '{status}'"))
    }
}

fn validate_checkpoint_outcome(outcome: &str) -> Result<(), String> {
    if matches!(
        outcome,
        OUTCOME_PENDING
            | OUTCOME_REPLACED
            | OUTCOME_RESTORED
            | OUTCOME_UNCHANGED
            | OUTCOME_CONFLICT
            | OUTCOME_FAILED
            | OUTCOME_LEGACY
    ) {
        Ok(())
    } else {
        Err(format!("invalid checkpoint file outcome '{outcome}'"))
    }
}

/// List valid checkpoints, newest first.
pub fn list_checkpoints(root: &Path) -> Result<Vec<Manifest>, String> {
    let mut warnings = Vec::new();
    let manifests = list_checkpoints_collecting(root, &mut warnings)?;
    for warning in warnings {
        eprintln!("{warning}");
    }
    Ok(manifests)
}

fn list_checkpoints_collecting(
    root: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<Manifest>, String> {
    let undo_dir = canonical_root(root).join(STATE_DIR).join(UNDO_DIR);
    if !undo_dir.exists() {
        return Ok(Vec::new());
    }
    let mut manifests = Vec::new();
    let entries = fs::read_dir(&undo_dir)
        .map_err(|err| format!("failed to read {}: {err}", undo_dir.display()))?;
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let id = entry.file_name().to_string_lossy().into_owned();
        if id.starts_with('.') || !entry.path().is_dir() || validate_batch_id(&id).is_err() {
            continue;
        }
        match load_manifest_at(&entry.path(), &id) {
            Ok(manifest) => manifests.push(manifest),
            Err(err) => warnings.push(format!("warning: skipping checkpoint {id}: {err}")),
        }
    }
    manifests.sort_by(|left, right| {
        right
            .created_at_unix_ms
            .cmp(&left.created_at_unix_ms)
            .then_with(|| right.id.cmp(&left.id))
    });
    Ok(manifests)
}

/// Validate and restore one checkpoint, reporting warnings to stderr.
#[cfg(test)]
pub(crate) fn restore_checkpoint(root: &Path, id: &str, dry_run: bool) -> Result<Manifest, String> {
    let mut warnings = Vec::new();
    let manifest = restore_checkpoint_collecting(root, id, dry_run, false, &mut warnings)?;
    for warning in warnings {
        eprintln!("{warning}");
    }
    Ok(manifest)
}

#[cfg(test)]
pub(crate) fn restore_checkpoint_with_options(
    root: &Path,
    id: &str,
    dry_run: bool,
    force: bool,
) -> Result<Manifest, String> {
    let mut warnings = Vec::new();
    let manifest = restore_checkpoint_collecting(root, id, dry_run, force, &mut warnings)?;
    for warning in warnings {
        eprintln!("{warning}");
    }
    Ok(manifest)
}

/// Validate and restore one checkpoint while collecting non-fatal warnings.
pub(crate) fn restore_checkpoint_collecting(
    root: &Path,
    id: &str,
    dry_run: bool,
    force: bool,
    warnings: &mut Vec<String>,
) -> Result<Manifest, String> {
    let mut manifest = load_manifest(root, id)?;
    let batch_id = manifest.id.clone();
    let mut plan = prepare_restore(root, &manifest, force)?;
    if dry_run {
        if plan.conflicts > 0 && !force {
            return Err(format_restore_error(
                "undo conflict in",
                &batch_id,
                &manifest.files,
                &plan.outcomes,
                &plan.details,
                Some("no files were modified; re-run with --force to preview forced replacement"),
            ));
        }
        return Ok(manifest);
    }

    let mut staged = Vec::with_capacity(plan.files.len());
    for file in &plan.files {
        match stage_restore(file) {
            Ok(write) => staged.push(write),
            Err(err) => {
                for pending in &staged {
                    let _ = fs::remove_file(&pending.temp);
                }
                plan.outcomes[file.index] = OUTCOME_FAILED.to_string();
                plan.details[file.index] = Some(err);
                return Err(format_restore_error(
                    "undo failed for",
                    &batch_id,
                    &manifest.files,
                    &plan.outcomes,
                    &plan.details,
                    Some("checkpoint kept; no files were modified"),
                ));
            }
        }
    }

    for (position, file) in plan.files.iter().enumerate() {
        let write = &staged[position];
        if !force && file.after_hash.is_some() {
            let live_hash = live_file_hash(&file.target).map_err(|err| {
                format!(
                    "cannot restore {}: failed to read live content: {err}",
                    file.path
                )
            })?;
            if live_hash.as_deref() == Some(file.before_hash.as_str()) {
                let _ = fs::remove_file(&write.temp);
                plan.outcomes[file.index] = OUTCOME_UNCHANGED.to_string();
                plan.details[file.index] = Some("already at pre-edit content".to_string());
                continue;
            }
            let expected_after = file.after_hash.as_deref().unwrap_or_default();
            if live_hash.as_deref() != Some(expected_after) {
                for remaining in &staged[position..] {
                    let _ = fs::remove_file(&remaining.temp);
                }
                let found = match live_hash.as_deref() {
                    Some(hash) => format!("@{}", hash::short_hash(hash)),
                    None => "missing".to_string(),
                };
                plan.outcomes[file.index] = OUTCOME_CONFLICT.to_string();
                plan.details[file.index] = Some(format!(
                    "expected after @{} but found {found}",
                    hash::short_hash(expected_after)
                ));
                plan.conflicts += 1;
                record_undo_progress(root, &batch_id, &mut manifest, &plan.outcomes, warnings);
                return Err(format_restore_error(
                    "undo conflict in",
                    &batch_id,
                    &manifest.files,
                    &plan.outcomes,
                    &plan.details,
                    Some("checkpoint kept; re-run with --force to overwrite intervening changes"),
                ));
            }
        }
        #[cfg(windows)]
        clear_readonly_for_replace(&write.target);
        if let Err(err) = fs::rename(&write.temp, &write.target) {
            for remaining in &staged[position..] {
                let _ = fs::remove_file(&remaining.temp);
            }
            plan.outcomes[file.index] = OUTCOME_FAILED.to_string();
            plan.details[file.index] = Some(format!("failed to restore {}: {err}", file.path));
            record_undo_progress(root, &batch_id, &mut manifest, &plan.outcomes, warnings);
            return Err(format_restore_error(
                "undo failed for",
                &batch_id,
                &manifest.files,
                &plan.outcomes,
                &plan.details,
                Some("checkpoint kept; re-run undo to finish restoring remaining files"),
            ));
        }
        plan.outcomes[file.index] = OUTCOME_RESTORED.to_string();
        plan.details[file.index] = None;
        record_undo_progress(root, &batch_id, &mut manifest, &plan.outcomes, warnings);
    }

    if plan.conflicts > 0 && !force {
        record_undo_progress(root, &batch_id, &mut manifest, &plan.outcomes, warnings);
        return Err(format_restore_error(
            "undo conflict in",
            &batch_id,
            &manifest.files,
            &plan.outcomes,
            &plan.details,
            Some(
                "checkpoint kept; restored only files still at the expected revision; re-run with --force to overwrite remaining conflicts",
            ),
        ));
    }

    let batch_dir = checkpoint_dir(root, id)?;
    if let Err(err) = fs::remove_dir_all(&batch_dir) {
        warnings.push(format!(
            "warning: restored files but failed to remove checkpoint {}: {err}",
            batch_dir.display()
        ));
    }
    for (index, outcome) in plan.outcomes.iter().enumerate() {
        manifest.files[index].outcome = outcome.clone();
    }
    manifest.status = STATUS_ROLLED_BACK.to_string();
    Ok(manifest)
}

fn record_undo_progress(
    root: &Path,
    id: &str,
    manifest: &mut Manifest,
    outcomes: &[String],
    warnings: &mut Vec<String>,
) {
    if let Err(err) = record_checkpoint_state(root, id, STATUS_PARTIAL, outcomes) {
        warnings.push(format!(
            "warning: failed to update checkpoint journal {id}: {err}"
        ));
        return;
    }
    manifest.status = STATUS_PARTIAL.to_string();
    for (file, outcome) in manifest.files.iter_mut().zip(outcomes.iter()) {
        file.outcome = outcome.clone();
    }
}

fn live_file_hash(path: &Path) -> Result<Option<String>, io::Error> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(hash::hash_bytes(&bytes))),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn format_restore_error(
    heading: &str,
    id: &str,
    files: &[ManifestFile],
    outcomes: &[String],
    details: &[Option<String>],
    hint: Option<&str>,
) -> String {
    let mut message = format!("{heading} checkpoint {id}:");
    for (index, file) in files.iter().enumerate() {
        let outcome = outcomes.get(index).map(String::as_str).unwrap_or("unknown");
        match details.get(index).and_then(|detail| detail.as_deref()) {
            Some(detail) => message.push_str(&format!("\n  {}: {outcome} ({detail})", file.path)),
            None => message.push_str(&format!("\n  {}: {outcome}", file.path)),
        }
    }
    if let Some(hint) = hint {
        message.push_str(&format!("\n{hint}"));
    }
    message
}

fn load_manifest(root: &Path, id: &str) -> Result<Manifest, String> {
    let dir = checkpoint_dir(root, id)?;
    if !dir.is_dir() {
        return Err(format!("checkpoint '{id}' not found"));
    }
    load_manifest_at(&dir, id)
}

fn checkpoint_dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    validate_batch_id(id)?;
    Ok(canonical_root(root).join(STATE_DIR).join(UNDO_DIR).join(id))
}

fn load_manifest_at(dir: &Path, id: &str) -> Result<Manifest, String> {
    let manifest_path = dir.join("manifest.json");
    let text = fs::read_to_string(&manifest_path).map_err(|err| {
        format!(
            "failed to read checkpoint manifest {}: {err}",
            manifest_path.display()
        )
    })?;
    let mut manifest = parse_manifest(id, &text)?;
    if manifest.version >= MANIFEST_VERSION {
        apply_journal_at(dir, &mut manifest)?;
    }
    Ok(manifest)
}

fn apply_journal_at(dir: &Path, manifest: &mut Manifest) -> Result<(), String> {
    let journal_path = dir.join(JOURNAL_FILE);
    if !journal_path.exists() {
        return Ok(());
    }
    let text = fs::read_to_string(&journal_path).map_err(|err| {
        format!(
            "failed to read checkpoint journal {}: {err}",
            journal_path.display()
        )
    })?;
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    for (index, line) in lines.iter().enumerate() {
        let value: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(err) => {
                if index + 1 == lines.len() {
                    // A crash during append can leave a partial final record;
                    // the previous durable state remains valid.
                    break;
                }
                return Err(format!(
                    "checkpoint '{}': invalid journal event {}: {err}",
                    manifest.id,
                    index + 1
                ));
            }
        };
        let object = value.as_object().ok_or_else(|| {
            format!(
                "checkpoint '{}': journal event {} must be an object",
                manifest.id,
                index + 1
            )
        })?;
        let status = object
            .get("status")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!(
                    "checkpoint '{}': journal event {} missing string 'status'",
                    manifest.id,
                    index + 1
                )
            })?;
        validate_checkpoint_status(status)
            .map_err(|err| format!("checkpoint '{}': {err}", manifest.id))?;
        let outcomes = object
            .get("outcomes")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                format!(
                    "checkpoint '{}': journal event {} missing 'outcomes' array",
                    manifest.id,
                    index + 1
                )
            })?;
        if outcomes.len() != manifest.files.len() {
            return Err(format!(
                "checkpoint '{}': journal event {} has {} outcome(s), expected {}",
                manifest.id,
                index + 1,
                outcomes.len(),
                manifest.files.len()
            ));
        }
        let mut parsed_outcomes = Vec::with_capacity(outcomes.len());
        for outcome in outcomes {
            let outcome = outcome.as_str().ok_or_else(|| {
                format!(
                    "checkpoint '{}': journal event {} contains a non-string outcome",
                    manifest.id,
                    index + 1
                )
            })?;
            validate_checkpoint_outcome(outcome)
                .map_err(|err| format!("checkpoint '{}': {err}", manifest.id))?;
            parsed_outcomes.push(outcome.to_string());
        }
        manifest.status = status.to_string();
        for (file, outcome) in manifest.files.iter_mut().zip(parsed_outcomes) {
            file.outcome = outcome;
        }
    }
    Ok(())
}

fn parse_manifest(id: &str, text: &str) -> Result<Manifest, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|err| format!("invalid checkpoint manifest for '{id}': {err}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| format!("invalid checkpoint manifest for '{id}': expected an object"))?;
    let version = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("checkpoint '{id}': missing numeric 'version'"))?;
    if version != u64::from(MANIFEST_VERSION) && version != u64::from(LEGACY_MANIFEST_VERSION) {
        return Err(format!(
            "checkpoint '{id}': unsupported manifest version {version}"
        ));
    }
    let legacy = version == u64::from(LEGACY_MANIFEST_VERSION);
    let manifest_id = required_string(object, "id", id)?;
    if manifest_id != id {
        return Err(format!(
            "checkpoint '{id}': manifest id '{manifest_id}' does not match directory"
        ));
    }
    let created_at = required_string(object, "created_at", id)?;
    let created_at_unix_ms = object
        .get("created_at_unix_ms")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("checkpoint '{id}': missing numeric 'created_at_unix_ms'"))?;
    let status = if legacy {
        STATUS_COMMITTED.to_string()
    } else {
        let status = required_string(object, "status", id)?;
        validate_checkpoint_status(&status).map_err(|err| format!("checkpoint '{id}': {err}"))?;
        status
    };
    let files_value = object
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("checkpoint '{id}': missing 'files' array"))?;
    if files_value.is_empty() {
        return Err(format!("checkpoint '{id}': contains no files"));
    }

    let mut files = Vec::with_capacity(files_value.len());
    for (index, item) in files_value.iter().enumerate() {
        let file = item.as_object().ok_or_else(|| {
            format!(
                "checkpoint '{id}': files[{index}] must be an object",
                index = index
            )
        })?;
        let path = required_string(file, "path", id)?;
        validate_relative_manifest_path(&path)
            .map_err(|err| format!("checkpoint '{id}': files[{index}]: {err}"))?;
        let digest = required_string(file, "hash", id)?;
        validate_hash(&digest)
            .map_err(|err| format!("checkpoint '{id}': files[{index}]: {err}"))?;
        let snapshot = required_string(file, "snapshot", id)?;
        validate_snapshot_rel(&snapshot)
            .map_err(|err| format!("checkpoint '{id}': files[{index}]: {err}"))?;
        let (after_hash, after_snapshot, outcome) = if legacy {
            (None, None, OUTCOME_LEGACY.to_string())
        } else {
            let after_hash = required_string(file, "after_hash", id)?;
            validate_hash(&after_hash)
                .map_err(|err| format!("checkpoint '{id}': files[{index}]: {err}"))?;
            let after_snapshot = required_string(file, "after_snapshot", id)?;
            validate_snapshot_rel(&after_snapshot)
                .map_err(|err| format!("checkpoint '{id}': files[{index}]: {err}"))?;
            if after_snapshot == snapshot {
                return Err(format!(
                    "checkpoint '{id}': files[{index}] after_snapshot must differ from snapshot"
                ));
            }
            let outcome = required_string(file, "outcome", id)?;
            validate_checkpoint_outcome(&outcome)
                .map_err(|err| format!("checkpoint '{id}': files[{index}]: {err}"))?;
            (Some(after_hash), Some(after_snapshot), outcome)
        };
        let size = file
            .get("size")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("checkpoint '{id}': files[{index}] missing numeric 'size'"))?;
        let readonly = file
            .get("readonly")
            .and_then(Value::as_bool)
            .ok_or_else(|| {
                format!("checkpoint '{id}': files[{index}] missing boolean 'readonly'")
            })?;
        let mode = match file.get("mode") {
            Some(Value::Number(number)) => {
                let raw = number.as_u64().ok_or_else(|| {
                    format!("checkpoint '{id}': files[{index}] has invalid 'mode'")
                })?;
                Some((raw & 0o7777) as u32)
            }
            Some(_) => {
                return Err(format!(
                    "checkpoint '{id}': files[{index}] has non-numeric 'mode'"
                ))
            }
            None => None,
        };
        files.push(ManifestFile {
            path,
            hash: digest,
            after_hash,
            snapshot,
            after_snapshot,
            size,
            readonly,
            mode,
            outcome,
        });
    }

    Ok(Manifest {
        version: version as u32,
        id: manifest_id,
        created_at,
        created_at_unix_ms,
        status,
        files,
    })
}

fn required_string(
    object: &serde_json::Map<String, Value>,
    key: &str,
    id: &str,
) -> Result<String, String> {
    match object.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(format!("checkpoint '{id}': '{key}' must be a string")),
        None => Err(format!("checkpoint '{id}': missing '{key}'")),
    }
}

fn manifest_to_json(manifest: &Manifest) -> Value {
    let files: Vec<Value> = manifest
        .files
        .iter()
        .map(|file| {
            let mut object = serde_json::Map::new();
            object.insert("path".to_string(), json!(file.path));
            object.insert("hash".to_string(), json!(file.hash));
            if let Some(after_hash) = &file.after_hash {
                object.insert("after_hash".to_string(), json!(after_hash));
            }
            object.insert("snapshot".to_string(), json!(file.snapshot));
            if let Some(after_snapshot) = &file.after_snapshot {
                object.insert("after_snapshot".to_string(), json!(after_snapshot));
            }
            object.insert("size".to_string(), json!(file.size));
            object.insert("readonly".to_string(), json!(file.readonly));
            object.insert("outcome".to_string(), json!(file.outcome));
            if let Some(mode) = file.mode {
                object.insert("mode".to_string(), json!(mode));
            }
            Value::Object(object)
        })
        .collect();
    json!({
        "version": manifest.version,
        "id": manifest.id,
        "created_at": manifest.created_at,
        "created_at_unix_ms": manifest.created_at_unix_ms,
        "status": manifest.status,
        "files": files,
    })
}

struct RestoreFile {
    index: usize,
    path: String,
    target: PathBuf,
    bytes: Vec<u8>,
    readonly: bool,
    mode: Option<u32>,
    before_hash: String,
    after_hash: Option<String>,
}

struct RestorePlan {
    files: Vec<RestoreFile>,
    outcomes: Vec<String>,
    details: Vec<Option<String>>,
    conflicts: usize,
}

fn prepare_restore(root: &Path, manifest: &Manifest, force: bool) -> Result<RestorePlan, String> {
    let root_canon = canonical_root(root);
    let undo_root = root_canon.join(STATE_DIR).join(UNDO_DIR);
    let batch_dir = undo_root.join(&manifest.id);
    let batch_canon = fs::canonicalize(&batch_dir)
        .map_err(|err| format!("checkpoint '{}': {err}", manifest.id))?;
    if !batch_canon.starts_with(&undo_root) {
        return Err(format!(
            "checkpoint '{}': manifest directory is outside the undo store",
            manifest.id
        ));
    }

    let mut plan = RestorePlan {
        files: Vec::with_capacity(manifest.files.len()),
        outcomes: Vec::with_capacity(manifest.files.len()),
        details: Vec::with_capacity(manifest.files.len()),
        conflicts: 0,
    };
    for (index, file) in manifest.files.iter().enumerate() {
        validate_relative_manifest_path(&file.path)?;
        validate_snapshot_rel(&file.snapshot)?;
        validate_hash(&file.hash)?;

        let snapshot_path = batch_dir.join(&file.snapshot);
        let snapshot_canon = fs::canonicalize(&snapshot_path).map_err(|err| {
            format!(
                "checkpoint '{}': snapshot for {} is unavailable: {err}",
                manifest.id, file.path
            )
        })?;
        if !snapshot_canon.starts_with(&batch_canon) || !snapshot_canon.is_file() {
            return Err(format!(
                "checkpoint '{}': snapshot for {} escapes the checkpoint directory",
                manifest.id, file.path
            ));
        }
        let bytes = fs::read(&snapshot_canon).map_err(|err| {
            format!(
                "checkpoint '{}': failed to read snapshot for {}: {err}",
                manifest.id, file.path
            )
        })?;
        if bytes.len() as u64 != file.size {
            return Err(format!(
                "checkpoint '{}': snapshot size mismatch for {} (expected {}, found {})",
                manifest.id,
                file.path,
                file.size,
                bytes.len()
            ));
        }
        let actual = hash::hash_bytes(&bytes);
        if actual != file.hash {
            return Err(format!(
                "checkpoint '{}': snapshot hash mismatch for {} (expected {}, found {})",
                manifest.id, file.path, file.hash, actual
            ));
        }

        if let Some(after_hash) = &file.after_hash {
            validate_hash(after_hash)?;
            let after_snapshot = file.after_snapshot.as_ref().ok_or_else(|| {
                format!(
                    "checkpoint '{}': missing after snapshot for {}",
                    manifest.id, file.path
                )
            })?;
            validate_snapshot_rel(after_snapshot)?;
            let after_path = batch_dir.join(after_snapshot);
            let after_canon = fs::canonicalize(&after_path).map_err(|err| {
                format!(
                    "checkpoint '{}': after snapshot for {} is unavailable: {err}",
                    manifest.id, file.path
                )
            })?;
            if !after_canon.starts_with(&batch_canon) || !after_canon.is_file() {
                return Err(format!(
                    "checkpoint '{}': after snapshot for {} escapes the checkpoint directory",
                    manifest.id, file.path
                ));
            }
            let after_bytes = fs::read(&after_canon).map_err(|err| {
                format!(
                    "checkpoint '{}': failed to read after snapshot for {}: {err}",
                    manifest.id, file.path
                )
            })?;
            let actual_after = hash::hash_bytes(&after_bytes);
            if &actual_after != after_hash {
                return Err(format!(
                    "checkpoint '{}': after snapshot hash mismatch for {} (expected {}, found {})",
                    manifest.id, file.path, after_hash, actual_after
                ));
            }
        } else if file.after_snapshot.is_some() {
            return Err(format!(
                "checkpoint '{}': incomplete after snapshot metadata for {}",
                manifest.id, file.path
            ));
        }

        let target_raw = root_canon.join(&file.path);
        let parent = target_raw
            .parent()
            .ok_or_else(|| format!("cannot restore {}: invalid target path", file.path))?;
        let parent_canon = fs::canonicalize(parent).map_err(|err| {
            format!(
                "cannot restore {}: parent directory is unavailable: {err}",
                file.path
            )
        })?;
        if !parent_canon.starts_with(&root_canon) {
            return Err(format!(
                "refusing to restore {}: parent directory is outside the workspace root",
                file.path
            ));
        }
        let file_name = target_raw
            .file_name()
            .ok_or_else(|| format!("cannot restore {}: missing file name", file.path))?;
        let target = parent_canon.join(file_name);
        if let Ok(metadata) = fs::symlink_metadata(&target) {
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "refusing to restore {}: target is a symbolic link",
                    file.path
                ));
            }
            if metadata.is_dir() {
                return Err(format!(
                    "refusing to restore {}: target is a directory",
                    file.path
                ));
            }
        }

        let live_hash = live_file_hash(&target).map_err(|err| {
            format!(
                "cannot restore {}: failed to read live content: {err}",
                file.path
            )
        })?;
        let mut detail = None;
        let mut restore = false;
        match &file.after_hash {
            Some(after_hash) if !force => {
                if live_hash.as_deref() == Some(file.hash.as_str()) {
                    plan.outcomes.push(OUTCOME_UNCHANGED.to_string());
                    detail = Some("already at pre-edit content".to_string());
                } else if live_hash.as_deref() == Some(after_hash.as_str()) {
                    plan.outcomes.push(OUTCOME_PENDING.to_string());
                    restore = true;
                } else {
                    let found = match live_hash.as_deref() {
                        Some(hash) => format!("@{}", hash::short_hash(hash)),
                        None => "missing".to_string(),
                    };
                    plan.outcomes.push(OUTCOME_CONFLICT.to_string());
                    detail = Some(format!(
                        "expected after @{} but found {found}",
                        hash::short_hash(after_hash)
                    ));
                    plan.conflicts += 1;
                }
            }
            Some(_) => {
                plan.outcomes.push(OUTCOME_PENDING.to_string());
                restore = true;
            }
            None => {
                // Legacy v1 checkpoints had no expected-after revision.
                plan.outcomes.push(OUTCOME_PENDING.to_string());
                restore = true;
            }
        }
        plan.details.push(detail);
        if restore {
            plan.files.push(RestoreFile {
                index,
                path: file.path.clone(),
                target,
                bytes,
                readonly: file.readonly,
                mode: file.mode,
                before_hash: file.hash.clone(),
                after_hash: file.after_hash.clone(),
            });
        }
    }
    Ok(plan)
}

struct StagedRestore {
    temp: PathBuf,
    target: PathBuf,
}

fn stage_restore(file: &RestoreFile) -> Result<StagedRestore, String> {
    let parent = file
        .target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = file
        .target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid restore target: {}", file.target.display()))?;
    let mut last_error = None;
    for _ in 0..100 {
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".{file_name}.ripseek-undo-{}-{nonce}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(mut handle) => {
                let result = (|| -> io::Result<()> {
                    handle.write_all(&file.bytes)?;
                    handle.flush()?;
                    handle.sync_all()?;
                    drop(handle);
                    apply_permissions(&temp, file.mode, file.readonly)?;
                    Ok(())
                })();
                if let Err(err) = result {
                    let _ = fs::remove_file(&temp);
                    return Err(format!("failed to stage {}: {err}", file.path));
                }
                return Ok(StagedRestore {
                    temp,
                    target: file.target.clone(),
                });
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
            }
            Err(err) => return Err(format!("failed to stage {}: {err}", file.path)),
        }
    }
    Err(format!(
        "failed to create a unique temporary file for {}: {}",
        file.path,
        last_error.map(|err| err.to_string()).unwrap_or_default()
    ))
}

#[cfg(unix)]
fn permission_mode(permissions: &fs::Permissions) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(permissions.mode() & 0o7777)
}

#[cfg(not(unix))]
fn permission_mode(_permissions: &fs::Permissions) -> Option<u32> {
    None
}

fn apply_permissions(path: &Path, mode: Option<u32>, readonly: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = mode.unwrap_or(if readonly { 0o444 } else { 0o644 }) & 0o7777;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        let metadata = fs::metadata(path)?;
        let mut permissions = metadata.permissions();
        permissions.set_readonly(readonly);
        fs::set_permissions(path, permissions)
    }
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_for_replace(target: &Path) {
    if let Ok(metadata) = fs::metadata(target) {
        if metadata.permissions().readonly() {
            let mut permissions = metadata.permissions();
            permissions.set_readonly(false);
            let _ = fs::set_permissions(target, permissions);
        }
    }
}

fn relative_workspace_path(root_canon: &Path, target: &Path) -> Result<String, String> {
    let canonical = fs::canonicalize(target)
        .map_err(|err| format!("cannot resolve {} for checkpoint: {err}", target.display()))?;
    let relative = canonical.strip_prefix(root_canon).map_err(|_| {
        format!(
            "cannot checkpoint {}: path is outside workspace root {}",
            target.display(),
            root_canon.display()
        )
    })?;
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => {
                return Err(format!(
                    "cannot checkpoint {}: non-normal relative path component",
                    target.display()
                ))
            }
        }
    }
    if parts.is_empty() {
        return Err(format!(
            "cannot checkpoint {}: empty relative path",
            target.display()
        ));
    }
    let joined = parts.join("/");
    validate_relative_manifest_path(&joined)?;
    Ok(joined)
}

/// Validate a manifest-relative path before ever joining it to the workspace.
pub(crate) fn validate_relative_manifest_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.len() > 4096
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
    {
        return Err(format!("invalid relative path '{path}'"));
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return Err(format!("invalid relative path '{path}'"));
        }
    }
    let parsed = Path::new(path);
    if parsed.is_absolute()
        || !parsed
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(format!("invalid relative path '{path}'"));
    }
    Ok(())
}

fn validate_snapshot_rel(path: &str) -> Result<(), String> {
    validate_relative_manifest_path(path)?;
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() != 2 || parts[0] != "files" {
        return Err(format!("invalid snapshot path '{path}'"));
    }
    Ok(())
}

fn validate_hash(hash: &str) -> Result<(), String> {
    if hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(format!("invalid content hash '{hash}'"))
    }
}

/// Validate an undo batch ID for safe use as a directory name.
pub fn validate_batch_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || id.starts_with('.')
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(format!("invalid checkpoint id '{id}'"));
    }
    Ok(())
}

fn canonical_root(root: &Path) -> PathBuf {
    fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

fn next_batch_id() -> String {
    let counter = BATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "batch-{:013}-{}-{counter}",
        now_unix_ms(),
        std::process::id()
    )
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

fn format_utc(unix_ms: u64) -> String {
    let total_seconds = (unix_ms / 1000) as i64;
    let days = total_seconds.div_euclid(86_400);
    let seconds_of_day = total_seconds.rem_euclid(86_400);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = (z - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ripseek-undo-unit-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_utc(1_000), "1970-01-01T00:00:01Z");
    }

    #[test]
    fn validates_manifest_relative_paths_and_ids() {
        assert!(validate_relative_manifest_path("src/main.rs").is_ok());
        assert!(validate_relative_manifest_path("a/b.txt").is_ok());
        for bad in [
            "",
            "/etc/passwd",
            "../outside.txt",
            "a/../b",
            "a//b",
            "a\\b",
            "C:drive",
            "./a",
        ] {
            assert!(
                validate_relative_manifest_path(bad).is_err(),
                "should reject {bad:?}"
            );
        }
        assert!(validate_snapshot_rel("files/0000.snapshot").is_ok());
        assert!(validate_snapshot_rel("../manifest.json").is_err());
        assert!(validate_snapshot_rel("files/../manifest.json").is_err());
        assert!(validate_batch_id("batch-123-4-0").is_ok());
        assert!(validate_batch_id("../escape").is_err());
        assert!(validate_batch_id(".hidden").is_err());
    }

    #[test]
    fn creates_lists_and_restores_checkpoints_atomically() {
        let root = temp_root();
        let file = root.join("src").join("main.rs");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "fn main() {}\n").unwrap();
        let permissions = fs::metadata(&file).unwrap().permissions();
        let original = fs::read(&file).unwrap();
        let updated = b"fn main() { changed(); }\n";
        let entry = SnapshotEntry {
            path: &file,
            contents: &original,
            updated,
            permissions: &permissions,
        };
        let id = create_checkpoint(&root, &[entry]).unwrap();
        assert!(validate_batch_id(&id).is_ok());

        let manifests = list_checkpoints(&root).unwrap();
        assert_eq!(manifests.len(), 1);
        assert_eq!(manifests[0].version, MANIFEST_VERSION);
        assert_eq!(manifests[0].status, STATUS_PREPARED);
        assert_eq!(manifests[0].id, id);
        assert_eq!(manifests[0].files[0].path, "src/main.rs");
        assert_eq!(
            manifests[0].files[0].hash,
            hash::hash_bytes("fn main() {}\n".as_bytes())
        );
        let updated_hash = hash::hash_bytes(updated);
        assert_eq!(
            manifests[0].files[0].after_hash.as_deref(),
            Some(updated_hash.as_str())
        );

        fs::write(&file, "fn main() { changed(); }\n").unwrap();
        let preview = restore_checkpoint(&root, &id, true).unwrap();
        assert_eq!(preview.id, id);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "fn main() { changed(); }\n"
        );
        assert_eq!(list_checkpoints(&root).unwrap().len(), 1);

        restore_checkpoint(&root, &id, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "fn main() {}\n");
        assert!(list_checkpoints(&root).unwrap().is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_tampered_snapshot_hash_and_traversal_paths() {
        let root = temp_root();
        let file = root.join("a.txt");
        fs::write(&file, "original\n").unwrap();
        let permissions = fs::metadata(&file).unwrap().permissions();
        let original = fs::read(&file).unwrap();
        let entry = SnapshotEntry {
            path: &file,
            contents: &original,
            updated: b"updated\n",
            permissions: &permissions,
        };
        let id = create_checkpoint(&root, &[entry]).unwrap();
        fs::write(&file, "updated\n").unwrap();

        let snapshot_path = root
            .join(STATE_DIR)
            .join(UNDO_DIR)
            .join(&id)
            .join("files")
            .join("0000.snapshot");
        fs::write(&snapshot_path, "tampered\n").unwrap();
        let err = restore_checkpoint(&root, &id, false).unwrap_err();
        assert!(err.contains("hash mismatch"), "{err}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "updated\n");

        // Build a malicious manifest that points outside the workspace.
        let bad_id = "batch-malicious";
        let bad_dir = root.join(STATE_DIR).join(UNDO_DIR).join(bad_id);
        fs::create_dir_all(bad_dir.join("files")).unwrap();
        fs::write(bad_dir.join("files/0000.snapshot"), "escape\n").unwrap();
        let digest = hash::hash_bytes(b"escape\n");
        let manifest = json!({
            "version": 1,
            "id": bad_id,
            "created_at": "2026-01-01T00:00:00Z",
            "created_at_unix_ms": 1,
            "files": [{
                "path": "../escape.txt",
                "hash": digest,
                "snapshot": "files/0000.snapshot",
                "size": 7,
                "readonly": false
            }]
        });
        fs::write(
            bad_dir.join("manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let err = restore_checkpoint(&root, bad_id, false).unwrap_err();
        assert!(err.contains("invalid relative path"), "{err}");
        assert!(!root.parent().unwrap().join("escape.txt").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn restores_unix_permission_bits() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root();
        let file = root.join("script.sh");
        fs::write(&file, "#!/bin/sh\necho old\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let permissions = fs::metadata(&file).unwrap().permissions();
        let original = fs::read(&file).unwrap();
        let entry = SnapshotEntry {
            path: &file,
            contents: &original,
            updated: b"#!/bin/sh\necho new\n",
            permissions: &permissions,
        };
        let id = create_checkpoint(&root, &[entry]).unwrap();
        fs::write(&file, "#!/bin/sh\necho new\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        restore_checkpoint(&root, &id, false).unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        let _ = fs::remove_dir_all(&root);
    }
}
