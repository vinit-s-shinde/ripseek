//! Clone and boilerplate collapsing for `--dedup`: collapse near-duplicate
//! snippets with Jaccard token similarity and down-rank low-signal hits.

use crate::ast::syntax::Symbol;
use crate::search::searcher::{HitGroup, SearchHit, SimilarLocation};
use crate::search::shape::is_generated_path;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// Minimum Jaccard similarity for two snippets to collapse together.
pub const JACCARD_THRESHOLD: f64 = 0.6;

const STOPWORDS: &[&str] = &[
    "let",
    "const",
    "var",
    "return",
    "if",
    "else",
    "for",
    "while",
    "match",
    "case",
    "switch",
    "break",
    "continue",
    "fn",
    "function",
    "def",
    "class",
    "struct",
    "interface",
    "impl",
    "use",
    "import",
    "from",
    "package",
    "public",
    "private",
    "protected",
    "static",
    "final",
    "void",
    "new",
    "this",
    "self",
    "true",
    "false",
    "null",
    "none",
    "async",
    "await",
    "try",
    "catch",
    "throw",
    "in",
    "of",
    "as",
    "is",
    "and",
    "or",
    "not",
];

struct Candidate {
    path: PathBuf,
    line_num: usize,
    text: String,
    match_offset: Option<usize>,
    symbol: Option<Box<Symbol>>,
    group: HitGroup,
    low_signal: bool,
    tokens: BTreeSet<String>,
}

struct CollapsedGroup {
    canonical: Candidate,
    similar: Vec<SimilarLocation>,
}

/// Collapse near-duplicate hits and down-rank repetitive/generated snippets.
pub fn dedup_hits(hits: Vec<SearchHit>) -> Vec<SearchHit> {
    let mut candidates = Vec::new();
    let mut passthrough = Vec::new();

    for hit in hits {
        match hit {
            SearchHit::Line {
                path,
                line_num,
                text,
                match_offset,
                is_context: true,
            } => {
                // Context lines are dropped when deduplicating snippets.
                let _ = (path, line_num, text, match_offset);
            }
            SearchHit::Line {
                path,
                line_num,
                text,
                match_offset,
                is_context: false,
            } => {
                let low_signal = is_generated_path(&path) || is_low_entropy(&text);
                let tokens = tokenize(&text);
                candidates.push(Candidate {
                    path,
                    line_num,
                    text,
                    match_offset,
                    symbol: None,
                    group: HitGroup::Source,
                    low_signal,
                    tokens,
                });
            }
            SearchHit::ShapedLine {
                path,
                line_num,
                text,
                match_offset,
                symbol,
                similar: _,
                low_signal,
                group,
            } => {
                let low_signal = low_signal || is_generated_path(&path) || is_low_entropy(&text);
                let tokens = tokenize(&text);
                candidates.push(Candidate {
                    path,
                    line_num,
                    text,
                    match_offset,
                    symbol,
                    group,
                    low_signal,
                    tokens,
                });
            }
            other => passthrough.push(other),
        }
    }

    // Stable sort keeps input order (path/line under --sort) within each tier.
    candidates.sort_by_key(|candidate| candidate.low_signal);

    let mut groups: Vec<CollapsedGroup> = Vec::new();
    let mut index: HashMap<String, Vec<usize>> = HashMap::new();

    for candidate in candidates {
        let keys = index_keys(&candidate);
        let mut nearby = BTreeSet::new();
        for key in &keys {
            if let Some(group_indices) = index.get(key) {
                nearby.extend(group_indices.iter().copied());
            }
        }

        let mut best: Option<(usize, f64)> = None;
        for group_index in nearby {
            let similarity = similarity(&candidate, &groups[group_index].canonical);
            if similarity < JACCARD_THRESHOLD {
                continue;
            }
            if best.is_none_or(|(best_index, best_similarity)| {
                similarity > best_similarity
                    || (similarity == best_similarity && group_index < best_index)
            }) {
                best = Some((group_index, similarity));
            }
        }

        if let Some((group_index, _)) = best {
            groups[group_index].similar.push(SimilarLocation {
                path: candidate.path,
                line: candidate.line_num,
            });
        } else {
            let group_index = groups.len();
            for key in keys {
                index.entry(key).or_default().push(group_index);
            }
            groups.push(CollapsedGroup {
                canonical: candidate,
                similar: Vec::new(),
            });
        }
    }

    let mut out: Vec<SearchHit> = groups
        .into_iter()
        .map(|group| SearchHit::ShapedLine {
            path: group.canonical.path,
            line_num: group.canonical.line_num,
            text: group.canonical.text,
            match_offset: group.canonical.match_offset,
            symbol: group.canonical.symbol,
            similar: group.similar,
            low_signal: group.canonical.low_signal,
            group: group.canonical.group,
        })
        .collect();
    out.extend(passthrough);
    out
}

