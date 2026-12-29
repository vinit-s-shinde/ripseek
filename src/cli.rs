use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

/// High-performance, multi-core CLI code and file searcher.
#[derive(Parser, Debug)]
#[command(
    group(clap::ArgGroup::new("machine_output").args(["json", "agent"]).multiple(true)),
    name = "ripseek",
    version,
    about,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
pub struct Cli {
    /// Regex or text pattern to search for (optional with --outline)
    #[arg(required_unless_present = "outline")]
    pub pattern: Option<String>,

    /// Directories or files to search (default: .)
    #[arg(value_name = "PATHS")]
    pub paths: Vec<PathBuf>,

    /// Optional file extension filter (case-insensitive, e.g., java, rs, py)
    #[arg(short = 'e', long = "ext")]
    pub ext: Option<String>,

    /// Only search files matching a built-in language type (repeatable)
    #[arg(short = 't', long = "type", value_name = "TYPE")]
    pub types: Vec<String>,

    /// Search by file name/path instead of file contents
    #[arg(
        short = 'f',
        long = "files",
        conflicts_with_all = ["files_with_matches", "count", "files_without_match"]
    )]
    pub files: bool,

    /// Only print paths of files that contain matches
    #[arg(
        short = 'l',
        long = "files-with-matches",
        conflicts_with_all = ["count", "files_without_match"]
    )]
    pub files_with_matches: bool,

    /// Print the number of matching lines per file
    #[arg(short = 'c', long = "count", conflicts_with = "files_without_match")]
    pub count: bool,

    /// Report physical lines by extension for files in the -c search scope (ignores PATTERN)
    #[arg(long, requires = "count", conflicts_with = "stats")]
    pub loc: bool,

    /// Only print paths of files that do not contain matches
    #[arg(
        long = "files-without-match",
        conflicts_with_all = ["files", "files_with_matches", "count"]
    )]
    pub files_without_match: bool,

    /// Output ultra-compact lines (filepath:line:trimmed_code) for AI agents
    #[arg(short = 'a', long = "agent")]
    pub agent: bool,

    /// Accept for compatibility; line numbers are always emitted
    #[arg(short = 'n', long = "line-number")]
    pub line_number: bool,

    /// Estimate output tokens (~4 chars/token) and stop cleanly at the budget
    #[arg(long = "max-tokens", value_name = "N")]
    pub max_tokens: Option<usize>,

    /// Only show common symbol definitions for a quick codebase map
    #[arg(long = "outline", conflicts_with = "files")]
    pub outline: bool,

    /// Maximum number of results to return (defaults to 100 in --agent mode)
    #[arg(short = 'm', long = "max-results")]
    pub max_results: Option<usize>,

    /// Stop searching each file after N matches (0 disables content/count hits)
    #[arg(long = "max-count", value_name = "N")]
    pub max_count: Option<usize>,

    /// Number of worker threads (defaults to logical CPUs)
    #[arg(
        short = 'j',
        long = "threads",
        value_name = "N",
        value_parser = parse_threads
    )]
    pub threads: Option<usize>,

    /// Treat the pattern as a literal string instead of a regex
    #[arg(short = 'F', long = "fixed-strings")]
    pub fixed_strings: bool,

    /// Search case-insensitively (overrides smart-case)
    #[arg(short = 'i', long = "ignore-case", conflicts_with = "case_sensitive")]
    pub ignore_case: bool,

    /// Search case-sensitively (disables smart-case)
    #[arg(short = 's', long = "case-sensitive")]
    pub case_sensitive: bool,

    /// Show N lines before and after each match
    #[arg(short = 'C', long = "context", value_name = "N", default_value_t = 0)]
    pub context: usize,

    /// Show N lines after each match
    #[arg(
        short = 'A',
        long = "after-context",
        value_name = "N",
        default_value_t = 0
    )]
    pub context_after: usize,

    /// Show N lines before each match
    #[arg(
        short = 'B',
        long = "before-context",
        value_name = "N",
        default_value_t = 0
    )]
    pub context_before: usize,

    /// Emit newline-delimited JSON records for tooling
    #[arg(long = "json")]
    pub json: bool,

    /// Report a completed search with no results in --json or --agent output
    #[arg(
        long = "explain-no-match",
        requires = "machine_output",
        conflicts_with = "loc"
    )]
    pub explain_no_match: bool,

    /// Skip files larger than SIZE (e.g. 500K, 1M, 2G)
    #[arg(
        long = "max-filesize",
        alias = "max-file-size",
        value_name = "SIZE",
        value_parser = parse_size
    )]
    pub max_filesize: Option<u64>,

    /// Include/exclude glob; prefix with ! to exclude (repeatable)
    #[arg(short = 'g', long = "glob", value_name = "GLOB")]
    pub globs: Vec<String>,

    /// Search hidden files and directories
    #[arg(long = "hidden")]
    pub hidden: bool,

    /// Do not respect .ignore or .gitignore files
    #[arg(long = "no-ignore")]
    pub no_ignore: bool,

    /// Follow symbolic links while traversing
    #[arg(long = "follow")]
    pub follow: bool,

    /// Sort results by path and line (single-threaded with a finite result cap)
    #[arg(long = "sort")]
    pub sort: bool,

    /// Attach enclosing symbol details and group noisy test/generated matches
    #[arg(
        long = "shape",
        conflicts_with_all = ["files", "files_with_matches", "count", "files_without_match"]
    )]
    pub shape: bool,

    /// Collapse near-duplicate matches into one canonical hit plus similar locations
    #[arg(
        long = "dedup",
        conflicts_with_all = ["files", "files_with_matches", "count", "files_without_match"]
    )]
    pub dedup: bool,

    /// Print scan statistics to stderr
    #[arg(long = "stats")]
    pub stats: bool,

    /// Emit reuse diagnostics and optional stage timings to stderr (with --shape)
    #[arg(long = "timings")]
    pub timings: bool,

    /// AI-agent toolkit subcommand
    #[command(subcommand)]
    pub command: Option<Commands>,
}

/// Parse process arguments, preserving Clap's usage, streams, and exit codes.
pub fn parse_for_process() -> Cli {
    let args: Vec<_> = std::env::args_os().collect();
    match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) => {
            if let Some(hint) = parse_hint(&error, &args) {
                let _ = error.print();
                eprintln!("Hint: {hint}");
                std::process::exit(error.exit_code());
            }
            error.exit();
        }
    }
}

