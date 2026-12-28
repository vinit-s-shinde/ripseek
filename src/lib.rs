pub mod ast;
pub mod cli;
pub mod index;
pub mod lang;
mod loc;
pub mod mcp;
mod recovery;
pub mod search;
pub mod tools;
mod work;

// Keep the original flat module paths working for library and bench callers.
pub use ast::{map, sym, syntax};
pub use search::{dedup, matcher, output, searcher, shape, walker};
pub use tools::{edit, err, git, hash, hooks, memory, read, report, setup, test, undo};

pub use cli::{Cli, Commands};
pub use search::searcher::{
    HitPath, SearchConfig, SearchContext, SearchHit, SearchMode, SearchStats, StatsSnapshot,
};

use crate::recovery::{Failure, Recovery};
use crate::search::matcher::{build_matcher, wants_case_insensitive, OUTLINE_PATTERN};
use crate::search::output::Renderer;
use crate::search::searcher::{process_entry, Scratch};
use crate::search::walker::{build_walker, run_walk};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::Instant;

/// Execute a parsed CLI invocation, returning the process exit code.
pub fn execute(mut cli: Cli) -> Result<i32, String> {
    lang::begin_request();
    if let Some(command) = cli.command.take() {
        match command {
            Commands::Map(args) => {
                map::run(args).map_err(|message| {
                    recovery::cli_path_hint(message, "PATH", "file or directory")
                })?;
                Ok(0)
            }
            Commands::Read(args) => read::run(args),
            Commands::Edit(args) => {
                edit::run(args)?;
                Ok(0)
            }
            Commands::Err(args) => err::run(args),
            Commands::Setup(args) => {
                setup::run(args)?;
                Ok(0)
            }
            Commands::Report(args) => {
                report::run(args)?;
                Ok(0)
            }
            Commands::Sym(args) => {
                sym::run(args).map_err(|message| {
                    recovery::cli_path_hint(message, "--path", "file or directory")
                })?;
                Ok(0)
            }
            Commands::Diff(args) => {
                git::run_diff(args)?;
                Ok(0)
            }
            Commands::Blame(args) => {
                git::run_blame(args)?;
                Ok(0)
            }
            Commands::Undo(args) => {
                undo::run(args)?;
                Ok(0)
            }
            Commands::Memory(args) => {
                memory::run(args)?;
                Ok(0)
            }
            Commands::Index(args) => index::run(args)
                .map_err(|message| recovery::cli_path_hint(message, "PATH", "directory")),
            Commands::Impact(args) => index::impact::run(args)
                .map_err(|message| recovery::cli_path_hint(message, "PATH", "directory")),
            Commands::Test(args) => test::run(args),
            Commands::Pack(args) => index::pack::run(args)
                .map_err(|message| recovery::cli_path_hint(message, "PATH", "directory")),
            Commands::Serve(args) => mcp::run(args),
            Commands::Lang(args) => lang::run(args),
            Commands::Update(args) => tools::update::run(args),
        }
    } else if cli.loc {
        loc::run_search(&cli)
    } else {
        run_search(&cli)?;
        Ok(0)
    }
}

/// Execute a parsed CLI invocation, treating any non-zero subcommand status
/// as a standard error.
pub fn run(cli: Cli) -> Result<(), String> {
    match execute(cli)? {
        0 => Ok(()),
        code => Err(format!("command exited with status {code}")),
    }
}

/// One search invocation, decoupled from CLI parsing so the MCP server reuses
/// the exact same engine.
#[derive(Debug, Clone)]
pub struct SearchRequest {
    pub pattern: String,
    pub roots: Vec<PathBuf>,
    pub ext: Option<String>,
    pub types: Vec<String>,
    pub mode: SearchMode,
    pub agent: bool,
    pub json: bool,
    pub max_tokens: Option<usize>,
    pub outline: bool,
    pub max_results: Option<usize>,
    pub max_count: Option<usize>,
    pub threads: Option<usize>,
    pub fixed_strings: bool,
    pub ignore_case: bool,
    pub case_sensitive: bool,
    pub context: usize,
    pub context_before: usize,
    pub context_after: usize,
    pub max_filesize: Option<u64>,
    pub globs: Vec<String>,
    pub hidden: bool,
    pub no_ignore: bool,
    pub follow: bool,
    pub sort: bool,
    pub shape: bool,
    pub dedup: bool,
    pub stats: bool,
    pub timings: bool,
}

