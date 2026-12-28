//! `ripseek map`: tree-sitter based structural outline of a repository.

use crate::ast::syntax::{extract_symbols_with_parser, python_import_name, LanguageId};
use crate::cli::MapArgs;
use crate::index::reuse::{self, LoadedIndex, ReuseDiagnostics, WarmIndexProvider};
use crate::index::schema::{ArchivedImportEntry, ArchivedSymbolEntry};
use crate::index::store;
use ignore::{DirEntry, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;
use tree_sitter::Parser;

/// Directories that are always skipped by `map`, even with custom ignore files.
const HARD_SKIP_DIRS: &[&str] = &[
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub kind: &'static str,
    pub line: usize,
    pub name: Option<String>,
    pub signature: String,
}

impl From<crate::ast::syntax::Symbol> for Symbol {
    fn from(symbol: crate::ast::syntax::Symbol) -> Self {
        Self {
            kind: symbol.kind,
            line: symbol.span.start,
            name: symbol.name,
            signature: symbol.signature.text,
        }
    }
}

#[derive(Debug, Clone)]
struct MappedFile {
    display: String,
    language: Option<LanguageId>,
    text_language: &'static str,
    line_count: usize,
    symbols: Vec<Symbol>,
    mtime: Option<SystemTime>,
}

/// Entry point for `ripseek map`.
pub fn run(args: MapArgs) -> Result<(), String> {
    let mut diagnostics = args.timings.then(|| ReuseDiagnostics::new("map"));
    let rendered = map_text_with_provider_diagnostics(
        &args.path,
        args.max_lines,
        args.max_filesize,
        args.max_per_file,
        args.json,
        None,
        diagnostics.as_mut(),
    )?;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(rendered.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    if let Some(diagnostics) = diagnostics.as_mut() {
        diagnostics.finish();
        eprintln!("{}", diagnostics.to_json_line());
    }
    Ok(())
}

/// Render a structural map without touching process streams.
pub fn map_text(
    root: &Path,
    max_lines: usize,
    max_filesize: u64,
    json: bool,
) -> Result<String, String> {
    map_text_capped(root, max_lines, max_filesize, 0, json)
}

/// Render a structural map with an optional per-file symbol cap.
///
/// A zero cap means unlimited. Direct single-file mapping ignores the cap so
/// explicit requests for one file always show its complete outline.
pub(crate) fn map_text_capped(
    root: &Path,
    max_lines: usize,
    max_filesize: u64,
    max_per_file: usize,
    json: bool,
) -> Result<String, String> {
    map_text_with_provider(root, max_lines, max_filesize, max_per_file, json, None)
}

/// Render a structural map, optionally reusing a validated
/// `.ripseek/index.bin` for unchanged source files.
pub(crate) fn map_text_with_provider(
    root: &Path,
    max_lines: usize,
    max_filesize: u64,
    max_per_file: usize,
    json: bool,
    provider: Option<&dyn WarmIndexProvider>,
) -> Result<String, String> {
    map_text_with_provider_diagnostics(
        root,
        max_lines,
        max_filesize,
        max_per_file,
        json,
        provider,
        None,
    )
}

fn map_text_with_provider_diagnostics(
    root: &Path,
    max_lines: usize,
    max_filesize: u64,
    max_per_file: usize,
    json: bool,
    provider: Option<&dyn WarmIndexProvider>,
    mut diagnostics: Option<&mut ReuseDiagnostics>,
) -> Result<String, String> {
    if !root.exists() {
        return Err(format!("path does not exist: {}", root.display()));
    }
    crate::lang::require(root)?;
    let max_per_file = if root.is_file() { 0 } else { max_per_file };

    // The index is treated as a per-file symbol cache: the tree is walked
    // once, each file is confirmed against the metadata sidecar, and only
    // changed or unindexed files fall back to tree-sitter.
    let loaded = if root.is_file() {
        if let Some(diag) = diagnostics.as_deref_mut() {
            diag.fail("explicit_file");
        }
        None
    } else if max_filesize > reuse::MAX_INDEX_BYTES {
        if let Some(diag) = diagnostics.as_deref_mut() {
            diag.fail("max_filesize");
        }
        None
    } else {
        let (loaded, open_diag) = LoadedIndex::open_detailed(root, provider);
        if let Some(diag) = diagnostics.as_deref_mut() {
            diag.apply_open(&open_diag);
        }
        loaded
    };
    let has_index = loaded.is_some();
    let mut entries = match loaded.as_ref() {
        Some(index) => collect_indexed_entries(root, max_filesize, index),
        None => collect_files(root, max_filesize)?
            .into_iter()
            .map(MapEntry::Disk)
            .collect(),
    };
    if let Some(diag) = diagnostics {
        let mut indexable_disk_parses = 0usize;
        for entry in &entries {
            match entry {
                MapEntry::Indexed(file) => {
                    diag.counters.indexed_files += 1;
                    diag.counters.indexed_symbols += file.symbols.len() + file.imports.len();
                }
                MapEntry::Disk(file) => {
                    diag.counters.disk_files += 1;
                    if file.language.is_some() {
                        diag.counters.disk_parses += 1;
                        indexable_disk_parses += 1;
                    }
                }
            }
        }
        if has_index {
            if indexable_disk_parses > 0 {
                diag.counters.fallbacks += indexable_disk_parses;
                diag.fail("file_not_indexed");
            }
        } else {
            diag.counters.fallbacks += 1;
        }
    }
    crate::work::checkpoint()?;
    if entries.iter().all(|entry| entry.language().is_none()) {
        crate::lang::missing_scope(root)?;
    }
    prioritize(&mut entries);

    let mut out = Vec::new();
    if json {
        render_json(&entries, max_lines, max_per_file, &mut out)?;
    } else {
        if !root.is_file() && !entries.is_empty() {
            render_tree(root, &entries, &mut out)?;
            writeln!(&mut out, "\nCode structure:")
                .map_err(|err| format!("failed to write output: {err}"))?;
        }
        render_text(&entries, max_lines, max_per_file, &mut out)?;
    }
    String::from_utf8(out).map_err(|err| format!("map produced invalid UTF-8 output: {err}"))
}

/// A map entry backed either by the validated index or by a fresh disk parse.
enum MapEntry<'a> {
    Indexed(IndexedFile<'a>),
    Disk(MappedFile),
}

struct IndexedFile<'a> {
    display: String,
    language: LanguageId,
    text_language: &'static str,
    line_count: usize,
    mtime: Option<SystemTime>,
    symbols: &'a [ArchivedSymbolEntry],
    imports: &'a [ArchivedImportEntry],
    python: bool,
}

impl<'a> MapEntry<'a> {
    fn symbol_count(&self) -> usize {
        match self {
            Self::Indexed(file) => file.symbols.len() + file.imports.len(),
            Self::Disk(file) => file.symbols.len(),
        }
    }

    fn mtime(&self) -> Option<SystemTime> {
        match self {
            Self::Indexed(file) => file.mtime,
            Self::Disk(file) => file.mtime,
        }
    }

    fn display(&self) -> &str {
        match self {
            Self::Indexed(file) => &file.display,
            Self::Disk(file) => &file.display,
        }
    }

    fn language(&self) -> Option<LanguageId> {
        match self {
            Self::Indexed(file) => Some(file.language),
            Self::Disk(file) => file.language,
        }
    }

    fn text_language(&self) -> &'static str {
        match self {
            Self::Indexed(file) => file.text_language,
            Self::Disk(file) => file.text_language,
        }
    }

    fn line_count(&self) -> usize {
        match self {
            Self::Indexed(file) => file.line_count,
            Self::Disk(file) => file.line_count,
        }
    }

    /// Collect up to `limit` symbols in source order, borrowing signatures
    /// directly from the archived index or the in-memory disk parse.
    fn symbol_views(&self, limit: usize) -> Vec<SymbolView<'_>> {
        match self {
            Self::Disk(file) => file
                .symbols
                .iter()
                .take(limit)
                .map(|symbol| SymbolView {
                    kind: symbol.kind,
                    line: symbol.line,
                    name: symbol.name.as_deref().map(Cow::Borrowed),
                    signature: &symbol.signature,
                })
                .collect(),
            Self::Indexed(file) => {
                let mut views = Vec::with_capacity(limit);
                let mut symbol_iter = file.symbols.iter().peekable();
                let mut import_iter = file.imports.iter().peekable();
                while views.len() < limit {
                    let take_import = match (symbol_iter.peek(), import_iter.peek()) {
                        (Some(symbol), Some(import)) => {
                            // Preserve traversal order for symbols and
                            // interleave imports by source line (imports win
                            // ties on the same line).
                            import.line.to_native() <= symbol.start_line.to_native()
                        }
                        (None, Some(_)) => true,
                        _ => false,
                    };
                    if take_import {
                        let Some(import) = import_iter.next() else {
                            break;
                        };
                        let signature = import.signature.as_str();
                        let name = if file.python {
                            python_import_name(signature).map(Cow::Owned)
                        } else {
                            None
                        };
                        views.push(SymbolView {
                            kind: "import",
                            line: import.line.to_native() as usize,
                            name,
                            signature,
                        });
                    } else if let Some(symbol) = symbol_iter.next() {
                        let kind = symbol.kind.as_str();
                        let name = if kind == "impl" || symbol.name.as_str().is_empty() {
                            None
                        } else {
                            Some(Cow::Borrowed(symbol.name.as_str()))
                        };
                        views.push(SymbolView {
                            kind,
                            line: symbol.start_line.to_native() as usize,
                            name,
                            signature: symbol.signature.as_str(),
                        });
                    } else {
                        break;
                    }
                }
                views
            }
        }
    }
}