fn parse_hint(error: &clap::Error, args: &[std::ffi::OsString]) -> Option<String> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    use clap::CommandFactory;

    let current = |key| error.get(key).map(ToString::to_string);
    let root = Cli::command();
    let mut command = &root;
    let mut invocation = String::from("ripseek");
    for arg in args.iter().skip(1) {
        let Some(subcommand) = arg.to_str().and_then(|arg| command.find_subcommand(arg)) else {
            break;
        };
        command = subcommand;
        invocation.push(' ');
        invocation.push_str(subcommand.get_name());
    }

    match error.kind() {
        ErrorKind::UnknownArgument => {
            let invalid = current(ContextKind::InvalidArg)?;
            let name = invalid.strip_prefix("--")?.split('=').next()?;
            let correction = crate::recovery::unique_correction(
                name,
                command.get_arguments().filter_map(clap::Arg::get_long),
            )?;
            Some(format!(
                "Use `--{correction}` instead of `--{name}` with `{invocation}`."
            ))
        }
        ErrorKind::InvalidSubcommand => {
            let invalid = current(ContextKind::InvalidSubcommand)?;
            let correction = crate::recovery::unique_correction(
                &invalid,
                command.get_subcommands().map(clap::Command::get_name),
            )?;
            Some(format!("Use `{invocation} {correction}`."))
        }
        ErrorKind::MissingRequiredArgument => {
            let ContextValue::Strings(missing) = error.get(ContextKind::InvalidArg)? else {
                return None;
            };
            Some(format!(
                "Supply {} with `{invocation}`.",
                missing.join(" and ")
            ))
        }
        ErrorKind::ArgumentConflict => {
            let item = current(ContextKind::InvalidArg)?;
            let other = current(ContextKind::PriorArg)?;
            Some(format!(
                "Use only one of {item} and {other} with `{invocation}`."
            ))
        }
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            let arg = current(ContextKind::InvalidArg)?;
            if let Some(ContextValue::Strings(values)) = error.get(ContextKind::ValidValue) {
                if !values.is_empty() {
                    return Some(format!("Use one of {} for `{arg}`.", values.join(", ")));
                }
            }
            let (flag, example) = match (command.get_name(), arg.split_whitespace().next()?) {
                (_, "--threads") => ("--threads", "2"),
                (_, "--max-filesize") => ("--max-filesize", "512K"),
                ("read", "--lines") => ("--lines", "1-10"),
                ("impact", "--depth") => ("--depth", "4"),
                ("impact", "--time") => ("--time", "2.0"),
                ("impact", "--epsilon") => ("--epsilon", "0.0001"),
                ("pack", "--max-tokens") => ("--max-tokens", "4000"),
                _ => return None,
            };
            Some(format!(
                "Supply a valid value for `{flag}`, for example `{flag} {example}`."
            ))
        }
        _ => None,
    }
}

/// AI-agent toolkit subcommands.
#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Outline code structure with tree-sitter across ten built-in languages
    Map(MapArgs),
    /// Read one or more files or line ranges in a single run
    Read(ReadArgs),
    /// Apply validated, atomic search/replace edits from JSON
    Edit(EditArgs),
    /// Run a command and print deduplicated actionable errors
    Err(ErrArgs),
    /// Configure installed AI coding agents to use ripseek
    Setup(SetupArgs),
    /// Generate a safe, redacted bug report draft and prefilled issue URL
    #[command(alias = "feedback")]
    Report(ReportArgs),
    /// Extract a single symbol definition by name
    Sym(SymArgs),
    /// Show a compact summary of uncommitted git changes
    Diff(DiffArgs),
    /// Show compact line ownership from git blame
    Blame(BlameArgs),
    /// Restore files from an automatic pre-edit checkpoint
    Undo(UndoArgs),
    /// Manage scoped repository facts attached to matching reads and edits
    Memory(MemoryArgs),
    /// Build or inspect the memory-mapped call-graph index
    Index(IndexArgs),
    /// Analyze blast radius, linked tests, and API/schema contracts for a symbol
    #[command(alias = "graph", alias = "deps")]
    Impact(ImpactArgs),
    /// Run tests linked to the current changes
    Test(TestArgs),
    /// Pack the densest relevant context slice under a hard token budget
    #[command(alias = "budget")]
    Pack(PackArgs),
    /// Run ripseek as a long-lived service (native MCP server over stdio)
    Serve(ServeArgs),
    /// Check for or install a standalone update from GitHub Releases
    Update(UpdateArgs),
    /// Manage optional native tree-sitter grammars
    Lang(crate::lang::LangArgs),
}

/// Arguments for `ripseek update`.
#[derive(Args, Debug, Clone)]
pub struct UpdateArgs {
    /// Check the latest official release without changing files
    #[arg(long, conflicts_with = "force")]
    pub check: bool,

    /// Reinstall the same release or upgrade a standalone installation
    #[arg(long)]
    pub force: bool,
}

/// Arguments for `ripseek map [PATH]`.
#[derive(Args, Debug, Clone)]
pub struct MapArgs {
    /// Directory or file to map
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Maximum number of code-outline lines/symbols (default 300)
    #[arg(long = "max-lines", value_name = "N", default_value_t = 300)]
    pub max_lines: usize,

    /// Skip files larger than SIZE (default 2M)
    #[arg(
        long = "max-filesize",
        alias = "max-file-size",
        value_name = "SIZE",
        default_value = "2M",
        value_parser = parse_size
    )]
    pub max_filesize: u64,

    /// Maximum symbols shown per file (0 = unlimited; alias --max-symbols-per-file)
    #[arg(
        long = "max-per-file",
        alias = "max-symbols-per-file",
        value_name = "N",
        default_value_t = 0
    )]
    pub max_per_file: usize,

    /// Emit newline-delimited JSON records
    #[arg(long = "json")]
    pub json: bool,

    /// Emit reuse diagnostics and optional stage timings to stderr
    #[arg(long = "timings")]
    pub timings: bool,
}

/// Arguments for `ripseek index [PATH]`.
#[derive(Args, Debug, Clone)]
pub struct IndexArgs {
    /// Directory to index with .ripseek/index.bin
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Report repository lines by extension without building or updating the index
    #[arg(long, conflicts_with_all = ["rebuild", "stats", "check"])]
    pub loc: bool,

    /// Read the last LOC snapshot, falling back to a live scan if unavailable
    #[arg(long, requires = "loc", conflicts_with = "loc_refresh")]
    pub loc_cached: bool,

    /// Scan live files and save a LOC snapshot for future cached reads
    #[arg(long, requires = "loc")]
    pub loc_refresh: bool,

    /// Ignore any existing index and rebuild from scratch
    #[arg(long = "rebuild", conflicts_with_all = ["stats", "check"])]
    pub rebuild: bool,

    /// Inspect the existing index counts, schema version, and size without rebuilding
    #[arg(long = "stats", conflicts_with = "check")]
    pub stats: bool,

    /// Check whether the existing index is fresh (exit 0) or stale/missing/corrupt (exit 2)
    #[arg(long = "check")]
    pub check: bool,

    /// Emit a single structured JSON summary record
    #[arg(long = "json")]
    pub json: bool,

    /// Include optional stage timings in build diagnostics
    #[arg(long = "timings")]
    pub timings: bool,
}

/// Arguments for `ripseek impact <SYMBOL> [PATH]` or `impact --changed`.
#[derive(Args, Debug, Clone)]
pub struct ImpactArgs {
    /// Symbol name to analyze (exact match)
    #[arg(required_unless_present = "changed", conflicts_with = "changed")]
    pub symbol: Option<String>,

    /// Indexed repository root containing .ripseek/index.bin (default: .)
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Disambiguate a symbol defined in this file
    #[arg(long = "file", value_name = "PATH", conflicts_with = "changed")]
    pub file: Option<String>,