impl SearchRequest {
    /// Build a request from parsed CLI arguments, including the `--outline`
    /// convenience that treats an existing lone argument as a search root.
    pub fn from_cli(cli: &Cli) -> Self {
        let mut pattern = cli.pattern.clone().unwrap_or_default();
        let mut roots = cli.paths.clone();
        if cli.outline && !pattern.is_empty() {
            let candidate_path = std::path::Path::new(&pattern);
            if candidate_path.exists() {
                roots.insert(0, candidate_path.to_path_buf());
                pattern.clear();
            }
        }
        Self {
            pattern,
            roots,
            ext: cli.ext.clone(),
            types: cli.types.clone(),
            mode: search_mode(cli),
            agent: cli.agent,
            json: cli.json,
            max_tokens: cli.max_tokens,
            outline: cli.outline,
            max_results: cli.max_results,
            max_count: cli.max_count,
            threads: cli.threads,
            fixed_strings: cli.fixed_strings,
            ignore_case: cli.ignore_case,
            case_sensitive: cli.case_sensitive,
            context: cli.context,
            context_before: cli.context_before,
            context_after: cli.context_after,
            max_filesize: cli.max_filesize,
            globs: cli.globs.clone(),
            hidden: cli.hidden,
            no_ignore: cli.no_ignore,
            follow: cli.follow,
            sort: cli.sort,
            shape: cli.shape,
            dedup: cli.dedup,
            stats: cli.stats,
            timings: cli.timings,
        }
    }
}

/// Rendered search output plus optional scan statistics.
#[derive(Debug, Clone)]
pub struct SearchOutput {
    pub rendered: String,
    pub stats: Option<String>,
}

/// Run one search request and capture its rendered output and statistics
/// instead of writing to the process streams.
pub fn search_text(request: &SearchRequest) -> Result<SearchOutput, String> {
    search_text_with_provider(request, None, false)
        .map(|(output, _)| output)
        .map_err(|error| error.message)
}

/// Run one search request, optionally reusing a warm index for `--shape`.
pub(crate) fn search_text_with_provider(
    request: &SearchRequest,
    provider: Option<&dyn crate::index::reuse::WarmIndexProvider>,
    explain_no_match: bool,
) -> Result<(SearchOutput, Option<serde_json::Value>), Failure> {
    let mut buffer = Vec::new();
    let completed = search_with_writer(request, provider, &mut buffer, false, explain_no_match)?;
    let rendered = String::from_utf8(buffer)
        .map_err(|err| format!("search produced invalid UTF-8 output: {err}"))?;
    Ok((
        SearchOutput {
            rendered,
            stats: completed.stats,
        },
        completed.no_match,
    ))
}

#[derive(Debug)]
struct SearchCompletion {
    stats: Option<String>,
    no_match: Option<serde_json::Value>,
    reuse: Option<crate::index::reuse::ReuseDiagnostics>,
}

