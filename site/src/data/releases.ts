export interface ReleaseItem {
	slug: string;
	version: string;
	date: string;
	title: string;
	description: string;
	highlights: string[];
	content: string;
}

export const releasesData: ReleaseItem[] = [
	{
		slug: 'v1-5-0',
		version: 'v1.5.0',
		date: '2026-12-28',
		title: 'ripseek v1.5.0 — Qualified Edges & Evidence, Index Health Diagnostics, Opt-In Timings & MCP Scheduling',
		description:
			'Adds schema v4 lexical owners and per-edge evidence, structured index build/health diagnostics and source validation, opt-in --timings across tools and reports, bounded MCP scheduling with read-only cancellation and shared generation cache validation, and serialized/implicit delta read sessions.',
		highlights: [
			'Qualified edges: schema v4 lexical owners, qualified names, reference spans, and per-edge evidence in impact/impact --changed and pack JSON',
			'Index diagnostics: build generation/stamp/metadata/fallback/stage fields plus --stats/--check health and --check source_validation reports',
			'Opt-in timings: --timings on sym, map, edit, search --shape, index builds, and report (inline, key=value, or @FILE timing metadata)',
			'MCP scheduling & cache: bounded analysis with reserved lightweight capacity, read-only cancellation checkpoints, shared size/timestamp/dev+inode stamp validation with retries',
			'Read sessions: serialized per-session transactions, implicit per-connection MCP delta sessions, per-invocation buffer/cache reuse, and unchanged-save skipping',
		],
		content: `## What's New in v1.5.0\n\n- **Qualified Edges & Evidence**: The rkyv index schema advances to version 4, adding lexical owners, qualified symbol names, reference spans, and sorted symbol-name/file-name/stem postings. Qualified Rust reference resolution records evidence with source, target, path, spelling, kind (call/method/type/identifier), resolution (import/alias/path/local/receiver/same_file/name/import_stem), heuristic flag, line/end_line, and byte offsets. impact and impact --changed nodes include qualified and evidence fields, and pack snippets print representative edge lines plus optional qualified/evidence metadata.\n- **Index Health & Build Diagnostics**: index build JSON now includes a diagnostics object with generation, stamp_status, metadata_status, skipped_files, cache_reuse{metadata,hash}, fallback_reason, and optional stages{discover_ms,load_existing_ms,read_extract_ms,graph_ms,save_index_ms,save_sidecars_ms,total_ms}. index --stats and --check JSON add health (generation, stamp_status, metadata_status, archive_validation, archive_load_ms, metadata_load_ms), and --check adds source_validation (metadata_matches, contents_checked, skipped_candidates, walk_ms, validation_ms) when a usable archive is loaded (null otherwise).\n- **Opt-In Timings**: sym, map, edit, search --shape, index builds, and report accept --timings. Tool commands emit a stderr JSONL timing record with tool, index_used, generation, stamp_status, metadata_status, fallback_reason, stages{open_ms,work_ms,total_ms}, and counters{indexed_files,indexed_symbols,disk_files,disk_parses,fallbacks}. report --timings accepts inline JSON (including {"timings":{...}}), key=value pairs, or @FILE, validates allowlisted stage/counter names and finite non-negative numbers under a 64 KiB cap, and includes timings in JSON and a Timing metadata section in Markdown.\n- **MCP Scheduling, Cancellation & Cache**: Analysis calls share bounded Rayon capacity with reserved lightweight slots for read, memory, and report. Read-only requests observe cancellation checkpoints; read with session or delta is treated as non-read-only. The warm index cache stamps by file size, modified/created timestamps, and Unix dev/ino, shares one validated mapping per generation via OnceLock, and retries transient I/O/missing-file races up to 4 attempts.\n- **Read Session Concurrency & MCP Isolation**: Explicit read sessions serialize full load/observe/save transactions per session ID, skip saving unchanged state, and reuse per-invocation canonical-path buffers/caches. Implicit MCP delta reads keep isolated in-memory session state per connection instead of writing shared .ripseek/sessions files.\n- **Performance & Maintenance**: Separate index header/payload writes, shared hit paths, traversal ancestor reuse, compact qualified reference metadata, batched changed-impact diff/symbol lookup, and read buffer reuse improve indexing and analysis. The Gemini PR review and weekly scout workflows were removed while release-prep and benchmark automation remain.`,
	},
	{
		slug: 'v1-4-0',
		version: 'v1.4.0',
		date: '2026-12-25',
		title: 'ripseek v1.4.0 — Actionable Recovery Hints, Empty-Search Records, Project Trees & Faster Indexing, Sorting, and Packing',
		description:
			'Adds actionable CLI and MCP recovery guidance, opt-in empty-search records, project file trees in map output, schema v2 symbol-name postings with unchanged-archive reuse, map-free MCP freshness validation, parallel uncapped sorting with bounded streaming, and shared, bounded pack scoring.',
		highlights: [
			'Actionable failures: CLI Hint lines and MCP recovery metadata with categories, suggestions, and index/user next_call guidance',
			'Opt-in empty-search diagnostics: CLI --explain-no-match (--json/--agent) and MCP search.explain_no_match return a search_no_match record',
			'Project trees in text map output: Project files: sorted tree plus Code structure: header before outlines',
			'Schema v2 index reuse: sorted symbol-name postings, unchanged archive/sidecar preservation, tighter MCP freshness checks without file maps, and streamlined lookups',
			'Cached LOC semantics: missing snapshots seed on cached live fallback; invalid existing snapshots warn and scan without being rewritten',
			'Performance: parallel uncapped sorting, bounded per-file CLI streaming without a dedicated output thread, and shared/bounded pack fallback scoring',
		],
		content: `## What's New in v1.4.0\n\n- **Actionable CLI & MCP Failures**: CLI validation and runtime failures now add deterministic Hint lines for parse errors, invalid regexes, missing paths, invalid or missing arguments, unknown/ambiguous symbols, and missing, stale, or corrupt indexes. MCP tool errors carry structured _meta["ripseek/recovery"] metadata with category, parameter, suggestions, and next_call guidance where a follow-up tool call resolves the issue (such as index rebuilds). Unknown MCP tools return JSON-RPC invalid params with recovery data, and missing or invalid schema fields report unique missing_argument or invalid_argument recoveries when determinable.\n- **Opt-In Empty-Search Diagnostics**: CLI --explain-no-match (requires --json or --agent and conflicts with --loc) reports a completed zero-result search as one search_no_match JSON record, or an agent line prefixed with search_no_match and a tab. The record includes the base path, effective paths, search mode, literal or regex pattern mode, effective case sensitivity, active filters, and files scanned; matches, zero caps (max_results, max_count, max_tokens), and traversal/read failures do not emit the zero-result record. MCP search adds explain_no_match without requiring JSON output, returning the record as an extra text block and in structuredContent.\n- **Project Trees in map**: Text-mode map over a directory now prints Project files: followed by a sorted tree using box-drawing branches before a blank line and the Code structure: outline header. JSON output stays outline-only. --max-lines caps only outline entries, not the tree or headers; zero-entry limits still print the tree and header in text mode while JSON emits no records. Recognized built-ins and installed grammar packs are outlined, while unsupported text/config files (.toml, .json, .md, .astro) report unsupported with a line count and other extensions are skipped.\n- **Index Schema v2 & Reuse**: The rkyv index schema advances to version 2 with sorted symbol_ids_by_name postings for exact-name lookup, while graph, impact, and symbol lookups are streamlined. Incremental builds reuse unchanged archives and sidecars when candidate metadata matches, preserving bytes and mtimes. The warm MCP server validates sorted archive tables directly for freshness without building per-file path maps, falls back to a lazy map only for unsorted archives, and still checks additions, modifications, and deletions.\n- **Cached LOC Snapshot Fixes**: --loc-cached with a missing snapshot performs a live scan and seeds .ripseek/loc-v1.json so the next cached call hits it; an existing invalid snapshot emits a warning and live-scans without rewriting the file. Ordinary index builds never touch the LOC snapshot.\n- **Search Streaming & Parallel Sorting**: Uncapped sorted searches now use parallel workers; finite-capped sorted searches remain single-worker for consistent subset selection (including follow, symlink-root, and overlapping-root cases). Streaming CLI searches pass bounded per-file batches through a channel sized by clamped worker count and render on the main thread while workers run, with no dedicated consumer/output thread.\n- **Faster Pack & Recovery Metadata**: Pack shares per-file scanning and source reuse and bounds zero-index fallback seeds and signature candidates, replaying only when truncation could change the maximum lexical score so deterministic ranking is preserved. CLI parse failures preserve Clap usage on stderr with Hint lines, index --check/--stats keep their JSON result on stdout while putting the hint on stderr, and MCP sym returns close-name suggestions as successful recovery hints when available instead of an empty miss.\n`,
	},
	{
		slug: 'v1-3-0',
		version: 'v1.3.0',
		date: '2026-12-24',
		title: 'ripseek v1.3.0 — Native Grammar Packs, 10 Built-In Languages, Secure Self-Update & LOC Reports',
		description:
			'Adds 23 verified optional tree-sitter grammar packs, expands built-in parsing to ten language families (11 grammar variants), adds secure standalone binary self-updates, and repository LOC reports and snapshots.',
		highlights: [
			'Optional native grammar packs (ripseek lang): 23 pinned parsers with verified catalogs, offline add, user-scoped caches, and lazy loading',
			'Ten built-in language families / eleven tree-sitter variants: Go, C, Bash, Ruby, and PHP join Rust, Java, Python, TypeScript, and JavaScript',
			'ripseek update: standalone self-update from GitHub Releases with archive size and SHA-256 verification plus staged replacement and recovery',
			'Repository LOC reports (index --loc, -c --loc) with opt-in .ripseek/loc-v1.json snapshots and MCP index params',
			'Mobile website fixes, refined benchmark tabs, and refreshed release automation and dependencies',
		],
		content: `## What's New in v1.3.0\n\n- **Optional Native Grammar Packs (ripseek lang)**: Install 23 pinned tree-sitter grammar packs on demand from the official grammars-v1 release catalog: cpp, csharp, kotlin, swift, fish, html, css, json, yaml, toml, markdown, sql, xml, scala, groovy, clojure, dart, lua, zig, astro, vue, scss, and graphql. ripseek lang list reports built-ins and packs offline; install and update use HTTPS to fetch the official catalog and verify catalog identity/target, size, SHA-256, ABI, minimum ripseek version, and a sample parse before loading. Offline installation uses ripseek lang add with a trusted local catalog. Packs live in a user-scoped cache (RIPSEEK_GRAMMAR_DIR override), load lazily for AST tools, and refresh on each MCP request.\n- **Ten Built-In Language Families**: Go, C, Bash, Ruby, and PHP join Rust, Java, Python, TypeScript/TSX, and JavaScript/JSX in the built-in tree-sitter registry (eleven grammar variants), so map, sym, search --shape, index/impact/pack, and edit syntax checks work with no downloads. Normal search, read, diff, blame, report, and err remain local-first and offline by default.\n- **Secure Standalone Self-Update**: ripseek update checks the latest stable GitHub Release over HTTPS; --check reports versions without downloading and --force permits a same-version reinstall. The updater downloads the matching platform archive, checks its size and SHA-256 digest when GitHub provides one, validates the extracted executable, stages it beside the running binary, and replaces it with an atomic Unix rename or a Windows backup/recovery helper. It never downgrades, and update is CLI-only.\n- **Repository LOC Reports & Snapshots**: ripseek index --loc and ripseek -c PATTERN --loc report files, code, blank, and total physical lines by extension. --loc-refresh saves .ripseek/loc-v1.json and --loc-cached reads that snapshot with a live-scan fallback; ordinary index builds leave it untouched. The MCP index tool exposes loc, loc_cached, and loc_refresh parameters while keeping the tool count at 13.\n- **Site, CI, and Maintenance**: Fixed mobile download and release navigation, refined benchmark platform tabs and installers, documented MCP setup in the README, refreshed dependency and CI baselines, and modularized release validation scripts.\n`,
	},
	{
		slug: 'v1-2-2',
		version: 'v1.2.2',
		date: '2026-12-23',
		title: 'ripseek v1.2.2 — Automated Scoop & Homebrew Releases, 3-Platform Builds & Faster Reads',
		description:
			'Automates Scoop manifest and Homebrew tap updates on every tagged release, supports Windows x86_64, macOS Apple Silicon, and Linux x86_64 only, skips hashing on session-free reads, and streamlines release builds and CI.',
		highlights: [
			'Automated Scoop manifest and Homebrew formula generation from release archive checksums',
			'Generated manifests committed to master and Formula/ripseek.rb pushed to vinit-s-shinde/homebrew-tap',
			'Three supported targets: Windows x86_64, macOS Apple Silicon, and Linux x86_64 (Intel macOS removed)',
			'read skips content hashing when no session is active',
			'Smaller panic = "abort" release binaries and faster Swatinem/rust-cache CI',
		],
		content: `## What's New in v1.2.2\n\n- **Automated Scoop & Homebrew Releases**: Tagged releases now package ripseek-windows-x86_64.zip, ripseek-aarch64-apple-darwin.tar.gz, and ripseek-x86_64-unknown-linux-gnu.tar.gz alongside the raw binaries, render packaging/scoop/ripseek.json and packaging/homebrew/ripseek.rb from artifact checksums, commit the manifests back to master with [skip ci], and push Formula/ripseek.rb to vinit-s-shinde/homebrew-tap when TAP_GITHUB_TOKEN (or GH_PAT) is configured.\n- **Install with Scoop & Homebrew**: Windows users can run scoop install https://raw.githubusercontent.com/vinit-s-shinde/ripseek/master/packaging/scoop/ripseek.json; macOS Apple Silicon and Linux x86_64 users can run brew install vinit-s-shinde/tap/ripseek. The Homebrew formula covers only macOS arm64 and Linux x86_64.\n- **Three Supported Targets**: Windows x86_64, macOS Apple Silicon (aarch64-apple-darwin), and Linux x86_64 are the supported release builds. Intel macOS was removed from the release workflow, Homebrew formula, and cargo-binstall overrides.\n- **Session-Free Read Fast Path**: ripseek read skips content hashing when no read session is active, preserving delta-session behavior while cutting overhead from ordinary reads.\n- **Faster CI & Smaller Binaries**: Release builds set panic = "abort" to reduce binary size, CI uses Swatinem/rust-cache, and crates.io publishing uses --no-verify after the build and test jobs pass.\n`,
	},
	{
		slug: 'v1-2-1',
		version: 'v1.2.1',
		date: '2026-12-22',
		title: 'ripseek v1.2.1 — Faster Unindexed sym & Automated Releases',
		description:
			'Parallelizes unindexed sym directory lookup and automates version propagation from Cargo.toml to the website, crates.io Trusted Publishing, MCP Registry updates, and GitHub Releases.',
		highlights: [
			'Parallel unindexed sym lookup across directories for faster fallback and multi-path searches',
			'Cargo.toml is the single source of truth; the website reads the current version at build time',
			'scripts/version.py provides show/sync/check/bump with tag and release-note validation',
			'Automated crates.io and MCP Registry publishing on v* tags with idempotent checks',
			'Cleaner crates.io package via a Cargo.toml include whitelist',
		],
		content: `## What's New in v1.2.1\n\n- **Faster Unindexed sym**: Unindexed directory lookup in sym now runs in parallel, speeding up fallback scans and multi-path symbol lookups.\n- **Automated Version Propagation**: Cargo.toml [package].version is now the single source of truth; the website reads it at build time and scripts/version.py syncs server.json and validates tags and release notes.\n- **Automated Publishing**: Pushing a v* tag now validates metadata, builds all three platforms, publishes to crates.io via Trusted Publishing (or CARGO_REGISTRY_TOKEN) with duplicate-safe checks, updates the Official MCP Registry, and creates the GitHub Release.\n- **Cleaner Crate Packaging**: Added a [package] include whitelist so crates.io only receives source, tests, benches, and docs instead of workspace state or site assets.\n`,
	},
	{
		slug: 'v1-2-0',
		version: 'v1.2.0',
		date: '2026-12-22',
		title: 'ripseek v1.2.0 — Fast Indexed Map, Changed-Impact Tests, Batch sym & Zero-Index Pack',
		description:
			'Uses index.meta as a per-file symbol cache for fast indexed map, adds changed-impact analysis and ripseek test, batch sym lookup with suggestions, grep-style -n/-A/-B flags, zero-index pack fallback, and safer report guidance.',
		highlights: [
			'Fast indexed map: single parallel walk with index.meta per-file symbol cache (byte-identical output)',
			'Changed-impact analysis (impact --changed) and ripseek test for change-linked Rust test selection',
			'Batch sym lookup with --path, JSONL records, and close-name suggestions on indexed misses',
			'Grep-compatible -n/--line-number, -A/--after-context, and -B/--before-context search flags',
			'Zero-index pack fallback using disk Tree-sitter symbols and keyword scoring',
			'Expanded cross-platform benchmark suite and per-OS website benchmark tabs',
		],
		content: `## What's New in v1.2.0\n\n- **Fast Indexed map**: Indexed map now uses a single parallel walk and per-file symbol cache backed by index.meta, avoiding full tree-sitter reparsing for fresh indexed files while preserving byte-identical output.\n- **Changed Impact & ripseek test**: impact --changed (and --staged) analyzes symbols touched by the current git diff, and ripseek test selects or runs linked Rust test targets with --dry-run and --json support.\n- **Batch sym & Suggestions**: sym accepts multiple names in one traversal, supports --path, emits JSONL symbol records, and returns up to three close name suggestions for indexed misses; path-like trailing arguments are treated as PATH.\n- **Grep-style Flags**: -n/--line-number is accepted as a no-op, while -A/--after-context and -B/--before-context select context independently of -C/--context.\n- **Zero-Index pack Fallback**: pack now works without .ripseek/index.bin by scoring Tree-sitter symbols and file-path keywords from disk, while using the graph-aware path when a fresh index exists.\n- **Report & Benchmark Updates**: report surfaces safe issue guidance for agents, and the benchmark suite now covers index reuse, indexed tools, impact, pack, delta reads, edits, and MCP across per-OS website tabs.\n`,
	},
	{
		slug: 'v1-1-1',
		version: 'v1.1.1',
		date: '2026-12-21',
		title: 'ripseek v1.1.1 — Index Reuse, MCP Prewarm, Balanced Maps & setup --mcp',
		description:
			'Reuses fresh .ripseek/index.bin indexes automatically in sym, map, search --shape, and edit; caps cross-file edge fanout; eliminates MCP first-call cold start; adds map --max-per-file and setup --mcp; and publishes to the Official MCP Registry.',
		highlights: [
			'Automatic index reuse in sym, map, search --shape, and edit (with non-blocking public-API caller warnings)',
			'Bounded cross-file edge fanout (MAX_CROSS_FILE_FANOUT = 32), parallel rayon indexing, and index.stamp/index.meta sidecars',
			'MCP CPU-bridge prewarm + inline fast paths for tiny calls (eliminates ~2.7 s cold first tool call)',
			'map --max-per-file <N> / --max-symbols-per-file for balanced outlines across large repos',
			'setup --mcp opt-in MCP host config registration (.mcp.json, OpenCode, Claude Code)',
			'Published to crates.io and Official MCP Registry (io.github.vinit-s-shinde/ripseek)',
		],
		content: `## What's New in v1.1.1\n\n- **Automatic Index Reuse (#16)**: sym, map, search --shape, and edit now reuse a fresh .ripseek/index.bin (including the shared MCP warm cache) with silent fallback to disk when missing, stale, or corrupt. edit also prints a non-blocking warning when a change intersects a public API symbol with callers.\n- **Faster, Leaner Indexing (#20)**: Caps cross-file edge fanout for high-fanout generic names (MAX_CROSS_FILE_FANOUT = 32; same-file and imported-file edges remain linked), parallelizes builds with rayon and per-worker parsers, adds best-effort .ripseek/index.stamp and .ripseek/index.meta sidecars for metadata-first freshness checks, expands hard-skip directories, and adds TTY-only progress.\n- **MCP Cold-Start Fix (#18)**: Pre-warms the rayon CPU bridge asynchronously on startup and routes tiny MCP calls (memory, report, single-file sym, warm impact) inline.\n- **Balanced Outlines (#21)**: Added map --max-per-file <N> (alias --max-symbols-per-file, default 0 = unlimited; exposed over MCP as map.max_per_file). Text mode prints ... (+M more) when truncated, JSON adds symbols_total and symbols_omitted, and single-file mapping remains unlimited.\n- **Opt-In MCP Setup (#17)**: Added ripseek setup --mcp to safely register serve --mcp in .mcp.json, existing opencode.json, and existing global Claude Code / OpenCode configs while preserving unrelated keys and skipping malformed JSON.\n- **Official MCP Registry**: Added server.json and visible mcp-name: io.github.vinit-s-shinde/ripseek marker in README.md.\n`,
	},
	{
		slug: 'v1-1-0',
		version: 'v1.1.0',
		date: '2026-12-20',
		title: 'ripseek v1.1.0 — Warm MCP Server, Call-Graph Index & Safe Edits',
		description:
			'Adds a warm native stdio MCP server (13 tools), call-graph impact/pack analysis, delta read sessions, scoped memory facts, automatic edit checkpoints + undo, pre/post edit hooks, git diff/blame, and offline bug-report drafts alongside ripseek setup auto-configuration.',
		highlights: [
			'Warm MCP server (serve --mcp): 13 typed tools over stdio JSON-RPC with workspace confinement and lazy index cache',
			'Call-graph index/impact/pack: incremental SHA-256 rkyv + memmap2 CSR index, Heat Kernel blast radius, QUBO context packing',
			'Delta read sessions & scoped memory facts: --session/--delta unchanged stubs, ripseek memory add/list/check',
			'Safe edits: automatic .ripseek/undo/ checkpoints, ripseek undo, .ripseek/hooks.json pre/post gates',
			'Git context & reporting: ripseek diff, ripseek blame, ripseek report offline drafts',
			'Multi-path search, sym, --shape/--dedup, and ripseek setup auto-agent configuration',
		],
		content: `## What's New in v1.1.0\n\n- **Warm Native MCP Server (serve --mcp)**: 13 typed tools (search, read, map, sym, edit, impact, pack, index, diff, blame, memory, report, undo) over newline-delimited JSON-RPC stdio via rmcp, with workspace path confinement, tool-level error split, and a lazy validated .ripseek/index.bin cache. err and setup remain CLI-only.\n- **Call-Graph Index, Blast Radius & Context Packing (index, impact, pack)**: Incremental SHA-256 rkyv + memmap2 CSR index at .ripseek/index.bin, Heat Kernel (hk-relax) caller/callee/test/contract analysis, and QUBO/greedy/2-opt token-budgeted context packing.\n- **Delta Read Sessions & Scoped Memory Facts**: ripseek read --session/--delta emits unchanged stubs for repeated reads; ripseek memory add/list/check records scoped repository facts under .ripseek/facts.json.\n- **Safe Edits: Automatic Checkpoints & Undo**: ripseek edit now saves an undo checkpoint under .ripseek/undo/ before writing, ripseek undo restores checkpoints, and .ripseek/hooks.json pre/post gates run with optional --rollback-on-hook-fail.\n- **Git Context & Reporting**: ripseek diff and ripseek blame provide compact git views; ripseek report prepares offline redacted bug drafts (never auto-posted).\n- **Search & Symbol Improvements**: Multi-path search, ripseek sym exact symbol lookup, search --shape symbol framing, and search --dedup noise collapsing.\n- **AI Agent Auto-Setup**: ripseek setup installs instructions into ~/.claude/CLAUDE.md, ~/.config/opencode/AGENTS.md, ~/.gemini/GEMINI.md, and ~/.codex/AGENTS.md (or ./AGENTS.md with --project), wrapping them in <!-- ripseek:start --> / <!-- ripseek:end --> markers for idempotent updates.\n`,
	},
	{
		slug: 'v1-0-1',
		version: 'v1.0.1',
		date: '2026-12-17',
		title: 'ripseek v1.0.1 — AI Agent Auto-Setup & Zero-Build Installers',
		description:
			'Adds the ripseek setup subcommand to safely configure Claude Code, OpenCode, Gemini CLI, and Codex, plus one-line Windows/macOS/Linux binary installers, cargo-binstall metadata, and Linux release builds.',
		highlights: [
			'ripseek setup: idempotent, atomic configuration for installed AI coding agents (--global, --project, --dry-run)',
			'Zero-dependency installers: install.ps1 (Windows) and install.sh (macOS/Linux)',
			'Prebuilt GitHub Release binaries across Windows, macOS, and Linux + cargo-binstall support',
			'Winget package manifest submitted for native Windows installation',
		],
		content: `## What's New in v1.0.1\n\n- **AI Agent Auto-Setup (setup)**: Detects installed AI coding agent directories (~/.claude, ~/.config/opencode, ~/.gemini, ~/.codex) or updates ./AGENTS.md with --project. Uses <!-- ripseek:start --> / <!-- ripseek:end --> markers and atomic temp-file writes so existing user rules stay untouched, with --dry-run preview support.\n- **One-Line Installers**: Added install.ps1 for Windows PowerShell and install.sh for macOS/Linux so users get the prebuilt binary directly with zero C compiler or Visual Studio Build Tools.\n- **cargo-binstall & Linux Release Artifact**: Added [package.metadata.binstall] in Cargo.toml and added build-linux to .github/workflows/release.yml alongside Windows and macOS.\n- **Winget Manifest**: Added packaging/winget/ templates for VinitShinde.ripseek.\n`,
	},
	{
		slug: 'v1-0-0',
		version: 'v1.0.0',
		date: '2026-12-16',
		title: 'ripseek v1.0.0 — 5-in-1 AI Coding Toolkit',
		description:
			'Adds tree-sitter AST structure mapping (map), batch multi-file reading (read), atomic JSON editing (edit), and compiler error condensing (err) alongside ripseek search.',
		highlights: [
			'ripseek map: tree-sitter outlines for Rust, Java, Python, TypeScript, and JavaScript',
			'ripseek read: zero-allocation memchr line-range reader',
			'ripseek edit: atomic JSON search-and-replace + tree-sitter syntax verification',
			'ripseek err: strips ANSI/progress noise and deduplicates compiler errors',
		],
		content: `## What's New in v1.0.0\n\n- **AST Structure Map (map)**: Parses Rust, Java, Python, TypeScript, and JavaScript with tree-sitter in parallel, stripping function bodies and keeping imports, classes, structs, traits, and signatures.\n- **Batch Line Reader (read)**: Reads multiple files and 1-indexed line slices in a single 10.23 ms invocation on the mixed benchmark corpus using memory-mapped reads and line-range output.\n- **Atomic Batch Edit (edit)**: Validates unique search matches across all files before writing, commits atomically via temp file + rename, and runs a tree-sitter syntax check.\n- **Error Condenser (err)**: Wraps cargo, mvn, gradle, or npm, strips ANSI noise, and outputs deduplicated actionable errors with 2 lines of context.\n- **Hybrid Release Profile**: Compiles ripseek at opt-level = 3 for maximum search speed while keeping tree-sitter grammar crates compact with opt-level = "z".\n`,
	},
	{
		slug: 'v0-1-0',
		version: 'v0.1.0',
		date: '2026-12-14',
		title: 'ripseek v0.1.0 — Multi-Core Search & Benchmarks',
		description:
			'Initial modular Rust CLI with parallel ignore traversal, memchr SIMD literal matching, automatic memmap2 above 64 KiB, and the original 100k-file Windows & macOS benchmarks.',
		highlights: [
			'Parallel .gitignore-aware traversal across all CPU cores',
			'Built-in --agent (-a) compact output, --max-tokens budget, and --outline',
			'Historical 100,000+ file Windows & macOS GitHub Actions benchmarks',
		],
		content: `## Highlights in v0.1.0\n\n- **Multi-Core Engine**: Parallel directory traversal via ignore::WalkBuilder, memchr SIMD literal matching, and automatic memmap2 above 64 KiB.\n- **Agent Mode (-a)**: Outputs compact filepath:line:trimmed_code lines capped at 100 results by default, with match-centered truncation for long/minified lines.\n- **Historical Benchmarks**: The original 100,000-file corpus measured 3,028 ms vs 45,237 ms findstr (14.9x faster) for a full count on Windows, and 11.82 ms in agent mode. These older runs used a different corpus and are kept for historical reference only; see BENCHMARKS.md for the current mixed-corpus methodology.\n`,
	},
];
