//! Per-file AST extraction for the binary index: symbols, imports, and raw
//! call/reference identifiers from each declaration body.

use super::references::{Context, Scopes};
use crate::ast::syntax::{extract_declarations_from_tree, LanguageId};
use crate::index::schema::SUPPORTED_SYMBOL_KINDS;
use std::collections::{HashMap, HashSet};
use tree_sitter::{Node, Parser};

const IDENTIFIER_KINDS: &[&str] = &[
    "identifier",
    "type_identifier",
    "field_identifier",
    "property_identifier",
    "shorthand_property_identifier",
    "shorthand_property_identifier_pattern",
    "private_property_identifier",
    "namespace_identifier",
    "jsx_identifier",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedImport {
    pub line: u32,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedSymbol {
    pub kind: String,
    pub name: String,
    pub signature: String,
    pub start_line: u32,
    pub end_line: u32,
    pub raw_calls: Vec<String>,
    pub context: Context,
}

/// Extraction result cached/reused by incremental builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedFile {
    pub language: String,
    pub line_count: u32,
    pub symbols: Vec<ExtractedSymbol>,
    pub imports: Vec<ExtractedImport>,
}

/// Count logical lines using the same definition as map/extract output.
pub(crate) fn count_lines(source: &str) -> u32 {
    u32::try_from(source.lines().count()).unwrap_or(u32::MAX)
}

/// Convert tree-sitter's exclusive end position to an inclusive source line.
/// A node ending immediately after a line break belongs to the preceding line;
/// `str::lines` intentionally does not count the trailing empty segment.
fn inclusive_end_line(source: &str, end_byte: usize, end_line: usize) -> usize {
    match source.get(..end_byte) {
        Some(text) if text.ends_with('\n') => count_lines(text) as usize,
        _ => end_line,
    }
}

/// Parse one source file and extract declarations, imports, and body calls.
pub fn extract_file(source: &str, language: LanguageId, parser: &mut Parser) -> ExtractedFile {
    extract_at("", source, language, parser)
}

pub(super) fn extract_at(
    path: &str,
    source: &str,
    language: LanguageId,
    parser: &mut Parser,
) -> ExtractedFile {
    let mut scopes = Scopes::new(path, matches!(language, LanguageId::Rust));
    let line_count = count_lines(source);
    let mut extracted = ExtractedFile {
        language: language.name().to_string(),
        line_count,
        symbols: Vec::new(),
        imports: Vec::new(),
    };

    let Some(tree) = language.parse_with_parser(parser, source) else {
        return extracted;
    };
    let declarations = match language {
        LanguageId::Pack(pack) => crate::syntax::pack_declarations(&tree, source, pack.spec),
        _ => extract_declarations_from_tree(&tree, source),
    };

    let mut declaration_ranges = HashSet::new();
    let mut body_ranges: HashMap<(usize, usize), usize> = HashMap::new();
    let mut import_ranges = HashSet::new();

    for declaration in declarations {
        let crate::ast::syntax::ExtractedDeclaration { symbol, body_range } = declaration;
        let declaration_range = (symbol.start_byte, symbol.end_byte);
        let node = tree
            .root_node()
            .named_descendant_for_byte_range(symbol.start_byte, symbol.end_byte)
            .unwrap_or(tree.root_node());
        if symbol.is_import() {
            import_ranges.insert(declaration_range);
            scopes.add_use(node, source);
            let signature = symbol.signature.text.trim();
            if !signature.is_empty() {
                extracted.imports.push(ExtractedImport {
                    line: u32::try_from(symbol.span.start).unwrap_or(u32::MAX),
                    signature: signature.to_string(),
                });
            }
            continue;
        }
        if !SUPPORTED_SYMBOL_KINDS.contains(&symbol.kind) {
            continue;
        }

        let symbol_index = extracted.symbols.len();
        let signature = symbol.signature.text;
        let name = symbol
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| fallback_name(symbol.kind, &signature));
        extracted.symbols.push(ExtractedSymbol {
            kind: symbol.kind.to_string(),
            context: scopes.context(node, source, &name),
            name,
            signature,
            start_line: u32::try_from(symbol.span.start).unwrap_or(u32::MAX),
            end_line: u32::try_from(inclusive_end_line(source, symbol.end_byte, symbol.span.end))
                .unwrap_or(u32::MAX),
            raw_calls: Vec::new(),
        });
        declaration_ranges.insert(declaration_range);
        if let Some((start, end)) = body_range {
            if end > start && end <= source.len() {
                body_ranges.entry((start, end)).or_insert(symbol_index);
            }
        }
    }

    if !extracted.symbols.is_empty() {
        BodyVisitor {
            source,
            declarations: declaration_ranges,
            bodies: body_ranges,
            imports: import_ranges,
            scopes,
            symbols: &mut extracted.symbols,
        }
        .visit(tree.root_node(), None, &mut Vec::new());
    }

    for symbol in &mut extracted.symbols {
        symbol.raw_calls.sort();
        symbol.raw_calls.dedup();
    }
    // Keep declaration traversal order so indexed stubs preserve the same
    // pre-order symbol sequence as tree-sitter map/sym output.
    extracted.imports.sort_by(|left, right| {
        (left.line, left.signature.as_str()).cmp(&(right.line, right.signature.as_str()))
    });
    extracted.imports.dedup();
    extracted
}

struct BodyVisitor<'a> {
    source: &'a str,
    declarations: HashSet<(usize, usize)>,
    bodies: HashMap<(usize, usize), usize>,
    imports: HashSet<(usize, usize)>,
    scopes: Scopes,
    symbols: &'a mut [ExtractedSymbol],
}

