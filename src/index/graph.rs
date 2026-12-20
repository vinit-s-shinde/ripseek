//! Shared helpers for reading symbol metadata and resolving symbols from the
//! validated archived call-graph index.

use crate::index::schema::ArchivedIndex;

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

/// Resolve archived symbol metadata by zero-based symbol ID.
pub fn symbol_meta(index: &ArchivedIndex, id: u32) -> Option<SymbolMeta> {
    let symbol = index.symbols.as_slice().get(id as usize)?;
    let file_id = symbol.file_id.to_native();
    let file = index.files.as_slice().get(file_id as usize)?;
    Some(SymbolMeta {
        id: symbol.id.to_native(),
        file_id,
        name: symbol.name.as_str().to_string(),
        kind: symbol.kind.as_str().to_string(),
        signature: symbol.signature.as_str().to_string(),
        path: file.path.as_str().to_string(),
        language: file.language.as_str().to_string(),
        start_line: symbol.start_line.to_native(),
        end_line: symbol.end_line.to_native(),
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
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("symbol name must not be empty".to_string());
    }
    let filter = file.map(normalize_path_filter);
    let mut matches = Vec::new();
    let files = index.files.as_slice();
    for (idx, symbol) in index.symbols.as_slice().iter().enumerate() {
        if symbol.name.as_str() != trimmed {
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
        matches.push((
            u32::try_from(idx).unwrap_or(u32::MAX),
            path.to_string(),
            symbol.start_line.to_native(),
        ));
    }
    match matches.len() {
        0 => Err(match file {
            Some(file) => {
                format!("symbol '{trimmed}' not found in index for file '{file}'")
            }
            None => format!("symbol '{trimmed}' not found in index"),
        }),
        1 => Ok(matches[0].0),
        _ => {
            matches.sort_by(|left, right| {
                (left.1.as_str(), left.2, left.0).cmp(&(right.1.as_str(), right.2, right.0))
            });
            let locations = matches
                .iter()
                .map(|(_, path, line)| format!("{path}:{line}"))
                .collect::<Vec<_>>()
                .join(", ");
            if filter.is_some() {
                Err(format!(
                    "symbol '{trimmed}' is still ambiguous ({locations})"
                ))
            } else {
                Err(format!(
                    "symbol '{trimmed}' is ambiguous; use --file <PATH> (matches: {locations})"
                ))
            }
        }
    }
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
    let signature = meta.signature.trim_start();
    match meta.language.as_str() {
        "rust" => contains_identifier(signature, "pub"),
        "python" => !meta.name.starts_with('_'),
        "java" => contains_identifier(signature, "public"),
        "typescript" | "tsx" | "javascript" => contains_identifier(signature, "export"),
        _ => false,
    }
}

/// True for type-like declarations that form schema or API contracts.
pub fn is_type_declaration(kind: &str) -> bool {
    matches!(kind, "class" | "struct" | "enum" | "trait" | "interface")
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
