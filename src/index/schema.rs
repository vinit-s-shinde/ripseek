//! Zero-copy index schema, validation, and CSR call-graph construction.
//!
//! The same owned [`Index`] is serialized with `rkyv` and accessed through
//! [`ArchivedIndex`] after safe `bytecheck` validation. Both directions of the
//! call graph are stored as CSR arrays:
//!
//! * `callee_offsets` / `callee_targets`: forward (`callees`) adjacency.
//! * `caller_offsets` / `caller_sources`: reverse (`callers`) adjacency.

use super::references::{Context, Edge, Kind, Reference, Resolution};
use rkyv::{Archive, Deserialize, Serialize};
use std::collections::HashMap;

/// Current on-disk schema version (stored in the binary header).
pub const SCHEMA_VERSION: u32 = 4;

/// Return the relative package root for a normalized Rust source path.
///
/// Cargo crate targets live below `src/`, `tests/`, `benches/`, or `examples/`.
/// Files in nested workspace packages must share the package root of their
/// package instead of treating `tests/...` as its own top-level package.
pub(crate) fn rust_package(path: &str) -> &str {
    let Some((offset, _)) = rust_target_root(path) else {
        return "";
    };
    if offset == 0 {
        ""
    } else {
        &path[..offset - 1]
    }
}

/// Return the module path used for lexical Rust resolution, relative to the
/// package root. `src/` is stripped, while `tests/`, `benches/`, and
/// `examples/` remain part of the module path.
pub(crate) fn rust_module_path(path: &str) -> &str {
    match rust_target_root(path) {
        Some((offset, "src")) => &path[offset + "src/".len()..],
        Some((offset, _)) => &path[offset..],
        None => path,
    }
}

fn rust_target_root(path: &str) -> Option<(usize, &str)> {
    let mut offset = 0usize;
    let mut fallback = None;
    for segment in path.split('/') {
        if segment == "src" {
            return Some((offset, segment));
        }
        if fallback.is_none() && matches!(segment, "tests" | "benches" | "examples") {
            fallback = Some((offset, segment));
        }
        offset += segment.len() + 1;
    }
    fallback
}

/// Cross-file names defined more often than this are treated as ambiguous
/// generic names (`get`, `new`, `run`, ...) and only linked to files that the
/// source file imports instead of every namespace in the repository.
const MAX_CROSS_FILE_FANOUT: usize = 32;

/// Hard cap on resolved outgoing edges per source symbol so a single noisy
/// body cannot grow the CSR tables without bound.
const MAX_EDGES_PER_SOURCE: usize = 128;

/// Declaration kinds retained in the symbol table.
pub const SUPPORTED_SYMBOL_KINDS: &[&str] = &[
    "function",
    "method",
    "class",
    "struct",
    "enum",
    "trait",
    "type",
    "heading",
    "key",
    "element",
    "rule",
    "table",
    "interface",
    "impl",
];

/// One indexed source file.
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Normalized path relative to the indexed root (forward slashes).
    pub path: String,
    /// Language ID such as `rust`, `java`, `python`, `typescript`,
    /// `tsx`, or `javascript`.
    pub language: String,
    /// Number of lines in the file.
    pub line_count: u32,
    /// Lowercase SHA-256 hex digest of the file bytes.
    pub hash: String,
}

/// One declaration stub.
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SymbolEntry {
    /// Stable zero-based symbol ID (equal to the symbol's table index).
    pub id: u32,
    /// Index into [`Index::files`].
    pub file_id: u32,
    /// Declaration kind (one of [`SUPPORTED_SYMBOL_KINDS`]).
    pub kind: String,
    /// Declared name (derived from the signature for unnamed `impl` blocks).
    pub name: String,
    /// Normalized declaration signature.
    pub signature: String,
    /// 1-indexed inclusive start line.
    pub start_line: u32,
    /// 1-indexed inclusive end line.
    pub end_line: u32,
}

/// One import declaration attached to a file.
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ImportEntry {
    /// Index into [`Index::files`].
    pub file_id: u32,
    /// 1-indexed line where the import starts.
    pub line: u32,
    /// Normalized import statement text.
    pub signature: String,
}

/// Root archived index value.
#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub files: Vec<FileEntry>,
    pub symbols: Vec<SymbolEntry>,
    /// Lexical identity and source references, indexed by symbol ID.
    pub contexts: Vec<Context>,
    /// One representative call site per forward CSR edge.
    pub evidence: Vec<Edge>,
    /// Symbol IDs sorted by name, then by ID; names stay in the symbol table.
    pub symbol_ids_by_name: Vec<u32>,
    pub imports: Vec<ImportEntry>,
    /// CSR row offsets into [`Index::raw_call_names`], one row per symbol.
    pub raw_call_offsets: Vec<u32>,
    /// Packed raw call/reference identifier names extracted from symbol bodies.
    pub raw_call_names: Vec<String>,
    /// Forward CSR offsets (`callees`), one row per symbol.
    pub callee_offsets: Vec<u32>,
    /// Forward CSR target symbol IDs (`callees`).
    pub callee_targets: Vec<u32>,
    /// Reverse CSR offsets (`callers`), one row per symbol.
    pub caller_offsets: Vec<u32>,
    /// Reverse CSR source symbol IDs (`callers`).
    pub caller_sources: Vec<u32>,
}

impl Index {
    /// Construct an index from tables and raw calls; derived tables start empty.
    pub fn new(
        files: Vec<FileEntry>,
        symbols: Vec<SymbolEntry>,
        imports: Vec<ImportEntry>,
        raw_call_offsets: Vec<u32>,
        raw_call_names: Vec<String>,
    ) -> Self {
        Self {
            files,
            symbols,
            contexts: Vec::new(),
            evidence: Vec::new(),
            symbol_ids_by_name: Vec::new(),
            imports,
            raw_call_offsets,
            raw_call_names,
            callee_offsets: Vec::new(),
            callee_targets: Vec::new(),
            caller_offsets: Vec::new(),
            caller_sources: Vec::new(),
        }
    }

