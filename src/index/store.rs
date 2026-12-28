//! Memory-mapped binary index store with a 64-byte validated header.
//!
//! Layout of `.ripseek/index.bin`:
//!
//! | Offset | Size | Field |
//! | --- | --- | --- |
//! | 0 | 8 | Magic `RIPIDX\0\0` |
//! | 8 | 4 | Schema version (`u32` little-endian) |
//! | 12 | 4 | Flags (must be zero) |
//! | 16 | 8 | Payload length (`u64` little-endian) |
//! | 24 | 8 | Reserved (must be zero) |
//! | 32 | 32 | SHA-256 digest of the payload |
//! | 64 | ... | `rkyv` payload |

use crate::index::schema::{self, ArchivedIndex, Index, SCHEMA_VERSION};
use crate::tools::hash;
use memmap2::MmapOptions;
use rkyv::rancor::Error as RkyvError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Directory that stores local ripseek state.
pub const STATE_DIR: &str = ".ripseek";
/// Binary index file name inside [`STATE_DIR`].
pub const INDEX_FILE: &str = "index.bin";
/// Fixed header length in bytes.
pub const HEADER_LEN: usize = 64;
/// Header magic bytes (8 bytes).
pub const MAGIC: [u8; 8] = *b"RIPIDX\0\0";
/// Sidecar JSON metadata version.
const SIDECAR_VERSION: u32 = 1;
/// Sidecar stamp file used to skip re-hashing an unchanged index payload.
const STAMP_FILE: &str = "index.stamp";
/// Sidecar per-file metadata used for metadata-first freshness checks.
const META_FILE: &str = "index.meta";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SidecarStatus {
    Valid,
    Missing,
    Unreadable,
    Invalid,
    Stale,
    /// A sidecar write could not be completed.
    Failed,
}

impl SidecarStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
            Self::Invalid => "invalid",
            Self::Stale => "stale",
            Self::Failed => "failed",
        }
    }
}

/// Stable fallback reason for a metadata sidecar that could not be used.
pub(crate) fn metadata_sidecar_reason(status: SidecarStatus) -> &'static str {
    match status {
        SidecarStatus::Missing => "metadata_sidecar_missing",
        SidecarStatus::Unreadable => "metadata_sidecar_unreadable",
        SidecarStatus::Invalid => "metadata_sidecar_invalid",
        SidecarStatus::Stale => "metadata_sidecar_stale",
        SidecarStatus::Failed => "metadata_sidecar_failed",
        SidecarStatus::Valid => "",
    }
}

/// Stable fallback reason for a stamp sidecar that could not be used.
pub(crate) fn stamp_sidecar_reason(status: SidecarStatus) -> &'static str {
    match status {
        SidecarStatus::Missing => "stamp_sidecar_missing",
        SidecarStatus::Unreadable => "stamp_sidecar_unreadable",
        SidecarStatus::Invalid => "stamp_sidecar_invalid",
        SidecarStatus::Stale => "stamp_sidecar_stale",
        SidecarStatus::Failed => "stamp_sidecar_failed",
        SidecarStatus::Valid => "",
    }
}

/// Outcome of best-effort sidecar writes after saving an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SidecarSaveStatus {
    pub stamp: SidecarStatus,
    pub metadata: SidecarStatus,
}

fn read_sidecar<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, SidecarStatus> {
    let bytes = fs::read(path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            SidecarStatus::Missing
        } else {
            SidecarStatus::Unreadable
        }
    })?;
    serde_json::from_slice(&bytes).map_err(|_| SidecarStatus::Invalid)
}

/// Sidecar binding a saved index header to the file's size and modification time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct IndexStamp {
    version: u32,
    schema_version: u32,
    index_size: u64,
    index_mtime_ns: u64,
    payload_digest: String,
}

/// Cached source-file metadata for one indexed path.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct IndexedFileMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grammar: Option<String>,
    pub size: u64,
    pub mtime_ns: u64,
    pub hash: String,
}

