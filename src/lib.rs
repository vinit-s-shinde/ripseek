pub mod ast;
pub mod cli;
pub mod index;
pub mod search;
pub mod tools;

// Keep the original flat module paths working for library and bench callers.
pub use ast::{map, sym, syntax};
pub use search::{dedup, matcher, output, searcher, shape, walker};
pub use tools::{edit, err, git, hash, hooks, memory, read, report, setup, undo};

pub use cli::{Cli, Commands};
pub use search::searcher::{
    SearchConfig, SearchContext, SearchHit, SearchMode, SearchStats, StatsSnapshot,
};

use crate::search::matcher::{build_matcher, wants_case_insensitive, OUTLINE_PATTERN};
use crate::search::output::Renderer;
use crate::search::searcher::{process_entry, Scratch};
use crate::search::walker::{build_walker, run_walk};
use std::io::{self, BufWriter};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

/// Execute a parsed CLI invocation, returning the process exit code.
pub fn execute(mut cli: Cli) -> Result<i32, String> {
    if let Some(command) = cli.command.take() {
        match command {
            Commands::Map(args) => {
                map::run(args)?;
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
                sym::run(args)?;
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
            Commands::Index(args) => index::run(args),
            Commands::Impact(args) => index::impact::run(args),
            Commands::Pack(args) => index::pack::run(args),
        }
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

fn run_search(cli: &Cli) -> Result<(), String> {
    let start = Instant::now();

    // `--outline` may be used without a pattern; an empty matcher accepts
    // every line and leaves the definition filter in charge. With no explicit
    // path, a lone argument that names a real file or directory is treated as
    // the search root so `ripseek --outline src` does the obvious thing.
    let mut pattern = cli.pattern.as_deref().unwrap_or("");
    let mut root = cli
        .path
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    if cli.outline && cli.path.is_none() {
        if let Some(candidate) = cli.pattern.as_deref() {
            let candidate_path = std::path::Path::new(candidate);
            if candidate_path.exists() {
                root = candidate_path.to_path_buf();
                pattern = "";
            }
        }
    }

    let case_insensitive = wants_case_insensitive(
        pattern,
        cli.fixed_strings,
        cli.ignore_case,
        cli.case_sensitive,
    );

    let matcher = build_matcher(pattern, cli.fixed_strings, case_insensitive)
        .map_err(|err| format!("Invalid regex pattern '{pattern}': {err}"))?;
    let outline = if cli.outline {
        Some(
            build_matcher(OUTLINE_PATTERN, false, false)
                .expect("the built-in outline pattern is a valid regex"),
        )
    } else {
        None
    };

    let mode = search_mode(cli);
    let type_extensions = resolve_types(&cli.types)?;
    let builder = build_walker(&root, &cli.globs, cli.hidden, cli.no_ignore, cli.follow)?;

    let max_results = cli
        .max_results
        .unwrap_or(if cli.agent { 100 } else { usize::MAX });

    let config = SearchConfig {
        matcher,
        outline,
        ext_filter: cli
            .ext
            .as_deref()
            .map(|ext| ext.trim_start_matches('.').to_ascii_lowercase()),
        type_extensions,
        max_filesize: cli.max_filesize,
        max_results,
        max_count: if matches!(mode, SearchMode::Content | SearchMode::Count) {
            cli.max_count
        } else {
            None
        },
        context: if mode == SearchMode::Content {
            cli.context
        } else {
            0
        },
        mode,
    };

    let threads = cli.threads.unwrap_or_else(default_threads);
    let worker_threads = if cli.sort { 1 } else { threads };
    let stats = SearchStats::new();
    let match_count = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);

    if cli.sort || cli.shape || cli.dedup {
        // Sorting and post-processing need every hit in memory anyway, so an
        // unbounded channel keeps this path simple without affecting the
        // bounded parallel path used for plain searches.
        let (tx, rx) = mpsc::channel::<Vec<SearchHit>>();
        let ctx = SearchContext {
            config: &config,
            tx: &tx,
            match_count: &match_count,
            stop: &stop,
            stats: &stats,
        };

        run_walk(
            builder,
            cli.sort,
            worker_threads,
            Scratch::new,
            |entry, scratch| process_entry(entry, &ctx, scratch),
        );
        drop(tx);

        let mut hits: Vec<SearchHit> = rx.into_iter().flatten().collect();
        if cli.sort {
            hits.sort_by(|a, b| {
                a.path()
                    .cmp(b.path())
                    .then_with(|| a.line_num().cmp(&b.line_num()))
            });
        }
        if cli.dedup {
            hits = dedup::dedup_hits(hits);
        }
        if cli.shape {
            hits = shape::shape_hits(hits);
        }

        let stdout = io::stdout();
        let mut renderer = Renderer::new(
            BufWriter::new(stdout.lock()),
            cli.json,
            cli.agent,
            mode,
            cli.max_tokens,
        );
        for hit in &hits {
            renderer.render(hit);
            if renderer.stopped() {
                break;
            }
        }
        renderer
            .finish(start.elapsed().as_secs_f64() * 1000.0)
            .map_err(|err| format!("failed to write output: {err}"))?;
    } else {
        // Per-file batches travel through a bounded queue while a dedicated
        // consumer drains to stdout. This keeps memory flat on huge scans.
        let queue_capacity = worker_threads.saturating_mul(4).max(8);
        let (tx, rx) = mpsc::sync_channel::<Vec<SearchHit>>(queue_capacity);

        let json = cli.json;
        let agent = cli.agent;
        let max_tokens = cli.max_tokens;

        std::thread::scope(|scope| -> Result<(), String> {
            let stop_flag = &stop;
            let consumer = scope.spawn(move || -> Result<(), String> {
                let stdout = io::stdout();
                let mut renderer =
                    Renderer::new(BufWriter::new(stdout.lock()), json, agent, mode, max_tokens);
                for group in rx {
                    if renderer.stopped() {
                        continue;
                    }
                    for hit in &group {
                        renderer.render(hit);
                        if renderer.stopped() {
                            stop_flag.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
                renderer
                    .finish(start.elapsed().as_secs_f64() * 1000.0)
                    .map_err(|err| format!("failed to write output: {err}"))
            });

            {
                let ctx = SearchContext {
                    config: &config,
                    tx: &tx,
                    match_count: &match_count,
                    stop: &stop,
                    stats: &stats,
                };

                run_walk(
                    builder,
                    false,
                    worker_threads,
                    Scratch::new,
                    |entry, scratch| process_entry(entry, &ctx, scratch),
                );
            }
            drop(tx);

            consumer
                .join()
                .map_err(|_| "output thread panicked".to_string())?
        })?;
    }

    if cli.stats {
        crate::search::output::print_stats(
            &stats.snapshot(),
            start.elapsed().as_secs_f64() * 1000.0,
        );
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
