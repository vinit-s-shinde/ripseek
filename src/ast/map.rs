//! `ripseek map`: tree-sitter based structural outline of a repository.

use crate::ast::syntax::{extract_symbols_with_parser, python_import_name, LanguageId};
use crate::cli::MapArgs;
use crate::index::reuse::{self, FreshIndex, WarmIndexProvider};
use ignore::{DirEntry, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};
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
    path: PathBuf,
    display: String,
    language: Option<LanguageId>,
    text_language: &'static str,
    line_count: usize,
    symbols: Vec<Symbol>,
    mtime: Option<SystemTime>,
}

/// Entry point for `ripseek map`.
pub fn run(args: MapArgs) -> Result<(), String> {
    let rendered = map_text_capped(
        &args.path,
        args.max_lines,
        args.max_filesize,
        args.max_per_file,
        args.json,
    )?;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(rendered.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))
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
    if !root.exists() {
        return Err(format!("path does not exist: {}", root.display()));
    }
    let max_per_file = if root.is_file() { 0 } else { max_per_file };

    let mut files = match collect_indexed_files(root, max_filesize, provider) {
        Some(files) => files,
        None => collect_files(root, max_filesize)?,
    };
    prioritize(&mut files);

    let mut out = Vec::new();
    if json {
        render_json(&files, max_lines, max_per_file, &mut out)?;
    } else {
        render_text(&files, max_lines, max_per_file, &mut out)?;
    }
    String::from_utf8(out).map_err(|err| format!("map produced invalid UTF-8 output: {err}"))
}

/// Build map entries from a fresh index plus an unsupported-text-file walk.
/// Returns `None` to request the regular disk/tree-sitter path.
fn collect_indexed_files(
    root: &Path,
    max_filesize: u64,
    provider: Option<&dyn WarmIndexProvider>,
) -> Option<Vec<MappedFile>> {
    if root.is_file() || max_filesize > reuse::MAX_INDEX_BYTES {
        return None;
    }
    let index = FreshIndex::open(root, provider)?;
    let archived = index.archived();
    let archived_files = archived.files.as_slice();
    let mut files: Vec<Option<MappedFile>> = Vec::with_capacity(archived_files.len());

    for file in archived_files {
        let rel = file.path.as_str();
        if !index.file_in_scope(rel) {
            files.push(None);
            continue;
        }
        let candidate = index.candidate(rel)?;
        if candidate.size > max_filesize {
            files.push(None);
            continue;
        }
        let archived_language = reuse::language_from_name(file.language.as_str())?;
        let path_language = LanguageId::from_path(Path::new(rel))?;
        if archived_language != path_language {
            return None;
        }
        let disk_path = index.disk_path(root, rel);
        files.push(Some(MappedFile {
            display: disk_path.display().to_string(),
            path: disk_path,
            language: Some(archived_language),
            text_language: archived_language.name(),
            line_count: file.line_count.to_native() as usize,
            symbols: Vec::new(),
            mtime: candidate.mtime(),
        }));
    }

    let mut symbols_by_file: Vec<Vec<Symbol>> =
        (0..archived_files.len()).map(|_| Vec::new()).collect();
    for symbol in archived.symbols.as_slice() {
        let file_id = symbol.file_id.to_native() as usize;
        if files.get(file_id).and_then(Option::as_ref).is_none() {
            continue;
        }
        let kind = reuse::static_symbol_kind(symbol.kind.as_str())?;
        let name = if kind == "impl" || symbol.name.as_str().is_empty() {
            None
        } else {
            Some(symbol.name.as_str().to_string())
        };
        symbols_by_file[file_id].push(Symbol {
            kind,
            line: symbol.start_line.to_native() as usize,
            name,
            signature: symbol.signature.as_str().to_string(),
        });
    }

    let mut imports_by_file: Vec<Vec<Symbol>> =
        (0..archived_files.len()).map(|_| Vec::new()).collect();
    for import in archived.imports.as_slice() {
        let file_id = import.file_id.to_native() as usize;
        let Some(file) = files.get(file_id).and_then(Option::as_ref) else {
            continue;
        };
        let is_python = file.language == Some(LanguageId::Python);
        imports_by_file[file_id].push(Symbol {
            kind: "import",
            line: import.line.to_native() as usize,
            name: if is_python {
                python_import_name(import.signature.as_str())
            } else {
                None
            },
            signature: import.signature.as_str().to_string(),
        });
    }

    let mut mapped = Vec::with_capacity(archived_files.len());
    for (file_id, file) in files.into_iter().enumerate() {
        let Some(mut file) = file else {
            continue;
        };
        merge_imports(
            &mut file.symbols,
            &mut symbols_by_file[file_id],
            &mut imports_by_file[file_id],
        );
        mapped.push(file);
    }

    mapped.extend(collect_unsupported_files(root, max_filesize));
    Some(mapped)
}