/// Sidecar binding per-source-file metadata to one saved index digest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct IndexMeta {
    version: u32,
    index_digest: String,
    files: BTreeMap<String, IndexedFileMeta>,
}

impl IndexMeta {
    pub(crate) fn new(index_digest: String, files: BTreeMap<String, IndexedFileMeta>) -> Self {
        Self {
            version: SIDECAR_VERSION,
            index_digest,
            files,
        }
    }

    pub(crate) fn bound_to(&self, mapped: &MappedIndex) -> bool {
        self.version == SIDECAR_VERSION && self.index_digest == hex_digest(mapped.digest())
    }

    pub(crate) fn file(&self, path: &str) -> Option<&IndexedFileMeta> {
        self.files.get(path)
    }

    /// True when `path` exists with the same size and modification time as
    /// recorded when the index was built.
    #[cfg(test)]
    pub(crate) fn file_is_fresh(&self, root: &Path, path: &str) -> bool {
        let Some(entry) = self.files.get(path) else {
            return false;
        };
        let Some((size, mtime_ns)) = file_stamp(&root.join(path)) else {
            return false;
        };
        entry.size == size && entry.mtime_ns != 0 && entry.mtime_ns == mtime_ns
    }

    /// True when the index file set exactly matches `paths` and every file's
    /// metadata is unchanged.
    #[cfg(test)]
    pub(crate) fn matches_paths(&self, root: &Path, paths: &[String]) -> bool {
        self.files.len() == paths.len() && paths.iter().all(|path| self.file_is_fresh(root, path))
    }

    pub(crate) fn files(&self) -> &BTreeMap<String, IndexedFileMeta> {
        &self.files
    }
}

/// Errors returned while loading, validating, encoding, or saving the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No index exists at the requested path.
    Missing(String),
    /// Filesystem failure while reading or writing the index.
    Io(String),
    /// Header magic bytes did not match [`MAGIC`].
    BadMagic,
    /// Header schema version differs from [`SCHEMA_VERSION`].
    UnsupportedVersion { found: u32, expected: u32 },
    /// File length is shorter than the header or declared payload.
    Truncated { actual: u64, expected: u64 },
    /// Header flags, reserved bytes, or length fields were invalid.
    InvalidHeader(String),
    /// Payload digest did not match the SHA-256 digest in the header.
    ChecksumMismatch,
    /// Archived payload failed validation or table validation.
    InvalidPayload(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(path) => write!(formatter, "index not found: {path}"),
            Self::Io(message) => write!(formatter, "{message}"),
            Self::BadMagic => write!(formatter, "invalid index magic header"),
            Self::UnsupportedVersion { found, expected } => write!(
                formatter,
                "unsupported index schema version {found} (expected {expected})"
            ),
            Self::Truncated { actual, expected } => write!(
                formatter,
                "index is truncated: got {actual} bytes, expected {expected}"
            ),
            Self::InvalidHeader(message) => write!(formatter, "invalid index header: {message}"),
            Self::ChecksumMismatch => write!(formatter, "index payload SHA-256 checksum mismatch"),
            Self::InvalidPayload(message) => write!(formatter, "invalid index payload: {message}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    /// True when the index file does not exist.
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing(_))
    }
}

/// Parsed 64-byte header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexHeader {
    pub schema_version: u32,
    pub payload_len: u64,
    pub digest: [u8; 32],
}

/// A validated memory mapping of `.ripseek/index.bin`.
#[derive(Debug)]
pub struct MappedIndex {
    mmap: memmap2::Mmap,
    header: IndexHeader,
    pub(crate) stamp_status: SidecarStatus,
}

impl MappedIndex {
    /// Schema version from the header.
    pub fn schema_version(&self) -> u32 {
        self.header.schema_version
    }

    /// Declared payload length in bytes.
    pub fn payload_len(&self) -> usize {
        self.header.payload_len as usize
    }

    /// Total file size on disk in bytes (header plus payload).
    pub fn disk_size(&self) -> u64 {
        self.mmap.len() as u64
    }

    /// SHA-256 digest of the payload recorded in the header.
    pub fn digest(&self) -> &[u8; 32] {
        &self.header.digest
    }

