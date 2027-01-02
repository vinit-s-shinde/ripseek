//! Delta-aware read sessions and scoped repository facts for `ripseek`.
//!
//! * Sessions live in `.ripseek/sessions/<ID>.json` and remember each file's
//!   content hash plus the line ranges already sent to the agent. Re-reading an
//!   unchanged file (or an already-covered range) yields a compact
//!   `unchanged @<short-hash>` stub instead of resending the same content.
//! * Repo facts live in the git-trackable `.ripseek/facts.json` file and map
//!   file globs (`src/auth/**`, `*.rs`, ...) to short invariants that are
//!   attached automatically when `read` or `edit` touches matching files.

use crate::cli::{MemoryAction, MemoryAddArgs, MemoryArgs, MemoryCheckArgs, MemoryListArgs};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const STATE_DIR: &str = ".ripseek";
const SESSIONS_DIR: &str = "sessions";
const FACTS_FILE: &str = "facts.json";
const SESSION_VERSION: u64 = 1;
const FACTS_VERSION: u64 = 1;

/// Session ID used by `read --delta` when no `--session <ID>` is supplied.
pub const DEFAULT_SESSION: &str = "default";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Hash and coverage state for one file in a read session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    pub hash: String,
    pub full: bool,
    pub ranges: Vec<(usize, usize)>,
}

impl FileState {
    fn covers(&self, range: Option<(usize, usize)>) -> bool {
        match range {
            None => self.full,
            Some((start, end)) => {
                self.full
                    || self
                        .ranges
                        .iter()
                        .any(|&(seen_start, seen_end)| seen_start <= start && end <= seen_end)
            }
        }
    }
}

/// One session's file state map.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionState {
    pub files: BTreeMap<String, FileState>,
}

/// One scoped repository invariant keyed by a file glob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub glob: String,
    pub fact: String,
}

/// Validate a session ID before using it as a file name.
pub fn validate_session_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
    {
        return Err(format!("invalid session id '{id}'"));
    }
    Ok(())
}

fn session_path(root: &Path, id: &str) -> Result<PathBuf, String> {
    validate_session_id(id)?;
    Ok(root
        .join(STATE_DIR)
        .join(SESSIONS_DIR)
        .join(format!("{id}.json")))
}

/// Lock a stable sidecar because saving replaces the JSON file itself.
/// Keep the sidecar in place so all waiters lock the same file.
pub fn lock_session(root: &Path, id: &str) -> Result<fs::File, String> {
    let path = session_path(root, id)?.with_extension("lock");
    let parent = path.parent().expect("session path has a parent");
    fs::create_dir_all(parent)
        .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|err| format!("failed to open {}: {err}", path.display()))?;
    file.lock()
        .map_err(|err| format!("failed to lock {}: {err}", path.display()))?;
    Ok(file)
}

