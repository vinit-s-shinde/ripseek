//! `ripseek edit`: validated, atomic batch search/replace edits.

use crate::ast::syntax::{extract_symbols, LanguageId, Symbol, SyntaxDiagnostic};
use crate::cli::EditArgs;
use crate::index::graph;
use crate::index::reuse::{
    caller_count, FreshIndex, OpenDiagnostics, ReuseDiagnostics, WarmIndexProvider,
};
use crate::tools::{hash, hooks, memory, undo};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Maximum LCS matrix cells before falling back to a linear-space `-/+` diff.
const MAX_LCS_CELLS: usize = 250_000;

const PLAN_PREFIX: &str = "rsp1";
const PLAN_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
struct RawEdit {
    file: String,
    search: String,
    replace: String,
    guards: EditGuards,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct EditGuards {
    expected_hash: Option<String>,
    expected_span: Option<ByteRange>,
    expected_symbol: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct ByteRange {
    start: usize,
    end: usize,
}

struct PlanGuard {
    expected_hash: String,
    expected_span: ByteRange,
}

struct EditOp {
    number: usize,
    search: String,
    replace: String,
    guards: EditGuards,
    plan: Option<PlanGuard>,
}

struct FileEdits {
    path: PathBuf,
    path_key: String,
    display: String,
    ops: Vec<EditOp>,
}

#[derive(Debug, Clone, Copy)]
struct TextMutation {
    start: usize,
    end: usize,
    replacement_len: usize,
}

#[derive(Debug, Clone, Copy)]
struct ResolvedOperation {
    number: usize,
    span: ByteRange,
}

struct AppliedFile {
    path: PathBuf,
    path_key: String,
    display: String,
    original: String,
    updated: String,
    original_hash: String,
    permissions: fs::Permissions,
    changed: bool,
    mutations: Vec<TextMutation>,
    resolutions: Vec<ResolvedOperation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EditPlan {
    version: u32,
    operations: Vec<PlanOperation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanOperation {
    number: usize,
    file: String,
    path_key: String,
    search: String,
    replace: String,
    expected_hash: String,
    span: ByteRange,
}

#[derive(Debug, Clone, Serialize)]
struct RangeReport {
    start_byte: usize,
    end_byte: usize,
    start_line: usize,
    end_line: usize,
}

#[derive(Debug, Clone, Serialize)]
struct EditConflict {
    #[serde(rename = "type")]
    record_type: &'static str,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
    edit: usize,
    file: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_revision: Option<String>,
    latest_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_range: Option<RangeReport>,
    affected_range: Option<RangeReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actual_symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<bool>,
}

/// Detailed edit failure used by MCP to expose structured conflict records.
#[derive(Debug)]
pub(crate) struct EditFailure {
    pub message: String,
    pub structured: Option<serde_json::Value>,
}

impl From<String> for EditFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            structured: None,
        }
    }
}

/// Options shared by CLI and MCP edit entry points.
#[derive(Debug, Clone, Default)]
pub(crate) struct EditOptions {
    pub dry_run: bool,
    pub plan: Option<String>,
    /// Reject plan operations that resolve outside the supplied root.
    pub confine_to_root: bool,
}

/// Read the optional JSON edit payload from `--stdin` or `--patch-file`.
fn read_payload(args: &EditArgs) -> Result<Option<String>, String> {
    if args.stdin {
        let mut buffer = String::new();
        io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|err| format!("failed to read edit JSON from stdin: {err}"))?;
        Ok(Some(buffer))
    } else if let Some(path) = &args.patch_file {
        fs::read_to_string(path)
            .map(Some)
            .map_err(|err| format!("failed to read edit patch file {}: {err}", path.display()))
    } else if args.plan.is_some() {
        Ok(None)
    } else {
        Err("provide --stdin or --patch-file <PATH>".to_string())
    }
}

fn parse_edits(json: &str) -> Result<Vec<RawEdit>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|err| format!("invalid edit JSON: {err}"))?;
    let array = value
        .as_array()
        .ok_or_else(|| "edit JSON must be an array of objects".to_string())?;
    let mut edits = Vec::with_capacity(array.len());
    for (index, item) in array.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| format!("edit #{}: expected an object", index + 1))?;
        let file = required_string(object, "file", index)?;
        let search = required_string(object, "search", index)?;
        if search.is_empty() {
            return Err(format!("edit #{}: 'search' must not be empty", index + 1));
        }
        let replace = required_string(object, "replace", index)?;
        let guards = parse_guards(object, index)?;
        edits.push(RawEdit {
            file,
            search,
            replace,
            guards,
        });
    }
    Ok(edits)
}

fn parse_guards(
    object: &serde_json::Map<String, serde_json::Value>,
    index: usize,
) -> Result<EditGuards, String> {
    let expected_hash = match object.get("expected_hash") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(raw)) => Some(normalize_expected_hash(raw, index)?),
        Some(_) => {
            return Err(format!(
                "edit #{}: 'expected_hash' must be a string",
                index + 1
            ))
        }
    };
    let expected_span = match object.get("expected_span") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(parse_expected_span(value, index)?),
    };
    let expected_symbol = match object.get("expected_symbol") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(value)) => {
            if value.trim().is_empty() {
                return Err(format!(
                    "edit #{}: 'expected_symbol' must not be empty",
                    index + 1
                ));
            }
            Some(value.clone())
        }
        Some(_) => {
            return Err(format!(
                "edit #{}: 'expected_symbol' must be a string",
                index + 1
            ))
        }
    };
    Ok(EditGuards {
        expected_hash,
        expected_span,
        expected_symbol,
    })
}

fn normalize_expected_hash(raw: &str, index: usize) -> Result<String, String> {
    let mut value = raw.trim();
    if let Some(rest) = value.strip_prefix('@') {
        value = rest;
    }
    if let Some(rest) = value.strip_prefix("sha256:") {
        value = rest;
    }
    let value = value.to_ascii_lowercase();
    if !(12..=64).contains(&value.len()) || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!(
            "edit #{}: 'expected_hash' must be 12-64 hex characters (optional @ or sha256: prefix)",
            index + 1
        ));
    }
    Ok(value)
}

fn parse_expected_span(value: &serde_json::Value, index: usize) -> Result<ByteRange, String> {
    let invalid = || {
        format!(
            "edit #{}: 'expected_span' must be {{start, end}} byte offsets or [start, end]",
            index + 1
        )
    };
    match value {
        serde_json::Value::Object(object) => {
            let start = span_endpoint(object, "start", "start_byte").ok_or_else(invalid)?;
            let end = span_endpoint(object, "end", "end_byte").ok_or_else(invalid)?;
            if start > end {
                return Err(format!(
                    "edit #{}: 'expected_span' start must be <= end",
                    index + 1
                ));
            }
            Ok(ByteRange { start, end })
        }
        serde_json::Value::Array(array) if array.len() == 2 => {
            let start = json_offset(&array[0]).ok_or_else(invalid)?;
            let end = json_offset(&array[1]).ok_or_else(invalid)?;
            if start > end {
                return Err(format!(
                    "edit #{}: 'expected_span' start must be <= end",
                    index + 1
                ));
            }
            Ok(ByteRange { start, end })
        }
        _ => Err(invalid()),
    }
}

fn span_endpoint(
    object: &serde_json::Map<String, serde_json::Value>,
    primary: &str,
    alias: &str,
) -> Option<usize> {
    object
        .get(primary)
        .or_else(|| object.get(alias))
        .and_then(json_offset)
}