    /// Raw archived payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.mmap[HEADER_LEN..]
    }

    /// Access the archived index through safe `bytecheck` validation and
    /// semantic table validation.
    pub fn archived(&self) -> Result<&ArchivedIndex, StoreError> {
        let archived = rkyv::access::<ArchivedIndex, RkyvError>(self.payload())
            .map_err(|err| StoreError::InvalidPayload(err.to_string()))?;
        schema::validate_archived(archived).map_err(StoreError::InvalidPayload)?;
        Ok(archived)
    }

    /// Access the archived index without repeating validation.
    ///
    /// [`load_index`] already ran full `bytecheck` validation plus semantic
    /// table validation on exactly these bytes before this value existed, and
    /// the mapping is read-only, so re-validating on every access only
    /// repeats that work. Callers that obtained a `MappedIndex` through
    /// [`load_index`] may use this for zero-overhead warm lookups.
    pub(crate) fn archived_validated(&self) -> &ArchivedIndex {
        // Safety: see the invariant documented above.
        unsafe { rkyv::access_unchecked::<ArchivedIndex>(self.payload()) }
    }

    /// Deserialize a validated archived index into an owned [`Index`] for
    /// incremental builds.
    pub fn to_owned_index(&self) -> Result<Index, StoreError> {
        rkyv::from_bytes::<Index, RkyvError>(self.payload())
            .map_err(|err| StoreError::InvalidPayload(err.to_string()))
    }
}

/// Path of `.ripseek/index.bin` under an indexed root.
pub fn index_path(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join(INDEX_FILE)
}

/// Load and validate the binary index at `path` using a read-only mapping.
pub fn load_index(path: &Path) -> Result<MappedIndex, StoreError> {
    let file = File::open(path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => StoreError::Missing(path.display().to_string()),
        _ => StoreError::Io(format!("failed to open {}: {err}", path.display())),
    })?;
    let metadata = file
        .metadata()
        .map_err(|err| StoreError::Io(format!("failed to inspect {}: {err}", path.display())))?;
    let file_len = metadata.len();
    let index_mtime_ns = metadata.modified().ok().and_then(system_time_nanos);
    if file_len < HEADER_LEN as u64 {
        return Err(StoreError::Truncated {
            actual: file_len,
            expected: HEADER_LEN as u64,
        });
    }

    // Safety: the mapping is read-only and the file is not modified while mapped.
    let mmap = match unsafe { MmapOptions::new().map(&file) } {
        Ok(mapped) => mapped,
        Err(err) => {
            return Err(StoreError::Io(format!(
                "failed to map {}: {err}",
                path.display()
            )))
        }
    };

    let header = parse_header(&mmap[..HEADER_LEN])?;
    if header.payload_len != (file_len - HEADER_LEN as u64) {
        let expected = HEADER_LEN as u64 + header.payload_len;
        return Err(if file_len < expected {
            StoreError::Truncated {
                actual: file_len,
                expected,
            }
        } else {
            StoreError::InvalidHeader(format!(
                "payload length {} does not match file size {file_len}",
                header.payload_len
            ))
        });
    }

    let payload = &mmap[HEADER_LEN..];
    let stamp_status = match read_sidecar::<IndexStamp>(&state_sibling(path, STAMP_FILE)) {
        Ok(stamp)
            if stamp.version == SIDECAR_VERSION
                && stamp.schema_version == header.schema_version
                && stamp.index_size == file_len
                && index_mtime_ns == Some(stamp.index_mtime_ns)
                && stamp.payload_digest == hex_digest(&header.digest) =>
        {
            SidecarStatus::Valid
        }
        Ok(_) => SidecarStatus::Stale,
        Err(status) => status,
    };
    if stamp_status != SidecarStatus::Valid {
        let digest = sha256(payload);
        if digest != header.digest {
            return Err(StoreError::ChecksumMismatch);
        }
    }

    let mapped = MappedIndex {
        mmap,
        header,
        stamp_status,
    };
    mapped.archived()?;
    Ok(mapped)
}