fn merge_imports(target: &mut Vec<Symbol>, symbols: &mut Vec<Symbol>, imports: &mut Vec<Symbol>) {
    if imports.is_empty() {
        *target = std::mem::take(symbols);
        return;
    }
    let symbols = std::mem::take(symbols);
    let imports = std::mem::take(imports);
    target.reserve(symbols.len() + imports.len());
    let mut symbol_iter = symbols.into_iter().peekable();
    let mut import_iter = imports.into_iter().peekable();
    loop {
        match (symbol_iter.peek(), import_iter.peek()) {
            (Some(symbol), Some(import)) => {
                // Preserve traversal order for symbols and interleave imports
                // by source line (imports win ties on the same line).
                if import.line <= symbol.line {
                    target.push(import_iter.next().expect("peeked import"));
                } else {
                    target.push(symbol_iter.next().expect("peeked symbol"));
                }
            }
            (Some(_), None) => target.push(symbol_iter.next().expect("peeked symbol")),
            (None, Some(_)) => target.push(import_iter.next().expect("peeked import")),
            (None, None) => break,
        }
    }
}

fn collect_unsupported_files(root: &Path, max_filesize: u64) -> Vec<MappedFile> {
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

    let mut files = Vec::new();
    let mut parser = Parser::new();
    for entry in builder.build() {
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        if LanguageId::from_path(path).is_some() {
            continue;
        }
        if let Some(mapped) = map_file(path, &mut parser, max_filesize) {
            files.push(mapped);
        }
    }
    files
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
    builder.build_parallel().visit(&mut collector);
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
    let text = read_text_file(path, max_filesize)?;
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
        path: clean_path(path),
        display: display_path(path),
        language,
        text_language,
        line_count,
        symbols,
        mtime: fs::metadata(path).and_then(|meta| meta.modified()).ok(),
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
fn read_text_file(path: &Path, max_filesize: u64) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if metadata.len() > max_filesize {
        return None;
    }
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
    String::from_utf8(bytes).ok()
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
fn prioritize(files: &mut [MappedFile]) {
    files.sort_by(|a, b| {
        b.symbols
            .len()
            .cmp(&a.symbols.len())
            .then_with(|| b.mtime.cmp(&a.mtime))
            .then_with(|| a.display.cmp(&b.display))
    });
}

fn render_text<W: Write>(
    files: &[MappedFile],
    max_lines: usize,
    max_per_file: usize,
    out: &mut W,
) -> Result<(), String> {
    let mut used = 0usize;
    for file in files {
        if used >= max_lines {
            break;
        }
        if file.language.is_none() {
            writeln!(out, "{} ({} lines)", file.display, file.line_count)
                .map_err(|err| format!("failed to write output: {err}"))?;
            used += 1;
            continue;
        }

        writeln!(out, "{} ({} symbols)", file.display, file.symbols.len())
            .map_err(|err| format!("failed to write output: {err}"))?;
        used += 1;
        let limit = per_file_limit(file.symbols.len(), max_per_file);
        let mut shown = 0usize;
        for symbol in &file.symbols[..limit] {
            if used >= max_lines {
                break;
            }
            writeln!(out, "  {} | {}", symbol.line, symbol.signature)
                .map_err(|err| format!("failed to write output: {err}"))?;
            used += 1;
            shown += 1;
        }
        let omitted = file.symbols.len() - shown;
        if max_per_file > 0 && omitted > 0 && used < max_lines {
            writeln!(out, "  ... (+{omitted} more)")
                .map_err(|err| format!("failed to write output: {err}"))?;
            used += 1;
        }
    }
    Ok(())
}

fn render_json<W: Write>(
    files: &[MappedFile],
    max_lines: usize,
    max_per_file: usize,
    out: &mut W,
) -> Result<(), String> {
    for file in files.iter().take(max_lines) {
        let limit = per_file_limit(file.symbols.len(), max_per_file);
        let omitted = file.symbols.len() - limit;
        let symbols: Vec<serde_json::Value> = file.symbols[..limit]
            .iter()
            .map(|symbol| {
                let mut object = serde_json::Map::new();
                object.insert("kind".into(), symbol.kind.into());
                object.insert("line".into(), symbol.line.into());
                if let Some(name) = &symbol.name {
                    object.insert("name".into(), name.clone().into());
                }
                object.insert("signature".into(), symbol.signature.clone().into());
                serde_json::Value::Object(object)
            })
            .collect();

        let language = file
            .language
            .map(LanguageId::name)
            .unwrap_or(file.text_language);
        let mut record = serde_json::json!({
            "type": "file",
            "path": file.path.display().to_string(),
            "language": language,
            "line_count": file.line_count,
            "supported": file.language.is_some(),
            "symbols": symbols,
        });
        if max_per_file > 0 && omitted > 0 {
            record["symbols_total"] = file.symbols.len().into();
            record["symbols_omitted"] = omitted.into();
        }
        writeln!(out, "{record}").map_err(|err| format!("failed to write output: {err}"))?;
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
        let make = |name: &str, symbols: usize, mtime: u64| MappedFile {
            path: PathBuf::from(name),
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
        };
        let mut files = vec![
            make("few.rs", 1, 200),
            make("many.rs", 5, 100),
            make("same.rs", 5, 200),
        ];
        prioritize(&mut files);
        let names: Vec<_> = files.iter().map(|f| f.display.as_str()).collect();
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
