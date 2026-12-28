//! Incremental index builder and freshness checker.
//!
//! Candidate files are discovered with the same ignore semantics as the rest
//! of ripseek: `.gitignore`/`.git` excludes apply, hidden entries are skipped,
//! hard-skip directories are excluded, and only supported source files up to
//! 2 MiB that look like UTF-8 text (no NUL bytes) are indexed.

use crate::ast::syntax::LanguageId;
use crate::index::extract::{self, ExtractedImport, ExtractedSymbol};
use crate::index::schema::{
    ArchivedIndex, FileEntry, ImportEntry, Index, SymbolEntry, SCHEMA_VERSION,
};
use crate::index::store::{self, IndexMeta, IndexedFileMeta, MappedIndex, SidecarStatus};
use crate::tools::hash;
use ignore::{DirEntry, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{IsTerminal, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;
use tree_sitter::Parser;

/// Maximum indexed source file size (2 MiB). Larger files are skipped.
pub const MAX_INDEX_FILE_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) const HARD_SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "build",
    ".gradle",
    ".ripseek",
    "dist",
    ".next",
    "venv",
    ".venv",
    "__pycache__",
    "vendor",
];

/// Summary of one `ripseek index` build.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildSummary {
    pub files_indexed: usize,
    pub files_reused: usize,
    pub files_removed: usize,
    pub files_total: usize,
    pub files_added: usize,
    pub files_modified: usize,
    pub symbols: usize,
    pub imports: usize,
    pub edges: usize,
    pub index_size: u64,
    pub elapsed_ms: f64,
    pub schema_version: u32,
    pub rebuilt: bool,
}

/// Breakdown of files reused without re-parsing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct CacheReuseCounts {
    pub metadata: usize,
    pub hash: usize,
}

/// Optional stage timings captured by an index build.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct BuildStages {
    pub discover_ms: f64,
    pub load_existing_ms: f64,
    pub read_extract_ms: f64,
    pub graph_ms: f64,
    pub save_index_ms: f64,
    pub save_sidecars_ms: f64,
    pub total_ms: f64,
}

/// Structured build diagnostics: archive generation, sidecar state, skipped
/// files, cache reuse, fallback reason, and optional stage timings.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct BuildDiagnostics {
    pub generation: String,
    pub stamp_status: SidecarStatus,
    pub metadata_status: SidecarStatus,
    pub skipped_files: usize,
    pub cache_reuse: CacheReuseCounts,
    pub fallback_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stages: Option<BuildStages>,
}

/// Freshness status returned by `ripseek index --check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Fresh,
    Stale,
    Missing,
    Corrupt,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Stale => "stale",
            Self::Missing => "missing",
            Self::Corrupt => "corrupt",
        }
    }

    pub fn exit_code(self) -> i32 {
        match self {
            Self::Fresh => 0,
            Self::Stale | Self::Missing | Self::Corrupt => 2,
        }
    }
}

/// Summary of `ripseek index --check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSummary {
    pub status: CheckStatus,
    pub added: usize,
    pub modified: usize,
    pub removed: usize,
    pub files_total: usize,
    pub schema_version: Option<u32>,
    pub index_size: u64,
    pub message: Option<String>,
}

/// Summary of `ripseek index --stats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsSummary {
    pub files: usize,
    pub symbols: usize,
    pub imports: usize,
    pub raw_calls: usize,
    pub edges: usize,
    pub schema_version: u32,
    pub index_size: u64,
}

/// Ensure the requested index root exists and is a directory.
pub fn validate_root(root: &Path) -> Result<(), String> {
    if !root.exists() {
        return Err(format!("path does not exist: {}", root.display()));
    }
    if !root.is_dir() {
        return Err(format!("path is not a directory: {}", root.display()));
    }
    Ok(())
}

pub(crate) struct CandidateMeta {
    pub path: String,
    pub language: LanguageId,
    pub size: u64,
    pub mtime_ns: u64,
}

struct FileStub {
    file: FileEntry,
    symbols: Vec<ExtractedSymbol>,
    imports: Vec<ExtractedImport>,
}

struct ExistingCache {
    mapped: MappedIndex,
    meta: Option<IndexMeta>,
    file_by_path: HashMap<String, usize>,
    symbols_by_file: Vec<Vec<usize>>,
    imports_by_file: Vec<Vec<usize>>,
}

impl ExistingCache {
    fn new(mapped: MappedIndex, meta: Option<IndexMeta>) -> Self {
        let archived = mapped.archived_validated();
        let file_count = archived.files.len();
        let mut file_by_path = HashMap::with_capacity(file_count);
        for (file_id, file) in archived.files.as_slice().iter().enumerate() {
            file_by_path.insert(file.path.as_str().to_string(), file_id);
        }
        let mut symbols_by_file = vec![Vec::new(); file_count];
        for (symbol_id, symbol) in archived.symbols.as_slice().iter().enumerate() {
            let file_id = symbol.file_id.to_native() as usize;
            if let Some(list) = symbols_by_file.get_mut(file_id) {
                list.push(symbol_id);
            }
        }
        let mut imports_by_file = vec![Vec::new(); file_count];
        for (import_id, import) in archived.imports.as_slice().iter().enumerate() {
            let file_id = import.file_id.to_native() as usize;
            if let Some(list) = imports_by_file.get_mut(file_id) {
                list.push(import_id);
            }
        }
        Self {
            mapped,
            meta,
            file_by_path,
            symbols_by_file,
            imports_by_file,
        }
    }

