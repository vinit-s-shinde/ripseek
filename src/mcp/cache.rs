//! Warm in-memory cache for `.ripseek/index.bin`.
//!
//! Each file generation shares one validation result. Only generation selection
//! takes the mutex. Mapping and validation run outside it, and invalidation
//! detaches old flights so late completions cannot overwrite a newer mapping.

use crate::index::store::{self, MappedIndex};
use crate::recovery::Failure;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

const LOAD_ATTEMPTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl FileStamp {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (metadata.dev(), metadata.ino())
            },
        }
    }
}

struct CachedIndex {
    stamp: FileStamp,
    result: OnceLock<Result<Arc<MappedIndex>, store::StoreError>>,
}

/// Per-workspace cache holding one validated, memory-mapped index.
#[derive(Debug)]
pub struct IndexCache {
    root: PathBuf,
    path: PathBuf,
    entry: Mutex<Option<Arc<CachedIndex>>>,
    #[cfg(test)]
    loads: std::sync::atomic::AtomicUsize,
}

impl IndexCache {
    /// Create an empty cache rooted at the canonical workspace directory.
    pub fn new(root: PathBuf) -> Self {
        let path = store::index_path(&root);
        Self {
            root,
            path,
            entry: Mutex::new(None),
            #[cfg(test)]
            loads: Default::default(),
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
        let mut entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
        *entry = None;
    }

    /// Return the warm index, loading and validating it on first use or after
    /// the on-disk file changes.
    pub fn get(&self) -> Result<Arc<MappedIndex>, String> {
        self.get_detailed().map_err(Failure::with_hint)
    }

    pub(crate) fn get_detailed(&self) -> Result<Arc<MappedIndex>, Failure> {
        for _ in 0..LOAD_ATTEMPTS {
            crate::work::checkpoint()?;
            let generation = {
                let mut entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
                let stamp = self.current_stamp().map_err(|err| {
                    *entry = None;
                    crate::index::load_failure(err)
                })?;
                if let Some(cached) = entry.as_ref().filter(|cached| cached.stamp == stamp) {
                    if let Some(Ok(index)) = cached.result.get() {
                        return Ok(Arc::clone(index));
                    }
                    Arc::clone(cached)
                } else {
                    let next = Arc::new(CachedIndex {
                        stamp,
                        result: OnceLock::new(),
                    });
                    *entry = Some(Arc::clone(&next));
                    next
                }
            };
            let result = generation.result.get_or_init(|| {
                #[cfg(test)]
                self.loads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                store::load_index(&self.path).map(Arc::new)
            });
            let mut entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
            if !entry
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &generation))
                || self.current_stamp().ok() != Some(generation.stamp)
            {
                continue;
            }
            // Validation failures belong to this generation, transient I/O
            // errors must be retried even if the file metadata is unchanged.
            if matches!(
                result,
                Err(store::StoreError::Io(_) | store::StoreError::Missing(_))
            ) {
                *entry = None;
            }
            return result.clone().map_err(crate::index::load_failure);
        }
        Err("index changed repeatedly while loading; retry the request"
            .to_string()
            .into())
    }

    /// Return the cached mapping only when it is already warm and still
    /// matches the on-disk index stamp, without loading anything.
    pub fn get_warm(&self) -> Option<Arc<MappedIndex>> {
        let entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
        let cached = entry.as_ref()?;
        let index = cached.result.get()?.as_ref().ok()?;
        (self.current_stamp().ok() == Some(cached.stamp)).then(|| Arc::clone(index))
    }

    fn current_stamp(&self) -> Result<FileStamp, store::StoreError> {
        fs::metadata(&self.path)
            .map(|metadata| FileStamp::from_metadata(&metadata))
            .map_err(|err| match err.kind() {
                std::io::ErrorKind::NotFound => {
                    store::StoreError::Missing(self.path.display().to_string())
                }
                _ => store::StoreError::Io(format!(
                    "failed to inspect {}: {err}",
                    self.path.display()
                )),
            })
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
    fn concurrent_misses_validate_once_per_generation() {
        let root = temp_root();
        build_index(&root);
        let cache = IndexCache::new(root.clone());
        let burst = || {
            let barrier = std::sync::Barrier::new(8);
            std::thread::scope(|scope| {
                let jobs: Vec<_> = (0..8)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            cache.get().unwrap()
                        })
                    })
                    .collect();
                let mut mappings = jobs.into_iter().map(|job| job.join().unwrap());
                let first = mappings.next().unwrap();
                assert!(mappings.all(|other| Arc::ptr_eq(&first, &other)));
                first
            })
        };
        let first = burst();
        assert_eq!(cache.loads.load(Ordering::Relaxed), 1);
        fs::write(root.join("src/extra.rs"), "pub fn extra() {}\n").unwrap();
        build_index(&root);
        let second = burst();
        assert_ne!(first.digest(), second.digest());
        assert_eq!(cache.loads.load(Ordering::Relaxed), 2);
        assert!(Arc::ptr_eq(&second, &cache.get_warm().unwrap()));
        drop((first, second, cache));
        let _ = fs::remove_dir_all(root);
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
        assert_eq!(cache.get().unwrap_err(), err);
        assert_eq!(cache.loads.load(Ordering::Relaxed), 1);

        build_index(&root);
        let recovered = cache.get().expect("recovered index");
        assert!(!recovered.payload().is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
