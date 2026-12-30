//! Shared tree-sitter language registry and syntax helpers.

use std::path::Path;
use tree_sitter::{Language, Node, Parser, Tree};

/// Languages supported by the tree-sitter based `map`, `sym`, `edit`, and
/// result-shaping passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageId {
    Rust,
    Java,
    Python,
    TypeScript,
    Tsx,
    Go,
    C,
    Bash,
    Ruby,
    Php,
    JavaScript,
    Pack(&'static crate::lang::Loaded),
}

impl LanguageId {
    pub(crate) fn pack_digest(self) -> Option<&'static str> {
        match self {
            Self::Pack(pack) => Some(&pack.digest),
            _ => None,
        }
    }

    /// Resolve a supported language from a file path's extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "rs" => Some(Self::Rust),
            "java" => Some(Self::Java),
            "py" | "pyi" => Some(Self::Python),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            "go" => Some(Self::Go),
            "c" | "h" => Some(Self::C),
            "sh" | "bash" => Some(Self::Bash),
            "rb" | "rake" | "gemspec" => Some(Self::Ruby),
            "php" | "phtml" => Some(Self::Php),
            _ => crate::lang::resolve(path).ok().flatten().map(Self::Pack),
        }
    }

    /// Human-readable language name used in map output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pack(pack) => &pack.spec.id,
            Self::Rust => "rust",
            Self::Java => "java",
            Self::Python => "python",
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::Go => "go",
            Self::C => "c",
            Self::Bash => "bash",
            Self::Ruby => "ruby",
            Self::Php => "php",
            Self::JavaScript => "javascript",
        }
    }

    pub fn ts_language(self) -> Language {
        match self {
            Self::Pack(pack) => pack.language.clone(),
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::C => tree_sitter_c::LANGUAGE.into(),
            Self::Bash => tree_sitter_bash::LANGUAGE.into(),
            Self::Ruby => tree_sitter_ruby::LANGUAGE.into(),
            Self::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        }
    }

    /// Parse UTF-8 source reusing a caller-owned tree-sitter parser.
    pub fn parse_with_parser(self, parser: &mut Parser, source: &str) -> Option<Tree> {
        parser.set_language(&self.ts_language()).ok()?;
        parser.parse(source, None)
    }

    /// Parse UTF-8 source into a tree-sitter syntax tree.
    pub fn parse(self, source: &str) -> Option<Tree> {
        let mut parser = Parser::new();
        self.parse_with_parser(&mut parser, source)
    }

    /// Line numbers (1-based) containing `ERROR` nodes in the parsed source.
    pub fn error_lines(self, source: &str) -> Vec<usize> {
        let mut lines: Vec<usize> = self
            .error_diagnostics(source)
            .into_iter()
            .map(|diagnostic| diagnostic.start_line)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// Source spans (0-based half-open bytes plus 1-based inclusive lines)
    /// covered by tree-sitter `ERROR` nodes.
    pub fn error_diagnostics(self, source: &str) -> Vec<SyntaxDiagnostic> {
        let Some(tree) = self.parse(source) else {
            return Vec::new();
        };
        let mut diagnostics = Vec::new();
        collect_error_diagnostics(tree.root_node(), &mut diagnostics);
        diagnostics.sort_by_key(|diagnostic| {
            (
                diagnostic.start_byte,
                diagnostic.end_byte,
                diagnostic.start_line,
            )
        });
        diagnostics.dedup();
        diagnostics
    }
}

/// One tree-sitter syntax error with byte and line ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxDiagnostic {
    pub start_byte: usize,
    pub end_byte: usize,
    pub start_line: usize,
    pub end_line: usize,
}

fn collect_error_diagnostics(node: Node<'_>, diagnostics: &mut Vec<SyntaxDiagnostic>) {
    if node.is_error() {
        let start = node.start_position();
        let end = node.end_position();
        let mut end_line = end.row + 1;
        if end.column == 0 && end.row > start.row {
            end_line = end.row;
        }
        diagnostics.push(SyntaxDiagnostic {
            start_byte: node.start_byte(),
            end_byte: node.end_byte(),
            start_line: start.row + 1,
            end_line,
        });
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_error_diagnostics(child, diagnostics);
    }
}

