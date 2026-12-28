//! Shared helpers for reading symbol metadata and resolving symbols from the
//! validated archived call-graph index.

use crate::index::schema::ArchivedIndex;
use crate::recovery::{Failure, Recovery};
use std::collections::HashMap;

/// Owned metadata for one indexed symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolMeta {
    pub id: u32,
    pub file_id: u32,
    pub name: String,
    pub kind: String,
    pub signature: String,
    pub path: String,
    pub language: String,
    pub start_line: u32,
    pub end_line: u32,
}

/// Symbol and file metadata borrowed from the archive.
pub(crate) struct SymbolMetaRef<'a> {
    pub id: u32,
    pub qualified: &'a str,
    pub file_id: u32,
    pub name: &'a str,
    pub kind: &'a str,
    pub signature: &'a str,
    pub path: &'a str,
    pub language: &'a str,
    pub start_line: u32,
    pub end_line: u32,
}

impl SymbolMetaRef<'_> {
    pub(crate) fn is_public(&self) -> bool {
        is_public_declaration(self.language, self.name, self.signature)
    }
}

pub(crate) fn symbol_meta_ref(index: &ArchivedIndex, id: u32) -> Option<SymbolMetaRef<'_>> {
    let symbol = index.symbols.as_slice().get(id as usize)?;
    let file_id = symbol.file_id.to_native();
    let file = index.files.as_slice().get(file_id as usize)?;
    Some(SymbolMetaRef {
        id: symbol.id.to_native(),
        qualified: index.contexts.get(id as usize)?.qualified.as_str(),
        file_id,
        name: symbol.name.as_str(),
        kind: symbol.kind.as_str(),
        signature: symbol.signature.as_str(),
        path: file.path.as_str(),
        language: file.language.as_str(),
        start_line: symbol.start_line.to_native(),
        end_line: symbol.end_line.to_native(),
    })
}

/// Resolve owned symbol metadata by zero-based symbol ID.
pub fn symbol_meta(index: &ArchivedIndex, id: u32) -> Option<SymbolMeta> {
    let meta = symbol_meta_ref(index, id)?;
    Some(SymbolMeta {
        id: meta.id,
        file_id: meta.file_id,
        name: meta.name.to_owned(),
        kind: meta.kind.to_owned(),
        signature: meta.signature.to_owned(),
        path: meta.path.to_owned(),
        language: meta.language.to_owned(),
        start_line: meta.start_line,
        end_line: meta.end_line,
    })
}

/// Owned metadata for every symbol in table order.
pub fn collect_symbol_meta(index: &ArchivedIndex) -> Vec<SymbolMeta> {
    (0..index.symbols.len())
        .filter_map(|id| symbol_meta(index, id as u32))
        .collect()
}

/// Resolve an exact symbol name, optionally restricted to a file path.
///
/// Accepts relative paths (including a leading `./`), suffixes such as
/// `lib.rs`, or paths that end with the indexed relative path.
pub fn resolve_symbol(
    index: &ArchivedIndex,
    name: &str,
    file: Option<&str>,
) -> Result<u32, String> {
    resolve_symbol_detailed(index, name, file).map_err(|error| error.message)
}

