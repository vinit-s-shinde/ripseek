//! Warm in-memory cache for `.ripseek/index.bin`.
//!
//! The mmap is loaded and validated once per canonical workspace root. Each
//! lookup first checks the index file metadata (length + modification time)
//! under a shared read lock; only a missing, changed, or failed cache entry
//! falls back to loading outside the lock. Loads race-check the file metadata
//! before and after mapping so a concurrently rebuilt index is never cached
//! under a stale stamp.

use crate::index::store::{self, MappedIndex};
use crate::recovery::Failure;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::SystemTime;

const LOAD_ATTEMPTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl FileStamp {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

struct CachedIndex {
    stamp: FileStamp,
    index: Arc<MappedIndex>,
}

/// Per-workspace cache holding one validated, memory-mapped index.
#[derive(Debug)]
pub struct IndexCache {
    root: PathBuf,
    path: PathBuf,
    entry: RwLock<Option<CachedIndex>>,
}

impl IndexCache {
    /// Create an empty cache rooted at the canonical workspace directory.
    pub fn new(root: PathBuf) -> Self {
        let path = store::index_path(&root);
        Self {
            root,
            path,
            entry: RwLock::new(None),
        }
    }

    /// Canonical workspace root this cache belongs to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Locate `.ripseek/index.bin` under the workspace root.
    pub fn index_path(&self) -> &Path {
        &self.path
    }

    /// Drop the cached mapping so the next lookup reloads from disk.
    pub fn invalidate(&self) {
        let mut entry = self.entry.write().unwrap_or_else(PoisonError::into_inner);
        *entry = None;
    }

    /// Return the warm index, loading and validating it on first use or after
    /// the on-disk file changes.
    pub fn get(&self) -> Result<Arc<MappedIndex>, String> {
        self.get_detailed().map_err(Failure::with_hint)
    }

    pub(crate) fn get_detailed(&self) -> Result<Arc<MappedIndex>, Failure> {
        {
            let entry = self.entry.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(cached) = entry.as_ref() {
                if self.current_stamp() == Some(cached.stamp) {
                    return Ok(Arc::clone(&cached.index));
                }
            }
        }
        self.load_and_cache()
    }

    /// Return the cached mapping only when it is already warm and still
    /// matches the on-disk index stamp, without loading anything.
    pub fn get_warm(&self) -> Option<Arc<MappedIndex>> {
        let entry = self.entry.read().unwrap_or_else(PoisonError::into_inner);
        let cached = entry.as_ref()?;
        (self.current_stamp() == Some(cached.stamp)).then(|| Arc::clone(&cached.index))
    }

    fn current_stamp(&self) -> Option<FileStamp> {
        fs::metadata(&self.path)
            .ok()
            .map(|metadata| FileStamp::from_metadata(&metadata))
    }

    fn load_and_cache(&self) -> Result<Arc<MappedIndex>, Failure> {
        for attempt in 0..LOAD_ATTEMPTS {
            let before = self.current_stamp();
            let mapped = match store::load_index(&self.path) {
                Ok(mapped) => mapped,
                Err(err) => {
                    self.invalidate();
                    return Err(crate::index::load_failure(err));
                }
            };
            let after = self.current_stamp();
            if let (Some(before), Some(after)) = (before, after) {
                if before == after {
                    let index = Arc::new(mapped);
                    let mut entry = self.entry.write().unwrap_or_else(PoisonError::into_inner);
                    *entry = Some(CachedIndex {
                        stamp: after,
                        index: Arc::clone(&index),
                    });
                    return Ok(index);
                }
            }
            // The file appeared, disappeared, or changed while we were loading
            // it. Retry so the cached mapping matches one stable stamp.
            if attempt + 1 == LOAD_ATTEMPTS {
                self.invalidate();
                return Ok(Arc::new(mapped));
            }
        }
        unreachable!("load loop runs at least once")
    }
}

impl crate::index::reuse::WarmIndexProvider for IndexCache {
    fn load_index(&self, root: &Path) -> crate::index::reuse::ProviderIndex {
        use crate::index::reuse::ProviderIndex;
        let Ok(canonical) = fs::canonicalize(root) else {
            return ProviderIndex::NotOwned;
        };
        let self_root = fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        if canonical != self_root {
            return ProviderIndex::NotOwned;
        }
        match self.get_detailed() {
            Ok(mapped) => ProviderIndex::Loaded(mapped),
            Err(_) => ProviderIndex::Unavailable,
        }
    }
}

impl std::fmt::Debug for CachedIndex {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CachedIndex")
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ripseek-mcp-cache-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "pub fn helper() {}\npub fn caller() { helper(); }\n",
        )
        .unwrap();
        root
    }

    fn build_index(root: &Path) {
        let mut out = Vec::new();
        let code = index::run_at(root, false, false, false, false, &mut out).unwrap();
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
    }

    #[test]
    fn reuses_warm_arc_between_calls() {
        let root = temp_root();
        build_index(&root);
        let cache = IndexCache::new(root.clone());

        let first = cache.get().expect("first load");
        let second = cache.get().expect("second load");
        assert!(
            Arc::ptr_eq(&first, &second),
            "unchanged index should reuse the cached mapping"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_index_reports_build_hint_and_clears_cache() {
        let root = temp_root();
        let cache = IndexCache::new(root.clone());

        for _ in 0..2 {
            let err = cache.get().expect_err("missing index");
            assert!(err.contains("index not found"), "{err}");
            assert!(err.contains("ripseek index"), "{err}");
        }

        build_index(&root);
        let mapped = cache.get().expect("load after build");
        assert!(!mapped.payload().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn invalidate_forces_reload() {
        let root = temp_root();
        build_index(&root);
        let cache = IndexCache::new(root.clone());

        let first = cache.get().expect("first load");
        cache.invalidate();
        let second = cache.get().expect("reload after invalidation");
        assert!(
            !Arc::ptr_eq(&first, &second),
            "invalidate should drop the cached Arc"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_index_returns_rebuild_hint_and_recovers() {
        let root = temp_root();
        build_index(&root);
        // Overwrite the index before any mapping is opened so the test also
        // works on Windows, where mapped files cannot be truncated.
        fs::write(root.join(".ripseek").join("index.bin"), b"not an index").unwrap();
        let cache = IndexCache::new(root.clone());

        let err = cache.get().expect_err("corrupt index");
        assert!(err.contains("ripseek index --rebuild"), "{err}");

        build_index(&root);
        let recovered = cache.get().expect("recovered index");
        assert!(!recovered.payload().is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
