//! Fresh-index discovery and validation shared by `sym`, `map`,
//! `search --shape`, and `edit`.
//!
//! Index reuse is always best-effort: a missing, corrupt, stale, or
//! out-of-scope index silently returns `None` so callers fall back to their
//! regular disk/tree-sitter path. Nothing here writes to `.ripseek/`.

use crate::ast::syntax::{LanguageId, LineSpan, Signature, Symbol};
use crate::index::build::{self, CandidateMeta, MAX_INDEX_FILE_BYTES};
use crate::index::schema::{
    ArchivedImportEntry, ArchivedIndex, ArchivedSymbolEntry, SUPPORTED_SYMBOL_KINDS,
};
use crate::index::store::{self, IndexMeta, MappedIndex, SidecarStatus};
use crate::search::searcher::HitPath;
use rayon::prelude::*;
use serde::Serialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Maximum indexed source file size (re-exported for map fallback checks).
pub(crate) const MAX_INDEX_BYTES: u64 = MAX_INDEX_FILE_BYTES;

/// Diagnostics captured while opening an index for a tool.
#[derive(Debug, Clone, Default)]
pub(crate) struct OpenDiagnostics {
    pub index_used: bool,
    pub generation: Option<String>,
    pub stamp_status: Option<SidecarStatus>,
    pub metadata_status: Option<SidecarStatus>,
    pub fallback_reason: Option<&'static str>,
    pub open_ms: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ReuseCounters {
    pub indexed_files: usize,
    pub indexed_symbols: usize,
    pub disk_files: usize,
    pub disk_parses: usize,
    pub fallbacks: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ReuseStages {
    pub open_ms: f64,
    pub work_ms: f64,
    pub total_ms: f64,
}

/// Per-invocation reuse diagnostics emitted only when `--timings` is requested.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ReuseDiagnostics {
    pub tool: &'static str,
    pub index_used: bool,
    pub generation: Option<String>,
    pub stamp_status: Option<SidecarStatus>,
    pub metadata_status: Option<SidecarStatus>,
    pub fallback_reason: Option<&'static str>,
    pub stages: ReuseStages,
    pub counters: ReuseCounters,
    #[serde(skip)]
    started: Instant,
}

impl ReuseDiagnostics {
    pub(crate) fn new(tool: &'static str) -> Self {
        Self {
            tool,
            index_used: false,
            generation: None,
            stamp_status: None,
            metadata_status: None,
            fallback_reason: None,
            stages: ReuseStages::default(),
            counters: ReuseCounters::default(),
            started: Instant::now(),
        }
    }

    pub(crate) fn apply_open(&mut self, open: &OpenDiagnostics) {
        if !open.index_used && self.index_used {
            return;
        }
        self.index_used = open.index_used;
        self.generation = open.generation.clone();
        self.stamp_status = open.stamp_status;
        self.metadata_status = open.metadata_status;
        self.fallback_reason = open.fallback_reason;
        self.stages.open_ms = open.open_ms;
    }

    pub(crate) fn fail(&mut self, reason: &'static str) {
        if self.fallback_reason.is_none() {
            self.fallback_reason = Some(reason);
        }
    }

    pub(crate) fn finish(&mut self) {
        let total = elapsed_ms(self.started);
        self.stages.total_ms = total;
        self.stages.work_ms = (total - self.stages.open_ms).max(0.0);
    }

    pub(crate) fn to_json_line(&self) -> String {
        let record = json!({
            "type": "timings",
            "tool": self.tool,
            "index_used": self.index_used,
            "generation": self.generation,
            "stamp_status": self.stamp_status,
            "metadata_status": self.metadata_status,
            "fallback_reason": self.fallback_reason,
            "stages": self.stages,
            "counters": self.counters,
        });
        record.to_string()
    }
}

fn elapsed_ms(started: Instant) -> f64 {
    let milliseconds = started.elapsed().as_secs_f64() * 1000.0;
    (milliseconds * 100.0).round() / 100.0
}

fn store_error_reason(err: &store::StoreError) -> &'static str {
    match err {
        store::StoreError::Missing(_) => "index_missing",
        store::StoreError::Io(_) => "index_unreadable",
        _ => "invalid_archive",
    }
}

fn record_generation(diag: &mut OpenDiagnostics, mapped: &MappedIndex) {
    diag.generation = Some(store::hex_digest(mapped.digest()));
    diag.stamp_status = Some(mapped.stamp_status);
}

/// Result of asking a warm provider for the index at a canonical root.
pub(crate) enum ProviderIndex {
    /// The provider does not own this root; the caller may load it from disk.
    NotOwned,
    /// The provider returned a validated in-memory mapping.
    Loaded(Arc<MappedIndex>),
    /// The provider owns this root but could not load a valid index.
    Unavailable,
}

/// Optional warm index provider (used by `serve --mcp` to reuse its cache).
pub(crate) trait WarmIndexProvider: Sync {
    /// Return the provider's index state for `root`.
    fn load_index(&self, root: &Path) -> ProviderIndex;
}

/// A validated index proven fresh relative to one requested scope.
pub(crate) struct FreshIndex {
    mapped: Arc<MappedIndex>,
    index_root: PathBuf,
    scope_prefix: String,
    scope_file: Option<String>,
    unordered_file_ids: Option<HashMap<String, u32>>,
    #[cfg(test)]
    visited_files: usize,
    #[cfg(test)]
    sidecar_loads: usize,
}

struct ScopeInfo {
    canonical: PathBuf,
    is_file: bool,
    dir: PathBuf,
}

fn inspect_scope_detailed(scope: &Path, diag: &mut OpenDiagnostics) -> Option<ScopeInfo> {
    let Some(canonical) = fs::canonicalize(scope).ok() else {
        diag.fallback_reason = Some("source_unreadable");
        return None;
    };
    let Some(metadata) = fs::metadata(&canonical).ok() else {
        diag.fallback_reason = Some("source_unreadable");
        return None;
    };
    let is_file = metadata.is_file();
    let dir = if is_file {
        match canonical.parent() {
            Some(parent) => parent.to_path_buf(),
            None => {
                diag.fallback_reason = Some("source_unreadable");
                return None;
            }
        }
    } else if metadata.is_dir() {
        canonical.clone()
    } else {
        diag.fallback_reason = Some("out_of_scope");
        return None;
    };
    Some(ScopeInfo {
        canonical,
        is_file,
        dir,
    })
}

