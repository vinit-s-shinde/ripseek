//! `ripseek sym`: extract one symbol definition by name with its signature and
//! body (or signature only), using the shared tree-sitter symbol helpers.

use crate::ast::syntax::{extract_symbols_with_parser, LanguageId, Symbol};
use crate::cli::SymArgs;
use crate::index::build::HARD_SKIP_DIRS;
use crate::index::graph;
use crate::index::reuse::{self, FreshIndex, ReuseDiagnostics, WarmIndexProvider};
use ignore::{DirEntry, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use tree_sitter::Parser;

/// Files larger than this are skipped to keep symbol lookup fast.
const MAX_SYMBOL_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
struct SymbolMatch {
    path: String,
    symbol: Symbol,
    body: String,
}

/// Entry point for `ripseek sym <NAME>... [PATH]`.
pub fn run(args: SymArgs) -> Result<(), String> {
    let SymArgs {
        mut names,
        path,
        json,
        signature_only,
        timings,
    } = args;
    let root = path.unwrap_or_else(|| {
        if names.len() > 1 && names.last().is_some_and(|name| is_path_argument(name)) {
            PathBuf::from(names.pop().expect("last name exists"))
        } else {
            PathBuf::from(".")
        }
    });
    let mut diagnostics = timings.then(|| ReuseDiagnostics::new("sym"));
    let rendered = sym_text_many_with_diagnostics(
        &root,
        &names,
        json,
        signature_only,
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

/// Render symbol matches without touching process streams.
pub fn sym_text(
    root: &Path,
    name: &str,
    json: bool,
    signature_only: bool,
) -> Result<String, String> {
    sym_text_many(root, &[name.to_string()], json, signature_only)
}

/// Render multiple symbol matches with one workspace traversal when no fresh
/// index is available.
pub fn sym_text_many(
    root: &Path,
    names: &[String],
    json: bool,
    signature_only: bool,
) -> Result<String, String> {
    sym_text_many_with_provider(root, names, json, signature_only, None)
}

/// Render symbol matches, optionally reusing a validated `.ripseek/index.bin`.
#[cfg(test)]
pub(crate) fn sym_text_with_provider(
    root: &Path,
    name: &str,
    json: bool,
    signature_only: bool,
    provider: Option<&dyn WarmIndexProvider>,
) -> Result<String, String> {
    sym_text_many_with_provider(root, &[name.to_string()], json, signature_only, provider)
}

pub(crate) fn sym_text_with_suggestions(
    root: &Path,
    name: &str,
    json: bool,
    signature_only: bool,
    provider: &dyn WarmIndexProvider,
) -> Result<(String, Vec<String>), String> {
    let mut suggestions = Vec::new();
    let rendered = render_symbols(
        root,
        &[name.to_string()],
        json,
        signature_only,
        Some(provider),
        |names| {
            suggestions.extend_from_slice(names);
        },
        None,
    )?;
    Ok((rendered, suggestions))
}

fn sym_text_many_with_provider(
    root: &Path,
    names: &[String],
    json: bool,
    signature_only: bool,
    provider: Option<&dyn WarmIndexProvider>,
) -> Result<String, String> {
    render_symbols(root, names, json, signature_only, provider, |_| {}, None)
}

fn sym_text_many_with_diagnostics(
    root: &Path,
    names: &[String],
    json: bool,
    signature_only: bool,
    provider: Option<&dyn WarmIndexProvider>,
    diagnostics: Option<&mut ReuseDiagnostics>,
) -> Result<String, String> {
    render_symbols(
        root,
        names,
        json,
        signature_only,
        provider,
        |_| {},
        diagnostics,
    )
}

fn render_symbols(
    root: &Path,
    names: &[String],
    json: bool,
    signature_only: bool,
    provider: Option<&dyn WarmIndexProvider>,
    mut on_suggestions: impl FnMut(&[String]),
    mut diagnostics: Option<&mut ReuseDiagnostics>,
) -> Result<String, String> {
    if names.is_empty() {
        return Err("at least one symbol name is required".to_string());
    }
    if !root.exists() {
        return Err(format!("path does not exist: {}", root.display()));
    }

    let names: Vec<String> = names.iter().map(|name| name.trim().to_string()).collect();
    if names.iter().any(String::is_empty) {
        return Err("symbol name must not be empty".to_string());
    }
    crate::lang::require(root)?;
    let (fresh_index, open_diag) = FreshIndex::open_detailed(root, provider);
    if let Some(diag) = diagnostics.as_deref_mut() {
        diag.apply_open(&open_diag);
    }
    let disk_matches = if fresh_index.is_none() {
        if let Some(diag) = diagnostics.as_deref_mut() {
            diag.counters.disk_parses += 1;
            diag.counters.fallbacks += 1;
        }
        Some(find_matches_many(root, &names)?)
    } else {
        None
    };
    let mut out = Vec::new();
    for name in &names {
        let matches = if let Some(index) = &fresh_index {
            match find_indexed_matches(index, root, name, signature_only) {
                Some(matches) => {
                    if let Some(diag) = diagnostics.as_deref_mut() {
                        diag.counters.indexed_symbols += matches.len();
                        diag.counters.indexed_files += matches
                            .iter()
                            .map(|matched| matched.path.as_str())
                            .collect::<HashSet<_>>()
                            .len();
                    }
                    matches
                }
                None => {
                    if let Some(diag) = diagnostics.as_deref_mut() {
                        diag.counters.disk_parses += 1;
                        diag.counters.fallbacks += 1;
                        diag.fail("source_unreadable");
                    }
                    find_matches(root, name)?
                }
            }
        } else {
            let matches: Vec<SymbolMatch> = disk_matches
                .as_ref()
                .expect("disk matches are loaded without a fresh index")
                .iter()
                .filter(|matched| matched.symbol.name.as_deref() == Some(name.as_str()))
                .cloned()
                .collect();
            if let Some(diag) = diagnostics.as_deref_mut() {
                diag.counters.disk_files += matches.len();
            }
            matches
        };
        if matches.is_empty() {
            crate::lang::missing_scope(root)?;
            if let Some(index) = &fresh_index {
                let suggestions = graph::suggest_names(
                    index
                        .archived()
                        .symbols
                        .as_slice()
                        .iter()
                        .filter_map(|symbol| {
                            let path = index
                                .archived()
                                .files
                                .as_slice()
                                .get(symbol.file_id.to_native() as usize)?
                                .path
                                .as_str();
                            (symbol.kind.as_str() != "impl" && index.file_in_scope(path))
                                .then_some(symbol.name.as_str())
                        }),
                    name,
                );
                if !suggestions.is_empty() {
                    if !json && !out.is_empty() {
                        writeln!(out).map_err(|err| format!("failed to write output: {err}"))?;
                    }
                    write_missing_hint(name, &suggestions, json, &mut out)?;
                    on_suggestions(&suggestions);
                }
            }
            continue;
        }
        if !json && !out.is_empty() {
            writeln!(out).map_err(|err| format!("failed to write output: {err}"))?;
        }
        write_matches(&matches, json, signature_only, &mut out)?;
    }
    String::from_utf8(out).map_err(|err| format!("sym produced invalid UTF-8 output: {err}"))
}

fn find_indexed_matches(
    index: &FreshIndex,
    root: &Path,
    name: &str,
    signature_only: bool,
) -> Option<Vec<SymbolMatch>> {
    let archived = index.archived();
    let files = archived.files.as_slice();
    let mut matches = Vec::new();

    for symbol in archived.symbols_named(name) {
        let kind = symbol.kind.as_str();
        // `impl` blocks have synthetic names derived from their signature;
        // never match them as user-requested symbols.
        if kind == "impl" {
            continue;
        }
        let file_id = symbol.file_id.to_native() as usize;
        let file = files.get(file_id)?;
        let rel = file.path.as_str();
        if !index.file_in_scope(rel) {
            continue;
        }
        let static_kind = reuse::static_symbol_kind(kind)?;
        let start = symbol.start_line.to_native() as usize;
        let end = symbol.end_line.to_native() as usize;
        let body = if signature_only {
            String::new()
        } else {
            let source = index.read_source(rel)?;
            reuse::slice_symbol_body(&source, start, end)?
        };
        let syntax_symbol = reuse::syntax_symbol(
            static_kind,
            Some(symbol.name.as_str().to_string()),
            symbol.signature.as_str().to_string(),
            start,
            end,
            0,
        );
        matches.push(SymbolMatch {
            path: index.display_path(root, rel),
            symbol: syntax_symbol,
            body,
        });
    }

    matches.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.symbol.span.start.cmp(&b.symbol.span.start))
            .then_with(|| a.symbol.kind.cmp(b.symbol.kind))
            .then_with(|| a.symbol.name.cmp(&b.symbol.name))
    });
    Some(matches)
}

