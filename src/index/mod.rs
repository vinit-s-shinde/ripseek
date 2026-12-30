//! `ripseek index`: memory-mapped binary stub and call-graph index.
//!
//! The index lives at `.ripseek/index.bin` and stores file metadata plus
//! SHA-256 hashes, declaration stubs, imports, raw call/reference identifiers,
//! and forward/reverse CSR call-graph arrays.

pub mod build;
pub mod extract;
pub mod graph;
pub mod hk;
pub mod impact;
pub mod pack;
pub mod references;
pub(crate) mod reuse;
pub mod schema;
pub mod store;
pub mod test_meta;

use crate::cli::IndexArgs;
use crate::recovery::{Failure, Recovery};
use serde_json::{json, Value};
use std::io::{self, BufWriter, Write};
use std::path::Path;

pub use build::{
    build_index, check_index, stats_index, BuildSummary, CheckStatus, CheckSummary, StatsSummary,
    MAX_INDEX_FILE_BYTES,
};
pub use impact::{
    analyze_impact_id, analyze_impact_named, DiffusionStats, GraphFreshness, ImpactContract,
    ImpactCounts, ImpactGraphInfo, ImpactNode, ImpactOptions, ImpactReport, ImpactTarget,
    LinkedTest, LinkedTestSymbol,
};
pub use schema::{
    FileEntry, ImportEntry, Index, SymbolEntry, SCHEMA_VERSION, SUPPORTED_SYMBOL_KINDS,
};
pub use store::{IndexHeader, MappedIndex, StoreError, HEADER_LEN, INDEX_FILE, MAGIC, STATE_DIR};

/// Entry point for `ripseek index [PATH]`.
pub fn run(args: IndexArgs) -> Result<i32, String> {
    if args.loc {
        build::validate_root(&args.path)?;
        return crate::loc::run_index(&args);
    }
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let status = run_detailed(
        &args.path,
        args.rebuild,
        args.stats,
        args.check,
        args.json,
        args.timings,
        &mut out,
    )
    .map_err(Failure::with_hint)?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;
    if let Some(recovery) = status.and_then(status_recovery) {
        if let Some(suggestion) = recovery.suggestions.first() {
            eprintln!("Hint: {suggestion}");
        }
    }
    Ok(status.map_or(0, CheckStatus::exit_code))
}

#[cfg(test)]
pub(crate) fn run_at<W: Write>(
    root: &Path,
    rebuild: bool,
    stats: bool,
    check: bool,
    json: bool,
    out: &mut W,
) -> Result<i32, String> {
    run_detailed(root, rebuild, stats, check, json, false, out)
        .map(|status| status.map_or(0, CheckStatus::exit_code))
        .map_err(|error| error.message)
}

pub(crate) fn run_detailed<W: Write>(
    root: &Path,
    rebuild: bool,
    stats: bool,
    check: bool,
    json: bool,
    timings: bool,
    out: &mut W,
) -> Result<Option<CheckStatus>, Failure> {
    build::validate_root(root)?;
    if stats {
        let (summary, health) = build::stats_index_detailed(root).map_err(load_failure)?;
        render_stats(out, json, &summary, &health)?;
        return Ok(None);
    }
    if check {
        let (summary, diagnostics) = build::check_index_detailed(root)?;
        render_check(out, json, &summary, diagnostics.as_ref())?;
        return Ok(Some(summary.status));
    }
    let (summary, diagnostics) = build::build_index_detailed(root, rebuild, timings)?;
    render_build(out, json, &summary, &diagnostics)?;
    Ok(None)
}

pub(crate) fn status_recovery(status: CheckStatus) -> Option<Recovery> {
    let (category, command, arguments) = match status {
        CheckStatus::Fresh => return None,
        CheckStatus::Missing => ("index_missing", "ripseek index", json!({})),
        CheckStatus::Stale => ("index_stale", "ripseek index", json!({})),
        CheckStatus::Corrupt => (
            "index_corrupt",
            "ripseek index --rebuild",
            json!({"rebuild": true}),
        ),
    };
    let mut recovery = Recovery::new(
        category,
        "index",
        format!("Run `{command}` for the same project root."),
    );
    recovery.next_call = Some(json!({"name": "index", "arguments": arguments}));
    Some(recovery)
}

pub(crate) fn load_failure(error: StoreError) -> Failure {
    let recovery = match error {
        StoreError::Missing(_) => status_recovery(CheckStatus::Missing),
        StoreError::Io(_) => Some(Recovery::none("index_io", "index")),
        _ => status_recovery(CheckStatus::Corrupt),
    };
    Failure::with(
        error.to_string(),
        recovery.expect("load failure has a category"),
    )
}

fn write_line<W: Write>(out: &mut W, line: &str) -> Result<(), String> {
    writeln!(out, "{line}").map_err(|err| format!("failed to write output: {err}"))
}