/// Inclusive 1-indexed line range for a declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineSpan {
    pub start: usize,
    pub end: usize,
}

impl LineSpan {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn contains(self, line: usize) -> bool {
        self.start <= line && line <= self.end
    }

    pub fn len(self) -> usize {
        self.end.saturating_sub(self.start) + 1
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// Normalized declaration header plus the source bytes it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub text: String,
    /// 1-indexed line where the signature starts.
    pub line: usize,
    /// Byte range of the raw declaration header, before normalization.
    pub start_byte: usize,
    pub end_byte: usize,
}

/// One tree-sitter declaration with its signature, body span, and byte range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub kind: &'static str,
    pub name: Option<String>,
    pub signature: Signature,
    pub span: LineSpan,
    /// Byte range covering the whole declaration (including the body).
    pub start_byte: usize,
    pub end_byte: usize,
}

impl Symbol {
    /// 1-indexed line where the declaration starts.
    pub fn line(&self) -> usize {
        self.span.start
    }

    /// Raw source text for the whole declaration, when the source still
    /// matches the parse.
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        source.get(self.start_byte..self.end_byte).unwrap_or("")
    }

    pub fn is_import(&self) -> bool {
        self.kind == "import"
    }
}

/// A declaration symbol plus the byte range of its AST body, when present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedDeclaration {
    pub symbol: Symbol,
    /// Byte range of the declaration body in the parsed source.
    pub body_range: Option<(usize, usize)>,
}

/// Extract all structural declarations from source using the language grammar.
pub fn extract_symbols(source: &str, language: LanguageId) -> Vec<Symbol> {
    let mut parser = Parser::new();
    extract_symbols_with_parser(source, language, &mut parser)
}

/// Extract declarations reusing a caller-owned parser.
pub fn extract_symbols_with_parser(
    source: &str,
    language: LanguageId,
    parser: &mut Parser,
) -> Vec<Symbol> {
    extract_declarations_with_parser(source, language, parser)
        .into_iter()
        .map(|declaration| declaration.symbol)
        .collect()
}

/// Extract declarations with body byte ranges reusing a caller-owned parser.
pub fn extract_declarations_with_parser(
    source: &str,
    language: LanguageId,
    parser: &mut Parser,
) -> Vec<ExtractedDeclaration> {
    let Some(tree) = language.parse_with_parser(parser, source) else {
        return Vec::new();
    };
    match language {
        LanguageId::Pack(pack) => pack_declarations(&tree, source, pack.spec),
        _ => extract_declarations_from_tree(&tree, source),
    }
}

/// Pack rules are scoped to a single grammar. For example, a JSON pair
/// must never turn a JavaScript object literal into a declaration.
pub(crate) fn pack_declarations(
    tree: &Tree,
    source: &str,
    spec: &'static crate::lang::Spec,
) -> Vec<ExtractedDeclaration> {
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        let mut cursor = node.walk();
        let offset = stack.len();
        stack.extend(node.named_children(&mut cursor));
        stack[offset..].reverse();
        let kind = if node.kind() == spec.node {
            if node.kind() == "list_lit"
                && !node.named_child(0).is_some_and(|n| {
                    matches!(node_text(n, source), "defn" | "defn-" | "def" | "defmacro")
                })
            {
                continue;
            }
            spec.kind.as_str()
        } else {
            match node.kind() {
                "import_header" | "import_clause" | "using_directive" | "import_declaration"
                | "import_statement" | "preproc_include" | "import_or_export" => "import",
                "class_specifier" | "class_definition" | "class_declaration"
                | "object_declaration" => "class",
                "function_definition"
                | "function_declaration"
                | "function_signature"
                | "function_item" => "function",
                "method_declaration" | "method_definition" | "constructor_declaration" => "method",
                "interface_declaration" => "interface",
                "enum_declaration" => "enum",
                "struct_specifier" | "struct_declaration" => "struct",
                "trait_definition" => "trait",
                "table" if spec.id == "toml" => "table",
                _ => continue,
            }
        };
        let mut declaration = make_symbol(node, source, kind);
        if node.kind() == spec.node && !spec.name_path.is_empty() {
            let Some(name) = spec
                .name_path
                .iter()
                .try_fold(node, |n, &i| n.named_child(i))
            else {
                continue;
            };
            let name = node_text(name, source)
                .trim()
                .trim_matches('"')
                .trim_start_matches('.');
            declaration.symbol.name = Some(name.to_owned());
        }
        if kind != "import" && declaration.symbol.name.is_none() {
            let mut cursor = node.walk();
            declaration.symbol.name = node
                .named_children(&mut cursor)
                .find(|n| {
                    matches!(
                        n.kind(),
                        "identifier"
                            | "simple_identifier"
                            | "type_identifier"
                            | "bare_key"
                            | "name"
                    )
                })
                .map(|n| node_text(n, source).to_string());
            if declaration.symbol.name.is_none() {
                continue;
            }
        }
        let mut cursor = node.walk();
        let body = node.named_children(&mut cursor).find(|child| {
            matches!(
                child.kind(),
                "function_body"
                    | "class_body"
                    | "block"
                    | "fields_definition"
                    | "column_definitions"
            )
        });
        let end = match kind {
            "key" | "rule" | "element" => node.named_child(0).map(|n| n.end_byte()),
            _ => body.map(|n| n.start_byte()),
        };
        if let Some(end) = end {
            declaration.symbol.signature.text =
                normalize_signature(&source[node.start_byte()..end]);
            declaration.symbol.signature.end_byte = end;
            if let Some(body) = body {
                declaration.body_range = Some((body.start_byte(), body.end_byte()))
            }
        }
        if node.end_position().column == 0
            && declaration.symbol.span.end > declaration.symbol.span.start
        {
            declaration.symbol.span.end -= 1;
        }
        out.push(declaration);
    }
    out
}

