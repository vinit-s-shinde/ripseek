//! MCP server definition and tool handlers.
//!
//! Tool calls are validated here, executed on the rayon CPU pool through
//! [`CpuBridge`], and returned as captured text. Expected tool-level failures
//! (bad input, missing files, engine misses) become `CallToolResult::error` so
//! the AI client can correct course; only infrastructure failures surface as
//! protocol errors.

use super::bridge::CpuBridge;
use super::cache::IndexCache;
use super::instructions::INSTRUCTIONS;
use super::params::{
    BlameParams, DiffParams, EditParams, ImpactParams, IndexParams, MapParams, MemoryActionParam,
    MemoryParams, PackParams, ReadParams, ReportParams, SearchParams, SymParams, UndoParams,
};
use super::paths::Workspace;
use crate::ast::{map, sym};
use crate::cli::{
    BlameArgs, DiffArgs, MemoryAction, MemoryAddArgs, MemoryArgs, MemoryCheckArgs, MemoryListArgs,
    ReadArgs, ReportArgs, UndoArgs,
};
use crate::index::impact::{self, ImpactOptions};
use crate::index::store::MappedIndex;
use crate::index::{self, pack};
use crate::recovery::{unique_correction, Failure, Recovery};
use crate::tools::report::REPORT_ERROR_HINT;
use crate::tools::{edit, git, memory, read, report, undo};
use crate::SearchRequest;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData as McpError,
    Implementation, MetaObject, ServerCapabilities, ServerConfig,
};
use rmcp::{tool, tool_handler, tool_router, ServerHandler};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Warm, single-workspace MCP server exposing ripseek tools over stdio.
#[derive(Clone)]
pub struct RipseekServer {
    workspace: Arc<Workspace>,
    bridge: Arc<CpuBridge>,
    cache: Arc<IndexCache>,
    implicit_session: Arc<Mutex<memory::SessionState>>,
    tool_router: ToolRouter<Self>,
}

impl RipseekServer {
    /// Create a server rooted at `root` (canonicalized and confined).
    pub fn new(root: &Path) -> Result<Self, String> {
        let workspace = Workspace::new(root)?;
        let bridge = CpuBridge::new()?;
        let cache = IndexCache::new(workspace.root().to_path_buf());
        Ok(Self {
            workspace: Arc::new(workspace),
            bridge: Arc::new(bridge),
            cache: Arc::new(cache),
            implicit_session: Arc::default(),
            tool_router: Self::tool_router(),
        })
    }

    /// General CPU admission for read, memory and report. Expensive jobs
    /// use run_analysis so they cannot consume the last slot in a multi-worker pool.
    async fn run_cpu<F, E>(&self, work: F) -> Result<CallToolResult, McpError>
    where
        F: FnOnce() -> Result<String, E> + Send + 'static,
        E: Into<Failure> + Send + 'static,
    {
        crate::lang::begin_request();
        Ok(Self::inline_result(self.bridge.run_light(work).await?))
    }

    /// Run one engine closure on the CPU pool, mapping tool errors to MCP tool
    /// results and bridge failures to protocol errors.
    async fn run_analysis<F, E>(&self, work: F) -> Result<CallToolResult, McpError>
    where
        F: FnOnce() -> Result<String, E> + Send + 'static,
        E: Into<Failure> + Send + 'static,
    {
        crate::lang::begin_request();
        Ok(Self::inline_result(self.bridge.run(work).await?))
    }

    /// Map an inline tool result to the MCP success/error shape.
    fn inline_result<E: Into<Failure>>(result: Result<String, E>) -> CallToolResult {
        match result {
            Ok(output) => CallToolResult::success(vec![ContentBlock::text(output)]),
            Err(error) => tool_error(error.into()),
        }
    }
}

fn with_report_hint(message: String) -> String {
    format!("{message}\n{REPORT_ERROR_HINT}")
}

fn set_recovery(result: &mut CallToolResult, recovery: &Recovery) {
    result
        .meta
        .get_or_insert_with(MetaObject::default)
        .0
        .insert("ripseek/recovery".to_string(), json!(recovery));
}

