use memchr::memmem;
use regex::bytes::{Regex, RegexBuilder};

/// The matching engine selected by the CLI flags.
///
/// Regexes are compiled in byte mode. Content searches validate UTF-8 before
/// rendering, but count/list searches can scan arbitrary bytes without paying
/// for UTF-8 validation on every line.
#[derive(Debug, Clone)]
pub enum Matcher {
    Regex(Box<Regex>),
    Literal(Box<LiteralMatcher>),
}

impl Matcher {
    pub fn is_match(&self, haystack: &str) -> bool {
        self.is_match_bytes(haystack.as_bytes())
    }

    pub fn is_match_bytes(&self, haystack: &[u8]) -> bool {
        match self {
            Matcher::Regex(regex) => regex.is_match(haystack),
            Matcher::Literal(literal) => literal.is_match_bytes(haystack),
        }
    }

    /// Return the byte range of the first match. Content output uses the start
    /// offset to center long lines on the text an agent actually needs.
    pub fn find_bytes(&self, haystack: &[u8]) -> Option<(usize, usize)> {
        match self {
            Matcher::Regex(regex) => regex
                .find(haystack)
                .map(|found| (found.start(), found.end())),
            Matcher::Literal(literal) => literal.find_bytes(haystack),
        }
    }
}

/// A fixed-string matcher. Case-sensitive searches use memchr's SIMD-backed
/// substring finder; ASCII case-insensitive searches compare candidate windows.
#[derive(Debug, Clone)]
pub struct LiteralMatcher {
    needle: Vec<u8>,
    finder: memmem::Finder<'static>,
    ignore_case: bool,
    ascii: bool,
    unicode_fallback: Option<Regex>,
}

impl LiteralMatcher {
    fn new(needle: &str, ignore_case: bool) -> Self {
        // Non-ASCII case folding is delegated to a byte regex. This keeps the
        // hot path allocation-free instead of lowercasing every line.
        let unicode_fallback = if ignore_case && !needle.is_ascii() {
            Some(
                RegexBuilder::new(&regex::escape(needle))
                    .case_insensitive(true)
                    .unicode(true)
                    .build()
                    .expect("escaped literal is always a valid regex"),
            )
        } else {
            None
        };

        LiteralMatcher {
            needle: needle.as_bytes().to_vec(),
            finder: memmem::Finder::new(needle).into_owned(),
            ignore_case,
            ascii: needle.is_ascii(),
            unicode_fallback,
        }
    }

    fn is_match_bytes(&self, haystack: &[u8]) -> bool {
        self.find_bytes(haystack).is_some()
    }

    fn find_bytes(&self, haystack: &[u8]) -> Option<(usize, usize)> {
        if self.needle.is_empty() {
            return Some((0, 0));
        }
        if !self.ignore_case {
            return self
                .finder
                .find(haystack)
                .map(|start| (start, start + self.needle.len()));
        }
        if self.ascii {
            return find_ascii_ignore_case(haystack, &self.needle)
                .map(|start| (start, start + self.needle.len()));
        }
        self.unicode_fallback
            .as_ref()?
            .find(haystack)
            .map(|found| (found.start(), found.end()))
    }
}

/// Find the start of an ASCII case-insensitive substring match.
fn find_ascii_ignore_case(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > haystack.len() {
        return None;
    }

    let first = needle[0];
    let lower = first.to_ascii_lowercase();
    let upper = first.to_ascii_uppercase();
    let mut offset = 0;

    while offset + needle.len() <= haystack.len() {
        let found = if lower == upper {
            memchr::memchr(lower, &haystack[offset..])
        } else {
            memchr::memchr2(lower, upper, &haystack[offset..])
        };
        let pos = found?;
        let start = offset + pos;
        let end = start + needle.len();
        if end > haystack.len() {
            return None;
        }
        if haystack[start..end].eq_ignore_ascii_case(needle) {
            return Some(start);
        }
        offset = start + 1;
    }
    None
}

/// Definitions matched by `--outline`. The pattern is anchored to the start of
/// a line so mentions inside comments, strings, or expressions are ignored.
pub const OUTLINE_PATTERN: &str = r"^\s*(?:(?:pub(?:\s*\([^)]*\))?|public|private|protected|internal|async|unsafe|const|static|final|abstract|sealed|default|declare|export|open|override|virtual|partial|inline|suspend|data|readonly)\s+)*(?:fn|function|class|struct|interface|def|enum|trait|export|object)\s";

pub fn build_matcher(
    pattern: &str,
    fixed_strings: bool,
    ignore_case: bool,
) -> Result<Matcher, regex::Error> {
    if fixed_strings {
        Ok(Matcher::Literal(Box::new(LiteralMatcher::new(
            pattern,
            ignore_case,
        ))))
    } else {
        RegexBuilder::new(pattern)
            .case_insensitive(ignore_case)
            .build()
            .map(|regex| Matcher::Regex(Box::new(regex)))
    }
}

/// Smart-case: search case-insensitively when the pattern has no uppercase
/// literals, case-sensitively otherwise. `--ignore-case` and
/// `--case-sensitive` explicitly override the heuristic.
pub fn wants_case_insensitive(
    pattern: &str,
    fixed_strings: bool,
    ignore_case: bool,
    case_sensitive: bool,
) -> bool {
    if ignore_case {
        true
    } else if case_sensitive {
        false
    } else {
        !has_uppercase_literal(pattern, fixed_strings)
    }
}

