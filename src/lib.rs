pub mod ast;
pub mod cli;
pub mod index;
pub mod lang;
mod loc;
pub mod mcp;
pub mod search;
pub mod tools;

// Keep the original flat module paths working for library and bench callers.
pub use ast::{map, sym, syntax};
pub use search::{dedup, matcher, output, searcher, shape, walker};
pub use tools::{edit, err, git, hash, hooks, memory, read, report, setup, test, undo};

pub use cli::{Cli, Commands};
pub use search::searcher::{
    SearchConfig, SearchContext, SearchHit, SearchMode, SearchStats, StatsSnapshot,
};

use crate::search::matcher::{build_matcher, wants_case_insensitive, OUTLINE_PATTERN};
use crate::search::output::Renderer;
use crate::search::searcher::{process_entry, Scratch};
use crate::search::walker::{build_walker, run_walk};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

/// Execute a parsed CLI invocation, returning the process exit code.
pub fn execute(mut cli: Cli) -> Result<i32, String> {
    lang::begin_request();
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
            Commands::Test(args) => test::run(args),
            Commands::Pack(args) => index::pack::run(args),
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
    search_text_with_provider(request, None)
}

/// Run one search request, optionally reusing a warm index for `--shape`.
pub(crate) fn search_text_with_provider(
    request: &SearchRequest,
    provider: Option<&dyn crate::index::reuse::WarmIndexProvider>,
) -> Result<SearchOutput, String> {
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
        .map_err(|err| format!("Invalid regex pattern '{pattern}': {err}"))?;
    let outline = if request.outline {
        Some(
            build_matcher(OUTLINE_PATTERN, false, false)
                .expect("the built-in outline pattern is a valid regex"),
        )
    } else {
        None
    };

    let mode = request.mode;
    let type_extensions = resolve_types(&request.types)?;
    let builder = build_walker(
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

    let threads = request.threads.unwrap_or_else(default_threads);
    let worker_threads = if request.sort { 1 } else { threads };
    let stats = SearchStats::new();
    let match_count = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);

    let rendered: Vec<u8> = if request.sort || request.shape || request.dedup {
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
            request.sort,
            worker_threads,
            Scratch::new,
            |entry, scratch| process_entry(entry, &ctx, scratch),
        );
        drop(tx);

        let mut hits: Vec<SearchHit> = rx.into_iter().flatten().collect();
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
            hits = shape::shape_hits_with_index(hits, &roots, provider);
        }

        let mut buffer = Vec::new();
        let mut renderer = Renderer::new(
            &mut buffer,
            request.json,
            request.agent,
            mode,
            request.max_tokens,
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
        buffer
    } else {
        // Per-file batches travel through a bounded queue while a dedicated
        // consumer drains the output. This keeps memory flat on huge scans.
        let queue_capacity = worker_threads.saturating_mul(4).max(8);
        let (tx, rx) = mpsc::sync_channel::<Vec<SearchHit>>(queue_capacity);

        let json = request.json;
        let agent = request.agent;
        let max_tokens = request.max_tokens;

        std::thread::scope(|scope| -> Result<Vec<u8>, String> {
            let stop_flag = &stop;
            let consumer = scope.spawn(move || -> Result<Vec<u8>, String> {
                let mut buffer = Vec::new();
                let mut renderer = Renderer::new(&mut buffer, json, agent, mode, max_tokens);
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
                    .map_err(|err| format!("failed to write output: {err}"))?;
                Ok(buffer)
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
        })?
    };

    let stats = if request.stats {
        Some(crate::search::output::stats_text(
            &stats.snapshot(),
            start.elapsed().as_secs_f64() * 1000.0,
        ))
    } else {
        None
    };

    let rendered = String::from_utf8(rendered)
        .map_err(|err| format!("search produced invalid UTF-8 output: {err}"))?;
    Ok(SearchOutput { rendered, stats })
}

fn run_search(cli: &Cli) -> Result<(), String> {
    let request = SearchRequest::from_cli(cli);
    let output = search_text(&request)?;

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    out.write_all(output.rendered.as_bytes())
        .map_err(|err| format!("failed to write output: {err}"))?;
    out.flush()
        .map_err(|err| format!("failed to write output: {err}"))?;

    if let Some(stats) = output.stats {
        eprint!("{stats}");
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