/// Path of the metadata sidecar sibling to an index file.
pub(crate) fn index_meta_path(index_path: &Path) -> PathBuf {
    state_sibling(index_path, META_FILE)
}

/// Load the per-file metadata sidecar when it is bound to `mapped`.
#[cfg(test)]
pub(crate) fn load_index_meta(index_path: &Path, mapped: &MappedIndex) -> Option<IndexMeta> {
    load_index_meta_detailed(index_path, mapped).ok()
}

/// Result of loading a metadata sidecar through the per-generation cache.
pub(crate) struct CachedIndexMeta {
    pub meta: Arc<IndexMeta>,
    /// True when this call decoded the sidecar instead of using a cached copy.
    #[cfg(test)]
    pub sidecar_load: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct MetaCacheKey {
    index_path: PathBuf,
    digest: [u8; 32],
    sidecar_len: u64,
    sidecar_mtime_ns: Option<u64>,
}

const META_CACHE_LIMIT: usize = 64;

fn meta_cache() -> &'static Mutex<HashMap<MetaCacheKey, Arc<IndexMeta>>> {
    static CACHE: OnceLock<Mutex<HashMap<MetaCacheKey, Arc<IndexMeta>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Load the metadata sidecar bound to `mapped`, caching decoded metadata by
/// index path, archive digest, and sidecar file stamp.
pub(crate) fn load_index_meta_cached_detailed(
    index_path: &Path,
    mapped: &MappedIndex,
) -> Result<CachedIndexMeta, SidecarStatus> {
    let meta_path = index_meta_path(index_path);
    let metadata = match fs::metadata(&meta_path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(SidecarStatus::Missing);
        }
        Err(_) => return Err(SidecarStatus::Unreadable),
    };
    if !metadata.is_file() {
        return Err(SidecarStatus::Unreadable);
    }
    let key = MetaCacheKey {
        index_path: fs::canonicalize(index_path).unwrap_or_else(|_| index_path.to_path_buf()),
        digest: *mapped.digest(),
        sidecar_len: metadata.len(),
        sidecar_mtime_ns: metadata.modified().ok().and_then(system_time_nanos),
    };
    if let Some(meta) = meta_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
    {
        return Ok(CachedIndexMeta {
            meta,
            #[cfg(test)]
            sidecar_load: false,
        });
    }

    let meta = Arc::new(load_index_meta_detailed(index_path, mapped)?);
    if let Ok(mut cache) = meta_cache().lock() {
        if cache.len() >= META_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, Arc::clone(&meta));
    }
    Ok(CachedIndexMeta {
        meta,
        #[cfg(test)]
        sidecar_load: true,
    })
}

pub(crate) fn load_index_meta_detailed(
    index_path: &Path,
    mapped: &MappedIndex,
) -> Result<IndexMeta, SidecarStatus> {
    let meta: IndexMeta = read_sidecar(&index_meta_path(index_path))?;
    if meta.bound_to(mapped) {
        Ok(meta)
    } else {
        Err(SidecarStatus::Stale)
    }
}

fn prepare_sidecars(
    index_file: &Path,
    digest: &[u8; 32],
    files: BTreeMap<String, IndexedFileMeta>,
) -> Result<(Vec<u8>, Vec<u8>), StoreError> {
    let metadata = fs::metadata(index_file).map_err(|err| {
        StoreError::Io(format!("failed to inspect {}: {err}", index_file.display()))
    })?;
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(system_time_nanos)
        .unwrap_or(0);
    let digest_hex = hex_digest(digest);
    let stamp = IndexStamp {
        version: SIDECAR_VERSION,
        schema_version: SCHEMA_VERSION,
        index_size: metadata.len(),
        index_mtime_ns: mtime_ns,
        payload_digest: digest_hex.clone(),
    };
    let stamp_bytes = serde_json::to_vec(&stamp)
        .map_err(|err| StoreError::Io(format!("failed to encode index stamp: {err}")))?;
    let meta = IndexMeta::new(digest_hex, files);
    let meta_bytes = serde_json::to_vec(&meta)
        .map_err(|err| StoreError::Io(format!("failed to encode index metadata: {err}")))?;
    Ok((stamp_bytes, meta_bytes))
}