struct SymbolView<'a> {
    kind: &'a str,
    line: usize,
    name: Option<Cow<'a, str>>,
    signature: &'a str,
}

/// Walk the tree once in parallel and build map entries, using the index for
/// every file whose size and modification time still match the sidecar.
fn collect_indexed_entries<'a>(
    root: &Path,
    max_filesize: u64,
    index: &'a LoadedIndex,
) -> Vec<MapEntry<'a>> {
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
    let mut collector = IndexedMapCollector {
        sender,
        root: root.to_path_buf(),
        max_filesize,
        index,
    };
    crate::work::visit(builder, &mut collector);
    drop(collector);

    let mut entries = Vec::new();
    for batch in receiver {
        entries.extend(batch);
    }
    entries
}

struct IndexedMapCollector<'a> {
    sender: mpsc::Sender<Vec<MapEntry<'a>>>,
    root: PathBuf,
    max_filesize: u64,
    index: &'a LoadedIndex,
}

impl<'s, 'a: 's> ParallelVisitorBuilder<'s> for IndexedMapCollector<'a> {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(IndexedMapVisitor {
            sender: self.sender.clone(),
            root: self.root.clone(),
            max_filesize: self.max_filesize,
            index: self.index,
            parser: Parser::new(),
            entries: Vec::new(),
        })
    }
}

