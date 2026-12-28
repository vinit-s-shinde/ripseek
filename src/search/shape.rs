//! Result-shape engineering for `--shape`: attach enclosing symbols and group
//! noisy test/mock/generated paths.

use crate::ast::syntax::{enclosing_symbol, extract_symbols_with_parser, LanguageId, Symbol};
use crate::index::reuse::{self, FreshIndex, ReuseDiagnostics, WarmIndexProvider};
use crate::search::searcher::{HitGroup, HitPath, SearchHit};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tree_sitter::Parser;

const MAX_SHAPE_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Annotate content matches with enclosing symbols and group noisy paths.
pub fn shape_hits(hits: Vec<SearchHit>) -> Vec<SearchHit> {
    shape_hits_internal(hits, BTreeMap::new(), None)
}

/// Annotate hits, reusing fresh `.ripseek/index.bin` symbol ranges for files
/// covered by the search roots and falling back to disk parsing otherwise.
#[cfg(test)]
pub(crate) fn shape_hits_with_index(
    hits: Vec<SearchHit>,
    search_roots: &[PathBuf],
    provider: Option<&dyn WarmIndexProvider>,
) -> Vec<SearchHit> {
    shape_hits_with_index_detailed(hits, search_roots, provider, None)
}

pub(crate) fn shape_hits_with_index_detailed(
    hits: Vec<SearchHit>,
    search_roots: &[PathBuf],
    provider: Option<&dyn WarmIndexProvider>,
    mut diagnostics: Option<&mut ReuseDiagnostics>,
) -> Vec<SearchHit> {
    let mut cache =
        preload_indexed_symbols(&hits, search_roots, provider, diagnostics.as_deref_mut());
    if let Some(diag) = diagnostics.as_deref_mut() {
        diag.counters.indexed_files += cache.len();
        diag.counters.indexed_symbols += cache
            .values()
            .filter_map(|symbols| symbols.as_ref())
            .map(Vec::len)
            .sum::<usize>();
    }
    shape_hits_internal(hits, std::mem::take(&mut cache), diagnostics)
}

fn preload_indexed_symbols(
    hits: &[SearchHit],
    search_roots: &[PathBuf],
    provider: Option<&dyn WarmIndexProvider>,
    mut diagnostics: Option<&mut ReuseDiagnostics>,
) -> BTreeMap<HitPath, Option<Vec<Symbol>>> {
    let mut cache = BTreeMap::new();
    if search_roots.is_empty() {
        return cache;
    }
    let mut seen = HashSet::new();
    let canonical_hits: Vec<PathBuf> = reuse::unique_hit_paths(hits)
        .into_iter()
        .filter_map(|path| fs::canonicalize(path).ok())
        .filter(|path| seen.insert(path.clone()))
        .collect();
    if canonical_hits.is_empty() {
        return cache;
    }
    let mut indexes = Vec::new();
    for root in search_roots {
        let (index, open_diag) =
            FreshIndex::open_for_paths_detailed(root, &canonical_hits, provider);
        if let Some(diag) = diagnostics.as_deref_mut() {
            diag.apply_open(&open_diag);
        }
        let Some(index) = index else {
            continue;
        };
        let duplicate = indexes.iter().any(|existing: &FreshIndex| {
            existing.index_root() == index.index_root()
                && existing.scope_prefix() == index.scope_prefix()
                && existing.scope_file() == index.scope_file()
        });
        if !duplicate {
            indexes.push(index);
        }
    }
    if indexes.is_empty() {
        return cache;
    }

    let mut path_targets: HashMap<HitPath, (usize, u32)> = HashMap::new();
    let mut wanted: Vec<HashSet<u32>> = (0..indexes.len()).map(|_| HashSet::new()).collect();
    for path in reuse::unique_hit_paths(hits) {
        let Ok(canonical) = fs::canonicalize(&path) else {
            continue;
        };
        for (index_pos, index) in indexes.iter().enumerate() {
            if let Some(rel) = index.indexed_rel_for_canonical(&canonical) {
                if let Some(file_id) = index.file_id(&rel) {
                    wanted[index_pos].insert(file_id);
                    path_targets.insert(path.clone(), (index_pos, file_id));
                    break;
                }
            }
        }
    }

    let mut symbols_by_index: Vec<BTreeMap<u32, Vec<Symbol>>> =
        (0..indexes.len()).map(|_| BTreeMap::new()).collect();
    for (index_pos, index) in indexes.iter().enumerate() {
        if wanted[index_pos].is_empty() {
            continue;
        }
        let archived = index.archived();
        let mut file_symbols: BTreeMap<u32, Vec<Symbol>> = wanted[index_pos]
            .iter()
            .map(|file_id| (*file_id, Vec::new()))
            .collect();
        for (ordinal, symbol) in archived.symbols.as_slice().iter().enumerate() {
            let file_id = symbol.file_id.to_native();
            if !wanted[index_pos].contains(&file_id) {
                continue;
            }
            let Some(kind) = reuse::static_symbol_kind(symbol.kind.as_str()) else {
                continue;
            };
            let name = if kind == "impl" || symbol.name.as_str().is_empty() {
                None
            } else {
                Some(symbol.name.as_str().to_string())
            };
            let start = symbol.start_line.to_native() as usize;
            let end = symbol.end_line.to_native() as usize;
            if let Some(list) = file_symbols.get_mut(&file_id) {
                list.push(reuse::syntax_symbol(
                    kind,
                    name,
                    symbol.signature.as_str().to_string(),
                    start,
                    end,
                    ordinal,
                ));
            }
        }
        symbols_by_index[index_pos] = file_symbols;
    }

    for (path, (index_pos, file_id)) in path_targets {
        let symbols = symbols_by_index[index_pos]
            .get(&file_id)
            .cloned()
            .unwrap_or_default();
        cache.insert(path, Some(symbols));
    }
    cache
}