fn tool_error(error: Failure) -> CallToolResult {
    let Failure {
        message,
        recovery,
        structured,
    } = error;
    let mut result = CallToolResult::error(vec![ContentBlock::text(with_report_hint(message))]);
    if let Some(structured) = structured {
        result.structured_content = Some(structured);
    }
    if let Some(recovery) = recovery {
        if let Some(hint) = recovery.suggestions.first() {
            result
                .content
                .push(ContentBlock::text(format!("Hint: {hint}")));
        }
        set_recovery(&mut result, &recovery);
    }
    result
}

#[tool_router]
impl RipseekServer {
    /// Search files and contents with the same engine and options as the CLI.
    #[tool(
        name = "search",
        description = "Search file contents or file names inside the workspace. Supports regex or literal patterns, filters, context, outlines, shapes, deduplication, and opt-in structured no-match results.",
        annotations(
            title = "Search",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn search(
        &self,
        Parameters(params): Parameters<SearchParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let cache = Arc::clone(&self.cache);
        crate::lang::begin_request();
        match self
            .bridge
            .run(move || search_impl(&workspace, &cache, params))
            .await?
        {
            Ok((text, no_match)) => {
                let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
                if let Some(record) = no_match {
                    result.content.push(ContentBlock::text(record.to_string()));
                    result.structured_content = Some(record);
                }
                Ok(result)
            }
            Err(error) => Ok(tool_error(error)),
        }
    }

    /// Read one or more files or line ranges, with optional delta sessions.
    #[tool(
        name = "read",
        description = "Read files or 1-indexed line ranges in a batch. Returns numbered lines, captures warnings, emits facts for matching paths, and supports session/delta stubs for unchanged content.",
        annotations(
            title = "Read files",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn read(
        &self,
        Parameters(params): Parameters<ReadParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let session = Arc::clone(&self.implicit_session);
        self.run_cpu(move || read_impl(&workspace, params, &session))
            .await
    }

    /// Outline code structure with tree-sitter.
    #[tool(
        name = "map",
        description = "Render a tree-sitter structural outline of a file or directory across ten built-in languages (symbols, imports, and signatures) without function bodies.",
        annotations(
            title = "Map structure",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn map(
        &self,
        Parameters(params): Parameters<MapParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let cache = Arc::clone(&self.cache);
        self.run_analysis(move || map_impl(&workspace, &cache, params))
            .await
    }

    /// Extract a symbol definition by exact name.
    #[tool(
        name = "sym",
        description = "Find a symbol definition by exact name across a workspace path and return its signature and body (or signature only).",
        annotations(
            title = "Find symbol",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn sym(
        &self,
        Parameters(params): Parameters<SymParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let cache = Arc::clone(&self.cache);
        crate::lang::begin_request();
        Ok(self
            .bridge
            .run(move || sym_impl(&workspace, &cache, params))
            .await?
            .unwrap_or_else(tool_error))
    }

    /// Apply validated atomic search/replace edits.
    #[tool(
        name = "edit",
        description = "Apply a validated, atomic batch of search/replace edits with optional revision/span/symbol preconditions, typed conflicts, and reusable dry-run plan tokens. Refuses overlapping or ambiguous matches, saves an undo checkpoint, and returns the unified diff, warnings, and matching facts.",
        annotations(
            title = "Edit files",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn edit(
        &self,
        Parameters(params): Parameters<EditParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let cache = Arc::clone(&self.cache);
        self.run_analysis(move || edit_impl(&workspace, &cache, params))
            .await
    }

    /// Analyze the blast radius of a symbol using the warm index.
    #[tool(
        name = "impact",
        description = "Analyze direct and transitive callers/callees, linked tests, and API/schema contracts for a symbol using the warm .ripseek/index.bin index.",
        annotations(
            title = "Analyze impact",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn impact(
        &self,
        Parameters(params): Parameters<ImpactParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let cache = Arc::clone(&self.cache);
        self.run_analysis(move || impact_impl(&workspace, &cache, params))
            .await
    }

    /// Pack the densest relevant context slice under a token budget.
    #[tool(
        name = "pack",
        description = "Select and pack relevant symbols under a hard token budget, using the fresh graph index when available and a direct tree-sitter fallback otherwise.",
        annotations(
            title = "Pack context",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn pack(
        &self,
        Parameters(params): Parameters<PackParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        let cache = Arc::clone(&self.cache);
        self.run_analysis(move || pack_impl(&workspace, &cache, params))
            .await
    }

    /// Build, rebuild, inspect, or check the workspace index.
    #[tool(
        name = "index",
        description = "Build, inspect, or check the workspace index, or report live or cached line counts with loc. The warm graph cache is invalidated around index builds.",
        annotations(
            title = "Manage index",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn index(
        &self,
        Parameters(params): Parameters<IndexParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        if params.loc {
            return match self
                .bridge
                .run(move || loc_impl(&workspace, params))
                .await?
            {
                Ok((output, warning)) => {
                    let mut content = vec![ContentBlock::text(output)];
                    if let Some(warning) = warning {
                        content.push(ContentBlock::text(warning));
                    }
                    Ok(CallToolResult::success(content))
                }
                Err(message) => Ok(Self::inline_result(Err(message))),
            };
        }
        let cache = Arc::clone(&self.cache);
        self.run_analysis(move || index_impl(&workspace, &cache, params))
            .await
    }

    /// Show a compact summary of uncommitted git changes.
    #[tool(
        name = "diff",
        description = "Show a compact summary of uncommitted git changes, optionally staged or limited to a workspace path.",
        annotations(
            title = "Git diff",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn diff(
        &self,
        Parameters(params): Parameters<DiffParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        self.run_analysis(move || diff_impl(&workspace, params))
            .await
    }

    /// Show compact line ownership from git blame.
    #[tool(
        name = "blame",
        description = "Show compact line ownership for a workspace file, optionally limited to a 1-indexed line range.",
        annotations(
            title = "Git blame",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn blame(
        &self,
        Parameters(params): Parameters<BlameParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        self.run_analysis(move || blame_impl(&workspace, params))
            .await
    }

    /// Manage scoped repository facts.
    #[tool(
        name = "memory",
        description = "Add, list, or check scoped repository facts stored in .ripseek/facts.json. Facts are surfaced when matching files are read or edited.",
        annotations(
            title = "Repository memory",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn memory(
        &self,
        Parameters(params): Parameters<MemoryParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        self.run_cpu(move || memory_impl(&workspace, params)).await
    }

    /// Generate a safe, redacted bug report draft.
    #[tool(
        name = "report",
        description = "Generate a redacted bug report draft and prefilled GitHub issue URL without contacting the network. Ask the human developer for permission before opening or submitting an issue.",
        annotations(
            title = "Draft bug report",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn report(
        &self,
        Parameters(params): Parameters<ReportParams>,
    ) -> Result<CallToolResult, McpError> {
        self.run_cpu(move || report_impl(params)).await
    }

    /// List, preview, or restore an edit checkpoint.
    #[tool(
        name = "undo",
        description = "List saved pre-edit checkpoints, preview a restore, or restore files from the latest or a specific checkpoint.",
        annotations(
            title = "Undo edits",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn undo(
        &self,
        Parameters(params): Parameters<UndoParams>,
    ) -> Result<CallToolResult, McpError> {
        let workspace = Arc::clone(&self.workspace);
        self.run_analysis(move || undo_impl(&workspace, params))
            .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RipseekServer {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let Some(tool) = self.tool_router.get(&request.name) else {
            let tools = self.tool_router.list_all();
            let recovery =
                unique_correction(&request.name, tools.iter().map(|tool| tool.name.as_ref()))
                    .map(|name| {
                        Recovery::new("unknown_tool", "name", format!("Use tool `{name}`."))
                    })
                    .unwrap_or_else(|| Recovery::none("unknown_tool", "name"));
            return Err(McpError::invalid_params(
                "tool not found",
                Some(json!({"ripseek/recovery": recovery})),
            ));
        };
        let recovery = argument_recovery(&tool.input_schema, request.arguments.as_ref());
        // Only abandon read-only operations. Session reads can publish state,
        // and edits, index builds and undo must finish their transactions.
        let read_only = tool.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true)
            || (request.name == "read"
                && request.arguments.as_ref().is_some_and(|args| {
                    !args.contains_key("session") && args.get("delta") != Some(&Value::Bool(true))
                }));
        let cancel = context.ct.clone();
        let call = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        let pending = self.tool_router.call(call);
        let mut response = if read_only {
            cancel
                .run_until_cancelled(pending)
                .await
                .ok_or_else(|| McpError::internal_error("request cancelled", None))??
        } else {
            pending.await?
        };
        // rmcp keeps deserialization failures at the tool-result level.
        if let CallToolResponse::Complete(result) = &mut response {
            if result.is_error == Some(true)
                && result
                    .content
                    .first()
                    .and_then(ContentBlock::as_text)
                    .is_some_and(|content| {
                        content
                            .text
                            .starts_with("failed to deserialize parameters:")
                    })
            {
                let recovery =
                    recovery.unwrap_or_else(|| Recovery::none("invalid_argument", "arguments"));
                if let Some(hint) = recovery.suggestions.first() {
                    result
                        .content
                        .push(ContentBlock::text(format!("Hint: {hint}")));
                }
                set_recovery(result, &recovery);
            }
        }
        Ok(response)
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("ripseek", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Find a unique, actionable mismatch using the same schema sent by tools/list.
fn argument_recovery(
    schema: &rmcp::model::JsonObject,
    arguments: Option<&rmcp::model::JsonObject>,
) -> Option<Recovery> {
    let mut candidates = Vec::new();
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for name in required.iter().filter_map(Value::as_str) {
            if !arguments.is_some_and(|args| args.contains_key(name)) {
                candidates.push(Recovery::new(
                    "missing_argument",
                    name,
                    format!("Supply the required `{name}` argument."),
                ));
                if candidates.len() > 1 {
                    return None;
                }
            }
        }
    }
    if let Some(arguments) = arguments {
        let properties = schema.get("properties")?.as_object()?;
        for (name, value) in arguments {
            let Some(property) = properties.get(name) else {
                continue;
            };
            let property = property
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/$defs/"))
                .and_then(|name| schema.get("$defs")?.get(name))
                .unwrap_or(property);
            let enum_values = property
                .get("enum")
                .and_then(Value::as_array)
                .map(|values| values.iter().collect::<Vec<_>>())
                .or_else(|| {
                    property
                        .get("oneOf")?
                        .as_array()?
                        .iter()
                        .map(|variant| variant.get("const"))
                        .collect()
                });
            let hint = if let Some(values) = enum_values {
                (!values.contains(&value)).then(|| {
                    format!(
                        "Use one of {} for `{name}`.",
                        values
                            .into_iter()
                            .map(Value::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })
            } else if let Some(expected) = property.get("type").and_then(Value::as_str) {
                let valid = match expected {
                    "string" => value.is_string(),
                    "boolean" => value.is_boolean(),
                    "array" => value.is_array(),
                    "object" => value.is_object(),
                    "number" => value.is_number(),
                    "integer" => value.is_i64() || value.is_u64(),
                    _ => true,
                };
                (!valid).then(|| format!("Supply a JSON value of type `{expected}` for `{name}`."))
            } else {
                None
            };
            if let Some(hint) = hint {
                candidates.push(Recovery::new("invalid_argument", name.as_str(), hint));
                if candidates.len() > 1 {
                    return None;
                }
            }
        }
    }
    candidates.pop()
}

fn push_line(output: &mut String, line: &str) {
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    output.push_str(line);
    if !line.ends_with('\n') {
        output.push('\n');
    }
}

fn utf8_output(bytes: Vec<u8>, label: &str) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|err| format!("{label} produced invalid UTF-8 output: {err}"))
}

fn search_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: SearchParams,
) -> Result<(String, Option<Value>), Failure> {
    params.validate_recovery()?;
    let roots = if params.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        params
            .paths
            .iter()
            .map(|path| {
                workspace
                    .resolve_parameter(path, "paths")
                    .map(PathBuf::from)
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    let request = SearchRequest {
        pattern: params.pattern.unwrap_or_default(),
        roots,
        ext: params.ext,
        types: params.types,
        mode: params.mode.into(),
        agent: params.agent,
        json: params.json,
        max_tokens: params.max_tokens,
        outline: params.outline,
        max_results: params.max_results,
        max_count: params.max_count,
        threads: params.threads,
        fixed_strings: params.fixed_strings,
        ignore_case: params.ignore_case,
        case_sensitive: params.case_sensitive,
        context: params.context,
        context_before: params.context,
        context_after: params.context,
        max_filesize: params.max_filesize,
        globs: params.globs,
        hidden: params.hidden,
        no_ignore: params.no_ignore,
        follow: params.follow,
        sort: params.sort,
        shape: params.shape,
        dedup: params.dedup,
        stats: params.stats,
        timings: false,
    };
    let (output, no_match) =
        crate::search_text_with_provider(&request, Some(cache), params.explain_no_match)?;
    let mut text = output.rendered;
    if let Some(stats) = output.stats {
        push_line(&mut text, stats.trim_end());
    }
    Ok((text, no_match))
}

/// Split a read target into its path portion and optional range suffix while
/// matching the read engine's `PATH:START-END` / `PATH:LINE` syntax.
fn rewrite_read_target(workspace: &Workspace, raw: &str) -> Result<String, String> {
    if let Some(colon) = raw.rfind(':') {
        let suffix = &raw[colon + 1..];
        if !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-' || byte == b'.')
        {
            let path_part = &raw[..colon];
            if path_part.is_empty() {
                return Err(format!("invalid read target '{raw}': missing path"));
            }
            let resolved = workspace.resolve(path_part)?;
            return Ok(format!("{resolved}:{suffix}"));
        }
    }
    workspace.resolve(raw)
}

fn read_impl(
    workspace: &Workspace,
    params: ReadParams,
    session: &Mutex<memory::SessionState>,
) -> Result<String, String> {
    params.validate()?;
    let mut targets = Vec::with_capacity(params.targets.len());
    for raw in &params.targets {
        targets.push(rewrite_read_target(workspace, raw)?);
    }
    let args = ReadArgs {
        targets,
        skip: params.skip,
        limit: params.limit,
        lines: params.lines,
        json: params.json,
        session: params.session,
        delta: params.delta,
    };
    let outcome = if args.delta && args.session.is_none() {
        let mut state = session
            .lock()
            .map_err(|_| "implicit read session poisoned")?;
        read::read_text(workspace.root(), &args, Some(&mut state))?
    } else {
        read::read_text(workspace.root(), &args, None)?
    };
    let mut text = outcome.output;
    for warning in &outcome.warnings {
        push_line(&mut text, warning.trim_end());
    }
    if outcome.had_error {
        if text.trim().is_empty() {
            return Err("read failed".to_string());
        }
        return Err(text.trim_end().to_string());
    }
    Ok(text)
}

fn map_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: MapParams,
) -> Result<String, Failure> {
    let path = match params.path.as_deref() {
        Some(raw) => workspace.resolve_parameter(raw, "path")?,
        None => ".".to_string(),
    };
    map::map_text_with_provider(
        Path::new(&path),
        params.max_lines,
        params.max_filesize,
        params.max_per_file,
        params.json,
        Some(cache),
    )
    .map_err(existing_path_failure)
}

fn sym_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: SymParams,
) -> Result<CallToolResult, Failure> {
    params.validate().map_err(|_| {
        Failure::invalid(
            "name",
            "symbol name must not be empty",
            "Supply an exact symbol name in name.",
        )
    })?;
    let path = match params.path.as_deref() {
        Some(raw) => workspace.resolve_parameter(raw, "path")?,
        None => ".".to_string(),
    };
    let (rendered, suggestions) = sym::sym_text_with_suggestions(
        Path::new(&path),
        &params.name,
        params.json,
        params.signature_only,
        cache,
    )
    .map_err(existing_path_failure)?;
    if rendered.trim().is_empty() {
        return Err(Failure::with(
            format!("no symbol named '{}' found", params.name.trim()),
            Recovery::none("symbol_not_found", "name"),
        ));
    }
    let mut result = CallToolResult::success(vec![ContentBlock::text(rendered)]);
    if !suggestions.is_empty() {
        set_recovery(
            &mut result,
            &index::graph::symbol_recovery("name", &suggestions),
        );
    }
    Ok(result)
}

fn existing_path_failure(message: String) -> Failure {
    if message.starts_with("path does not exist: ") {
        Failure::with(
            message,
            Recovery::new(
                "invalid_path",
                "path",
                "Use an existing workspace-relative file or directory in path.",
            ),
        )
    } else {
        message.into()
    }
}

fn edit_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: EditParams,
) -> Result<String, Failure> {
    let mut sanitized = Vec::with_capacity(params.operations.len());
    for operation in &params.operations {
        let file = workspace.resolve(&operation.file)?;
        let mut entry = serde_json::Map::new();
        entry.insert("file".to_string(), serde_json::json!(file));
        entry.insert("search".to_string(), serde_json::json!(operation.search));
        entry.insert("replace".to_string(), serde_json::json!(operation.replace));
        if let Some(expected_hash) = &operation.expected_hash {
            entry.insert(
                "expected_hash".to_string(),
                serde_json::json!(expected_hash),
            );
        }
        if let Some(expected_span) = &operation.expected_span {
            entry.insert(
                "expected_span".to_string(),
                serde_json::json!(expected_span),
            );
        }
        if let Some(expected_symbol) = &operation.expected_symbol {
            entry.insert(
                "expected_symbol".to_string(),
                serde_json::json!(expected_symbol),
            );
        }
        sanitized.push(serde_json::Value::Object(entry));
    }
    let payload = if params.plan.is_some() && params.operations.is_empty() {
        None
    } else {
        Some(
            serde_json::to_string(&sanitized)
                .map_err(|err| Failure::from(format!("failed to encode edit payload: {err}")))?,
        )
    };
    let options = edit::EditOptions {
        dry_run: params.dry_run,
        plan: params.plan.clone(),
        confine_to_root: true,
    };
    let outcome = edit::apply_edits_with_options(
        workspace.root(),
        payload.as_deref(),
        params.no_hooks,
        params.rollback_on_hook_fail,
        Some(cache),
        &options,
    )
    .map_err(|failure| Failure {
        message: failure.message,
        recovery: None,
        structured: failure.structured,
    })?;

    let mut text = outcome.diff.clone();
    for warning in &outcome.warnings {
        push_line(&mut text, warning.trim_end());
    }
    for fact in &outcome.facts {
        push_line(&mut text, &format!("fact [{}] {}", fact.glob, fact.fact));
    }
    if let Some(plan) = &outcome.plan {
        push_line(&mut text, &format!("plan: {plan}"));
    }

    if let Some(error) = outcome.error {
        return if text.trim().is_empty() {
            Err(error.into())
        } else {
            push_line(&mut text, &error);
            Err(text.trim_end().to_string().into())
        };
    }

    if outcome.batch_id.is_none() && outcome.diff.is_empty() {
        if text.trim().is_empty() {
            return Ok("no files changed".to_string());
        }
        let mut message = String::from("no files changed");
        push_line(&mut message, text.trim_end());
        return Ok(message);
    }

    if let Some(batch_id) = outcome.batch_id {
        push_line(&mut text, &format!("checkpoint: {batch_id}"));
    }
    if text.trim().is_empty() {
        Ok("no files changed".to_string())
    } else {
        Ok(text)
    }
}

fn impact_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: ImpactParams,
) -> Result<String, Failure> {
    let options = impact_options(workspace, &params)?;
    let mapped = cache.get_detailed()?;
    crate::work::checkpoint()?;
    render_impact(
        workspace.root(),
        &mapped,
        &params.symbol,
        options,
        params.json,
    )
}

fn impact_options(workspace: &Workspace, params: &ImpactParams) -> Result<ImpactOptions, Failure> {
    params.validate_recovery()?;
    let file = match params.file.as_deref() {
        Some(raw) => Some(workspace.resolve_parameter(raw, "file")?),
        None => None,
    };
    Ok(ImpactOptions {
        file,
        depth: params.depth,
        time: params.time,
        epsilon: params.epsilon,
    })
}

fn render_impact(
    root: &Path,
    mapped: &Arc<MappedIndex>,
    symbol: &str,
    options: ImpactOptions,
    json: bool,
) -> Result<String, Failure> {
    let archived = mapped.archived_validated();
    let target = index::graph::resolve_symbol_detailed(archived, symbol, options.file.as_deref())?;
    let mut report = impact::analyze_impact_id(archived, target, &options)?;
    report.graph = impact::graph_info(root, mapped);
    impact::annotate_linked_tests(root, &mut report.linked_tests);
    Ok(impact::render_report(&report, json))
}

fn pack_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: PackParams,
) -> Result<String, String> {
    params.validate()?;
    pack::pack_text_with_provider(
        workspace.root(),
        &params.query,
        params.max_tokens,
        params.json,
        Some(cache),
    )
}

fn loc_impl(
    workspace: &Workspace,
    params: IndexParams,
) -> Result<(String, Option<String>), String> {
    params.validate()?;
    if params.loc_cached || params.loc_refresh {
        let relative = crate::loc::snapshot_path(Path::new(""));
        workspace.resolve(&relative.to_string_lossy())?;
    }
    let mut out = Vec::new();
    let warning = crate::loc::run_index_at(
        workspace.root(),
        params.loc_cached,
        params.loc_refresh,
        params.json,
        &mut out,
    )?;
    Ok((utf8_output(out, "LOC")?, warning))
}

fn index_impl(
    workspace: &Workspace,
    cache: &IndexCache,
    params: IndexParams,
) -> Result<String, Failure> {
    params.validate()?;
    let is_build = !params.stats && !params.check;
    if is_build {
        cache.invalidate();
    }
    let mut out = Vec::new();
    let result = index::run_detailed(
        workspace.root(),
        params.rebuild,
        params.stats,
        params.check,
        params.json,
        false,
        &mut out,
    );
    if is_build {
        cache.invalidate();
    }
    let output = utf8_output(out, "index")?;
    match result {
        Ok(status) => {
            if let Some(recovery) = status.and_then(index::status_recovery) {
                let code = status.expect("failing check has a status").exit_code();
                Err(Failure::with(
                    format!("{}\nindex exited with status {code}", output.trim_end()),
                    recovery,
                ))
            } else {
                Ok(output)
            }
        }
        Err(mut error) => {
            if !output.trim().is_empty() {
                error.message = format!("{}\n{}", output.trim_end(), error.message);
            }
            Err(error)
        }
    }
}

fn diff_impl(workspace: &Workspace, params: DiffParams) -> Result<String, String> {
    let path = match params.path.as_deref() {
        Some(raw) => Some(PathBuf::from(workspace.resolve(raw)?)),
        None => None,
    };
    let args = DiffArgs {
        path,
        staged: params.staged,
        stat: params.stat,
    };
    git::diff_text(workspace.root(), &args)
}

/// Validate and normalize a blame target while preserving its optional range.
fn rewrite_blame_target(workspace: &Workspace, raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("blame requires a path".to_string());
    }
    if let Some(colon) = raw.rfind(':') {
        let suffix = &raw[colon + 1..];
        if !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-')
        {
            let path_part = &raw[..colon];
            if path_part.is_empty() {
                return Err(format!("invalid blame target '{raw}': missing path"));
            }
            let resolved = workspace.resolve(path_part)?;
            return Ok(format!("{resolved}:{suffix}"));
        }
    }
    workspace.resolve(raw)
}

fn blame_impl(workspace: &Workspace, params: BlameParams) -> Result<String, String> {
    params.validate()?;
    let target = rewrite_blame_target(workspace, &params.target)?;
    let args = BlameArgs {
        target,
        json: params.json,
    };
    git::blame_text(workspace.root(), &args)
}

fn memory_impl(workspace: &Workspace, params: MemoryParams) -> Result<String, String> {
    params.validate()?;
    let action = match params.action() {
        MemoryActionParam::Add => {
            let glob = params
                .glob
                .clone()
                .ok_or_else(|| "memory add requires a non-empty 'glob'".to_string())?;
            let fact = params
                .fact
                .clone()
                .ok_or_else(|| "memory add requires a non-empty 'fact'".to_string())?;
            MemoryAction::Add(MemoryAddArgs { glob, fact })
        }
        MemoryActionParam::List => MemoryAction::List(MemoryListArgs { json: params.json }),
        MemoryActionParam::Check => {
            let mut paths = Vec::with_capacity(params.paths.len());
            for raw in &params.paths {
                paths.push(workspace.resolve(raw)?);
            }
            MemoryAction::Check(MemoryCheckArgs {
                paths,
                json: params.json,
            })
        }
    };
    let mut out = Vec::new();
    memory::run_at(
        workspace.root(),
        MemoryArgs {
            action: Some(action),
        },
        &mut out,
    )?;
    utf8_output(out, "memory")
}

fn report_impl(params: ReportParams) -> Result<String, String> {
    let timings = params.timings.map(|value| match value {
        Value::String(text) => text,
        other => other.to_string(),
    });
    let args = ReportArgs {
        command: params.command,
        error: params.error,
        notes: params.notes,
        timings,
        json: params.json,
    };
    Ok(report::report_text(&args))
}

fn undo_impl(workspace: &Workspace, params: UndoParams) -> Result<String, String> {
    params.validate()?;
    let args = UndoArgs {
        list: params.list,
        id: params.id,
        dry_run: params.dry_run,
        force: params.force,
    };
    let mut warnings = Vec::new();
    match undo::run_text_collecting(workspace.root(), args, &mut warnings) {
        Ok(mut text) => {
            for warning in &warnings {
                push_line(&mut text, warning.trim_end());
            }
            Ok(text)
        }
        Err(mut message) => {
            for warning in &warnings {
                push_line(&mut message, warning.trim_end());
            }
            Err(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn error_hint_is_attached_to_mcp_tool_errors() {
        let error = with_report_hint("unexpected contract result".to_string());
        assert!(error.starts_with("unexpected contract result\n"));
        assert!(error.contains(REPORT_ERROR_HINT));
    }

    fn workspace() -> (PathBuf, Workspace) {
        let id = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("ripseek-mcp-server-{id}-{nanos}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn demo() { let x = 1; }\n").unwrap();
        let workspace = Workspace::new(&root).unwrap();
        (root, workspace)
    }

    #[test]
    fn rewrites_read_targets_with_ranges_and_confinement() {
        let (root, workspace) = workspace();
        assert_eq!(
            rewrite_read_target(&workspace, "src/lib.rs:10-20").unwrap(),
            "src/lib.rs:10-20"
        );
        assert_eq!(
            rewrite_read_target(&workspace, "./src/../src/lib.rs:7").unwrap(),
            "src/lib.rs:7"
        );
        assert!(rewrite_read_target(&workspace, "../outside.rs:1-2").is_err());
        assert!(rewrite_read_target(&workspace, ":1-2").is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rewrites_blame_targets_with_ranges_and_confinement() {
        let (root, workspace) = workspace();
        assert_eq!(
            rewrite_blame_target(&workspace, "src/lib.rs:1-3").unwrap(),
            "src/lib.rs:1-3"
        );
        assert_eq!(
            rewrite_blame_target(&workspace, " src/lib.rs ").unwrap(),
            "src/lib.rs"
        );
        assert!(rewrite_blame_target(&workspace, "../outside.rs").is_err());
        assert!(rewrite_blame_target(&workspace, ":3").is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn edit_noop_returns_no_files_changed() {
        let (root, workspace) = workspace();
        let cache = IndexCache::new(workspace.root().to_path_buf());
        let params = EditParams {
            operations: vec![],
            no_hooks: true,
            rollback_on_hook_fail: false,
            dry_run: false,
            plan: None,
        };
        let out = edit_impl(&workspace, &cache, params).unwrap();
        assert_eq!(out, "no files changed");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn edit_rewrites_paths_and_applies_with_checkpoint() {
        let (root, workspace) = workspace();
        let cache = IndexCache::new(workspace.root().to_path_buf());
        let params = EditParams {
            operations: vec![super::super::params::EditOperation {
                file: "./src/lib.rs".to_string(),
                search: "let x = 1;".to_string(),
                replace: "let x = 2;".to_string(),
                expected_hash: None,
                expected_span: None,
                expected_symbol: None,
            }],
            no_hooks: true,
            rollback_on_hook_fail: false,
            dry_run: false,
            plan: None,
        };
        let out = edit_impl(&workspace, &cache, params).unwrap();
        assert!(out.contains("--- src/lib.rs"), "{out}");
        assert!(out.contains("+pub fn demo() { let x = 2; }"), "{out}");
        assert!(out.contains("checkpoint: "), "{out}");
        assert_eq!(
            fs::read_to_string(root.join("src/lib.rs")).unwrap(),
            "pub fn demo() { let x = 2; }\n"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn sym_miss_is_tool_error() {
        let (_root, workspace) = workspace();
        let cache = IndexCache::new(workspace.root().to_path_buf());
        let params = SymParams {
            name: "definitely_missing_symbol".to_string(),
            path: Some("src/lib.rs".to_string()),
            json: false,
            signature_only: false,
        };
        let err = sym_impl(&workspace, &cache, params).unwrap_err();
        assert!(err.message.contains("no symbol named"), "{err:?}");
    }
}