fn search_with_writer(
    request: &SearchRequest,
    provider: Option<&dyn crate::index::reuse::WarmIndexProvider>,
    writer: impl Write,
    cli_output: bool,
    explain_no_match: bool,
) -> Result<SearchCompletion, Failure> {
    let start = Instant::now();
    let pattern = request.pattern.as_str();
    let mut roots = request.roots.clone();
    if roots.is_empty() {
        roots.push(PathBuf::from("."));
    }

    let case_insensitive = wants_case_insensitive(
        pattern,
        request.fixed_strings,
        request.ignore_case,
        request.case_sensitive,
    );

    let matcher = build_matcher(pattern, request.fixed_strings, case_insensitive)
        .map_err(|err| search::diagnostics::pattern_error(pattern, err))?;
    if explain_no_match {
        search::diagnostics::check_roots(&roots)?;
    }
    let outline = if request.outline {
        Some(
            build_matcher(OUTLINE_PATTERN, false, false)
                .expect("the built-in outline pattern is a valid regex"),
        )
    } else {
        None
    };

    let mode = request.mode;
    let type_extensions = resolve_types(&request.types).map_err(|message| {
        Failure::with(
            message,
            Recovery::new(
                "invalid_argument",
                "types",
                format!(
                    "Choose a supported type: {}.",
                    cli::SUPPORTED_TYPES.join(", ")
                ),
            ),
        )
    })?;
    let mut builder = build_walker(
        &roots,
        &request.globs,
        request.hidden,
        request.no_ignore,
        request.follow,
    )?;

    let max_results = request
        .max_results
        .unwrap_or(if request.agent { 100 } else { usize::MAX });

    let config = SearchConfig {
        matcher,
        outline,
        ext_filter: request
            .ext
            .as_deref()
            .map(|ext| ext.trim_start_matches('.').to_ascii_lowercase()),
        type_extensions,
        max_filesize: request.max_filesize,
        max_results,
        max_count: if matches!(mode, SearchMode::Content | SearchMode::Count) {
            request.max_count
        } else {
            None
        },
        context: if mode == SearchMode::Content {
            request.context
        } else {
            0
        },
        context_before: if mode == SearchMode::Content {
            request.context_before
        } else {
            0
        },
        context_after: if mode == SearchMode::Content {
            request.context_after
        } else {
            0
        },
        mode,
    };

    let collect_hits = request.sort || request.shape || request.dedup;
    if cli_output && !collect_hits && mode != SearchMode::FileNames {
        builder.skip_stdout(true);
    }
    let stats = SearchStats::tracking_failures(explain_no_match);
    let match_count = AtomicUsize::new(0);
    let worker_stop = work::stop_flag();
    let local_stop = AtomicBool::new(false);
    let stop = worker_stop.as_deref().unwrap_or(&local_stop);
    let mut renderer = Renderer::new(
        writer,
        request.json,
        request.agent,
        mode,
        request.max_tokens,
    );
    let explicit_file = roots.len() == 1
        && std::fs::symlink_metadata(&roots[0]).is_ok_and(|metadata| metadata.is_file());
    let mut hits = if explicit_file || worker_stop.is_some() {
        // Single files and MCP requests reuse the calling worker. Consume
        // one file at a time without a producer thread or another walker pool.
        if !explicit_file && needs_sorted_walk(request, max_results, &roots) {
            builder.sort_by_file_path(|a, b| a.cmp(b));
        }
        let mut hits = Vec::new();
        let mut scratch = Scratch::new();
        for entry in builder.build() {
            let batch = OnceLock::new();
            let ctx = SearchContext {
                config: &config,
                tx: &batch,
                match_count: &match_count,
                stop,
                stats: &stats,
            };
            let state = process_entry(entry, &ctx, &mut scratch);
            if let Some(batch) = batch.into_inner() {
                if collect_hits || explicit_file {
                    hits.extend(batch);
                } else {
                    for hit in batch {
                        renderer.render(&hit);
                        if renderer.stopped() {
                            break;
                        }
                    }
                }
            }
            if renderer.stopped() || matches!(state, ignore::WalkState::Quit) {
                break;
            }
        }
        work::checkpoint()?;
        hits
    } else {
        let threads = request.threads.unwrap_or_else(default_threads);
        let sorted_walk = needs_sorted_walk(request, max_results, &roots);
        let worker_threads = if sorted_walk { 1 } else { threads };
        // Each worker publishes complete files so invalid text can be discarded
        // and context lines from different files cannot interleave. Backpressure
        // bounds the number of these file buffers waiting for the consumer.
        let queue_capacity = worker_threads.clamp(1, 8);
        let (tx, rx) = mpsc::sync_channel::<Vec<SearchHit>>(queue_capacity);
        std::thread::scope(|scope| -> Result<Vec<SearchHit>, String> {
            let (stats, match_count) = (&stats, &match_count);
            let config = &config;
            let producer = scope.spawn(move || {
                let ctx = SearchContext {
                    config,
                    tx: &tx,
                    match_count,
                    stop,
                    stats,
                };
                run_walk(
                    builder,
                    sorted_walk,
                    worker_threads,
                    Scratch::new,
                    |entry, scratch| process_entry(entry, &ctx, scratch),
                );
            });

            let results = rx.into_iter().flatten();
            let hits = if collect_hits {
                results.collect()
            } else {
                for hit in results {
                    renderer.render(&hit);
                    if renderer.stopped() {
                        stop.store(true, Ordering::Relaxed);
                        // Dropping the receiver wakes workers blocked on a send.
                        break;
                    }
                }
                Vec::new()
            };
            producer
                .join()
                .map_err(|_| "search thread panicked".to_string())?;
            Ok(hits)
        })?
    };

    if request.sort {
        hits.sort_by(|a, b| {
            a.path()
                .cmp(b.path())
                .then_with(|| a.line_num().cmp(&b.line_num()))
        });
    }
    if request.dedup {
        hits = dedup::dedup_hits(hits);
    }
    let mut reuse_diagnostics = (request.timings && request.shape)
        .then(|| crate::index::reuse::ReuseDiagnostics::new("search_shape"));
    if request.shape {
        for root in &roots {
            crate::lang::require(root)?;
        }
        if !hits
            .iter()
            .any(|hit| crate::syntax::LanguageId::from_path(hit.path()).is_some())
        {
            for hit in &hits {
                crate::lang::require(hit.path())?;
            }
        }
        hits = shape::shape_hits_with_index_detailed(
            hits,
            &roots,
            provider,
            reuse_diagnostics.as_mut(),
        );
    }
    if let Some(diagnostics) = reuse_diagnostics.as_mut() {
        diagnostics.finish();
    }

    for hit in hits {
        renderer.render(&hit);
        if renderer.stopped() {
            break;
        }
    }
    let no_match = if explain_no_match && match_count.load(Ordering::Relaxed) == 0 {
        if stats.failed() {
            return Err(Failure::with(
                "search could not read one or more entries",
                Recovery::none("search_execution", "paths"),
            ));
        }
        if config.max_results > 0 && config.max_count != Some(0) {
            Some(search::diagnostics::no_match_record(
                request,
                &roots,
                &config,
                case_insensitive,
                stats.snapshot(),
            )?)
        } else {
            None
        }
    } else {
        None
    };
    if cli_output {
        if let Some(record) = &no_match {
            let line = if request.json {
                record.to_string()
            } else {
                format!("search_no_match\t{record}")
            };
            renderer.write_record(&line);
        }
    }
    renderer
        .finish(start.elapsed().as_secs_f64() * 1000.0)
        .map_err(|err| format!("failed to write output: {err}"))?;

    Ok(SearchCompletion {
        stats: request.stats.then(|| {
            crate::search::output::stats_text(
                &stats.snapshot(),
                start.elapsed().as_secs_f64() * 1000.0,
            )
        }),
        no_match,
        reuse: reuse_diagnostics,
    })
}