fn shape_hits_internal(
    hits: Vec<SearchHit>,
    mut cache: BTreeMap<HitPath, Option<Vec<Symbol>>>,
    mut diagnostics: Option<&mut ReuseDiagnostics>,
) -> Vec<SearchHit> {
    let mut parser = Parser::new();
    let mut shaped = Vec::with_capacity(hits.len());

    for hit in hits {
        match hit {
            SearchHit::Line {
                path,
                line_num,
                text,
                match_offset,
                is_context,
            } => {
                if is_context {
                    continue;
                }
                let symbol =
                    enclosing_for(&mut cache, &mut parser, &path, line_num, &mut diagnostics);
                let group = group_for_path(&path);
                shaped.push(SearchHit::ShapedLine {
                    path,
                    line_num,
                    text,
                    match_offset,
                    symbol: symbol.map(Box::new),
                    similar: Vec::new(),
                    low_signal: false,
                    group,
                });
            }
            SearchHit::ShapedLine {
                path,
                line_num,
                text,
                match_offset,
                symbol,
                similar,
                low_signal,
                group: _,
            } => {
                let symbol = symbol.or_else(|| {
                    enclosing_for(&mut cache, &mut parser, &path, line_num, &mut diagnostics)
                        .map(Box::new)
                });
                let group = group_for_path(&path);
                shaped.push(SearchHit::ShapedLine {
                    path,
                    line_num,
                    text,
                    match_offset,
                    symbol,
                    similar,
                    low_signal,
                    group,
                });
            }
            SearchHit::GroupSummary { .. } => {}
            other => shaped.push(other),
        }
    }

    let mut production = Vec::new();
    let mut noisy = Vec::new();
    for hit in shaped {
        match &hit {
            SearchHit::ShapedLine {
                group: HitGroup::TestOrGenerated,
                ..
            } => noisy.push(hit),
            _ => production.push(hit),
        }
    }

    if let Some(diag) = diagnostics {
        if diag.index_used && diag.counters.disk_parses > 0 {
            diag.fail("file_not_indexed");
        }
    }

    if noisy.is_empty() {
        return production;
    }

    let files: BTreeSet<String> = noisy
        .iter()
        .filter_map(|hit| match hit {
            SearchHit::ShapedLine { path, .. } => Some(path.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let hits = noisy.len();
    let mut out = production;
    out.push(SearchHit::GroupSummary {
        group: HitGroup::TestOrGenerated,
        hits,
        files: files.len(),
    });
    out.extend(noisy);
    out
}

fn group_for_path(path: &Path) -> HitGroup {
    if is_noisy_path(path) {
        HitGroup::TestOrGenerated
    } else {
        HitGroup::Source
    }
}

fn enclosing_for(
    cache: &mut BTreeMap<HitPath, Option<Vec<Symbol>>>,
    parser: &mut Parser,
    path: &HitPath,
    line: usize,
    diagnostics: &mut Option<&mut ReuseDiagnostics>,
) -> Option<Symbol> {
    if !cache.contains_key(path) {
        let symbols = load_symbols(path, parser);
        if symbols.is_some() {
            if let Some(diag) = diagnostics.as_deref_mut() {
                diag.counters.disk_files += 1;
                diag.counters.disk_parses += 1;
                diag.counters.fallbacks += 1;
            }
        }
        cache.insert(path.clone(), symbols);
    }
    cache
        .get(path)
        .and_then(|symbols| symbols.as_deref())
        .and_then(|symbols| enclosing_symbol(symbols, line))
        .cloned()
}

fn load_symbols(path: &Path, parser: &mut Parser) -> Option<Vec<Symbol>> {
    let language = LanguageId::from_path(path)?;
    let metadata = fs::metadata(path).ok()?;
    if metadata.len() > MAX_SHAPE_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_SHAPE_FILE_BYTES || memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    let source = String::from_utf8(bytes).ok()?;
    Some(extract_symbols_with_parser(&source, language, parser))
}

fn lower_parts(path: &Path) -> (Vec<String>, String) {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let mut parts: Vec<String> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    let file_name = parts.pop().unwrap_or_default();
    (parts, file_name)
}

/// True for paths that are obviously generated or third-party output.
pub fn is_generated_path(path: &Path) -> bool {
    let (parts, file_name) = lower_parts(path);
    if parts.iter().any(|part| {
        matches!(
            part.as_str(),
            "generated" | "__generated__" | "gen" | "dist" | "vendor" | "third_party" | "coverage"
        )
    }) {
        return true;
    }
    const GENERATED_MARKERS: &[&str] = &[
        ".generated.",
        "_generated.",
        ".g.",
        ".gen.",
        "_pb2.py",
        ".min.js",
        ".min.css",
    ];
    GENERATED_MARKERS
        .iter()
        .any(|marker| file_name.contains(marker))
}

/// True for test and spec paths (directories or file-name markers).
pub fn is_test_path(path: &Path) -> bool {
    let (parts, file_name) = lower_parts(path);
    if parts.iter().any(|part| {
        matches!(
            part.as_str(),
            "test" | "tests" | "__tests__" | "spec" | "specs"
        )
    }) {
        return true;
    }
    if file_name.starts_with("test_") {
        return true;
    }
    const TEST_MARKERS: &[&str] = &[".test.", ".spec.", "_test.", "_spec.", "-test.", "-spec."];
    if TEST_MARKERS.iter().any(|marker| file_name.contains(marker)) {
        return true;
    }
    [
        "test.java",
        "tests.java",
        "test.kt",
        "tests.kt",
        "test.cs",
        "tests.cs",
    ]
    .iter()
    .any(|suffix| file_name.ends_with(suffix))
}

/// True for test, mock, fixture, snapshot, and generated paths.
pub fn is_noisy_path(path: &Path) -> bool {
    if is_generated_path(path) {
        return true;
    }
    let (parts, file_name) = lower_parts(path);
    if parts.iter().any(|part| {
        matches!(
            part.as_str(),
            "test"
                | "tests"
                | "__tests__"
                | "spec"
                | "specs"
                | "mock"
                | "mocks"
                | "__mocks__"
                | "fixture"
                | "fixtures"
                | "testdata"
                | "test_data"
                | "test-data"
                | "snapshots"
                | "__snapshots__"
        )
    }) {
        return true;
    }
    if file_name.starts_with("test_") || file_name.starts_with("mock_") {
        return true;
    }
    const NOISY_MARKERS: &[&str] = &[
        ".test.", ".spec.", "_test.", "_spec.", "-test.", "-spec.", "_mock.", "_mocks.",
    ];
    if NOISY_MARKERS
        .iter()
        .any(|marker| file_name.contains(marker))
    {
        return true;
    }
    [
        "test.java",
        "tests.java",
        "test.kt",
        "tests.kt",
        "test.cs",
        "tests.cs",
    ]
    .iter()
    .any(|suffix| file_name.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn classifies_noisy_paths() {
        for noisy in [
            "tests/app.rs",
            "src/__tests__/app.ts",
            "src/mocks/client.rs",
            "fixtures/data.json",
            "src/app_test.rs",
            "src/app.test.ts",
            "generated/client.rs",
            "src/api.g.dart",
            "dist/bundle.js",
        ] {
            assert!(is_noisy_path(Path::new(noisy)), "expected noisy: {noisy}");
        }
        for normal in ["src/app.rs", "src/contest.rs", "lib/client.ts"] {
            assert!(
                !is_noisy_path(Path::new(normal)),
                "expected source: {normal}"
            );
        }
    }

    #[test]
    fn classifies_test_paths_separately_from_mocks_and_generated_files() {
        for test_path in [
            "tests/app.rs",
            "src/__tests__/app.ts",
            "spec/client_spec.rb",
            "src/app_test.rs",
            "src/app.test.ts",
            "test_helpers.py",
        ] {
            assert!(
                is_test_path(Path::new(test_path)),
                "expected test: {test_path}"
            );
        }
        for non_test in [
            "src/app.rs",
            "src/contest.rs",
            "src/mocks/client.rs",
            "fixtures/data.json",
            "generated/client.rs",
            "src/api.g.dart",
        ] {
            assert!(
                !is_test_path(Path::new(non_test)),
                "expected non-test: {non_test}"
            );
        }
    }

    #[test]
    fn groups_noisy_hits_after_source_hits() {
        let hits = vec![
            SearchHit::Line {
                path: HitPath::from("src/app.rs"),
                line_num: 3,
                text: "needle".into(),
                match_offset: Some(0),
                is_context: false,
            },
            SearchHit::Line {
                path: HitPath::from("tests/app_test.rs"),
                line_num: 7,
                text: "needle".into(),
                match_offset: Some(0),
                is_context: false,
            },
        ];
        let shaped = shape_hits(hits);
        assert!(matches!(
            &shaped[0],
            SearchHit::ShapedLine {
                group: HitGroup::Source,
                line_num: 3,
                ..
            }
        ));
        assert!(matches!(
            &shaped[1],
            SearchHit::GroupSummary {
                group: HitGroup::TestOrGenerated,
                hits: 1,
                files: 1
            }
        ));
        assert!(matches!(
            &shaped[2],
            SearchHit::ShapedLine {
                group: HitGroup::TestOrGenerated,
                line_num: 7,
                ..
            }
        ));
    }

    #[test]
    fn attaches_enclosing_symbol_for_supported_files_only() {
        let dir = std::env::temp_dir().join(format!(
            "ripseek-shape-unit-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rust_path = dir.join("app.rs");
        fs::write(&rust_path, "pub fn search() {\n    let needle = 1;\n}\n").unwrap();
        let text_path = dir.join("notes.txt");
        fs::write(&text_path, "needle\n").unwrap();

        let hits = vec![
            SearchHit::Line {
                path: HitPath::from(rust_path),
                line_num: 2,
                text: "    let needle = 1;".into(),
                match_offset: Some(8),
                is_context: false,
            },
            SearchHit::Line {
                path: HitPath::from(text_path),
                line_num: 1,
                text: "needle".into(),
                match_offset: Some(0),
                is_context: false,
            },
        ];
        let shaped = shape_hits(hits);
        match &shaped[0] {
            SearchHit::ShapedLine {
                symbol: Some(symbol),
                ..
            } => {
                assert_eq!(symbol.kind, "function");
                assert_eq!(symbol.name.as_deref(), Some("search"));
                assert_eq!(symbol.signature.text, "pub fn search()");
                assert_eq!(symbol.span.start, 1);
                assert_eq!(symbol.span.end, 3);
            }
            other => panic!("expected shaped symbol, got {other:?}"),
        }
        match &shaped[1] {
            SearchHit::ShapedLine { symbol: None, .. } => {}
            other => panic!("expected unsupported file without symbol, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