    /// Total number of resolved directed call/reference edges.
    pub fn edge_count(&self) -> usize {
        self.callee_targets.len()
    }

    /// Raw call/reference names extracted from a symbol's body.
    pub fn raw_calls(&self, symbol_id: usize) -> Option<&[String]> {
        raw_call_slice(
            &self.raw_call_offsets,
            &self.raw_call_names,
            self.symbols.len(),
            symbol_id,
        )
    }

    /// Forward adjacency slice (`callees`) for a symbol ID.
    pub fn callees(&self, symbol_id: usize) -> Option<&[u32]> {
        edge_slice(
            &self.callee_offsets,
            &self.callee_targets,
            self.symbols.len(),
            symbol_id,
        )
    }

    /// Reverse adjacency slice (`callers`) for a symbol ID.
    pub fn callers(&self, symbol_id: usize) -> Option<&[u32]> {
        edge_slice(
            &self.caller_offsets,
            &self.caller_sources,
            self.symbols.len(),
            symbol_id,
        )
    }

    /// Rebuild the name postings and resolve raw calls into both CSR directions.
    ///
    /// Prefer unambiguous Rust paths and scoped imports. Only unqualified
    /// references can fall back to the bounded name and import-stem heuristics.
    /// Per-source targets are capped at [`MAX_EDGES_PER_SOURCE`], sorted and
    /// deduplicated, and reverse adjacency preserves ascending source order.
    pub fn rebuild_edges(&mut self) -> Result<(), String> {
        let symbol_count = self.symbols.len();
        u32::try_from(symbol_count).map_err(|_| "index has too many symbols".to_string())?;
        validate_offset_values(
            self.raw_call_offsets.len(),
            self.raw_call_offsets.iter().copied(),
            self.raw_call_names.len(),
            symbol_count,
            "raw call",
        )?;

        // Index::new also supports callers supplying raw names without source spans.
        if self.contexts.is_empty() {
            for (id, symbol) in self.symbols.iter().enumerate() {
                let owner = self
                    .files
                    .get(symbol.file_id as usize)
                    .ok_or("invalid file id")?
                    .path
                    .clone();
                let references = self
                    .raw_calls(id)
                    .unwrap_or_default()
                    .iter()
                    .map(|name| Reference {
                        spelling: name.clone(),
                        prefix_len: 0,
                        lookup_suffix: String::new(),
                        kind: Kind::Identifier,
                        via: Resolution::Name,
                        line: symbol.start_line,
                        start_byte: u32::MAX,
                    })
                    .collect();
                self.contexts.push(Context {
                    qualified: format!("{owner}::{}", symbol.name),
                    owner_len: owner.len() as u32,
                    references,
                });
            }
        }
        if self.contexts.len() != symbol_count {
            return Err("invalid context count".into());
        }
        let mut qualified: HashMap<(&str, &str), Vec<u32>> = HashMap::new();
        let packages: Vec<_> = self
            .files
            .iter()
            .map(|file| rust_package(file.path.as_str()))
            .collect();
        for (id, context) in self.contexts.iter().enumerate() {
            let symbol = &self.symbols[id];
            let file = self
                .files
                .get(symbol.file_id as usize)
                .ok_or("invalid file id")?;
            if file.language == "rust" && symbol.kind != "impl" {
                qualified
                    .entry((packages[symbol.file_id as usize], &context.qualified))
                    .or_default()
                    .push(id as u32);
            }
        }

        // Intern symbol names and file stems so hot-name resolution works with
        // integer-keyed postings instead of repeated string hashing and scans.
        let (name_to_id, by_name, by_file_name, by_stem_name, import_stems_by_file) = {
            let mut name_to_id: HashMap<&str, u32> = HashMap::new();
            let mut by_name: Vec<Vec<u32>> = Vec::new();
            let mut by_file_name: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
            let mut stem_to_id: HashMap<String, u32> = HashMap::new();
            let mut file_stems: Vec<Option<u32>> = Vec::with_capacity(self.files.len());
            for file in &self.files {
                let stem = file_stem_lower(&file.path).map(|stem| {
                    if let Some(&id) = stem_to_id.get(stem.as_str()) {
                        id
                    } else {
                        let id = stem_to_id.len() as u32;
                        stem_to_id.insert(stem, id);
                        id
                    }
                });
                file_stems.push(stem);
            }
            let mut by_stem_name: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
            for (index, symbol) in self.symbols.iter().enumerate() {
                let id = index as u32;
                if symbol.id != id {
                    return Err(format!(
                        "symbol {index} has id {}, expected {id}",
                        symbol.id
                    ));
                }
                if symbol.name.is_empty() {
                    continue;
                }
                let name_id = match name_to_id.get(symbol.name.as_str()) {
                    Some(&name_id) => name_id,
                    None => {
                        let name_id =
                            u32::try_from(by_name.len()).map_err(|_| "index has too many names")?;
                        name_to_id.insert(symbol.name.as_str(), name_id);
                        by_name.push(Vec::new());
                        name_id
                    }
                };
                by_name[name_id as usize].push(id);
                by_file_name
                    .entry((symbol.file_id, name_id))
                    .or_default()
                    .push(id);
                if let Some(Some(stem_id)) = file_stems.get(symbol.file_id as usize) {
                    by_stem_name
                        .entry((*stem_id, name_id))
                        .or_default()
                        .push(id);
                }
            }
            let mut import_stems_by_file: HashMap<u32, Vec<u32>> = HashMap::new();
            for import in &self.imports {
                let stems = import_stems_by_file.entry(import.file_id).or_default();
                for token in import_identifier_tokens(&import.signature) {
                    if let Some(&stem_id) = stem_to_id.get(token.as_str()) {
                        stems.push(stem_id);
                    }
                }
            }
            for stems in import_stems_by_file.values_mut() {
                stems.sort_unstable();
                stems.dedup();
            }
            (
                name_to_id,
                by_name,
                by_file_name,
                by_stem_name,
                import_stems_by_file,
            )
        };

        let mut callee_offsets = Vec::with_capacity(symbol_count + 1);
        let mut callee_targets = Vec::new();
        callee_offsets.push(0u32);
        let mut evidence = Vec::new();
        let mut lookup = String::new();
        let mut targets: HashMap<u32, Edge> = HashMap::new();
        for (source, context) in self.contexts.iter().enumerate() {
            let source_file = self.symbols[source].file_id;
            let pkg = packages[source_file as usize];
            let rust = self.files[source_file as usize].language == "rust";
            targets.clear();
            for (slot, reference) in context.references.iter().enumerate() {
                let mut record = |id, resolution| {
                    let edge = Edge {
                        reference: slot as u32,
                        resolution,
                    };
                    targets
                        .entry(id)
                        .and_modify(|old| {
                            if old.resolution.heuristic() && !resolution.heuristic() {
                                *old = edge;
                            }
                        })
                        .or_insert(edge);
                };
                lookup.clear();
                lookup.push_str(
                    context
                        .qualified
                        .get(..reference.prefix_len as usize)
                        .ok_or("invalid reference prefix")?,
                );
                lookup.push_str(&reference.lookup_suffix);
                if !lookup.is_empty() {
                    if let Some(ids) = qualified.get(&(pkg, lookup.as_str())) {
                        let mut matching = ids.iter().filter(|&&id| {
                            reference
                                .kind
                                .accepts(&self.symbols[id as usize].kind, true)
                        });
                        if let (Some(&id), None) = (matching.next(), matching.next()) {
                            record(id, reference.via);
                            continue;
                        }
                    }
                }
                // A missing or ambiguous explicit path must not fall through
                // to unrelated definitions with the same final identifier.
                if !matches!(reference.via, Resolution::Local | Resolution::Name)
                    || (reference.via == Resolution::Local && reference.kind == Kind::Identifier)
                {
                    continue;
                }
                let Some(&name_id) = name_to_id.get(reference.spelling.as_str()) else {
                    continue;
                };
                let eligible = |id: u32| {
                    let target = &self.symbols[id as usize];
                    !rust
                        || (self.files[target.file_id as usize].language == "rust"
                            && pkg == packages[target.file_id as usize]
                            && target.kind != "impl"
                            && reference.kind.accepts(&target.kind, false))
                };
                let mut same = false;
                if let Some(candidates) = by_file_name.get(&(source_file, name_id)) {
                    for &id in candidates {
                        if eligible(id) {
                            record(id, Resolution::SameFile);
                            same = true;
                        }
                    }
                }
                if same {
                    continue;
                }
                let candidates = &by_name[name_id as usize];
                if candidates.len() <= MAX_CROSS_FILE_FANOUT {
                    for &id in candidates {
                        if eligible(id) {
                            record(id, Resolution::Name);
                        }
                    }
                } else if let Some(stems) = import_stems_by_file.get(&source_file) {
                    for &stem_id in stems {
                        if let Some(matched) = by_stem_name.get(&(stem_id, name_id)) {
                            for &id in matched {
                                if eligible(id) {
                                    record(id, Resolution::ImportStem);
                                }
                            }
                        }
                    }
                }
            }
            let mut row: Vec<_> = targets.drain().collect();
            row.sort_unstable_by_key(|(id, edge)| (edge.resolution.heuristic(), *id));
            row.truncate(MAX_EDGES_PER_SOURCE);
            row.sort_unstable_by_key(|(id, _)| *id);
            for (target, edge) in row {
                callee_targets.push(target);
                evidence.push(edge);
            }
            let edge_len = u32::try_from(callee_targets.len())
                .map_err(|_| "index has too many edges".to_string())?;
            callee_offsets.push(edge_len);
        }

        let mut caller_offsets = vec![0u32; symbol_count + 1];
        for &target in &callee_targets {
            let slot = target as usize + 1;
            caller_offsets[slot] = caller_offsets[slot]
                .checked_add(1)
                .ok_or_else(|| "index has too many edges".to_string())?;
        }
        for index in 0..symbol_count {
            caller_offsets[index + 1] = caller_offsets[index]
                .checked_add(caller_offsets[index + 1])
                .ok_or_else(|| "index has too many edges".to_string())?;
        }

        let mut next = caller_offsets.clone();
        let mut caller_sources = vec![0u32; callee_targets.len()];
        for source in 0..symbol_count {
            let source_id = source as u32;
            for &target_id in &callee_targets
                [callee_offsets[source] as usize..callee_offsets[source + 1] as usize]
            {
                let target = target_id as usize;
                let slot = next[target] as usize;
                caller_sources[slot] = source_id;
                next[target] = next[target]
                    .checked_add(1)
                    .ok_or_else(|| "index has too many edges".to_string())?;
            }
        }

        let mut symbol_ids_by_name: Vec<u32> = (0..symbol_count as u32).collect();
        symbol_ids_by_name
            .sort_unstable_by_key(|&id| (self.symbols[id as usize].name.as_str(), id));

        self.evidence = evidence;
        self.symbol_ids_by_name = symbol_ids_by_name;
        self.callee_offsets = callee_offsets;
        self.callee_targets = callee_targets;
        self.caller_offsets = caller_offsets;
        self.caller_sources = caller_sources;
        Ok(())
    }