    /// Maximum caller/callee traversal depth (1-64, default 4)
    #[arg(
        long = "depth",
        alias = "max-depth",
        value_name = "N",
        default_value = "4",
        value_parser = parse_depth
    )]
    pub depth: usize,

    /// Heat-kernel diffusion time t (default 2.0)
    #[arg(
        long = "time",
        alias = "diffusion-time",
        value_name = "T",
        default_value = "2.0",
        value_parser = parse_positive_f64
    )]
    pub time: f64,

    /// Diffusion tail tolerance epsilon (default 0.0001)
    #[arg(
        long = "epsilon",
        alias = "tol",
        value_name = "EPS",
        default_value = "0.0001",
        value_parser = parse_positive_f64
    )]
    pub epsilon: f64,

    /// Emit a single structured JSON record
    #[arg(long = "json")]
    pub json: bool,

    /// Analyze symbols touched by the current unstaged git diff
    #[arg(long = "changed")]
    pub changed: bool,

    /// Analyze staged changes instead of unstaged changes (requires --changed)
    #[arg(long = "staged", requires = "changed")]
    pub staged: bool,
}

/// Arguments for `ripseek test`.
#[derive(Args, Debug, Clone)]
pub struct TestArgs {
    /// Print selected test commands without running them
    #[arg(long = "dry-run")]
    pub dry_run: bool,

    /// Select tests linked to staged changes instead of unstaged changes
    #[arg(long = "staged")]
    pub staged: bool,

    /// Emit one structured JSON record
    #[arg(long = "json")]
    pub json: bool,
}

/// Arguments for `ripseek pack --query <TEXT> --max-tokens <N> [PATH]`.
#[derive(Args, Debug, Clone)]
pub struct PackArgs {
    /// Natural-language or symbol query describing the context slice to pack
    #[arg(long = "query", value_name = "TEXT", required = true)]
    pub query: String,

    /// Indexed repository root containing .ripseek/index.bin (default: .)
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Hard output token budget (default 4000)
    #[arg(
        long = "max-tokens",
        value_name = "N",
        default_value = "4000",
        value_parser = parse_positive_usize
    )]
    pub max_tokens: usize,

    /// Emit a single structured JSON record
    #[arg(long = "json")]
    pub json: bool,
}

/// Arguments for `ripseek serve`.
#[derive(Args, Debug, Clone)]
pub struct ServeArgs {
    /// Speak the Model Context Protocol over stdio
    #[arg(long = "mcp")]
    pub mcp: bool,

    /// Project root exposed to MCP tools (default: current directory)
    #[arg(long = "root", value_name = "PATH", default_value = ".")]
    pub root: PathBuf,
}

/// Arguments for `ripseek read <TARGETS>...`.
#[derive(Args, Debug, Clone)]
pub struct ReadArgs {
    /// Files or inclusive ranges: path/to/file or path/to/file:START-END
    #[arg(required = true, value_name = "TARGETS")]
    pub targets: Vec<String>,

    /// Skip N lines before reading (0-indexed)
    #[arg(
        long = "skip",
        alias = "offset",
        value_name = "N",
        conflicts_with = "lines"
    )]
    pub skip: Option<usize>,

    /// Maximum number of lines to return
    #[arg(
        long = "limit",
        alias = "first",
        value_name = "N",
        conflicts_with = "lines"
    )]
    pub limit: Option<usize>,

    /// 1-indexed inclusive line range START-END or START..END
    #[arg(long = "lines", value_name = "RANGE")]
    pub lines: Option<String>,

    /// Emit newline-delimited JSON line records
    #[arg(long = "json")]
    pub json: bool,

    /// Track file hashes in .ripseek/sessions/<ID>.json and stub unchanged reads
    #[arg(long = "session", value_name = "ID")]
    pub session: Option<String>,

    /// Shorthand for delta stubs using the default session ID
    #[arg(long = "delta")]
    pub delta: bool,
}

/// Arguments for `ripseek edit`.
#[derive(Args, Debug, Clone)]
pub struct EditArgs {
    /// Read the JSON edit array from stdin
    #[arg(
        long,
        required_unless_present_any = ["patch_file", "plan"],
        conflicts_with = "patch_file"
    )]
    pub stdin: bool,

    /// Read the JSON edit array from a file
    #[arg(long = "patch-file", value_name = "PATH")]
    pub patch_file: Option<PathBuf>,

    /// Validate and diff edits without writing files; prints a reusable plan token
    #[arg(long = "dry-run")]
    pub dry_run: bool,

    /// Revalidate and commit a dry-run plan token (optionally with the original payload)
    #[arg(long = "plan", value_name = "TOKEN")]
    pub plan: Option<String>,

    /// Skip configured pre/post hooks in .ripseek/hooks.json
    #[arg(long = "no-hooks")]
    pub no_hooks: bool,

    /// Restore the pre-edit checkpoint if a strict post-edit hook fails
    #[arg(long = "rollback-on-hook-fail")]
    pub rollback_on_hook_fail: bool,

    /// Emit reuse diagnostics and optional stage timings to stderr
    #[arg(long = "timings")]
    pub timings: bool,
}

/// Arguments for `ripseek setup`.
#[derive(Args, Debug, Clone)]
pub struct SetupArgs {
    /// Configure user-level agent directories under $HOME / %USERPROFILE%
    #[arg(long = "global", conflicts_with = "project")]
    pub global: bool,

    /// Configure project-level files in the current directory (./AGENTS.md)
    #[arg(long = "project", conflicts_with = "global")]
    pub project: bool,

    /// Register the ripseek MCP server in supported host JSON configs
    #[arg(long = "mcp")]
    pub mcp: bool,

    /// Print planned changes without modifying any file
    #[arg(long = "dry-run")]
    pub dry_run: bool,

    /// Skip the confirmation prompt
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,
}

/// Arguments for `ripseek err -- <COMMAND>...`.
#[derive(Args, Debug, Clone)]
pub struct ErrArgs {
    /// Include warning blocks in the filtered output
    #[arg(long = "warnings")]
    pub warnings: bool,

    /// Command to run (place after --)
    #[arg(
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "COMMAND"
    )]
    pub command: Vec<String>,
}

/// Arguments for `ripseek report`.
#[derive(Args, Debug, Clone)]
pub struct ReportArgs {
    /// Command line that triggered the issue (secrets and home paths are redacted)
    #[arg(long = "command", value_name = "COMMAND")]
    pub command: Option<String>,

    /// Error message or traceback to include (truncated and redacted)
    #[arg(long = "error", value_name = "TEXT")]
    pub error: Option<String>,

    /// Extra context or reproduction notes (truncated and redacted)
    #[arg(long = "notes", value_name = "TEXT")]
    pub notes: Option<String>,

    /// Allowlisted timing metadata: inline JSON, key=value pairs, or @FILE
    #[arg(long = "timings", value_name = "TIMINGS")]
    pub timings: Option<String>,

    /// Emit the report draft as a single JSON record
    #[arg(long = "json")]
    pub json: bool,
}

/// Arguments for `ripseek sym <NAME>... [PATH]`.
#[derive(Args, Debug, Clone)]
pub struct SymArgs {
    /// Symbol names to find (exact matches)
    #[arg(required = true, num_args = 1.., value_name = "NAME")]
    pub names: Vec<String>,

    /// File or directory to search (default: .); also accepted as a trailing positional PATH
    #[arg(long = "path", value_name = "PATH")]
    pub path: Option<PathBuf>,

