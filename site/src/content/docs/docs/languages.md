---
title: Supported Languages & Symbol Maps
description: All 22 ripseek language presets, the eleven built-in tree-sitter grammar variants behind map, sym, search --shape, index/impact/test/pack, and edit checks, 23 optional grammar packs, symbol kinds, extraction rules, supported text/config files, and what gets skipped.
---

`ripseek` has two language-aware systems that serve different purposes:

1. **Search presets (`-t, --type`)** filter candidate files by extension so searches stay fast and focused. There are **22 canonical presets** with aliases.
2. **Tree-sitter parsing (`map`, `sym`, `search --shape`, `index`/`impact`/`test`/`pack`, and `edit` syntax checks)** understands eleven built-in grammar variants across ten language families: Rust, Java, Python, TypeScript/TSX, JavaScript/JSX, Go, C, Bash, Ruby, and PHP, plus 23 optional pinned grammar packs. `map` turns those parse trees into structural outlines, `sym` extracts exact definitions, `--shape` annotates enclosing symbols, and `index` extracts symbol/import/call nodes into `.ripseek/index.bin`.

Presets are extension-based (not content or shebang sniffing). For deeper type-aware navigation (such as full trait resolution or dynamic dispatch), pair `ripseek` with your language server or compiler.

## Optional grammar packs

**Local-first and offline by default.** Only explicit `ripseek lang install`, `ripseek lang update`, and `ripseek update` commands use the network. Project code is never uploaded.

```sh
ripseek lang list --available
ripseek lang install cpp
ripseek lang info cpp
ripseek lang list --installed
ripseek lang update cpp
ripseek lang update --all
ripseek lang remove cpp
```

The ten built-in languages include Bash (`.sh`, `.bash`) and TypeScript with TSX. Use `fish` for Fish shell scripts. C headers use the built-in C parser. Use `.hpp` for C++ headers. File extension filters and installed parsers are independent.

| Pack | Extensions | Sample extraction tested in release CI |
| --- | --- | --- |
| `cpp` | `.cpp`, `.cc`, `.cxx`, `.hpp`, `.hh`, `.hxx` | function |
| `csharp` | `.cs` | class |
| `kotlin` | `.kt`, `.kts` | function |
| `swift` | `.swift` | function |
| `fish` | `.fish` | function |
| `html` | `.html`, `.htm` | element |
| `css` | `.css` | rule |
| `json` | `.json` | key |
| `yaml` | `.yaml`, `.yml` | key |
| `toml` | `.toml` | key |
| `markdown` | `.md`, `.markdown` | heading |
| `sql` | `.sql` | table |
| `xml` | `.xml` | element |
| `scala` | `.scala` | class |
| `groovy` | `.groovy`, `.gradle` | class |
| `clojure` | `.clj`, `.cljs`, `.cljc` | function |
| `dart` | `.dart` | class |
| `lua` | `.lua` | function |
| `zig` | `.zig` | function |
| `astro` | `.astro` | element |
| `vue` | `.vue` | element |
| `scss` | `.scss` | rule |
| `graphql` | `.graphql`, `.gql` | type |

These are structural outlines. The smoke suite checks one declaration per grammar. Embedded languages in Vue or Astro and framework-specific semantics have limited coverage. Normal search, read, diff, blame, and report work without any packs.

An explicit AST request for a missing parser returns a command such as `ripseek lang install cpp`. MCP returns a tool error. Install from a trusted terminal and retry in the same server. Mixed directory scans keep working on available languages. Text edits to Markdown, JSON, TOML, and Astro can proceed with a warning when syntax checking is unavailable. Run `ripseek index` after installing, updating, or removing packs to refresh the graph: `index.meta` records each file's parser-pack digest, so cached files whose parser changed are re-extracted instead of reusing stale spans, while unchanged files are reused by metadata and content hash.

### Offline installation and trust