    /// Validate table bounds, CSR offsets, and semantic cross-references.
    pub fn validate(&self) -> Result<(), String> {
        for (index, file) in self.files.iter().enumerate() {
            if file.path.is_empty() {
                return Err(format!("file {index} has an empty path"));
            }
            if file.language.is_empty() {
                return Err(format!("file {} has an empty language", file.path));
            }
            if file.hash.len() != 64 || !file.hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(format!("file {} has an invalid SHA-256 hash", file.path));
            }
        }

        let symbol_count = self.symbols.len();
        for (index, symbol) in self.symbols.iter().enumerate() {
            let expected_id =
                u32::try_from(index).map_err(|_| "index has too many symbols".to_string())?;
            if symbol.id != expected_id {
                return Err(format!(
                    "symbol {index} has id {}, expected {expected_id}",
                    symbol.id
                ));
            }
            let Some(file) = self.files.get(symbol.file_id as usize) else {
                return Err(format!(
                    "symbol {} references missing file {}",
                    symbol.name, symbol.file_id
                ));
            };
            if !SUPPORTED_SYMBOL_KINDS.contains(&symbol.kind.as_str()) {
                return Err(format!(
                    "symbol {} has unsupported kind '{}'",
                    symbol.name, symbol.kind
                ));
            }
            if symbol.start_line == 0 || symbol.end_line < symbol.start_line {
                return Err(format!(
                    "symbol {} has invalid line span {}..={}",
                    symbol.name, symbol.start_line, symbol.end_line
                ));
            }
            if symbol.end_line > file.line_count {
                return Err(format!(
                    "symbol {} ends at line {}, beyond file {} line count {}",
                    symbol.name, symbol.end_line, file.path, file.line_count
                ));
            }
        }