    fn file_id(&self, path: &str) -> Option<usize> {
        self.file_by_path.get(path).copied()
    }

    /// Reuse a stub without reading the file when the metadata sidecar proves
    /// the path, size, mtime, and content hash all still match the index.
    fn reusable_without_read(&self, candidate: &CandidateMeta) -> Option<(FileStub, String)> {
        let entry = matching_file_meta(self.meta.as_ref()?, candidate)?;
        self.stub_for_hash(candidate, &entry.hash)
            .map(|stub| (stub, entry.hash.clone()))
    }

    /// Reuse a stub after hashing fallback confirms the source bytes still
    /// match the existing index entry.
    fn stub_for_hash(&self, candidate: &CandidateMeta, hash: &str) -> Option<FileStub> {
        let old_file_id = self.file_id(&candidate.path)?;
        let archived = self.mapped.archived_validated();
        let old_file = archived.files.as_slice().get(old_file_id)?;
        if old_file.hash.as_str() != hash {
            return None;
        }
        self.stub_for_archived(archived, old_file_id, candidate, hash)
    }

    fn stub_for_archived(
        &self,
        archived: &ArchivedIndex,
        old_file_id: usize,
        candidate: &CandidateMeta,
        hash: &str,
    ) -> Option<FileStub> {
        let old_file = archived.files.as_slice().get(old_file_id)?;
        let line_count = old_file.line_count.to_native();

        let symbol_ids = self.symbols_by_file.get(old_file_id)?;
        let all_symbols = archived.symbols.as_slice();
        let offsets = archived.raw_call_offsets.as_slice();
        let raw_names = archived.raw_call_names.as_slice();
        let mut symbols = Vec::with_capacity(symbol_ids.len());
        for &symbol_id in symbol_ids {
            let symbol = all_symbols.get(symbol_id)?;
            let start = offsets.get(symbol_id)?.to_native() as usize;
            let end = offsets.get(symbol_id + 1)?.to_native() as usize;
            let raw_calls = raw_names
                .get(start..end)?
                .iter()
                .map(|name| name.as_str().to_string())
                .collect();
            symbols.push(ExtractedSymbol {
                kind: symbol.kind.as_str().to_string(),
                name: symbol.name.as_str().to_string(),
                signature: symbol.signature.as_str().to_string(),
                start_line: symbol.start_line.to_native(),
                end_line: symbol.end_line.to_native(),
                raw_calls,
                context: rkyv::deserialize::<_, rkyv::rancor::Error>(
                    archived.contexts.get(symbol_id)?,
                )
                .ok()?,
            });
        }

        let import_ids = self.imports_by_file.get(old_file_id)?;
        let all_imports = archived.imports.as_slice();
        let mut imports = Vec::with_capacity(import_ids.len());
        for &import_id in import_ids {
            let import = all_imports.get(import_id)?;
            imports.push(ExtractedImport {
                line: import.line.to_native(),
                signature: import.signature.as_str().to_string(),
            });
        }

        Some(FileStub {
            file: FileEntry {
                path: candidate.path.clone(),
                language: candidate.language.name().to_string(),
                line_count,
                hash: hash.to_string(),
            },
            symbols,
            imports,
        })
    }
}

fn matching_file_meta<'a>(
    meta: &'a IndexMeta,
    candidate: &CandidateMeta,
) -> Option<&'a IndexedFileMeta> {
    let entry = meta.file(&candidate.path)?;
    (entry.grammar.as_deref() == candidate.language.pack_digest()
        && entry.size == candidate.size
        && entry.mtime_ns != 0
        && entry.mtime_ns == candidate.mtime_ns)
        .then_some(entry)
}

