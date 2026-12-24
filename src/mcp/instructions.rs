//! Server instructions advertised in the MCP `initialize` response.

/// Guidance embedded in `ServerConfig::instructions`.
///
/// The bug and feature request workflow is included verbatim in MCP guidance.
pub const INSTRUCTIONS: &str = concat!(
    "You are connected to a warm local `ripseek` engine rooted at one workspace.\n",
    "All tool paths are resolved relative to the workspace root and must stay inside it; ",
    "paths that escape the workspace are rejected.\n\n",
    "Tool workflow:\n",
    "- Use `search` to locate code, `read` to inspect files and line ranges, `map` for a tree-sitter outline ",
    "(use `max_per_file` to keep large files from crowding out the rest), ",
    "and `sym` to fetch a single symbol definition (with close-name hints on indexed misses).\n",
    "- For optional AST grammars use ripseek lang list and explicitly run ripseek lang install <id> from a terminal. Retry the tool after installation. Project code stays local.\n",
    "- Built-in AST languages: Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP. C headers (.h) use the C grammar.\n",
    "- Use `edit` for validated atomic search/replace batches; it saves an undo checkpoint before writing. ",
    "Inspect changes with `diff` and `blame`, and restore with `undo` if needed. When a valid index is present, ",
    "`edit` also emits a non-blocking warning when a change touches a public API symbol with callers.\n",
    "- Use `memory` to record or check scoped repository facts, and `read` delta sessions to avoid resending unchanged content.\n",
    "- A `.ripseek/index.bin` index, when present and fresh, is reused automatically by `sym`, `map`, `search --shape`, and `edit`; ",
    "missing, stale, corrupt, or out-of-scope indexes silently fall back to disk parsing. ",
    "`pack` also uses the fresh index when available, and otherwise ranks tree-sitter symbols directly from disk. ",
    "The index is never built implicitly; `impact` requires it, so run the `index` tool when impact reports a missing index. ",
    "Once loaded, the validated mapping stays warm in memory for the whole session.\n",
    "- Use `index` with `loc: true` to report live workspace line counts by extension. ",
    "Add `loc_refresh: true` to save a snapshot, or `loc_cached: true` to read the last saved snapshot.\n",
    "- Tool-level failures (invalid arguments, missing files, no symbol match, missing index, aborted edits) are returned ",
    "as normal tool errors so you can correct course and retry; do not report routine user/input errors as bugs. ",
    "If a tool returns a contract violation, impossible result, or other unexpected engine failure, or MCP reports a parameter ",
    "deserialization/contract error, include the report hint in your response and offer to prepare a redacted draft. ",
    "Protocol errors indicate a server-level failure.\n",
    "- Prefer workspace-relative paths; do not rely on paths outside the workspace.\n\n",
    "When a `ripseek` process panics, emits broken `--json`, returns a wrong AST match/edit, or has a severe slowdown, run `ripseek report` to prepare a redacted bug-report draft and show it to the human. After explicit approval, submit it with the available GitHub issue tool or `gh issue create`; never submit without permission.\n",
    "If the user suggests a feature but does not ask you to implement it, ask whether they want a GitHub feature-request issue drafted. If yes, draft it and show it for approval; submit it with the available GitHub issue tool or `gh issue create` only after explicit permission. Never create issues automatically or use the bug-report command for feature requests. If they ask you to implement the feature, work on the implementation instead of interrupting with an issue prompt.\n",
);

/// Exact bug-reporting rule required in installed-agent instructions.
pub const SAFE_BUG_REPORTING_RULE: &str = "When a `ripseek` process panics, emits broken `--json`, returns a wrong AST match/edit, or has a severe slowdown, run `ripseek report` to prepare a redacted bug-report draft and show it to the human. After explicit approval, submit it with the available GitHub issue tool or `gh issue create`; never submit without permission.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_include_exact_safe_bug_reporting_rule() {
        assert!(INSTRUCTIONS.contains(SAFE_BUG_REPORTING_RULE));
        assert!(INSTRUCTIONS.contains("If the user suggests a feature"));
        assert!(INSTRUCTIONS.contains("only after explicit permission"));
        assert!(INSTRUCTIONS.contains("do not report routine user/input errors as bugs"));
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