        validate_name_postings(
            self.symbol_ids_by_name.iter().copied(),
            self.symbol_ids_by_name.len(),
            symbol_count,
            |id| self.symbols.get(id).map(|symbol| symbol.name.as_str()),
        )?;

        for (index, import) in self.imports.iter().enumerate() {
            let Some(file) = self.files.get(import.file_id as usize) else {
                return Err(format!(
                    "import {index} references missing file {}",
                    import.file_id
                ));
            };
            if import.signature.is_empty() {
                return Err(format!("import {index} has an empty signature"));
            }
            if import.line == 0 || import.line > file.line_count {
                return Err(format!(
                    "import {index} has line {}, outside file {} lines 1..={}",
                    import.line, file.path, file.line_count
                ));
            }
        }

        validate_offset_values(
            self.raw_call_offsets.len(),
            self.raw_call_offsets.iter().copied(),
            self.raw_call_names.len(),
            symbol_count,
            "raw call",
        )?;
        validate_offset_values(
            self.callee_offsets.len(),
            self.callee_offsets.iter().copied(),
            self.callee_targets.len(),
            symbol_count,
            "callee",
        )?;
        validate_offset_values(
            self.caller_offsets.len(),
            self.caller_offsets.iter().copied(),
            self.caller_sources.len(),
            symbol_count,
            "caller",
        )?;

        if self.callee_targets.len() != self.caller_sources.len() {
            return Err(format!(
                "callee edge count {} does not match caller edge count {}",
                self.callee_targets.len(),
                self.caller_sources.len()
            ));
        }
        for (index, &target) in self.callee_targets.iter().enumerate() {
            if target as usize >= symbol_count {
                return Err(format!(
                    "callee target {target} at edge {index} is out of bounds"
                ));
            }
        }
        for (index, &source) in self.caller_sources.iter().enumerate() {
            if source as usize >= symbol_count {
                return Err(format!(
                    "caller source {source} at edge {index} is out of bounds"
                ));
            }
        }
        if self.contexts.len() != symbol_count || self.evidence.len() != self.callee_targets.len() {
            return Err("invalid context or edge evidence count".into());
        }
        for (id, ctx) in self.contexts.iter().enumerate() {
            let symbol = &self.symbols[id];
            if !valid_prefix(&ctx.qualified, ctx.owner_len as usize, false)
                || ctx.references.iter().any(|r| {
                    r.spelling.is_empty()
                        || !valid_prefix(&ctx.qualified, r.prefix_len as usize, true)
                        || r.line < symbol.start_line
                        || super::references::span(&r.spelling, r.line, r.start_byte)
                            .is_none_or(|(end, _, _)| end > symbol.end_line)
                })
            {
                return Err(format!("invalid reference metadata for symbol {id}"));
            }
            for edge in &self.evidence
                [self.callee_offsets[id] as usize..self.callee_offsets[id + 1] as usize]
            {
                if edge.reference as usize >= ctx.references.len() {
                    return Err("invalid edge reference".into());
                }
            }
        }
        Ok(())
    }
}

fn valid_prefix(key: &str, len: usize, reference: bool) -> bool {
    if reference {
        len == 0 || key.get(..len).is_some_and(|part| part.ends_with("::"))
    } else {
        key.get(len..).is_some_and(|part| part.starts_with("::"))
    }
}

/// Convenience zero-copy lookup and adjacency helpers on the validated archive.
impl ArchivedIndex {
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    pub fn import_count(&self) -> usize {
        self.imports.len()
    }

    pub fn raw_call_count(&self) -> usize {
        self.raw_call_names.len()
    }

    pub fn edge_count(&self) -> usize {
        self.callee_targets.len()
    }