fn json_offset(value: &serde_json::Value) -> Option<usize> {
    let number = value.as_u64()?;
    usize::try_from(number).ok()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    if text.len() % 2 != 0 {
        return Err("plan payload has an odd hex length".to_string());
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let digit = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let (pairs, _) = bytes.as_chunks::<2>();
    for pair in pairs {
        let high = digit(pair[0]).ok_or_else(|| "plan payload is not valid hex".to_string())?;
        let low = digit(pair[1]).ok_or_else(|| "plan payload is not valid hex".to_string())?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn encode_plan(plan: &EditPlan) -> Result<String, String> {
    let payload =
        serde_json::to_vec(plan).map_err(|err| format!("failed to encode edit plan: {err}"))?;
    let checksum = hash::hash_bytes(&payload);
    Ok(format!("{PLAN_PREFIX}.{}.{checksum}", hex_encode(&payload)))
}

fn decode_plan(token: &str) -> Result<EditPlan, String> {
    let token = token.trim();
    let mut parts = token.split('.');
    let prefix = parts.next();
    let payload_hex = parts.next();
    let checksum = parts.next();
    if prefix != Some(PLAN_PREFIX)
        || payload_hex.is_none()
        || checksum.is_none()
        || parts.next().is_some()
    {
        return Err("invalid edit plan token (expected rsp1.<payload>.<checksum>)".to_string());
    }
    let payload = hex_decode(payload_hex.unwrap_or_default())
        .map_err(|err| format!("invalid edit plan token: {err}"))?;
    let actual_checksum = hash::hash_bytes(&payload);
    if checksum != Some(actual_checksum.as_str()) {
        return Err("invalid edit plan token: checksum mismatch".to_string());
    }
    let plan: EditPlan = serde_json::from_slice(&payload)
        .map_err(|err| format!("invalid edit plan token: {err}"))?;
    if plan.version != PLAN_VERSION {
        return Err(format!(
            "unsupported edit plan version {} (expected {PLAN_VERSION})",
            plan.version
        ));
    }
    for (index, operation) in plan.operations.iter().enumerate() {
        if operation.number != index + 1 {
            return Err(
                "invalid edit plan token: operation numbers are not contiguous".to_string(),
            );
        }
        if operation.span.start > operation.span.end {
            return Err("invalid edit plan token: span start exceeds end".to_string());
        }
        if !(12..=64).contains(&operation.expected_hash.len())
            || !operation
                .expected_hash
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("invalid edit plan token: malformed expected hash".to_string());
        }
    }
    Ok(plan)
}

fn required_string(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    index: usize,
) -> Result<String, String> {
    match object.get(key) {
        Some(serde_json::Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(format!("edit #{}: '{key}' must be a string", index + 1)),
        None => Err(format!(
            "edit #{}: missing required field '{key}'",
            index + 1
        )),
    }
}

/// Canonical cross-platform identity stored in edit plans.
fn canonical_path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn hash_matches(actual_full: &str, expected: &str) -> bool {
    let actual = actual_full.to_ascii_lowercase();
    let expected = expected.to_ascii_lowercase();
    if actual == expected {
        return true;
    }
    expected.len() < actual.len() && actual.starts_with(&expected)
}

/// Group edits by canonical file path while preserving first-seen order and
/// operation order. Missing files are reported for every offending edit.
fn group_edits(edits: Vec<RawEdit>, root: &Path) -> Result<Vec<FileEdits>, String> {
    let mut files: Vec<FileEdits> = Vec::new();
    let mut index: HashMap<PathBuf, usize> = HashMap::new();
    let mut errors = Vec::new();

    for (offset, edit) in edits.into_iter().enumerate() {
        let number = offset + 1;
        let mut input_path = PathBuf::from(&edit.file);
        if input_path.is_relative() {
            input_path = root.join(&input_path);
        }
        let canonical = match fs::canonicalize(&input_path) {
            Ok(path) => path,
            Err(err) => {
                errors.push(format!("error: edit #{number}: {}: {err}", edit.file));
                continue;
            }
        };
        let file_index = match index.get(&canonical) {
            Some(&existing) => existing,
            None => {
                let created = files.len();
                index.insert(canonical.clone(), created);
                files.push(FileEdits {
                    path: canonical.clone(),
                    path_key: canonical_path_key(&canonical),
                    display: edit.file.clone(),
                    ops: Vec::new(),
                });
                created
            }
        };
        files[file_index].ops.push(EditOp {
            number,
            search: edit.search,
            replace: edit.replace,
            guards: edit.guards,
            plan: None,
        });
    }

    if errors.is_empty() {
        Ok(files)
    } else {
        Err(errors.join("\n"))
    }
}

fn plan_to_raw_edits(plan: &EditPlan) -> Vec<RawEdit> {
    plan.operations
        .iter()
        .map(|operation| RawEdit {
            file: operation.file.clone(),
            search: operation.search.clone(),
            replace: operation.replace.clone(),
            guards: EditGuards::default(),
        })
        .collect()
}

fn edit_conflict(
    number: usize,
    file: &str,
    kind: &'static str,
    message: String,
    latest_revision: &str,
) -> EditConflict {
    EditConflict {
        record_type: "edit_conflict",
        kind,
        cause: None,
        edit: number,
        file: file.to_string(),
        message,
        expected_revision: None,
        latest_revision: latest_revision.to_string(),
        expected_range: None,
        affected_range: None,
        expected_symbol: None,
        actual_symbol: None,
        plan: None,
    }
}

#[derive(Default)]
struct ConflictLog {
    lines: Vec<String>,
    records: Vec<EditConflict>,
}

impl ConflictLog {
    fn push(&mut self, record: EditConflict) {
        self.lines.push(record.message.clone());
        self.records.push(record);
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

fn structured_conflict_value(records: &[EditConflict]) -> Option<serde_json::Value> {
    if records.is_empty() {
        return None;
    }
    Some(serde_json::json!({
        "type": "edit_conflict",
        "conflicts": records,
    }))
}

fn conflict_failure(errors: Vec<String>, records: Vec<EditConflict>) -> EditFailure {
    let mut problems = errors;
    if !records.is_empty() {
        for record in &records {
            problems.push(record.message.clone());
        }
    }
    let message = format!(
        "edit aborted ({} problem(s)); no files were modified:\n{}",
        problems.len(),
        problems.join("\n")
    );
    EditFailure {
        message,
        structured: structured_conflict_value(&records),
    }
}

fn current_match_span(content: &str, search: &str, fallback: ByteRange) -> ByteRange {
    let positions = occurrence_positions(content, search);
    if positions.len() == 1 {
        let start = positions[0];
        ByteRange {
            start,
            end: start + search.len(),
        }
    } else {
        fallback
    }
}

fn live_file_details(
    path: &Path,
    planned_span: Option<ByteRange>,
    search: Option<&str>,
) -> (
    String,
    Option<String>,
    Option<RangeReport>,
    Option<RangeReport>,
) {
    let content = fs::read_to_string(path).ok();
    let latest = content
        .as_deref()
        .map(|text| hash::hash_bytes(text.as_bytes()))
        .or_else(|| live_file_hash(path))
        .unwrap_or_default();
    let full = content.as_deref().map(|text| {
        range_report(
            text,
            ByteRange {
                start: 0,
                end: text.len(),
            },
        )
    });
    let expected = match (content.as_deref(), planned_span) {
        (Some(text), Some(span)) => Some(range_report(text, span)),
        _ => None,
    };
    let affected = match (content.as_deref(), planned_span) {
        (Some(text), Some(fallback)) => Some(range_report(
            text,
            current_match_span(text, search.unwrap_or(""), fallback),
        )),
        _ => full,
    };
    (latest, content, expected, affected)
}

fn validate_payload_against_plan(
    raw_edits: &[RawEdit],
    plan: &EditPlan,
    root: &Path,
) -> Result<(), EditFailure> {
    let mut conflicts = Vec::new();
    if raw_edits.len() != plan.operations.len() {
        let number = raw_edits.len().min(plan.operations.len()) + 1;
        let planned = plan.operations.get(number - 1);
        let payload_edit = raw_edits.get(number - 1);
        let file = planned
            .map(|operation| operation.file.clone())
            .or_else(|| payload_edit.map(|edit| edit.file.clone()))
            .unwrap_or_default();
        let target = planned
            .map(|operation| PathBuf::from(&operation.path_key))
            .or_else(|| {
                payload_edit.map(|edit| {
                    let path = PathBuf::from(&edit.file);
                    if path.is_relative() {
                        root.join(path)
                    } else {
                        path
                    }
                })
            })
            .and_then(|path| fs::canonicalize(&path).ok());
        let (latest, _content, expected, affected) = match target.as_deref() {
            Some(path) => live_file_details(
                path,
                planned.map(|operation| operation.span),
                planned.map(|operation| operation.search.as_str()),
            ),
            None => (String::new(), None, None, None),
        };
        let mut record = edit_conflict(
            number,
            &file,
            "plan_mismatch",
            format!(
                "conflict: edit plan mismatch: payload has {} operation(s) but plan has {}; no files were modified",
                raw_edits.len(),
                plan.operations.len()
            ),
            &latest,
        );
        record.cause = Some("payload");
        record.plan = Some(true);
        if let Some(planned) = planned {
            record.expected_revision = Some(planned.expected_hash.clone());
        }
        record.expected_range = expected;
        record.affected_range = affected;
        conflicts.push(record);
    } else {
        for (index, (edit, planned)) in raw_edits.iter().zip(&plan.operations).enumerate() {
            let number = index + 1;
            let mut input_path = PathBuf::from(&edit.file);
            if input_path.is_relative() {
                input_path = root.join(&input_path);
            }
            let canonical = fs::canonicalize(&input_path)
                .map_err(|err| format!("error: edit #{number}: {}: {err}", edit.file))?;
            let path_key = canonical_path_key(&canonical);
            if path_key != planned.path_key
                || edit.search != planned.search
                || edit.replace != planned.replace
            {
                let (latest, _content, expected, affected) =
                    live_file_details(&canonical, Some(planned.span), Some(&planned.search));
                let mut record = edit_conflict(
                    number,
                    &planned.file,
                    "plan_mismatch",
                    format!(
                        "conflict: edit #{number} in {}: payload does not match the edit plan; no files were modified",
                        planned.file
                    ),
                    &latest,
                );
                record.cause = Some("payload");
                record.expected_revision = Some(planned.expected_hash.clone());
                record.expected_range = if path_key == planned.path_key {
                    expected
                } else {
                    None
                };
                record.affected_range = affected;
                record.plan = Some(true);
                conflicts.push(record);
            }
        }
    }
    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(conflict_failure(Vec::new(), conflicts))
    }
}

fn attach_plan_guards(file_groups: &mut [FileEdits], plan: &EditPlan) -> Result<(), EditFailure> {
    let by_number: HashMap<usize, &PlanOperation> = plan
        .operations
        .iter()
        .map(|operation| (operation.number, operation))
        .collect();
    let mut conflicts = Vec::new();
    for file in file_groups.iter_mut() {
        for op in file.ops.iter_mut() {
            let Some(planned) = by_number.get(&op.number).copied() else {
                let (latest, _content, _expected, affected) =
                    live_file_details(&file.path, None, None);
                let mut record = edit_conflict(
                    op.number,
                    &file.display,
                    "plan_mismatch",
                    format!(
                        "conflict: edit #{} in {}: plan has no matching operation; no files were modified",
                        op.number, file.display
                    ),
                    &latest,
                );
                record.cause = Some("operations");
                record.affected_range = affected;
                record.plan = Some(true);
                conflicts.push(record);
                continue;
            };
            if planned.path_key != file.path_key {
                let (latest, _content, _expected, affected) =
                    live_file_details(&file.path, None, None);
                let mut record = edit_conflict(
                    op.number,
                    &file.display,
                    "plan_mismatch",
                    format!(
                        "conflict: edit #{} in {}: plan path does not match target; no files were modified",
                        op.number, file.display
                    ),
                    &latest,
                );
                record.cause = Some("path");
                record.expected_revision = Some(planned.expected_hash.clone());
                record.expected_range = fs::read_to_string(&planned.path_key)
                    .ok()
                    .map(|text| range_report(&text, planned.span));
                record.affected_range = affected;
                record.plan = Some(true);
                conflicts.push(record);
                continue;
            }
            op.plan = Some(PlanGuard {
                expected_hash: planned.expected_hash.clone(),
                expected_span: planned.span,
            });
        }
    }
    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(conflict_failure(Vec::new(), conflicts))
    }
}

/// Byte offsets of every match, including overlapping ones.
fn occurrence_positions(text: &str, needle: &str) -> Vec<usize> {
    let haystack = text.as_bytes();
    let needle_bytes = needle.as_bytes();
    let mut positions = Vec::new();
    if needle_bytes.is_empty() || needle_bytes.len() > haystack.len() {
        return positions;
    }
    let mut offset = 0usize;
    while offset + needle_bytes.len() <= haystack.len() {
        match memchr::memmem::find(&haystack[offset..], needle_bytes) {
            Some(found) => {
                let position = offset + found;
                positions.push(position);
                offset = position + 1;
            }
            None => break,
        }
    }
    positions
}

fn build_whitespace_pattern(search: &str) -> Result<Regex, String> {
    let mut pattern = String::new();
    let mut chunk = String::new();
    let mut in_whitespace = false;
    for ch in search.chars() {
        if ch.is_whitespace() {
            if !chunk.is_empty() {
                pattern.push_str(&regex::escape(&chunk));
                chunk.clear();
            }
            if !in_whitespace {
                pattern.push_str(r"\s+");
                in_whitespace = true;
            }
        } else {
            chunk.push(ch);
            in_whitespace = false;
        }
    }
    if !chunk.is_empty() {
        pattern.push_str(&regex::escape(&chunk));
    }
    Regex::new(&pattern).map_err(|err| format!("failed to build whitespace pattern: {err}"))
}

fn line_numbers(text: &str, positions: &[usize]) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (index, &byte) in text.as_bytes().iter().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    let mut lines: Vec<usize> = positions
        .iter()
        .map(|&position| match starts.binary_search(&position) {
            Ok(index) => index + 1,
            Err(index) => index,
        })
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

fn line_number_at(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    1 + text.as_bytes()[..clamped]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
}

fn range_report(text: &str, span: ByteRange) -> RangeReport {
    let start = span.start.min(text.len());
    let end = span.end.min(text.len()).max(start);
    let start_line = line_number_at(text, start);
    let end_line = if end > start {
        line_number_at(text, end.saturating_sub(1))
    } else {
        start_line
    };
    RangeReport {
        start_byte: span.start,
        end_byte: span.end,
        start_line,
        end_line,
    }
}

fn preview(search: &str) -> String {
    let single_line = search.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let prefix: String = chars.by_ref().take(60).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

struct MatchFailure {
    kind: &'static str,
    message: String,
    current_span: Option<ByteRange>,
}

fn resolve_match(text: &str, op: &EditOp, display: &str) -> Result<ByteRange, MatchFailure> {
    let exact = occurrence_positions(text, &op.search);
    match exact.len() {
        1 => {
            let position = exact[0];
            return Ok(ByteRange {
                start: position,
                end: position + op.search.len(),
            });
        }
        count if count > 1 => {
            let lines = line_numbers(text, &exact)
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let end = exact
                .last()
                .copied()
                .unwrap_or_default()
                .saturating_add(op.search.len());
            return Err(MatchFailure {
                kind: "ambiguous_match",
                message: format!(
                    "conflict: edit #{} in {display}: search matched {count} times at line(s) {lines}: {}",
                    op.number,
                    preview(&op.search)
                ),
                current_span: Some(ByteRange {
                    start: exact[0],
                    end,
                }),
            });
        }
        _ => {}
    }

    // Whitespace-normalized fallback, attempted only after an exact miss.
    let pattern = build_whitespace_pattern(&op.search).map_err(|err| MatchFailure {
        kind: "not_found",
        message: format!("conflict: edit #{} in {display}: {err}", op.number),
        current_span: None,
    })?;
    let matches: Vec<(usize, usize)> = pattern
        .find_iter(text)
        .map(|found| (found.start(), found.end()))
        .collect();
    match matches.len() {
        1 => {
            let (start, end) = matches[0];
            Ok(ByteRange { start, end })
        }
        0 => Err(MatchFailure {
            kind: "not_found",
            message: format!(
                "conflict: edit #{} in {display}: search not found (0 matches): {}",
                op.number,
                preview(&op.search)
            ),
            current_span: None,
        }),
        count => {
            let positions: Vec<usize> = matches.iter().map(|(start, _)| *start).collect();
            let lines = line_numbers(text, &positions)
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start = matches[0].0;
            let end = matches.last().map(|(_, end)| *end).unwrap_or(start);
            Err(MatchFailure {
                kind: "ambiguous_match",
                message: format!(
                    "conflict: edit #{} in {display}: whitespace-normalized search matched {count} times at line(s) {lines}: {}",
                    op.number,
                    preview(&op.search)
                ),
                current_span: Some(ByteRange { start, end }),
            })
        }
    }
}

fn map_pos_to_original(position: usize, mutations: &[TextMutation]) -> usize {
    let mut pos = position;
    for mutation in mutations.iter().rev() {
        let replaced_end = mutation.start + mutation.replacement_len;
        if pos <= mutation.start {
            continue;
        }
        if pos >= replaced_end {
            let original_len = mutation.end.saturating_sub(mutation.start);
            pos = pos - mutation.replacement_len + original_len;
        } else {
            pos = mutation.start;
        }
    }
    pos
}

fn map_span_to_original(span: ByteRange, mutations: &[TextMutation]) -> ByteRange {
    let start = map_pos_to_original(span.start, mutations);
    let end = map_pos_to_original(span.end, mutations).max(start);
    ByteRange { start, end }
}

fn map_pos_forward(position: usize, mutation: &TextMutation) -> usize {
    if mutation.start == mutation.end {
        return if position < mutation.start {
            position
        } else {
            position + mutation.replacement_len
        };
    }
    if position <= mutation.start {
        position
    } else if position >= mutation.end {
        position - (mutation.end - mutation.start) + mutation.replacement_len
    } else {
        mutation.start + (position - mutation.start).min(mutation.replacement_len)
    }
}

fn map_span_forward(span: ByteRange, mutations: &[TextMutation]) -> Option<ByteRange> {
    let mut span = span;
    for mutation in mutations {
        let overlaps = if mutation.start == mutation.end {
            span.start < mutation.start && mutation.start < span.end
        } else {
            mutation.start < span.end && span.start < mutation.end
        };
        if overlaps {
            return None;
        }
        if mutation.start == mutation.end {
            let length = mutation.replacement_len;
            if mutation.start <= span.start {
                span.start += length;
            }
            if mutation.start < span.end {
                span.end += length;
            }
            if span.end < span.start {
                span.end = span.start;
            }
        } else {
            span.start = map_pos_forward(span.start, mutation);
            span.end = map_pos_forward(span.end, mutation);
            if span.end < span.start {
                span.end = span.start;
            }
        }
    }
    Some(span)
}

fn map_preexisting_diagnostics(
    diagnostics: Vec<SyntaxDiagnostic>,
    mutations: &[TextMutation],
) -> Vec<ByteRange> {
    diagnostics
        .into_iter()
        .filter_map(|diagnostic| {
            map_span_forward(
                ByteRange {
                    start: diagnostic.start_byte,
                    end: diagnostic.end_byte,
                },
                mutations,
            )
        })
        .collect()
}

fn enclosing_symbol_name(symbols: &[Symbol], span: ByteRange) -> Option<String> {
    symbols
        .iter()
        .filter(|symbol| !symbol.is_import())
        .filter(|symbol| symbol.start_byte <= span.start && span.end <= symbol.end_byte)
        .min_by_key(|symbol| symbol.end_byte.saturating_sub(symbol.start_byte))
        .and_then(|symbol| symbol.name.clone())
}

struct FileContext<'a> {
    original: &'a str,
    original_hash: &'a str,
    symbols: Option<&'a [Symbol]>,
    display: &'a str,
}

fn apply_operation(
    text: &mut String,
    context: &FileContext<'_>,
    op: &EditOp,
    mutations: &mut Vec<TextMutation>,
    conflicts: &mut ConflictLog,
) -> Option<ByteRange> {
    let FileContext {
        original,
        original_hash,
        symbols,
        display,
    } = *context;
    let match_result = resolve_match(text, op, display);
    let current_span = match &match_result {
        Ok(span) => Some(*span),
        Err(failure) => failure.current_span,
    };
    let mapped_span = current_span.map(|span| map_span_to_original(span, mutations.as_slice()));
    let affected = Some(
        mapped_span
            .map(|span| range_report(original, span))
            .unwrap_or_else(|| {
                range_report(
                    original,
                    ByteRange {
                        start: 0,
                        end: original.len(),
                    },
                )
            }),
    );

    if let Some(plan) = &op.plan {
        if !hash_matches(original_hash, &plan.expected_hash) {
            let mut record = edit_conflict(
                op.number,
                display,
                "stale_plan",
                format!(
                    "conflict: edit #{} in {display}: edit plan is stale (expected revision @{} but latest is @{}); no files were modified",
                    op.number,
                    hash::short_hash(&plan.expected_hash),
                    hash::short_hash(original_hash)
                ),
                original_hash,
            );
            record.cause = Some("revision");
            record.expected_revision = Some(plan.expected_hash.clone());
            record.affected_range = affected;
            record.plan = Some(true);
            conflicts.push(record);
            return None;
        }
    }

    if let Some(expected_hash) = &op.guards.expected_hash {
        if !hash_matches(original_hash, expected_hash) {
            let mut record = edit_conflict(
                op.number,
                display,
                "revision_mismatch",
                format!(
                    "conflict: edit #{} in {display}: expected revision {} but latest is {}; no files were modified",
                    op.number,
                    expected_hash,
                    original_hash
                ),
                original_hash,
            );
            record.expected_revision = Some(expected_hash.clone());
            record.affected_range = affected;
            conflicts.push(record);
            return None;
        }
    }

    let span = match match_result {
        Ok(span) => span,
        Err(failure) => {
            let mut record = edit_conflict(
                op.number,
                display,
                failure.kind,
                failure.message,
                original_hash,
            );
            record.affected_range = affected;
            if let Some(plan) = &op.plan {
                record.expected_revision = Some(plan.expected_hash.clone());
            }
            conflicts.push(record);
            return None;
        }
    };
    let original_span = map_span_to_original(span, mutations.as_slice());
    let expected_range = Some(range_report(original, original_span));
    let affected = Some(range_report(original, original_span));

    if let Some(plan) = &op.plan {
        if plan.expected_span != original_span {
            let mut record = edit_conflict(
                op.number,
                display,
                "stale_plan",
                format!(
                    "conflict: edit #{} in {display}: edit plan span is stale (expected byte {}..{} but latest match is {}..{}); no files were modified",
                    op.number,
                    plan.expected_span.start,
                    plan.expected_span.end,
                    original_span.start,
                    original_span.end
                ),
                original_hash,
            );
            record.cause = Some("span");
            record.expected_revision = Some(plan.expected_hash.clone());
            record.expected_range = Some(range_report(original, plan.expected_span));
            record.affected_range = affected;
            record.plan = Some(true);
            conflicts.push(record);
            return None;
        }
    }

    if let Some(expected_span) = op.guards.expected_span {
        if expected_span != original_span {
            let mut record = edit_conflict(
                op.number,
                display,
                "span_mismatch",
                format!(
                    "conflict: edit #{} in {display}: expected span {}..{} but resolved match is {}..{}; no files were modified",
                    op.number,
                    expected_span.start,
                    expected_span.end,
                    original_span.start,
                    original_span.end
                ),
                original_hash,
            );
            record.expected_revision = op.guards.expected_hash.clone();
            record.expected_range = Some(range_report(original, expected_span));
            record.affected_range = affected;
            conflicts.push(record);
            return None;
        }
    }

    if let Some(expected_symbol) = &op.guards.expected_symbol {
        let actual_symbol =
            symbols.and_then(|symbols| enclosing_symbol_name(symbols, original_span));
        if actual_symbol.as_deref() != Some(expected_symbol.as_str()) {
            let mut record = edit_conflict(
                op.number,
                display,
                "symbol_mismatch",
                format!(
                    "conflict: edit #{} in {display}: expected enclosing symbol '{}' but found {}; no files were modified",
                    op.number,
                    expected_symbol,
                    actual_symbol
                        .as_deref()
                        .map(|name| format!("'{name}'"))
                        .unwrap_or_else(|| "none".to_string())
                ),
                original_hash,
            );
            record.expected_revision = op.guards.expected_hash.clone();
            record.expected_range = expected_range;
            record.affected_range = affected;
            record.expected_symbol = Some(expected_symbol.clone());
            record.actual_symbol = actual_symbol;
            conflicts.push(record);
            return None;
        }
    }

    text.replace_range(span.start..span.end, &op.replace);
    mutations.push(TextMutation {
        start: span.start,
        end: span.end,
        replacement_len: op.replace.len(),
    });
    Some(original_span)
}

#[cfg(test)]
fn apply_single(text: &mut String, op: &EditOp, display: &str, conflicts: &mut ConflictLog) {
    let original = text.clone();
    let original_hash = hash::hash_bytes(original.as_bytes());
    let mut mutations = Vec::new();
    let context = FileContext {
        original: &original,
        original_hash: &original_hash,
        symbols: None,
        display,
    };
    let _ = apply_operation(text, &context, op, &mut mutations, conflicts);
}

fn apply_file(
    file: &FileEdits,
    conflicts: &mut ConflictLog,
    errors: &mut Vec<String>,
) -> Option<AppliedFile> {
    let original = match fs::read_to_string(&file.path) {
        Ok(text) => text,
        Err(err) => {
            errors.push(format!("error: {}: {err}", file.display));
            return None;
        }
    };
    let permissions = match fs::metadata(&file.path) {
        Ok(metadata) => metadata.permissions(),
        Err(err) => {
            errors.push(format!("error: {}: {err}", file.display));
            return None;
        }
    };
    let original_hash = hash::hash_bytes(original.as_bytes());
    let language = LanguageId::from_path(&file.path);
    let symbols = language.map(|language| extract_symbols(&original, language));
    let mut updated = original.clone();
    let mut mutations = Vec::new();
    let mut resolutions = Vec::new();
    let context = FileContext {
        original: &original,
        original_hash: &original_hash,
        symbols: symbols.as_deref(),
        display: &file.display,
    };
    for op in &file.ops {
        if let Some(span) = apply_operation(&mut updated, &context, op, &mut mutations, conflicts) {
            resolutions.push(ResolvedOperation {
                number: op.number,
                span,
            });
        }
    }
    let changed = updated != original;
    Some(AppliedFile {
        path: file.path.clone(),
        path_key: file.path_key.clone(),
        display: file.display.clone(),
        original,
        updated,
        original_hash,
        permissions,
        changed,
        mutations,
        resolutions,
    })
}

fn plan_from_applied(file_groups: &[FileEdits], applied_files: &[AppliedFile]) -> EditPlan {
    let mut operations = Vec::new();
    for group in file_groups {
        let Some(applied) = applied_files
            .iter()
            .find(|file| file.path_key == group.path_key)
        else {
            continue;
        };
        for op in &group.ops {
            let Some(resolved) = applied
                .resolutions
                .iter()
                .find(|resolved| resolved.number == op.number)
            else {
                continue;
            };
            operations.push(PlanOperation {
                number: op.number,
                file: group.display.clone(),
                path_key: group.path_key.clone(),
                search: op.search.clone(),
                replace: op.replace.clone(),
                expected_hash: applied.original_hash.clone(),
                span: resolved.span,
            });
        }
    }
    operations.sort_by_key(|operation| operation.number);
    EditPlan {
        version: PLAN_VERSION,
        operations,
    }
}

fn diagnostics_overlap(left: &ByteRange, right: &ByteRange) -> bool {
    if left.start == left.end || right.start == right.end {
        left.start <= right.end && right.start <= left.end
    } else {
        left.start < right.end && right.start < left.end
    }
}

fn introduced_syntax_errors(file: &AppliedFile) -> Vec<usize> {
    let Some(language) = LanguageId::from_path(&file.path) else {
        return Vec::new();
    };
    let before =
        map_preexisting_diagnostics(language.error_diagnostics(&file.original), &file.mutations);
    let mut introduced: Vec<usize> = language
        .error_diagnostics(&file.updated)
        .into_iter()
        .filter(|diagnostic| {
            let current = ByteRange {
                start: diagnostic.start_byte,
                end: diagnostic.end_byte,
            };
            !before
                .iter()
                .any(|moved| diagnostics_overlap(moved, &current))
        })
        .map(|diagnostic| diagnostic.start_line)
        .collect();
    introduced.sort_unstable();
    introduced.dedup();
    introduced
}

struct StagedWrite {
    temp: PathBuf,
    target: PathBuf,
}

fn stage_write(
    target: &Path,
    contents: &str,
    permissions: &fs::Permissions,
) -> Result<StagedWrite, String> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid target path: {}", target.display()))?;

    let mut last_error = None;
    for _ in 0..100 {
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(
            ".{file_name}.ripseek-{}-{nonce}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(mut file) => {
                let write_result = (|| -> io::Result<()> {
                    file.write_all(contents.as_bytes())?;
                    file.flush()?;
                    file.sync_all()?;
                    fs::set_permissions(&temp_path, permissions.clone())?;
                    Ok(())
                })();
                if let Err(err) = write_result {
                    let _ = fs::remove_file(&temp_path);
                    return Err(format!(
                        "failed to write temporary file for {}: {err}",
                        target.display()
                    ));
                }
                return Ok(StagedWrite {
                    temp: temp_path,
                    target: target.to_path_buf(),
                });
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
            }
            Err(err) => {
                return Err(format!(
                    "failed to create temporary file for {}: {err}",
                    target.display()
                ));
            }
        }
    }
    Err(format!(
        "failed to create a unique temporary file for {}: {}",
        target.display(),
        last_error.map(|err| err.to_string()).unwrap_or_default()
    ))
}

fn commit_writes(root: &Path, files: &[&AppliedFile], batch_id: &str) -> Result<(), String> {
    commit_writes_with(root, files, batch_id, |_, _| Ok(()))
}

fn commit_writes_with<F>(
    root: &Path,
    files: &[&AppliedFile],
    batch_id: &str,
    mut before_rename: F,
) -> Result<(), String>
where
    F: FnMut(usize, &Path) -> Result<(), String>,
{
    let before_hashes: Vec<String> = files
        .iter()
        .map(|file| hash::hash_bytes(file.original.as_bytes()))
        .collect();
    let mut outcomes = vec![undo::OUTCOME_PENDING.to_string(); files.len()];
    let mut details: Vec<Option<String>> = vec![None; files.len()];

    let mut preflight_conflict = false;
    for (index, file) in files.iter().enumerate() {
        let live = live_file_hash(&file.path);
        if live.as_deref() != Some(before_hashes[index].as_str()) {
            outcomes[index] = undo::OUTCOME_CONFLICT.to_string();
            let found = match live.as_deref() {
                Some(hash) => format!("@{}", hash::short_hash(hash)),
                None => "missing".to_string(),
            };
            details[index] = Some(format!(
                "expected @{} but found {found}",
                hash::short_hash(&before_hashes[index])
            ));
            preflight_conflict = true;
        }
    }
    if preflight_conflict {
        let _ = undo::record_checkpoint_state(root, batch_id, undo::STATUS_PARTIAL, &outcomes);
        let cleanup = undo::remove_checkpoint(root, batch_id)
            .err()
            .map(|err| format!("\nwarning: {err}"))
            .unwrap_or_default();
        return Err(format!(
            "edit aborted before replacement at checkpoint {batch_id}: live content changed\n{}\nno files were modified{cleanup}",
            format_commit_outcomes(files, &outcomes, &details)
        ));
    }

    let mut staged = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        match stage_write(&file.path, &file.updated, &file.permissions) {
            Ok(write) => staged.push(write),
            Err(err) => {
                for pending in &staged {
                    let _ = fs::remove_file(&pending.temp);
                }
                outcomes[index] = undo::OUTCOME_FAILED.to_string();
                details[index] = Some(err.clone());
                let _ =
                    undo::record_checkpoint_state(root, batch_id, undo::STATUS_PARTIAL, &outcomes);
                let cleanup = undo::remove_checkpoint(root, batch_id)
                    .err()
                    .map(|err| format!("\nwarning: {err}"))
                    .unwrap_or_default();
                return Err(format!(
                    "edit failed before replacement at checkpoint {batch_id}: {err}\n{}\nno files were modified{cleanup}",
                    format_commit_outcomes(files, &outcomes, &details)
                ));
            }
        }
    }

    for (index, write) in staged.iter().enumerate() {
        let live = live_file_hash(&write.target);
        if live.as_deref() != Some(before_hashes[index].as_str()) {
            for remaining in &staged[index..] {
                let _ = fs::remove_file(&remaining.temp);
            }
            let found = match live.as_deref() {
                Some(hash) => format!("@{}", hash::short_hash(hash)),
                None => "missing".to_string(),
            };
            outcomes[index] = undo::OUTCOME_CONFLICT.to_string();
            details[index] = Some(format!(
                "expected @{} but found {found}",
                hash::short_hash(&before_hashes[index])
            ));
            return Err(fail_commit(
                root,
                batch_id,
                files,
                outcomes,
                details,
                format!(
                    "live content changed before replacing {}",
                    write.target.display()
                ),
            ));
        }
        if let Err(reason) = before_rename(index, &write.target) {
            for remaining in &staged[index..] {
                let _ = fs::remove_file(&remaining.temp);
            }
            outcomes[index] = undo::OUTCOME_FAILED.to_string();
            details[index] = Some(reason.clone());
            return Err(fail_commit(
                root,
                batch_id,
                files,
                outcomes,
                details,
                format!("failed to replace {}: {reason}", write.target.display()),
            ));
        }
        if let Err(err) = fs::rename(&write.temp, &write.target) {
            for remaining in &staged[index..] {
                let _ = fs::remove_file(&remaining.temp);
            }
            outcomes[index] = undo::OUTCOME_FAILED.to_string();
            details[index] = Some(err.to_string());
            return Err(fail_commit(
                root,
                batch_id,
                files,
                outcomes,
                details,
                format!("failed to replace {}: {err}", write.target.display()),
            ));
        }
        outcomes[index] = undo::OUTCOME_REPLACED.to_string();
        if let Err(err) =
            undo::record_checkpoint_state(root, batch_id, undo::STATUS_PARTIAL, &outcomes)
        {
            for remaining in &staged[index + 1..] {
                let _ = fs::remove_file(&remaining.temp);
            }
            details[index] = Some(format!("checkpoint journal update failed: {err}"));
            return Err(fail_commit(
                root,
                batch_id,
                files,
                outcomes,
                details,
                format!("checkpoint journal update failed: {err}"),
            ));
        }
    }

    if let Err(err) =
        undo::record_checkpoint_state(root, batch_id, undo::STATUS_COMMITTED, &outcomes)
    {
        return Err(fail_commit(
            root,
            batch_id,
            files,
            outcomes,
            details,
            format!("failed to commit checkpoint journal: {err}"),
        ));
    }
    Ok(())
}