/// Load a read session (a missing session file starts empty).
pub fn load_session(root: &Path, id: &str) -> Result<SessionState, String> {
    let path = session_path(root, id)?;
    match fs::read_to_string(&path) {
        Ok(text) => parse_session(&text)
            .map_err(|err| format!("invalid session file {}: {err}", path.display())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(SessionState::default()),
        Err(err) => Err(format!("failed to read {}: {err}", path.display())),
    }
}

fn parse_session(text: &str) -> Result<SessionState, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|err| format!("invalid session JSON: {err}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "session JSON must be an object".to_string())?;
    if let Some(version) = object.get("version") {
        let version = version
            .as_u64()
            .ok_or_else(|| "session 'version' must be a number".to_string())?;
        if version != SESSION_VERSION {
            return Err(format!("unsupported session version {version}"));
        }
    }
    let files = object
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| "session JSON must contain a 'files' object".to_string())?;
    let mut state = SessionState::default();
    for (key, item) in files {
        if key.is_empty() {
            return Err("session contains an empty file key".to_string());
        }
        let entry = item
            .as_object()
            .ok_or_else(|| format!("session entry '{key}' must be an object"))?;
        let hash = entry
            .get("hash")
            .and_then(Value::as_str)
            .filter(|hash| !hash.is_empty())
            .ok_or_else(|| format!("session entry '{key}' is missing a hash"))?
            .to_string();
        let full = match entry.get("full") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| format!("session entry '{key}': 'full' must be a boolean"))?,
            None => false,
        };
        let mut ranges = Vec::new();
        if let Some(value) = entry.get("ranges") {
            let array = value
                .as_array()
                .ok_or_else(|| format!("session entry '{key}': 'ranges' must be an array"))?;
            for range in array {
                let pair = range.as_array().ok_or_else(|| {
                    format!("session entry '{key}': each range must be [start, end]")
                })?;
                if pair.len() != 2 {
                    return Err(format!(
                        "session entry '{key}': each range must be [start, end]"
                    ));
                }
                let start = pair[0].as_u64().ok_or_else(|| {
                    format!("session entry '{key}': range start must be an integer")
                })?;
                let end = pair[1].as_u64().ok_or_else(|| {
                    format!("session entry '{key}': range end must be an integer")
                })?;
                let start = usize::try_from(start)
                    .map_err(|_| format!("session entry '{key}': range start is too large"))?;
                let end = usize::try_from(end)
                    .map_err(|_| format!("session entry '{key}': range end is too large"))?;
                // Older versions could record a zero-line window as [start, start - 1].
                if start.checked_sub(1) == Some(end) {
                    continue;
                }
                if start == 0 || end == 0 || start > end {
                    return Err(format!(
                        "session entry '{key}': invalid range [{start},{end}]"
                    ));
                }
                ranges.push((start, end));
            }
        }
        state.files.insert(
            key.clone(),
            FileState {
                hash,
                full,
                ranges: merge_ranges(ranges),
            },
        );
    }
    Ok(state)
}

/// Atomically save a read session under `.ripseek/sessions/<id>.json`.
pub fn save_session(root: &Path, id: &str, state: &SessionState) -> Result<(), String> {
    let path = session_path(root, id)?;
    let dir = path
        .parent()
        .ok_or_else(|| format!("invalid session path {}", path.display()))?;
    fs::create_dir_all(dir).map_err(|err| format!("failed to create {}: {err}", dir.display()))?;

    let mut files = serde_json::Map::new();
    for (key, file) in &state.files {
        let ranges: Vec<Value> = file
            .ranges
            .iter()
            .map(|(start, end)| json!([start, end]))
            .collect();
        files.insert(
            key.clone(),
            json!({
                "hash": file.hash,
                "full": file.full,
                "ranges": ranges,
            }),
        );
    }
    let value = json!({
        "version": SESSION_VERSION,
        "session": id,
        "files": Value::Object(files),
    });
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&value)
            .map_err(|err| format!("failed to serialize session: {err}"))?
    );
    write_atomic(&path, rendered.as_bytes())
}

pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid state path {}", target.display()))?;
    let mut last_error = None;
    for _ in 0..100 {
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".{name}.ripseek-state-{}-{nonce}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(mut handle) => {
                let result = (|| -> io::Result<()> {
                    handle.write_all(bytes)?;
                    handle.flush()?;
                    handle.sync_all()?;
                    Ok(())
                })();
                if let Err(err) = result {
                    let _ = fs::remove_file(&temp);
                    return Err(format!("failed to write {}: {err}", target.display()));
                }
                drop(handle);
                if let Err(err) = fs::rename(&temp, target) {
                    let _ = fs::remove_file(&temp);
                    return Err(format!("failed to replace {}: {err}", target.display()));
                }
                return Ok(());
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
            }
            Err(err) => return Err(format!("failed to write {}: {err}", target.display())),
        }
    }
    Err(format!(
        "failed to create a unique temp file for {}: {}",
        target.display(),
        last_error.map(|err| err.to_string()).unwrap_or_default()
    ))
}

/// Return true if this revision already covers the selected lines. Otherwise
/// record the nonempty selection and return false. `None` means a full-file read.
pub fn classify_and_record(
    state: &mut SessionState,
    key: &str,
    content_hash: &str,
    range: Option<(usize, usize)>,
) -> bool {
    if let Some(existing) = state.files.get(key) {
        if existing.hash == content_hash && existing.covers(range) {
            return true;
        }
    }
    let entry = state
        .files
        .entry(key.to_string())
        .or_insert_with(|| FileState {
            hash: content_hash.to_string(),
            full: false,
            ranges: Vec::new(),
        });
    if entry.hash != content_hash {
        entry.hash = content_hash.to_string();
        entry.full = false;
        entry.ranges.clear();
    }
    match range {
        None => {
            entry.full = true;
            entry.ranges.clear();
        }
        Some((start, end)) => {
            if !entry.full {
                entry.ranges.push((start, end));
                entry.ranges = merge_ranges(std::mem::take(&mut entry.ranges));
            }
        }
    }
    false
}