    /// Exact name matches in symbol-table order, including duplicate names.
    pub fn symbols_named(&self, name: &str) -> impl ExactSizeIterator<Item = &ArchivedSymbolEntry> {
        let symbols = self.symbols.as_slice();
        let postings = self.symbol_ids_by_name.as_slice();
        let symbol = move |id: &rkyv::Archived<u32>| &symbols[id.to_native() as usize];
        let start = postings.partition_point(|id| symbol(id).name.as_str() < name);
        let len = postings[start..].partition_point(|id| symbol(id).name.as_str() == name);
        postings[start..start + len].iter().map(symbol)
    }

    /// Forward adjacency (`callees`) for a symbol ID.
    pub fn callees(&self, symbol_id: usize) -> Option<Vec<u32>> {
        self.callees_iter(symbol_id).map(Iterator::collect)
    }

    /// Reverse adjacency (`callers`) for a symbol ID.
    pub fn callers(&self, symbol_id: usize) -> Option<Vec<u32>> {
        self.callers_iter(symbol_id).map(Iterator::collect)
    }

    /// Iterate forward adjacency directly from the archived row.
    pub fn callees_iter(
        &self,
        symbol_id: usize,
    ) -> Option<impl ExactSizeIterator<Item = u32> + '_> {
        archived_edges(&self.callee_offsets, &self.callee_targets, symbol_id)
    }

    /// Iterate reverse adjacency directly from the archived row.
    pub fn callers_iter(
        &self,
        symbol_id: usize,
    ) -> Option<impl ExactSizeIterator<Item = u32> + '_> {
        archived_edges(&self.caller_offsets, &self.caller_sources, symbol_id)
    }
}

fn archived_edges<'a>(
    offsets: &[rkyv::Archived<u32>],
    edges: &'a [rkyv::Archived<u32>],
    symbol_id: usize,
) -> Option<impl ExactSizeIterator<Item = u32> + 'a> {
    let start = offsets.get(symbol_id)?.to_native() as usize;
    let end = offsets.get(symbol_id + 1)?.to_native() as usize;
    Some(edges.get(start..end)?.iter().map(|id| id.to_native()))
}

fn raw_call_slice<'a>(
    offsets: &[u32],
    names: &'a [String],
    symbol_count: usize,
    symbol_id: usize,
) -> Option<&'a [String]> {
    let end_index = symbol_id.checked_add(1)?;
    if symbol_id >= symbol_count || end_index >= offsets.len() {
        return None;
    }
    let start = offsets[symbol_id] as usize;
    let end = offsets[end_index] as usize;
    if start > end || end > names.len() {
        return None;
    }
    Some(&names[start..end])
}

fn edge_slice<'a>(
    offsets: &[u32],
    targets: &'a [u32],
    symbol_count: usize,
    symbol_id: usize,
) -> Option<&'a [u32]> {
    let end_index = symbol_id.checked_add(1)?;
    if symbol_id >= symbol_count || end_index >= offsets.len() {
        return None;
    }
    let start = offsets[symbol_id] as usize;
    let end = offsets[end_index] as usize;
    if start > end || end > targets.len() {
        return None;
    }
    Some(&targets[start..end])
}

fn file_stem_lower(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let stem = name.split('.').next()?;
    if stem.len() < 2 {
        return None;
    }
    Some(stem.to_ascii_lowercase())
}

fn import_identifier_tokens(signature: &str) -> impl Iterator<Item = String> + '_ {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in signature.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            if current.len() >= 2 {
                tokens.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if current.len() >= 2 {
        tokens.push(current);
    }
    tokens.into_iter()
}

fn validate_offset_values<I>(
    offset_count: usize,
    values: I,
    target_count: usize,
    symbol_count: usize,
    label: &str,
) -> Result<(), String>
where
    I: IntoIterator<Item = u32>,
{
    let expected_offsets = symbol_count
        .checked_add(1)
        .ok_or_else(|| format!("{label} offset count overflow"))?;
    if offset_count != expected_offsets {
        return Err(format!(
            "{label} offsets length {offset_count} does not match {symbol_count} symbols"
        ));
    }
    let mut previous = 0u32;
    let mut count = 0usize;
    for (index, offset) in values.into_iter().enumerate() {
        count += 1;
        if index == 0 && offset != 0 {
            return Err(format!("{label} offsets must start at 0"));
        }
        if offset < previous {
            return Err(format!("{label} offsets are not monotonic at {index}"));
        }
        if offset as usize > target_count {
            return Err(format!(
                "{label} offset {index} ({offset}) exceeds {target_count} entries"
            ));
        }
        previous = offset;
    }
    if count != offset_count {
        return Err(format!(
            "{label} offsets yielded {count} values, expected {offset_count}"
        ));
    }
    if previous as usize != target_count {
        return Err(format!(
            "{label} offsets end at {previous} but found {target_count} entries"
        ));
    }
    Ok(())
}

fn validate_name_postings<'a>(
    ids: impl IntoIterator<Item = u32>,
    posting_count: usize,
    symbol_count: usize,
    name_at: impl Fn(usize) -> Option<&'a str>,
) -> Result<(), String> {
    if posting_count != symbol_count {
        return Err(format!(
            "expected {symbol_count} symbol name postings, found {posting_count}"
        ));
    }
    // Strict ordering and one in-bounds posting per row also prove completeness.
    let mut previous = None;
    for id in ids {
        let name = name_at(id as usize)
            .ok_or_else(|| format!("symbol name posting {id} is out of bounds"))?;
        let key = (name, id);
        if previous.is_some_and(|previous| previous >= key) {
            return Err(format!(
                "symbol name posting {id} is out of order or duplicated"
            ));
        }
        previous = Some(key);
    }
    Ok(())
}

