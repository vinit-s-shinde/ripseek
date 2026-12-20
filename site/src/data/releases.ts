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
