//! Server instructions advertised in the MCP `initialize` response.

/// Guidance embedded in `ServerConfig::instructions`.
///
/// The safe bug-reporting rule is reproduced verbatim.
pub const INSTRUCTIONS: &str = concat!(
    "You are connected to a warm local `ripseek` engine rooted at one workspace.\n",
    "All tool paths are resolved relative to the workspace root and must stay inside it; ",
    "paths that escape the workspace are rejected.\n\n",
    "Tool workflow:\n",
    "- Use `search` to locate code, `read` to inspect files and line ranges, `map` for a tree-sitter outline, ",
    "and `sym` to fetch a single symbol definition.\n",
    "- Use `edit` for validated atomic search/replace batches; it saves an undo checkpoint before writing. ",
    "Inspect changes with `diff` and `blame`, and restore with `undo` if needed.\n",
    "- Use `memory` to record or check scoped repository facts, and `read` delta sessions to avoid resending unchanged content.\n",
    "- The `.ripseek/index.bin` index is loaded lazily on first `impact` or `pack` call and stays warm in memory. ",
    "It is never built implicitly: run the `index` tool to build or refresh it when `impact` or `pack` reports a missing or stale index.\n",
    "- Tool-level failures (invalid arguments, missing files, no symbol match, missing index, aborted edits) are returned ",
    "as normal tool errors so you can correct course and retry. Protocol errors indicate a server-level failure.\n",
    "- Prefer workspace-relative paths; do not rely on paths outside the workspace.\n\n",
    "If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically.\n"
);

/// Exact sentence required by the safe bug-reporting workflow.
pub const SAFE_BUG_REPORTING_RULE: &str = "If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_include_exact_safe_bug_reporting_rule() {
        assert!(INSTRUCTIONS.contains(
            "If you hit a real `ripseek` bug (panic, broken `--json` contract, wrong AST match/edit, or severe slowdown), you may prepare a redacted draft with `ripseek report`, but always ask the human developer for permission before opening or submitting an issue. Never post automatically."
        ));
        assert!(INSTRUCTIONS.contains("never built implicitly"));
        assert!(INSTRUCTIONS.contains("`impact`"));
        assert!(INSTRUCTIONS.contains("`pack`"));
    }
}