/// Best-effort write of index stamp and per-file metadata sidecars.
#[cfg(test)]
pub(crate) fn save_index_sidecars(
    root: &Path,
    digest: &[u8; 32],
    files: BTreeMap<String, IndexedFileMeta>,
) -> Result<(), StoreError> {
    let index_file = index_path(root);
    let (stamp_bytes, meta_bytes) = prepare_sidecars(&index_file, digest, files)?;
    fs::write(state_sibling(&index_file, STAMP_FILE), stamp_bytes)
        .map_err(|err| StoreError::Io(format!("failed to write index stamp: {err}")))?;
    fs::write(state_sibling(&index_file, META_FILE), meta_bytes)
        .map_err(|err| StoreError::Io(format!("failed to write index metadata: {err}")))?;
    Ok(())
}

/// Best-effort sidecar writes that report each sidecar independently so a
/// partial write failure stays visible in build diagnostics.
pub(crate) fn save_index_sidecars_detailed(
    root: &Path,
    digest: &[u8; 32],
    files: BTreeMap<String, IndexedFileMeta>,
) -> SidecarSaveStatus {
    let index_file = index_path(root);
    let Ok((stamp_bytes, meta_bytes)) = prepare_sidecars(&index_file, digest, files) else {
        return SidecarSaveStatus {
            stamp: SidecarStatus::Failed,
            metadata: SidecarStatus::Failed,
        };
    };
    let stamp = if fs::write(state_sibling(&index_file, STAMP_FILE), stamp_bytes).is_ok() {
        SidecarStatus::Valid
    } else {
        SidecarStatus::Failed
    };
    let metadata = if fs::write(state_sibling(&index_file, META_FILE), meta_bytes).is_ok() {
        SidecarStatus::Valid
    } else {
        SidecarStatus::Failed
    };
    SidecarSaveStatus { stamp, metadata }
}

#[cfg(test)]
fn load_stamp(index_path: &Path) -> Option<IndexStamp> {
    let bytes = fs::read(state_sibling(index_path, STAMP_FILE)).ok()?;
    let stamp: IndexStamp = serde_json::from_slice(&bytes).ok()?;
    (stamp.version == SIDECAR_VERSION).then_some(stamp)
}

fn state_sibling(index_path: &Path, name: &str) -> PathBuf {
    index_path.with_file_name(name)
}

pub(crate) fn hex_digest(digest: &[u8; 32]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

pub(crate) fn system_time_nanos(time: SystemTime) -> Option<u64> {
    let duration = time.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(duration.as_nanos()).ok()
}

/// Current `(size, mtime_ns)` fingerprint for a regular file.
#[cfg(test)]
pub(crate) fn file_stamp(path: &Path) -> Option<(u64, u64)> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mtime_ns = metadata.modified().ok().and_then(system_time_nanos)?;
    Some((metadata.len(), mtime_ns))
}

fn parse_header(bytes: &[u8]) -> Result<IndexHeader, StoreError> {
    if bytes.len() < HEADER_LEN {
        return Err(StoreError::Truncated {
            actual: bytes.len() as u64,
            expected: HEADER_LEN as u64,
        });
    }
    if bytes[..8] != MAGIC {
        return Err(StoreError::BadMagic);
    }
    let schema_version = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if schema_version != SCHEMA_VERSION {
        return Err(StoreError::UnsupportedVersion {
            found: schema_version,
            expected: SCHEMA_VERSION,
        });
    }
    let flags = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    if flags != 0 {
        return Err(StoreError::InvalidHeader(format!(
            "unexpected flags value {flags}"
        )));
    }
    let payload_len = u64::from_le_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
    ]);
    let reserved = u64::from_le_bytes([
        bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30], bytes[31],
    ]);
    if reserved != 0 {
        return Err(StoreError::InvalidHeader(
            "reserved header bytes must be zero".to_string(),
        ));
    }
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&bytes[32..64]);
    Ok(IndexHeader {
        schema_version,
        payload_len,
        digest,
    })
}