/// Extract declarations with body byte ranges from an existing syntax tree.
pub fn extract_declarations_from_tree(tree: &Tree, source: &str) -> Vec<ExtractedDeclaration> {
    let mut declarations = Vec::new();
    visit_node(tree.root_node(), source, &mut declarations);
    declarations
}

fn visit_node(node: Node<'_>, source: &str, declarations: &mut Vec<ExtractedDeclaration>) {
    let kind = node.kind();

    if matches!(kind, "export_statement") {
        visit_export(node, source, declarations);
        return;
    }

    if let Some(symbol_kind) = symbol_kind(node, source).filter(|_| {
        !(kind == "import_declaration"
            && node
                .named_child(0)
                .is_some_and(|child| matches!(child.kind(), "import_spec" | "import_spec_list")))
    }) {
        declarations.push(make_symbol(node, source, symbol_kind));
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        visit_node(child, source, declarations);
    }
}

/// Handle JavaScript/TypeScript `export` wrappers so declarations keep their
/// export prefix and re-exports count as imports.
fn visit_export(node: Node<'_>, source: &str, declarations: &mut Vec<ExtractedDeclaration>) {
    if let Some(declaration) = node.child_by_field_name("declaration") {
        if let Some(kind) = symbol_kind_for_declaration(declaration, source) {
            let extracted = make_symbol_span(node, declaration, source, kind);
            declarations.push(extracted);
            // Recurse into the wrapped declaration's children (methods etc.)
            // without emitting the declaration itself a second time.
            let mut cursor = declaration.walk();
            for child in declaration.named_children(&mut cursor) {
                visit_node(child, source, declarations);
            }
            return;
        }
        // Unrecognized declaration (e.g. `export const ...`): traverse it.
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            visit_node(child, source, declarations);
        }
        return;
    }

    if node.child_by_field_name("source").is_some() {
        let signature = normalize_import_signature(node_text(node, source));
        if !signature.is_empty() {
            let line = node.start_position().row + 1;
            declarations.push(ExtractedDeclaration {
                symbol: Symbol {
                    kind: "import",
                    name: None,
                    signature: Signature {
                        text: signature,
                        line,
                        start_byte: node.start_byte(),
                        end_byte: node.end_byte(),
                    },
                    span: LineSpan::new(line, node.end_position().row + 1),
                    start_byte: node.start_byte(),
                    end_byte: node.end_byte(),
                },
                body_range: None,
            });
        }
    }
}