fn live_file_hash(path: &Path) -> Option<String> {
    fs::read(path).ok().map(|bytes| hash::hash_bytes(&bytes))
}

fn format_commit_outcomes(
    files: &[&AppliedFile],
    outcomes: &[String],
    details: &[Option<String>],
) -> String {
    let mut output = String::from("file outcomes:");
    for (index, file) in files.iter().enumerate() {
        let outcome = outcomes.get(index).map(String::as_str).unwrap_or("unknown");
        match details.get(index).and_then(|detail| detail.as_deref()) {
            Some(detail) => output.push_str(&format!("\n  {}: {outcome} ({detail})", file.display)),
            None => output.push_str(&format!("\n  {}: {outcome}", file.display)),
        }
    }
    output
}

fn fail_commit(
    root: &Path,
    batch_id: &str,
    files: &[&AppliedFile],
    outcomes: Vec<String>,
    details: Vec<Option<String>>,
    reason: String,
) -> String {
    let _ = undo::record_checkpoint_state(root, batch_id, undo::STATUS_PARTIAL, &outcomes);
    let mut warnings = Vec::new();
    match undo::restore_checkpoint_collecting(root, batch_id, false, false, &mut warnings) {
        Ok(_) => {
            let mut final_outcomes = vec![undo::OUTCOME_UNCHANGED.to_string(); files.len()];
            let mut final_details: Vec<Option<String>> = vec![None; files.len()];
            for index in 0..outcomes.len() {
                if outcomes[index] == undo::OUTCOME_REPLACED {
                    final_outcomes[index] = undo::OUTCOME_RESTORED.to_string();
                } else if outcomes[index] == undo::OUTCOME_FAILED {
                    final_outcomes[index] = undo::OUTCOME_FAILED.to_string();
                    final_details[index] = details[index]
                        .clone()
                        .or_else(|| Some("original kept".to_string()));
                } else if outcomes[index] == undo::OUTCOME_CONFLICT {
                    final_outcomes[index] = undo::OUTCOME_CONFLICT.to_string();
                    final_details[index] = details[index].clone();
                }
            }
            let mut message = format!(
                "edit commit failed at checkpoint {batch_id}: {reason}\n{}\nrollback complete; no changes kept; checkpoint removed",
                format_commit_outcomes(files, &final_outcomes, &final_details)
            );
            for warning in warnings {
                message.push_str(&format!("\n{warning}"));
            }
            message
        }
        Err(err) => {
            let mut message = format!(
                "edit commit failed at checkpoint {batch_id}: {reason}\nrollback incomplete; checkpoint {batch_id} kept for recovery:\n{err}"
            );
            for warning in warnings {
                message.push_str(&format!("\n{warning}"));
            }
            message
        }
    }
}