fn render_build<W: Write>(
    out: &mut W,
    json_output: bool,
    summary: &BuildSummary,
    diagnostics: &build::BuildDiagnostics,
) -> Result<(), String> {
    if json_output {
        let elapsed_ms = (summary.elapsed_ms * 100.0).round() / 100.0;
        let record = json!({
            "type": "index",
            "files_indexed": summary.files_indexed,
            "files_reused": summary.files_reused,
            "files_removed": summary.files_removed,
            "files_total": summary.files_total,
            "files_added": summary.files_added,
            "files_modified": summary.files_modified,
            "symbols": summary.symbols,
            "imports": summary.imports,
            "edges": summary.edges,
            "index_size": summary.index_size,
            "elapsed_ms": elapsed_ms,
            "schema_version": summary.schema_version,
            "rebuilt": summary.rebuilt,
            "full_rebuild": summary.rebuilt,
            "diagnostics": diagnostics,
        });
        return write_line(out, &record.to_string());
    }
    let line = format!(
        "index: files indexed {}, reused {}, removed {}, symbols {}, edges {}, size {} bytes, elapsed {:.2} ms",
        summary.files_indexed,
        summary.files_reused,
        summary.files_removed,
        summary.symbols,
        summary.edges,
        summary.index_size,
        summary.elapsed_ms,
    );
    write_line(out, &line)?;
    write_line(
        out,
        &format!(
            "index diagnostics: generation {}, stamp {}, metadata {}, skipped {}, cache reuse {} metadata/{} hash, fallback {}",
            &diagnostics.generation[..12.min(diagnostics.generation.len())],
            diagnostics.stamp_status.as_str(),
            diagnostics.metadata_status.as_str(),
            diagnostics.skipped_files,
            diagnostics.cache_reuse.metadata,
            diagnostics.cache_reuse.hash,
            diagnostics.fallback_reason.unwrap_or("none"),
        ),
    )?;
    if let Some(stages) = &diagnostics.stages {
        write_line(
            out,
            &format!(
                "index stages: discover {:.2} ms, load {:.2} ms, read/extract {:.2} ms, graph {:.2} ms, save index {:.2} ms, save sidecars {:.2} ms, total {:.2} ms",
                stages.discover_ms,
                stages.load_existing_ms,
                stages.read_extract_ms,
                stages.graph_ms,
                stages.save_index_ms,
                stages.save_sidecars_ms,
                stages.total_ms,
            ),
        )?;
    }
    Ok(())
}

fn render_stats<W: Write>(
    out: &mut W,
    json_output: bool,
    summary: &StatsSummary,
    health: &build::IndexHealth,
) -> Result<(), String> {
    if json_output {
        let record = json!({
            "type": "index_stats",
            "files": summary.files,
            "symbols": summary.symbols,
            "imports": summary.imports,
            "raw_calls": summary.raw_calls,
            "edges": summary.edges,
            "schema_version": summary.schema_version,
            "index_size": summary.index_size,
            "health": health,
        });
        return write_line(out, &record.to_string());
    }
    let line = format!(
        "index: files {}, symbols {}, imports {}, edges {}, schema version {}, size {} bytes",
        summary.files,
        summary.symbols,
        summary.imports,
        summary.edges,
        summary.schema_version,
        summary.index_size,
    );
    write_line(out, &line)?;
    render_health(out, health)
}

fn render_health<W: Write>(out: &mut W, health: &build::IndexHealth) -> Result<(), String> {
    write_line(
        out,
        &format!(
            "index health: generation {}, stamp {}, metadata {}, archive validation {} ({:.2} ms load, {:.2} ms metadata)",
            &health.generation[..12],
            health.stamp_status.as_str(),
            health.metadata_status.as_str(),
            health.archive_validation,
            health.archive_load_ms,
            health.metadata_load_ms,
        ),
    )
}