struct EncodedIndex {
    header: [u8; HEADER_LEN],
    payload: rkyv::util::AlignedVec,
    digest: [u8; 32],
}

fn encode_parts(index: &Index) -> Result<EncodedIndex, StoreError> {
    index.validate().map_err(StoreError::InvalidPayload)?;
    let payload = rkyv::to_bytes::<RkyvError>(index)
        .map_err(|err| StoreError::InvalidPayload(format!("failed to serialize index: {err}")))?;
    let payload_len = u64::try_from(payload.len())
        .map_err(|_| StoreError::InvalidPayload("payload is too large".to_string()))?;
    let digest = sha256(&payload);

    let mut header = [0; HEADER_LEN];
    header[..8].copy_from_slice(&MAGIC);
    header[8..12].copy_from_slice(&SCHEMA_VERSION.to_le_bytes());
    header[16..24].copy_from_slice(&payload_len.to_le_bytes());
    header[32..64].copy_from_slice(&digest);
    Ok(EncodedIndex {
        header,
        payload,
        digest,
    })
}

/// Serialize a validated [`Index`] into the complete on-disk byte format.
pub fn encode_index(index: &Index) -> Result<Vec<u8>, StoreError> {
    let EncodedIndex {
        header, payload, ..
    } = encode_parts(index)?;
    let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}

/// Encode and atomically save the index under `.ripseek/index.bin`.
///
/// The file is written to a unique temp file in `.ripseek/`, flushed, synced,
/// and renamed over the target path. Returns the number of bytes written.
pub fn save_index(root: &Path, index: &Index) -> Result<u64, StoreError> {
    let (size, _digest) = save_index_with_digest(root, index)?;
    Ok(size)
}