fn merge_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1.saturating_add(1) {
                if end > last.1 {
                    last.1 = end;
                }
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

/// Convert a file path to the normalized workspace-relative key used by
/// sessions, hooks, and fact matching. Paths outside the workspace stay in
/// normalized absolute form.
pub fn relative_key(root: &Path, path: &Path) -> String {
    let root_canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let resolved = fs::canonicalize(&absolute).unwrap_or(absolute);
    let mut bases: Vec<&Path> = vec![root_canon.as_path()];
    if root != root_canon.as_path() {
        bases.push(root);
    }
    for base in bases {
        if let Ok(relative) = resolved.strip_prefix(base) {
            if let Some(key) = relative_parts(relative) {
                return key;
            }
        }
    }
    normalize_path(&resolved.to_string_lossy())
        .trim_start_matches('/')
        .to_string()
}

fn relative_parts(relative: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn normalize_path(path: &str) -> String {
    let mut normalized = path.replace('\\', "/");
    while let Some(rest) = normalized.strip_prefix("./") {
        normalized = rest.to_string();
    }
    normalized
}

/// Normalize and validate a fact glob pattern.
pub fn normalize_glob(pattern: &str) -> Result<String, String> {
    let trimmed = pattern.trim();
    if trimmed.is_empty() {
        return Err("fact glob must not be empty".to_string());
    }
    if trimmed.contains('\0') || trimmed.contains('\n') || trimmed.contains('\r') {
        return Err("fact glob must be a single line".to_string());
    }
    let mut normalized = trimmed.replace('\\', "/");
    while let Some(rest) = normalized.strip_prefix("./") {
        normalized = rest.to_string();
    }
    let normalized = normalized.trim_end_matches('/').to_string();
    if normalized.is_empty() || normalized.starts_with('/') {
        return Err(format!("invalid fact glob '{pattern}'"));
    }
    for part in normalized.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("invalid fact glob '{pattern}'"));
        }
    }
    Ok(normalized)
}

/// Match a repository-relative path against a glob supporting `*`, `?`, and
/// `**` path components. Patterns without `/` match the file name at any depth.
pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let Ok(pattern) = normalize_glob(pattern) else {
        return false;
    };
    let path = normalize_path(path);
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        return false;
    }
    if !pattern.contains('/') {
        let name = path.rsplit('/').next().unwrap_or(path);
        return segment_matches(&pattern, name);
    }
    let pattern_parts: Vec<&str> = pattern.split('/').collect();
    let path_parts: Vec<&str> = path.split('/').collect();
    components_match(&pattern_parts, &path_parts)
}

fn components_match(pattern: &[&str], path: &[&str]) -> bool {
    let pattern_len = pattern.len();
    let path_len = path.len();
    let mut table = vec![vec![false; path_len + 1]; pattern_len + 1];
    table[pattern_len][path_len] = true;
    for index in (0..pattern_len).rev() {
        if pattern[index] == "**" {
            for path_index in (0..=path_len).rev() {
                table[index][path_index] = table[index + 1][path_index]
                    || (path_index < path_len && table[index][path_index + 1]);
            }
        } else {
            for path_index in 0..path_len {
                table[index][path_index] = table[index + 1][path_index + 1]
                    && segment_matches(pattern[index], path[path_index]);
            }
        }
    }
    table[0][0]
}

fn segment_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let mut row = vec![false; text.len() + 1];
    row[0] = true;
    for token in pattern {
        let mut next = vec![false; text.len() + 1];
        if token == '*' {
            let mut seen = false;
            for (index, value) in row.iter().enumerate() {
                seen |= *value;
                next[index] = seen;
            }
        } else if token == '?' {
            next[1..].copy_from_slice(&row[..text.len()]);
        } else {
            for index in 1..=text.len() {
                if text[index - 1] == token {
                    next[index] = row[index - 1];
                }
            }
        }
        row = next;
    }
    row[text.len()]
}