impl BodyVisitor<'_> {
    fn visit<'tree>(
        &mut self,
        node: Node<'tree>,
        owner: Option<usize>,
        ancestors: &mut Vec<Node<'tree>>,
    ) {
        let range = (node.start_byte(), node.end_byte());
        if self.imports.contains(&range) {
            return;
        }
        // Nested headers don't belong to the surrounding declaration.
        let owner = self
            .bodies
            .get(&range)
            .copied()
            .or_else(|| owner.filter(|_| !self.declarations.contains(&range)));
        self.scopes.observe_binding(node, self.source, ancestors);
        if let Some(id) = owner {
            if is_identifier_kind(node.kind()) {
                let symbol = &mut self.symbols[id];
                if let Some(text) = self.source.get(node.byte_range()).filter(|s| !s.is_empty()) {
                    symbol.raw_calls.push(text.to_owned());
                    if let Some(site) =
                        self.scopes
                            .reference(node, self.source, &symbol.context, ancestors)
                    {
                        symbol.context.references.push(site);
                    }
                }
            }
        }
        ancestors.push(node);
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.visit(child, owner, ancestors);
        }
        ancestors.pop();
    }
}

fn is_identifier_kind(kind: &str) -> bool {
    IDENTIFIER_KINDS.contains(&kind) || matches!(kind, "command_name" | "name" | "constant")
}

fn fallback_name(kind: &str, signature: &str) -> String {
    if kind == "impl" {
        let rest = signature.strip_prefix("impl").map(str::trim).unwrap_or("");
        if rest.is_empty() {
            return "impl".to_string();
        }
        let end = rest.find(" where ").unwrap_or(rest.len());
        return rest[..end].to_string();
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract(source: &str, language: LanguageId) -> ExtractedFile {
        let mut parser = Parser::new();
        extract_file(source, language, &mut parser)
    }

    fn raw_calls<'a>(file: &'a ExtractedFile, name: &str) -> &'a [String] {
        file.symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap_or_else(|| panic!("missing symbol {name}: {:?}", file.symbols))
            .raw_calls
            .as_slice()
    }

    #[test]
    fn end_positions_after_trailing_newlines_stay_within_source_lines() {
        let source = "last() {\n  echo done\n}\n";
        let file = extract(source, LanguageId::Bash);

        assert_eq!(file.line_count, 3);
        assert!(!file.symbols.is_empty());
        assert!(file
            .symbols
            .iter()
            .all(|symbol| symbol.end_line <= file.line_count));
        assert_eq!(file.symbols[0].end_line, 3);
    }

    #[test]
    fn extracts_rust_symbols_imports_and_body_calls() {
        let source = r#"use crate::helper;

fn helper() {}

fn main() {
    helper();
    helper();
    missing_target();
}
"#;
        let file = extract(source, LanguageId::Rust);
        assert_eq!(file.language, "rust");
        assert_eq!(file.line_count, 9);
        assert_eq!(file.imports.len(), 1);
        assert_eq!(file.imports[0].line, 1);
        assert_eq!(file.imports[0].signature, "use crate::helper;");
        assert_eq!(raw_calls(&file, "main"), ["helper", "missing_target"]);
        assert!(raw_calls(&file, "helper").is_empty());
        assert_eq!(file.symbols.len(), 2);
    }

    #[test]
    fn extracts_java_method_calls_without_parent_class_duplication() {
        let source = r#"import java.util.List;

class Service {
    void run() {
        helper();
    }

    void helper() {}
}
"#;
        let file = extract(source, LanguageId::Java);
        assert_eq!(file.imports.len(), 1);
        assert!(file.imports[0].signature.contains("import java.util.List"));
        assert_eq!(raw_calls(&file, "run"), ["helper"]);
        assert!(raw_calls(&file, "Service").is_empty());
        assert_eq!(file.symbols.len(), 3);
    }

    #[test]
    fn extracts_python_calls() {
        let source = r#"import os

def helper():
    pass

def run():
    helper()
"#;
        let file = extract(source, LanguageId::Python);
        assert_eq!(file.imports.len(), 1);
        assert_eq!(file.imports[0].signature, "import os");
        assert_eq!(raw_calls(&file, "run"), ["helper"]);
        assert!(raw_calls(&file, "helper").is_empty());
    }

    #[test]
    fn extracts_typescript_calls_and_imports() {
        let source = r#"import { helper } from "./util";

function helper() {}

export function run() {
  return helper();
}
"#;
        let file = extract(source, LanguageId::TypeScript);
        assert_eq!(file.imports.len(), 1);
        assert!(file.imports[0].signature.contains("helper"));
        assert_eq!(raw_calls(&file, "run"), ["helper"]);
        assert!(raw_calls(&file, "helper").is_empty());
    }

    #[test]
    fn extracts_javascript_calls() {
        let source = r#"function helper() {}
function run() {
  helper();
}
"#;
        let file = extract(source, LanguageId::JavaScript);
        assert_eq!(raw_calls(&file, "run"), ["helper"]);
        assert!(raw_calls(&file, "helper").is_empty());
    }

    #[test]
    fn derives_impl_names_and_ignores_nested_imports() {
        let source = r#"struct Runner;

impl Runner {
    fn execute(&self) {
        use std::fmt;
        helper();
    }
}

fn helper() {}
"#;
        let file = extract(source, LanguageId::Rust);
        let imp = file
            .symbols
            .iter()
            .find(|symbol| symbol.kind == "impl")
            .expect("impl symbol");
        assert_eq!(imp.name, "Runner");
        assert_eq!(raw_calls(&file, "execute"), ["helper"]);
        assert!(file
            .imports
            .iter()
            .any(|import| import.signature == "use std::fmt;"));
    }
}