fn find_matches(root: &Path, name: &str) -> Result<Vec<SymbolMatch>, String> {
    find_matches_many(root, &[name.to_string()])
}

fn find_matches_many(root: &Path, names: &[String]) -> Result<Vec<SymbolMatch>, String> {
    let names: HashSet<String> = names.iter().cloned().collect();
    let mut matches = Vec::new();

    if root.is_file() {
        let mut parser = Parser::new();
        collect_from_file(root, &names, &mut parser, &mut matches);
    } else {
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
        let mut collector = SymMatchCollector {
            sender,
            names: &names,
        };
        crate::work::visit(builder, &mut collector);
        crate::work::checkpoint()?;
        drop(collector);

        for batch in receiver {
            matches.extend(batch);
        }
    }

    matches.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.symbol.span.start.cmp(&b.symbol.span.start))
            .then_with(|| a.symbol.kind.cmp(b.symbol.kind))
            .then_with(|| a.symbol.name.cmp(&b.symbol.name))
    });
    Ok(matches)
}

struct SymMatchCollector<'a> {
    sender: mpsc::Sender<Vec<SymbolMatch>>,
    names: &'a HashSet<String>,
}

impl<'s, 'a: 's> ParallelVisitorBuilder<'s> for SymMatchCollector<'a> {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(SymMatchVisitor {
            sender: self.sender.clone(),
            names: self.names,
            parser: Parser::new(),
            matches: Vec::new(),
        })
    }
}

