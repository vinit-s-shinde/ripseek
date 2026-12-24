---
title: Supported Languages & Symbol Maps
description: All 22 ripseek language presets, the eleven tree-sitter grammar variants behind map, sym, search --shape, index/impact/pack, and edit checks, symbol kinds, extraction rules, supported text/config files, and what gets skipped.
---

`ripseek` has two language-aware systems that serve different purposes:

1. **Search presets (`-t, --type`)** filter candidate files by extension so searches stay fast and focused. There are **22 canonical presets** with aliases.
2. **Tree-sitter parsing (`map`, `sym`, `search --shape`, `index`/`impact`/`pack`, and `edit` syntax checks)** understands eleven grammar variants across ten language families: Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP. `map` turns those parse trees into structural outlines, `sym` extracts exact definitions, `--shape` annotates enclosing symbols, and `index` extracts symbol/import/call nodes into `.ripseek/index.bin`.

Presets are extension-based (not content or shebang sniffing). For deeper type-aware navigation (such as full trait resolution or dynamic dispatch), pair `ripseek` with your language server or compiler.

## Search language presets

`-t, --type <TYPE>` is repeatable; multiple presets are OR-ed together. Combining `-t` with `-e, --ext` requires both filters to pass. Names and aliases are case-insensitive; unknown names exit `2` and print the valid canonical list. A leading dot is optional for `-e`.

| Canonical preset | Aliases | Extensions | `map` behavior |
| --- | --- | --- | --- |
| `rust` | `rs` | `.rs` | Parsed (Rust) |
| `java` | — | `.java` | Parsed (Java) |
| `python` | `py` | `.py`, `.pyi` | Parsed (Python) |
| `typescript` | `ts` | `.ts`, `.tsx`, `.mts`, `.cts` | `.ts`/`.mts`/`.cts` parsed as TypeScript; `.tsx` parsed as TSX |
| `javascript` | `js` | `.js`, `.jsx`, `.mjs`, `.cjs` | Parsed (JavaScript) |
| `go` | — | `.go` | Parsed (Go) |
| `c` | — | `.c`, `.h` | Parsed (C) |
| `cpp` | `c++`, `cxx` | `.cpp`, `.cc`, `.cxx`, `.hpp`, `.hh`, `.hxx`, `.h` | Only `.h` is parsed (as C) |
| `csharp` | `cs`, `c#` | `.cs` | Omitted by `map` |
| `ruby` | `rb` | `.rb`, `.rake` | Parsed (Ruby) |
| `php` | — | `.php` | Parsed (PHP) |
| `kotlin` | `kt` | `.kt`, `.kts` | Omitted by `map` |
| `swift` | — | `.swift` | Omitted by `map` |
| `shell` | `sh`, `bash` | `.sh`, `.bash`, `.zsh`, `.fish` | `.sh` and `.bash` parsed as Bash |
| `html` | — | `.html`, `.htm` | Omitted by `map` |
| `css` | — | `.css` | Omitted by `map` |
| `json` | — | `.json` | Reported as text/config (`supported: false`, line count only) |
| `yaml` | `yml` | `.yaml`, `.yml` | Omitted by `map` |
| `toml` | — | `.toml` | Reported as text/config (`supported: false`, line count only) |
| `markdown` | `md` | `.md`, `.markdown` | `.md` reported as text/config (`supported: false`); `.markdown` omitted by `map` |
| `sql` | — | `.sql` | Omitted by `map` |
| `xml` | — | `.xml` | Omitted by `map` |

Notes:

- AST parsing treats `.h` as C. C++ and C# are available as search presets.

- Extension matching is case-insensitive. `.h` is included by both `c` and `cpp`; `.tsx` is included by `typescript` and parsed with the TSX grammar in `map`.
- Presets are only file filters. A file named `script.py` containing JSON is still treated as Python by `-t python`.
- Search itself can search any file extension (respecting ignore and binary/UTF-8 rules). Presets are optional filters, not an allowlist.

```bash
# Presets can be combined (TypeScript + TSX files)
ripseek -a -t ts -t tsx "createContext" .

# Preset and extension filters are AND-ed
ripseek -a -t typescript -e tsx "createContext" .

# A preset can filter files without a built-in grammar
ripseek -a -t cpp "int main" .
```

## What `map` parses with tree-sitter

`src/ast/syntax.rs` shares one grammar registry across `map`, `sym`, search `--shape`, `index` extraction, and `edit`. The variants are:

| Variant | Extensions (case-insensitive) | Tree-sitter crate | JSON `language` |
| --- | --- | --- | --- |
| Rust | `.rs` | `tree-sitter-rust` | `rust` |
| Java | `.java` | `tree-sitter-java` | `java` |
| Python | `.py`, `.pyi` | `tree-sitter-python` | `python` |
| TypeScript | `.ts`, `.mts`, `.cts` | `tree-sitter-typescript` (TypeScript grammar) | `typescript` |
| TSX | `.tsx` | `tree-sitter-typescript` (TSX grammar) | `tsx` |
| JavaScript | `.js`, `.jsx`, `.mjs`, `.cjs` | `tree-sitter-javascript` | `javascript` |
| Go | `.go` | `tree-sitter-go` | `go` |
| C | `.c`, `.h` | `tree-sitter-c` | `c` |
| Bash | `.sh`, `.bash` | `tree-sitter-bash` | `bash` |
| Ruby | `.rb`, `.rake`, `.gemspec` | `tree-sitter-ruby` | `ruby` |
| PHP | `.php`, `.phtml` | `tree-sitter-php` | `php` |