fn symbol_kind(node: Node<'_>, source: &str) -> Option<&'static str> {
    symbol_kind_for_declaration(node, source)
}

fn symbol_kind_for_declaration(node: Node<'_>, source: &str) -> Option<&'static str> {
    let kind = node.kind();
    match kind {
        "use_declaration" | "import_declaration" | "import_statement" | "import_from_statement" => {
            Some("import")
        }
        "import_spec"
        | "preproc_include"
        | "include_expression"
        | "include_once_expression"
        | "require_expression"
        | "require_once_expression"
        | "namespace_use_declaration" => Some("import"),
        "command" if has_import_name(node, "name", source, &["source", "."]) => Some("import"),
        "call"
            if node.child_by_field_name("receiver").is_none()
                && has_import_name(
                    node,
                    "method",
                    source,
                    &["require", "require_relative", "load"],
                ) =>
        {
            Some("import")
        }
        "type_spec" | "type_alias" => match node.child_by_field_name("type")?.kind() {
            "struct_type" => Some("struct"),
            "interface_type" => Some("interface"),
            _ => Some("type"),
        },
        "type_definition" => Some("type"),
        "struct_specifier" | "union_specifier" if node.child_by_field_name("body").is_some() => {
            Some("struct")
        }
        "enum_specifier" if node.child_by_field_name("body").is_some() => Some("enum"),
        "class" | "module" if *node.language() == tree_sitter_ruby::LANGUAGE.into() => {
            Some("class")
        }
        "trait_declaration" => Some("trait"),
        "class_declaration"
        | "abstract_class_declaration"
        | "record_declaration"
        | "class_definition" => Some("class"),
        "interface_declaration" => Some("interface"),
        "struct_item" => Some("struct"),
        "enum_item" | "enum_declaration" => Some("enum"),
        "trait_item" => Some("trait"),
        "impl_item" => Some("impl"),
        "function_item"
        | "function_signature_item"
        | "function_declaration"
        | "generator_function_declaration"
        | "function_signature"
        | "function_definition" => {
            if is_method_context(node, source) {
                Some("method")
            } else {
                Some("function")
            }
        }
        "method"
        | "singleton_method"
        | "method_elem"
        | "method_declaration"
        | "constructor_declaration"
        | "compact_constructor_declaration"
        | "method_definition"
        | "method_signature"
        | "abstract_method_signature" => Some("method"),
        _ => None,
    }
}

fn has_import_name(node: Node<'_>, field: &str, source: &str, names: &[&str]) -> bool {
    node.child_by_field_name(field)
        .is_some_and(|name| names.contains(&node_text(name, source)))
}

fn declaration_name(node: Node<'_>) -> Option<Node<'_>> {
    if let Some(name) = node.child_by_field_name("name") {
        return Some(name);
    }
    if matches!(node.kind(), "function_definition" | "type_definition") {
        let mut declarator = node.child_by_field_name("declarator")?;
        loop {
            if matches!(declarator.kind(), "identifier" | "type_identifier") {
                return Some(declarator);
            }
            declarator = declarator.child_by_field_name("declarator").or_else(|| {
                (declarator.kind() == "parenthesized_declarator")
                    .then(|| declarator.named_child(0))
                    .flatten()
            })?;
        }
    }
    None
}

fn is_method_context(node: Node<'_>, _source: &str) -> bool {
    let mut current = node.parent();
    while let Some(parent) = current {
        match parent.kind() {
            "impl_item" | "trait_item" | "class_definition" | "class_body" => return true,
            _ => current = parent.parent(),
        }
    }
    false
}

fn symbol_body(node: Node<'_>) -> Option<Node<'_>> {
    node.child_by_field_name("body").or_else(|| {
        if node.kind() != "type_spec" {
            return None;
        }
        let ty = node.child_by_field_name("type")?;
        match ty.kind() {
            "struct_type" => ty.named_child(0),
            "interface_type" => Some(ty),
            _ => None,
        }
    })
}

fn make_symbol(node: Node<'_>, source: &str, kind: &'static str) -> ExtractedDeclaration {
    make_symbol_span(node, node, source, kind)
}

/// Build a symbol whose line starts at `outer` but whose body/header is read
/// from `declaration` (used for `export` wrappers).
fn make_symbol_span(
    outer: Node<'_>,
    declaration: Node<'_>,
    source: &str,
    kind: &'static str,
) -> ExtractedDeclaration {
    let line = outer.start_position().row + 1;
    // Indexed imports retain their signature, without a separate alias/name.
    let name = if kind == "import" && matches!(declaration.kind(), "command" | "import_spec") {
        None
    } else {
        declaration_name(declaration).map(|name_node| node_text(name_node, source).to_string())
    };
    let body = symbol_body(declaration);
    let (signature, signature_end) = if kind == "import" {
        (
            normalize_import_signature(node_text(declaration, source)),
            declaration.end_byte(),
        )
    } else if let Some(body_node) = body {
        let start = outer.start_byte();
        let body_start = if body_node.kind() == "interface_type" {
            body_node
                .children(&mut body_node.walk())
                .find(|child| child.kind() == "{")
                .map_or(body_node.start_byte(), |brace| brace.start_byte())
        } else {
            body_node.start_byte()
        };
        let end = body_start.max(start).min(declaration.end_byte());
        (normalize_signature(&source[start..end]), end)
    } else {
        (
            normalize_signature(node_text(declaration, source)),
            declaration.end_byte(),
        )
    };
    let body_range = if kind == "import" {
        None
    } else {
        body.map(|body_node| (body_node.start_byte(), body_node.end_byte()))
    };
    ExtractedDeclaration {
        symbol: Symbol {
            kind,
            name,
            signature: Signature {
                text: signature,
                line,
                start_byte: outer.start_byte(),
                end_byte: signature_end,
            },
            span: LineSpan::new(line, outer.end_position().row + 1),
            start_byte: outer.start_byte(),
            end_byte: outer.end_byte(),
        },
        body_range,
    }
}

fn node_text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.start_byte()..node.end_byte()]
}

/// Return the innermost non-import symbol whose span contains `line`.
///
/// Ties are resolved by source order so results stay deterministic.
pub fn enclosing_symbol(symbols: &[Symbol], line: usize) -> Option<&Symbol> {
    symbols
        .iter()
        .filter(|symbol| !symbol.is_import() && symbol.span.contains(line))
        .min_by_key(|symbol| (symbol.span.len(), symbol.start_byte))
}

/// Return every non-import definition whose bare name equals `name`.
pub fn find_symbols_by_name<'a>(symbols: &'a [Symbol], name: &str) -> Vec<&'a Symbol> {
    symbols
        .iter()
        .filter(|symbol| !symbol.is_import() && symbol.name.as_deref() == Some(name))
        .collect()
}