fn needs_sorted_walk(request: &SearchRequest, max_results: usize, roots: &[PathBuf]) -> bool {
    if !request.sort {
        return false;
    }

    // A finite cap selects hits in traversal order. The parallel walker also
    // handles root symlinks and symlink loops differently from the sorted walk.
    if max_results != usize::MAX
        || request.follow
        || roots.iter().any(|root| {
            std::fs::symlink_metadata(root).is_ok_and(|meta| meta.file_type().is_symlink())
        })
    {
        return true;
    }

    // Path ordering normalizes separators and interior dots. When overlapping
    // roots can produce differently spelled paths that compare equal, retain
    // root order for the stable final sort.
    if roots.len() < 2 {
        return false;
    }

    let mut ordered_roots: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
    ordered_roots.sort_unstable();
    let mut ancestors: Vec<&Path> = Vec::new();
    for root in ordered_roots {
        while let Some(&ancestor) = ancestors.last() {
            let Ok(suffix) = root.strip_prefix(ancestor) else {
                ancestors.pop();
                continue;
            };
            let reconstructed = if suffix.as_os_str().is_empty() {
                ancestor.to_path_buf()
            } else {
                ancestor.join(suffix)
            };
            if reconstructed.as_os_str() != root.as_os_str() {
                return true;
            }
            break;
        }
        ancestors.push(root);
    }
    false
}