pub(crate) fn resolve_symbol_detailed(
    index: &ArchivedIndex,
    name: &str,
    file: Option<&str>,
) -> Result<u32, Failure> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(Failure::invalid(
            "symbol",
            "symbol name must not be empty",
            "Supply an exact symbol name.",
        ));
    }
    let filter = file.map(normalize_path_filter);
    let mut matches = Vec::new();
    let files = index.files.as_slice();
    let leaf = trimmed.rsplit("::").next().unwrap_or(trimmed);
    for symbol in index.symbols_named(leaf) {
        if trimmed != leaf
            && (symbol.kind.as_str() == "impl"
                || index.contexts[symbol.id.to_native() as usize]
                    .qualified
                    .as_str()
                    != trimmed)
        {
            continue;
        }
        let file_id = symbol.file_id.to_native() as usize;
        let Some(entry) = files.get(file_id) else {
            continue;
        };
        let path = entry.path.as_str();
        if let Some(filter) = filter.as_deref() {
            if !path_matches_filter(path, filter) {
                continue;
            }
        }
        matches.push((symbol.id.to_native(), path, symbol.start_line.to_native()));
    }
    match matches.len() {
        0 => {
            let candidates = index.symbols.as_slice().iter().filter_map(|symbol| {
                if symbol.kind.as_str() == "impl" {
                    return None;
                }
                let entry = files.get(symbol.file_id.to_native() as usize)?;
                if filter
                    .as_deref()
                    .is_some_and(|filter| !path_matches_filter(entry.path.as_str(), filter))
                {
                    return None;
                }
                Some(symbol.name.as_str())
            });
            let suggestions = suggest_names(candidates, trimmed);
            let message = match file {
                Some(file) => {
                    format!("symbol '{trimmed}' not found in index for file '{file}'")
                }
                None => format!("symbol '{trimmed}' not found in index"),
            };
            let message = if suggestions.is_empty() {
                message
            } else {
                format!(
                    "{message}. Did you mean: {}?",
                    suggestions
                        .iter()
                        .map(|name| format!("`{name}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            Err(Failure::with(
                message,
                symbol_recovery("symbol", &suggestions),
            ))
        }
        1 => Ok(matches[0].0),
        _ => {
            matches.sort_by_key(|&(id, path, line)| (path, line, id));
            let locations = matches
                .iter()
                .map(|(_, path, line)| format!("{path}:{line}"))
                .collect::<Vec<_>>()
                .join(", ");
            let message = if filter.is_some() {
                format!("symbol '{trimmed}' is still ambiguous ({locations})")
            } else {
                format!("symbol '{trimmed}' is ambiguous; use --file <PATH> (matches: {locations})")
            };
            let mut recovery = Recovery::none("ambiguous_symbol", "file");
            // A file argument only helps if its path filter selects one definition.
            let (_, path, _) = &matches[0];
            if matches
                .iter()
                .filter(|(_, other, _)| path_matches_filter(other, path))
                .count()
                == 1
            {
                recovery
                    .suggestions
                    .push(format!("Set file to `{path}` to select that definition."));
            }
            Err(Failure::with(message, recovery))
        }
    }
}

pub(crate) fn symbol_recovery(parameter: &'static str, names: &[String]) -> Recovery {
    let mut recovery = Recovery::none("symbol_not_found", parameter);
    recovery.suggestions = names
        .iter()
        .map(|name| format!("Set {parameter} to `{name}`."))
        .collect();
    recovery
}

/// Return up to three deterministic, close matches for a symbol-name miss.
pub fn suggest_names<'a>(names: impl IntoIterator<Item = &'a str>, query: &str) -> Vec<String> {
    let exact_query = query.trim();
    let query = exact_query.to_ascii_lowercase();
    if query.is_empty() {
        return Vec::new();
    }

    let query_chars: Vec<char> = query.chars().collect();
    let mut ranked: HashMap<&str, (u8, usize, usize)> = HashMap::new();
    for name in names {
        if crate::work::cancelled() {
            break;
        }
        if name == exact_query {
            continue;
        }
        let candidate = name.to_ascii_lowercase();
        let candidate_chars: Vec<char> = candidate.chars().collect();
        let length_difference = query_chars.len().abs_diff(candidate_chars.len());
        let rank = if candidate.starts_with(&query)
            || (candidate_chars.len() >= 2 && query.starts_with(&candidate))
        {
            Some((0, length_difference, candidate_chars.len()))
        } else if query_chars.len().max(candidate_chars.len()) >= 3 {
            let limit = (query_chars.len().max(candidate_chars.len()) / 4).clamp(1, 3);
            bounded_edit_distance(&query_chars, &candidate_chars, limit)
                .map(|distance| (1, distance, length_difference))
        } else {
            None
        };
        if let Some(rank) = rank {
            ranked
                .entry(name)
                .and_modify(|previous| *previous = (*previous).min(rank))
                .or_insert(rank);
        }
    }

    let mut ranked: Vec<_> = ranked
        .into_iter()
        .map(|(name, rank)| (rank, name.to_ascii_lowercase(), name))
        .collect();
    ranked.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.2.cmp(right.2))
    });
    ranked
        .into_iter()
        .take(3)
        .map(|(_, _, name)| name.to_string())
        .collect()
}

