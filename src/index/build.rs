//! Incremental index builder and freshness checker.
//!
//! Candidate files are discovered with the same ignore semantics as the rest
//! of ripseek: `.gitignore`/`.git` excludes apply, hidden entries are skipped,
//! hard-skip directories are excluded, and only supported source files up to
//! 2 MiB that look like UTF-8 text (no NUL bytes) are indexed.

use crate::ast::syntax::LanguageId;
use crate::index::extract::{self, ExtractedImport, ExtractedSymbol};
use crate::index::schema::{FileEntry, ImportEntry, Index, SymbolEntry, SCHEMA_VERSION};
use crate::index::store;
use crate::tools::hash;
use ignore::{DirEntry, WalkBuilder};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path};
use std::time::Instant;
use tree_sitter::Parser;

/// Maximum indexed source file size (2 MiB). Larger files are skipped.
pub const MAX_INDEX_FILE_BYTES: u64 = 2 * 1024 * 1024;

const HARD_SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "build",
    ".gradle",
    ".ripseek",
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

struct Candidate {
    path: String,
    language: LanguageId,
    hash: String,
    source: String,
}

struct FileStub {
    file: FileEntry,
    symbols: Vec<ExtractedSymbol>,
    imports: Vec<ExtractedImport>,
}

struct ExistingCache {
    index: Index,
    file_by_path: HashMap<String, usize>,
    symbols_by_file: Vec<Vec<usize>>,
    imports_by_file: Vec<Vec<usize>>,
}

impl ExistingCache {
    fn new(index: Index) -> Self {
        let mut file_by_path = HashMap::with_capacity(index.files.len());
        for (file_id, file) in index.files.iter().enumerate() {
            file_by_path.insert(file.path.clone(), file_id);
        }
        let mut symbols_by_file = vec![Vec::new(); index.files.len()];
        for (symbol_id, symbol) in index.symbols.iter().enumerate() {
            if let Some(list) = symbols_by_file.get_mut(symbol.file_id as usize) {
                list.push(symbol_id);
            }
        }
        let mut imports_by_file = vec![Vec::new(); index.files.len()];
        for (import_id, import) in index.imports.iter().enumerate() {
            if let Some(list) = imports_by_file.get_mut(import.file_id as usize) {
                list.push(import_id);
            }
        }
        Self {
            index,
            file_by_path,
            symbols_by_file,
            imports_by_file,
        }
    }

    fn stub_for(
        &self,
        old_file_id: usize,
        candidate: &Candidate,
        line_count: u32,
    ) -> Option<FileStub> {
        let old_file = self.index.files.get(old_file_id)?;
        if old_file.hash != candidate.hash {
            return None;
        }

        let symbol_ids = self.symbols_by_file.get(old_file_id)?;
        let mut symbols = Vec::with_capacity(symbol_ids.len());
        for &symbol_id in symbol_ids {
            let symbol = self.index.symbols.get(symbol_id)?;
            let start = *self.index.raw_call_offsets.get(symbol_id)? as usize;
            let end = *self.index.raw_call_offsets.get(symbol_id + 1)? as usize;
            let raw_calls = self.index.raw_call_names.get(start..end)?.to_vec();
            symbols.push(ExtractedSymbol {
                kind: symbol.kind.clone(),
                name: symbol.name.clone(),
                signature: symbol.signature.clone(),
                start_line: symbol.start_line,
                end_line: symbol.end_line,
                raw_calls,
            });
        }

        let import_ids = self.imports_by_file.get(old_file_id)?;
        let mut imports = Vec::with_capacity(import_ids.len());
        for &import_id in import_ids {
            let import = self.index.imports.get(import_id)?;
            imports.push(ExtractedImport {
                line: import.line,
                signature: import.signature.clone(),
            });
        }

        Some(FileStub {
            file: FileEntry {
                path: candidate.path.clone(),
                language: candidate.language.name().to_string(),
                line_count,
                hash: candidate.hash.clone(),
            },
            symbols,
            imports,
        })
    }
}

/// Build (or incrementally update) `.ripseek/index.bin` under `root`.
pub fn build_index(root: &Path, rebuild: bool) -> Result<BuildSummary, String> {
    validate_root(root)?;
    let started = Instant::now();
    let candidates = collect_candidates(root)?;
    let cache = if rebuild {
        None
    } else {
        load_existing_cache(root)
    };
    let full_rebuild = cache.is_none();
    let mut parser = Parser::new();

    let mut files_added = 0usize;
    let mut files_modified = 0usize;
    let mut files_reused = 0usize;
    let mut stubs = Vec::with_capacity(candidates.len());

    for candidate in &candidates {
        let line_count = extract::count_lines(&candidate.source);
        let existing_file_id = cache
            .as_ref()
            .and_then(|cache| cache.file_by_path.get(&candidate.path).copied());
        let reused = existing_file_id.and_then(|old_file_id| {
            cache
                .as_ref()
                .and_then(|cache| cache.stub_for(old_file_id, candidate, line_count))
        });

        let stub = match reused {
            Some(stub) => {
                files_reused += 1;
                stub
            }
            None => {
                if cache.is_some() {
                    if existing_file_id.is_some() {
                        files_modified += 1;
                    } else {
                        files_added += 1;
                    }
                } else {
                    files_added += 1;
                }
                let extracted =
                    extract::extract_file(&candidate.source, candidate.language, &mut parser);
                FileStub {
                    file: FileEntry {
                        path: candidate.path.clone(),
                        language: extracted.language,
                        line_count: extracted.line_count,
                        hash: candidate.hash.clone(),
                    },
                    symbols: extracted.symbols,
                    imports: extracted.imports,
                }
            }
        };
        stubs.push(stub);
    }

    let files_removed = match cache.as_ref() {
        Some(cache) => {
            let current_paths: HashSet<&str> = candidates
                .iter()
                .map(|candidate| candidate.path.as_str())
                .collect();
            cache
                .index
                .files
                .iter()
                .filter(|file| !current_paths.contains(file.path.as_str()))
                .count()
        }
        None => 0,
    };

    let mut files = Vec::with_capacity(stubs.len());
    let mut symbols = Vec::new();
    let mut imports = Vec::new();
    let mut raw_call_offsets = vec![0u32];
    let mut raw_call_names = Vec::new();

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

    let mut index = Index::new(files, symbols, imports, raw_call_offsets, raw_call_names);
    index.rebuild_edges()?;
    let index_size = store::save_index(root, &index).map_err(|err| err.to_string())?;
    let files_indexed = files_added + files_modified;

    Ok(BuildSummary {
        files_indexed,
        files_reused,
        files_removed,
        files_total: candidates.len(),
        files_added,
        files_modified,
        symbols: index.symbols.len(),
        imports: index.imports.len(),
        edges: index.edge_count(),
        index_size,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        schema_version: SCHEMA_VERSION,
        rebuilt: full_rebuild,
    })
}