#[allow(clippy::too_many_arguments)]
fn unchanged_summary(
    mapped: &MappedIndex,
    meta: &IndexMeta,
    candidates: &[CandidateMeta],
    started: Instant,
    discover_ms: f64,
    load_existing_ms: f64,
    metadata_status: SidecarStatus,
    fallback_reason: Option<&'static str>,
    include_timings: bool,
) -> Option<(BuildSummary, BuildDiagnostics)> {
    let archived = mapped.archived_validated();
    let files = archived.files.as_slice();
    // The walker and builder order rows by path. Require an exact one-to-one
    // match before reusing the archive and its sidecars as-is.
    if candidates.len() != files.len()
        || candidates.len() != meta.files().len()
        || !candidates
            .windows(2)
            .all(|pair| pair[0].path < pair[1].path)
        || !candidates.iter().zip(files).all(|(candidate, file)| {
            candidate.path == file.path.as_str()
                && candidate.language.name() == file.language.as_str()
                && matching_file_meta(meta, candidate)
                    .is_some_and(|entry| entry.hash == file.hash.as_str())
        })
    {
        return None;
    }

    let summary = BuildSummary {
        files_indexed: 0,
        files_reused: files.len(),
        files_removed: 0,
        files_total: files.len(),
        files_added: 0,
        files_modified: 0,
        symbols: archived.symbol_count(),
        imports: archived.import_count(),
        edges: archived.edge_count(),
        index_size: mapped.disk_size(),
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        schema_version: mapped.schema_version(),
        rebuilt: false,
    };
    let diagnostics = BuildDiagnostics {
        generation: store::hex_digest(mapped.digest()),
        stamp_status: mapped.stamp_status,
        metadata_status,
        skipped_files: 0,
        cache_reuse: CacheReuseCounts {
            metadata: files.len(),
            hash: 0,
        },
        fallback_reason,
        stages: include_timings.then(|| BuildStages {
            discover_ms,
            load_existing_ms,
            read_extract_ms: 0.0,
            graph_ms: 0.0,
            save_index_ms: 0.0,
            save_sidecars_ms: 0.0,
            total_ms: elapsed_ms(started),
        }),
    };
    Some((summary, diagnostics))
}

struct ReadOutcome {
    stub: FileStub,
    meta: IndexedFileMeta,
    reused: bool,
    from_metadata: bool,
}

pub(crate) struct ReadSource {
    pub source: String,
    pub hash: String,
    pub size: u64,
    pub mtime_ns: u64,
}

/// Build (or incrementally update) `.ripseek/index.bin` under `root`.
pub fn build_index(root: &Path, rebuild: bool) -> Result<BuildSummary, String> {
    build_index_detailed(root, rebuild, false).map(|(summary, _)| summary)
}