/// Path to the git-trackable facts store.
pub fn facts_path(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join(FACTS_FILE)
}

/// Load `.ripseek/facts.json` (a missing file means no facts).
pub fn load_facts(root: &Path) -> Result<Vec<Fact>, String> {
    let path = facts_path(root);
    match fs::read_to_string(&path) {
        Ok(text) => parse_facts(&text)
            .map_err(|err| format!("invalid facts file {}: {err}", path.display())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(format!("failed to read {}: {err}", path.display())),
    }
}

/// Parse facts JSON.
pub fn parse_facts(text: &str) -> Result<Vec<Fact>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|err| format!("invalid facts JSON: {err}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "facts JSON must be an object".to_string())?;
    if let Some(version) = object.get("version") {
        let version = version
            .as_u64()
            .ok_or_else(|| "facts 'version' must be a number".to_string())?;
        if version != FACTS_VERSION {
            return Err(format!("unsupported facts version {version}"));
        }
    }
    let entries = object
        .get("facts")
        .and_then(Value::as_array)
        .ok_or_else(|| "facts JSON must contain a 'facts' array".to_string())?;
    let mut facts = Vec::with_capacity(entries.len());
    for (index, item) in entries.iter().enumerate() {
        let entry = item
            .as_object()
            .ok_or_else(|| format!("facts[{index}] must be an object"))?;
        let glob = entry
            .get("glob")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("facts[{index}] is missing a string 'glob'"))?;
        let glob = normalize_glob(glob).map_err(|err| format!("facts[{index}]: {err}"))?;
        let fact = entry
            .get("fact")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|fact| !fact.is_empty())
            .ok_or_else(|| format!("facts[{index}] is missing a non-empty 'fact'"))?;
        if fact.contains('\n') || fact.contains('\r') {
            return Err(format!("facts[{index}]: 'fact' must be a single line"));
        }
        facts.push(Fact {
            glob,
            fact: fact.to_string(),
        });
    }
    Ok(facts)
}

/// Atomically save the facts store as pretty JSON.
pub fn save_facts(root: &Path, facts: &[Fact]) -> Result<(), String> {
    let path = facts_path(root);
    let dir = path
        .parent()
        .ok_or_else(|| format!("invalid facts path {}", path.display()))?;
    fs::create_dir_all(dir).map_err(|err| format!("failed to create {}: {err}", dir.display()))?;
    let entries: Vec<Value> = facts
        .iter()
        .map(|fact| json!({ "glob": fact.glob, "fact": fact.fact }))
        .collect();
    let value = json!({
        "version": FACTS_VERSION,
        "facts": entries,
    });
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&value)
            .map_err(|err| format!("failed to serialize facts: {err}"))?
    );
    write_atomic(&path, rendered.as_bytes())
}

/// Add a fact, returning `false` when the identical glob/fact pair exists.
pub fn add_fact(root: &Path, glob: &str, fact: &str) -> Result<bool, String> {
    let glob = normalize_glob(glob)?;
    let fact = fact.trim();
    if fact.is_empty() {
        return Err("fact must not be empty".to_string());
    }
    if fact.contains('\n') || fact.contains('\r') {
        return Err("fact must be a single line".to_string());
    }
    let mut facts = load_facts(root)?;
    if facts
        .iter()
        .any(|existing| existing.glob == glob && existing.fact == fact)
    {
        return Ok(false);
    }
    facts.push(Fact {
        glob,
        fact: fact.to_string(),
    });
    save_facts(root, &facts)?;
    Ok(true)
}

/// Return facts matching any of the given workspace-relative paths, preserving
/// fact-file order and deduplicating by glob/fact.
pub fn matching_facts(facts: &[Fact], relative_paths: &[String]) -> Vec<Fact> {
    let mut matched = Vec::new();
    for fact in facts {
        if relative_paths
            .iter()
            .any(|path| glob_matches(&fact.glob, path))
            && !matched.contains(fact)
        {
            matched.push(fact.clone());
        }
    }
    matched
}

/// Entry point for `ripseek memory [add|list|check]`.
pub fn run(args: MemoryArgs) -> Result<(), String> {
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    run_at(&root, args, &mut out)
}