fn run_search(cli: &Cli) -> Result<(), String> {
    let request = SearchRequest::from_cli(cli);
    let stdout = io::stdout();
    let out = BufWriter::new(stdout.lock());
    let completed = search_with_writer(&request, None, out, true, cli.explain_no_match)
        .map_err(|mut error| {
            if let Some(recovery) = error.recovery.as_mut() {
                if recovery.category == "invalid_pattern" {
                    recovery.suggestions = vec![
                        "Correct the regex, or pass --fixed-strings (-F) to search for the pattern literally.".to_string(),
                    ];
                }
            }
            error.with_hint()
        })?;
    if let Some(stats) = completed.stats {
        eprint!("{stats}");
    }
    if let Some(diagnostics) = completed.reuse {
        eprintln!("{}", diagnostics.to_json_line());
    }
    Ok(())
}

fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
}

fn search_mode(cli: &Cli) -> SearchMode {
    if cli.files {
        SearchMode::FileNames
    } else if cli.files_with_matches {
        SearchMode::FilesWithMatches
    } else if cli.files_without_match {
        SearchMode::FilesWithoutMatch
    } else if cli.count {
        SearchMode::Count
    } else {
        SearchMode::Content
    }
}

fn resolve_types(types: &[String]) -> Result<Option<Vec<&'static str>>, String> {
    if types.is_empty() {
        return Ok(None);
    }

    let mut extensions: Vec<&'static str> = Vec::new();
    for name in types {
        let Some(found) = cli::type_extensions(name) else {
            return Err(format!(
                "Unknown type '{name}'. Supported types: {}",
                cli::SUPPORTED_TYPES.join(", ")
            ));
        };
        for extension in found {
            if !extensions.contains(extension) {
                extensions.push(*extension);
            }
        }
    }
    Ok(Some(extensions))
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn uncapped_sorted_walk_initializes_multiple_workers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sample.txt"), "needle\n").unwrap();
        let roots = [dir.path().to_path_buf()];
        let cli = Cli::parse_from(["ripseek", "--sort", "-j", "4", "needle"]);
        let request = SearchRequest::from_cli(&cli);
        let builder = build_walker(&roots, &[], false, false, false).unwrap();
        let workers = AtomicUsize::new(0);
        run_walk(
            builder,
            needs_sorted_walk(&request, usize::MAX, &roots),
            request.threads.unwrap(),
            || {
                workers.fetch_add(1, Ordering::Relaxed);
            },
            |_, _| ignore::WalkState::Continue,
        );
        assert!(workers.load(Ordering::Relaxed) >= 4);
        assert!(needs_sorted_walk(&request, 100, &roots));
    }

    #[test]
    fn search_returns_record_write_errors_even_if_the_writer_recovers() {
        struct FailOnce {
            writes: usize,
        }

        impl Write for FailOnce {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.writes += 1;
                if self.writes == 1 {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "test pipe closed",
                    ));
                }
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        for index in 0..24 {
            std::fs::write(dir.path().join(format!("{index}.txt")), "needle\n").unwrap();
        }
        for flags in [&[][..], &["--sort"][..]] {
            let cli = Cli::parse_from(
                [
                    "ripseek",
                    "-j",
                    "4",
                    "--json",
                    "needle",
                    dir.path().to_str().unwrap(),
                ]
                .into_iter()
                .chain(flags.iter().copied()),
            );
            let request = SearchRequest::from_cli(&cli);
            let mut writer = FailOnce { writes: 0 };
            let err = search_with_writer(&request, None, &mut writer, false, false).unwrap_err();
            assert_eq!(err.message, "failed to write output: test pipe closed");
            assert_eq!(writer.writes, 1);
        }
    }
}