/// Validate the archived schema after safe `bytecheck` validation.
pub fn validate_archived(index: &ArchivedIndex) -> Result<(), String> {
    let file_count = index.files.len();
    for (file_index, file) in index.files.as_slice().iter().enumerate() {
        let path = file.path.as_str();
        if path.is_empty() {
            return Err(format!("file {file_index} has an empty path"));
        }
        if file.language.as_str().is_empty() {
            return Err(format!("file {path} has an empty language"));
        }
        let hash = file.hash.as_str();
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("file {path} has an invalid SHA-256 hash"));
        }
    }

    let symbols = index.symbols.as_slice();
    let symbol_count = symbols.len();
    for (symbol_index, symbol) in symbols.iter().enumerate() {
        let expected_id =
            u32::try_from(symbol_index).map_err(|_| "index has too many symbols".to_string())?;
        let id = symbol.id.to_native();
        if id != expected_id {
            return Err(format!(
                "symbol {symbol_index} has id {id}, expected {expected_id}"
            ));
        }
        let file_id = symbol.file_id.to_native() as usize;
        if file_id >= file_count {
            return Err(format!(
                "symbol {} references missing file {file_id}",
                symbol.name.as_str()
            ));
        }
        let file = &index.files.as_slice()[file_id];
        let kind = symbol.kind.as_str();
        if !SUPPORTED_SYMBOL_KINDS.contains(&kind) {
            return Err(format!(
                "symbol {} has unsupported kind '{kind}'",
                symbol.name.as_str()
            ));
        }
        let start_line = symbol.start_line.to_native();
        let end_line = symbol.end_line.to_native();
        if start_line == 0 || end_line < start_line {
            return Err(format!(
                "symbol {} has invalid line span {start_line}..={end_line}",
                symbol.name.as_str()
            ));
        }
        if end_line > file.line_count.to_native() {
            return Err(format!(
                "symbol {} ends at line {end_line}, beyond file {} line count {}",
                symbol.name.as_str(),
                file.path.as_str(),
                file.line_count.to_native()
            ));
        }
    }

    validate_name_postings(
        index.symbol_ids_by_name.iter().map(|id| id.to_native()),
        index.symbol_ids_by_name.len(),
        symbol_count,
        |id| symbols.get(id).map(|symbol| symbol.name.as_str()),
    )?;

    for (import_index, import) in index.imports.as_slice().iter().enumerate() {
        let file_id = import.file_id.to_native() as usize;
        if file_id >= file_count {
            return Err(format!(
                "import {import_index} references missing file {file_id}"
            ));
        }
        let file = &index.files.as_slice()[file_id];
        if import.signature.as_str().is_empty() {
            return Err(format!("import {import_index} has an empty signature"));
        }
        let line = import.line.to_native();
        if line == 0 || line > file.line_count.to_native() {
            return Err(format!(
                "import {import_index} has line {line}, outside file {} lines 1..={}",
                file.path.as_str(),
                file.line_count.to_native()
            ));
        }
    }

    validate_offset_values(
        index.raw_call_offsets.len(),
        index
            .raw_call_offsets
            .as_slice()
            .iter()
            .map(|value| value.to_native()),
        index.raw_call_names.len(),
        symbol_count,
        "raw call",
    )?;
    validate_offset_values(
        index.callee_offsets.len(),
        index
            .callee_offsets
            .as_slice()
            .iter()
            .map(|value| value.to_native()),
        index.callee_targets.len(),
        symbol_count,
        "callee",
    )?;
    validate_offset_values(
        index.caller_offsets.len(),
        index
            .caller_offsets
            .as_slice()
            .iter()
            .map(|value| value.to_native()),
        index.caller_sources.len(),
        symbol_count,
        "caller",
    )?;

    if index.callee_targets.len() != index.caller_sources.len() {
        return Err(format!(
            "callee edge count {} does not match caller edge count {}",
            index.callee_targets.len(),
            index.caller_sources.len()
        ));
    }
    for (edge_index, target) in index.callee_targets.as_slice().iter().enumerate() {
        let target = target.to_native() as usize;
        if target >= symbol_count {
            return Err(format!(
                "callee target {target} at edge {edge_index} is out of bounds"
            ));
        }
    }
    for (edge_index, source) in index.caller_sources.as_slice().iter().enumerate() {
        let source = source.to_native() as usize;
        if source >= symbol_count {
            return Err(format!(
                "caller source {source} at edge {edge_index} is out of bounds"
            ));
        }
    }
    if index.contexts.len() != symbol_count || index.evidence.len() != index.callee_targets.len() {
        return Err("invalid context or edge evidence count".into());
    }
    for (id, ctx) in index.contexts.iter().enumerate() {
        let symbol = &symbols[id];
        if !valid_prefix(
            ctx.qualified.as_str(),
            ctx.owner_len.to_native() as usize,
            false,
        ) || ctx.references.iter().any(|r| {
            r.spelling.is_empty()
                || !valid_prefix(
                    ctx.qualified.as_str(),
                    r.prefix_len.to_native() as usize,
                    true,
                )
                || r.line.to_native() < symbol.start_line.to_native()
                || super::references::span(
                    r.spelling.as_str(),
                    r.line.to_native(),
                    r.start_byte.to_native(),
                )
                .is_none_or(|(end, _, _)| end > symbol.end_line.to_native())
        }) {
            return Err(format!("invalid reference metadata for symbol {id}"));
        }
        for edge in &index.evidence[index.callee_offsets[id].to_native() as usize
            ..index.callee_offsets[id + 1].to_native() as usize]
        {
            if edge.reference.to_native() as usize >= ctx.references.len() {
                return Err("invalid edge reference".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line_count: u32) -> FileEntry {
        FileEntry {
            path: path.to_string(),
            language: "rust".to_string(),
            line_count,
            hash: "a".repeat(64),
        }
    }

    fn symbol(id: u32, file_id: u32, name: &str, start: u32, end: u32) -> SymbolEntry {
        SymbolEntry {
            id,
            file_id,
            kind: "function".to_string(),
            name: name.to_string(),
            signature: format!("fn {name}()"),
            start_line: start,
            end_line: end,
        }
    }

    fn build_test_index(
        files: Vec<FileEntry>,
        symbols: Vec<SymbolEntry>,
        raw_calls_per_symbol: Vec<Vec<&str>>,
    ) -> Index {
        let mut offsets = Vec::with_capacity(symbols.len() + 1);
        let mut names = Vec::new();
        offsets.push(0u32);
        for calls in raw_calls_per_symbol {
            names.extend(calls.into_iter().map(str::to_string));
            offsets.push(u32::try_from(names.len()).expect("fits"));
        }
        let mut index = Index::new(files, symbols, Vec::new(), offsets, names);
        index.rebuild_edges().expect("rebuild edges");
        index
    }

    #[test]
    fn invalid_provenance_is_rejected_before_lookup() {
        let mut index = build_test_index(
            vec![file("lib.rs", 4)],
            vec![symbol(0, 0, "target", 1, 1), symbol(1, 0, "source", 2, 4)],
            vec![vec![], vec!["target"]],
        );
        let check = |index: &Index| {
            assert!(index.validate().is_err());
            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(index).unwrap();
            let archived = rkyv::access::<ArchivedIndex, rkyv::rancor::Error>(&bytes).unwrap();
            assert!(validate_archived(archived).is_err());
        };
        index.evidence[0].reference = 1;
        check(&index);
        index.evidence[0].reference = 0;
        index.contexts[1].references[0].line = 5;
        check(&index);
        index.contexts[1].references[0].line = 2;
        index.contexts[1].references[0].prefix_len = u16::MAX;
        check(&index);
        index.contexts[1].references[0].prefix_len = 0;
        index.contexts[1].owner_len = u32::MAX;
        check(&index);
        index.contexts[1].owner_len = 6;
        index.evidence.clear();
        check(&index);
    }

    #[test]
    fn csr_forward_and_reverse_adjacency_are_consistent() {
        let index = build_test_index(
            vec![file("src/lib.rs", 20)],
            vec![
                symbol(0, 0, "helper", 1, 2),
                symbol(1, 0, "main", 4, 8),
                symbol(2, 0, "caller", 10, 14),
            ],
            vec![vec![], vec!["helper"], vec!["helper", "main"]],
        );

        assert_eq!(index.edge_count(), 3);
        assert_eq!(index.callees(0), Some(&[][..]));
        assert_eq!(index.callees(1), Some(&[0u32][..]));
        assert_eq!(index.callees(2), Some(&[0u32, 1][..]));
        assert_eq!(index.callers(0), Some(&[1u32, 2][..]));
        assert_eq!(index.callers(1), Some(&[2u32][..]));
        assert_eq!(index.callers(2), Some(&[][..]));
        assert_eq!(index.callees(3), None);
        assert_eq!(index.callers(usize::MAX), None);
        assert_eq!(index.raw_calls(2).expect("raw calls"), ["helper", "main"]);
        assert!(index.validate().is_ok());
    }

    #[test]
    fn archived_name_postings_preserve_duplicates_and_filter_impact_by_file() {
        let index = build_test_index(
            vec![file("z.rs", 20), file("src/a.rs", 20)],
            vec![
                symbol(0, 0, "same", 1, 1),
                symbol(1, 0, "zebra", 5, 5),
                symbol(2, 1, "same", 4, 4),
                symbol(3, 1, "alpha", 10, 10),
                symbol(4, 1, "same", 9, 9),
            ],
            vec![vec![]; 5],
        );
        assert_eq!(index.symbol_ids_by_name, [3, 0, 2, 4, 1]);
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&index).unwrap();
        let archived = rkyv::access::<ArchivedIndex, rkyv::rancor::Error>(&bytes).unwrap();
        validate_archived(archived).unwrap();

        let ids: Vec<_> = archived
            .symbols_named("same")
            .map(|s| s.id.to_native())
            .collect();
        assert_eq!(ids, [0, 2, 4]);
        assert_eq!(archived.symbols_named("sam").len(), 0);
        assert_eq!(
            archived
                .symbols_named("alpha")
                .next()
                .unwrap()
                .id
                .to_native(),
            3
        );
        assert_eq!(
            archived
                .symbols_named("zebra")
                .next()
                .unwrap()
                .id
                .to_native(),
            1
        );

        use crate::index::graph::resolve_symbol;
        assert_eq!(resolve_symbol(archived, "same", Some("./z.rs")), Ok(0));
        assert_eq!(
            resolve_symbol(archived, "same", None).unwrap_err(),
            "symbol 'same' is ambiguous; use --file <PATH> (matches: src/a.rs:4, src/a.rs:9, z.rs:1)"
        );
        assert_eq!(
            resolve_symbol(archived, "same", Some("a.rs")).unwrap_err(),
            "symbol 'same' is still ambiguous (src/a.rs:4, src/a.rs:9)"
        );
    }

    #[test]
    fn rejects_incomplete_duplicate_unsorted_and_out_of_bounds_name_postings() {
        let mut index = build_test_index(
            vec![file("lib.rs", 3)],
            vec![
                symbol(0, 0, "same", 1, 1),
                symbol(1, 0, "same", 2, 2),
                symbol(2, 0, "alpha", 3, 3),
            ],
            vec![vec![]; 3],
        );
        for postings in [
            vec![2, 0],
            vec![2, 0, 0],
            vec![2, 1, 0],
            vec![0, 1, 2],
            vec![2, 0, 3],
        ] {
            index.symbol_ids_by_name = postings;
            assert!(index.validate().unwrap_err().contains("name posting"));

            let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&index).unwrap();
            let archived = rkyv::access::<ArchivedIndex, rkyv::rancor::Error>(&bytes).unwrap();
            assert!(validate_archived(archived)
                .unwrap_err()
                .contains("name posting"));
        }
    }

    #[test]
    fn same_file_definitions_take_precedence_over_cross_file_namesakes() {
        let index = build_test_index(
            vec![file("a.rs", 20), file("b.rs", 20)],
            vec![
                symbol(0, 0, "helper", 1, 2),
                symbol(1, 0, "main", 4, 8),
                symbol(2, 1, "helper", 1, 2),
                symbol(3, 1, "other", 4, 8),
            ],
            vec![vec![], vec!["helper", "unknown"], vec![], vec!["helper"]],
        );

        assert_eq!(index.callees(1), Some(&[0u32][..]));
        assert_eq!(index.callees(3), Some(&[2u32][..]));
        assert_eq!(index.callers(0), Some(&[1u32][..]));
        assert_eq!(index.callers(2), Some(&[3u32][..]));
        assert!(index.validate().is_ok());
    }

    #[test]
    fn high_fanout_names_only_link_imported_files() {
        let mut files = vec![file("src/caller.rs", 20)];
        for index in 0..33 {
            files.push(file(&format!("src/other{index}.rs"), 10));
        }
        files.push(file("src/service.rs", 10));
        let mut symbols = vec![symbol(0, 0, "main", 1, 4)];
        for index in 0..33 {
            symbols.push(symbol(index + 1, index + 1, "get", 1, 2));
        }
        symbols.push(symbol(34, 34, "get", 1, 2));
        let imports = vec![ImportEntry {
            file_id: 0,
            line: 1,
            signature: "use crate::service::get;".to_string(),
        }];
        let mut raw_call_offsets = vec![1u32; symbols.len() + 1];
        raw_call_offsets[0] = 0;
        let mut index = Index::new(
            files,
            symbols,
            imports,
            raw_call_offsets,
            vec!["get".to_string()],
        );
        index.rebuild_edges().expect("rebuild edges");
        assert_eq!(index.callees(0), Some(&[34u32][..]));
        assert_eq!(index.callers(34), Some(&[0u32][..]));
        assert!(index.validate().is_ok());
    }

    #[test]
    fn same_file_definitions_stay_linked_under_high_fanout() {
        let mut files = vec![file("src/caller.rs", 20)];
        for index in 0..33 {
            files.push(file(&format!("src/other{index}.rs"), 10));
        }
        let mut symbols = vec![symbol(0, 0, "get", 1, 2), symbol(1, 0, "main", 3, 6)];
        for index in 0..33 {
            symbols.push(symbol(index + 2, index + 1, "get", 1, 2));
        }
        let mut raw_call_offsets = vec![0u32; symbols.len() + 1];
        raw_call_offsets[2] = 1;
        for offset in raw_call_offsets.iter_mut().skip(3) {
            *offset = 1;
        }
        let mut index = Index::new(
            files,
            symbols,
            Vec::new(),
            raw_call_offsets,
            vec!["get".to_string()],
        );
        index.rebuild_edges().expect("rebuild edges");
        assert_eq!(index.callees(1), Some(&[0u32][..]));
        assert_eq!(index.callers(0), Some(&[1u32][..]));
        assert!(index.validate().is_ok());
    }

    #[test]
    fn per_source_edges_are_capped() {
        let files = vec![file("src/caller.rs", 20), file("src/targets.rs", 500)];
        let mut symbols = vec![symbol(0, 0, "main", 1, 4)];
        let mut raw_calls = Vec::new();
        for index in 0..130 {
            symbols.push(symbol(index + 1, 1, &format!("target{index}"), 3, 4));
            raw_calls.push(format!("target{index}"));
        }
        let mut raw_call_offsets = vec![raw_calls.len() as u32; symbols.len() + 1];
        raw_call_offsets[0] = 0;
        let mut index = Index::new(files, symbols, Vec::new(), raw_call_offsets, raw_calls);
        index.rebuild_edges().expect("rebuild edges");
        assert_eq!(index.edge_count(), MAX_EDGES_PER_SOURCE);
        assert_eq!(index.callees(0).map(|slice| slice.len()), Some(128));
        assert!(index.validate().is_ok());
    }

    #[test]
    fn validation_accepts_inclusive_last_source_line_and_rejects_the_next_line() {
        let valid = build_test_index(
            vec![file("src/lib.rs", 3)],
            vec![symbol(0, 0, "last", 2, 3)],
            vec![vec![]],
        );
        assert!(valid.validate().is_ok());

        let invalid = build_test_index(
            vec![file("src/lib.rs", 3)],
            vec![symbol(0, 0, "last", 2, 4)],
            vec![vec![]],
        );
        let error = invalid
            .validate()
            .expect_err("must reject an end line past EOF");
        assert!(
            error.contains("beyond file src/lib.rs line count 3"),
            "{error}"
        );
    }

    #[test]
    fn validation_rejects_out_of_bounds_csr_targets() {
        let mut index = build_test_index(
            vec![file("src/lib.rs", 20)],
            vec![symbol(0, 0, "helper", 1, 2)],
            vec![vec!["helper"]],
        );
        index.callee_targets[0] = 99;
        let error = index.validate().expect_err("must reject bad target");
        assert!(error.contains("out of bounds"), "{error}");
    }

    #[test]
    fn validation_rejects_mismatched_offsets() {
        let mut index = build_test_index(
            vec![file("src/lib.rs", 20)],
            vec![symbol(0, 0, "helper", 1, 2)],
            vec![vec![]],
        );
        index.caller_offsets = vec![0];
        let error = index.validate().expect_err("must reject bad offsets");
        assert!(error.contains("offsets length"), "{error}");
    }
}