/// Collapse runs of whitespace in a declaration header into one line.
pub fn normalize_signature(raw: &str) -> String {
    let mut signature = collapse_whitespace(raw);
    // Strip a trailing body opener / terminator / Python colon that belongs to
    // the block, not the signature.
    while let Some(stripped) = signature.strip_suffix(['{', ';', ':']) {
        let trimmed = stripped.trim_end();
        if trimmed.len() == signature.len() {
            break;
        }
        signature = trimmed.to_string();
    }
    signature
}

/// Collapse whitespace in an import statement while keeping its terminator.
pub fn normalize_import_signature(raw: &str) -> String {
    collapse_whitespace(raw)
}

/// Recover the `name` field tree-sitter exposes for Python import statements
/// from an archived (whitespace-collapsed) import signature.
///
/// Python's grammar attaches `name` to the first imported target of
/// `import ...` and `from ... import ...`. Indexed entries only keep the
/// signature, so derive that name to keep indexed `map` output identical to
/// the tree-sitter path.
pub fn python_import_name(signature: &str) -> Option<String> {
    let signature = signature.trim().trim_end_matches(';').trim();
    if let Some(rest) = signature.strip_prefix("import ") {
        return first_import_item(rest);
    }
    let rest = signature.strip_prefix("from ")?;
    let (_, names) = rest.split_once(" import ")?;
    let names = names.trim();
    let names = names.strip_prefix('(').unwrap_or(names).trim();
    let names = names.trim_end_matches(')').trim();
    if names.is_empty() || names.starts_with('*') {
        return None;
    }
    first_import_item(names)
}

fn first_import_item(raw: &str) -> Option<String> {
    let item = raw
        .split(',')
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_end_matches(')')
        .trim();
    if item.is_empty() {
        None
    } else {
        Some(item.to_string())
    }
}

