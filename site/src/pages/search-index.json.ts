import { getCollection } from 'astro:content';
import type { APIRoute } from 'astro';
import { APP_VERSION_TAG } from '~/data/version';

interface SearchEntry {
	title: string;
	section?: string;
	url: string;
	category: 'Docs' | 'Page';
	excerpt: string;
	body: string;
}

function slugifyHeading(text: string): string {
	return text
		.toLowerCase()
		.replace(/[`*_~()[\]{}!?:;.,'"/\\]/g, '')
		.trim()
		.replace(/\s+/g, '-');
}

function stripMarkdown(raw: string): string {
	return raw
		.replace(/^import\s+.*$/gm, '')
		.replace(/^export\s+.*$/gm, '')
		.replace(/<[^>]+>/g, ' ')
		.replace(/```[\s\S]*?```/g, ' ')
		.replace(/`([^`]+)`/g, '$1')
		.replace(/!\[[^\]]*\]\([^)]*\)/g, '')
		.replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
		.replace(/[#*_~>|]/g, ' ')
		.replace(/\s+/g, ' ')
		.trim();
}

function extractSections(
	rawBody: string | undefined,
	baseUrl: string,
	pageTitle: string,
	category: SearchEntry['category'],
): SearchEntry[] {
	if (!rawBody) return [];
	const lines = rawBody.split(/\r?\n/);
	const entries: SearchEntry[] = [];
	let currentHeading = '';
	let currentAnchor = '';
	let buffer: string[] = [];

	const flush = () => {
		const text = stripMarkdown(buffer.join(' '));
		if (!text && !currentHeading) return;
		entries.push({
			title: currentHeading ? `${pageTitle} — ${currentHeading}` : pageTitle,
			section: currentHeading || undefined,
			url: currentAnchor ? `${baseUrl}#${currentAnchor}` : baseUrl,
			category,
			excerpt: text.slice(0, 150) + (text.length > 150 ? '…' : ''),
			body: `${currentHeading} ${text}`.trim(),
		});
		buffer = [];
	};

	for (const line of lines) {
		const headingMatch = line.match(/^(#{2,3})\s+(.+)$/);
		if (headingMatch) {
			flush();
			currentHeading = stripMarkdown(headingMatch[2]);
			currentAnchor = slugifyHeading(currentHeading);
		} else {
			buffer.push(line);
		}
	}
	flush();

	return entries;
}

export const GET: APIRoute = async () => {
	const entries: SearchEntry[] = [
		{
			title: 'ripseek Home',
			url: '/',
			category: 'Page',
			excerpt:
				'Sub-second code search and warm MCP server for AI & devs: search, map, sym, index, impact, pack, read, edit, undo, memory, diff, blame, err, report, setup.',
			body: 'ripseek multi-core Rust CLI MCP server code search AI coding agents toolkit search shape dedup map sym index impact pack read delta skip limit lines edit undo hooks memory diff blame err report setup startup memory benchmarks grep ripgrep findstr measured 9.28 ms',
		},
		{
			title: 'Download',
			url: '/download/',
			category: 'Page',
			excerpt: `Download ripseek ${APP_VERSION_TAG} prebuilt binaries for Windows, macOS, and Linux, or install with the one-line script or Cargo — plus setup steps for PATH, AI agents, MCP, and the project index.`,
			body: `ripseek download install ${APP_VERSION_TAG} Windows macOS Linux ripseek.exe ripseek-macos ripseek-linux PowerShell irm install.ps1 curl install.sh cargo binstall cargo install PATH ripseek setup --global --project --mcp dry-run Official MCP Registry io.github.vinit-s-shinde/ripseek ripseek index . impact pack map sym`,
		},
		{
			title: 'Benchmarks',
			url: '/benchmarks/',
			category: 'Page',
			excerpt:
				'Mixed-corpus benchmarks on Windows against findstr, PowerShell, and grep — startup, search, map, and batch read, with macOS and Linux CI pending and legacy 100k-file results clearly labeled.',
			body: 'ripseek benchmarks Windows macOS Linux findstr PowerShell grep startup RAM memory 9.28 ms 133.07 ms 1,931 files 1.4 million lines tree-sitter map read 10.23 ms legacy 100k historical',
		},
	];

	const docs = await getCollection('docs');
	for (const doc of docs) {
		const cleanSlug = doc.id.replace(/\/index$/, '').replace(/^index$/, '');
		const url = cleanSlug ? `/${cleanSlug}/` : '/docs/';
		const category: SearchEntry['category'] = 'Docs';
		const title = doc.data.title;
		const description = doc.data.description ?? '';

		entries.push({
			title,
			url,
			category,
			excerpt: description,
			body: `${title} ${description} ${stripMarkdown(doc.body ?? '')}`,
		});

		entries.push(...extractSections(doc.body, url, title, category));
	}

	return new Response(JSON.stringify(entries), {
		headers: {
			'Content-Type': 'application/json; charset=utf-8',
		},
	});
};