On a connected machine, fetch the matching library and `ripseek-lang-catalog.json` from the [official pack release](https://github.com/vinit-s-shinde/ripseek/releases/tag/grammars-v1). Transfer both files through a trusted channel. Run, for example:

```sh
ripseek lang add cpp-x86_64-unknown-linux-gnu.so --catalog ripseek-lang-catalog.json
```

If you omit `--catalog`, the command reads that filename beside the library. Packs execute native code with your permissions. A checksum only protects against changes relative to a trusted catalog. Never install a library and catalog supplied by an untrusted project. Online installs trust GitHub HTTPS and the official release catalog. The CLI checks size, SHA-256, target, ABI and a sample parse before activating a version.

| Platform | Default directory |
| --- | --- |
| Windows x64 | `%LOCALAPPDATA%\ripseek\grammars` |
| macOS Apple Silicon | `~/Library/Application Support/ripseek/grammars` |
| Linux GNU x64 and ARM64 | `$XDG_DATA_HOME/ripseek/grammars` or `~/.local/share/ripseek/grammars` |

Use `RIPSEEK_GRAMMAR_DIR` for a private absolute directory outside repositories. Linux users with a noexec home need an executable filesystem. Windows may retain a loaded DLL until processes exit. For a manually downloaded macOS library blocked by browser quarantine, verify it against the official checksum first, then use `xattr -d com.apple.quarantine /path/to/verified.dylib` if permitted by your local policy.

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

Files with these extensions are parsed in parallel, one reused parser per worker. Installed optional packs (23 available) add their registered extensions through lazy-loaded native parsers; see [Optional grammar packs](#optional-grammar-packs). A supported file with no declarations is still reported with `supported: true` and an empty `symbols` array (text output: `(0 symbols)`).

Existing binary indexes use the same schema-v4 format with lexical owners, qualified names, reference spans, per-edge evidence, and sorted symbol-name/file-name/stem postings. Run `ripseek index` to discover newly supported source files; files whose recorded grammar-pack digest changed are re-extracted, while unchanged files are reused by recorded language, grammar digest, size, nonzero mtime, and content hash (the archive and best-effort `index.stamp`/`index.meta` sidecars are left untouched when every file matches the strict unchanged fast path).

### Recognized text/config files

`map` resolves extensions through built-in languages first (`LanguageId::from_path`), then installed optional grammar packs, and only then classifies unmatched `.toml`, `.json`, `.md`, and `.astro` files as recognized text/config files with `"supported": false`, an empty `symbols` array, and a line count. They are not parsed by tree-sitter until the corresponding pack (`toml`, `json`, `markdown`, `astro`) is installed. Any other extension without a matching pack is omitted from the map entirely.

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
- **Hard-skipped directories:** `.git`, `target`, `node_modules`, `build`, `.gradle`, `.ripseek`, `dist`, `.next`, `venv`, `.venv`, `__pycache__`, and `vendor` are always skipped below the walk root, case-insensitively, even if custom ignore rules would include them (never the root itself). The same list is shared by `index` builds, `sym`, and `pack`'s disk fallback; LOC scans filter only `.git` and `.ripseek`. Hidden files/directories are skipped by default as well.
- **Skipped files:** NUL-containing binaries, invalid UTF-8 files, files larger than `--max-filesize` (default `2M`; checked before reading and rechecked while reading), and unsupported extensions are skipped.
- **Prioritization:** outline entries sort by symbol count descending, then modification time descending, then display path ascending. Files with zero symbols (including text/config files) naturally sort after source files. The text-mode project tree is separate and sorts directories before files, alphabetically at each level.
- **Text-mode project tree:** for a non-empty directory root, text output prints `Project files:` with a sorted tree, a blank line, and `Code structure:` before the outline. JSON output, direct single-file roots, and empty roots stay outline-only (no tree or heading).
- **`--max-lines` (default `300`):** in text mode counts only rendered outline lines — each file header, each symbol line, and each `  ... (+M more)` omission marker — excluding the project tree and `Code structure:` heading; `--max-lines 0` prints the tree/heading for a non-empty directory root but zero outline lines (and emits zero JSON objects). In JSON mode it caps file objects.
- **`--max-per-file` (default `0` = unlimited):** caps symbols emitted per file in directory roots; text appends `  ... (+M more)` when budget remains, and JSON adds `symbols_omitted`/`symbols_total`. Direct single-file roots ignore it.
- **Fresh-index reuse:** when `--max-filesize` is at or below the 2 MiB indexed-file cap, `map` opportunistically opens a validated fresh `.ripseek/index.bin` (or the MCP warm mapping). Files whose recorded grammar-pack digest, size, nonzero mtime, content hash, and path metadata still match reuse stored outlines; changed, unindexed, or unsupported files parse from disk, and missing/stale/corrupt/out-of-scope indexes silently fall back to disk. `map` never creates, rewrites, or repairs `.ripseek/` state.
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
