use crate::ast::syntax::Symbol;
use crate::search::matcher::Matcher;
use ignore::{DirEntry, WalkState};
use memmap2::MmapOptions;
use std::borrow::Borrow;
use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::str;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, OnceLock};

/// Files at or above this size use the memory-mapped scan path by default.
pub const MMAP_THRESHOLD: u64 = 64 * 1024;

const READER_CAPACITY: usize = 64 * 1024;

/// How matching files should be reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    /// Print matching lines (optionally with context).
    Content,
    /// Search file names instead of file contents.
    FileNames,
    /// Print each matching path once (`-l`).
    FilesWithMatches,
    /// Print paths of files that contain no match.
    FilesWithoutMatch,
    /// Print one match count per file (`-c`).
    Count,
}

/// Force a particular I/O strategy. `Auto` uses mmap above `MMAP_THRESHOLD`.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoStrategy {
    Auto,
    Buffered,
    Mmap,
}

#[derive(Debug, Clone)]
pub struct SearchConfig {
    pub matcher: Matcher,
    /// Optional second matcher (used by `--outline`). A line must satisfy both.
    pub outline: Option<Matcher>,
    pub ext_filter: Option<String>,
    pub type_extensions: Option<Vec<&'static str>>,
    pub max_filesize: Option<u64>,
    pub max_results: usize,
    pub max_count: Option<usize>,
    /// Symmetric context retained for existing library callers.
    pub context: usize,
    pub context_before: usize,
    pub context_after: usize,
    pub mode: SearchMode,
}

/// Cheap-to-clone path handle shared by every hit produced for one file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HitPath(Arc<Path>);

impl HitPath {
    /// Borrow the underlying path.
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// Clone the path into an owned [`PathBuf`].
    pub fn to_path_buf(&self) -> PathBuf {
        self.0.to_path_buf()
    }

    /// True when both handles point to the same shared allocation.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for HitPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for HitPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Borrow<Path> for HitPath {
    fn borrow(&self) -> &Path {
        &self.0
    }
}

impl fmt::Display for HitPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

impl From<PathBuf> for HitPath {
    fn from(path: PathBuf) -> Self {
        Self(Arc::from(path.into_boxed_path()))
    }
}

impl From<&Path> for HitPath {
    fn from(path: &Path) -> Self {
        Self(Arc::from(path.to_path_buf().into_boxed_path()))
    }
}

impl From<&str> for HitPath {
    fn from(path: &str) -> Self {
        Self::from(PathBuf::from(path))
    }
}

impl From<String> for HitPath {
    fn from(path: String) -> Self {
        Self::from(PathBuf::from(path))
    }
}

#[derive(Debug)]
pub enum SearchHit {
    File(HitPath),
    Line {
        path: HitPath,
        line_num: usize,
        text: String,
        /// Byte offset of the user-pattern match within `text`, used to center
        /// truncated agent output. Context lines have no match offset.
        match_offset: Option<usize>,
        is_context: bool,
    },
    /// A content match enriched by `--shape` and/or collapsed by `--dedup`.
    ShapedLine {
        path: HitPath,
        line_num: usize,
        text: String,
        match_offset: Option<usize>,
        symbol: Option<Box<Symbol>>,
        similar: Vec<SimilarLocation>,
        low_signal: bool,
        group: HitGroup,
    },
    /// Header/summary emitted before a grouped block of noisy paths.
    GroupSummary {
        group: HitGroup,
        hits: usize,
        files: usize,
    },
    Count {
        path: HitPath,
        count: usize,
    },
}

/// How a shaped match should be grouped in the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitGroup {
    Source,
    TestOrGenerated,
}

impl HitGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::TestOrGenerated => "test_or_generated",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::TestOrGenerated => "tests / mocks / generated",
        }
    }
}

/// A collapsed near-duplicate location attached to a canonical match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimilarLocation {
    pub path: HitPath,
    pub line: usize,
}