fn render_diff<W: Write>(
    original: &str,
    updated: &str,
    display: &str,
    out: &mut W,
) -> Result<(), String> {
    let old_lines: Vec<&str> = original.lines().collect();
    let new_lines: Vec<&str> = updated.lines().collect();
    if old_lines == new_lines {
        return Ok(());
    }

    let mut prefix = 0usize;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];
    let old_len = old_mid.len();
    let new_len = new_mid.len();

    enum DiffOp<'a> {
        Context(&'a str),
        Remove(&'a str),
        Add(&'a str),
    }
    let mut ops = Vec::with_capacity(old_len + new_len);
    if old_len.saturating_mul(new_len) > MAX_LCS_CELLS {
        // Large middle sections use a simple linear `-/+` diff instead of an
        // unbounded O(old_len * new_len) LCS matrix.
        for &line in old_mid {
            ops.push(DiffOp::Remove(line));
        }
        for &line in new_mid {
            ops.push(DiffOp::Add(line));
        }
    } else {
        let mut lcs = vec![vec![0usize; new_len + 1]; old_len + 1];
        for i in (0..old_len).rev() {
            for j in (0..new_len).rev() {
                lcs[i][j] = if old_mid[i] == new_mid[j] {
                    lcs[i + 1][j + 1] + 1
                } else {
                    lcs[i + 1][j].max(lcs[i][j + 1])
                };
            }
        }

        let (mut i, mut j) = (0usize, 0usize);
        while i < old_len && j < new_len {
            if old_mid[i] == new_mid[j] {
                ops.push(DiffOp::Context(old_mid[i]));
                i += 1;
                j += 1;
            } else if lcs[i + 1][j] >= lcs[i][j + 1] {
                ops.push(DiffOp::Remove(old_mid[i]));
                i += 1;
            } else {
                ops.push(DiffOp::Add(new_mid[j]));
                j += 1;
            }
        }
        while i < old_len {
            ops.push(DiffOp::Remove(old_mid[i]));
            i += 1;
        }
        while j < new_len {
            ops.push(DiffOp::Add(new_mid[j]));
            j += 1;
        }
    }

    let old_start = if old_len == 0 { prefix } else { prefix + 1 };
    let new_start = if new_len == 0 { prefix } else { prefix + 1 };
    let write_error = |err: io::Error| format!("failed to write output: {err}");
    writeln!(out, "--- {display}").map_err(write_error)?;
    writeln!(out, "+++ {display}").map_err(write_error)?;
    writeln!(
        out,
        "@@ -{},{} +{},{} @@",
        old_start, old_len, new_start, new_len
    )
    .map_err(write_error)?;
    for op in ops {
        match op {
            DiffOp::Context(line) => writeln!(out, " {line}").map_err(write_error)?,
            DiffOp::Remove(line) => writeln!(out, "-{line}").map_err(write_error)?,
            DiffOp::Add(line) => writeln!(out, "+{line}").map_err(write_error)?,
        }
    }
    Ok(())
}

/// Captured result of one edit batch.
pub struct EditOutcome {
    pub diff: String,
    pub warnings: Vec<String>,
    pub facts: Vec<memory::Fact>,
    pub batch_id: Option<String>,
    pub error: Option<String>,
    /// Reusable dry-run plan token (`rsp1.<payload>.<checksum>`).
    pub plan: Option<String>,
}

/// Entry point for `ripseek edit`.
pub fn run(args: EditArgs) -> Result<(), String> {
    let payload = read_payload(&args)?;
    let root = std::env::current_dir()
        .map_err(|err| format!("failed to determine current directory: {err}"))?;
    let mut diagnostics = args.timings.then(|| ReuseDiagnostics::new("edit"));
    let options = EditOptions {
        dry_run: args.dry_run,
        plan: args.plan.clone(),
        confine_to_root: false,
    };
    let outcome = apply_edits_detailed(
        &root,
        payload.as_deref(),
        args.no_hooks,
        args.rollback_on_hook_fail,
        None,
        diagnostics.as_mut(),
        &options,
    )
    .map_err(|failure| failure.message)?;

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(outcome.diff.as_bytes())
        .and_then(|_| out.flush())
        .map_err(|err| format!("failed to write output: {err}"))?;
    for warning in &outcome.warnings {
        eprint!("{warning}");
        if !warning.ends_with('\n') {
            eprintln!();
        }
    }
    for fact in &outcome.facts {
        eprintln!("fact [{}] {}", fact.glob, fact.fact);
    }
    if let Some(plan) = &outcome.plan {
        eprintln!("plan: {plan}");
    }
    if let Some(diagnostics) = diagnostics.as_mut() {
        diagnostics.finish();
        eprintln!("{}", diagnostics.to_json_line());
    }
    match outcome.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Apply a JSON edit payload under an explicit root, capturing all output.
pub fn apply_edits(
    root: &Path,
    payload: &str,
    no_hooks: bool,
    rollback_on_hook_fail: bool,
) -> Result<EditOutcome, String> {
    apply_edits_with_provider(root, payload, no_hooks, rollback_on_hook_fail, None)
}

/// Apply edits, optionally reusing a validated `.ripseek/index.bin` to warn
/// about public API changes with callers.
pub(crate) fn apply_edits_with_provider(
    root: &Path,
    payload: &str,
    no_hooks: bool,
    rollback_on_hook_fail: bool,
    provider: Option<&dyn WarmIndexProvider>,
) -> Result<EditOutcome, String> {
    apply_edits_detailed(
        root,
        Some(payload),
        no_hooks,
        rollback_on_hook_fail,
        provider,
        None,
        &EditOptions::default(),
    )
    .map_err(|failure| failure.message)
}

/// Apply edits or a reusable plan, returning typed conflict metadata for MCP.
pub(crate) fn apply_edits_with_options(
    root: &Path,
    payload: Option<&str>,
    no_hooks: bool,
    rollback_on_hook_fail: bool,
    provider: Option<&dyn WarmIndexProvider>,
    options: &EditOptions,
) -> Result<EditOutcome, EditFailure> {
    apply_edits_detailed(
        root,
        payload,
        no_hooks,
        rollback_on_hook_fail,
        provider,
        None,
        options,
    )
}

fn apply_edits_detailed(
    root: &Path,
    payload: Option<&str>,
    no_hooks: bool,
    rollback_on_hook_fail: bool,
    provider: Option<&dyn WarmIndexProvider>,
    diagnostics: Option<&mut ReuseDiagnostics>,
    options: &EditOptions,
) -> Result<EditOutcome, EditFailure> {
    let plan = match options.plan.as_deref() {
        Some(token) => Some(decode_plan(token)?),
        None => None,
    };
    let raw_edits = match payload {
        Some(payload) => {
            let parsed = parse_edits(payload)?;
            if let Some(plan) = &plan {
                validate_payload_against_plan(&parsed, plan, root)?;
            }
            parsed
        }
        None => {
            let Some(plan) = &plan else {
                return Err(EditFailure::from(
                    "provide edit JSON payload or --plan <TOKEN>".to_string(),
                ));
            };
            plan_to_raw_edits(plan)
        }
    };
    if raw_edits.is_empty() {
        let plan_token = if options.dry_run {
            let empty = plan.clone().unwrap_or(EditPlan {
                version: PLAN_VERSION,
                operations: Vec::new(),
            });
            Some(encode_plan(&empty)?)
        } else {
            None
        };
        return Ok(EditOutcome {
            diff: String::new(),
            warnings: Vec::new(),
            facts: Vec::new(),
            batch_id: None,
            error: None,
            plan: plan_token,
        });
    }
    let mut file_groups = group_edits(raw_edits, root)?;
    if options.confine_to_root {
        let canonical_root = fs::canonicalize(root)
            .map_err(|err| EditFailure::from(format!("failed to resolve workspace root: {err}")))?;
        if let Some(file) = file_groups
            .iter()
            .find(|file| !file.path.starts_with(&canonical_root))
        {
            let number = file.ops.first().map(|op| op.number).unwrap_or(1);
            return Err(EditFailure::from(format!(
                "error: edit #{number}: {}: path escapes the workspace root",
                file.display
            )));
        }
    }
    if let Some(plan) = &plan {
        attach_plan_guards(&mut file_groups, plan)?;
    }
    let mut warnings = Vec::new();
    for file in &file_groups {
        if let Err(error) = crate::lang::require(&file.path) {
            // Existing text/config edits are valid without optional syntax checks.
            if matches!(
                file.path.extension().and_then(|e| e.to_str()),
                Some("md" | "toml" | "json" | "astro")
            ) {
                warnings.push(format!("Syntax checks skipped: {error}"));
            } else {
                return Err(EditFailure::from(error));
            }
        }
    }
    let mut conflicts = ConflictLog::default();
    let mut errors = Vec::new();
    let mut applied_files = Vec::with_capacity(file_groups.len());
    for file in &file_groups {
        if let Some(applied) = apply_file(file, &mut conflicts, &mut errors) {
            applied_files.push(applied);
        }
    }

    if !errors.is_empty() || !conflicts.is_empty() {
        let mut problems = errors;
        problems.extend(conflicts.lines.iter().cloned());
        let message = format!(
            "edit aborted ({} problem(s)); no files were modified:\n{}",
            problems.len(),
            problems.join("\n")
        );
        return Err(EditFailure {
            message,
            structured: structured_conflict_value(&conflicts.records),
        });
    }

    // Validate the index before any writes so its freshness checks still see
    // the original files on disk. Only edited files contribute to diagnostics.
    let changed_paths: Vec<PathBuf> = applied_files
        .iter()
        .filter(|file| file.changed)
        .map(|file| file.path.clone())
        .collect();
    let (fresh_index, open_diag) = if changed_paths.is_empty() {
        (None, OpenDiagnostics::default())
    } else {
        FreshIndex::open_for_paths_detailed(root, &changed_paths, provider)
    };
    if let Some(diag) = diagnostics {
        diag.apply_open(&open_diag);
        if fresh_index.is_some() {
            diag.counters.indexed_files += changed_paths.len();
        } else if !changed_paths.is_empty() {
            diag.counters.fallbacks += 1;
        }
    }

    for file in applied_files.iter().filter(|file| file.changed) {
        let introduced = introduced_syntax_errors(file);
        if !introduced.is_empty() {
            let lines = introduced
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            warnings.push(format!(
                "warning: {}: edit introduced syntax error(s) at line(s) {lines}",
                file.display
            ));
        }
    }
    if let Some(index) = fresh_index.as_ref() {
        append_public_api_warnings(index, &applied_files, &mut warnings);
    }

    if options.dry_run {
        let generated_plan = plan_from_applied(&file_groups, &applied_files);
        let plan_token = encode_plan(&generated_plan)?;
        let mut diff = Vec::new();
        for file in applied_files.iter().filter(|file| file.changed) {
            render_diff(&file.original, &file.updated, &file.display, &mut diff)?;
        }
        let diff = String::from_utf8(diff)
            .map_err(|err| format!("edit produced invalid UTF-8 output: {err}"))?;
        let changed: Vec<&AppliedFile> = applied_files.iter().filter(|file| file.changed).collect();
        let file_keys: Vec<String> = changed
            .iter()
            .map(|file| memory::relative_key(root, &file.path))
            .collect();
        let facts = match memory::load_facts(root) {
            Ok(facts) => memory::matching_facts(&facts, &file_keys),
            Err(err) => {
                warnings.push(format!("warning: {err}"));
                Vec::new()
            }
        };
        return Ok(EditOutcome {
            diff,
            warnings,
            facts,
            batch_id: None,
            error: None,
            plan: Some(plan_token),
        });
    }

    let changed: Vec<&AppliedFile> = applied_files.iter().filter(|file| file.changed).collect();
    if changed.is_empty() {
        return Ok(EditOutcome {
            diff: String::new(),
            warnings,
            facts: Vec::new(),
            batch_id: None,
            error: None,
            plan: None,
        });
    }
    let file_keys: Vec<String> = changed
        .iter()
        .map(|file| memory::relative_key(root, &file.path))
        .collect();

    let hook_config = if no_hooks {
        None
    } else {
        hooks::load_config(root).map_err(EditFailure::from)?
    };
    if let Some(config) = &hook_config {
        if !config.pre.is_empty() {
            let results = hooks::run_hooks(
                root,
                "pre",
                &config.pre,
                &file_keys,
                None,
                config.max_output_chars,
            );
            push_hook_diagnostics(&mut warnings, &results);
            if hooks::has_strict_failure(&results) {
                return Ok(EditOutcome {
                    diff: String::new(),
                    warnings,
                    facts: Vec::new(),
                    batch_id: None,
                    error: Some(
                        "edit aborted: strict pre-edit hook failure(s); no files were modified"
                            .to_string(),
                    ),
                    plan: None,
                });
            }
        }
    }

    let snapshot_entries: Vec<undo::SnapshotEntry<'_>> = changed
        .iter()
        .map(|file| undo::SnapshotEntry {
            path: &file.path,
            contents: file.original.as_bytes(),
            updated: file.updated.as_bytes(),
            permissions: &file.permissions,
        })
        .collect();
    let batch_id = undo::create_checkpoint(root, &snapshot_entries).map_err(EditFailure::from)?;

    commit_writes(root, &changed, &batch_id).map_err(EditFailure::from)?;

    let mut strict_post_failure = false;
    let mut rolled_back = false;
    if let Some(config) = &hook_config {
        if !config.post.is_empty() {
            let results = hooks::run_hooks(
                root,
                "post",
                &config.post,
                &file_keys,
                Some(&batch_id),
                config.max_output_chars,
            );
            push_hook_diagnostics(&mut warnings, &results);
            strict_post_failure = hooks::has_strict_failure(&results);
            if strict_post_failure && (rollback_on_hook_fail || config.rollback_on_fail) {
                match undo::restore_checkpoint_collecting(
                    root,
                    &batch_id,
                    false,
                    false,
                    &mut warnings,
                ) {
                    Ok(manifest) => {
                        rolled_back = true;
                        warnings.push(format!(
                            "rollback: restored {} file(s) from checkpoint {}",
                            manifest.files.len(),
                            manifest.id
                        ));
                    }
                    Err(err) => {
                        return Err(EditFailure::from(format!(
                            "strict hook failed and rollback of checkpoint {batch_id} failed: {err}"
                        )));
                    }
                }
            }
        }
    }

    if rolled_back {
        return Ok(EditOutcome {
            diff: String::new(),
            warnings,
            facts: Vec::new(),
            batch_id: None,
            error: Some("edit rolled back after strict hook failure".to_string()),
            plan: None,
        });
    }

    let mut diff = Vec::new();
    for file in &changed {
        render_diff(&file.original, &file.updated, &file.display, &mut diff)?;
    }
    let diff = String::from_utf8(diff)
        .map_err(|err| format!("edit produced invalid UTF-8 output: {err}"))?;

    let facts = match memory::load_facts(root) {
        Ok(facts) => memory::matching_facts(&facts, &file_keys),
        Err(err) => {
            warnings.push(format!("warning: {err}"));
            Vec::new()
        }
    };

    let error = strict_post_failure.then(|| {
        format!(
            "edit applied but strict post-edit hook(s) failed; changes kept in checkpoint {batch_id}"
        )
    });
    Ok(EditOutcome {
        diff,
        warnings,
        facts,
        batch_id: Some(batch_id),
        error,
        plan: None,
    })
}

fn push_hook_diagnostics(warnings: &mut Vec<String>, results: &[hooks::HookResult]) {
    let rendered = hooks::render_diagnostics(results);
    if !rendered.is_empty() {
        warnings.push(rendered);
    }
}

/// Warn (non-blocking) when an edit touches a public symbol that has callers
/// in the fresh index's call graph.
fn append_public_api_warnings(
    index: &FreshIndex,
    applied_files: &[AppliedFile],
    warnings: &mut Vec<String>,
) {
    let archived = index.archived();
    for file in applied_files.iter().filter(|file| file.changed) {
        let Ok(canonical) = fs::canonicalize(&file.path) else {
            continue;
        };
        let Some(rel) = index.rel_path_for_canonical(&canonical) else {
            continue;
        };
        let Some(file_id) = index.file_id(&rel) else {
            continue;
        };
        let file_hash = hash::hash_bytes(file.original.as_bytes());
        let archived_file = archived.files.as_slice().get(file_id as usize);
        if !archived_file.is_some_and(|entry| entry.hash.as_str() == file_hash.as_str()) {
            continue;
        }

        let old_lines: Vec<&str> = file.original.lines().collect();
        let new_lines: Vec<&str> = file.updated.lines().collect();
        let mut prefix = 0usize;
        while prefix < old_lines.len()
            && prefix < new_lines.len()
            && old_lines[prefix] == new_lines[prefix]
        {
            prefix += 1;
        }
        let mut suffix = 0usize;
        while suffix < old_lines.len() - prefix
            && suffix < new_lines.len() - prefix
            && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
        {
            suffix += 1;
        }
        let old_mid_len = old_lines.len() - prefix - suffix;
        let insertion_only = old_mid_len == 0;
        let change_range = (!insertion_only).then_some((prefix + 1, prefix + old_mid_len));

        for (symbol_id, symbol) in archived.symbols.as_slice().iter().enumerate() {
            if symbol.file_id.to_native() != file_id {
                continue;
            }
            let start = symbol.start_line.to_native() as usize;
            let end = symbol.end_line.to_native() as usize;
            let intersects = if insertion_only {
                start <= prefix && prefix < end
            } else {
                change_range.is_some_and(|(change_start, change_end)| {
                    start <= change_end && change_start <= end
                })
            };
            if !intersects {
                continue;
            }
            let Some(meta) = graph::symbol_meta(archived, symbol_id as u32) else {
                continue;
            };
            if !graph::is_public_symbol(&meta) {
                continue;
            }
            let callers = caller_count(archived, symbol_id);
            if callers == 0 {
                continue;
            }
            warnings.push(format!(
                "warning: {}: edit modifies public API symbol '{}' with {callers} caller(s)",
                file.display, meta.name
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(number: usize, search: &str, replace: &str) -> EditOp {
        EditOp {
            number,
            search: search.to_string(),
            replace: replace.to_string(),
            guards: EditGuards::default(),
            plan: None,
        }
    }

    #[test]
    fn parses_valid_and_rejects_invalid_payloads() {
        let edits = parse_edits(
            r#"[{"file":"a.rs","search":"old","replace":"new"},{"file":"b.rs","search":"x","replace":""}]"#,
        )
        .unwrap();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[1].replace, "");

        assert!(parse_edits("{}").is_err());
        assert!(parse_edits(r#"[{"file":"a.rs","search":"x"}]"#).is_err());
        assert!(parse_edits(r#"[{"file":"a.rs","search":"","replace":"y"}]"#).is_err());
        assert!(parse_edits(r#"[{"file":1,"search":"x","replace":"y"}]"#).is_err());
    }

    #[test]
    fn detects_overlapping_occurrences() {
        assert_eq!(occurrence_positions("aaa", "aa"), vec![0, 1]);
        assert_eq!(occurrence_positions("ababa", "aba"), vec![0, 2]);
        assert_eq!(occurrence_positions("hello", "hello"), vec![0]);
    }

    #[test]
    fn applies_unique_exact_edit() {
        let mut text = "fn main() {\n    old();\n}\n".to_string();
        let mut conflicts = ConflictLog::default();
        apply_single(
            &mut text,
            &op(1, "old()", "new()"),
            "src/main.rs",
            &mut conflicts,
        );
        assert!(conflicts.is_empty());
        assert_eq!(text, "fn main() {\n    new();\n}\n");
    }

    #[test]
    fn reports_zero_and_multiple_match_conflicts_with_lines() {
        let mut text = "let a = 1;\nlet b = 1;\n".to_string();
        let mut conflicts = ConflictLog::default();
        apply_single(&mut text, &op(1, "1", "2"), "a.rs", &mut conflicts);
        assert_eq!(text, "let a = 1;\nlet b = 1;\n");
        assert_eq!(conflicts.lines.len(), 1);
        assert!(
            conflicts.lines[0].contains("2 times"),
            "{}",
            conflicts.lines[0]
        );
        assert!(
            conflicts.lines[0].contains("line(s) 1, 2"),
            "{}",
            conflicts.lines[0]
        );

        let mut missing = "nothing here\n".to_string();
        let mut missing_conflicts = ConflictLog::default();
        apply_single(
            &mut missing,
            &op(2, "absent", "x"),
            "b.rs",
            &mut missing_conflicts,
        );
        assert!(missing_conflicts.lines[0].contains("0 matches"));
        assert!(missing_conflicts.lines[0].contains("not found"));
    }

    #[test]
    fn falls_back_to_whitespace_normalized_matching() {
        let mut text = "fn   main() {\n    run();\n}\n".to_string();
        let mut conflicts = ConflictLog::default();
        apply_single(
            &mut text,
            &op(1, "fn main() {\n  run();\n}", "fn main() { }"),
            "a.rs",
            &mut conflicts,
        );
        assert!(conflicts.is_empty(), "{:?}", conflicts.lines);
        assert_eq!(text, "fn main() { }\n");
    }

    #[test]
    fn renders_compact_unified_diff() {
        let mut output = Vec::new();
        render_diff(
            "fn main() {\n    old();\n}\n",
            "fn main() {\n    new();\n}\n",
            "src/main.rs",
            &mut output,
        )
        .unwrap();
        let diff = String::from_utf8(output).unwrap();
        assert!(diff.contains("--- src/main.rs"));
        assert!(diff.contains("+++ src/main.rs"));
        assert!(diff.contains("@@ -2,1 +2,1 @@"), "{diff}");
        assert!(diff.contains("-    old();"));
        assert!(diff.contains("+    new();"));
        assert!(!diff.contains(" fn main()"), "{diff}");
    }

    #[test]
    fn large_diff_uses_linear_fallback_instead_of_lcs_matrix() {
        let original: String = (0..600).map(|i| format!("old line {i}\n")).collect();
        let updated: String = (0..600).map(|i| format!("new line {i}\n")).collect();
        let mut output = Vec::new();
        render_diff(&original, &updated, "big.txt", &mut output).unwrap();
        let diff = String::from_utf8(output).unwrap();

        assert!(diff.contains("@@ -1,600 +1,600 @@"), "{diff}");
        assert!(diff.contains("-old line 0\n"), "{diff}");
        assert!(diff.contains("-old line 599\n"), "{diff}");
        assert!(diff.contains("+new line 0\n"), "{diff}");
        assert!(diff.contains("+new line 599\n"), "{diff}");
        assert_eq!(
            diff.lines().filter(|line| line.starts_with('-')).count(),
            601,
            "header plus 600 removals"
        );
        assert_eq!(
            diff.lines().filter(|line| line.starts_with('+')).count(),
            601,
            "header plus 600 additions"
        );
        let first_remove = diff.find("\n-old line 0\n").unwrap();
        let first_add = diff.find("\n+new line 0\n").unwrap();
        assert!(
            first_remove < first_add,
            "fallback should emit removals before additions"
        );
    }

    #[test]
    fn detects_introduced_syntax_errors_only() {
        let file = AppliedFile {
            path: PathBuf::from("a.rs"),
            path_key: "a.rs".to_string(),
            display: "a.rs".to_string(),
            original: "fn main() {\n}\n".to_string(),
            updated: "fn main() {\n    let x = ;\n}\n".to_string(),
            original_hash: hash::hash_bytes(b"fn main() {\n}\n"),
            permissions: fs::metadata("Cargo.toml").unwrap().permissions(),
            changed: true,
            mutations: Vec::new(),
            resolutions: Vec::new(),
        };
        let lines = introduced_syntax_errors(&file);
        assert!(!lines.is_empty());
        assert!(lines.contains(&2), "{lines:?}");
    }

    fn commit_temp_root() -> PathBuf {
        use std::sync::atomic::AtomicUsize as TestCounter;
        static COUNTER: TestCounter = TestCounter::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "ripseek-edit-commit-unit-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn applied_file(path: &Path, display: &str, original: &str, updated: &str) -> AppliedFile {
        AppliedFile {
            path: path.to_path_buf(),
            path_key: canonical_path_key(path),
            display: display.to_string(),
            original: original.to_string(),
            updated: updated.to_string(),
            original_hash: hash::hash_bytes(original.as_bytes()),
            permissions: fs::metadata(path).unwrap().permissions(),
            changed: true,
            mutations: Vec::new(),
            resolutions: Vec::new(),
        }
    }

    fn checkpoint_for(root: &Path, files: &[&AppliedFile]) -> String {
        let entries: Vec<undo::SnapshotEntry<'_>> = files
            .iter()
            .map(|file| undo::SnapshotEntry {
                path: &file.path,
                contents: file.original.as_bytes(),
                updated: file.updated.as_bytes(),
                permissions: &file.permissions,
            })
            .collect();
        undo::create_checkpoint(root, &entries).unwrap()
    }

    #[test]
    fn commit_failure_on_second_rename_rolls_back_first_and_reports_outcomes() {
        let root = commit_temp_root();
        let first_path = root.join("a.txt");
        let second_path = root.join("b.txt");
        fs::write(&first_path, "a-old\n").unwrap();
        fs::write(&second_path, "b-old\n").unwrap();
        let first = applied_file(&first_path, "a.txt", "a-old\n", "a-new\n");
        let second = applied_file(&second_path, "b.txt", "b-old\n", "b-new\n");
        let files: Vec<&AppliedFile> = vec![&first, &second];
        let batch_id = checkpoint_for(&root, &files);

        let err = commit_writes_with(&root, &files, &batch_id, |index, _| {
            if index == 1 {
                Err("injected failure on second rename".to_string())
            } else {
                Ok(())
            }
        })
        .unwrap_err();

        assert!(err.contains(&batch_id), "{err}");
        assert!(err.contains("injected failure on second rename"), "{err}");
        assert!(err.contains("file outcomes:"), "{err}");
        assert!(err.contains("a.txt: restored"), "{err}");
        assert!(err.contains("b.txt: failed"), "{err}");
        assert!(err.contains("rollback complete"), "{err}");
        assert_eq!(fs::read_to_string(&first_path).unwrap(), "a-old\n");
        assert_eq!(fs::read_to_string(&second_path).unwrap(), "b-old\n");
        assert!(!root.join(".ripseek").join("undo").join(&batch_id).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn commit_detects_live_conflict_before_replacement() {
        let root = commit_temp_root();
        let path = root.join("a.txt");
        fs::write(&path, "a-old\n").unwrap();
        let file = applied_file(&path, "a.txt", "a-old\n", "a-new\n");
        let files = vec![&file];
        let batch_id = checkpoint_for(&root, &files);
        fs::write(&path, "external\n").unwrap();

        let err = commit_writes(&root, &files, &batch_id).unwrap_err();
        assert!(err.contains(&batch_id), "{err}");
        assert!(err.contains("aborted before replacement"), "{err}");
        assert!(err.contains("a.txt: conflict"), "{err}");
        assert!(err.contains("no files were modified"), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "external\n");
        assert!(!root.join(".ripseek").join("undo").join(&batch_id).exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn partial_commit_rollback_preserves_unexpected_live_content_and_can_be_forced() {
        let root = commit_temp_root();
        let first_path = root.join("a.txt");
        let second_path = root.join("b.txt");
        fs::write(&first_path, "a-old\n").unwrap();
        fs::write(&second_path, "b-old\n").unwrap();
        let first = applied_file(&first_path, "a.txt", "a-old\n", "a-new\n");
        let second = applied_file(&second_path, "b.txt", "b-old\n", "b-new\n");
        let files: Vec<&AppliedFile> = vec![&first, &second];
        let batch_id = checkpoint_for(&root, &files);
        let first_for_hook = first_path.clone();

        let err = commit_writes_with(&root, &files, &batch_id, |index, _| {
            if index == 1 {
                fs::write(&first_for_hook, "external\n").unwrap();
                Err("injected failure on second rename".to_string())
            } else {
                Ok(())
            }
        })
        .unwrap_err();

        assert!(err.contains(&batch_id), "{err}");
        assert!(err.contains("rollback incomplete"), "{err}");
        assert!(err.contains("a.txt: conflict"), "{err}");
        assert!(err.contains("b.txt: unchanged"), "{err}");
        assert_eq!(fs::read_to_string(&first_path).unwrap(), "external\n");
        assert_eq!(fs::read_to_string(&second_path).unwrap(), "b-old\n");
        let checkpoint = root.join(".ripseek").join("undo").join(&batch_id);
        assert!(checkpoint.exists());
        let journal = fs::read_to_string(checkpoint.join("journal.ndjson")).unwrap();
        assert!(journal.contains("\"conflict\""), "{journal}");

        undo::restore_checkpoint_with_options(&root, &batch_id, false, true).unwrap();
        assert_eq!(fs::read_to_string(&first_path).unwrap(), "a-old\n");
        assert_eq!(fs::read_to_string(&second_path).unwrap(), "b-old\n");
        assert!(!checkpoint.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