/// Save the index and also return its payload digest for sidecar binding.
pub(crate) fn save_index_with_digest(
    root: &Path,
    index: &Index,
) -> Result<(u64, [u8; 32]), StoreError> {
    let EncodedIndex {
        header,
        payload,
        digest,
    } = encode_parts(index)?;
    let size = HEADER_LEN as u64 + payload.len() as u64;
    let dir = root.join(STATE_DIR);
    fs::create_dir_all(&dir)
        .map_err(|err| StoreError::Io(format!("failed to create {}: {err}", dir.display())))?;
    let target = dir.join(INDEX_FILE);
    let mut last_error = None;
    for _ in 0..100 {
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(
            ".{INDEX_FILE}.ripseek-{}-{nonce}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(mut handle) => {
                let result = (|| -> io::Result<()> {
                    handle.write_all(&header)?;
                    handle.write_all(&payload)?;
                    handle.flush()?;
                    handle.sync_all()?;
                    Ok(())
                })();
                drop(handle);
                if let Err(err) = result {
                    let _ = fs::remove_file(&temp);
                    return Err(StoreError::Io(format!(
                        "failed to write {}: {err}",
                        target.display()
                    )));
                }
                if let Err(err) = fs::rename(&temp, &target) {
                    let _ = fs::remove_file(&temp);
                    return Err(StoreError::Io(format!(
                        "failed to replace {}: {err}",
                        target.display()
                    )));
                }
                return Ok((size, digest));
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
            }
            Err(err) => {
                return Err(StoreError::Io(format!(
                    "failed to write {}: {err}",
                    target.display()
                )))
            }
        }
    }
    Err(StoreError::Io(format!(
        "failed to create a unique temp file for {}: {}",
        target.display(),
        last_error.map(|err| err.to_string()).unwrap_or_default()
    )))
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = hash::Sha256::new();
    hasher.update(bytes);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::schema::{FileEntry, SymbolEntry};
    use std::sync::atomic::AtomicUsize;

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ripseek-index-store-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn sample_index() -> Index {
        let files = vec![FileEntry {
            path: "src/lib.rs".to_string(),
            language: "rust".to_string(),
            line_count: 12,
            hash: "a".repeat(64),
        }];
        let symbols = vec![
            SymbolEntry {
                id: 0,
                file_id: 0,
                kind: "function".to_string(),
                name: "helper".to_string(),
                signature: "fn helper()".to_string(),
                start_line: 1,
                end_line: 2,
            },
            SymbolEntry {
                id: 1,
                file_id: 0,
                kind: "function".to_string(),
                name: "main".to_string(),
                signature: "fn main()".to_string(),
                start_line: 4,
                end_line: 6,
            },
        ];
        let imports = Vec::new();
        let mut index = Index::new(
            files,
            symbols,
            imports,
            vec![0, 0, 2],
            vec!["helper".to_string(), "missing".to_string()],
        );
        index.rebuild_edges().unwrap();
        index
    }

    #[test]
    fn saves_loads_and_deserializes_roundtrip() {
        let root = temp_root();
        let index = sample_index();
        let size = save_index(&root, &index).unwrap();
        let path = index_path(&root);
        assert_eq!(fs::metadata(&path).unwrap().len(), size);
        assert_eq!(fs::read(&path).unwrap(), encode_index(&index).unwrap());

        let mapped = load_index(&path).unwrap();
        assert_eq!(mapped.schema_version(), SCHEMA_VERSION);
        assert_eq!(mapped.disk_size(), size);
        assert_eq!(
            mapped.payload_len(),
            (size as usize).saturating_sub(HEADER_LEN)
        );
        let archived = mapped.archived().unwrap();
        assert_eq!(archived.file_count(), 1);
        assert_eq!(archived.symbol_count(), 2);
        assert_eq!(archived.edge_count(), 1);
        assert_eq!(archived.callees(1), Some(vec![0]));
        assert_eq!(archived.callers(0), Some(vec![1]));
        assert_eq!(mapped.to_owned_index().unwrap(), index);

        let entries: Vec<_> = fs::read_dir(root.join(STATE_DIR))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(
            entries.len(),
            1,
            "temp files must be cleaned up: {entries:?}"
        );
        assert_eq!(entries[0], INDEX_FILE);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn removes_staged_file_when_publish_fails() {
        let root = temp_root();
        let target = index_path(&root);
        fs::create_dir_all(&target).unwrap();
        let sentinel = target.join("keep");
        fs::write(&sentinel, b"existing contents").unwrap();

        let error = save_index(&root, &sample_index()).unwrap_err();
        assert!(matches!(error, StoreError::Io(message) if message.contains("failed to replace")));
        assert_eq!(fs::read(&sentinel).unwrap(), b"existing contents");
        assert_eq!(fs::read_dir(root.join(STATE_DIR)).unwrap().count(), 1);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_missing_bad_magic_and_old_schema() {
        let root = temp_root();
        let path = index_path(&root);
        assert!(matches!(load_index(&path), Err(StoreError::Missing(_))));

        save_index(&root, &sample_index()).unwrap();
        let original = fs::read(&path).unwrap();
        let mut bad_magic = original.clone();
        bad_magic[0] ^= 0xff;
        fs::write(&path, bad_magic).unwrap();
        assert!(matches!(load_index(&path), Err(StoreError::BadMagic)));

        let mut old_schema = original.clone();
        old_schema[8..12].copy_from_slice(&(SCHEMA_VERSION - 1).to_le_bytes());
        fs::write(&path, old_schema).unwrap();
        assert!(matches!(
            load_index(&path),
            Err(StoreError::UnsupportedVersion {
                found,
                expected: SCHEMA_VERSION,
            }) if found == SCHEMA_VERSION - 1
        ));

        let mut new_schema = original;
        new_schema[8..12].copy_from_slice(&(SCHEMA_VERSION + 1).to_le_bytes());
        fs::write(&path, new_schema).unwrap();
        assert!(matches!(
            load_index(&path),
            Err(StoreError::UnsupportedVersion { found, .. }) if found == SCHEMA_VERSION + 1
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_truncated_and_checksum_corruption() {
        let root = temp_root();
        let path = index_path(&root);
        save_index(&root, &sample_index()).unwrap();
        let original = fs::read(&path).unwrap();

        fs::write(&path, &original[..original.len() - 1]).unwrap();
        let error = load_index(&path).unwrap_err();
        assert!(matches!(error, StoreError::Truncated { .. }), "{error}");

        fs::write(&path, &original[..HEADER_LEN - 1]).unwrap();
        let error = load_index(&path).unwrap_err();
        assert!(matches!(error, StoreError::Truncated { .. }), "{error}");

        let mut corrupted = original;
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0x5a;
        fs::write(&path, corrupted).unwrap();
        let error = load_index(&path).unwrap_err();
        assert_eq!(error, StoreError::ChecksumMismatch);
        assert!(error.to_string().contains("checksum"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_nonzero_flags_and_reserved_header_fields() {
        let root = temp_root();
        let path = index_path(&root);
        save_index(&root, &sample_index()).unwrap();
        let original = fs::read(&path).unwrap();

        let mut bad_flags = original.clone();
        bad_flags[12..16].copy_from_slice(&1u32.to_le_bytes());
        fs::write(&path, bad_flags).unwrap();
        assert!(matches!(
            load_index(&path),
            Err(StoreError::InvalidHeader(_))
        ));

        let mut bad_reserved = original;
        bad_reserved[24..32].copy_from_slice(&1u64.to_le_bytes());
        fs::write(&path, bad_reserved).unwrap();
        assert!(matches!(
            load_index(&path),
            Err(StoreError::InvalidHeader(_))
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sidecars_bind_metadata_and_skip_stamp_mismatch() {
        let root = temp_root();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "fn helper() {}\n").unwrap();
        let mem = fs::metadata(root.join("src/lib.rs")).unwrap();
        let mut files = BTreeMap::new();
        files.insert(
            "src/lib.rs".to_string(),
            IndexedFileMeta {
                grammar: None,
                size: mem.len(),
                mtime_ns: mem.modified().ok().and_then(system_time_nanos).unwrap(),
                hash: "b".repeat(64),
            },
        );
        let path = index_path(&root);
        save_index(&root, &sample_index()).unwrap();
        let size = fs::metadata(&path).unwrap().len();
        let digest = *load_index(&path).unwrap().digest();
        let digest_hex = hex_digest(&digest);
        save_index_sidecars(&root, &digest, files.clone()).unwrap();
        assert!(path.with_file_name(STAMP_FILE).exists());
        assert!(path.with_file_name(META_FILE).exists());

        let stamp = load_stamp(&path).unwrap();
        assert_eq!(stamp.version, SIDECAR_VERSION);
        assert_eq!(stamp.schema_version, SCHEMA_VERSION);
        assert_eq!(stamp.payload_digest, digest_hex);
        assert_eq!(stamp.index_size, size);
        let mapped = load_index(&path).unwrap();
        let meta = load_index_meta(&path, &mapped).unwrap();
        assert!(meta.bound_to(&mapped));
        assert_eq!(meta.index_digest, digest_hex);
        assert_eq!(meta.files(), &files);
        assert_eq!(meta.file("src/lib.rs"), files.get("src/lib.rs"));
        assert!(meta.file_is_fresh(&root, "src/lib.rs"));
        assert!(meta.matches_paths(&root, &["src/lib.rs".to_string()]));
        assert!(!meta.matches_paths(
            &root,
            &["src/lib.rs".to_string(), "src/other.rs".to_string()]
        ));
        fs::write(root.join("src/lib.rs"), "fn helper() { }\n").unwrap();
        assert!(!meta.file_is_fresh(&root, "src/lib.rs"));

        // A corrupt sidecar is ignored rather than failing the loader.
        fs::write(path.with_file_name(STAMP_FILE), b"not-json").unwrap();
        assert!(load_stamp(&path).is_none());
        fs::write(path.with_file_name(META_FILE), b"not-json").unwrap();
        let bytes = fs::read(path.with_file_name(META_FILE)).unwrap();
        assert!(serde_json::from_slice::<IndexMeta>(&bytes).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