/// Build the index and return structured diagnostics alongside the summary.
pub(crate) fn build_index_detailed(
    root: &Path,
    rebuild: bool,
    include_timings: bool,
) -> Result<(BuildSummary, BuildDiagnostics), String> {
    validate_root(root)?;
    let started = Instant::now();
    let discover_started = Instant::now();
    let candidates = collect_metadata_candidates(root)?;
    let discover_ms = elapsed_ms(discover_started);
    if candidates.is_empty() {
        crate::lang::missing_scope(root)?;
    }
    let load_started = Instant::now();
    let mut fallback_reason: Option<&'static str> = rebuild.then_some("rebuild_requested");
    let cache = if rebuild {
        None
    } else {
        let index_path = store::index_path(root);
        match store::load_index(&index_path) {
            Ok(mapped) => {
                let meta_result = store::load_index_meta_detailed(&index_path, &mapped);
                let metadata_status = match &meta_result {
                    Ok(_) => SidecarStatus::Valid,
                    Err(status) => *status,
                };
                let meta = meta_result.ok();
                if metadata_status != SidecarStatus::Valid {
                    fallback_reason = Some(store::metadata_sidecar_reason(metadata_status));
                } else if mapped.stamp_status != SidecarStatus::Valid && fallback_reason.is_none() {
                    fallback_reason = Some(store::stamp_sidecar_reason(mapped.stamp_status));
                }
                let load_existing_ms = elapsed_ms(load_started);
                if let Some((summary, diagnostics)) = meta.as_ref().and_then(|meta| {
                    unchanged_summary(
                        &mapped,
                        meta,
                        &candidates,
                        started,
                        discover_ms,
                        load_existing_ms,
                        metadata_status,
                        fallback_reason,
                        include_timings,
                    )
                }) {
                    return Ok((summary, diagnostics));
                }
                Some(ExistingCache::new(mapped, meta))
            }
            Err(err) => {
                fallback_reason = Some(match err {
                    store::StoreError::Missing(_) => "index_missing",
                    store::StoreError::Io(_) => "index_unreadable",
                    _ => "invalid_archive",
                });
                None
            }
        }
    };
    let load_existing_ms = elapsed_ms(load_started);
    let full_rebuild = cache.is_none();
    let read_started = Instant::now();
    let mut outcomes: Vec<Option<ReadOutcome>> = (0..candidates.len()).map(|_| None).collect();
    let mut read_jobs = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if let Some((stub, hash)) = cache
            .as_ref()
            .and_then(|cache| cache.reusable_without_read(candidate))
        {
            outcomes[index] = Some(ReadOutcome {
                stub,
                meta: IndexedFileMeta {
                    grammar: candidate.language.pack_digest().map(str::to_owned),
                    size: candidate.size,
                    mtime_ns: candidate.mtime_ns,
                    hash,
                },
                reused: true,
                from_metadata: true,
            });
        } else {
            read_jobs.push(index);
        }
    }

    let show_progress = read_jobs.len() >= 500 && std::io::stderr().is_terminal();
    if show_progress {
        eprintln!("ripseek: indexing {} files...", read_jobs.len());
    }
    let completed = AtomicUsize::new(0);
    let processed: Vec<(usize, ReadOutcome)> = read_jobs
        .par_iter()
        .map_init(Parser::new, |parser, &index| {
            let candidate = &candidates[index];
            let result = read_text_candidate(&root.join(&candidate.path)).map(|read| {
                let reuse = cache.is_some()
                    && candidate.language.pack_digest()
                        == cache.as_ref().and_then(|c| {
                            c.meta.as_ref()?.file(&candidate.path)?.grammar.as_deref()
                        })
                    && cache
                        .as_ref()
                        .and_then(|c| {
                            c.meta
                                .as_ref()?
                                .file(&candidate.path)
                                .map(|entry| &entry.hash)
                        })
                        .is_some_and(|hash| hash == &read.hash);
                if reuse {
                    let stub = cache
                        .as_ref()
                        .and_then(|cache| cache.stub_for_hash(candidate, &read.hash));
                    (stub, read.hash, read.size, read.mtime_ns, true)
                } else {
                    let extracted = extract::extract_at(
                        &candidate.path,
                        &read.source,
                        candidate.language,
                        parser,
                    );
                    let stub = Some(FileStub {
                        file: FileEntry {
                            path: candidate.path.clone(),
                            language: extracted.language,
                            line_count: extracted.line_count,
                            hash: read.hash.clone(),
                        },
                        symbols: extracted.symbols,
                        imports: extracted.imports,
                    });
                    (stub, read.hash, read.size, read.mtime_ns, false)
                }
            });
            if show_progress {
                let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                if done.is_multiple_of(500) || done == read_jobs.len() {
                    eprintln!("ripseek: indexed {done}/{} files", read_jobs.len());
                }
            }
            result.and_then(|(stub, hash, size, mtime_ns, reused)| {
                stub.map(|stub| {
                    (
                        index,
                        ReadOutcome {
                            stub,
                            meta: IndexedFileMeta {
                                grammar: candidate.language.pack_digest().map(str::to_owned),
                                size,
                                mtime_ns,
                                hash,
                            },
                            reused,
                            from_metadata: false,
                        },
                    )
                })
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .flatten()
        .collect();

    for (index, outcome) in processed {
        outcomes[index] = Some(outcome);
    }
    let read_extract_ms = elapsed_ms(read_started);
    let graph_started = Instant::now();

    let mut files_added = 0usize;
    let mut files_modified = 0usize;
    let mut files_reused = 0usize;
    let mut metadata_reuses = 0usize;
    let mut hash_reuses = 0usize;
    let mut stubs = Vec::with_capacity(candidates.len());
    let mut meta_files = BTreeMap::new();
    let mut current_paths = HashSet::with_capacity(candidates.len());

    for (index, outcome) in outcomes.into_iter().enumerate() {
        let Some(outcome) = outcome else {
            continue;
        };
        let candidate = &candidates[index];
        let ReadOutcome {
            stub,
            meta,
            reused,
            from_metadata,
        } = outcome;
        current_paths.insert(candidate.path.clone());
        meta_files.insert(candidate.path.clone(), meta);
        if reused {
            files_reused += 1;
            if from_metadata {
                metadata_reuses += 1;
            } else {
                hash_reuses += 1;
            }
        } else if cache.is_some() {
            if cache
                .as_ref()
                .is_some_and(|cache| cache.file_id(&candidate.path).is_some())
            {
                files_modified += 1;
            } else {
                files_added += 1;
            }
        } else {
            files_added += 1;
        }
        stubs.push(stub);
    }

    let files_removed = match cache.as_ref() {
        Some(cache) => cache
            .mapped
            .archived_validated()
            .files
            .as_slice()
            .iter()
            .filter(|file| !current_paths.contains(file.path.as_str()))
            .count(),
        None => 0,
    };
    let files_total = stubs.len();

    let mut files = Vec::with_capacity(stubs.len());
    let mut symbols = Vec::new();
    let mut imports = Vec::new();
    let mut raw_call_offsets = vec![0u32];
    let mut raw_call_names = Vec::new();
    let mut contexts = Vec::new();

    for (file_index, stub) in stubs.into_iter().enumerate() {
        let file_id =
            u32::try_from(file_index).map_err(|_| "index has too many files".to_string())?;
        files.push(stub.file);
        for symbol in stub.symbols {
            let symbol_id = u32::try_from(symbols.len())
                .map_err(|_| "index has too many symbols".to_string())?;
            symbols.push(SymbolEntry {
                id: symbol_id,
                file_id,
                kind: symbol.kind,
                name: symbol.name,
                signature: symbol.signature,
                start_line: symbol.start_line,
                end_line: symbol.end_line,
            });
            raw_call_names.extend(symbol.raw_calls);
            contexts.push(symbol.context);
            let offset = u32::try_from(raw_call_names.len())
                .map_err(|_| "index has too many raw calls".to_string())?;
            raw_call_offsets.push(offset);
        }
        for import in stub.imports {
            imports.push(ImportEntry {
                file_id,
                line: import.line,
                signature: import.signature,
            });
        }
    }

    let skipped_files = candidates.len().saturating_sub(files_total);
    let mut index = Index::new(files, symbols, imports, raw_call_offsets, raw_call_names);
    index.contexts = contexts;
    index.rebuild_edges()?;
    let graph_ms = elapsed_ms(graph_started);
    let save_started = Instant::now();
    let (index_size, digest) =
        store::save_index_with_digest(root, &index).map_err(|err| err.to_string())?;
    let save_index_ms = elapsed_ms(save_started);
    let sidecars_started = Instant::now();
    let sidecar_status = store::save_index_sidecars_detailed(root, &digest, meta_files);
    let save_sidecars_ms = elapsed_ms(sidecars_started);
    let files_indexed = files_added + files_modified;
    if (files_indexed > 0 || files_removed > 0) && fallback_reason.is_none() {
        fallback_reason = Some("source_changed");
    }
    let elapsed = elapsed_ms(started);
    let summary = BuildSummary {
        files_indexed,
        files_reused,
        files_removed,
        files_total,
        files_added,
        files_modified,
        symbols: index.symbols.len(),
        imports: index.imports.len(),
        edges: index.edge_count(),
        index_size,
        elapsed_ms: elapsed,
        schema_version: SCHEMA_VERSION,
        rebuilt: full_rebuild,
    };
    let diagnostics = BuildDiagnostics {
        generation: store::hex_digest(&digest),
        stamp_status: sidecar_status.stamp,
        metadata_status: sidecar_status.metadata,
        skipped_files,
        cache_reuse: CacheReuseCounts {
            metadata: metadata_reuses,
            hash: hash_reuses,
        },
        fallback_reason,
        stages: include_timings.then_some(BuildStages {
            discover_ms,
            load_existing_ms,
            read_extract_ms,
            graph_ms,
            save_index_ms,
            save_sidecars_ms,
            total_ms: elapsed,
        }),
    };
    Ok((summary, diagnostics))
}

/// Inspect an existing index without rebuilding it.
pub fn stats_index(root: &Path) -> Result<StatsSummary, String> {
    store::load_index(&store::index_path(root))
        .map(|mapped| archive_stats(&mapped))
        .map_err(|err| err.to_string())
}

#[derive(Serialize)]
pub(crate) struct IndexHealth {
    pub generation: String,
    pub stamp_status: SidecarStatus,
    pub metadata_status: SidecarStatus,
    pub archive_validation: &'static str,
    pub archive_load_ms: f64,
    pub metadata_load_ms: f64,
}

impl IndexHealth {
    fn inspect(path: &Path, mapped: &MappedIndex, started: Instant) -> (Self, Option<IndexMeta>) {
        let archive_load_ms = elapsed_ms(started);
        let metadata_started = Instant::now();
        let meta = store::load_index_meta_detailed(path, mapped);
        let metadata_load_ms = elapsed_ms(metadata_started);
        let metadata_status = match &meta {
            Ok(_) => SidecarStatus::Valid,
            Err(status) => *status,
        };
        let archive_validation = if mapped.stamp_status == SidecarStatus::Valid {
            "stamp"
        } else {
            "payload_digest"
        };
        let health = Self {
            generation: store::hex_digest(mapped.digest()),
            stamp_status: mapped.stamp_status,
            metadata_status,
            archive_validation,
            archive_load_ms,
            metadata_load_ms,
        };
        (health, meta.ok())
    }
}

#[derive(Serialize)]
pub(crate) struct SourceValidation {
    pub metadata_matches: usize,
    pub contents_checked: usize,
    pub skipped_candidates: usize,
    pub walk_ms: f64,
    pub validation_ms: f64,
}

pub(crate) struct CheckDiagnostics {
    pub health: IndexHealth,
    pub source: SourceValidation,
}

fn elapsed_ms(started: Instant) -> f64 {
    let milliseconds = started.elapsed().as_secs_f64() * 1000.0;
    (milliseconds * 100.0).round() / 100.0
}

pub(crate) fn stats_index_detailed(
    root: &Path,
) -> Result<(StatsSummary, IndexHealth), store::StoreError> {
    let path = store::index_path(root);
    let started = Instant::now();
    let mapped = store::load_index(&path)?;
    let (health, _) = IndexHealth::inspect(&path, &mapped, started);
    Ok((archive_stats(&mapped), health))
}

fn archive_stats(mapped: &MappedIndex) -> StatsSummary {
    let archived = mapped.archived_validated();
    StatsSummary {
        files: archived.file_count(),
        symbols: archived.symbol_count(),
        imports: archived.import_count(),
        raw_calls: archived.raw_call_count(),
        edges: archived.edge_count(),
        schema_version: mapped.schema_version(),
        index_size: mapped.disk_size(),
    }
}

/// Check whether the existing index matches current file hashes without
/// writing anything.
pub fn check_index(root: &Path) -> Result<CheckSummary, String> {
    check_index_detailed(root).map(|(summary, _)| summary)
}

pub(crate) fn check_index_detailed(
    root: &Path,
) -> Result<(CheckSummary, Option<CheckDiagnostics>), String> {
    validate_root(root)?;
    let path = store::index_path(root);
    let started = Instant::now();
    let mapped = match store::load_index(&path) {
        Ok(mapped) => mapped,
        Err(store::StoreError::Missing(_)) => {
            let files_total = valid_project_hashes(root)?.len();
            return Ok((
                CheckSummary {
                    status: CheckStatus::Missing,
                    added: files_total,
                    modified: 0,
                    removed: 0,
                    files_total,
                    schema_version: None,
                    index_size: 0,
                    message: None,
                },
                None,
            ));
        }
        Err(err) => {
            let files_total = valid_project_hashes(root)?.len();
            let index_size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            return Ok((
                CheckSummary {
                    status: CheckStatus::Corrupt,
                    added: files_total,
                    modified: 0,
                    removed: 0,
                    files_total,
                    schema_version: None,
                    index_size,
                    message: Some(err.to_string()),
                },
                None,
            ));
        }
    };

    let schema_version = mapped.schema_version();
    let index_size = mapped.disk_size();
    let (health, meta) = IndexHealth::inspect(&path, &mapped, started);
    let archived = mapped.archived_validated();
    let old_hashes: HashMap<&str, &str> = archived
        .files
        .as_slice()
        .iter()
        .map(|file| (file.path.as_str(), file.hash.as_str()))
        .collect();

    let walk_started = Instant::now();
    let candidates = collect_metadata_candidates(root)?;
    let walk_ms = elapsed_ms(walk_started);
    let validation_started = Instant::now();
    let mut current_paths = HashSet::with_capacity(candidates.len());
    let mut added = 0usize;
    let mut modified = 0usize;
    let mut metadata_matches = 0usize;
    let mut to_read = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let old_hash = old_hashes.get(candidate.path.as_str()).copied();
        if old_hash.is_some()
            && candidate.language.pack_digest()
                != meta
                    .as_ref()
                    .and_then(|m| m.file(&candidate.path)?.grammar.as_deref())
        {
            modified += 1;
            current_paths.insert(candidate.path.clone());
            continue;
        }
        let confirmed = meta.as_ref().is_some_and(|meta| {
            let Some(entry) = meta.file(&candidate.path) else {
                return false;
            };
            entry.size == candidate.size
                && entry.mtime_ns != 0
                && entry.mtime_ns == candidate.mtime_ns
                && old_hash.is_some_and(|hash| hash == entry.hash)
        });
        if confirmed {
            metadata_matches += 1;
            current_paths.insert(candidate.path.clone());
        } else {
            to_read.push(index);
        }
    }

    let read_results: Vec<(String, Option<String>)> = to_read
        .par_iter()
        .map(|&index| {
            let candidate = &candidates[index];
            let hash = read_text_candidate(&root.join(&candidate.path)).map(|read| read.hash);
            (candidate.path.clone(), hash)
        })
        .collect();
    let mut skipped_candidates = 0usize;
    for (candidate_path, hash) in read_results {
        let Some(hash) = hash else {
            skipped_candidates += 1;
            continue;
        };
        current_paths.insert(candidate_path.clone());
        match old_hashes.get(candidate_path.as_str()) {
            None => added += 1,
            Some(old_hash) if *old_hash != hash => modified += 1,
            Some(_) => {}
        }
    }
    let files_total = current_paths.len();
    let removed = old_hashes
        .keys()
        .filter(|path| !current_paths.contains(**path))
        .count();
    let status = if added == 0 && modified == 0 && removed == 0 {
        CheckStatus::Fresh
    } else {
        CheckStatus::Stale
    };

    let summary = CheckSummary {
        status,
        added,
        modified,
        removed,
        files_total,
        schema_version: Some(schema_version),
        index_size,
        message: None,
    };
    let source_validation = SourceValidation {
        metadata_matches,
        contents_checked: to_read.len() - skipped_candidates,
        skipped_candidates,
        walk_ms,
        validation_ms: elapsed_ms(validation_started),
    };
    let diagnostics = CheckDiagnostics {
        health,
        source: source_validation,
    };
    Ok((summary, Some(diagnostics)))
}

fn valid_project_hashes(root: &Path) -> Result<Vec<(String, String)>, String> {
    let candidates = collect_metadata_candidates(root)?;
    Ok(candidates
        .par_iter()
        .filter_map(|candidate| {
            let read = read_text_candidate(&root.join(&candidate.path))?;
            Some((candidate.path.clone(), read.hash))
        })
        .collect())
}

pub(crate) fn collect_metadata_candidates(root: &Path) -> Result<Vec<CandidateMeta>, String> {
    let canonical_root = fs::canonicalize(root).ok();
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .require_git(false)
        .filter_entry(|entry| !is_hard_skipped_dir(entry));

    let (sender, receiver) = mpsc::channel();
    let mut collector = MetadataCollector {
        sender,
        root: root.to_path_buf(),
        canonical_root,
    };
    crate::work::visit(builder, &mut collector);
    // Never treat an interrupted metadata walk as a complete source snapshot.
    crate::work::checkpoint()?;
    drop(collector);

    let mut candidates = Vec::new();
    for batch in receiver {
        candidates.extend(batch);
    }
    candidates.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(candidates)
}

struct MetadataCollector {
    sender: mpsc::Sender<Vec<CandidateMeta>>,
    root: PathBuf,
    canonical_root: Option<PathBuf>,
}

impl<'s> ParallelVisitorBuilder<'s> for MetadataCollector {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(MetadataVisitor {
            sender: self.sender.clone(),
            root: self.root.clone(),
            canonical_root: self.canonical_root.clone(),
            candidates: Vec::new(),
        })
    }
}

struct MetadataVisitor {
    sender: mpsc::Sender<Vec<CandidateMeta>>,
    root: PathBuf,
    canonical_root: Option<PathBuf>,
    candidates: Vec<CandidateMeta>,
}

impl ParallelVisitor for MetadataVisitor {
    fn visit(&mut self, entry: Result<DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = entry else {
            return WalkState::Continue;
        };
        if !entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
        {
            return WalkState::Continue;
        }
        let Some(language) = LanguageId::from_path(entry.path()) else {
            return WalkState::Continue;
        };
        let Some(path) =
            relative_index_path(&self.root, self.canonical_root.as_deref(), entry.path())
        else {
            return WalkState::Continue;
        };
        let Ok(metadata) = entry.metadata() else {
            return WalkState::Continue;
        };
        if !metadata.is_file() || metadata.len() > MAX_INDEX_FILE_BYTES {
            return WalkState::Continue;
        }
        let mtime_ns = metadata
            .modified()
            .ok()
            .and_then(store::system_time_nanos)
            .unwrap_or(0);
        self.candidates.push(CandidateMeta {
            path,
            language,
            size: metadata.len(),
            mtime_ns,
        });
        WalkState::Continue
    }
}

impl Drop for MetadataVisitor {
    fn drop(&mut self) {
        if !self.candidates.is_empty() {
            let _ = self.sender.send(std::mem::take(&mut self.candidates));
        }
    }
}

fn is_hard_skipped_dir(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return false;
    }
    let Some(name) = entry.file_name().to_str() else {
        return false;
    };
    entry
        .file_type()
        .is_some_and(|file_type| file_type.is_dir())
        && HARD_SKIP_DIRS
            .iter()
            .any(|skipped| name.eq_ignore_ascii_case(skipped))
}