impl SearchHit {
    pub fn path(&self) -> &Path {
        match self {
            SearchHit::File(path) | SearchHit::Count { path, .. } => path.as_path(),
            SearchHit::Line { path, .. } | SearchHit::ShapedLine { path, .. } => path.as_path(),
            SearchHit::GroupSummary { .. } => Path::new(""),
        }
    }

    pub fn line_num(&self) -> usize {
        match self {
            SearchHit::File(_) | SearchHit::Count { .. } | SearchHit::GroupSummary { .. } => 0,
            SearchHit::Line { line_num, .. } | SearchHit::ShapedLine { line_num, .. } => *line_num,
        }
    }
}

/// Per-invocation counters shared by all workers.
#[derive(Debug, Default)]
pub struct SearchStats {
    track_failures: bool,
    failed: AtomicBool,
    files_scanned: AtomicU64,
    files_matched: AtomicU64,
    total_matches: AtomicU64,
    bytes_searched: AtomicU64,
}

impl SearchStats {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn tracking_failures(track_failures: bool) -> Self {
        Self {
            track_failures,
            ..Self::default()
        }
    }

    pub(crate) fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    fn record_failure(&self) {
        if self.track_failures {
            self.failed.store(true, Ordering::Relaxed);
        }
    }

    fn record_scanned(&self) {
        self.files_scanned.fetch_add(1, Ordering::Relaxed);
    }

    fn add_bytes(&self, bytes: u64) {
        self.bytes_searched.fetch_add(bytes, Ordering::Relaxed);
    }

