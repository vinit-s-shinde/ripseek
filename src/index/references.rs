//! Source-level reference information retained independently of dense graph IDs.
//! Rust paths follow conventional module files. This is lexical resolution,
//! without macro expansion, Cargo feature evaluation or receiver type inference.
use rkyv::{Archive, Deserialize, Serialize};
use std::collections::HashMap;
use tree_sitter::Node;

#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Context {
    pub owner_len: u32,
    pub qualified: String,
    pub references: Vec<Reference>,
}

impl Context {
    pub fn owner(&self) -> &str {
        &self.qualified[..self.owner_len as usize]
    }
}

#[derive(Archive, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Call,
    Method,
    Type,
    Identifier,
}

impl Kind {
    pub(super) fn accepts(self, declaration: &str, qualified: bool) -> bool {
        match self {
            Self::Method => declaration == "method",
            Self::Call => {
                matches!(declaration, "function" | "struct")
                    || (qualified && declaration == "method")
            }
            Self::Type => matches!(declaration, "type" | "struct" | "enum" | "trait"),
            Self::Identifier => qualified || declaration != "method",
        }
    }
}

#[derive(Archive, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Import,
    Alias,
    Path,
    Local,
    Receiver,
    SameFile,
    Name,
    ImportStem,
}

impl Resolution {
    pub fn heuristic(self) -> bool {
        matches!(
            self,
            Self::Name | Self::ImportStem | Self::SameFile | Self::Receiver
        )
    }
}

#[derive(Archive, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub spelling: String,
    /// Lookup key = prefix of Context::qualified plus lookup_suffix.
    /// A zero prefix keeps the entire key (including empty fallback keys).
    pub prefix_len: u16,
    pub lookup_suffix: String,
    pub kind: Kind,
    pub via: Resolution,
    pub line: u32,
    /// Zero-based start, or u32::MAX for raw-name-only library inputs.
    pub start_byte: u32,
}

// The stored spelling is the exact source slice, including any line breaks.
// Derive both endpoints without touching the working tree.
pub(super) fn span(spelling: &str, line: u32, start: u32) -> Option<(u32, u32, u32)> {
    if start == u32::MAX {
        return Some((line, 0, 0));
    }
    let end = start.checked_add(u32::try_from(spelling.len()).ok()?)?;
    let lines = memchr::memchr_iter(b'\n', spelling.as_bytes()).count() as u32;
    Some((line.checked_add(lines)?, start, end))
}

#[derive(Archive, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    /// Slot in the source declaration's references, independent of target IDs.
    pub reference: u32,
    pub resolution: Resolution,
}

/// Explanation of a directed graph hop. Byte offsets are file-relative,
/// zero-based and half-open. Line numbers are one-based.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Evidence {
    pub source: String,
    pub target: String,
    pub path: String,
    pub spelling: String,
    pub kind: Kind,
    pub resolution: Resolution,
    pub heuristic: bool,
    pub line: u32,
    pub end_line: u32,
    pub start_byte: u32,
    pub end_byte: u32,
}

impl std::fmt::Display for Evidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} -> {} [{} {:?} {:?} `{}` {}:{} bytes {}..{}]",
            self.source,
            self.target,
            if self.heuristic {
                "heuristic"
            } else {
                "resolved"
            },
            self.resolution,
            self.kind,
            self.spelling,
            self.path,
            self.line,
            self.start_byte,
            self.end_byte
        )
    }
}

impl super::schema::ArchivedIndex {
    /// Return whether the edge from `source` to `target` was resolved by a
    /// heuristic fallback instead of an explicit path/import.
    pub fn edge_is_heuristic(&self, source: u32, target: u32) -> Option<bool> {
        let id = source as usize;
        let start = self.callee_offsets.get(id)?.to_native() as usize;
        let end = self.callee_offsets.get(id + 1)?.to_native() as usize;
        let slot = self
            .callee_targets
            .get(start..end)?
            .binary_search_by_key(&target, |v| v.to_native())
            .ok()?;
        let edge = &self.evidence[start + slot];
        let resolution: Resolution =
            rkyv::deserialize::<_, rkyv::rancor::Error>(&edge.resolution).ok()?;
        Some(resolution.heuristic())
    }