fn bounded_edit_distance(left: &[char], right: &[char], limit: usize) -> Option<usize> {
    if left.len().abs_diff(right.len()) > limit {
        return None;
    }

    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (row, left_char) in left.iter().enumerate() {
        current[0] = row + 1;
        let mut row_min = current[0];
        for (column, right_char) in right.iter().enumerate() {
            current[column + 1] = (previous[column + 1] + 1)
                .min(current[column] + 1)
                .min(previous[column] + if left_char == right_char { 0 } else { 1 });
            row_min = row_min.min(current[column + 1]);
        }
        if row_min > limit {
            return None;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    (previous[right.len()] <= limit).then_some(previous[right.len()])
}

fn normalize_path_filter(input: &str) -> String {
    let mut normalized = input.trim().replace('\\', "/");
    while let Some(rest) = normalized.strip_prefix("./") {
        normalized = rest.to_string();
    }
    normalized
}

fn path_matches_filter(path: &str, filter: &str) -> bool {
    if filter.is_empty() {
        return false;
    }
    path == filter || path.ends_with(&format!("/{filter}")) || filter.ends_with(&format!("/{path}"))
}

/// True when a declaration is part of the externally visible API surface.
pub fn is_public_symbol(meta: &SymbolMeta) -> bool {
    is_public_declaration(&meta.language, &meta.name, &meta.signature)
}

fn is_public_declaration(language: &str, name: &str, signature: &str) -> bool {
    let signature = signature.trim_start();
    match language {
        "rust" => contains_identifier(signature, "pub"),
        "python" => !name.starts_with('_'),
        "java" => contains_identifier(signature, "public"),
        "typescript" | "tsx" | "javascript" => contains_identifier(signature, "export"),
        "go" => name.chars().next().is_some_and(char::is_uppercase),
        "c" => !contains_identifier(signature, "static"),
        "php" => {
            !contains_identifier(signature, "private")
                && !contains_identifier(signature, "protected")
        }
        _ => false,
    }
}

/// True for type-like declarations that form schema or API contracts.
pub fn is_type_declaration(kind: &str) -> bool {
    matches!(
        kind,
        "class" | "struct" | "enum" | "trait" | "interface" | "type"
    )
}

/// True when `text` contains `needle` as a whole identifier token.
pub fn contains_identifier(text: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut start = None;
    for (index, ch) in text.char_indices() {
        if ch.is_alphanumeric() || ch == '_' {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(token_start) = start.take() {
            if &text[token_start..index] == needle {
                return true;
            }
        }
    }
    start.is_some_and(|token_start| &text[token_start..] == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_matching_respects_token_boundaries() {
        assert!(contains_identifier("pub fn helper()", "helper"));
        assert!(contains_identifier(
            "import { authMiddleware } from './a'",
            "authMiddleware"
        ));
        assert!(!contains_identifier("helper_value", "helper"));
        assert!(!contains_identifier("my_helper", "helper"));
        assert!(contains_identifier("use crate::helper;", "helper"));
        assert!(!contains_identifier("", "helper"));
    }

    #[test]
    fn suggestions_rank_prefixes_and_close_typos_and_are_capped() {
        let suggestions = suggest_names(
            [
                "calculate_total",
                "calculate",
                "calibrate",
                "call",
                "calculate",
            ],
            "calclate",
        );
        assert_eq!(suggestions, vec!["calculate".to_string()]);

        let prefixes = suggest_names(
            ["auth_handler", "auth_service", "authenticate", "authorizer"],
            "auth",
        );
        assert_eq!(prefixes.len(), 3);
        assert!(prefixes.iter().all(|name| name.starts_with("auth")));
        assert!(!suggestions.contains(&"call".to_string()));

        assert_eq!(
            suggest_names(["Authenticate"], "authenticate"),
            vec!["Authenticate".to_string()]
        );
    }

    #[test]
    fn visibility_depends_on_language() {
        let base = SymbolMeta {
            id: 0,
            file_id: 0,
            name: "helper".to_string(),
            kind: "function".to_string(),
            signature: "pub fn helper()".to_string(),
            path: "src/lib.rs".to_string(),
            language: "rust".to_string(),
            start_line: 1,
            end_line: 1,
        };
        assert!(is_public_symbol(&base));

        let mut private = base.clone();
        private.signature = "fn helper()".to_string();
        assert!(!is_public_symbol(&private));

        let mut python_public = base.clone();
        python_public.language = "python".to_string();
        python_public.signature = "def helper()".to_string();
        assert!(is_public_symbol(&python_public));

        let mut python_private = python_public.clone();
        python_private.name = "_helper".to_string();
        assert!(!is_public_symbol(&python_private));

        let mut java_public = base.clone();
        java_public.language = "java".to_string();
        java_public.signature = "public void helper()".to_string();
        assert!(is_public_symbol(&java_public));

        let mut ts_public = base.clone();
        ts_public.language = "typescript".to_string();
        ts_public.signature = "export function helper()".to_string();
        assert!(is_public_symbol(&ts_public));

        let mut ts_private = ts_public.clone();
        ts_private.signature = "function helper()".to_string();
        assert!(!is_public_symbol(&ts_private));
    }
}
