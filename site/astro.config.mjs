// @ts-check

import mdx from '@astrojs/mdx';
import sitemap from '@astrojs/sitemap';
import tailwind from '@astrojs/tailwind';
import { defineConfig } from 'astro/config';
import astroExpressiveCode from 'astro-expressive-code';
import icon from 'astro-icon';
import { readFileSync } from 'node:fs';
import houston from './houston.theme.json';
import starlight from '@astrojs/starlight';

function readCargoVersion() {
	const cargoToml = readFileSync(new URL('../Cargo.toml', import.meta.url), 'utf8');
	let inPackage = false;
	for (const line of cargoToml.split(/\r?\n/)) {
		const trimmed = line.trim();
		if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
			inPackage = trimmed === '[package]';
			continue;
		}
		if (!inPackage) continue;
		const match = trimmed.match(/^version\s*=\s*"([^"]+)"/);
		if (match) return match[1];
	}
	throw new Error('Unable to read [package].version from Cargo.toml');
}

const appVersion = readCargoVersion();

// https://astro.build/config
export default defineConfig({
	site: 'https://ripseek.netlify.app',
	output: 'static',
	compressHTML: true,
	prefetch: true,
	integrations: [
		tailwind({ applyBaseStyles: false }),
		astroExpressiveCode({
			themes: [houston],
			shiki: { engine: 'javascript' },
			styleOverrides: {
				borderRadius: '0.375rem',
				borderColor: 'rgb(84 88 100)',
			},
			defaultProps: {
				overridesByLang: {
					'bash,sh,shell': {
						frame: 'none',
					},
				},
			},
		}),
		icon({
			svgoOptions: {
				plugins: [
					{ name: 'preset-default' },
					{
						name: 'prefixIds',
						// Ensure IDs used in SVGs are unique to avoid clashes between inline SVGs.
						params: { prefix: () => Math.round(Math.random() * 1_000_000_000).toString(36) },
					},
				],
			},
		}),
		mdx({ optimize: true }),
		sitemap(),
		starlight({
			title: 'ripseek',
			description:
				'Multi-core Rust code search CLI and warm stdio MCP server: search, map, sym, index, impact, pack, read, edit, undo, memory, diff, blame, err, report, and setup.',
			logo: {
				dark: './src/assets/ripseek-white-full.svg',
				light: './src/assets/ripseek-black-full.svg',
				replacesTitle: true,
			},
			social: [
				{
					icon: 'github',
					label: 'GitHub',
					href: 'https://github.com/vinit-s-shinde/ripseek',
				},
			],
			customCss: ['./src/styles/fonts.css', './src/styles/starlight.css'],
			components: {
				Header: './src/components/starlight/Header.astro',
				ThemeSelect: './src/components/starlight/ThemeSelect.astro',
				ThemeProvider: './src/components/starlight/ThemeProvider.astro',
			},
			tableOfContents: {
				minHeadingLevel: 2,
				maxHeadingLevel: 3,
			},
			editLink: {
				baseUrl: 'https://github.com/vinit-s-shinde/ripseek/edit/master/site/',
			},
			lastUpdated: true,
			sidebar: [
				{
					label: 'Getting Started',
					items: [
						{ label: 'Overview & Quick Start', slug: 'docs' },
						{ label: 'Installation & Platform Setup', slug: 'docs/installation' },
						{ label: 'How It Works', slug: 'docs/how-it-works' },
						{ label: 'Design Decisions', slug: 'docs/design-decisions' },
					],
				},
				{
					label: 'Commands',
					items: [
						{ label: 'search', slug: 'docs/commands/search' },
						{ label: 'map & sym', slug: 'docs/commands/map' },
						{ label: 'read', slug: 'docs/commands/read' },
						{ label: 'edit & undo', slug: 'docs/commands/edit' },
						{ label: 'index, impact & pack', slug: 'docs/commands' },
						{ label: 'err, diff & blame', slug: 'docs/commands/err-and-git' },
						{ label: 'memory, setup & report', slug: 'docs/commands/memory-setup-report' },
						{ label: 'update', slug: 'docs/commands/update' },
						{ label: 'serve --mcp', slug: 'docs/commands/mcp' },
					],
				},
				{
					label: 'Guides',
					items: [
						{ label: 'Recipes & Workflows', slug: 'docs/recipes' },
						{ label: 'AI Agent Integration', slug: 'docs/ai-agents' },
						{ label: 'Comparison & When to Use ripseek', slug: 'docs/comparison' },
						{ label: 'Troubleshooting & FAQ', slug: 'docs/troubleshooting' },
					],
				},
				{
					label: 'Reference',
					items: [
						{ label: 'CLI Reference (Cheat Sheet)', slug: 'docs/cli-reference' },
						{ label: 'Workspace State (.ripseek/)', slug: 'docs/workspace-state' },
						{ label: 'Supported Languages & Symbol Maps', slug: 'docs/languages' },
						{ label: 'JSON Output & Tooling Schemas', slug: 'docs/json-schemas' },
						{ label: 'Benchmarks', link: '/benchmarks/' },
					],
				},
				{
					label: 'Project',
					items: [
						{ label: 'Security & Trust Model', slug: 'docs/security' },
						{ label: 'Contributing & Development', slug: 'docs/contributing' },
						{ label: 'Releases & Changelog', slug: 'docs/releases' },
						{ label: 'Project Status & Roadmap', slug: 'docs/status' },
					],
				},
			],
			disable404Route: true,
		}),
	],
	vite: {
		define: {
			__APP_VERSION__: JSON.stringify(appVersion),
		},
		build: {
			rollupOptions: {
				onwarn(warning, warn) {
					if (
						warning.code === 'MODULE_LEVEL_DIRECTIVE' &&
						warning.id?.includes('hast-util-select')
					) {
						return;
					}
					warn(warning);
				},
			},
		},
		ssr: {
			noExternal: ['smartypants'],
		},
		optimizeDeps: {
			include: [
				'@preact/signals-core',
				'astro-icon > @iconify/utils > debug',
				'astro-expressive-code/components',
				'astro-expressive-code>hast-util-select',
				'astro-expressive-code>unist-util-visit',
				'astro-expressive-code>hastscript',
				'astro-expressive-code>hast-util-to-string',
				'astro-expressive-code>@expressive-code/core>postcss',
				'astro-expressive-code>@expressive-code/core>postcss-nested',
			],
		},
	},
	experimental: {
		contentIntellisense: true,
	},
});