fn candidate_roots(scope_dir: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    push_candidate_root(&mut roots, scope_dir.to_path_buf());
    if let Some(cwd) = std::env::current_dir()
        .ok()
        .and_then(|cwd| fs::canonicalize(cwd).ok())
    {
        if scope_dir.starts_with(&cwd) {
            push_candidate_root(&mut roots, cwd);
        }
    }
    if let Some(ancestor) = scope_dir.ancestors().skip(1).find(|ancestor| {
        store::index_path(ancestor).is_file() && !roots.iter().any(|root| root == *ancestor)
    }) {
        push_candidate_root(&mut roots, ancestor.to_path_buf());
    }
    roots
}

fn load_candidate_index_detailed(
    root: &Path,
    provider: Option<&dyn WarmIndexProvider>,
    diag: &mut OpenDiagnostics,
) -> Option<Arc<MappedIndex>> {
    let index_path = store::index_path(root);
    match provider.map(|provider| provider.load_index(root)) {
        Some(ProviderIndex::Loaded(mapped)) => Some(mapped),
        Some(ProviderIndex::Unavailable) => {
            diag.fallback_reason = Some("index_unavailable");
            None
        }
        Some(ProviderIndex::NotOwned) | None => match store::load_index(&index_path) {
            Ok(mapped) => Some(Arc::new(mapped)),
            Err(err) => {
                diag.fallback_reason = Some(store_error_reason(&err));
                None
            }
        },
    }
}

fn archived_files_sorted(archived: &ArchivedIndex) -> bool {
    archived
        .files
        .as_slice()
        .windows(2)
        .all(|pair| pair[0].path.as_str() < pair[1].path.as_str())
}

fn unordered_file_ids(archived: &ArchivedIndex) -> HashMap<String, u32> {
    archived
        .files
        .as_slice()
        .iter()
        .enumerate()
        .filter_map(|(file_id, file)| {
            u32::try_from(file_id)
                .ok()
                .map(|id| (file.path.as_str().to_string(), id))
        })
        .collect()
}

fn direct_file_is_fresh(
    canonical_path: &Path,
    index_rel: &str,
    archived_hash: &str,
    language: LanguageId,
    meta: Option<&IndexMeta>,
) -> bool {
    let entry = meta.and_then(|meta| meta.file(index_rel));
    if language.pack_digest() != entry.and_then(|entry| entry.grammar.as_deref()) {
        return false;
    }
    if let Some(entry) = entry {
        if entry.hash == archived_hash && entry.grammar.as_deref() == language.pack_digest() {
            if let Ok(metadata) = fs::metadata(canonical_path) {
                let mtime_ns = metadata.modified().ok().and_then(store::system_time_nanos);
                if entry.size == metadata.len()
                    && entry.mtime_ns != 0
                    && Some(entry.mtime_ns) == mtime_ns
                {
                    return true;
                }
            }
        }
    }
    build::read_text_candidate(canonical_path).is_some_and(|read| read.hash == archived_hash)
}