struct IndexedMapVisitor<'a> {
    sender: mpsc::Sender<Vec<MapEntry<'a>>>,
    root: PathBuf,
    max_filesize: u64,
    index: &'a LoadedIndex,
    parser: Parser,
    entries: Vec<MapEntry<'a>>,
}

impl<'a> ParallelVisitor for IndexedMapVisitor<'a> {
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
        let path = entry.path();
        let Some(text_language) = classify_path(path) else {
            return WalkState::Continue;
        };
        let Some(language) = LanguageId::from_path(path) else {
            // Unsupported text file: read and count lines like the disk path.
            if let Some(mapped) = map_file(path, &mut self.parser, self.max_filesize) {
                self.entries.push(MapEntry::Disk(mapped));
            }
            return WalkState::Continue;
        };
        // The walker already cached metadata for this entry on Windows and
        // only stats entries that survive filtering on other platforms, so
        // reuse it instead of issuing a second filesystem lookup.
        let Ok(metadata) = entry.metadata() else {
            return WalkState::Continue;
        };
        if !metadata.is_file() || metadata.len() > self.max_filesize {
            return WalkState::Continue;
        }
        let mtime = metadata.modified().ok();
        let mtime_ns = mtime.and_then(store::system_time_nanos).unwrap_or(0);
        if let Some(file_id) = self.fresh_file_id(path, metadata.len(), mtime_ns) {
            if let Some(entry) = self.indexed_entry(path, language, text_language, file_id, mtime) {
                self.entries.push(MapEntry::Indexed(entry));
                return WalkState::Continue;
            }
        }
        // Stale or not present in the index: parse from disk.
        if let Some(mapped) = map_file(path, &mut self.parser, self.max_filesize) {
            self.entries.push(MapEntry::Disk(mapped));
        }
        WalkState::Continue
    }
}