fn index_keys(candidate: &Candidate) -> Vec<String> {
    if candidate.tokens.is_empty() {
        vec![format!("\0{}", candidate.text.trim())]
    } else {
        candidate.tokens.iter().cloned().collect()
    }
}

fn similarity(candidate: &Candidate, canonical: &Candidate) -> f64 {
    if candidate.tokens.is_empty() || canonical.tokens.is_empty() {
        if candidate.tokens.is_empty()
            && canonical.tokens.is_empty()
            && candidate.text.trim() == canonical.text.trim()
        {
            return 1.0;
        }
        return 0.0;
    }
    let intersection = candidate.tokens.intersection(&canonical.tokens).count() as f64;
    let union = candidate.tokens.union(&canonical.tokens).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        intersection / union
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharKind {
    Lower,
    Upper,
    Digit,
    Other,
}

/// Lowercase identifier tokens, splitting camelCase/snake_case and dropping
/// common keywords, single-character names, and numeric literals.
pub fn tokenize(text: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    let mut current = String::new();
    let mut previous: Option<CharKind> = None;

    for ch in text.chars() {
        if !ch.is_alphanumeric() {
            flush_token(&mut current, &mut tokens);
            previous = None;
            continue;
        }
        let kind = if ch.is_uppercase() {
            CharKind::Upper
        } else if ch.is_lowercase() {
            CharKind::Lower
        } else if ch.is_numeric() {
            CharKind::Digit
        } else {
            CharKind::Other
        };
        let boundary = matches!(
            (previous, kind),
            (Some(CharKind::Lower | CharKind::Upper), CharKind::Digit)
                | (Some(CharKind::Lower | CharKind::Digit), CharKind::Upper)
                | (Some(CharKind::Digit), CharKind::Lower)
        );
        if boundary {
            flush_token(&mut current, &mut tokens);
        }
        current.extend(ch.to_lowercase());
        previous = Some(kind);
    }
    flush_token(&mut current, &mut tokens);
    tokens
}

fn flush_token(current: &mut String, tokens: &mut BTreeSet<String>) {
    if current.is_empty() {
        return;
    }
    let token = std::mem::take(current);
    let char_count = token.chars().count();
    if char_count <= 1
        || token.chars().all(|ch| ch.is_ascii_digit())
        || STOPWORDS.contains(&token.as_str())
    {
        return;
    }
    tokens.insert(token);
}

/// Lightweight low-entropy/compression heuristic for boilerplate lines.
pub fn is_low_entropy(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 8 {
        return false;
    }

    let mut counts = [0usize; 256];
    for byte in trimmed.bytes() {
        counts[byte as usize] += 1;
    }
    let len = trimmed.len() as f64;
    let mut entropy = 0.0;
    for count in counts {
        if count > 0 {
            let probability = count as f64 / len;
            entropy -= probability * probability.log2();
        }
    }
    if entropy < 2.0 {
        return true;
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() >= 24 {
        let mut trigrams = std::collections::HashSet::new();
        for window in bytes.windows(3) {
            trigrams.insert([window[0], window[1], window[2]]);
        }
        let total = bytes.len() - 2;
        if (trigrams.len() as f64 / total as f64) < 0.25 {
            return true;
        }
    }

    let words: Vec<String> = trimmed
        .split_whitespace()
        .map(|word| word.to_ascii_lowercase())
        .collect();
    if words.len() >= 8 {
        let unique: BTreeSet<&String> = words.iter().collect();
        if (unique.len() as f64 / words.len() as f64) < 0.35 {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::searcher::SearchHit;
    use std::path::Path;

    fn line(path: &str, line_num: usize, text: &str) -> SearchHit {
        SearchHit::Line {
            path: PathBuf::from(path),
            line_num,
            text: text.to_string(),
            match_offset: Some(0),
            is_context: false,
        }
    }

    fn shaped_parts(hits: &[SearchHit]) -> Vec<(&Path, usize, usize, bool)> {
        hits.iter()
            .map(|hit| match hit {
                SearchHit::ShapedLine {
                    path,
                    line_num,
                    similar,
                    low_signal,
                    ..
                } => (path.as_path(), *line_num, similar.len(), *low_signal),
                other => panic!("expected shaped line, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn tokenizes_identifiers_and_drops_noise() {
        let tokens = tokenize("let makeUser = make_user(42); // note");
        assert!(tokens.contains("make"), "{tokens:?}");
        assert!(tokens.contains("user"), "{tokens:?}");
        assert!(tokens.contains("note"), "{tokens:?}");
        assert!(!tokens.contains("let"), "{tokens:?}");
        assert!(!tokens.contains("42"), "{tokens:?}");
        assert!(!tokens.contains("4"), "{tokens:?}");
    }

    #[test]
    fn detects_low_entropy_boilerplate() {
        assert!(is_low_entropy(
            "// ----------------------------------------------------------------"
        ));
        assert!(is_low_entropy(
            "needle needle needle needle needle needle needle needle"
        ));
        assert!(!is_low_entropy(
            "let total = compute_total(items, settings);"
        ));
        assert!(!is_low_entropy("needle"));
    }

    #[test]
    fn collapses_near_duplicate_snippets_into_one_canonical() {
        let hits = vec![
            line("src/a.rs", 10, "let user = make_user(1);"),
            line("tests/b.rs", 4, "let user = make_user(2);"),
            line("src/c.rs", 8, "let total = compute_total(items);"),
        ];
        let deduped = dedup_hits(hits);
        let parts = shaped_parts(&deduped);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert_eq!(parts[0].0, Path::new("src/a.rs"));
        assert_eq!(parts[0].1, 10);
        assert_eq!(parts[0].2, 1, "one similar location");
        assert_eq!(parts[1].0, Path::new("src/c.rs"));
        assert_eq!(parts[1].2, 0);

        match &deduped[0] {
            SearchHit::ShapedLine { similar, .. } => {
                assert_eq!(similar.len(), 1);
                assert_eq!(similar[0].path, PathBuf::from("tests/b.rs"));
                assert_eq!(similar[0].line, 4);
            }
            other => panic!("expected shaped line, got {other:?}"),
        }
    }

    #[test]
    fn down_ranks_low_entropy_and_generated_snippets() {
        let hits = vec![
            line(
                "src/a.rs",
                1,
                "// ----------------------------------------------------------------",
            ),
            line(
                "generated/client.rs",
                2,
                "let client = build_http_client();",
            ),
            line("generated/other.rs", 5, "let template = render_template();"),
            line("src/b.rs", 3, "let client = build_http_client();"),
        ];
        let deduped = dedup_hits(hits);
        let parts = shaped_parts(&deduped);
        assert_eq!(parts[0].0, Path::new("src/b.rs"), "{parts:?}");
        assert!(!parts[0].3, "{parts:?}");
        assert!(parts
            .iter()
            .any(|part| part.0 == Path::new("src/a.rs") && part.3));
        assert!(parts
            .iter()
            .any(|part| part.0 == Path::new("generated/other.rs") && part.3));
        // The generated duplicate collapses into the normal source hit.
        assert_eq!(parts[0].2, 1, "{parts:?}");
    }

    #[test]
    fn exact_empty_token_snippets_collapse() {
        let hits = vec![
            line("a.rs", 1, "return true;"),
            line("b.rs", 2, "return true;"),
        ];
        let deduped = dedup_hits(hits);
        let parts = shaped_parts(&deduped);
        assert_eq!(parts.len(), 1, "{parts:?}");
        assert_eq!(parts[0].2, 1);
    }
}
