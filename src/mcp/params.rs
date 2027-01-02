//! Typed MCP tool parameters and schemas.
//!
//! Each tool takes one `Deserialize + JsonSchema` struct. Field doc comments
//! become JSON Schema descriptions, so MCP clients see the same option names
//! and validation rules as the CLI.

use crate::recovery::{Failure, Recovery};
use crate::search::searcher::SearchMode;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};

/// Default `map.max_lines`.
pub const DEFAULT_MAP_MAX_LINES: usize = 300;
/// Default `map.max_filesize` (2 MiB, matching the CLI `2M` default).
pub const DEFAULT_MAP_MAX_FILESIZE: u64 = 2 * 1024 * 1024;
/// Default `impact.depth`.
pub const DEFAULT_IMPACT_DEPTH: usize = 4;
/// Default `impact.time`.
pub const DEFAULT_IMPACT_TIME: f64 = 2.0;
/// Default `impact.epsilon`.
pub const DEFAULT_IMPACT_EPSILON: f64 = 0.0001;
/// Default `pack.max_tokens`.
pub const DEFAULT_PACK_MAX_TOKENS: usize = 4000;

fn default_map_max_lines() -> usize {
    DEFAULT_MAP_MAX_LINES
}

fn default_map_max_filesize() -> u64 {
    DEFAULT_MAP_MAX_FILESIZE
}

fn default_impact_depth() -> usize {
    DEFAULT_IMPACT_DEPTH
}

fn default_impact_time() -> f64 {
    DEFAULT_IMPACT_TIME
}

fn default_impact_epsilon() -> f64 {
    DEFAULT_IMPACT_EPSILON
}

fn default_pack_max_tokens() -> usize {
    DEFAULT_PACK_MAX_TOKENS
}

/// Search output mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchModeParam {
    /// Print matching lines (optionally with context).
    #[default]
    Content,
    /// Search file names/paths instead of contents.
    FileNames,
    /// Print each matching file path once.
    FilesWithMatches,
    /// Print paths of files that contain no match.
    FilesWithoutMatch,
    /// Print one match count per file.
    Count,
}

impl From<SearchModeParam> for SearchMode {
    fn from(mode: SearchModeParam) -> Self {
        match mode {
            SearchModeParam::Content => SearchMode::Content,
            SearchModeParam::FileNames => SearchMode::FileNames,
            SearchModeParam::FilesWithMatches => SearchMode::FilesWithMatches,
            SearchModeParam::FilesWithoutMatch => SearchMode::FilesWithoutMatch,
            SearchModeParam::Count => SearchMode::Count,
        }
    }
}