fn collapse_whitespace(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn maps_extensions_to_languages() {
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("a.rs")),
            Some(LanguageId::Rust)
        );
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("A.JAVA")),
            Some(LanguageId::Java)
        );
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("x.py")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("x.pyi")),
            Some(LanguageId::Python)
        );
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("x.ts")),
            Some(LanguageId::TypeScript)
        );
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("x.tsx")),
            Some(LanguageId::Tsx)
        );
        assert_eq!(
            LanguageId::from_path(&PathBuf::from("x.jsx")),
            Some(LanguageId::JavaScript)
        );
        assert_eq!(LanguageId::from_path(&PathBuf::from("x.toml")), None);
        assert_eq!(LanguageId::from_path(&PathBuf::from("README")), None);
    }

    #[test]
    fn python_import_name_matches_tree_sitter_name_field() {
        let source = r#"import os
import os.path
import os as operating
from pathlib import Path
from . import util
import a, b
import os as o, sys
from pkg.sub import (Alpha, Beta)
from pkg import a as b, c
from . import *
from ..pkg import thing
from x import (a as b, c)
from x import (
    only
)
from importlib import import_module
import a.b, c.d
"#;
        let symbols = extract_symbols(source, LanguageId::Python);
        let imports: Vec<_> = symbols.iter().filter(|symbol| symbol.is_import()).collect();
        assert_eq!(imports.len(), 15, "{imports:?}");
        for symbol in imports {
            assert_eq!(
                python_import_name(&symbol.signature.text),
                symbol.name,
                "signature: {:?}",
                symbol.signature.text
            );
        }
    }

    #[test]
    fn all_grammars_parse_without_errors() {
        let samples = [
            (LanguageId::Rust, "fn main() {}\n"),
            (LanguageId::Java, "class A { void run() {} }\n"),
            (LanguageId::Python, "def run():\n    pass\n"),
            (
                LanguageId::TypeScript,
                "function run(x: number): number { return x; }\n",
            ),
            (LanguageId::Tsx, "const App = () => <div />;\n"),
            (LanguageId::JavaScript, "function run(x) { return x; }\n"),
        ];
        for (language, source) in samples {
            let tree = language.parse(source).expect("grammar loads");
            assert!(
                !tree.root_node().has_error(),
                "{language:?} sample should parse cleanly"
            );
            assert!(language.error_lines(source).is_empty());
        }
    }

    #[test]
    fn reports_error_lines() {
        let lines = LanguageId::Rust.error_lines("fn main() {\n    let x = ;\n}\n");
        assert!(!lines.is_empty(), "expected an ERROR node");
        assert!(lines.contains(&2), "{lines:?}");
    }

    #[test]
    fn signatures_collapse_whitespace_and_strip_terminators() {
        assert_eq!(normalize_signature("pub fn  main( ) {"), "pub fn main( )");
        assert_eq!(normalize_signature("def run(self):\n    "), "def run(self)");
        assert_eq!(normalize_signature("impl Foo for Bar "), "impl Foo for Bar");
        assert_eq!(normalize_signature("void run();"), "void run()");
    }

    #[test]
    fn extracts_spans_names_and_full_text() {
        let source = "pub fn main() {\n    let secret_body = 1;\n}\n";
        let symbols = extract_symbols(source, LanguageId::Rust);
        let main = find_symbols_by_name(&symbols, "main")
            .into_iter()
            .next()
            .expect("main symbol");
        assert_eq!(main.kind, "function");
        assert_eq!(main.signature.text, "pub fn main()");
        assert_eq!(main.span, LineSpan::new(1, 3));
        assert!(main.text(source).contains("secret_body"));
        assert!(enclosing_symbol(&symbols, 2)
            .is_some_and(|symbol| symbol.name.as_deref() == Some("main")));
        assert!(enclosing_symbol(&symbols, 99).is_none());
    }

    #[test]
    fn enclosing_symbol_prefers_the_innermost_declaration() {
        let source = r#"impl Runner for Config {
    pub fn run(&self) -> bool {
        true
    }
}
"#;
        let symbols = extract_symbols(source, LanguageId::Rust);
        let enclosing = enclosing_symbol(&symbols, 2).expect("enclosing symbol");
        assert_eq!(enclosing.kind, "method");
        assert_eq!(enclosing.name.as_deref(), Some("run"));
        let span = enclosing.span;
        assert_eq!(span, LineSpan::new(2, 4));
    }
}