    /// Emit newline-delimited JSON records
    #[arg(long = "json")]
    pub json: bool,

    /// Print only the declaration signature, without the body
    #[arg(long = "signature-only")]
    pub signature_only: bool,

    /// Emit reuse diagnostics and optional stage timings to stderr
    #[arg(long = "timings")]
    pub timings: bool,
}

/// Arguments for `ripseek diff [PATH]`.
#[derive(Args, Debug, Clone)]
pub struct DiffArgs {
    /// Optional file or directory to limit the diff
    pub path: Option<PathBuf>,

    /// Show staged changes instead of unstaged working tree changes
    #[arg(long = "staged")]
    pub staged: bool,

    /// Show compact per-file change counts only
    #[arg(long = "stat")]
    pub stat: bool,
}

/// Arguments for `ripseek blame <PATH>[:START-END]`.
#[derive(Args, Debug, Clone)]
pub struct BlameArgs {
    /// File path, optionally with a 1-indexed inclusive :START-END range
    pub target: String,

    /// Emit newline-delimited JSON records
    #[arg(long = "json")]
    pub json: bool,
}

/// Arguments for `ripseek undo [--list] [--id <BATCH_ID>] [--dry-run] [--force]`.
#[derive(Args, Debug, Clone)]
pub struct UndoArgs {
    /// List saved edit checkpoints instead of restoring one
    #[arg(long = "list", conflicts_with = "id")]
    pub list: bool,

    /// Restore a specific checkpoint batch ID instead of the latest one
    #[arg(long = "id", value_name = "BATCH_ID")]
    pub id: Option<String>,

    /// Preview what would be restored without modifying files
    #[arg(long = "dry-run")]
    pub dry_run: bool,

    /// Overwrite files whose live content differs from the expected checkpoint revision
    #[arg(long, conflicts_with = "list")]
    pub force: bool,
}

/// Arguments for `ripseek memory [add|list|check]`.
#[derive(Args, Debug, Clone)]
pub struct MemoryArgs {
    /// Optional action; omitting it lists stored facts
    #[command(subcommand)]
    pub action: Option<MemoryAction>,
}

/// Subcommands for `ripseek memory`.
#[derive(Subcommand, Debug, Clone)]
pub enum MemoryAction {
    /// Add a scoped fact for files matching a glob
    Add(MemoryAddArgs),
    /// List scoped facts from .ripseek/facts.json
    List(MemoryListArgs),
    /// Validate facts or show facts matching file paths
    Check(MemoryCheckArgs),
}

/// Arguments for `ripseek memory add <GLOB> <FACT>`.
#[derive(Args, Debug, Clone)]
pub struct MemoryAddArgs {
    /// File glob such as src/auth/** or *.rs
    pub glob: String,

    /// Short invariant attached when matching files are read or edited
    pub fact: String,
}

/// Arguments for `ripseek memory list [--json]`.
#[derive(Args, Debug, Clone)]
pub struct MemoryListArgs {
    /// Emit newline-delimited JSON records
    #[arg(long = "json")]
    pub json: bool,
}

/// Arguments for `ripseek memory check [PATHS]... [--json]`.
#[derive(Args, Debug, Clone)]
pub struct MemoryCheckArgs {
    /// File paths to match against stored facts (omit to validate the store)
    #[arg(value_name = "PATHS")]
    pub paths: Vec<String>,

    /// Emit newline-delimited JSON records
    #[arg(long = "json")]
    pub json: bool,
}

/// Parse a worker-thread count, rejecting zero.
pub fn parse_threads(raw: &str) -> Result<usize, String> {
    let threads: usize = raw
        .trim()
        .parse()
        .map_err(|_| format!("invalid thread count '{raw}': expected a positive integer"))?;
    if threads == 0 {
        return Err("invalid thread count '0': must be at least 1".to_string());
    }
    Ok(threads)
}

/// Parse a human-readable size such as `500K`, `1M`, or `2G` into bytes.
pub fn parse_size(raw: &str) -> Result<u64, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("size must not be empty".to_string());
    }

    let digits_end = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    if digits_end == 0 {
        return Err(format!(
            "invalid size '{raw}': expected a number followed by an optional B, K, M, or G suffix"
        ));
    }

    let number: u64 = value[..digits_end]
        .parse()
        .map_err(|_| format!("invalid size '{raw}': number is too large"))?;

    let suffix = value[digits_end..].trim().to_ascii_lowercase();
    let multiplier = match suffix.as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        _ => {
            return Err(format!(
                "invalid size '{raw}': unknown suffix '{suffix}' (use B, K, M, or G)"
            ))
        }
    };

    number
        .checked_mul(multiplier)
        .ok_or_else(|| format!("invalid size '{raw}': value is too large"))
}

/// Parse a positive integer option such as `--max-tokens`.
pub fn parse_positive_usize(raw: &str) -> Result<usize, String> {
    let value: usize = raw
        .trim()
        .parse()
        .map_err(|_| format!("invalid value '{raw}': expected a positive integer"))?;
    if value == 0 {
        return Err("value '0' must be at least 1".to_string());
    }
    Ok(value)
}

/// Parse a traversal depth in the inclusive range 1..=64.
pub fn parse_depth(raw: &str) -> Result<usize, String> {
    let depth = parse_positive_usize(raw)?;
    if depth > 64 {
        return Err(format!("invalid depth '{raw}': maximum is 64"));
    }
    Ok(depth)
}

/// Parse a positive finite floating-point option such as `--time` or
/// `--epsilon`.
pub fn parse_positive_f64(raw: &str) -> Result<f64, String> {
    let value: f64 = raw
        .trim()
        .parse()
        .map_err(|_| format!("invalid value '{raw}': expected a positive number"))?;
    if !value.is_finite() || value <= 0.0 {
        return Err(format!(
            "invalid value '{raw}': must be positive and finite"
        ));
    }
    Ok(value)
}

/// Canonical names accepted by `--type`.
pub const SUPPORTED_TYPES: &[&str] = &[
    "rust",
    "java",
    "python",
    "typescript",
    "javascript",
    "go",
    "c",
    "cpp",
    "csharp",
    "ruby",
    "php",
    "kotlin",
    "swift",
    "shell",
    "html",
    "css",
    "json",
    "yaml",
    "toml",
    "markdown",
    "sql",
    "xml",
];