    fn record_matched(&self, matches: usize) {
        if matches > 0 {
            self.files_matched.fetch_add(1, Ordering::Relaxed);
            self.total_matches
                .fetch_add(matches as u64, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            files_scanned: self.files_scanned.load(Ordering::Relaxed),
            files_matched: self.files_matched.load(Ordering::Relaxed),
            total_matches: self.total_matches.load(Ordering::Relaxed),
            bytes_searched: self.bytes_searched.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub files_scanned: u64,
    pub files_matched: u64,
    pub total_matches: u64,
    pub bytes_searched: u64,
}

/// Reusable per-worker buffers for buffered scans. Only lines split across
/// reads are copied into the line buffer.
#[derive(Debug, Default)]
pub struct Scratch {
    read_buf: Vec<u8>,
    line_buf: Vec<u8>,
}

impl Scratch {
    pub fn new() -> Self {
        Self::default()
    }
}

/// A destination for per-file result batches.
pub trait HitSink: Sync {
    fn send(&self, hits: Vec<SearchHit>);
}

impl HitSink for mpsc::Sender<Vec<SearchHit>> {
    fn send(&self, hits: Vec<SearchHit>) {
        let _ = mpsc::Sender::send(self, hits);
    }
}

impl HitSink for mpsc::SyncSender<Vec<SearchHit>> {
    fn send(&self, hits: Vec<SearchHit>) {
        let _ = mpsc::SyncSender::send(self, hits);
    }
}

impl HitSink for OnceLock<Vec<SearchHit>> {
    fn send(&self, hits: Vec<SearchHit>) {
        assert!(
            self.set(hits).is_ok(),
            "single-file search published multiple result batches"
        );
    }
}

/// Shared read-only configuration plus the counters and sink for one run.
pub struct SearchContext<'a> {
    pub config: &'a SearchConfig,
    pub tx: &'a dyn HitSink,
    pub match_count: &'a AtomicUsize,
    pub stop: &'a AtomicBool,
    pub stats: &'a SearchStats,
}

pub fn process_entry(
    entry: Result<DirEntry, ignore::Error>,
    ctx: &SearchContext<'_>,
    scratch: &mut Scratch,
) -> WalkState {
    let config = ctx.config;
    if stop_requested(ctx.stop) || at_cap(ctx.match_count, config.max_results) {
        return WalkState::Quit;
    }

    let entry = match entry {
        Ok(entry) => entry,
        Err(_) => {
            ctx.stats.record_failure();
            return WalkState::Continue;
        }
    };

    if !entry.file_type().map(|ft| ft.is_file()).unwrap_or(false) {
        return WalkState::Continue;
    }

    let path = entry.path();

    if !path_matches_filters(path, config) {
        return WalkState::Continue;
    }

    if let Some(max_size) = config.max_filesize {
        match entry.metadata() {
            Ok(metadata) if metadata.len() <= max_size => {}
            Ok(_) => return WalkState::Continue,
            Err(_) => {
                ctx.stats.record_failure();
                return WalkState::Continue;
            }
        }
    }

    ctx.stats.record_scanned();

    if config.mode == SearchMode::FileNames {
        let path_str = path.to_string_lossy();
        if !config.matcher.is_match(&path_str) {
            return WalkState::Continue;
        }
        ctx.stats.record_matched(1);
        return if claim_slot(ctx.match_count, config.max_results) {
            ctx.tx.send(vec![SearchHit::File(HitPath::from(path))]);
            if at_cap(ctx.match_count, config.max_results) {
                WalkState::Quit
            } else {
                WalkState::Continue
            }
        } else {
            WalkState::Quit
        };
    }

    let hit_path = HitPath::from(path);
    match scan_file_contents(
        path,
        &hit_path,
        config,
        IoStrategy::Auto,
        scratch,
        ctx.match_count,
        ctx.stop,
    ) {
        Ok(result) => finish_scan(&hit_path, result, ctx),
        Err(_) => {
            ctx.stats.record_failure();
            WalkState::Continue
        }
    }
}

fn finish_scan(path: &HitPath, result: FileScanResult, ctx: &SearchContext<'_>) -> WalkState {
    ctx.stats.add_bytes(result.bytes);

    if result.aborted {
        release_slots(ctx.match_count, result.claimed);
        return WalkState::Continue;
    }

    ctx.stats.record_matched(result.file_matches);

    match ctx.config.mode {
        SearchMode::Content => {
            if !result.hits.is_empty() {
                ctx.tx.send(result.hits);
            }
        }
        SearchMode::FilesWithMatches => {
            if result.file_matches > 0 {
                if !claim_slot(ctx.match_count, ctx.config.max_results) {
                    return WalkState::Quit;
                }
                ctx.tx.send(vec![SearchHit::File(path.clone())]);
            }
        }
        SearchMode::FilesWithoutMatch => {
            if result.file_matches == 0 {
                if !claim_slot(ctx.match_count, ctx.config.max_results) {
                    return WalkState::Quit;
                }
                ctx.tx.send(vec![SearchHit::File(path.clone())]);
            }
        }
        SearchMode::Count => {
            if result.file_matches > 0 {
                if !claim_slot(ctx.match_count, ctx.config.max_results) {
                    return WalkState::Quit;
                }
                ctx.tx.send(vec![SearchHit::Count {
                    path: path.clone(),
                    count: result.file_matches,
                }]);
            }
        }
        SearchMode::FileNames => {
            unreachable!("file-name searches do not call scan_file_contents")
        }
    }

    if at_cap(ctx.match_count, ctx.config.max_results) {
        WalkState::Quit
    } else {
        WalkState::Continue
    }
}

fn path_matches_filters(path: &Path, config: &SearchConfig) -> bool {
    let extension = path.extension().and_then(|s| s.to_str());

    if let Some(filter) = config.ext_filter.as_deref() {
        let matches = extension
            .map(|ext| ext.eq_ignore_ascii_case(filter))
            .unwrap_or(false);
        if !matches {
            return false;
        }
    }

    if let Some(types) = config.type_extensions.as_deref() {
        let Some(extension) = extension else {
            return false;
        };
        if !types
            .iter()
            .any(|type_ext| extension.eq_ignore_ascii_case(type_ext))
        {
            return false;
        }
    }

    true
}

#[derive(Debug)]
struct FileScanResult {
    hits: Vec<SearchHit>,
    file_matches: usize,
    claimed: usize,
    bytes: u64,
    aborted: bool,
}

struct FileScanner<'a> {
    path: HitPath,
    config: &'a SearchConfig,
    match_count: &'a AtomicUsize,
    stop: &'a AtomicBool,
    hits: Vec<SearchHit>,
    before: VecDeque<(usize, String)>,
    file_matches: usize,
    claimed: usize,
    after_remaining: usize,
    last_printed_line: usize,
    line_num: usize,
    bytes: u64,
    aborted: bool,
    limit_reached: bool,
}

impl<'a> FileScanner<'a> {
    fn new(
        path: impl Into<HitPath>,
        config: &'a SearchConfig,
        match_count: &'a AtomicUsize,
        stop: &'a AtomicBool,
    ) -> Self {
        let limit_reached = matches!(config.mode, SearchMode::Content | SearchMode::Count)
            && config.max_count == Some(0);

        FileScanner {
            path: path.into(),
            config,
            match_count,
            stop,
            hits: Vec::new(),
            before: VecDeque::new(),
            file_matches: 0,
            claimed: 0,
            after_remaining: 0,
            last_printed_line: 0,
            line_num: 0,
            bytes: 0,
            aborted: false,
            limit_reached,
        }
    }