    pub fn edge_evidence(&self, source: u32, target: u32) -> Option<Evidence> {
        let id = source as usize;
        let start = self.callee_offsets.get(id)?.to_native() as usize;
        let end = self.callee_offsets.get(id + 1)?.to_native() as usize;
        let slot = self
            .callee_targets
            .get(start..end)?
            .binary_search_by_key(&target, |v| v.to_native())
            .ok()?;
        let edge = &self.evidence[start + slot];
        let context = &self.contexts[id];
        let site = context
            .references
            .get(edge.reference.to_native() as usize)?;
        let resolution: Resolution =
            rkyv::deserialize::<_, rkyv::rancor::Error>(&edge.resolution).ok()?;
        let (end_line, start_byte, end_byte) = span(
            site.spelling.as_str(),
            site.line.to_native(),
            site.start_byte.to_native(),
        )?;
        Some(Evidence {
            source: context.qualified.as_str().into(),
            target: self
                .contexts
                .get(target as usize)?
                .qualified
                .as_str()
                .into(),
            path: self.files[self.symbols[id].file_id.to_native() as usize]
                .path
                .as_str()
                .into(),
            spelling: site.spelling.as_str().into(),
            kind: rkyv::deserialize::<_, rkyv::rancor::Error>(&site.kind).ok()?,
            resolution,
            heuristic: resolution.heuristic(),
            line: site.line.to_native(),
            end_line,
            start_byte,
            end_byte,
        })
    }
}

fn text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    &src[node.byte_range()]
}

fn module_file(path: &str) -> String {
    let relative = super::schema::rust_module_path(path);
    let mut parts: Vec<_> = relative.trim_end_matches(".rs").split('/').collect();
    if parts.last() == Some(&"mod") || (parts.len() == 1 && matches!(parts[0], "lib" | "main" | ""))
    {
        parts.pop();
    }
    std::iter::once("crate")
        .chain(parts)
        .collect::<Vec<_>>()
        .join("::")
}

fn canonical(module: &str, path: &str, imported: bool) -> String {
    let mut parts = path.split("::").peekable();
    let mut prefix = match parts.peek() {
        Some(&"crate") => return path.to_owned(),
        Some(&"self") => {
            parts.next();
            module
        }
        Some(&"super") => module,
        _ if imported => "crate",
        _ => module,
    };
    while parts.peek() == Some(&"super") {
        parts.next();
        let Some((parent, _)) = prefix.rsplit_once("::") else {
            return String::new();
        };
        prefix = parent;
    }
    std::iter::once(prefix)
        .chain(parts)
        .collect::<Vec<_>>()
        .join("::")
}

type Imports = HashMap<String, Option<(String, Resolution)>>;

fn collect_use(node: Node<'_>, source: &str, prefix: &str, bindings: &mut Imports) {
    match node.kind() {
        "scoped_use_list" => {
            let Some(list) = node.child_by_field_name("list") else {
                return;
            };
            let path = node
                .child_by_field_name("path")
                .map(|p| text(p, source))
                .unwrap_or("");
            collect_use(list, source, &format!("{prefix}{path}::"), bindings);
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_use(child, source, prefix, bindings);
            }
        }
        "use_as_clause" | "identifier" | "scoped_identifier" | "self" | "crate" | "super" => {
            // A scoped_identifier also has a "path" field, but that field
            // excludes the terminal name. Only unwrap the alias clause.
            let path = if node.kind() == "use_as_clause" {
                let Some(original) = node.child_by_field_name("path") else {
                    return;
                };
                text(original, source)
            } else {
                text(node, source)
            };
            let path = if path == "self" && !prefix.is_empty() {
                prefix.trim_end_matches("::").to_owned()
            } else {
                format!("{prefix}{path}")
            };
            let path: String = path.split_whitespace().collect();
            let alias = node.child_by_field_name("alias");
            let name = alias
                .map(|a| text(a, source))
                .unwrap_or_else(|| path.rsplit("::").next().unwrap_or(""));
            let via = if alias.is_some() {
                Resolution::Alias
            } else {
                Resolution::Import
            };
            bindings
                .entry(name.to_owned())
                .and_modify(|v| *v = None)
                .or_insert(Some((path, via)));
        }
        _ => {}
    }
}

struct Local {
    visible_at: usize,
    annotation: Option<String>,
}

/// Import bindings are keyed by the enclosing syntax node, not by file or
/// declaration order. Inner blocks shadow outer imports. Child modules do
/// not inherit the parent's unqualified names.
pub(super) struct Scopes {
    rust: bool,
    root: String,
    imports: HashMap<usize, Imports>,
    locals: HashMap<usize, HashMap<String, Vec<Local>>>,
}