impl<'a> IndexedMapVisitor<'a> {
    fn fresh_file_id(&self, path: &Path, size: u64, mtime_ns: u64) -> Option<usize> {
        let scope_rel = reuse::relative_forward_slash(&self.root, path)?;
        let index_rel: Cow<'_, str> = if self.index.scope_prefix().is_empty() {
            Cow::Borrowed(scope_rel.as_str())
        } else {
            Cow::Owned(format!("{}/{}", self.index.scope_prefix(), scope_rel))
        };
        self.index.fresh_file(&index_rel, size, mtime_ns)
    }

    fn indexed_entry(
        &self,
        path: &Path,
        language: LanguageId,
        text_language: &'static str,
        file_id: usize,
        mtime: Option<SystemTime>,
    ) -> Option<IndexedFile<'a>> {
        let archived = self.index.archived();
        let file = archived.files.as_slice().get(file_id)?;
        let symbols = self.index.symbols_for(file_id)?;
        let imports = self.index.imports_for(file_id)?;
        Some(IndexedFile {
            display: display_path(path),
            language,
            text_language,
            line_count: file.line_count.to_native() as usize,
            mtime,
            symbols,
            imports,
            python: language == LanguageId::Python,
        })
    }
}

impl Drop for IndexedMapVisitor<'_> {
    fn drop(&mut self) {
        if !self.entries.is_empty() {
            let _ = self.sender.send(std::mem::take(&mut self.entries));
        }
    }
}

fn collect_files(root: &Path, max_filesize: u64) -> Result<Vec<MappedFile>, String> {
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
    let mut collector = MapCollector {
        sender,
        max_filesize,
    };
    crate::work::visit(builder, &mut collector);
    drop(collector);

    let mut files = Vec::new();
    for batch in receiver {
        files.extend(batch);
    }
    Ok(files)
}

struct MapCollector {
    sender: mpsc::Sender<Vec<MappedFile>>,
    max_filesize: u64,
}

impl<'s> ParallelVisitorBuilder<'s> for MapCollector {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(MapVisitor {
            sender: self.sender.clone(),
            max_filesize: self.max_filesize,
            parser: Parser::new(),
            files: Vec::new(),
        })
    }
}

struct MapVisitor {
    sender: mpsc::Sender<Vec<MappedFile>>,
    max_filesize: u64,
    parser: Parser,
    files: Vec<MappedFile>,
}

impl ParallelVisitor for MapVisitor {
    fn visit(&mut self, entry: Result<DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = entry else {
            return WalkState::Continue;
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            return WalkState::Continue;
        }
        if let Some(mapped) = map_file(entry.path(), &mut self.parser, self.max_filesize) {
            self.files.push(mapped);
        }
        WalkState::Continue
    }
}

impl Drop for MapVisitor {
    fn drop(&mut self) {
        if !self.files.is_empty() {
            let _ = self.sender.send(std::mem::take(&mut self.files));
        }
    }
}

fn map_file(path: &Path, parser: &mut Parser, max_filesize: u64) -> Option<MappedFile> {
    let text_language = classify_path(path)?;
    let (text, mtime) = read_text_file(path, max_filesize)?;
    let line_count = text.lines().count();
    let language = LanguageId::from_path(path);
    let symbols = language
        .map(|lang| {
            extract_symbols_with_parser(&text, lang, parser)
                .into_iter()
                .map(Symbol::from)
                .collect()
        })
        .unwrap_or_default();
    Some(MappedFile {
        display: display_path(path),
        language,
        text_language,
        line_count,
        symbols,
        mtime,
    })
}