/// Parameters for the `search` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(extend(
    "if" = { "required": ["outline"], "properties": { "outline": { "const": true } } },
    "else" = { "required": ["pattern"] }
))]
pub struct SearchParams {
    /// Regex or literal pattern to search for. Omit it or use an empty string when `outline` is true.
    #[serde(default, deserialize_with = "deserialize_search_pattern")]
    #[schemars(with = "String", skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Files or directories to search, relative to the workspace root (default: workspace root).
    #[serde(default)]
    pub paths: Vec<String>,
    /// Optional file extension filter (case-insensitive, e.g. `rs`).
    pub ext: Option<String>,
    /// Restrict to built-in language types (e.g. `rust`, `python`, `typescript`).
    #[serde(default)]
    pub types: Vec<String>,
    /// Report mode: `content`, `file_names`, `files_with_matches`, `files_without_match`, or `count`.
    #[serde(default)]
    pub mode: SearchModeParam,
    /// Emit compact agent-oriented lines (default: true).
    #[serde(default = "default_true")]
    pub agent: bool,
    /// Emit newline-delimited JSON records.
    #[serde(default)]
    pub json: bool,
    /// Include a structured result when a completed search returns no results.
    #[serde(default)]
    pub explain_no_match: bool,
    /// Estimated output token budget; output stops cleanly when reached.
    pub max_tokens: Option<usize>,
    /// Show only common symbol definitions. Omit `pattern` to list all matching definitions.
    #[serde(default)]
    pub outline: bool,
    /// Maximum number of results (defaults to 100 in agent mode).
    pub max_results: Option<usize>,
    /// Maximum matches per file (0 disables content/count hits).
    pub max_count: Option<usize>,
    /// Worker limit (at least 1). MCP traversal uses one shared-pool worker per request.
    pub threads: Option<usize>,
    /// Treat the pattern as a literal string instead of a regex.
    #[serde(default)]
    pub fixed_strings: bool,
    /// Force case-insensitive matching (conflicts with `case_sensitive`).
    #[serde(default)]
    pub ignore_case: bool,
    /// Force case-sensitive matching, disabling smart-case.
    #[serde(default)]
    pub case_sensitive: bool,
    /// Number of context lines before and after each content match.
    #[serde(default)]
    pub context: usize,
    /// Skip files larger than this many bytes.
    pub max_filesize: Option<u64>,
    /// Include/exclude globs; prefix with `!` to exclude.
    #[serde(default)]
    pub globs: Vec<String>,
    /// Search hidden files and directories.
    #[serde(default)]
    pub hidden: bool,
    /// Do not respect `.ignore` or `.gitignore` files.
    #[serde(default)]
    pub no_ignore: bool,
    /// Follow symlinks while traversing.
    #[serde(default)]
    pub follow: bool,
    /// Sort results deterministically by path and line.
    #[serde(default)]
    pub sort: bool,
    /// Attach enclosing symbol details and group noisy matches (content mode only).
    #[serde(default)]
    pub shape: bool,
    /// Collapse near-duplicate matches (content mode only).
    #[serde(default)]
    pub dedup: bool,
    /// Include scan statistics in the tool output.
    #[serde(default)]
    pub stats: bool,
}

fn default_true() -> bool {
    true
}

fn deserialize_search_pattern<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

impl SearchParams {
    /// Validate option combinations before invoking the search engine.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_recovery().map_err(|error| error.message)
    }

    pub(crate) fn validate_recovery(&self) -> Result<(), Failure> {
        if !self.outline {
            let pattern = self.pattern.as_deref().ok_or_else(|| {
                Failure::with(
                    "pattern is required unless outline is true",
                    Recovery::new(
                        "missing_argument",
                        "pattern",
                        "Supply the required `pattern` argument.",
                    ),
                )
            })?;
            if pattern.trim().is_empty() {
                return Err(Failure::invalid(
                    "pattern",
                    "pattern must not be empty unless outline is true",
                    "Provide a non-empty pattern.",
                ));
            }
        }
        if self.ignore_case && self.case_sensitive {
            return Err(Failure::invalid(
                "ignore_case",
                "ignore_case and case_sensitive cannot both be true",
                "Set only one of ignore_case and case_sensitive to true.",
            ));
        }
        if self.outline && self.mode == SearchModeParam::FileNames {
            return Err(Failure::invalid(
                "outline",
                "outline cannot be combined with file_names mode",
                "Set outline to false for file_names mode.",
            ));
        }
        if (self.shape || self.dedup) && self.mode != SearchModeParam::Content {
            return Err(Failure::invalid(
                "mode",
                "shape and dedup are only supported in content mode",
                "Use mode `content` with shape or dedup, or disable those options.",
            ));
        }
        if self.threads == Some(0) {
            return Err(Failure::invalid(
                "threads",
                "threads must be at least 1",
                "Omit threads to use the default, or set it to an integer of at least 1.",
            ));
        }
        Ok(())
    }
}