struct SymMatchVisitor<'a> {
    sender: mpsc::Sender<Vec<SymbolMatch>>,
    names: &'a HashSet<String>,
    parser: Parser,
    matches: Vec<SymbolMatch>,
}

impl ParallelVisitor for SymMatchVisitor<'_> {
    fn visit(&mut self, entry: Result<DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = entry else {
            return WalkState::Continue;
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            return WalkState::Continue;
        }
        collect_from_file(
            entry.path(),
            self.names,
            &mut self.parser,
            &mut self.matches,
        );
        WalkState::Continue
    }
}

impl Drop for SymMatchVisitor<'_> {
    fn drop(&mut self) {
        if !self.matches.is_empty() {
            let _ = self.sender.send(std::mem::take(&mut self.matches));
        }
    }
}

fn is_path_argument(value: &str) -> bool {
    let path = Path::new(value);
    path.exists()
        || path.is_absolute()
        || matches!(value, "." | "..")
        || value.starts_with('.')
        || value.chars().any(|ch| matches!(ch, '/' | '\\' | '-' | ' '))
        || path.extension().is_some()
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

fn collect_from_file(
    path: &Path,
    names: &HashSet<String>,
    parser: &mut Parser,
    matches: &mut Vec<SymbolMatch>,
) {
    let Some(language) = LanguageId::from_path(path) else {
        return;
    };
    let Some(source) = read_text_file(path) else {
        return;
    };
    let symbols = extract_symbols_with_parser(&source, language, parser);
    let display = display_path(path);
    for symbol in symbols.iter().filter(|symbol| {
        !symbol.is_import()
            && symbol
                .name
                .as_deref()
                .is_some_and(|name| names.contains(name))
    }) {
        let body = symbol
            .text(&source)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string();
        matches.push(SymbolMatch {
            path: display.clone(),
            symbol: symbol.clone(),
            body,
        });
    }
}

fn write_missing_hint<W: Write>(
    name: &str,
    suggestions: &[String],
    json: bool,
    out: &mut W,
) -> Result<(), String> {
    if json {
        writeln!(
            out,
            "{}",
            serde_json::json!({
                "type": "symbol_not_found",
                "name": name,
                "suggestions": suggestions,
            })
        )
    } else {
        writeln!(
            out,
            "symbol '{name}' not found. Did you mean: {}?",
            suggestions
                .iter()
                .map(|suggestion| format!("`{suggestion}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
    .map_err(|err| format!("failed to write output: {err}"))
}

fn read_text_file(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if metadata.len() > MAX_SYMBOL_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_SYMBOL_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_SYMBOL_FILE_BYTES {
        return None;
    }
    if memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn display_path(path: &Path) -> String {
    let cleaned = match path.strip_prefix(".") {
        Ok(stripped) if !stripped.as_os_str().is_empty() => stripped,
        _ => path,
    };
    cleaned.to_string_lossy().into_owned()
}

fn write_matches<W: Write>(
    matches: &[SymbolMatch],
    json: bool,
    signature_only: bool,
    out: &mut W,
) -> Result<(), String> {
    for (index, matched) in matches.iter().enumerate() {
        if json {
            let mut object = serde_json::Map::new();
            object.insert("type".into(), "symbol".into());
            object.insert("path".into(), matched.path.clone().into());
            object.insert(
                "name".into(),
                matched.symbol.name.clone().unwrap_or_default().into(),
            );
            object.insert("kind".into(), matched.symbol.kind.into());
            object.insert(
                "signature".into(),
                matched.symbol.signature.text.clone().into(),
            );
            object.insert("start_line".into(), matched.symbol.span.start.into());
            object.insert("end_line".into(), matched.symbol.span.end.into());
            if !signature_only {
                object.insert("body".into(), matched.body.clone().into());
            }
            writeln!(out, "{}", serde_json::Value::Object(object))
                .map_err(|err| format!("failed to write output: {err}"))?;
        } else {
            if index > 0 {
                writeln!(out).map_err(|err| format!("failed to write output: {err}"))?;
            }
            let name = matched.symbol.name.as_deref().unwrap_or("");
            writeln!(
                out,
                "== {}:{}-{} ({} {}) ==",
                matched.path,
                matched.symbol.span.start,
                matched.symbol.span.end,
                matched.symbol.kind,
                name
            )
            .map_err(|err| format!("failed to write output: {err}"))?;
            if signature_only {
                writeln!(out, "{}", matched.symbol.signature.text)
                    .map_err(|err| format!("failed to write output: {err}"))?;
            } else if matched.body.is_empty() {
                writeln!(out, "{}", matched.symbol.signature.text)
                    .map_err(|err| format!("failed to write output: {err}"))?;
            } else {
                writeln!(out, "{}", matched.body)
                    .map_err(|err| format!("failed to write output: {err}"))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ripseek-sym-unit-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write_file(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, contents).expect("write file");
    }

    fn render_string(matches: &[SymbolMatch], json: bool, signature_only: bool) -> String {
        let mut buffer = Vec::new();
        write_matches(matches, json, signature_only, &mut buffer).expect("render");
        String::from_utf8(buffer).expect("utf8 output")
    }

    #[test]
    fn finds_matching_definitions_across_languages() {
        let dir = temp_dir("multi");
        write_file(
            &dir,
            "src/app.rs",
            "pub struct Target;\n\npub fn target() {\n    let secret_body = 1;\n}\n\npub fn other() {}\n",
        );
        write_file(
            &dir,
            "src/app.py",
            "def other():\n    return 1\n\ndef target(value):\n    return value + 1\n",
        );
        write_file(
            &dir,
            "src/Service.java",
            "class Service {\n    void target() {\n        int value = 2;\n    }\n}\n",
        );
        write_file(
            &dir,
            "src/app.ts",
            "export function target(x: number): number {\n  return x * 2;\n}\n",
        );
        write_file(&dir, "target/ignored.rs", "pub fn target() {}\n");
        write_file(&dir, "notes.txt", "target\n");

        let matches = find_matches(&dir, "target").expect("find matches");
        assert_eq!(matches.len(), 4, "{matches:?}");
        let rust = matches
            .iter()
            .find(|m| m.path.ends_with("app.rs"))
            .expect("rust match");
        assert_eq!(rust.symbol.kind, "function");
        assert_eq!(rust.symbol.signature.text, "pub fn target()");
        assert_eq!(rust.symbol.span.start, 3);
        assert_eq!(rust.symbol.span.end, 5);
        assert!(rust.body.contains("secret_body"), "{}", rust.body);

        let python = matches
            .iter()
            .find(|m| m.path.ends_with("app.py"))
            .expect("python match");
        assert_eq!(python.symbol.kind, "function");
        assert_eq!(python.symbol.span.start, 4);
        assert_eq!(python.symbol.span.end, 5);
        assert!(python.body.contains("return value + 1"), "{}", python.body);

        assert!(matches
            .iter()
            .any(|m| m.path.ends_with("Service.java") && m.symbol.kind == "method"));
        assert!(matches.iter().any(|m| m.path.ends_with("app.ts")
            && m.symbol.signature.text.contains("export function target")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signature_only_omits_body_in_text_and_json() {
        let dir = temp_dir("signature");
        write_file(
            &dir,
            "lib.rs",
            "pub fn compute(value: u32) -> u32 {\n    value * 2\n}\n",
        );
        let matches = find_matches(&dir, "compute").expect("find matches");
        assert_eq!(matches.len(), 1);

        let text = render_string(&matches, false, true);
        assert!(text.contains("== "), "{text}");
        assert!(text.contains(":1-3 (function compute) =="), "{text}");
        assert!(text.contains("pub fn compute(value: u32) -> u32"), "{text}");
        assert!(!text.contains("value * 2"), "{text}");

        let json = render_string(&matches, true, true);
        let record: serde_json::Value = serde_json::from_str(json.trim()).expect("valid JSON");
        assert_eq!(record["type"], "symbol");
        assert_eq!(record["name"], "compute");
        assert_eq!(record["kind"], "function");
        assert_eq!(record["start_line"], 1);
        assert_eq!(record["end_line"], 3);
        assert!(record["body"].is_null(), "{record}");

        let full = render_string(&matches, false, false);
        assert!(full.contains("value * 2"), "{full}");
        let full_json: serde_json::Value =
            serde_json::from_str(render_string(&matches, true, false).trim()).expect("valid JSON");
        assert!(full_json["body"]
            .as_str()
            .is_some_and(|body| body.contains("value * 2")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_lookup_renders_multiple_names_from_one_disk_walk() {
        let dir = temp_dir("batch");
        write_file(
            &dir,
            "src/lib.rs",
            "pub fn alpha() { 1 }\npub fn beta() { 2 }\n",
        );
        let output = sym_text_many(
            &dir,
            &["alpha".to_string(), "beta".to_string()],
            false,
            true,
        )
        .expect("batch symbols");
        assert!(output.contains("function alpha"), "{output}");
        assert!(output.contains("function beta"), "{output}");
        assert_eq!(output.matches("== ").count(), 2, "{output}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn indexed_name_postings_match_disk_for_duplicate_batched_and_scoped_queries() {
        let dir = temp_dir("index-postings");
        write_file(&dir, "z.rs", "pub fn shared() {}\npub fn other() {}\n");
        write_file(&dir, "src/a.rs", "pub fn shared() {}\n\nfn shared() {}\n");
        let scopes = [dir.clone(), dir.join("src"), dir.join("src/a.rs")];
        let names = ["shared", "qwertyuiopasdf", "other", "shared"].map(str::to_owned);
        let outputs = || {
            let mut outputs = Vec::new();
            for root in &scopes {
                for json in [false, true] {
                    for signature_only in [false, true] {
                        outputs.push(sym_text_many(root, &names, json, signature_only).unwrap());
                        outputs.push(sym_text(root, "shared", json, signature_only).unwrap());
                    }
                }
            }
            outputs
        };
        let disk = outputs();
        crate::index::build_index(&dir, false).unwrap();
        for root in &scopes {
            assert!(FreshIndex::open(root, None).is_some(), "{root:?}");
        }
        assert_eq!(outputs(), disk);

        let path = crate::index::store::index_path(&dir);
        let mut bytes = fs::read(&path).unwrap();
        bytes[8..12].copy_from_slice(&(crate::index::SCHEMA_VERSION - 1).to_le_bytes());
        fs::write(&path, bytes).unwrap();
        assert!(FreshIndex::open(&dir, None).is_none());
        assert_eq!(outputs(), disk);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_index_miss_includes_close_symbol_suggestions() {
        let dir = temp_dir("suggestions");
        write_file(
            &dir,
            "src/lib.rs",
            "pub fn calculate_total(value: u32) -> u32 { value }\n",
        );
        crate::index::build_index(&dir, false).expect("build index");

        let text = sym_text(&dir, "calculate_totl", false, false).expect("sym hint");
        assert!(text.contains("Did you mean: `calculate_total`?"), "{text}");

        let json = sym_text(&dir, "calculate_totl", true, false).expect("JSON sym hint");
        let record: serde_json::Value = serde_json::from_str(json.trim()).expect("valid JSON hint");
        assert_eq!(record["type"], "symbol_not_found");
        assert_eq!(record["suggestions"][0], "calculate_total");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skips_ignored_files_and_returns_empty_when_missing() {
        let dir = temp_dir("ignore");
        write_file(&dir, ".gitignore", "ignored.rs\n");
        write_file(&dir, "ignored.rs", "pub fn wanted() {}\n");
        write_file(&dir, "src/keep.rs", "pub fn wanted() {}\n");
        write_file(&dir, "target/skip.rs", "pub fn wanted() {}\n");

        let matches = find_matches(&dir, "wanted").expect("find matches");
        assert_eq!(matches.len(), 1, "{matches:?}");
        assert!(
            matches[0].path.ends_with("keep.rs"),
            "{:?}",
            matches[0].path
        );

        let missing = find_matches(&dir, "does_not_exist").expect("find matches");
        assert!(missing.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