fn relative_index_path(root: &Path, canonical_root: Option<&Path>, path: &Path) -> Option<String> {
    let relative = match path.strip_prefix(root) {
        Ok(relative) => Some(relative),
        Err(_) => canonical_root.and_then(|canonical| path.strip_prefix(canonical).ok()),
    };
    if let Some(relative) = relative {
        return normalize_relative_parts(relative);
    }
    if path.is_relative() {
        return normalize_relative_parts(path);
    }
    None
}

fn normalize_relative_parts(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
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

pub(crate) fn read_text_candidate(path: &Path) -> Option<ReadSource> {
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_INDEX_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_INDEX_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_INDEX_FILE_BYTES {
        return None;
    }
    if memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    let size = bytes.len() as u64;
    let hash = hash::hash_bytes(&bytes);
    let source = String::from_utf8(bytes).ok()?;
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(store::system_time_nanos)
        .unwrap_or(0);
    Some(ReadSource {
        source,
        hash,
        size,
        mtime_ns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> std::path::PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ripseek-index-build-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn incremental_build_reuses_unchanged_hashes_and_updates_changed_files() {
        let root = temp_root();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "fn helper() {}\nfn main() { helper(); }\n",
        )
        .unwrap();
        fs::write(
            root.join("src/helper.py"),
            "def helper():\n    pass\n\ndef main():\n    helper()\n",
        )
        .unwrap();
        fs::write(
            root.join("src/util.js"),
            "function helper() {}\nfunction main() { helper(); }\n",
        )
        .unwrap();
        fs::write(root.join("src/notes.txt"), "ignored by language filter").unwrap();

        let first = build_index(&root, false).unwrap();
        assert_eq!(first.files_added, 3);
        assert_eq!(first.files_indexed, 3);
        assert_eq!(first.files_reused, 0);
        assert_eq!(first.files_removed, 0);
        assert!(first.rebuilt);

        let second = build_index(&root, false).unwrap();
        assert_eq!(second.files_indexed, 0);
        assert_eq!(second.files_reused, 3);
        assert_eq!(second.files_removed, 0);
        assert!(!second.rebuilt);

        fs::write(
            root.join("src/lib.rs"),
            "fn helper() {}\nfn main() { helper(); helper(); }\n",
        )
        .unwrap();
        fs::write(
            root.join("src/mod.py"),
            "def helper():\n    pass\n\ndef main():\n    helper()\n",
        )
        .unwrap();
        fs::remove_file(root.join("src/helper.py")).unwrap();
        let third = build_index(&root, false).unwrap();
        assert_eq!(third.files_modified, 1);
        assert_eq!(third.files_added, 1);
        assert_eq!(third.files_indexed, 2);
        assert_eq!(third.files_reused, 1);
        assert_eq!(third.files_removed, 1);
        assert_eq!(third.files_total, 3);
        assert!(!third.rebuilt);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unchanged_index_preserves_archive_sidecars_and_summary_counts() {
        let root = temp_root();
        fs::write(
            root.join("lib.rs"),
            "use crate::dep;\nfn helper() {}\nfn main() { helper(); }\n",
        )
        .unwrap();
        let first = build_index(&root, false).unwrap();
        let path = store::index_path(&root);
        let before = stats_index(&root).unwrap();
        let saved: Vec<_> = [
            path.clone(),
            path.with_file_name("index.stamp"),
            store::index_meta_path(&path),
        ]
        .into_iter()
        .map(|path| {
            let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
            file.set_modified(old).unwrap();
            drop(file);
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            let bytes = fs::read(&path).unwrap();
            (path, modified, bytes)
        })
        .collect();

        let second = build_index(&root, false).unwrap();
        assert_eq!(
            (
                second.files_indexed,
                second.files_added,
                second.files_modified,
                second.files_removed
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(
            (second.files_reused, second.files_total),
            (first.files_total, first.files_total)
        );
        assert_eq!(
            (second.symbols, second.imports, second.edges),
            (first.symbols, first.imports, first.edges)
        );
        assert_eq!(
            (second.index_size, second.schema_version),
            (first.index_size, first.schema_version)
        );
        assert!(!second.rebuilt);
        for (path, modified, bytes) in saved {
            assert_eq!(
                fs::metadata(&path).unwrap().modified().unwrap(),
                modified,
                "{path:?}"
            );
            assert_eq!(fs::read(&path).unwrap(), bytes, "{path:?}");
        }
        assert_eq!(stats_index(&root).unwrap(), before);
        assert_eq!(check_index(&root).unwrap().status, CheckStatus::Fresh);

        // Source metadata and the sidecars still exist, but the archive is invalid.
        fs::write(&path, b"invalid").unwrap();
        let repaired = build_index(&root, false).unwrap();
        assert!(repaired.rebuilt);
        assert_eq!((repaired.files_reused, repaired.files_indexed), (0, 1));
        assert_eq!(stats_index(&root).unwrap(), before);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn check_reports_fresh_stale_missing_and_corrupt_without_writing() {
        let root = temp_root();
        fs::write(root.join("lib.rs"), "fn main() {}\n").unwrap();

        let missing = check_index(&root).unwrap();
        assert_eq!(missing.status, CheckStatus::Missing);
        assert_eq!(missing.added, 1);
        assert!(!store::index_path(&root).exists());

        let built = build_index(&root, false).unwrap();
        assert_eq!(built.files_indexed, 1);
        let fresh = check_index(&root).unwrap();
        assert_eq!(fresh.status, CheckStatus::Fresh);
        assert_eq!(fresh.status.exit_code(), 0);
        assert_eq!(fresh.modified, 0);

        fs::write(root.join("lib.rs"), "fn main() { 1; }\n").unwrap();
        let stale = check_index(&root).unwrap();
        assert_eq!(stale.status, CheckStatus::Stale);
        assert_eq!(stale.modified, 1);
        assert_eq!(stale.status.exit_code(), 2);

        fs::write(store::index_path(&root), b"bad").unwrap();
        let corrupt = check_index(&root).unwrap();
        assert_eq!(corrupt.status, CheckStatus::Corrupt);
        assert!(corrupt.message.is_some());
        assert_eq!(corrupt.status.exit_code(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn build_writes_bound_sidecars_and_skips_hard_skip_dirs() {
        let root = temp_root();
        fs::write(root.join("lib.rs"), "fn main() {}\n").unwrap();
        for dir in [
            "dist",
            ".next",
            "venv",
            ".venv",
            "__pycache__",
            "vendor",
            ".ripseek",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("hidden.rs"), "fn hidden() {}\n").unwrap();
        }
        fs::write(root.join("vendor_file.rs"), "fn visible() {}\n").unwrap();

        let summary = build_index(&root, false).unwrap();
        assert_eq!(summary.files_total, 2);
        assert_eq!(summary.files_indexed, 2);

        let path = store::index_path(&root);
        assert!(path.with_file_name("index.stamp").exists());
        assert!(path.with_file_name("index.meta").exists());
        let mapped = store::load_index(&path).unwrap();
        let meta = store::load_index_meta(&path, &mapped).unwrap();
        assert!(meta.bound_to(&mapped));
        assert_eq!(
            meta.files().keys().cloned().collect::<Vec<_>>(),
            vec!["lib.rs".to_string(), "vendor_file.rs".to_string()]
        );
        assert!(meta.matches_paths(&root, &["lib.rs".to_string(), "vendor_file.rs".to_string()]));

        let second = build_index(&root, false).unwrap();
        assert_eq!(second.files_reused, 2);
        assert_eq!(second.files_indexed, 0);

        let rebuilt = build_index(&root, true).unwrap();
        assert!(rebuilt.rebuilt);
        assert_eq!(rebuilt.files_indexed, 2);
        assert_eq!(rebuilt.files_reused, 0);

        let _ = fs::remove_dir_all(&root);
    }
}