/// Parameters for the `read` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReadParams {
    /// Files or ranges (`path/file.rs`, `path/file.rs:10-20`, `path/file.rs:7`), relative to the workspace root.
    pub targets: Vec<String>,
    /// Skip N lines before reading (0-indexed); conflicts with `lines`.
    pub skip: Option<usize>,
    /// Maximum number of lines to return; conflicts with `lines`.
    pub limit: Option<usize>,
    /// 1-indexed inclusive line range `START-END` or `START..END`; conflicts with `skip`/`limit`.
    pub lines: Option<String>,
    /// Emit newline-delimited JSON line records.
    #[serde(default)]
    pub json: bool,
    /// Track file hashes in `.ripseek/sessions/<ID>.json` and stub unchanged reads.
    pub session: Option<String>,
    /// Use delta stubs local to this MCP connection unless a session ID is supplied.
    #[serde(default)]
    pub delta: bool,
}

impl ReadParams {
    /// Validate target presence and line-range option conflicts.
    pub fn validate(&self) -> Result<(), String> {
        if self.targets.is_empty() {
            return Err("targets must not be empty".to_string());
        }
        if self.lines.is_some() && (self.skip.is_some() || self.limit.is_some()) {
            return Err("lines cannot be combined with skip or limit".to_string());
        }
        Ok(())
    }
}

/// Parameters for the `map` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MapParams {
    /// File or directory to map, relative to the workspace root (default: workspace root).
    pub path: Option<String>,
    /// Maximum number of output lines/symbols (default: 300).
    #[serde(default = "default_map_max_lines")]
    pub max_lines: usize,
    /// Skip files larger than this many bytes (default: 2 MiB).
    #[serde(default = "default_map_max_filesize")]
    pub max_filesize: u64,
    /// Maximum symbols shown per file (0 = unlimited; ignored for direct single-file mapping).
    #[serde(default)]
    pub max_per_file: usize,
    /// Emit newline-delimited JSON records.
    #[serde(default)]
    pub json: bool,
}

/// Parameters for the `sym` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SymParams {
    /// Exact symbol name to find.
    pub name: String,
    /// File or directory to search, relative to the workspace root (default: workspace root).
    pub path: Option<String>,
    /// Emit newline-delimited JSON records.
    #[serde(default)]
    pub json: bool,
    /// Print only the declaration signature without the body.
    #[serde(default)]
    pub signature_only: bool,
}

impl SymParams {
    /// Validate that a symbol name was supplied.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("symbol name must not be empty".to_string());
        }
        Ok(())
    }
}

/// One search/replace operation for the `edit` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EditOperation {
    /// File path relative to the workspace root.
    pub file: String,
    /// Exact (or whitespace-normalized unique) text to replace.
    pub search: String,
    /// Replacement text.
    pub replace: String,
    /// Optional expected full file revision (SHA-256 hex, 12-64 prefix, optional `@`/`sha256:`).
    #[serde(default)]
    pub expected_hash: Option<String>,
    /// Optional expected 0-based half-open byte span for the match (`{start,end}` or `[start,end]`).
    #[serde(default)]
    pub expected_span: Option<serde_json::Value>,
    /// Optional exact enclosing declaration name guarding the match.
    #[serde(default)]
    pub expected_symbol: Option<String>,
}

/// Parameters for the `edit` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EditParams {
    /// Atomic batch of search/replace operations. Empty or no-op batches succeed without changes.
    pub operations: Vec<EditOperation>,
    /// Skip configured pre/post hooks in `.ripseek/hooks.json`.
    #[serde(default)]
    pub no_hooks: bool,
    /// Restore the pre-edit checkpoint if a strict post-edit hook fails.
    #[serde(default)]
    pub rollback_on_hook_fail: bool,
    /// Validate and return a reusable plan token plus diff without writing files.
    #[serde(default)]
    pub dry_run: bool,
    /// Revalidate and commit a token previously returned by `dry_run`.
    #[serde(default)]
    pub plan: Option<String>,
}