impl Scopes {
    pub fn new(path: &str, rust: bool) -> Self {
        Self {
            rust,
            root: if rust { module_file(path) } else { path.into() },
            imports: HashMap::new(),
            locals: HashMap::new(),
        }
    }

    pub fn add_use(&mut self, node: Node<'_>, source: &str) {
        if let (true, Some(parent), Some(arg)) = (
            self.rust,
            node.parent(),
            node.child_by_field_name("argument"),
        ) {
            collect_use(
                arg,
                source,
                "",
                self.imports.entry(parent.id()).or_default(),
            );
        }
    }

    // A parameter or a local callable hides an imported function. A let
    // binding only takes effect after its initializer has been evaluated.
    pub fn observe_binding(&mut self, node: Node<'_>, src: &str, ancestors: &[Node<'_>]) {
        if !self.rust {
            return;
        }
        let mut parents = ancestors.iter().rev().copied();
        let parent = parents.next();
        let grandparent = parents.next();
        let (scope, pattern, start) = match node.kind() {
            "let_declaration" => (parent, node.child_by_field_name("pattern"), node.end_byte()),
            "parameter" => (grandparent, node.child_by_field_name("pattern"), 0),
            "identifier" if parent.is_some_and(|p| p.kind() == "closure_parameters") => {
                (grandparent, Some(node), 0)
            }
            _ => return,
        };
        if let (Some(scope), Some(pattern)) = (scope, pattern) {
            if pattern.kind() == "identifier" {
                let mut ty = node.child_by_field_name("type");
                while let Some(wrapper) =
                    ty.filter(|t| matches!(t.kind(), "reference_type" | "generic_type"))
                {
                    ty = wrapper.child_by_field_name("type");
                }
                let annotation = ty
                    .filter(|t| matches!(t.kind(), "type_identifier" | "scoped_type_identifier"))
                    .map(|t| text(t, src).split_whitespace().collect());
                self.locals
                    .entry(scope.id())
                    .or_default()
                    .entry(text(pattern, src).to_owned())
                    .or_default()
                    .push(Local {
                        visible_at: start,
                        annotation,
                    });
            }
        }
    }

    pub fn context(&mut self, node: Node<'_>, src: &str, name: &str) -> Context {
        let mut owners = Vec::new();
        let mut parent = node.parent();
        while let Some(n) = parent {
            let field = match n.kind() {
                "impl_item" => "type",
                "mod_item"
                | "trait_item"
                | "function_item"
                | "class_declaration"
                | "class_definition"
                | "function_definition"
                | "function_declaration"
                | "method_definition" => "name",
                _ => "",
            };
            if !field.is_empty() {
                if let Some(label) = n.child_by_field_name(field) {
                    owners.push(text(label, src).split('<').next().unwrap_or("").trim());
                }
            }
            parent = n.parent();
        }
        let owner = std::iter::once(self.root.as_str())
            .chain(owners.into_iter().rev())
            .collect::<Vec<_>>()
            .join("::");
        let qualified = format!("{owner}::{name}");
        // Block items, unlike let bindings, are visible throughout the block.
        if self.rust && node.kind() == "function_item" {
            if let Some(block) = node.parent().filter(|p| p.kind() == "block") {
                self.imports.entry(block.id()).or_default().insert(
                    name.to_owned(),
                    Some((qualified.clone(), Resolution::Local)),
                );
            }
        }
        Context {
            qualified,
            owner_len: owner.len() as u32,
            references: Vec::new(),
        }
    }

    pub fn reference<'tree>(
        &self,
        node: Node<'tree>,
        src: &str,
        context: &Context,
        mut ancestors: &[Node<'tree>],
    ) -> Option<Reference> {
        let mut path = node;
        if self.rust {
            while let Some((&parent, rest)) = ancestors.split_last() {
                if !matches!(
                    parent.kind(),
                    "scoped_identifier" | "scoped_type_identifier"
                ) {
                    break;
                }
                if parent.child_by_field_name("name") != Some(path) {
                    return None;
                }
                path = parent;
                ancestors = rest;
            }
        }
        let mut parents = ancestors.iter().rev().copied();
        let mut expr = path;
        let mut parent = parents.next();
        if let Some(field) = parent.filter(|p| {
            p.kind() == "field_expression" && p.child_by_field_name("field") == Some(expr)
        }) {
            expr = field;
            parent = parents.next();
        }
        if let Some(generic) = parent.filter(|p| p.kind() == "generic_function") {
            expr = generic;
            parent = parents.next();
        }
        let call = parent.is_some_and(|p| {
            p.child_by_field_name("function") == Some(expr)
                || (p.kind() == "method_invocation" && p.child_by_field_name("name") == Some(expr))
        });
        let kind = match (node.kind(), call) {
            ("field_identifier", true) => Kind::Method,
            (_, true) => Kind::Call,
            ("type_identifier", _) => Kind::Type,
            _ => Kind::Identifier,
        };
        let spelling = text(path, src);
        let (lookup, via) = if self.rust {
            self.resolve(path, src, context, kind, ancestors)?
        } else {
            (String::new(), Resolution::Name)
        };
        // Share complete path components only, so the split is always UTF-8 safe.
        let shared = lookup
            .bytes()
            .zip(context.qualified.bytes())
            .take(u16::MAX as usize)
            .take_while(|(a, b)| a == b)
            .count();
        let prefix_len = lookup.as_bytes()[..shared]
            .windows(2)
            .rposition(|s| s == b"::")
            .map_or(0, |i| i + 2);
        let mut lookup_suffix = lookup;
        lookup_suffix.drain(..prefix_len);
        Some(Reference {
            spelling: spelling.into(),
            prefix_len: prefix_len as u16,
            lookup_suffix,
            kind,
            via,
            line: path.start_position().row as u32 + 1,
            start_byte: path.start_byte() as u32,
        })
    }

    fn local(&self, scope: Node<'_>, name: &str, at: usize) -> Option<&Local> {
        self.locals
            .get(&scope.id())?
            .get(name)?
            .iter()
            .rev()
            .find(|local| local.visible_at <= at)
    }

    fn resolve(
        &self,
        node: Node<'_>,
        src: &str,
        context: &Context,
        kind: Kind,
        ancestors: &[Node<'_>],
    ) -> Option<(String, Resolution)> {
        let mut path: String = text(node, src).split_whitespace().collect();
        if kind == Kind::Method {
            let receiver = ancestors.last()?.child_by_field_name("value")?;
            if receiver.kind() == "self" {
                return Some((format!("{}::{path}", context.owner()), Resolution::Path));
            }
            // A bare method name (e.g. Vec::push) is not evidence of a
            // connection to every unrelated implementation in the workspace.
            let name = text(receiver, src);
            let annotation = ancestors
                .iter()
                .rev()
                .find_map(|&n| self.local(n, name, node.start_byte()))?
                .annotation
                .as_deref()?;
            path = format!("{annotation}::{path}");
        }
        let first = path.split("::").next()?;
        if kind == Kind::Identifier
            && !path.contains("::")
            && !ancestors.last().is_some_and(|p| {
                matches!(
                    p.kind(),
                    "arguments"
                        | "return_expression"
                        | "reference_expression"
                        | "block"
                        | "array_expression"
                        | "tuple_expression"
                ) || p.child_by_field_name("value") == Some(node)
            })
        {
            return None;
        }
        let mut modules = Vec::new();
        let mut binding = None;
        let mut in_module = true;
        for &n in ancestors.iter().rev() {
            if n.kind() == "mod_item" {
                in_module = false;
                modules.push(text(n.child_by_field_name("name")?, src));
            }
            if in_module && binding.is_none() {
                if first == path
                    && kind != Kind::Type
                    && self.local(n, first, node.start_byte()).is_some()
                {
                    return None;
                }
                if let Some(import) = self.imports.get(&n.id()).and_then(|m| m.get(first)) {
                    binding = Some(import.as_ref()?);
                }
            }
        }
        let module = std::iter::once(self.root.as_str())
            .chain(modules.into_iter().rev())
            .collect::<Vec<_>>()
            .join("::");
        let via_method = |via| {
            if kind == Kind::Method {
                Resolution::Receiver
            } else {
                via
            }
        };
        if let Some((import, via)) = binding {
            let path = format!("{import}{}", &path[first.len()..]);
            return Some((canonical(&module, &path, true), via_method(*via)));
        }
        if first == "Self" {
            return Some((
                format!("{}{}", context.owner(), &path[4..]),
                Resolution::Path,
            ));
        }
        if path.contains("::") {
            return Some((
                canonical(&module, &path, false),
                via_method(Resolution::Path),
            ));
        }
        Some((format!("{module}::{path}"), Resolution::Local))
    }
}