fn render_check<W: Write>(
    out: &mut W,
    json_output: bool,
    summary: &CheckSummary,
    diagnostics: Option<&build::CheckDiagnostics>,
) -> Result<(), String> {
    if json_output {
        let schema_version = summary
            .schema_version
            .map(Value::from)
            .unwrap_or(Value::Null);
        let message = summary
            .message
            .as_deref()
            .map(Value::from)
            .unwrap_or(Value::Null);
        let record = json!({
            "type": "index_check",
            "status": summary.status.as_str(),
            "added": summary.added,
            "modified": summary.modified,
            "removed": summary.removed,
            "files_total": summary.files_total,
            "schema_version": schema_version,
            "index_size": summary.index_size,
            "message": message,
            "health": diagnostics.map(|diagnostics| &diagnostics.health),
            "source_validation": diagnostics.map(|diagnostics| &diagnostics.source),
        });
        return write_line(out, &record.to_string());
    }
    let line = match summary.status {
        CheckStatus::Fresh => format!(
            "index: fresh (files {}, schema version {})",
            summary.files_total,
            summary
                .schema_version
                .map(|version| version.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
        ),
        CheckStatus::Stale => format!(
            "index: stale (added {}, modified {}, removed {})",
            summary.added, summary.modified, summary.removed,
        ),
        CheckStatus::Missing => "index: missing (run 'ripseek index' to build)".to_string(),
        CheckStatus::Corrupt => format!(
            "index: corrupt ({})",
            summary.message.as_deref().unwrap_or("invalid index")
        ),
    };
    write_line(out, &line)?;
    if let Some(build::CheckDiagnostics { health, source }) = diagnostics {
        render_health(out, health)?;
        write_line(
            out,
            &format!(
                "source validation: {} metadata matches, {} content checks, {} skipped ({:.2} ms walk, {:.2} ms validation)",
                source.metadata_matches,
                source.contents_checked,
                source.skipped_candidates,
                source.walk_ms,
                source.validation_ms,
            ),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hash;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root() -> std::path::PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ripseek-index-mod-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn skips_ignored_hard_skipped_binary_large_and_unsupported_files() {
        let root = temp_root();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::create_dir_all(root.join("build")).unwrap();
        fs::create_dir_all(root.join(".gradle")).unwrap();
        fs::create_dir_all(root.join(".ripseek")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();

        fs::write(root.join(".gitignore"), "ignored.rs\n").unwrap();
        fs::write(
            root.join("src/main.rs"),
            "fn main() { helper(); }\nfn helper() {}\n",
        )
        .unwrap();
        fs::write(root.join("ignored.rs"), "fn ignored() {}\n").unwrap();

        let mut binary = vec![0u8; 16];
        binary[0] = b'f';
        fs::write(root.join("src/binary.rs"), binary).unwrap();
        fs::write(root.join("src/invalid_utf8.rs"), [0xff, 0xfe, 0xfd]).unwrap();
        fs::write(root.join("src/notes.txt"), "not a supported language\n").unwrap();
        fs::write(
            root.join("src/huge.rs"),
            vec![b'a'; MAX_INDEX_FILE_BYTES as usize + 1],
        )
        .unwrap();
        fs::write(root.join("target/skipped.rs"), "fn skipped() {}\n").unwrap();
        fs::write(root.join("node_modules/skipped.rs"), "fn skipped() {}\n").unwrap();
        fs::write(root.join("build/skipped.rs"), "fn skipped() {}\n").unwrap();
        fs::write(root.join(".gradle/skipped.rs"), "fn skipped() {}\n").unwrap();
        fs::write(root.join(".ripseek/skipped.rs"), "fn skipped() {}\n").unwrap();
        fs::write(root.join(".git/skipped.rs"), "fn skipped() {}\n").unwrap();

        let summary = build_index(&root, false).unwrap();
        assert_eq!(summary.files_total, 1, "{summary:?}");
        assert_eq!(summary.files_indexed, 1);
        assert_eq!(summary.symbols, 2);
        assert_eq!(summary.edges, 1);

        let mapped = store::load_index(&store::index_path(&root)).unwrap();
        let archived = mapped.archived().unwrap();
        let files = archived.files.as_slice();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path.as_str(), "src/main.rs");
        assert_eq!(files[0].language.as_str(), "rust");
        assert_eq!(files[0].line_count.to_native(), 2);
        assert_eq!(
            files[0].hash.as_str(),
            hash::hash_bytes(b"fn main() { helper(); }\nfn helper() {}\n")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rebuild_reports_all_files_indexed_and_removes_stale_cache() {
        let root = temp_root();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "fn a() {}\nfn b() { a(); }\n").unwrap();
        let first = build_index(&root, false).unwrap();
        assert!(first.rebuilt);
        assert_eq!(first.files_indexed, 1);

        fs::write(root.join("src/lib.rs"), "fn a() {}\n").unwrap();
        let rebuilt = build_index(&root, true).unwrap();
        assert!(rebuilt.rebuilt);
        assert_eq!(rebuilt.files_indexed, 1);
        assert_eq!(rebuilt.files_reused, 0);
        assert_eq!(rebuilt.files_removed, 0);
        assert_eq!(rebuilt.symbols, 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn renders_single_line_json_for_build_stats_and_check() {
        let root = temp_root();
        fs::write(root.join("lib.rs"), "fn main() {}\n").unwrap();
        let mut out = Vec::new();
        let code = run_at(&root, false, false, false, true, &mut out).unwrap();
        assert_eq!(code, 0);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1);
        let record: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(record["type"], "index");
        assert_eq!(record["files_indexed"], 1);

        let mut out = Vec::new();
        let code = run_at(&root, false, true, false, true, &mut out).unwrap();
        assert_eq!(code, 0);
        let record: Value = serde_json::from_str(String::from_utf8(out).unwrap().trim()).unwrap();
        assert_eq!(record["type"], "index_stats");
        assert_eq!(record["schema_version"], SCHEMA_VERSION);

        let mut out = Vec::new();
        let code = run_at(&root, false, false, true, true, &mut out).unwrap();
        assert_eq!(code, 0);
        let record: Value = serde_json::from_str(String::from_utf8(out).unwrap().trim()).unwrap();
        assert_eq!(record["type"], "index_check");
        assert_eq!(record["status"], "fresh");

        let _ = fs::remove_dir_all(&root);
    }
}