fn is_hard_skipped_dir(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return false;
    }
    let Some(name) = entry.file_name().to_str() else {
        return false;
    };
    entry.file_type().is_some_and(|ft| ft.is_dir())
        && HARD_SKIP_DIRS
            .iter()
            .any(|skipped| name.eq_ignore_ascii_case(skipped))
}

fn classify_path(path: &Path) -> Option<&'static str> {
    if let Some(language) = LanguageId::from_path(path) {
        return Some(language.name());
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "toml" => Some("toml"),
        "json" => Some("json"),
        "md" => Some("markdown"),
        "astro" => Some("astro"),
        _ => None,
    }
}

/// Read a file only if it is within the size cap and textual (no NUL bytes or
/// invalid UTF-8). The size limit is enforced before allocation and while
/// reading, so files that grow during the read are still rejected.
///
/// Returns the source and the modification time observed on the open handle,
/// so callers do not need a second path-based `metadata` lookup.
fn read_text_file(path: &Path, max_filesize: u64) -> Option<(String, Option<SystemTime>)> {
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if metadata.len() > max_filesize {
        return None;
    }
    let mtime = metadata.modified().ok();
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(max_filesize.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > max_filesize {
        return None;
    }
    if memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some((text, mtime))
}

/// Clean a path for display by removing a leading `./` when present.
fn clean_path(path: &Path) -> PathBuf {
    match path.strip_prefix(".") {
        Ok(stripped) if !stripped.as_os_str().is_empty() => stripped.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

fn display_path(path: &Path) -> String {
    clean_path(path).display().to_string()
}

/// Sort by number of symbols (descending), then most recently modified, then
/// path for deterministic ties. Unsupported files naturally sort after source.
fn prioritize(entries: &mut [MapEntry<'_>]) {
    entries.sort_by(|a, b| {
        b.symbol_count()
            .cmp(&a.symbol_count())
            .then_with(|| b.mtime().cmp(&a.mtime()))
            .then_with(|| a.display().cmp(b.display()))
    });
}

fn render_text<W: Write>(
    entries: &[MapEntry<'_>],
    max_lines: usize,
    max_per_file: usize,
    out: &mut W,
) -> Result<(), String> {
    let mut used = 0usize;
    for entry in entries {
        if used >= max_lines {
            break;
        }
        if entry.language().is_none() {
            writeln!(out, "{} ({} lines)", entry.display(), entry.line_count())
                .map_err(|err| format!("failed to write output: {err}"))?;
            used += 1;
            continue;
        }

        let total = entry.symbol_count();
        writeln!(out, "{} ({} symbols)", entry.display(), total)
            .map_err(|err| format!("failed to write output: {err}"))?;
        used += 1;
        let limit = per_file_limit(total, max_per_file);
        let views = entry.symbol_views(limit);
        let mut shown = 0usize;
        for symbol in &views {
            if used >= max_lines {
                break;
            }
            writeln!(out, "  {} | {}", symbol.line, symbol.signature)
                .map_err(|err| format!("failed to write output: {err}"))?;
            used += 1;
            shown += 1;
        }
        let omitted = total - shown;
        if max_per_file > 0 && omitted > 0 && used < max_lines {
            writeln!(out, "  ... (+{omitted} more)")
                .map_err(|err| format!("failed to write output: {err}"))?;
            used += 1;
        }
    }
    Ok(())
}

#[derive(Default)]
struct TreeNode {
    directories: BTreeMap<String, TreeNode>,
    files: BTreeMap<String, ()>,
}

fn render_tree<W: Write>(
    root_path: &Path,
    entries: &[MapEntry<'_>],
    out: &mut W,
) -> Result<(), String> {
    let mut root = TreeNode::default();
    for entry in entries {
        let display_path = Path::new(entry.display());
        let path = display_path.strip_prefix(root_path).unwrap_or(display_path);
        let components: Vec<String> = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .filter(|part| !part.is_empty() && part != ".")
            .collect();
        let Some((file, directories)) = components.split_last() else {
            continue;
        };
        let mut node = &mut root;
        for directory in directories {
            node = node.directories.entry(directory.clone()).or_default();
        }
        node.files.insert(file.clone(), ());
    }
    writeln!(out, "Project files:").map_err(|err| format!("failed to write output: {err}"))?;
    render_tree_children(&root, "", out)
}

fn render_tree_children<W: Write>(
    node: &TreeNode,
    prefix: &str,
    out: &mut W,
) -> Result<(), String> {
    let total = node.directories.len() + node.files.len();
    let mut index = 0;
    for (name, child) in &node.directories {
        index += 1;
        let last = index == total;
        writeln!(out, "{prefix}{}{name}/", if last { "└── " } else { "├── " })
            .map_err(|err| format!("failed to write output: {err}"))?;
        render_tree_children(
            child,
            &format!("{prefix}{}", if last { "    " } else { "│   " }),
            out,
        )?;
    }
    for name in node.files.keys() {
        index += 1;
        writeln!(
            out,
            "{prefix}{}{name}",
            if index == total {
                "└── "
            } else {
                "├── "
            }
        )
        .map_err(|err| format!("failed to write output: {err}"))?;
    }
    Ok(())
}

#[derive(Serialize)]
struct JsonSymbol<'a> {
    kind: &'a str,
    line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    signature: &'a str,
}

#[derive(Serialize)]
struct JsonRecord<'a> {
    language: &'a str,
    line_count: usize,
    path: &'a str,
    supported: bool,
    symbols: Vec<JsonSymbol<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    symbols_omitted: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    symbols_total: Option<usize>,
    #[serde(rename = "type")]
    record_type: &'static str,
}

fn render_json<W: Write>(
    entries: &[MapEntry<'_>],
    max_lines: usize,
    max_per_file: usize,
    out: &mut W,
) -> Result<(), String> {
    for entry in entries.iter().take(max_lines) {
        let total = entry.symbol_count();
        let limit = per_file_limit(total, max_per_file);
        let omitted = total - limit;
        let views = entry.symbol_views(limit);
        let symbols: Vec<JsonSymbol<'_>> = views
            .iter()
            .map(|symbol| JsonSymbol {
                kind: symbol.kind,
                line: symbol.line,
                name: symbol.name.as_deref(),
                signature: symbol.signature,
            })
            .collect();
        let language = entry
            .language()
            .map(LanguageId::name)
            .unwrap_or_else(|| entry.text_language());
        let limited = max_per_file > 0 && omitted > 0;
        let record = JsonRecord {
            language,
            line_count: entry.line_count(),
            path: entry.display(),
            supported: entry.language().is_some(),
            symbols,
            symbols_omitted: limited.then_some(omitted),
            symbols_total: limited.then_some(total),
            record_type: "file",
        };
        serde_json::to_writer(&mut *out, &record)
            .map_err(|err| format!("failed to write output: {err}"))?;
        out.write_all(b"\n")
            .map_err(|err| format!("failed to write output: {err}"))?;
    }
    Ok(())
}

fn per_file_limit(total: usize, max_per_file: usize) -> usize {
    if max_per_file == 0 {
        total
    } else {
        total.min(max_per_file)
    }
}

/// Map file paths to symbols for tests and callers that want the structured
/// result without rendering CLI output.
#[doc(hidden)]
pub fn map_source(path: &Path, source: &str) -> Option<(String, Vec<Symbol>)> {
    let language = LanguageId::from_path(path)?;
    let symbols = crate::ast::syntax::extract_symbols(source, language)
        .into_iter()
        .map(Symbol::from)
        .collect();
    Some((language.name().to_string(), symbols))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbols_for(path: &str, source: &str) -> Vec<Symbol> {
        let language = LanguageId::from_path(Path::new(path)).expect("supported");
        crate::ast::syntax::extract_symbols(source, language)
            .into_iter()
            .map(Symbol::from)
            .collect()
    }

    fn signatures(symbols: &[Symbol]) -> Vec<&str> {
        symbols.iter().map(|s| s.signature.as_str()).collect()
    }

    #[test]
    fn rust_extracts_imports_types_impls_and_stripped_functions() {
        let source = r#"use std::fs;
pub struct Config<T> { value: T }
pub enum Mode { Fast, Slow }
pub trait Runner { fn run(&self) -> bool; }
impl Runner for Config<u32> {
    pub async fn run(&self) -> bool { true }
}
pub fn main() {
    let secret_body = 1;
}
"#;
        let symbols = symbols_for("src/main.rs", source);
        let sigs = signatures(&symbols);
        assert!(sigs.contains(&"use std::fs;"), "{sigs:?}");
        assert!(sigs.contains(&"pub struct Config<T>"), "{sigs:?}");
        assert!(sigs.contains(&"pub enum Mode"), "{sigs:?}");
        assert!(sigs.contains(&"pub trait Runner"), "{sigs:?}");
        assert!(sigs.contains(&"impl Runner for Config<u32>"), "{sigs:?}");
        assert!(
            sigs.contains(&"pub async fn run(&self) -> bool"),
            "{sigs:?}"
        );
        assert!(sigs.contains(&"pub fn main()"), "{sigs:?}");
        assert!(sigs.contains(&"fn run(&self) -> bool"), "{sigs:?}");
        assert!(
            symbols.iter().all(|s| !s.signature.contains("secret_body")),
            "function bodies must be stripped: {sigs:?}"
        );
        let main_symbol = symbols
            .iter()
            .find(|s| s.signature == "pub fn main()")
            .expect("main symbol");
        assert_eq!(main_symbol.line, 8);
        assert_eq!(main_symbol.kind, "function");
        assert_eq!(main_symbol.name.as_deref(), Some("main"));
        let method = symbols
            .iter()
            .find(|s| s.signature == "pub async fn run(&self) -> bool")
            .expect("method symbol");
        assert_eq!(method.kind, "method");
    }

    #[test]
    fn java_extracts_imports_classes_interfaces_enums_and_methods() {
        let source = r#"import java.util.List;
public class Service extends Base implements Runnable {
    private final int value;
    public Service(int value) { this.value = value; }
    @Override
    public void run() {
        int hidden = value;
    }
    public interface Nested { void call(); }
    public enum Kind { A, B }
}
"#;
        let symbols = symbols_for("src/Service.java", source);
        let sigs = signatures(&symbols);
        assert!(sigs.contains(&"import java.util.List;"), "{sigs:?}");
        assert!(
            sigs.iter().any(|s| s.starts_with("public class Service")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter().any(|s| s.contains("public void run()")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter()
                .any(|s| s.starts_with("public interface Nested")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter().any(|s| s.starts_with("public enum Kind")),
            "{sigs:?}"
        );
        assert!(sigs.iter().any(|s| s.contains("void call()")), "{sigs:?}");
        assert!(
            symbols.iter().all(|s| !s.signature.contains("hidden")),
            "method bodies must be stripped: {sigs:?}"
        );
        let run_line = symbols
            .iter()
            .find(|s| s.signature.contains("public void run()"))
            .expect("run method")
            .line;
        assert_eq!(run_line, 5);
    }

    #[test]
    fn python_extracts_imports_classes_and_methods() {
        let source = r#"import os
from pathlib import Path
class Widget(Base):
    """doc"""
    def __init__(self, x):
        self.x = x
    @staticmethod
    def build():
        return Widget(1)
"#;
        let symbols = symbols_for("app/widget.py", source);
        let sigs = signatures(&symbols);
        assert!(sigs.contains(&"import os"), "{sigs:?}");
        assert!(sigs.contains(&"from pathlib import Path"), "{sigs:?}");
        assert!(sigs.contains(&"class Widget(Base)"), "{sigs:?}");
        assert!(sigs.contains(&"def __init__(self, x)"), "{sigs:?}");
        assert!(sigs.contains(&"def build()"), "{sigs:?}");
        assert!(symbols
            .iter()
            .any(|s| s.kind == "method" && s.signature == "def build()"));
        assert!(symbols.iter().all(|s| !s.signature.contains("Widget(1)")));
    }

    #[test]
    fn typescript_and_javascript_extract_exports_and_methods() {
        let ts = r#"import { Foo } from "./foo";
export interface User { id: number; name(): string; }
export enum Color { Red, Green }
export abstract class Base { abstract run(): void; }
export class Impl extends Base {
    private x: number;
    run(): void { console.log(this.x); }
}
export function helper(x: number): number { return x; }
"#;
        let symbols = symbols_for("src/app.ts", ts);
        let sigs = signatures(&symbols);
        assert!(sigs.contains(&"import { Foo } from \"./foo\";"), "{sigs:?}");
        assert!(
            sigs.iter().any(|s| s.starts_with("export interface User")),
            "{sigs:?}"
        );
        assert!(sigs.contains(&"name(): string"), "{sigs:?}");
        assert!(
            sigs.iter().any(|s| s.starts_with("export enum Color")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter()
                .any(|s| s.starts_with("export abstract class Base")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter().any(|s| s.starts_with("export class Impl")),
            "{sigs:?}"
        );
        assert!(sigs.iter().any(|s| s.contains("run(): void")), "{sigs:?}");
        assert!(
            sigs.contains(&"export function helper(x: number): number"),
            "{sigs:?}"
        );
        assert!(
            symbols.iter().all(|s| !s.signature.contains("console.log")),
            "method bodies must be stripped: {sigs:?}"
        );

        let js = r#"import fs from 'fs';
export const x = 1;
export default class Foo extends Bar {
    constructor(a) { this.a = a; }
    method(a, b = 2) { return a; }
}
export function helper(x) { return x; }
"#;
        let symbols = symbols_for("src/app.js", js);
        let sigs = signatures(&symbols);
        assert!(sigs.contains(&"import fs from 'fs';"), "{sigs:?}");
        assert!(
            sigs.iter().any(|s| s.contains("class Foo extends Bar")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter().any(|s| s.starts_with("constructor(a)")),
            "{sigs:?}"
        );
        assert!(
            sigs.iter().any(|s| s.starts_with("method(a, b = 2)")),
            "{sigs:?}"
        );
        assert!(sigs.contains(&"export function helper(x)"), "{sigs:?}");
        assert!(
            symbols.iter().all(|s| !s.signature.contains("this.a")),
            "{sigs:?}"
        );
    }

    #[test]
    fn hard_skipped_directories_are_not_visited() {
        let dir = std::env::temp_dir().join(format!(
            "ripseek-map-unit-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("target")).unwrap();
        fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn keep() {}\n").unwrap();
        fs::write(dir.join("target/skip.rs"), "pub fn skip() {}\n").unwrap();
        fs::write(dir.join("node_modules/pkg/skip.js"), "function skip() {}\n").unwrap();

        let files = collect_files(&dir, 2 * 1024 * 1024).unwrap();
        let displays: Vec<_> = files.iter().map(|f| f.display.clone()).collect();
        assert!(
            displays.iter().any(|p| p.ends_with("lib.rs")),
            "{displays:?}"
        );
        assert!(displays.iter().all(|p| !p.contains("skip")), "{displays:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prioritizes_files_with_most_symbols() {
        let make = |name: &str, symbols: usize, mtime: u64| {
            MapEntry::Disk(MappedFile {
                display: name.to_string(),
                language: Some(LanguageId::Rust),
                text_language: "rust",
                line_count: 10,
                symbols: (0..symbols)
                    .map(|i| Symbol {
                        kind: "function",
                        line: i + 1,
                        name: None,
                        signature: format!("fn f{i}()"),
                    })
                    .collect(),
                mtime: Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(mtime)),
            })
        };
        let mut files = vec![
            make("few.rs", 1, 200),
            make("many.rs", 5, 100),
            make("same.rs", 5, 200),
        ];
        prioritize(&mut files);
        let names: Vec<_> = files.iter().map(|f| f.display().to_string()).collect();
        assert_eq!(names, vec!["same.rs", "many.rs", "few.rs"]);
    }

    #[test]
    fn unsupported_text_config_files_are_classified() {
        assert_eq!(classify_path(Path::new("Cargo.toml")), Some("toml"));
        assert_eq!(classify_path(Path::new("package.json")), Some("json"));
        assert_eq!(classify_path(Path::new("README.md")), Some("markdown"));
        assert_eq!(classify_path(Path::new("page.astro")), Some("astro"));
        assert_eq!(classify_path(Path::new("notes.txt")), None);
        assert_eq!(classify_path(Path::new("main.rs")), Some("rust"));
    }
}