/// Parameters for the `impact` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ImpactParams {
    /// Exact symbol name to analyze.
    pub symbol: String,
    /// Optional file filter to disambiguate symbols with the same name.
    pub file: Option<String>,
    /// Maximum caller/callee traversal depth (1-64, default: 4).
    #[serde(default = "default_impact_depth")]
    pub depth: usize,
    /// Heat-kernel diffusion time t (default: 2.0).
    #[serde(default = "default_impact_time")]
    pub time: f64,
    /// Diffusion tail tolerance epsilon (default: 0.0001).
    #[serde(default = "default_impact_epsilon")]
    pub epsilon: f64,
    /// Emit a single structured JSON record.
    #[serde(default)]
    pub json: bool,
}

impl ImpactParams {
    /// Validate symbol, depth, and diffusion parameters.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_recovery().map_err(|error| error.message)
    }

    pub(crate) fn validate_recovery(&self) -> Result<(), Failure> {
        if self.symbol.trim().is_empty() {
            return Err(Failure::invalid(
                "symbol",
                "symbol must not be empty",
                "Supply an exact symbol name.",
            ));
        }
        if self.depth == 0 || self.depth > 64 {
            return Err(Failure::invalid(
                "depth",
                "depth must be between 1 and 64",
                "Set depth to an integer from 1 through 64, or omit it for the default.",
            ));
        }
        if !self.time.is_finite() || self.time <= 0.0 {
            return Err(Failure::invalid(
                "time",
                "time must be positive and finite",
                "Set time to a positive finite number, or omit it for the default.",
            ));
        }
        if !self.epsilon.is_finite() || self.epsilon <= 0.0 {
            return Err(Failure::invalid(
                "epsilon",
                "epsilon must be positive and finite",
                "Set epsilon to a positive finite number, or omit it for the default.",
            ));
        }
        Ok(())
    }
}

/// Parameters for the `pack` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PackParams {
    /// Natural-language or symbol query describing the context slice to pack.
    pub query: String,
    /// Hard output token budget (default: 4000).
    #[serde(default = "default_pack_max_tokens")]
    pub max_tokens: usize,
    /// Emit a single structured JSON record.
    #[serde(default)]
    pub json: bool,
}

impl PackParams {
    /// Validate query presence and token budget.
    pub fn validate(&self) -> Result<(), String> {
        if self.query.trim().is_empty() {
            return Err("query must not be empty".to_string());
        }
        if self.max_tokens == 0 {
            return Err("max_tokens must be at least 1".to_string());
        }
        Ok(())
    }
}

/// Parameters for the `index` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct IndexParams {
    /// Count physical lines by extension for the workspace root.
    #[serde(default)]
    pub loc: bool,
    /// Read the last LOC snapshot, falling back to a live scan if unavailable. Requires `loc`.
    #[serde(default)]
    pub loc_cached: bool,
    /// Scan live files and save a LOC snapshot. Requires `loc`.
    #[serde(default)]
    pub loc_refresh: bool,
    /// Ignore any existing index and rebuild from scratch (conflicts with `stats`/`check`).
    #[serde(default)]
    pub rebuild: bool,
    /// Inspect existing index counts without rebuilding (conflicts with `rebuild`/`check`).
    #[serde(default)]
    pub stats: bool,
    /// Check whether the existing index is fresh; stale/missing/corrupt is a tool error.
    #[serde(default)]
    pub check: bool,
    /// Emit a single structured JSON summary record.
    #[serde(default)]
    pub json: bool,
}

impl IndexParams {
    /// Validate mutually exclusive mode flags.
    pub fn validate(&self) -> Result<(), String> {
        if (self.loc_cached || self.loc_refresh) && !self.loc {
            return Err("loc_cached and loc_refresh require loc".to_string());
        }
        if self.loc_cached && self.loc_refresh {
            return Err("loc_cached and loc_refresh are mutually exclusive".to_string());
        }
        if self.loc && (self.rebuild || self.stats || self.check) {
            return Err("loc conflicts with rebuild, stats, and check".to_string());
        }
        let selected = [self.rebuild, self.stats, self.check]
            .into_iter()
            .filter(|selected| *selected)
            .count();
        if selected > 1 {
            return Err("rebuild, stats, and check are mutually exclusive".to_string());
        }
        Ok(())
    }
}