    /// Consume one line (already stripped of `\n`). Returns false when the
    /// file no longer needs to be read.
    fn on_line(&mut self, line: &[u8]) -> bool {
        if stop_requested(self.stop) {
            return false;
        }

        if self.limit_reached {
            if self.config.mode != SearchMode::Content || self.after_remaining == 0 {
                return false;
            }
            // Remaining after-context is printed without testing for matches.
        } else if self.config.mode == SearchMode::Content
            && self.after_remaining == 0
            && at_cap(self.match_count, self.config.max_results)
        {
            return false;
        }

        self.line_num += 1;
        self.bytes += line.len() as u64 + 1;

        let line = line.strip_suffix(b"\r").unwrap_or(line);

        // Binary detection is a byte check, independent of the output mode.
        if memchr::memchr(0, line).is_some() {
            self.aborted = true;
            return false;
        }

        // Content output needs valid UTF-8. Count/list modes intentionally do
        // not validate, so they can scan arbitrary text encodings.
        let text = if self.config.mode == SearchMode::Content {
            match str::from_utf8(line) {
                Ok(text) => Some(text),
                Err(_) => {
                    self.aborted = true;
                    return false;
                }
            }
        } else {
            None
        };

        if self.limit_reached {
            self.push_context(self.line_num, text.expect("content mode has text"));
            self.after_remaining -= 1;
            return self.after_remaining > 0;
        }

        // `--outline` is a second, independent filter. The user pattern still
        // decides which part of the line is highlighted or centered on.
        let outline_matches = self
            .config
            .outline
            .as_ref()
            .is_none_or(|outline| outline.is_match_bytes(line));

        let match_offset = if !outline_matches {
            None
        } else if self.config.mode == SearchMode::Content {
            self.config.matcher.find_bytes(line).map(|(start, _)| start)
        } else if self.config.matcher.is_match_bytes(line) {
            Some(0)
        } else {
            None
        };

        if let Some(match_offset) = match_offset {
            match self.config.mode {
                SearchMode::Content => {
                    if !claim_slot(self.match_count, self.config.max_results) {
                        return false;
                    }
                    self.claimed += 1;

                    for (num, text) in self.before.drain(..) {
                        if num > self.last_printed_line {
                            self.hits.push(SearchHit::Line {
                                path: self.path.clone(),
                                line_num: num,
                                text,
                                match_offset: None,
                                is_context: true,
                            });
                            self.last_printed_line = num;
                        }
                    }

                    let text = text.expect("content mode has text").to_string();
                    self.hits.push(SearchHit::Line {
                        path: self.path.clone(),
                        line_num: self.line_num,
                        text,
                        match_offset: Some(match_offset),
                        is_context: false,
                    });
                    self.last_printed_line = self.line_num;
                    self.file_matches += 1;
                    self.after_remaining = self.config.context.max(self.config.context_after);

                    if self.config.max_count == Some(self.file_matches) {
                        self.limit_reached = true;
                        if self.after_remaining == 0 {
                            return false;
                        }
                    }
                }
                SearchMode::FilesWithMatches | SearchMode::FilesWithoutMatch => {
                    self.file_matches = 1;
                    return false;
                }
                SearchMode::Count => {
                    self.file_matches += 1;
                    if self
                        .config
                        .max_count
                        .is_some_and(|limit| self.file_matches >= limit)
                    {
                        return false;
                    }
                }
                SearchMode::FileNames => {
                    unreachable!("file-name searches do not scan contents")
                }
            }
        } else if self.config.mode == SearchMode::Content {
            if self.after_remaining > 0 {
                self.push_context(self.line_num, text.expect("content mode has text"));
                self.after_remaining -= 1;
            } else if self.config.context.max(self.config.context_before) > 0 {
                self.before.push_back((
                    self.line_num,
                    text.expect("content mode has text").to_string(),
                ));
                if self.before.len() > self.config.context.max(self.config.context_before) {
                    self.before.pop_front();
                }
            }
        }

        true
    }