fn file_in_scope(scope_prefix: &str, scope_file: Option<&str>, index_rel: &str) -> bool {
    if let Some(file) = scope_file {
        return index_rel == file;
    }
    if scope_prefix.is_empty() {
        return true;
    }
    index_rel == scope_prefix
        || index_rel
            .strip_prefix(scope_prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

impl FreshIndex {
    /// Discover and validate a fresh index for `scope`.
    ///
    /// Candidate roots are checked in order: the exact scope directory (or the
    /// parent directory for a file scope), the canonical current directory
    /// when it contains the scope, and the first ancestor of the scope that
    /// owns `.ripseek/index.bin`. The first fresh index wins.
    ///
    /// Explicit file scopes validate only that file. Directory scopes keep
    /// full workspace discovery because added or removed files can change
    /// their results.
    pub(crate) fn open(scope: &Path, provider: Option<&dyn WarmIndexProvider>) -> Option<Self> {
        Self::open_detailed(scope, provider).0
    }

    /// Discover and validate a fresh index while reporting why reuse failed or
    /// which sidecars were involved.
    pub(crate) fn open_detailed(
        scope: &Path,
        provider: Option<&dyn WarmIndexProvider>,
    ) -> (Option<Self>, OpenDiagnostics) {
        let started = Instant::now();
        let mut diag = OpenDiagnostics::default();
        let fresh = Self::open_inner(scope, provider, &mut diag);
        if let Some(index) = &fresh {
            diag.index_used = true;
            diag.generation = Some(index.generation());
        }
        diag.open_ms = elapsed_ms(started);
        (fresh, diag)
    }

    fn open_inner(
        scope: &Path,
        provider: Option<&dyn WarmIndexProvider>,
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        let scope_info = inspect_scope_detailed(scope, diag)?;
        for root in candidate_roots(&scope_info.dir) {
            let index_path = store::index_path(&root);
            if !index_path.is_file() {
                if diag.fallback_reason.is_none() {
                    diag.fallback_reason = Some("index_missing");
                }
                continue;
            }
            diag.generation = None;
            diag.stamp_status = None;
            diag.metadata_status = None;
            diag.fallback_reason = None;
            let Some(mapped) = load_candidate_index_detailed(&root, provider, diag) else {
                continue;
            };
            record_generation(diag, &mapped);
            let fresh = if scope_info.is_file {
                Self::validate_explicit_file(mapped, root, &scope_info, diag)
            } else {
                Self::validate_full(mapped, root, &scope_info, diag)
            };
            if fresh.is_some() {
                return fresh;
            }
        }
        None
    }

    /// Discover an index that is fresh for the contributing files in `paths`.
    ///
    /// Used by result shaping and edit diagnostics, whose output only depends
    /// on the files they touch rather than every source file in the workspace.
    #[cfg(test)]
    pub(crate) fn open_for_paths(
        scope: &Path,
        paths: &[PathBuf],
        provider: Option<&dyn WarmIndexProvider>,
    ) -> Option<Self> {
        Self::open_for_paths_detailed(scope, paths, provider).0
    }

    /// Path-scoped variant of [`FreshIndex::open_detailed`] for callers that
    /// only depend on the files they touch.
    pub(crate) fn open_for_paths_detailed(
        scope: &Path,
        paths: &[PathBuf],
        provider: Option<&dyn WarmIndexProvider>,
    ) -> (Option<Self>, OpenDiagnostics) {
        let started = Instant::now();
        let mut diag = OpenDiagnostics::default();
        let fresh = Self::open_for_paths_inner(scope, paths, provider, &mut diag);
        if let Some(index) = &fresh {
            diag.index_used = true;
            diag.generation = Some(index.generation());
        }
        diag.open_ms = elapsed_ms(started);
        (fresh, diag)
    }

    fn open_for_paths_inner(
        scope: &Path,
        paths: &[PathBuf],
        provider: Option<&dyn WarmIndexProvider>,
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        if paths.is_empty() {
            diag.fallback_reason = Some("source_unreadable");
            return None;
        }
        let scope_info = inspect_scope_detailed(scope, diag)?;
        let mut seen = HashSet::new();
        let canonical_paths: Vec<PathBuf> = paths
            .iter()
            .filter_map(|path| fs::canonicalize(path).ok())
            .filter(|path| seen.insert(path.clone()))
            .collect();
        if canonical_paths.is_empty() {
            diag.fallback_reason = Some("source_unreadable");
            return None;
        }
        for root in candidate_roots(&scope_info.dir) {
            let index_path = store::index_path(&root);
            if !index_path.is_file() {
                if diag.fallback_reason.is_none() {
                    diag.fallback_reason = Some("index_missing");
                }
                continue;
            }
            diag.generation = None;
            diag.stamp_status = None;
            diag.metadata_status = None;
            diag.fallback_reason = None;
            let Some(mapped) = load_candidate_index_detailed(&root, provider, diag) else {
                continue;
            };
            record_generation(diag, &mapped);
            if let Some(fresh) =
                Self::validate_contributing(mapped, root, &scope_info, &canonical_paths, diag)
            {
                return Some(fresh);
            }
        }
        None
    }

    fn generation(&self) -> String {
        store::hex_digest(self.mapped.digest())
    }

    fn validate_explicit_file(
        mapped: Arc<MappedIndex>,
        index_root: PathBuf,
        scope_info: &ScopeInfo,
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        let index_path = store::index_path(&index_root);
        let (cached_meta, metadata_status) =
            match store::load_index_meta_cached_detailed(&index_path, &mapped) {
                Ok(cached) => (Some(cached), SidecarStatus::Valid),
                Err(status) => (None, status),
            };
        diag.metadata_status = Some(metadata_status);
        let sidecar_reason = (metadata_status != SidecarStatus::Valid)
            .then(|| store::metadata_sidecar_reason(metadata_status));
        let archived = mapped.archived_validated();
        let archived_files = archived.files.as_slice();
        let files_sorted = archived_files_sorted(archived);
        let unordered = (!files_sorted).then(|| unordered_file_ids(archived));
        let Some(rel) = relative_forward_slash(&index_root, &scope_info.canonical) else {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        };
        let Some(file_id) = Self::lookup_file_id(archived, unordered.as_ref(), &rel) else {
            diag.fallback_reason = Some("file_not_indexed");
            return None;
        };
        let Some(archived_file) = archived_files.get(file_id as usize) else {
            diag.fallback_reason = Some("invalid_archive");
            return None;
        };
        let Some(language) = LanguageId::from_path(&scope_info.canonical) else {
            diag.fallback_reason = Some("file_not_indexed");
            return None;
        };
        let meta = cached_meta.as_ref().map(|cached| cached.meta.as_ref());
        if !direct_file_is_fresh(
            &scope_info.canonical,
            &rel,
            archived_file.hash.as_str(),
            language,
            meta,
        ) {
            diag.fallback_reason = Some("source_changed");
            return None;
        }
        let Some(scope_prefix) = relative_forward_slash(&index_root, &scope_info.dir) else {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        };
        diag.fallback_reason = if let Some(reason) = sidecar_reason {
            Some(reason)
        } else if mapped.stamp_status != SidecarStatus::Valid {
            Some(store::stamp_sidecar_reason(mapped.stamp_status))
        } else {
            None
        };
        #[cfg(test)]
        let sidecar_loads = cached_meta
            .as_ref()
            .is_some_and(|cached| cached.sidecar_load) as usize;
        Some(Self {
            mapped,
            index_root,
            scope_prefix,
            scope_file: Some(rel),
            unordered_file_ids: unordered,
            #[cfg(test)]
            visited_files: 1,
            #[cfg(test)]
            sidecar_loads,
        })
    }

    fn validate_contributing(
        mapped: Arc<MappedIndex>,
        index_root: PathBuf,
        scope_info: &ScopeInfo,
        canonical_paths: &[PathBuf],
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        if !scope_info.dir.starts_with(&index_root) {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        }
        let Some(scope_prefix) = relative_forward_slash(&index_root, &scope_info.dir) else {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        };
        let scope_file = if scope_info.is_file {
            let Some(file) = relative_forward_slash(&index_root, &scope_info.canonical) else {
                diag.fallback_reason = Some("out_of_scope");
                return None;
            };
            Some(file)
        } else {
            None
        };
        let index_path = store::index_path(&index_root);
        let (cached_meta, metadata_status) =
            match store::load_index_meta_cached_detailed(&index_path, &mapped) {
                Ok(cached) => (Some(cached), SidecarStatus::Valid),
                Err(status) => (None, status),
            };
        diag.metadata_status = Some(metadata_status);
        let sidecar_reason = (metadata_status != SidecarStatus::Valid)
            .then(|| store::metadata_sidecar_reason(metadata_status));
        let meta = cached_meta.as_ref().map(|cached| cached.meta.as_ref());
        let archived = mapped.archived_validated();
        let files_sorted = archived_files_sorted(archived);
        let unordered = (!files_sorted).then(|| unordered_file_ids(archived));
        #[cfg(test)]
        let mut visited_files = 0usize;
        for canonical in canonical_paths {
            let Some(rel) = relative_forward_slash(&index_root, canonical) else {
                continue;
            };
            if !file_in_scope(&scope_prefix, scope_file.as_deref(), &rel) {
                continue;
            }
            let Some(language) = LanguageId::from_path(canonical) else {
                continue;
            };
            let Some(file_id) = Self::lookup_file_id(archived, unordered.as_ref(), &rel) else {
                // Not indexed (unsupported, ignored, or added later): shaping
                // and diagnostics fall back to live parsing for this path.
                continue;
            };
            let Some(archived_file) = archived.files.as_slice().get(file_id as usize) else {
                diag.fallback_reason = Some("invalid_archive");
                return None;
            };
            if !direct_file_is_fresh(canonical, &rel, archived_file.hash.as_str(), language, meta) {
                diag.fallback_reason = Some("source_changed");
                return None;
            }
            #[cfg(test)]
            {
                visited_files += 1;
            }
        }
        diag.fallback_reason = if let Some(reason) = sidecar_reason {
            Some(reason)
        } else if mapped.stamp_status != SidecarStatus::Valid {
            Some(store::stamp_sidecar_reason(mapped.stamp_status))
        } else {
            None
        };
        #[cfg(test)]
        let sidecar_loads = cached_meta
            .as_ref()
            .is_some_and(|cached| cached.sidecar_load) as usize;
        Some(Self {
            mapped,
            index_root,
            scope_prefix,
            scope_file,
            unordered_file_ids: unordered,
            #[cfg(test)]
            visited_files,
            #[cfg(test)]
            sidecar_loads,
        })
    }

    fn validate_full(
        mapped: Arc<MappedIndex>,
        index_root: PathBuf,
        scope_info: &ScopeInfo,
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        let archived = mapped.archived_validated();
        let archived_files = archived.files.as_slice();
        let index_path = store::index_path(&index_root);
        let (cached_meta, metadata_status) =
            match store::load_index_meta_cached_detailed(&index_path, &mapped) {
                Ok(cached) => (Some(cached), SidecarStatus::Valid),
                Err(status) => (None, status),
            };
        diag.metadata_status = Some(metadata_status);
        let sidecar_reason = (metadata_status != SidecarStatus::Valid)
            .then(|| store::metadata_sidecar_reason(metadata_status));
        let meta = cached_meta.as_ref().map(|cached| cached.meta.as_ref());

        let Some(candidates) = build::collect_metadata_candidates(&index_root).ok() else {
            diag.fallback_reason = Some("source_unreadable");
            return None;
        };
        // Builders sort files by path. For an identical, metadata-confirmed
        // file set, validate in table order without allocating path maps.
        let files_sorted = archived_files_sorted(archived);
        let exact_metadata_match = files_sorted
            && candidates.len() == archived_files.len()
            && meta.is_some_and(|meta| {
                meta.files().len() == archived_files.len()
                    && candidates
                        .iter()
                        .zip(archived_files)
                        .all(|(candidate, file)| {
                            let path = file.path.as_str();
                            candidate.path == path
                                && meta.file(path).is_some_and(|entry| {
                                    entry.hash == file.hash.as_str()
                                        && entry.grammar.as_deref()
                                            == candidate.language.pack_digest()
                                        && entry.size == candidate.size
                                        && entry.mtime_ns != 0
                                        && entry.mtime_ns == candidate.mtime_ns
                                })
                        })
            });
        if !exact_metadata_match {
            if let Err(reason) = Self::validate_sources(&index_root, &candidates, archived, meta) {
                diag.fallback_reason = Some(reason);
                return None;
            }
        }

        if !scope_info.dir.starts_with(&index_root) {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        }
        let Some(scope_prefix) = relative_forward_slash(&index_root, &scope_info.dir) else {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        };
        let unordered = (!files_sorted).then(|| unordered_file_ids(archived));
        diag.fallback_reason = if let Some(reason) = sidecar_reason {
            Some(reason)
        } else if mapped.stamp_status != SidecarStatus::Valid {
            Some(store::stamp_sidecar_reason(mapped.stamp_status))
        } else {
            None
        };
        #[cfg(test)]
        let visited_files = candidates.len();
        #[cfg(test)]
        let sidecar_loads = cached_meta
            .as_ref()
            .is_some_and(|cached| cached.sidecar_load) as usize;
        Some(Self {
            mapped,
            index_root,
            scope_prefix,
            scope_file: None,
            unordered_file_ids: unordered,
            #[cfg(test)]
            visited_files,
            #[cfg(test)]
            sidecar_loads,
        })
    }

    // A changed file set, missing/invalid sidecar, or metadata mismatch needs
    // the full check. In particular, candidates omitted as binary/invalid text
    // can become valid, so they must still be read when their path is new.
    fn validate_sources(
        index_root: &Path,
        candidates: &[CandidateMeta],
        archived: &ArchivedIndex,
        meta: Option<&IndexMeta>,
    ) -> Result<(), &'static str> {
        let archived_files = archived.files.as_slice();
        if candidates.iter().any(|c| {
            c.language.pack_digest() != meta.and_then(|m| m.file(&c.path)?.grammar.as_deref())
        }) {
            return Err("source_metadata_changed");
        }
        let candidate_by_path: HashMap<&str, &CandidateMeta> = candidates
            .iter()
            .map(|candidate| (candidate.path.as_str(), candidate))
            .collect();
        let archived_by_path: HashMap<&str, &str> = archived_files
            .iter()
            .map(|file| (file.path.as_str(), file.hash.as_str()))
            .collect();
        if archived_by_path.len() != archived_files.len() {
            return Err("invalid_archive");
        }

        let meta_usable = meta.is_some_and(|meta| {
            meta.files().len() == archived_files.len()
                && archived_files.iter().all(|file| {
                    meta.file(file.path.as_str())
                        .is_some_and(|entry| entry.hash == file.hash.as_str())
                })
        });

        if meta_usable {
            let meta = meta.ok_or("metadata_sidecar_invalid")?;
            for file in archived_files {
                if crate::work::cancelled() {
                    return Err("cancelled");
                }
                let path = file.path.as_str();
                let candidate = candidate_by_path.get(path).ok_or("source_changed")?;
                let entry = meta.file(path).ok_or("source_metadata_changed")?;
                let metadata_matches = entry.size == candidate.size
                    && entry.mtime_ns != 0
                    && entry.mtime_ns == candidate.mtime_ns;
                if !metadata_matches {
                    let read = build::read_text_candidate(&index_root.join(path))
                        .ok_or("source_unreadable")?;
                    if read.hash != file.hash.as_str() {
                        return Err("source_changed");
                    }
                }
            }
            // Any new valid text source file means the index no longer
            // reflects the current workspace. Invalid/binary files are skipped
            // by both the index builder and this check.
            for candidate in candidates {
                if crate::work::cancelled() {
                    return Err("cancelled");
                }
                if archived_by_path.contains_key(candidate.path.as_str()) {
                    continue;
                }
                if build::read_text_candidate(&index_root.join(&candidate.path)).is_some() {
                    return Err("source_changed");
                }
            }
        } else {
            let stop = crate::work::stop_flag();
            let current: Vec<(String, String)> = candidates
                .par_iter()
                .filter_map(|candidate| {
                    if stop
                        .as_ref()
                        .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
                    {
                        return None;
                    }
                    let read = build::read_text_candidate(&index_root.join(&candidate.path))?;
                    Some((candidate.path.clone(), read.hash))
                })
                .collect();
            if stop
                .as_ref()
                .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
            {
                return Err("cancelled");
            }
            if current.len() != archived_files.len() {
                return Err("source_changed");
            }
            for (path, hash) in current {
                let archived_hash = archived_by_path
                    .get(path.as_str())
                    .ok_or("source_changed")?;
                if *archived_hash != hash.as_str() {
                    return Err("source_changed");
                }
            }
        }

        Ok(())
    }

    fn lookup_file_id(
        archived: &ArchivedIndex,
        unordered_file_ids: Option<&HashMap<String, u32>>,
        index_rel: &str,
    ) -> Option<u32> {
        if let Some(file_ids) = unordered_file_ids {
            return file_ids.get(index_rel).copied();
        }
        let id = archived
            .files
            .as_slice()
            .binary_search_by(|file| file.path.as_str().cmp(index_rel))
            .ok()?;
        u32::try_from(id).ok()
    }

    pub(crate) fn archived(&self) -> &ArchivedIndex {
        self.mapped.archived_validated()
    }

    pub(crate) fn index_root(&self) -> &Path {
        &self.index_root
    }

    pub(crate) fn scope_prefix(&self) -> &str {
        &self.scope_prefix
    }

    pub(crate) fn scope_file(&self) -> Option<&str> {
        self.scope_file.as_deref()
    }

    pub(crate) fn file_id(&self, index_rel: &str) -> Option<u32> {
        Self::lookup_file_id(self.archived(), self.unordered_file_ids.as_ref(), index_rel)
    }

    pub(crate) fn contains_file(&self, index_rel: &str) -> bool {
        self.file_id(index_rel).is_some()
    }

    /// True when an index-relative path belongs to the requested scope.
    pub(crate) fn file_in_scope(&self, index_rel: &str) -> bool {
        if let Some(file) = &self.scope_file {
            return index_rel == file;
        }
        if self.scope_prefix.is_empty() {
            return true;
        }
        index_rel == self.scope_prefix
            || index_rel
                .strip_prefix(&self.scope_prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Convert a canonical filesystem path into an index-relative path when it
    /// is inside both the index root and this scope.
    pub(crate) fn rel_path_for_canonical(&self, canonical: &Path) -> Option<String> {
        let rel = relative_forward_slash(&self.index_root, canonical)?;
        self.file_in_scope(&rel).then_some(rel)
    }

    /// Convert a canonical filesystem path into an index-relative path when it
    /// resolves to an archived file in this scope.
    pub(crate) fn indexed_rel_for_canonical(&self, canonical: &Path) -> Option<String> {
        let rel = self.rel_path_for_canonical(canonical)?;
        self.contains_file(&rel).then_some(rel)
    }

    /// Render the disk path a normal directory walk would have produced for an
    /// indexed file, relative to the originally requested scope path.
    pub(crate) fn disk_path(&self, request_root: &Path, index_rel: &str) -> PathBuf {
        if self.scope_file.as_deref() == Some(index_rel) {
            return clean_path(request_root);
        }
        let rel = if self.scope_prefix.is_empty() || index_rel == self.scope_prefix {
            index_rel
        } else {
            index_rel
                .strip_prefix(&self.scope_prefix)
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(index_rel)
        };
        let mut joined = request_root.to_path_buf();
        for part in rel.split('/') {
            if !part.is_empty() {
                joined.push(part);
            }
        }
        clean_path(&joined)
    }

    pub(crate) fn display_path(&self, request_root: &Path, index_rel: &str) -> String {
        self.disk_path(request_root, index_rel)
            .to_string_lossy()
            .into_owned()
    }

    /// Read and validate the source bytes for an indexed file.
    pub(crate) fn read_source(&self, index_rel: &str) -> Option<String> {
        build::read_text_candidate(&self.index_root.join(index_rel)).map(|read| read.source)
    }
}

/// True when `mapped` is still fresh relative to the current workspace at
/// `root`. Used to annotate impact results with graph freshness without
/// changing the archived mapping itself.
pub(crate) fn mapped_is_fresh(root: &Path, mapped: &Arc<MappedIndex>) -> bool {
    let Some(canonical) = fs::canonicalize(root).ok() else {
        return false;
    };
    let Ok(metadata) = fs::metadata(&canonical) else {
        return false;
    };
    if !metadata.is_dir() {
        return false;
    }
    let scope_info = ScopeInfo {
        canonical: canonical.clone(),
        is_file: false,
        dir: canonical.clone(),
    };
    let mut diag = OpenDiagnostics::default();
    FreshIndex::validate_full(Arc::clone(mapped), canonical, &scope_info, &mut diag).is_some()
}

/// A loaded index bound to a directory scope, without validating the current
/// tree.
///
/// Callers that already walk the tree and can confirm freshness per file
/// (such as `map`) use this to skip the whole-repository validation walk that
/// [`FreshIndex::open`] performs. A file whose metadata does not match the
/// sidecar is simply treated as unindexed and re-read from disk.
pub(crate) struct LoadedIndex {
    mapped: Arc<MappedIndex>,
    scope_prefix: String,
    meta: Arc<IndexMeta>,
    file_ids: HashMap<String, u32>,
    symbol_ranges: Vec<Range<usize>>,
    import_ranges: Vec<Range<usize>>,
}

impl LoadedIndex {
    pub(crate) fn open_detailed(
        scope: &Path,
        provider: Option<&dyn WarmIndexProvider>,
    ) -> (Option<Self>, OpenDiagnostics) {
        let started = Instant::now();
        let mut diag = OpenDiagnostics::default();
        let loaded = Self::open_inner(scope, provider, &mut diag);
        if let Some(index) = &loaded {
            diag.index_used = true;
            diag.generation = Some(index.generation());
        }
        diag.open_ms = elapsed_ms(started);
        (loaded, diag)
    }

    fn open_inner(
        scope: &Path,
        provider: Option<&dyn WarmIndexProvider>,
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        let Some(canonical_scope) = fs::canonicalize(scope).ok() else {
            diag.fallback_reason = Some("source_unreadable");
            return None;
        };
        let Some(metadata) = fs::metadata(&canonical_scope).ok() else {
            diag.fallback_reason = Some("source_unreadable");
            return None;
        };
        if !metadata.is_dir() {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        }

        let mut roots: Vec<PathBuf> = Vec::new();
        push_candidate_root(&mut roots, canonical_scope.clone());
        if let Some(cwd) = std::env::current_dir()
            .ok()
            .and_then(|cwd| fs::canonicalize(cwd).ok())
        {
            if canonical_scope.starts_with(&cwd) {
                push_candidate_root(&mut roots, cwd);
            }
        }
        if let Some(ancestor) = canonical_scope.ancestors().skip(1).find(|ancestor| {
            store::index_path(ancestor).is_file() && !roots.iter().any(|root| root == *ancestor)
        }) {
            push_candidate_root(&mut roots, ancestor.to_path_buf());
        }

        for root in roots {
            let index_path = store::index_path(&root);
            // `LoadedIndex` relies on the metadata sidecar for per-file
            // freshness checks, so skip indexes that cannot provide one before
            // paying to map and validate a potentially large index file.
            if !index_path.is_file() {
                if diag.fallback_reason.is_none() {
                    diag.fallback_reason = Some("index_missing");
                }
                continue;
            }
            diag.generation = None;
            diag.stamp_status = None;
            diag.metadata_status = None;
            diag.fallback_reason = None;
            if !store::index_meta_path(&index_path).is_file() {
                diag.metadata_status = Some(SidecarStatus::Missing);
                diag.fallback_reason = Some("metadata_sidecar_missing");
                continue;
            }
            let mapped = match provider.map(|provider| provider.load_index(&root)) {
                Some(ProviderIndex::Loaded(mapped)) => mapped,
                Some(ProviderIndex::Unavailable) => {
                    diag.fallback_reason = Some("index_unavailable");
                    continue;
                }
                Some(ProviderIndex::NotOwned) | None => match store::load_index(&index_path) {
                    Ok(mapped) => Arc::new(mapped),
                    Err(err) => {
                        diag.fallback_reason = Some(store_error_reason(&err));
                        continue;
                    }
                },
            };
            record_generation(diag, &mapped);
            if let Some(loaded) = Self::from_mapped(mapped, root, &canonical_scope, diag) {
                return Some(loaded);
            }
        }
        None
    }

    fn generation(&self) -> String {
        store::hex_digest(self.mapped.digest())
    }

    fn from_mapped(
        mapped: Arc<MappedIndex>,
        index_root: PathBuf,
        scope_dir: &Path,
        diag: &mut OpenDiagnostics,
    ) -> Option<Self> {
        if !scope_dir.starts_with(&index_root) {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        }
        let Some(scope_prefix) = relative_forward_slash(&index_root, scope_dir) else {
            diag.fallback_reason = Some("out_of_scope");
            return None;
        };
        let index_path = store::index_path(&index_root);
        let meta = match store::load_index_meta_cached_detailed(&index_path, &mapped) {
            Ok(cached) => {
                diag.metadata_status = Some(SidecarStatus::Valid);
                cached.meta
            }
            Err(status) => {
                diag.metadata_status = Some(status);
                diag.fallback_reason = Some(store::metadata_sidecar_reason(status));
                return None;
            }
        };
        let archived = mapped.archived_validated();
        let files = archived.files.as_slice();
        let file_count = files.len();
        let mut file_ids = HashMap::with_capacity(file_count);
        for (file_id, file) in files.iter().enumerate() {
            let Some(file_id) = u32::try_from(file_id).ok() else {
                diag.fallback_reason = Some("invalid_archive");
                return None;
            };
            file_ids.insert(file.path.as_str().to_string(), file_id);
        }
        let symbols = archived.symbols.as_slice();
        let Some(symbol_ranges) = contiguous_file_ranges(symbols, file_count, |symbol| {
            symbol.file_id.to_native() as usize
        }) else {
            diag.fallback_reason = Some("invalid_archive");
            return None;
        };
        let imports = archived.imports.as_slice();
        let Some(import_ranges) = contiguous_file_ranges(imports, file_count, |import| {
            import.file_id.to_native() as usize
        }) else {
            diag.fallback_reason = Some("invalid_archive");
            return None;
        };
        diag.fallback_reason = (mapped.stamp_status != SidecarStatus::Valid)
            .then(|| store::stamp_sidecar_reason(mapped.stamp_status));
        Some(Self {
            mapped,
            scope_prefix,
            meta,
            file_ids,
            symbol_ranges,
            import_ranges,
        })
    }

    pub(crate) fn archived(&self) -> &ArchivedIndex {
        self.mapped.archived_validated()
    }

    pub(crate) fn scope_prefix(&self) -> &str {
        &self.scope_prefix
    }

    /// Resolve a file to its archived file ID when its recorded size, mtime,
    /// and hash all match the index.
    pub(crate) fn fresh_file(&self, index_rel: &str, size: u64, mtime_ns: u64) -> Option<usize> {
        let file_id = *self.file_ids.get(index_rel)? as usize;
        let entry = self.meta.file(index_rel)?;
        if entry.grammar.is_some()
            && crate::lang::resolve(Path::new(index_rel)).ok()??.digest
                != *entry.grammar.as_ref()?
        {
            return None;
        }
        if entry.size != size || entry.mtime_ns == 0 || entry.mtime_ns != mtime_ns {
            return None;
        }
        let archived = self.mapped.archived_validated();
        let file = archived.files.as_slice().get(file_id)?;
        if file.hash.as_str() != entry.hash {
            return None;
        }
        Some(file_id)
    }

    pub(crate) fn symbols_for(&self, file_id: usize) -> Option<&[ArchivedSymbolEntry]> {
        let range = self.symbol_ranges.get(file_id)?.clone();
        self.archived().symbols.as_slice().get(range)
    }

    pub(crate) fn imports_for(&self, file_id: usize) -> Option<&[ArchivedImportEntry]> {
        let range = self.import_ranges.get(file_id)?.clone();
        self.archived().imports.as_slice().get(range)
    }
}

fn contiguous_file_ranges<T>(
    entries: &[T],
    file_count: usize,
    file_id: impl Fn(&T) -> usize,
) -> Option<Vec<Range<usize>>> {
    let mut counts = vec![0usize; file_count];
    for entry in entries {
        *counts.get_mut(file_id(entry))? += 1;
    }
    let mut offsets = Vec::with_capacity(file_count + 1);
    offsets.push(0usize);
    for count in &counts {
        offsets.push(offsets.last().copied()?.checked_add(*count)?);
    }
    let ranges: Vec<Range<usize>> = (0..file_count)
        .map(|id| offsets[id]..offsets[id + 1])
        .collect();
    for (position, entry) in entries.iter().enumerate() {
        let range = ranges.get(file_id(entry))?;
        if position < range.start || position >= range.end {
            return None;
        }
    }
    Some(ranges)
}

fn push_candidate_root(roots: &mut Vec<PathBuf>, root: PathBuf) {
    if !roots.iter().any(|existing| existing == &root) {
        roots.push(root);
    }
}

pub(crate) fn relative_forward_slash(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    if parts.is_empty() {
        Some(String::new())
    } else {
        Some(parts.join("/"))
    }
}

fn clean_path(path: &Path) -> PathBuf {
    match path.strip_prefix(".") {
        Ok(stripped) if !stripped.as_os_str().is_empty() => stripped.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

/// Convert an archived symbol kind string into its `'static` counterpart.
pub(crate) fn static_symbol_kind(kind: &str) -> Option<&'static str> {
    if !SUPPORTED_SYMBOL_KINDS.contains(&kind) {
        return None;
    }
    match kind {
        "function" => Some("function"),
        "method" => Some("method"),
        "class" => Some("class"),
        "struct" => Some("struct"),
        "enum" => Some("enum"),
        "trait" => Some("trait"),
        "interface" => Some("interface"),
        "impl" => Some("impl"),
        _ => None,
    }
}

/// Build a tree-sitter-compatible symbol from archived metadata.
pub(crate) fn syntax_symbol(
    kind: &'static str,
    name: Option<String>,
    signature: String,
    start_line: usize,
    end_line: usize,
    order_hint: usize,
) -> Symbol {
    Symbol {
        kind,
        name,
        signature: Signature {
            text: signature,
            line: start_line,
            start_byte: order_hint,
            end_byte: order_hint,
        },
        span: LineSpan::new(start_line, end_line),
        start_byte: order_hint,
        end_byte: order_hint,
    }
}

/// Slice a declaration body out of source using its 1-indexed line span,
/// matching tree-sitter `symbol.text(source)` normalization: drop the first
/// line's indentation, preserve inner indentation, and trim trailing
/// whitespace. Returns `None` when the span is outside the source.
pub(crate) fn slice_symbol_body(
    source: &str,
    start_line: usize,
    end_line: usize,
) -> Option<String> {
    if start_line == 0 || end_line < start_line {
        return None;
    }
    let mut lines = Vec::with_capacity(end_line - start_line + 1);
    let mut count = 0usize;
    for line in source.lines() {
        count += 1;
        if count >= start_line && count <= end_line {
            lines.push(line);
            if count == end_line {
                break;
            }
        }
    }
    if count < end_line {
        return None;
    }
    if let Some(first) = lines.first_mut() {
        *first = first.trim_start();
    }
    Some(lines.join("\n").trim_end().to_string())
}

/// Number of resolved callers for an archived symbol ID.
pub(crate) fn caller_count(index: &ArchivedIndex, symbol_id: usize) -> usize {
    let offsets = index.caller_offsets.as_slice();
    let (Some(start), Some(end)) = (offsets.get(symbol_id), offsets.get(symbol_id + 1)) else {
        return 0;
    };
    let start = start.to_native() as usize;
    let end = end.to_native() as usize;
    end.saturating_sub(start)
}

/// Collect unique hit paths while preserving their shared handles.
pub(crate) fn unique_hit_paths(hits: &[crate::search::searcher::SearchHit]) -> Vec<HitPath> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for hit in hits {
        let path = match hit {
            crate::search::searcher::SearchHit::Line { path, .. }
            | crate::search::searcher::SearchHit::ShapedLine { path, .. } => path,
            _ => continue,
        };
        if seen.insert(path.clone()) {
            paths.push(path.clone());
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{map, sym};
    use crate::index::build::build_index;
    use crate::mcp::cache::IndexCache;
    use crate::search::searcher::SearchHit;
    use crate::search::shape;
    use crate::tools::edit::apply_edits_with_provider;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ripseek-reuse-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).expect("create temp src");
        root
    }

    fn write_project(root: &Path) {
        fs::write(root.join(".gitignore"), "ignored.rs\n").expect("write gitignore");
        fs::write(
            root.join("src/lib.rs"),
            "pub fn helper() -> i32 {\n    let value = 1;\n    value\n}\n\npub fn caller() -> i32 {\n    helper()\n}\n",
        )
        .expect("write lib.rs");
        fs::write(root.join("ignored.rs"), "pub fn ignored_symbol() {}\n")
            .expect("write ignored.rs");
        fs::write(root.join("src/blob.rs"), [0u8, 1, 2, 3]).expect("write binary source");
        fs::write(root.join("notes.txt"), "not indexed\n").expect("write notes");
    }

    fn build(root: &Path) {
        let summary = build_index(root, false).expect("build index");
        assert_eq!(summary.files_total, 1, "{summary:?}");
    }

    struct CountingProvider {
        mapped: Arc<MappedIndex>,
        calls: AtomicUsize,
    }

    impl CountingProvider {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl WarmIndexProvider for CountingProvider {
        fn load_index(&self, _root: &Path) -> ProviderIndex {
            self.calls.fetch_add(1, Ordering::SeqCst);
            ProviderIndex::Loaded(Arc::clone(&self.mapped))
        }
    }

    #[test]
    fn fresh_index_validates_scopes_and_rejects_stale_and_corrupt_indexes() {
        let root = temp_root("validate");
        write_project(&root);
        assert!(FreshIndex::open(&root, None).is_none());

        build(&root);
        {
            let fresh = FreshIndex::open(&root, None).expect("fresh root index");
            let canonical_root = fs::canonicalize(&root).expect("canonical root");
            assert_eq!(fresh.index_root(), canonical_root.as_path());
            assert_eq!(fresh.scope_prefix(), "");
            assert!(fresh.contains_file("src/lib.rs"));
            assert!(!fresh.contains_file("ignored.rs"));
            assert!(!fresh.contains_file("src/blob.rs"));
        }
        {
            let fresh = FreshIndex::open(&root.join("src"), None).expect("subdir scope");
            assert_eq!(fresh.scope_prefix(), "src");
            assert!(fresh.file_in_scope("src/lib.rs"));
            assert!(!fresh.file_in_scope("other/lib.rs"));
        }
        {
            let fresh = FreshIndex::open(&root.join("src/lib.rs"), None).expect("file scope");
            assert_eq!(fresh.scope_file(), Some("src/lib.rs"));
            assert!(fresh.file_in_scope("src/lib.rs"));
            assert!(!fresh.file_in_scope("src/blob.rs"));
        }
        // A file excluded from the index must not widen to its parent scope.
        assert!(FreshIndex::open(&root.join("ignored.rs"), None).is_none());

        // A new indexed candidate makes the index stale.
        fs::write(root.join("src/new.rs"), "pub fn new_symbol() {}\n").unwrap();
        assert!(FreshIndex::open(&root, None).is_none());
        fs::remove_file(root.join("src/new.rs")).unwrap();
        assert!(FreshIndex::open(&root, None).is_some());

        // A modified indexed file makes the index stale.
        fs::write(root.join("src/lib.rs"), "pub fn replacement() {}\n").unwrap();
        assert!(FreshIndex::open(&root, None).is_none());

        // A corrupt index is rejected without panicking.
        fs::write(store::index_path(&root), b"not an index").unwrap();
        assert!(FreshIndex::open(&root, None).is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn warm_mapping_rechecks_additions_modifications_and_deletions() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("lib.rs");
        fs::write(&source, "pub fn original() {}\n").unwrap();
        build(root.path());
        let root = fs::canonicalize(root.path()).unwrap();
        let cache = IndexCache::new(root.clone());
        let open = || FreshIndex::open(&root, Some(&cache));

        let warm = open().expect("validate and warm the mapping");
        assert!(warm.unordered_file_ids.is_none());
        assert_eq!(warm.file_id("lib.rs"), Some(0));
        let again = open().unwrap();
        assert!(Arc::ptr_eq(&warm.mapped, &again.mapped));

        let added = root.join("extra.rs");
        fs::write(&added, "pub fn added() {}\n").unwrap();
        assert!(open().is_none(), "addition must invalidate freshness");
        fs::remove_file(added).unwrap();
        assert!(open().is_some());

        fs::write(&source, "pub fn replacement_with_different_size() {}\n").unwrap();
        assert!(open().is_none(), "change must invalidate freshness");
        fs::write(&source, "pub fn original() {}\n").unwrap();
        assert!(open().is_some(), "identical bytes remain valid");
        fs::remove_file(source).unwrap();
        assert!(open().is_none(), "deletion must invalidate freshness");
    }

    #[test]
    fn warm_provider_populates_mcp_cache_and_tools_consult_it() {
        let root = temp_root("provider");
        write_project(&root);
        build(&root);
        let canonical_root = fs::canonicalize(&root).expect("canonical root");

        {
            let cache = IndexCache::new(canonical_root.clone());
            assert!(cache.get_warm().is_none());
            {
                let fresh = FreshIndex::open(&canonical_root, Some(&cache))
                    .expect("fresh index via warm provider");
                assert!(fresh.contains_file("src/lib.rs"));
            }
            assert!(
                cache.get_warm().is_some(),
                "FreshIndex must load through the warm provider"
            );
        }

        let mapped = Arc::new(
            store::load_index(&store::index_path(&canonical_root)).expect("load mapped index"),
        );
        let provider = CountingProvider {
            mapped,
            calls: AtomicUsize::new(0),
        };

        let rendered =
            sym::sym_text_with_provider(&canonical_root, "helper", true, true, Some(&provider))
                .expect("indexed sym");
        assert!(provider.calls() >= 1, "sym must consult the provider");
        assert!(rendered.contains("\"name\":\"helper\""), "{rendered}");
        assert!(!rendered.contains("\"body\""), "{rendered}");

        let before = provider.calls();
        let mapped_text = map::map_text_with_provider(
            &canonical_root,
            100,
            MAX_INDEX_BYTES,
            1,
            true,
            Some(&provider),
        )
        .expect("indexed map");
        assert!(provider.calls() > before, "map must consult the provider");
        assert!(mapped_text.contains("\"symbols_total\""), "{mapped_text}");
        assert!(mapped_text.contains("\"symbols_omitted\""), "{mapped_text}");

        let hit_path = canonical_root.join("src/lib.rs");
        let hits = vec![SearchHit::Line {
            path: hit_path.into(),
            line_num: 2,
            text: "    let value = 1;".to_string(),
            match_offset: Some(8),
            is_context: false,
        }];
        let before = provider.calls();
        let shaped = shape::shape_hits_with_index(
            hits,
            std::slice::from_ref(&canonical_root),
            Some(&provider),
        );
        assert!(provider.calls() > before, "shape must consult the provider");
        match &shaped[0] {
            SearchHit::ShapedLine {
                symbol: Some(symbol),
                ..
            } => {
                assert_eq!(symbol.kind, "function");
                assert_eq!(symbol.name.as_deref(), Some("helper"));
                assert_eq!(symbol.span.start, 1);
                assert_eq!(symbol.span.end, 4);
            }
            other => panic!("expected shaped symbol, got {other:?}"),
        }

        let payload =
            r#"[{"file":"src/lib.rs","search":"let value = 1;","replace":"let value = 2;"}]"#;
        let before = provider.calls();
        let outcome =
            apply_edits_with_provider(&canonical_root, payload, true, false, Some(&provider))
                .expect("indexed edit");
        assert!(provider.calls() > before, "edit must consult the provider");
        assert!(
            outcome
                .warnings
                .iter()
                .any(|warning| warning.contains("public API symbol 'helper' with 1 caller(s)")),
            "{:?}",
            outcome.warnings
        );
        assert!(
            outcome.diff.contains("+    let value = 2;"),
            "{}",
            outcome.diff
        );

        drop(provider);
        let _ = fs::remove_dir_all(&canonical_root);
    }

    #[test]
    fn explicit_file_scope_stays_narrow_and_caches_sidecars() {
        let root = temp_root("explicit-narrow");
        write_project(&root);
        build(&root);
        let file = root.join("src/lib.rs");

        let first = FreshIndex::open(&file, None).expect("fresh explicit file");
        assert_eq!(first.visited_files, 1);
        assert_eq!(first.sidecar_loads, 1);

        let second = FreshIndex::open(&file, None).expect("fresh explicit file again");
        assert_eq!(second.visited_files, 1);
        assert_eq!(
            second.sidecar_loads, 0,
            "sidecar must stay cached per archive generation"
        );

        for index in 0..8 {
            fs::write(
                root.join(format!("src/unrelated{index}.rs")),
                format!("pub fn unrelated{index}() {{}}\n"),
            )
            .expect("write unrelated source");
        }
        let after_additions =
            FreshIndex::open(&file, None).expect("unrelated additions keep explicit scope usable");
        assert_eq!(after_additions.visited_files, 1);
        assert_eq!(after_additions.sidecar_loads, 0);

        // Directory-scoped discovery still notices newly added source files.
        assert!(FreshIndex::open(&root, None).is_none());

        // Changing the explicitly requested file invalidates it immediately.
        fs::write(&file, "pub fn replacement() {}\n").expect("update requested file");
        assert!(FreshIndex::open(&file, None).is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn contributing_path_validation_checks_only_relevant_files() {
        let root = temp_root("contributing");
        write_project(&root);
        build(&root);
        let file = root.join("src/lib.rs");

        let first = FreshIndex::open_for_paths(&root, std::slice::from_ref(&file), None)
            .expect("fresh contributing path");
        assert_eq!(first.visited_files, 1);
        assert_eq!(first.sidecar_loads, 1);

        fs::write(root.join("src/other.rs"), "pub fn other() {}\n").expect("write unrelated file");
        let second = FreshIndex::open_for_paths(&root, std::slice::from_ref(&file), None)
            .expect("unrelated addition must not invalidate contributing path");
        assert_eq!(second.visited_files, 1);
        assert_eq!(second.sidecar_loads, 0);

        // A changed contributing file rejects the index, while a path that is
        // not in the archive (such as an ignored file parsed via --no-ignore)
        // simply falls back to live parsing for that path.
        fs::write(&file, "pub fn changed() {}\n").expect("update contributing file");
        assert!(FreshIndex::open_for_paths(&root, std::slice::from_ref(&file), None).is_none());
        assert!(FreshIndex::open_for_paths(&root, &[root.join("ignored.rs")], None).is_some());

        let _ = fs::remove_dir_all(&root);
    }
}