/// Inspect an existing index without rebuilding it.
pub fn stats_index(root: &Path) -> Result<StatsSummary, String> {
    let mapped = store::load_index(&store::index_path(root)).map_err(|err| err.to_string())?;
    let archived = mapped.archived().map_err(|err| err.to_string())?;
    Ok(StatsSummary {
        files: archived.file_count(),
        symbols: archived.symbol_count(),
        imports: archived.import_count(),
        raw_calls: archived.raw_call_count(),
        edges: archived.edge_count(),
        schema_version: mapped.schema_version(),
        index_size: mapped.disk_size(),
    })
}

/// Check whether the existing index matches current file hashes without
/// writing anything.
pub fn check_index(root: &Path) -> Result<CheckSummary, String> {
    validate_root(root)?;
    let candidates = collect_candidates(root)?;
    let files_total = candidates.len();
    let path = store::index_path(root);
    let mapped = match store::load_index(&path) {
        Ok(mapped) => mapped,
        Err(store::StoreError::Missing(_)) => {
            return Ok(CheckSummary {
                status: CheckStatus::Missing,
                added: files_total,
                modified: 0,
                removed: 0,
                files_total,
                schema_version: None,
                index_size: 0,
                message: None,
            });
        }
        Err(err) => {
            let index_size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            return Ok(CheckSummary {
                status: CheckStatus::Corrupt,
                added: files_total,
                modified: 0,
                removed: 0,
                files_total,
                schema_version: None,
                index_size,
                message: Some(err.to_string()),
            });
        }
    };

    let schema_version = mapped.schema_version();
    let index_size = mapped.disk_size();
    let old_index = match mapped.to_owned_index() {
        Ok(index) => index,
        Err(err) => {
            return Ok(CheckSummary {
                status: CheckStatus::Corrupt,
                added: files_total,
                modified: 0,
                removed: 0,
                files_total,
                schema_version: None,
                index_size,
                message: Some(err.to_string()),
            });
        }
    };

    let old_hashes: HashMap<&str, &str> = old_index
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.hash.as_str()))
        .collect();
    let mut current_paths = HashSet::with_capacity(candidates.len());
    let mut added = 0usize;
    let mut modified = 0usize;
    for candidate in &candidates {
        current_paths.insert(candidate.path.as_str());
        match old_hashes.get(candidate.path.as_str()) {
            None => added += 1,
            Some(old_hash) if *old_hash != candidate.hash => modified += 1,
            Some(_) => {}
        }
    }
    let removed = old_hashes
        .keys()
        .filter(|path| !current_paths.contains(**path))
        .count();
    let status = if added == 0 && modified == 0 && removed == 0 {
        CheckStatus::Fresh
    } else {
        CheckStatus::Stale
    };

    Ok(CheckSummary {
        status,
        added,
        modified,
        removed,
        files_total,
        schema_version: Some(schema_version),
        index_size,
        message: None,
    })
}

fn load_existing_cache(root: &Path) -> Option<ExistingCache> {
    let mapped = store::load_index(&store::index_path(root)).ok()?;
    let index = mapped.to_owned_index().ok()?;
    Some(ExistingCache::new(index))
}

fn collect_candidates(root: &Path) -> Result<Vec<Candidate>, String> {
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

    let mut candidates = Vec::new();
    for entry in builder.build() {
        let Ok(entry) = entry else {
            continue;
        };
        if !entry
            .file_type()
            .is_some_and(|file_type| file_type.is_file())
        {
            continue;
        }
        let Some(language) = LanguageId::from_path(entry.path()) else {
            continue;
        };
        let Some(path) = relative_index_path(root, canonical_root.as_deref(), entry.path()) else {
            continue;
        };
        let Some((source, hash)) = read_text_candidate(entry.path()) else {
            continue;
        };
        candidates.push(Candidate {
            path,
            language,
            hash,
            source,
        });
    }
    candidates.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(candidates)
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

fn read_text_candidate(path: &Path) -> Option<(String, String)> {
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
    let hash = hash::hash_bytes(&bytes);
    let source = String::from_utf8(bytes).ok()?;
    Some((source, hash))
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
}