Files with these extensions are parsed in parallel, one reused parser per worker. A supported file with no declarations is still reported with `supported: true` and an empty `symbols` array (text output: `(0 symbols)`).

Existing binary indexes use the same format. Run `ripseek index` to discover newly supported source files and reuse existing file stubs.

### Recognized text/config files

`map` also reports `.toml`, `.json`, `.md`, and `.astro` files as recognized text/config files with `"supported": false`, an empty `symbols` array, and a line count. They are not parsed by tree-sitter. Any other extension is omitted from the map entirely.

## Symbol kinds and extraction rules

`map` walks the tree-sitter syntax tree and emits declarations of these kinds:

| `kind` | Grammar nodes (examples) |
| --- | --- |
| `type` | Go type declarations and aliases, C typedefs |
| `import` | Go imports, C includes, Bash source commands, Ruby requires, PHP imports and includes. Rust `use`, Java `import`, Python `import`/`from`, JS/TS `import` statements and `export ... from "..."` re-exports |
| `class` | JS/TS, Python, Ruby, PHP, and Java classes, plus Java records |
| `interface` | TypeScript and Java interfaces |
| `struct` | Rust structs |
| `enum` | Rust, Java, JS/TS, and Python enums |
| `trait` | Rust traits |
| `impl` | Rust `impl` blocks |
| `function` | Free functions across supported languages |
| `method` | Functions/methods inside Rust `impl`/traits, classes, Python class definitions, JS/TS method definitions/signatures, Java methods and constructors |

How each symbol is built:

- **Bodies are stripped.** For declarations with a `body` field, the signature spans from the declaration start to the body start. Only the header is emitted; function bodies never appear in the map.
- **Whitespace is collapsed.** Signatures are collapsed to one line, trailing `{`, `;`, and `:` are stripped, and trailing whitespace is trimmed.
- **Line numbers are 1-based** and point at the start of the declaration (for JS/TS `export` wrappers, the `export` line).
- **Names are optional.** `name` is captured when the grammar exposes a `name` field (functions, methods, classes, structs, etc.). Imports and `impl` blocks omit `name`.
- **JS/TS `export` wrappers keep their prefix.** `export function run()` keeps `export function run()` and its `line` is the `export` statement line. `export { x } from "./x"` is emitted as an `import`.
- **Java records** map to `class` for simplicity. Java constructors map to `method`.
- **Not emitted:** local variables, statements, expressions, enum variants, closures, comments, and arbitrary nested symbols without a recognized declaration node. The map is an outline, not a full symbol table.

Example Rust source:

```rust
use std::fs;

pub struct Config {
    path: String,
}

impl Config {
    pub fn load(&self) -> Result<(), String> {
        Ok(())
    }
}
```

produces JSONL (one object per file):

```json
{"type":"file","path":"src/config.rs","language":"rust","line_count":11,"supported":true,"symbols":[{"kind":"import","line":1,"signature":"use std::fs;"},{"kind":"struct","line":3,"name":"Config","signature":"pub struct Config"},{"kind":"impl","line":7,"signature":"impl Config"},{"kind":"method","line":8,"name":"load","signature":"pub fn load(&self) -> Result<(), String>"}]}
```

Text output:

```text
src/config.rs (4 symbols)
  1 | use std::fs;
  3 | pub struct Config
  7 | impl Config
  8 | pub fn load(&self) -> Result<(), String>
```

## Traversal, skips, and limits

- **Ignore rules:** `.gitignore`, `.ignore`, global git excludes, parent ignore files, and hidden-file skips are enabled by default (`require_git(false)`, so mapping works outside a git repository too).
- **Hard-skipped directories:** `.git`, `target`, `node_modules`, `build`, and `.gradle` are always skipped below the walk root, case-insensitively, even if custom ignore rules would include them. Hidden files/directories are skipped by default as well.
- **Skipped files:** NUL-containing binaries, invalid UTF-8 files, files larger than `--max-filesize` (default `2M`; checked before reading and rechecked while reading), and unsupported extensions are skipped.
- **Prioritization:** files sort by symbol count descending, then modification time descending, then display path ascending. Files with zero symbols (including text/config files) naturally sort after source files.
- **`--max-lines` (default `300`):** in text mode counts rendered lines including each file header and each symbol line; in JSON mode counts file objects.
- **Symlinks:** `map` does not follow symlinks (no `--follow` flag).

### Using `map` with `ripseek map`

```bash
# Survey a repo (default max-lines 300; cap tighter for agents)
ripseek map . --max-lines 150

# Limit huge generated files and keep configs visible
ripseek map . --max-filesize 512K

# One source file
ripseek map src/lib.rs

# Machine-readable JSONL, one object per file
ripseek map . --json --max-filesize 2M
```

The same `src/ast/syntax.rs` grammar registry powers `edit`'s advisory check: after applying edits to a supported source file, `edit` reparses original and updated text and warns on stderr about **newly introduced** tree-sitter `ERROR` lines. That check is heuristic and does not replace the compiler. It also powers exact symbol extraction in `ripseek sym`, enclosing-symbol attribution in `ripseek --shape`, and AST symbol/call graph extraction for `.ripseek/index.bin`.

For output fields and machine-readable examples, see [JSON Output & Tooling Schemas](/docs/json-schemas/). For why `map` is separate from the regex-based `--outline` filter, see [Design Decisions](/docs/design-decisions/). For the CLI flags, see [CLI Reference](/docs/cli-reference/).