/// Testable memory command entry point writing to an injected sink.
pub(crate) fn run_at<W: Write>(root: &Path, args: MemoryArgs, out: &mut W) -> Result<(), String> {
    let write_error = |err: io::Error| format!("failed to write output: {err}");

    match args
        .action
        .unwrap_or(MemoryAction::List(MemoryListArgs { json: false }))
    {
        MemoryAction::Add(args) => run_add(&mut *out, root, args)?,
        MemoryAction::List(args) => run_list(&mut *out, root, args)?,
        MemoryAction::Check(args) => run_check(&mut *out, root, args)?,
    }
    out.flush().map_err(write_error)?;
    Ok(())
}

fn run_add<W: Write>(out: &mut W, root: &Path, args: MemoryAddArgs) -> Result<(), String> {
    let glob = normalize_glob(&args.glob)?;
    let fact = args.fact.trim().to_string();
    let added = add_fact(root, &glob, &fact)?;
    if added {
        writeln!(out, "added fact [{glob}] {fact}")
    } else {
        writeln!(out, "fact already exists [{glob}] {fact}")
    }
    .map_err(|err| format!("failed to write output: {err}"))
}

fn run_list<W: Write>(out: &mut W, root: &Path, args: MemoryListArgs) -> Result<(), String> {
    let facts = load_facts(root)?;
    if args.json {
        for fact in facts {
            let record = json!({
                "type": "fact",
                "glob": fact.glob,
                "fact": fact.fact,
            });
            writeln!(out, "{record}").map_err(|err| format!("failed to write output: {err}"))?;
        }
    } else if facts.is_empty() {
        writeln!(out, "no facts recorded")
            .map_err(|err| format!("failed to write output: {err}"))?;
    } else {
        for fact in facts {
            writeln!(out, "[{}] {}", fact.glob, fact.fact)
                .map_err(|err| format!("failed to write output: {err}"))?;
        }
    }
    Ok(())
}