/// Resolve a built-in language type (or alias) to its file extensions.
pub fn type_extensions(name: &str) -> Option<&'static [&'static str]> {
    match name.to_ascii_lowercase().as_str() {
        "rust" | "rs" => Some(&["rs"]),
        "java" => Some(&["java"]),
        "python" | "py" => Some(&["py", "pyi"]),
        "typescript" | "ts" => Some(&["ts", "tsx", "mts", "cts"]),
        "javascript" | "js" => Some(&["js", "jsx", "mjs", "cjs"]),
        "go" => Some(&["go"]),
        "c" => Some(&["c", "h"]),
        "cpp" | "c++" | "cxx" => Some(&["cpp", "cc", "cxx", "hpp", "hh", "hxx", "h"]),
        "csharp" | "cs" | "c#" => Some(&["cs"]),
        "ruby" | "rb" => Some(&["rb", "rake"]),
        "php" => Some(&["php"]),
        "kotlin" | "kt" => Some(&["kt", "kts"]),
        "swift" => Some(&["swift"]),
        "shell" | "sh" | "bash" => Some(&["sh", "bash", "zsh", "fish"]),
        "html" => Some(&["html", "htm"]),
        "css" => Some(&["css"]),
        "json" => Some(&["json"]),
        "yaml" | "yml" => Some(&["yaml", "yml"]),
        "toml" => Some(&["toml"]),
        "markdown" | "md" => Some(&["md", "markdown"]),
        "sql" => Some(&["sql"]),
        "xml" => Some(&["xml"]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn parse_size_accepts_bytes_and_suffixes() {
        assert_eq!(parse_size("0").unwrap(), 0);
        assert_eq!(parse_size("512").unwrap(), 512);
        assert_eq!(parse_size("512B").unwrap(), 512);
        assert_eq!(parse_size("1k").unwrap(), 1024);
        assert_eq!(parse_size("1 KiB").unwrap(), 1024);
        assert_eq!(parse_size("2MB").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_size("3g").unwrap(), 3 * 1024 * 1024 * 1024);
    }

    #[test]
    fn parse_size_rejects_bad_values() {
        assert!(parse_size("").is_err());
        assert!(parse_size("M").is_err());
        assert!(parse_size("-1M").is_err());
        assert!(parse_size("1.5M").is_err());
        assert!(parse_size("12T").is_err());
        assert!(parse_size("999999999999999999999G").is_err());
    }

    #[test]
    fn type_presets_cover_common_languages() {
        assert_eq!(type_extensions("rust"), Some(&["rs"][..]));
        assert_eq!(type_extensions("java"), Some(&["java"][..]));
        assert_eq!(type_extensions("py"), Some(&["py", "pyi"][..]));
        assert_eq!(
            type_extensions("ts"),
            Some(&["ts", "tsx", "mts", "cts"][..])
        );
        assert_eq!(
            type_extensions("js"),
            Some(&["js", "jsx", "mjs", "cjs"][..])
        );
        assert_eq!(type_extensions("RUST"), Some(&["rs"][..]));
        assert!(type_extensions("cobol").is_none());
    }

    #[test]
    fn output_modes_are_mutually_exclusive() {
        assert!(Cli::try_parse_from(["ripseek", "-l", "-c", "needle", "."]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "-c", "-f", "needle", "."]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "-l", "-f", "needle", "."]).is_err());
        assert!(
            Cli::try_parse_from(["ripseek", "--files-without-match", "-l", "needle", "."]).is_err()
        );
        assert!(
            Cli::try_parse_from(["ripseek", "--files-without-match", "-c", "needle", "."]).is_err()
        );
    }

    #[test]
    fn new_flags_parse() {
        let cli = Cli::try_parse_from([
            "ripseek",
            "-n",
            "-a",
            "-l",
            "--hidden",
            "--no-ignore",
            "-t",
            "rust",
            "-t",
            "py",
            "needle",
            ".",
        ])
        .expect("valid arguments");
        assert!(cli.agent);
        assert!(cli.line_number);
        assert!(cli.files_with_matches);
        assert!(cli.hidden);
        assert!(cli.no_ignore);
        assert_eq!(cli.types, vec!["rust", "py"]);
    }

    #[test]
    fn grep_context_flags_parse_independently() {
        let cli = Cli::try_parse_from(["ripseek", "-A", "2", "-B", "3", "-C", "1", "needle"])
            .expect("context args");
        assert_eq!(cli.context_after, 2);
        assert_eq!(cli.context_before, 3);
        assert_eq!(cli.context, 1);
    }

    #[test]
    fn ai_native_flags_parse() {
        let cli = Cli::try_parse_from([
            "ripseek",
            "-a",
            "--max-tokens",
            "500",
            "--outline",
            "needle",
            ".",
        ])
        .expect("valid arguments");
        assert_eq!(cli.max_tokens, Some(500));
        assert!(cli.outline);
        assert_eq!(cli.pattern.as_deref(), Some("needle"));

        let patternless = Cli::try_parse_from(["ripseek", "--outline"]).expect("outline alone");
        assert!(patternless.outline);
        assert!(patternless.pattern.is_none());
        assert!(patternless.paths.is_empty());

        assert!(Cli::try_parse_from(["ripseek", "--outline", "-f", "."]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "--max-tokens", "many", "needle", "."]).is_err());
    }

    #[test]
    fn root_search_accepts_multiple_paths_with_agent_flag() {
        let cli =
            Cli::try_parse_from(["ripseek", "-a", "-F", "pattern", "src/cli.rs", "src/lib.rs"])
                .expect("multi-path search arguments");
        assert!(cli.agent);
        assert_eq!(cli.pattern.as_deref(), Some("pattern"));
        assert_eq!(
            cli.paths,
            vec![PathBuf::from("src/cli.rs"), PathBuf::from("src/lib.rs")]
        );

        let default_paths =
            Cli::try_parse_from(["ripseek", "-a", "pattern"]).expect("default path");
        assert!(default_paths.paths.is_empty());

        let mixed = Cli::try_parse_from(["ripseek", "pattern", "src", "tests", "Cargo.toml"])
            .expect("directories and files");
        assert_eq!(
            mixed.paths,
            vec![
                PathBuf::from("src"),
                PathBuf::from("tests"),
                PathBuf::from("Cargo.toml")
            ]
        );
    }

    #[test]
    fn read_line_window_flags_parse() {
        let skip_limit = Cli::try_parse_from([
            "ripseek",
            "read",
            "src/main.rs",
            "--skip",
            "500",
            "--limit",
            "60",
        ])
        .expect("skip/limit args");
        match skip_limit.command {
            Some(Commands::Read(args)) => {
                assert_eq!(args.skip, Some(500));
                assert_eq!(args.limit, Some(60));
                assert!(args.lines.is_none());
            }
            other => panic!("expected read command, got {other:?}"),
        }

        let aliases = Cli::try_parse_from([
            "ripseek",
            "read",
            "src/main.rs",
            "--offset",
            "10",
            "--first",
            "5",
        ])
        .expect("offset/first aliases");
        match aliases.command {
            Some(Commands::Read(args)) => {
                assert_eq!(args.skip, Some(10));
                assert_eq!(args.limit, Some(5));
            }
            other => panic!("expected read command, got {other:?}"),
        }

        for range in ["501-560", "501..560"] {
            let parsed = Cli::try_parse_from(["ripseek", "read", "src/main.rs", "--lines", range])
                .expect("lines args");
            match parsed.command {
                Some(Commands::Read(args)) => {
                    assert_eq!(args.lines.as_deref(), Some(range));
                    assert!(args.skip.is_none());
                    assert!(args.limit.is_none());
                }
                other => panic!("expected read command, got {other:?}"),
            }
        }

        assert!(Cli::try_parse_from([
            "ripseek",
            "read",
            "src/main.rs",
            "--lines",
            "1-5",
            "--skip",
            "1"
        ])
        .is_err());
    }

    #[test]
    fn performance_flags_parse() {
        let cli = Cli::try_parse_from([
            "ripseek",
            "--max-count",
            "3",
            "-j",
            "2",
            "--follow",
            "--stats",
            "needle",
            ".",
        ])
        .expect("valid arguments");
        assert_eq!(cli.max_count, Some(3));
        assert_eq!(cli.threads, Some(2));
        assert!(cli.follow);
        assert!(cli.stats);
        assert!(Cli::try_parse_from(["ripseek", "-j", "0", "needle", "."]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "-j", "many", "needle", "."]).is_err());
    }

    #[test]
    fn ai_agent_subcommands_parse() {
        let map = Cli::try_parse_from(["ripseek", "map", "src", "--max-lines", "50", "--json"])
            .expect("map args");
        match map.command {
            Some(Commands::Map(args)) => {
                assert_eq!(args.path, PathBuf::from("src"));
                assert_eq!(args.max_lines, 50);
                assert_eq!(args.max_filesize, 2 * 1024 * 1024);
                assert_eq!(args.max_per_file, 0);
                assert!(args.json);
            }
            other => panic!("expected map command, got {other:?}"),
        }

        let default_map = Cli::try_parse_from(["ripseek", "map"]).expect("map default");
        match default_map.command {
            Some(Commands::Map(args)) => {
                assert_eq!(args.path, PathBuf::from("."));
                assert_eq!(args.max_lines, 300);
                assert_eq!(args.max_filesize, 2 * 1024 * 1024);
                assert_eq!(args.max_per_file, 0);
                assert!(!args.json);
            }
            other => panic!("expected map command, got {other:?}"),
        }

        let custom_map =
            Cli::try_parse_from(["ripseek", "map", "--max-filesize", "512K"]).expect("map cap");
        match custom_map.command {
            Some(Commands::Map(args)) => {
                assert_eq!(args.max_filesize, 512 * 1024);
            }
            other => panic!("expected map command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "map", "--max-filesize", "nope"]).is_err());

        let capped = Cli::try_parse_from(["ripseek", "map", ".", "--max-per-file", "5"])
            .expect("max-per-file");
        match capped.command {
            Some(Commands::Map(args)) => assert_eq!(args.max_per_file, 5),
            other => panic!("expected map command, got {other:?}"),
        }
        let aliased = Cli::try_parse_from(["ripseek", "map", ".", "--max-symbols-per-file", "7"])
            .expect("max-symbols-per-file alias");
        match aliased.command {
            Some(Commands::Map(args)) => assert_eq!(args.max_per_file, 7),
            other => panic!("expected map command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "map", "--max-per-file", "-1"]).is_err());

        let read = Cli::try_parse_from(["ripseek", "read", "a.rs:1-2", "b.rs", "--json"])
            .expect("read args");
        match read.command {
            Some(Commands::Read(args)) => {
                assert_eq!(args.targets, vec!["a.rs:1-2", "b.rs"]);
                assert!(args.json);
            }
            other => panic!("expected read command, got {other:?}"),
        }

        let edit =
            Cli::try_parse_from(["ripseek", "edit", "--patch-file", "edits.json"]).expect("edit");
        match edit.command {
            Some(Commands::Edit(args)) => {
                assert!(!args.stdin);
                assert_eq!(args.patch_file, Some(PathBuf::from("edits.json")));
            }
            other => panic!("expected edit command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "edit", "--stdin"]).is_ok());
        assert!(Cli::try_parse_from(["ripseek", "edit"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "edit", "--stdin", "--patch-file", "x"]).is_err());
        let dry =
            Cli::try_parse_from(["ripseek", "edit", "--patch-file", "edits.json", "--dry-run"])
                .expect("edit dry-run");
        match dry.command {
            Some(Commands::Edit(args)) => {
                assert!(args.dry_run);
                assert!(args.plan.is_none());
            }
            other => panic!("expected edit command, got {other:?}"),
        }
        let plan = Cli::try_parse_from(["ripseek", "edit", "--plan", "rsp1.abc.def"])
            .expect("standalone plan");
        match plan.command {
            Some(Commands::Edit(args)) => {
                assert!(!args.stdin);
                assert!(args.patch_file.is_none());
                assert_eq!(args.plan.as_deref(), Some("rsp1.abc.def"));
            }
            other => panic!("expected edit command, got {other:?}"),
        }
        let plan_dry =
            Cli::try_parse_from(["ripseek", "edit", "--plan", "rsp1.abc.def", "--dry-run"])
                .expect("plan dry-run");
        assert!(matches!(
            plan_dry.command,
            Some(Commands::Edit(args)) if args.plan.is_some() && args.dry_run
        ));

        let err = Cli::try_parse_from([
            "ripseek",
            "err",
            "--warnings",
            "--",
            "cargo",
            "check",
            "--all-targets",
        ])
        .expect("err args");
        match err.command {
            Some(Commands::Err(args)) => {
                assert!(args.warnings);
                assert_eq!(args.command, vec!["cargo", "check", "--all-targets"]);
            }
            other => panic!("expected err command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "err"]).is_err());

        let setup = Cli::try_parse_from(["ripseek", "setup", "--global", "--dry-run", "--yes"])
            .expect("setup args");
        match setup.command {
            Some(Commands::Setup(args)) => {
                assert!(args.global);
                assert!(!args.project);
                assert!(!args.mcp);
                assert!(args.dry_run);
                assert!(args.yes);
            }
            other => panic!("expected setup command, got {other:?}"),
        }

        let default_setup = Cli::try_parse_from(["ripseek", "setup"]).expect("setup default");
        match default_setup.command {
            Some(Commands::Setup(args)) => {
                assert!(!args.global);
                assert!(!args.project);
                assert!(!args.mcp);
                assert!(!args.dry_run);
                assert!(!args.yes);
            }
            other => panic!("expected setup command, got {other:?}"),
        }

        let setup_mcp = Cli::try_parse_from([
            "ripseek",
            "setup",
            "--project",
            "--mcp",
            "--dry-run",
            "--yes",
        ])
        .expect("setup mcp args");
        match setup_mcp.command {
            Some(Commands::Setup(args)) => {
                assert!(args.project);
                assert!(args.mcp);
                assert!(args.dry_run);
                assert!(args.yes);
            }
            other => panic!("expected setup command, got {other:?}"),
        }

        let short_yes =
            Cli::try_parse_from(["ripseek", "setup", "--project", "-y"]).expect("setup -y");
        match short_yes.command {
            Some(Commands::Setup(args)) => {
                assert!(args.project);
                assert!(args.yes);
            }
            other => panic!("expected setup command, got {other:?}"),
        }

        assert!(Cli::try_parse_from(["ripseek", "setup", "--global", "--project"]).is_err());
    }

    #[test]
    fn phase_one_flags_and_subcommands_parse() {
        let shape =
            Cli::try_parse_from(["ripseek", "-a", "--shape", "needle", "."]).expect("shape args");
        assert!(shape.shape);
        assert!(!shape.dedup);
        let dedup = Cli::try_parse_from(["ripseek", "--dedup", "--sort", "needle", "."])
            .expect("dedup args");
        assert!(dedup.dedup);
        assert!(dedup.sort);
        let both = Cli::try_parse_from(["ripseek", "--shape", "--dedup", "needle", "."])
            .expect("shape+dedup args");
        assert!(both.shape && both.dedup);
        assert!(Cli::try_parse_from(["ripseek", "--shape", "-l", "needle", "."]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "--dedup", "-c", "needle", "."]).is_err());

        let report = Cli::try_parse_from([
            "ripseek",
            "report",
            "--command",
            "ripseek --json needle .",
            "--error",
            "broken JSON",
            "--notes",
            "timing 120ms",
            "--json",
        ])
        .expect("report args");
        match report.command {
            Some(Commands::Report(args)) => {
                assert_eq!(args.command.as_deref(), Some("ripseek --json needle ."));
                assert_eq!(args.error.as_deref(), Some("broken JSON"));
                assert_eq!(args.notes.as_deref(), Some("timing 120ms"));
                assert!(args.json);
            }
            other => panic!("expected report command, got {other:?}"),
        }
        let feedback = Cli::try_parse_from(["ripseek", "feedback"]).expect("feedback alias");
        assert!(matches!(feedback.command, Some(Commands::Report(_))));

        let sym = Cli::try_parse_from([
            "ripseek",
            "sym",
            "search",
            "src",
            "--json",
            "--signature-only",
        ])
        .expect("sym args");
        match sym.command {
            Some(Commands::Sym(args)) => {
                assert_eq!(args.names, vec!["search", "src"]);
                assert!(args.path.is_none());
                assert!(args.json);
                assert!(args.signature_only);
            }
            other => panic!("expected sym command, got {other:?}"),
        }
        let default_sym = Cli::try_parse_from(["ripseek", "sym", "main"]).expect("sym default");
        match default_sym.command {
            Some(Commands::Sym(args)) => {
                assert_eq!(args.names, vec!["main"]);
                assert!(args.path.is_none());
                assert!(!args.json);
                assert!(!args.signature_only);
            }
            other => panic!("expected sym command, got {other:?}"),
        }
        let batch_sym = Cli::try_parse_from([
            "ripseek",
            "sym",
            "search",
            "map",
            "src",
            "--json",
            "--signature-only",
        ])
        .expect("batch sym args");
        match batch_sym.command {
            Some(Commands::Sym(args)) => {
                assert_eq!(args.names, vec!["search", "map", "src"]);
                assert!(args.path.is_none());
            }
            other => panic!("expected batch sym command, got {other:?}"),
        }
        let explicit_sym_path = Cli::try_parse_from(["ripseek", "sym", "search", "--path", "src"])
            .expect("explicit sym path");
        match explicit_sym_path.command {
            Some(Commands::Sym(args)) => {
                assert_eq!(args.names, vec!["search"]);
                assert_eq!(args.path, Some(PathBuf::from("src")));
            }
            other => panic!("expected sym command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "sym"]).is_err());

        let diff = Cli::try_parse_from(["ripseek", "diff", "src", "--staged", "--stat"])
            .expect("diff args");
        match diff.command {
            Some(Commands::Diff(args)) => {
                assert_eq!(args.path, Some(PathBuf::from("src")));
                assert!(args.staged);
                assert!(args.stat);
            }
            other => panic!("expected diff command, got {other:?}"),
        }
        let default_diff = Cli::try_parse_from(["ripseek", "diff"]).expect("diff default");
        match default_diff.command {
            Some(Commands::Diff(args)) => {
                assert!(args.path.is_none());
                assert!(!args.staged);
                assert!(!args.stat);
            }
            other => panic!("expected diff command, got {other:?}"),
        }

        let blame = Cli::try_parse_from(["ripseek", "blame", "src/app.rs:1-10", "--json"])
            .expect("blame args");
        match blame.command {
            Some(Commands::Blame(args)) => {
                assert_eq!(args.target, "src/app.rs:1-10");
                assert!(args.json);
            }
            other => panic!("expected blame command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "blame"]).is_err());
    }

    #[test]
    fn phase_two_flags_and_subcommands_parse() {
        let read = Cli::try_parse_from([
            "ripseek",
            "read",
            "--session",
            "agent-1",
            "--delta",
            "src/main.rs",
        ])
        .expect("read session args");
        match read.command {
            Some(Commands::Read(args)) => {
                assert_eq!(args.session.as_deref(), Some("agent-1"));
                assert!(args.delta);
            }
            other => panic!("expected read command, got {other:?}"),
        }
        let default_read = Cli::try_parse_from(["ripseek", "read", "--delta", "a.rs"]).unwrap();
        match default_read.command {
            Some(Commands::Read(args)) => {
                assert!(args.session.is_none());
                assert!(args.delta);
            }
            other => panic!("expected read command, got {other:?}"),
        }

        let edit = Cli::try_parse_from([
            "ripseek",
            "edit",
            "--stdin",
            "--no-hooks",
            "--rollback-on-hook-fail",
        ])
        .expect("edit phase two flags");
        match edit.command {
            Some(Commands::Edit(args)) => {
                assert!(args.no_hooks);
                assert!(args.rollback_on_hook_fail);
            }
            other => panic!("expected edit command, got {other:?}"),
        }

        let undo = Cli::try_parse_from(["ripseek", "undo"]).expect("undo default");
        match undo.command {
            Some(Commands::Undo(args)) => {
                assert!(!args.list);
                assert!(args.id.is_none());
                assert!(!args.dry_run);
            }
            other => panic!("expected undo command, got {other:?}"),
        }
        let undo_list = Cli::try_parse_from(["ripseek", "undo", "--list"]).unwrap();
        assert!(matches!(
            undo_list.command,
            Some(Commands::Undo(args)) if args.list
        ));
        let undo_id =
            Cli::try_parse_from(["ripseek", "undo", "--id", "batch-1", "--dry-run"]).unwrap();
        match undo_id.command {
            Some(Commands::Undo(args)) => {
                assert_eq!(args.id.as_deref(), Some("batch-1"));
                assert!(args.dry_run);
            }
            other => panic!("expected undo command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "undo", "--list", "--id", "x"]).is_err());

        let default_memory = Cli::try_parse_from(["ripseek", "memory"]).expect("memory default");
        assert!(matches!(
            default_memory.command,
            Some(Commands::Memory(args)) if args.action.is_none()
        ));
        let memory_add = Cli::try_parse_from([
            "ripseek",
            "memory",
            "add",
            "src/auth/**",
            "auth tokens use UTC seconds",
        ])
        .expect("memory add");
        match memory_add.command {
            Some(Commands::Memory(args)) => match args.action {
                Some(MemoryAction::Add(add)) => {
                    assert_eq!(add.glob, "src/auth/**");
                    assert_eq!(add.fact, "auth tokens use UTC seconds");
                }
                other => panic!("expected memory add, got {other:?}"),
            },
            other => panic!("expected memory command, got {other:?}"),
        }
        let memory_list =
            Cli::try_parse_from(["ripseek", "memory", "list", "--json"]).expect("memory list");
        match memory_list.command {
            Some(Commands::Memory(args)) => match args.action {
                Some(MemoryAction::List(list)) => assert!(list.json),
                other => panic!("expected memory list, got {other:?}"),
            },
            other => panic!("expected memory command, got {other:?}"),
        }
        let memory_check =
            Cli::try_parse_from(["ripseek", "memory", "check", "src/auth/token.rs", "--json"])
                .expect("memory check");
        match memory_check.command {
            Some(Commands::Memory(args)) => match args.action {
                Some(MemoryAction::Check(check)) => {
                    assert_eq!(check.paths, vec!["src/auth/token.rs"]);
                    assert!(check.json);
                }
                other => panic!("expected memory check, got {other:?}"),
            },
            other => panic!("expected memory command, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "memory", "add"]).is_err());
    }

    #[test]
    fn index_flags_and_subcommand_parse() {
        let default_index = Cli::try_parse_from(["ripseek", "index"]).expect("index default");
        match default_index.command {
            Some(Commands::Index(args)) => {
                assert_eq!(args.path, PathBuf::from("."));
                assert!(!args.rebuild);
                assert!(!args.stats);
                assert!(!args.check);
                assert!(!args.json);
            }
            other => panic!("expected index command, got {other:?}"),
        }
        let rebuild = Cli::try_parse_from(["ripseek", "index", "src", "--rebuild", "--json"])
            .expect("index rebuild");
        match rebuild.command {
            Some(Commands::Index(args)) => {
                assert_eq!(args.path, PathBuf::from("src"));
                assert!(args.rebuild);
                assert!(args.json);
            }
            other => panic!("expected index command, got {other:?}"),
        }
        let stats = Cli::try_parse_from(["ripseek", "index", "--stats", "--json"]).unwrap();
        assert!(matches!(
            stats.command,
            Some(Commands::Index(args)) if args.stats && !args.check && !args.rebuild
        ));
        let check = Cli::try_parse_from(["ripseek", "index", "--check", "--json"]).unwrap();
        assert!(matches!(
            check.command,
            Some(Commands::Index(args)) if args.check && !args.stats && !args.rebuild
        ));
        assert!(Cli::try_parse_from(["ripseek", "index", "--rebuild", "--stats"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "index", "--rebuild", "--check"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "index", "--stats", "--check"]).is_err());
    }

    #[test]
    fn impact_and_pack_flags_aliases_and_parsers() {
        let default_impact =
            Cli::try_parse_from(["ripseek", "impact", "helper"]).expect("impact default");
        match default_impact.command {
            Some(Commands::Impact(args)) => {
                assert_eq!(args.symbol.as_deref(), Some("helper"));
                assert_eq!(args.path, PathBuf::from("."));
                assert!(args.file.is_none());
                assert_eq!(args.depth, 4);
                assert_eq!(args.time, 2.0);
                assert!((args.epsilon - 0.0001).abs() < 1e-12);
                assert!(!args.json);
            }
            other => panic!("expected impact command, got {other:?}"),
        }
        for alias in ["graph", "deps"] {
            let parsed = Cli::try_parse_from([
                "ripseek",
                alias,
                "helper",
                "src",
                "--file",
                "src/lib.rs",
                "--max-depth",
                "3",
                "--diffusion-time",
                "1.5",
                "--tol",
                "0.001",
                "--json",
            ])
            .expect("impact alias");
            match parsed.command {
                Some(Commands::Impact(args)) => {
                    assert_eq!(args.symbol.as_deref(), Some("helper"));
                    assert_eq!(args.path, PathBuf::from("src"));
                    assert_eq!(args.file.as_deref(), Some("src/lib.rs"));
                    assert_eq!(args.depth, 3);
                    assert_eq!(args.time, 1.5);
                    assert_eq!(args.epsilon, 0.001);
                    assert!(args.json);
                }
                other => panic!("expected impact alias {alias}, got {other:?}"),
            }
        }
        let changed = Cli::try_parse_from(["ripseek", "impact", "--changed", "--staged", "--json"])
            .expect("changed impact");
        match changed.command {
            Some(Commands::Impact(args)) => {
                assert!(args.symbol.is_none());
                assert!(args.changed);
                assert!(args.staged);
                assert!(args.json);
            }
            other => panic!("expected changed impact, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["ripseek", "impact", "--staged"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "impact", "helper", "--changed"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "impact", "helper", "--depth", "0"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "impact", "helper", "--depth", "65"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "impact", "helper", "--time", "0"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "impact", "helper", "--time", "NaN"]).is_err());
        assert!(Cli::try_parse_from(["ripseek", "impact", "helper", "--epsilon", "-1"]).is_err());

        let test = Cli::try_parse_from(["ripseek", "test", "--dry-run", "--staged", "--json"])
            .expect("test args");
        match test.command {
            Some(Commands::Test(args)) => {
                assert!(args.dry_run);
                assert!(args.staged);
                assert!(args.json);
            }
            other => panic!("expected test command, got {other:?}"),
        }

        let default_pack = Cli::try_parse_from(["ripseek", "pack", "--query", "auth middleware"])
            .expect("pack default");
        match default_pack.command {
            Some(Commands::Pack(args)) => {
                assert_eq!(args.query, "auth middleware");
                assert_eq!(args.path, PathBuf::from("."));
                assert_eq!(args.max_tokens, 4000);
                assert!(!args.json);
            }
            other => panic!("expected pack command, got {other:?}"),
        }
        for alias in ["pack", "budget"] {
            let parsed = Cli::try_parse_from([
                "ripseek",
                alias,
                "--query",
                "auth middleware",
                "--max-tokens",
                "512",
                "src",
                "--json",
            ])
            .expect("pack alias");
            match parsed.command {
                Some(Commands::Pack(args)) => {
                    assert_eq!(args.query, "auth middleware");
                    assert_eq!(args.path, PathBuf::from("src"));
                    assert_eq!(args.max_tokens, 512);
                    assert!(args.json);
                }
                other => panic!("expected pack alias {alias}, got {other:?}"),
            }
        }
        assert!(Cli::try_parse_from(["ripseek", "pack"]).is_err());
        assert!(
            Cli::try_parse_from(["ripseek", "pack", "--query", "x", "--max-tokens", "0"]).is_err()
        );

        assert_eq!(parse_positive_usize("7").unwrap(), 7);
        assert!(parse_positive_usize("0").is_err());
        assert!(parse_positive_usize("-1").is_err());
        assert_eq!(parse_depth("64").unwrap(), 64);
        assert!(parse_depth("65").is_err());
        assert_eq!(parse_positive_f64("0.25").unwrap(), 0.25);
        assert!(parse_positive_f64("inf").is_err());
        assert!(parse_positive_f64("abc").is_err());
    }

    #[test]
    fn serve_flags_parse() {
        let default_serve =
            Cli::try_parse_from(["ripseek", "serve", "--mcp"]).expect("serve --mcp default root");
        match default_serve.command {
            Some(Commands::Serve(args)) => {
                assert!(args.mcp);
                assert_eq!(args.root, PathBuf::from("."));
            }
            other => panic!("expected serve command, got {other:?}"),
        }

        let rooted = Cli::try_parse_from(["ripseek", "serve", "--mcp", "--root", "src"])
            .expect("serve rooted");
        match rooted.command {
            Some(Commands::Serve(args)) => {
                assert!(args.mcp);
                assert_eq!(args.root, PathBuf::from("src"));
            }
            other => panic!("expected serve command, got {other:?}"),
        }

        let without_mcp = Cli::try_parse_from(["ripseek", "serve"]).expect("serve needs --mcp");
        assert!(matches!(
            without_mcp.command,
            Some(Commands::Serve(args)) if !args.mcp
        ));
    }
}