/// Parameters for the `diff` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct DiffParams {
    /// Optional file or directory to limit the diff, relative to the workspace root.
    pub path: Option<String>,
    /// Show staged changes instead of unstaged working tree changes.
    #[serde(default)]
    pub staged: bool,
    /// Show compact per-file change counts only.
    #[serde(default)]
    pub stat: bool,
}

/// Parameters for the `blame` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BlameParams {
    /// File path with optional inclusive `:START-END` or `:LINE` suffix, relative to the workspace root.
    pub target: String,
    /// Emit newline-delimited JSON records.
    #[serde(default)]
    pub json: bool,
}

impl BlameParams {
    /// Validate that a target was supplied.
    pub fn validate(&self) -> Result<(), String> {
        if self.target.trim().is_empty() {
            return Err("blame requires a path".to_string());
        }
        Ok(())
    }
}

/// Action for the `memory` tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryActionParam {
    /// Add a scoped fact for files matching a glob.
    Add,
    /// List stored facts.
    List,
    /// Validate the facts store or show facts matching file paths.
    Check,
}

/// Parameters for the `memory` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MemoryParams {
    /// Action to perform; omitted means `list`.
    pub action: Option<MemoryActionParam>,
    /// File glob such as `src/auth/**` or `*.rs` (required for `add`).
    pub glob: Option<String>,
    /// Short invariant attached when matching files are read or edited (required for `add`).
    pub fact: Option<String>,
    /// Workspace-relative paths to match against stored facts (for `check`).
    #[serde(default)]
    pub paths: Vec<String>,
    /// Emit newline-delimited JSON records for `list`/`check`.
    #[serde(default)]
    pub json: bool,
}

impl MemoryParams {
    /// Resolve the effective action and validate its required fields.
    pub fn action(&self) -> MemoryActionParam {
        self.action.unwrap_or(MemoryActionParam::List)
    }

    /// Validate required fields for the selected action.
    pub fn validate(&self) -> Result<(), String> {
        if self.action() == MemoryActionParam::Add {
            if self
                .glob
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                return Err("memory add requires a non-empty 'glob'".to_string());
            }
            if self
                .fact
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                return Err("memory add requires a non-empty 'fact'".to_string());
            }
        }
        Ok(())
    }
}

/// Parameters for the `report` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReportParams {
    /// Command line that triggered the issue (secrets and home paths are redacted).
    pub command: Option<String>,
    /// Error message or traceback to include (truncated and redacted).
    pub error: Option<String>,
    /// Extra context or reproduction notes (truncated and redacted).
    pub notes: Option<String>,
    /// Allowlisted timing metadata: inline JSON, key=value pairs, or @FILE.
    pub timings: Option<serde_json::Value>,
    /// Emit the report draft as a single JSON record.
    #[serde(default)]
    pub json: bool,
}

/// Parameters for the `undo` tool.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UndoParams {
    /// List saved edit checkpoints instead of restoring one (conflicts with `id`).
    #[serde(default)]
    pub list: bool,
    /// Restore a specific checkpoint batch ID instead of the latest one.
    pub id: Option<String>,
    /// Preview what would be restored without modifying files.
    #[serde(default)]
    pub dry_run: bool,
    /// Overwrite files whose live content differs from the expected checkpoint revision.
    #[serde(default)]
    pub force: bool,
}

impl UndoParams {
    /// Validate checkpoint selection flags.
    pub fn validate(&self) -> Result<(), String> {
        if self.list && self.id.is_some() {
            return Err("list cannot be combined with id".to_string());
        }
        if self.list && self.force {
            return Err("list cannot be combined with force".to_string());
        }
        Ok(())
    }
}