fn has_uppercase_literal(pattern: &str, fixed_strings: bool) -> bool {
    if fixed_strings {
        return pattern.chars().any(char::is_uppercase);
    }

    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            // Skip escaped characters so constructs like `\S` don't trigger
            // case-sensitive searching.
            let _ = chars.next();
            continue;
        }
        if ch.is_uppercase() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_case_detects_uppercase_literals() {
        assert!(!has_uppercase_literal("needle", false));
        assert!(has_uppercase_literal("Needle", false));
        assert!(!has_uppercase_literal(r"\Sneedle", false));
        assert!(has_uppercase_literal(r"\\Sneedle", false));
        assert!(has_uppercase_literal(r"\Sneedle", true));
    }

    #[test]
    fn case_mode_overrides() {
        assert!(!wants_case_insensitive("Needle", false, false, false));
        assert!(wants_case_insensitive("Needle", false, true, false));
        assert!(!wants_case_insensitive("needle", false, false, true));
        assert!(wants_case_insensitive("needle", false, false, false));
        assert!(!wants_case_insensitive("NEEDLE", true, false, false));
    }

    #[test]
    fn literal_matcher_ignores_regex_metacharacters() {
        let matcher = LiteralMatcher::new("a.b(c)", false);
        assert!(matcher.is_match_bytes(b"prefix a.b(c) suffix"));
        assert!(!matcher.is_match_bytes(b"prefix axb(c) suffix"));
    }

    #[test]
    fn literal_matcher_is_case_insensitive_for_ascii() {
        let matcher = LiteralMatcher::new("Needle", true);
        assert!(matcher.is_match_bytes(b"find the nEeDlE here"));
        assert!(matcher.is_match_bytes(b"NEEDLE"));
        assert!(!matcher.is_match_bytes(b"nothing to find here"));
    }

    #[test]
    fn literal_matcher_is_case_insensitive_for_unicode() {
        let matcher = LiteralMatcher::new("Café", true);
        assert!(matcher.is_match_bytes("un CAFÉ noir".as_bytes()));
    }

    #[test]
    fn literal_matcher_handles_empty_needle_and_short_haystack() {
        assert!(LiteralMatcher::new("", false).is_match_bytes(b"anything"));
        let matcher = LiteralMatcher::new("longer", true);
        assert!(!matcher.is_match_bytes(b"long"));
    }

    #[test]
    fn fixed_ascii_ignore_case_finds_overlapping_candidates() {
        assert_eq!(find_ascii_ignore_case(b"xxAxxabc", b"abc"), Some(5));
        assert_eq!(find_ascii_ignore_case(b"AAAaaa", b"aaaa"), Some(0));
        assert_eq!(find_ascii_ignore_case(b"ab", b"abc"), None);
        assert_eq!(find_ascii_ignore_case(b"anything", b""), Some(0));
    }

    #[test]
    fn find_bytes_reports_match_offsets() {
        let literal = build_matcher("needle", true, false).unwrap();
        assert_eq!(literal.find_bytes(b"hay needle stack"), Some((4, 10)));

        let insensitive = build_matcher("NEEDLE", true, true).unwrap();
        assert_eq!(insensitive.find_bytes(b"find needle here"), Some((5, 11)));

        let regex = build_matcher("n[a-z]+", false, false).unwrap();
        assert_eq!(regex.find_bytes(b"xx needle"), Some((3, 9)));
        assert_eq!(regex.find_bytes(b"xyz"), None);
    }

    #[test]
    fn outline_pattern_finds_definitions_at_line_start() {
        let outline = build_matcher(OUTLINE_PATTERN, false, false).unwrap();
        for line in [
            "fn main() {",
            "    pub(crate) async fn helper() {}",
            "class Widget:",
            "struct Config {",
            "interface User {",
            "def run(self):",
            "export const API_URL = \"\";",
            "export default class Client {}",
            "function stated() {}",
            "    public static final class Registry {}",
            "private struct Hidden;",
            "internal interface Contract {",
            "data class Point(val x: Int)",
        ] {
            assert!(outline.is_match(line), "expected outline match: {line}");
        }
        for line in [
            "let value = fn_call();",
            "// fn not_a_definition",
            "this line mentions class Foo",
            "public notice about classes",
            "const fn_ptr = 0;",
        ] {
            assert!(!outline.is_match(line), "unexpected outline match: {line}");
        }
    }

    #[test]
    fn regex_matcher_respects_case_mode() {
        let sensitive = build_matcher("Needle", false, false).unwrap();
        assert!(!sensitive.is_match("needle"));

        let insensitive = build_matcher("Needle", false, true).unwrap();
        assert!(insensitive.is_match("needle"));
    }

    #[test]
    fn byte_matchers_handle_invalid_utf8() {
        let literal = build_matcher("needle", true, false).unwrap();
        assert!(literal.is_match_bytes(b"needle \xFF\xFE"));
        let regex = build_matcher("n[eE]edle", false, false).unwrap();
        assert!(regex.is_match_bytes(b"\xFF needle \xFE"));
    }
}
