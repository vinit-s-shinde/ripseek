//! Source-aware duplicate collapsing and low-signal ranking for `--dedup`.

use crate::ast::syntax::{LanguageId, Symbol};
use crate::search::searcher::{HitGroup, HitPath, SearchHit, SimilarLocation};
use crate::search::shape::is_generated_path;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use tree_sitter::{Node, Tree};

/// Minimum identifier similarity for considering pack clone candidates.
pub const JACCARD_THRESHOLD: f64 = 0.6;
const MAX_FORMAT_FILE_BYTES: u64 = 2 * 1024 * 1024;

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
    path: HitPath,
    line_num: usize,
    text: String,
    match_offset: Option<usize>,
    symbol: Option<Box<Symbol>>,
    group: HitGroup,
    low_signal: bool,
}

struct CollapsedGroup {
    canonical: Candidate,
    similar: Vec<SimilarLocation>,
}

type LineTokens = Vec<(u16, String)>;

#[derive(Default)]
struct FormatGroup {
    // The first encounter of a formatting key does not need any parsed source.
    pending: Option<usize>,
    verified: HashMap<LineTokens, usize>,
}

struct ParsedSource {
    source: String,
    line_starts: Vec<usize>,
    tree: Tree,
}

#[derive(Default)]
struct FormatSourceCache(Option<(HitPath, Option<ParsedSource>)>);

impl FormatSourceCache {
    fn line_tokens(&mut self, candidate: &Candidate, language: LanguageId) -> Option<LineTokens> {
        if self
            .0
            .as_ref()
            .is_none_or(|(path, _)| path != &candidate.path)
        {
            self.0 = Some((
                candidate.path.clone(),
                ParsedSource::load(candidate.path.as_path(), language),
            ));
        }
        let parsed = self.0.as_ref()?.1.as_ref()?;
        let start = *parsed.line_starts.get(candidate.line_num.checked_sub(1)?)?;
        let end = *parsed
            .line_starts
            .get(candidate.line_num)
            .unwrap_or(&parsed.source.len());
        let line = parsed
            .source
            .get(start..end)?
            .trim_end_matches(['\r', '\n']);
        if line != candidate.text {
            return None;
        }
        let code = line.trim_matches([' ', '\t']);
        let start = start + line.len() - line.trim_start_matches([' ', '\t']).len();
        let end = start + code.len();
        let node = parsed
            .tree
            .root_node()
            .descendant_for_byte_range(start, end)?;
        let mut ancestor = node.parent();
        while let Some(node) = ancestor {
            if is_format_sensitive(node) {
                return None;
            }
            ancestor = node.parent();
        }
        let mut tokens = Vec::new();
        (collect_line_tokens(node, &parsed.source, start, end, &mut tokens, 0)
            && !tokens.is_empty())
        .then_some(tokens)
    }
}

impl ParsedSource {
    fn load(path: &Path, language: LanguageId) -> Option<Self> {
        let file = File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > MAX_FORMAT_FILE_BYTES {
            return None;
        }
        let mut source = String::new();
        file.take(MAX_FORMAT_FILE_BYTES + 1)
            .read_to_string(&mut source)
            .ok()?;
        if source.len() as u64 > MAX_FORMAT_FILE_BYTES {
            return None;
        }
        let tree = language.parse(&source)?;
        let line_starts = std::iter::once(0)
            .chain(memchr::memchr_iter(b'\n', source.as_bytes()).map(|offset| offset + 1))
            .collect();
        Some(Self {
            source,
            line_starts,
            tree,
        })
    }
}

fn is_format_sensitive(node: Node<'_>) -> bool {
    let kind = node.kind();
    kind.contains("string")
        || kind.contains("comment")
        || kind.contains("macro")
        || kind.starts_with("token_tree")
}

fn collect_line_tokens(
    node: Node<'_>,
    source: &str,
    start: usize,
    end: usize,
    tokens: &mut LineTokens,
    depth: usize,
) -> bool {
    let range = node.byte_range();
    if range.end <= start || end <= range.start {
        return true;
    }
    if node.is_error() || node.is_missing() || is_format_sensitive(node) || depth == 64 {
        return false;
    }
    if node.child_count() == 0 {
        // A token crossing a line boundary can contain significant whitespace.
        if range.start < start || range.end > end {
            return false;
        }
        tokens.push((node.kind_id(), source[range].to_owned()));
        return true;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !collect_line_tokens(child, source, start, end, tokens, depth + 1) {
            return false;
        }
    }
    true
}

fn formatting_key(candidate: &Candidate) -> Option<(LanguageId, String)> {
    // Horizontal whitespace is trivia in these languages outside tokens.
    // Leave quoted text, comments, directives and other languages exact-only.
    let text = &candidate.text;
    if text.contains(['\'', '"', '`', '\\', '#'])
        || text.contains("//")
        || text.contains("/*")
        || text.contains("*/")
    {
        return None;
    }
    let language = match candidate
        .path
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => LanguageId::Rust,
        "java" => LanguageId::Java,
        "go" => LanguageId::Go,
        _ => return None,
    };
    let key: String = text
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '\t'))
        .collect();
    (!key.is_empty()).then_some((language, key))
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
                candidates.push(Candidate {
                    path,
                    line_num,
                    text,
                    match_offset,
                    symbol: None,
                    group: HitGroup::Source,
                    low_signal,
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
                candidates.push(Candidate {
                    path,
                    line_num,
                    text,
                    match_offset,
                    symbol,
                    group,
                    low_signal,
                });
            }
            other => passthrough.push(other),
        }
    }

    // Stable sort keeps input order (path/line under --sort) within each tier.
    candidates.sort_by_key(|candidate| candidate.low_signal);

    let mut groups: Vec<CollapsedGroup> = Vec::new();
    let mut exact = HashMap::new();
    let mut formatting = HashMap::<_, FormatGroup>::new();
    let mut parsed = FormatSourceCache::default();

    for candidate in candidates {
        let next = groups.len();
        let mut existing = exact.get(&candidate.text).copied();
        if existing.is_none() {
            if let Some((language, key)) = formatting_key(&candidate) {
                use std::collections::hash_map::Entry;
                match formatting.entry((language.name(), key)) {
                    Entry::Vacant(entry) => {
                        entry.insert(FormatGroup {
                            pending: Some(next),
                            verified: HashMap::new(),
                        });
                    }
                    Entry::Occupied(mut entry) => {
                        let group = entry.get_mut();
                        if let Some(index) = group.pending.take() {
                            if let Some(tokens) =
                                parsed.line_tokens(&groups[index].canonical, language)
                            {
                                group.verified.insert(tokens, index);
                            }
                        }
                        if let Some(tokens) = parsed.line_tokens(&candidate, language) {
                            let index = *group.verified.entry(tokens).or_insert(next);
                            existing = (index != next).then_some(index);
                        }
                    }
                }
            }
            exact.insert(candidate.text.clone(), existing.unwrap_or(next));
        }

        if let Some(group_index) = existing {
            groups[group_index].similar.push(SimilarLocation {
                path: candidate.path,
                line: candidate.line_num,
            });
        } else {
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
            path: HitPath::from(path),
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
    fn collapses_exact_snippets_into_one_canonical() {
        let hits = vec![
            line("src/a.rs", 10, "let user = make_user(1);"),
            line("tests/b.rs", 4, "let user = make_user(1);"),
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
                assert_eq!(similar[0].path.as_path(), Path::new("tests/b.rs"));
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