    fn push_context(&mut self, line_num: usize, text: &str) {
        if line_num > self.last_printed_line {
            self.hits.push(SearchHit::Line {
                path: self.path.clone(),
                line_num,
                text: text.to_string(),
                match_offset: None,
                is_context: true,
            });
            self.last_printed_line = line_num;
        }
    }

    fn finish(self) -> FileScanResult {
        FileScanResult {
            hits: self.hits,
            file_matches: self.file_matches,
            claimed: self.claimed,
            bytes: self.bytes,
            aborted: self.aborted,
        }
    }
}

fn scan_file_contents(
    path: &Path,
    hit_path: &HitPath,
    config: &SearchConfig,
    strategy: IoStrategy,
    scratch: &mut Scratch,
    match_count: &AtomicUsize,
    stop: &AtomicBool,
) -> std::io::Result<FileScanResult> {
    let file = File::open(path)?;
    let len = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let mut scanner = FileScanner::new(hit_path.clone(), config, match_count, stop);

    let use_mmap = match strategy {
        IoStrategy::Mmap => true,
        IoStrategy::Buffered => false,
        IoStrategy::Auto => len > MMAP_THRESHOLD,
    };

    let mut mapped = false;
    if use_mmap && len > 0 {
        // SAFETY: the mapping is read-only and only read while it is alive.
        // Concurrent truncation of a file during a scan is inherently racy for
        // any reader; mmap is the same trade-off ripgrep and grep make.
        match unsafe { MmapOptions::new().map(&file) } {
            Ok(mmap) => {
                scan_bytes(&mmap, &mut scanner);
                mapped = true;
            }
            Err(err) if strategy == IoStrategy::Mmap => return Err(err),
            Err(_) => {
                // Fall back to buffered reads if mapping is unavailable.
            }
        }
    }
    if !mapped {
        scan_buffered(file, scratch, &mut scanner)?;
    }

    Ok(scanner.finish())
}

fn scan_buffered(
    mut reader: impl Read,
    scratch: &mut Scratch,
    scanner: &mut FileScanner<'_>,
) -> io::Result<()> {
    scratch.read_buf.resize(READER_CAPACITY, 0);
    scratch.line_buf.clear();
    loop {
        let read = match reader.read(&mut scratch.read_buf) {
            Ok(0) => {
                if !scratch.line_buf.is_empty() {
                    scanner.on_line(&scratch.line_buf);
                }
                return Ok(());
            }
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        let mut chunk = &scratch.read_buf[..read];
        if !scratch.line_buf.is_empty() {
            let Some(newline) = memchr::memchr(b'\n', chunk) else {
                scratch.line_buf.extend_from_slice(chunk);
                continue;
            };
            scratch.line_buf.extend_from_slice(&chunk[..newline]);
            if !scanner.on_line(&scratch.line_buf) {
                return Ok(());
            }
            scratch.line_buf.clear();
            chunk = &chunk[newline + 1..];
        }
        let Some(remainder) = scan_complete_lines(chunk, scanner) else {
            return Ok(());
        };
        scratch.line_buf.extend_from_slice(remainder);
    }
}

fn scan_bytes(data: &[u8], scanner: &mut FileScanner<'_>) {
    if let Some(remainder) = scan_complete_lines(data, scanner).filter(|line| !line.is_empty()) {
        scanner.on_line(remainder);
    }
}

fn scan_complete_lines<'a>(data: &'a [u8], scanner: &mut FileScanner<'_>) -> Option<&'a [u8]> {
    let mut start = 0;
    for newline in memchr::memchr_iter(b'\n', data) {
        if !scanner.on_line(&data[start..newline]) {
            return None;
        }
        start = newline + 1;
    }
    Some(&data[start..])
}

/// Scan one file without traversal, used by the benchmark harness.
#[doc(hidden)]
pub fn bench_scan_file(
    path: &Path,
    config: &SearchConfig,
    strategy: IoStrategy,
) -> std::io::Result<usize> {
    let counter = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let mut scratch = Scratch::new();
    let hit_path = HitPath::from(path);
    let result = scan_file_contents(
        path,
        &hit_path,
        config,
        strategy,
        &mut scratch,
        &counter,
        &stop,
    )?;
    Ok(result.file_matches)
}

fn stop_requested(stop: &AtomicBool) -> bool {
    stop.load(Ordering::Relaxed)
}

fn at_cap(counter: &AtomicUsize, max_results: usize) -> bool {
    counter.load(Ordering::Relaxed) >= max_results
}

fn claim_slot(counter: &AtomicUsize, max_results: usize) -> bool {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        if current >= max_results {
            return false;
        }
        match counter.compare_exchange_weak(
            current,
            current + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return true,
            Err(actual) => current = actual,
        }
    }
}

fn release_slots(counter: &AtomicUsize, count: usize) {
    if count > 0 {
        counter.fetch_sub(count, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::matcher::build_matcher;

    fn config(
        ext_filter: Option<&str>,
        type_extensions: Option<Vec<&'static str>>,
    ) -> SearchConfig {
        SearchConfig {
            matcher: build_matcher("needle", true, false).unwrap(),
            outline: None,
            ext_filter: ext_filter.map(str::to_string),
            type_extensions,
            max_filesize: None,
            max_results: usize::MAX,
            max_count: None,
            context: 0,
            context_before: 0,
            context_after: 0,
            mode: SearchMode::Content,
        }
    }

    fn scan_lines(config: &SearchConfig, lines: &[&[u8]]) -> FileScanResult {
        let counter = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let mut scanner = FileScanner::new(Path::new("test.txt"), config, &counter, &stop);
        for line in lines {
            if !scanner.on_line(line) {
                break;
            }
        }
        scanner.finish()
    }

    #[test]
    fn hits_from_one_file_share_a_path_handle() {
        let mut config = config(None, None);
        config.context = 1;
        let result = scan_lines(
            &config,
            &[b"before", b"needle one", b"between", b"needle two"],
        );
        assert_eq!(result.hits.len(), 4);

        let mut first: Option<&HitPath> = None;
        for hit in &result.hits {
            let path = match hit {
                SearchHit::Line { path, .. } | SearchHit::ShapedLine { path, .. } => path,
                SearchHit::File(path) | SearchHit::Count { path, .. } => path,
                SearchHit::GroupSummary { .. } => panic!("unexpected summary"),
            };
            match first {
                Some(first) => assert!(
                    first.ptr_eq(path),
                    "all hits for one scanned file must share a path allocation"
                ),
                None => first = Some(path),
            }
            assert_eq!(path.as_path(), Path::new("test.txt"));
            assert_eq!(hit.path(), Path::new("test.txt"));
        }

        let other = HitPath::from("test.txt");
        assert!(!first.expect("at least one hit").ptr_eq(&other));
    }

    #[test]
    fn hit_path_conversions_preserve_path_semantics() {
        let from_string = HitPath::from(String::from("src/lib.rs"));
        let from_path = HitPath::from(Path::new("src/lib.rs"));
        assert_eq!(from_string, from_path);
        assert!(!from_string.ptr_eq(&from_path));
        assert_eq!(from_string.as_ref(), Path::new("src/lib.rs"));
        assert_eq!(from_string.to_string_lossy(), "src/lib.rs");
        assert_eq!(from_string.to_string(), "src/lib.rs");
        assert_eq!(from_string.to_path_buf(), PathBuf::from("src/lib.rs"));
        assert_eq!(HitPath::from(PathBuf::from("src/lib.rs")), from_string);
    }

    #[test]
    fn buffered_scan_preserves_split_lines_context_and_final_line() {
        let mut config = config(None, None);
        config.context = 1;
        let mut input = vec![b'a'; READER_CAPACITY - 1];
        input.extend_from_slice(b"\r\nneedle\r\n");
        input.extend(std::iter::repeat_n(b'b', READER_CAPACITY * 2));
        input.extend_from_slice(b"\r\nneedle");

        let counter = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let mut scanner = FileScanner::new(Path::new("test.txt"), &config, &counter, &stop);
        let mut scratch = Scratch::new();
        scan_buffered(input.as_slice(), &mut scratch, &mut scanner).unwrap();
        let result = scanner.finish();

        assert_eq!(result.file_matches, 2);
        assert_eq!(result.hits.len(), 4);
        let expected = [
            ("a".repeat(READER_CAPACITY - 1), true),
            ("needle".to_owned(), false),
            ("b".repeat(READER_CAPACITY * 2), true),
            ("needle".to_owned(), false),
        ];
        for (i, (hit, (expected_text, expected_context))) in
            result.hits.iter().zip(expected).enumerate()
        {
            let SearchHit::Line {
                text, is_context, ..
            } = hit
            else {
                panic!("expected line hit");
            };
            assert_eq!(hit.line_num(), i + 1);
            assert_eq!(text, &expected_text);
            assert_eq!(*is_context, expected_context);
        }

        let mut scanner = FileScanner::new(Path::new("next.txt"), &config, &counter, &stop);
        scan_buffered(b"\nneedle\n".as_slice(), &mut scratch, &mut scanner).unwrap();
        let result = scanner.finish();
        assert_eq!(result.file_matches, 1);
        assert_eq!(result.hits.len(), 2);
        assert_eq!(result.hits[1].line_num(), 2);
    }

    #[test]
    fn extension_filter_is_case_insensitive() {
        let config = config(Some("rs"), None);
        assert!(path_matches_filters(Path::new("src/Main.RS"), &config));
        assert!(!path_matches_filters(Path::new("src/Main.PY"), &config));
        assert!(!path_matches_filters(Path::new("src/Main"), &config));
    }

    #[test]
    fn type_filter_matches_any_extension_in_the_group() {
        let config = config(None, Some(vec!["ts", "tsx"]));
        assert!(path_matches_filters(Path::new("src/main.ts"), &config));
        assert!(path_matches_filters(Path::new("src/App.TSX"), &config));
        assert!(!path_matches_filters(Path::new("src/lib.rs"), &config));
        assert!(!path_matches_filters(Path::new("Makefile"), &config));
    }

    #[test]
    fn ext_and_type_filters_are_combined() {
        let config = config(Some("rs"), Some(vec!["rs", "py"]));
        assert!(path_matches_filters(Path::new("src/lib.rs"), &config));
        assert!(!path_matches_filters(Path::new("src/app.py"), &config));
    }

    #[test]
    fn content_hits_carry_the_match_offset() {
        let config = config(None, None);
        let result = scan_lines(&config, &[b"hay needle stack"]);
        assert_eq!(result.hits.len(), 1);
        match &result.hits[0] {
            SearchHit::Line { match_offset, .. } => assert_eq!(*match_offset, Some(4)),
            other => panic!("expected a line hit, got {other:?}"),
        }
    }

    #[test]
    fn before_and_after_context_are_independent() {
        let mut before_config = config(None, None);
        before_config.context_before = 1;
        let before = scan_lines(
            &before_config,
            &[b"first", b"before", b"needle", b"after", b"last"],
        );
        assert_eq!(
            before
                .hits
                .iter()
                .map(SearchHit::line_num)
                .collect::<Vec<_>>(),
            vec![2, 3]
        );

        let mut after_config = config(None, None);
        after_config.context_after = 1;
        let after = scan_lines(
            &after_config,
            &[b"first", b"before", b"needle", b"after", b"last"],
        );
        assert_eq!(
            after
                .hits
                .iter()
                .map(SearchHit::line_num)
                .collect::<Vec<_>>(),
            vec![3, 4]
        );
    }

    #[test]
    fn outline_is_anded_with_the_user_pattern() {
        let mut config = config(None, None);
        config.matcher = build_matcher("", true, false).unwrap();
        config.outline =
            Some(build_matcher(crate::search::matcher::OUTLINE_PATTERN, false, false).unwrap());
        let result = scan_lines(
            &config,
            &[
                b"fn main() {}",
                b"let value = 1;",
                b"// fn hidden in a comment",
                b"class Widget {",
            ],
        );
        assert_eq!(result.file_matches, 2);
        assert_eq!(result.hits.len(), 2);
    }

    #[test]
    fn max_count_caps_matches_per_file() {
        let mut config = config(None, None);
        config.max_count = Some(2);
        let result = scan_lines(&config, &[b"needle one", b"needle two", b"needle three"]);
        assert_eq!(result.file_matches, 2);
        assert_eq!(result.hits.len(), 2);
        assert!(!result.aborted);
    }

    #[test]
    fn max_count_zero_disables_content_and_count_hits() {
        let mut config = config(None, None);
        config.max_count = Some(0);
        let result = scan_lines(&config, &[b"needle"]);
        assert_eq!(result.file_matches, 0);
        assert!(result.hits.is_empty());

        config.mode = SearchMode::Count;
        let result = scan_lines(&config, &[b"needle"]);
        assert_eq!(result.file_matches, 0);
    }

    #[test]
    fn files_without_match_stops_when_a_match_is_found() {
        let mut config = config(None, None);
        config.mode = SearchMode::FilesWithoutMatch;
        let matching = scan_lines(&config, &[b"nothing", b"needle", b"needle"]);
        assert_eq!(matching.file_matches, 1);

        let clean = scan_lines(&config, &[b"nothing", b"still nothing"]);
        assert_eq!(clean.file_matches, 0);
        assert!(!clean.aborted);
    }

    #[test]
    fn count_mode_scans_invalid_utf8_but_content_mode_does_not() {
        let mut config = config(None, None);
        config.mode = SearchMode::Count;
        let result = scan_lines(&config, &[b"needle \xFF", b"\xFE needle"]);
        assert_eq!(result.file_matches, 2);
        assert!(!result.aborted);

        config.mode = SearchMode::Content;
        let result = scan_lines(&config, &[b"needle", b"\xFF"]);
        assert!(result.aborted);
    }

    #[test]
    fn nul_bytes_abort_count_and_content_modes() {
        let mut config = config(None, None);
        config.mode = SearchMode::Count;
        let result = scan_lines(&config, &[b"needle", b"bad\0line"]);
        assert!(result.aborted);

        config.mode = SearchMode::Content;
        let result = scan_lines(&config, &[b"needle", b"bad\0line"]);
        assert!(result.aborted);
    }
}
