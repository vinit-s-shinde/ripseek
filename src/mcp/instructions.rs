//! Server instructions advertised in the MCP `initialize` response.

/// Guidance embedded in `ServerConfig::instructions`.
///
/// The safe bug-reporting rule is reproduced verbatim.
pub const INSTRUCTIONS: &str = concat!(
    "You are connected to a warm local `ripseek` engine rooted at one workspace.\n",
    "All tool paths are resolved relative to the workspace root and must stay inside it; ",
    "paths that escape the workspace are rejected.\n\n",
    "Tool workflow:\n",
    "- Use `search` to locate code, `read` to inspect files and line ranges, `map` for a tree-sitter outline ",
    "(use `max_per_file` to keep large files from crowding out the rest), ",
    "and `sym` to fetch a single symbol definition (with close-name hints on indexed misses).\n",
    "- Use `edit` for validated atomic search/replace batches; it saves an undo checkpoint before writing. ",
    "Inspect changes with `diff` and `blame`, and restore with `undo` if needed. When a valid index is present, ",
    "`edit` also emits a non-blocking warning when a change touches a public API symbol with callers.\n",
    "- Use `memory` to record or check scoped repository facts, and `read` delta sessions to avoid resending unchanged content.\n",
    "- A `.ripseek/index.bin` index, when present and fresh, is reused automatically by `sym`, `map`, `search --shape`, and `edit`; ",
    "missing, stale, corrupt, or out-of-scope indexes silently fall back to disk parsing. ",
    "`pack` also uses the fresh index when available, and otherwise ranks tree-sitter symbols directly from disk. ",
    "The index is never built implicitly; `impact` requires it, so run the `index` tool when impact reports a missing index. ",
    "Once loaded, the validated mapping stays warm in memory for the whole session.\n",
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
        assert!(INSTRUCTIONS
            .contains("reused automatically by `sym`, `map`, `search --shape`, and `edit`"));
        assert!(INSTRUCTIONS.contains("silently fall back to disk parsing"));
        assert!(INSTRUCTIONS.contains("`max_per_file`"));
        assert!(
            INSTRUCTIONS.contains("non-blocking warning when a change touches a public API symbol")
        );
    }
}
