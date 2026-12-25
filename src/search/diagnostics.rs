use crate::recovery::{Failure, Recovery};
use crate::{SearchConfig, SearchMode, SearchRequest, StatsSnapshot};
use serde_json::{json, Value};
use std::io;
use std::path::PathBuf;

pub(crate) fn pattern_error(pattern: &str, error: regex::Error) -> Failure {
    let recovery = match error {
        regex::Error::Syntax(_) => Recovery::new(
            "invalid_pattern",
            "pattern",
            "Correct the regex, or set fixed_strings to true to search for the pattern literally.",
        ),
        regex::Error::CompiledTooBig(_) => Recovery::new(
            "pattern_too_large",
            "pattern",
            "Use a smaller regex in pattern.",
        ),
        _ => Recovery::none("invalid_pattern", "pattern"),
    };
    Failure::with(
        format!("Invalid regex pattern '{pattern}': {error}"),
        recovery,
    )
}

pub(crate) fn check_roots(roots: &[PathBuf]) -> Result<(), Failure> {
    for root in roots {
        if let Err(error) = std::fs::metadata(root) {
            let recovery = if error.kind() == io::ErrorKind::NotFound
                || error.kind() == io::ErrorKind::NotADirectory
            {
                Recovery::new(
                    "invalid_path",
                    "paths",
                    "Use an existing file or directory for each search path.",
                )
            } else {
                Recovery::none("search_execution", "paths")
            };
            return Err(Failure::with(
                format!(
                    "failed to inspect search path '{}': {error}",
                    root.display()
                ),
                recovery,
            ));
        }
    }
    Ok(())
}

pub(crate) fn no_match_record(
    request: &SearchRequest,
    roots: &[PathBuf],
    config: &SearchConfig,
    case_insensitive: bool,
    stats: StatsSnapshot,
) -> Result<Value, Failure> {
    let base = std::env::current_dir()
        .map_err(|error| format!("failed to resolve search base directory: {error}"))?;
    let mode = match config.mode {
        SearchMode::Content => "content",
        SearchMode::FileNames => "file_names",
        SearchMode::FilesWithMatches => "files_with_matches",
        SearchMode::FilesWithoutMatch => "files_without_match",
        SearchMode::Count => "count",
    };
    Ok(json!({
        "type": "search_no_match",
        "results": 0,
        "scope": {
            "base": base.to_string_lossy(),
            "paths": roots.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
        },
        "mode": mode,
        "pattern_mode": if request.fixed_strings { "literal" } else { "regex" },
        "case_insensitive": case_insensitive,
        "filters": {
            "ext": config.ext_filter,
            "types": request.types,
            "globs": request.globs,
            "max_filesize": config.max_filesize,
            "hidden": request.hidden,
            "no_ignore": request.no_ignore,
            "follow": request.follow,
            "outline": request.outline,
        },
        "files_scanned": stats.files_scanned,
    }))
}