fn run_check<W: Write>(out: &mut W, root: &Path, args: MemoryCheckArgs) -> Result<(), String> {
    let facts = load_facts(root)?;
    if args.paths.is_empty() {
        if args.json {
            let record = json!({
                "type": "check",
                "valid": true,
                "facts": facts.len(),
            });
            writeln!(out, "{record}").map_err(|err| format!("failed to write output: {err}"))?;
        } else {
            writeln!(out, "{} fact(s) valid", facts.len())
                .map_err(|err| format!("failed to write output: {err}"))?;
        }
        return Ok(());
    }

    for raw_path in &args.paths {
        let key = relative_key(root, Path::new(raw_path));
        let matched = matching_facts(&facts, &[key]);
        if args.json {
            if matched.is_empty() {
                let record = json!({
                    "type": "fact_match",
                    "path": raw_path,
                    "glob": Value::Null,
                    "fact": Value::Null,
                });
                writeln!(out, "{record}")
                    .map_err(|err| format!("failed to write output: {err}"))?;
            } else {
                for fact in matched {
                    let record = json!({
                        "type": "fact_match",
                        "path": raw_path,
                        "glob": fact.glob,
                        "fact": fact.fact,
                    });
                    writeln!(out, "{record}")
                        .map_err(|err| format!("failed to write output: {err}"))?;
                }
            }
        } else if matched.is_empty() {
            writeln!(out, "{raw_path}: no matching facts")
                .map_err(|err| format!("failed to write output: {err}"))?;
        } else {
            writeln!(out, "{raw_path}:").map_err(|err| format!("failed to write output: {err}"))?;
            for fact in matched {
                writeln!(out, "  [{}] {}", fact.glob, fact.fact)
                    .map_err(|err| format!("failed to write output: {err}"))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ripseek-memory-unit-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn validates_session_ids_and_roundtrips_sessions() {
        assert!(validate_session_id("agent-1").is_ok());
        assert!(validate_session_id("_team.session_2").is_ok());
        for bad in ["", "../escape", "a/b", "a\\b", ".hidden", "has space"] {
            assert!(validate_session_id(bad).is_err(), "should reject {bad:?}");
        }

        let root = temp_root();
        let mut state = SessionState::default();
        assert!(!classify_and_record(
            &mut state,
            "src/main.rs",
            "hash-one",
            None
        ));
        assert!(classify_and_record(
            &mut state,
            "src/main.rs",
            "hash-one",
            None
        ));
        assert!(classify_and_record(
            &mut state,
            "src/main.rs",
            "hash-one",
            Some((2, 4))
        ));
        save_session(&root, "s1", &state).unwrap();
        let loaded = load_session(&root, "s1").unwrap();
        assert_eq!(loaded, state);
        assert!(load_session(&root, "missing").unwrap().files.is_empty());

        // A changed hash invalidates the stub and resets coverage.
        assert!(!classify_and_record(
            &mut state,
            "src/main.rs",
            "hash-two",
            None
        ));
        let entry = state.files.get("src/main.rs").unwrap();
        assert_eq!(entry.hash, "hash-two");
        assert!(entry.full);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tracks_and_merges_partial_ranges() {
        let mut state = SessionState::default();
        assert!(!classify_and_record(&mut state, "a.rs", "h", Some((5, 8))));
        assert!(!classify_and_record(&mut state, "a.rs", "h", Some((1, 4))));
        assert!(classify_and_record(&mut state, "a.rs", "h", Some((2, 6))));
        assert!(!classify_and_record(&mut state, "a.rs", "h", Some((1, 9))));
        let entry = state.files.get("a.rs").unwrap();
        assert_eq!(entry.ranges, vec![(1, 9)]);
        assert!(!entry.full);
        let _ = classify_and_record(&mut state, "a.rs", "h", None);
        assert!(classify_and_record(&mut state, "a.rs", "h", None));
        assert!(state.files.get("a.rs").unwrap().full);
    }

    #[test]
    fn matches_globs_with_stars_globsstars_and_filenames() {
        assert!(glob_matches("src/auth/**", "src/auth/token.rs"));
        assert!(glob_matches("src/auth/**", "src/auth/deep/nested/mod.rs"));
        assert!(!glob_matches("src/auth/**", "src/user/token.rs"));
        assert!(glob_matches("**/*.rs", "main.rs"));
        assert!(glob_matches("**/*.rs", "src/main.rs"));
        assert!(!glob_matches("**/*.rs", "src/main.py"));
        assert!(glob_matches("src/*.rs", "src/main.rs"));
        assert!(!glob_matches("src/*.rs", "src/nested/main.rs"));
        assert!(glob_matches("*.rs", "src/nested/main.rs"));
        assert!(glob_matches("src/**/test_?.rs", "src/a/b/test_1.rs"));
        assert!(!glob_matches("src/**/test_?.rs", "src/test_12.rs"));
        assert!(!glob_matches("../**", "src/main.rs"));
        assert!(glob_matches("src\\auth\\**", "src/auth/token.rs"));
        assert!(normalize_glob("./src//auth/").is_err());
    }

    #[test]
    fn normalizes_existing_and_missing_workspace_keys() {
        let root = temp_root();
        let existing = root.join("src").join("lib.rs");
        fs::create_dir_all(existing.parent().unwrap()).unwrap();
        fs::write(&existing, "fn x() {}\n").unwrap();
        assert_eq!(relative_key(&root, &existing), "src/lib.rs");
        assert_eq!(relative_key(&root, Path::new("src/lib.rs")), "src/lib.rs");
        assert_eq!(
            relative_key(&root, Path::new("src/missing.rs")),
            "src/missing.rs"
        );
        assert_ne!(
            relative_key(&root, Path::new("../outside.txt")),
            "outside.txt"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn persists_facts_and_matches_paths() {
        let root = temp_root();
        let secret = ["src/auth/", "**"].concat();
        assert!(add_fact(&root, &secret, "auth tokens use UTC seconds").unwrap());
        assert!(!add_fact(&root, &secret, "auth tokens use UTC seconds").unwrap());
        assert!(add_fact(&root, "*.md", "docs use ASCII arrows").unwrap());
        let facts = load_facts(&root).unwrap();
        assert_eq!(facts.len(), 2);

        let matched = matching_facts(&facts, &["src/auth/login.rs".to_string()]);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].fact, "auth tokens use UTC seconds");
        let docs = matching_facts(&facts, &["docs/guide.md".to_string()]);
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].glob, "*.md");

        assert!(add_fact(&root, "", "bad").is_err());
        assert!(add_fact(&root, "src/**", "   ").is_err());
        assert!(add_fact(&root, "src/**", "line1\nline2").is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
