// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import starlightLinksValidator from 'starlight-links-validator';
import { readFile, writeFile } from 'node:fs/promises';
import { moved, split, v8 } from './redirects.mjs';

// The site's path: GitHub Pages' project path; DOCS_BASE overrides it (a preview elsewhere).
const base = process.env.DOCS_BASE ?? '/QSMxT';

// Every old page URL redirects to where its content is now (see redirects.mjs).
const redirects = Object.fromEntries([
	...Object.entries(moved).map(([from, { to }]) => [from, base + to]),
	...v8.map((from) => [from, `${base}/v8${from}`]),
]);

// The script a page runs to send a link to one of its old headings on to the page that heading
// moved to. `fallback` is where to go when the hash is not in `anchors` (null: stay).
function hashForwarder(anchors, fallback) {
	const map = Object.fromEntries(Object.entries(anchors).map(([a, to]) => [a, base + to]));
	return (
		`(function(){var m=${JSON.stringify(map)},f=${JSON.stringify(fallback)},h=location.hash.slice(1);` +
		'try{h=decodeURIComponent(h)}catch(e){}' +
		'var t=m[h]||(f&&f+location.hash);if(t)location.replace(t);})();'
	);
}

// Astro's redirect pages are a bare meta refresh, which drops the `#heading` of the link. Give
// each one a script that keeps it, and follows a heading that moved to another page.
const redirectAnchors = {
	name: 'qsmxt-redirect-anchors',
	hooks: {
		'astro:build:done': async ({ dir }) => {
			const pages = [
				...Object.entries(moved).map(([from, { to, anchors }]) => [from, hashForwarder(anchors, base + to)]),
				...v8.map((from) => [from, hashForwarder({}, `${base}/v8${from}`)]),
			];
			for (const [from, script] of pages) {
				const file = new URL(`.${from.replace(/\/?$/, '/')}index.html`, dir);
				const html = await readFile(file, 'utf8');
				if (!html.includes('http-equiv="refresh"') || !html.includes('<title>')) {
					throw new Error(`${from} is not a redirect page Astro writes`);
				}
				await writeFile(file, html.replace('<title>', `<script>${script}</script><title>`));
			}
		},
	},
};

// https://astro.build/config
export default defineConfig({
	// GitHub Pages project site for QSMxT/QSMxT. Override `site`/`base` here if a
	// custom domain (e.g. qsmxt.org) is configured.
	site: 'https://qsmxt.github.io',
	base,
	redirects,
	integrations: [
		redirectAnchors,
		starlight({
			title: 'QSMxT',
			description:
				'A fast, BIDS-native Quantitative Susceptibility Mapping pipeline and interactive TUI, built in Rust.',
			logo: {
				src: './src/assets/logo.svg',
				replacesTitle: false,
			},
			favicon: '/favicon.svg',
			customCss: ['./src/styles/theme.css'],
			// Cross-project "ecosystem bar" shared across all QSM sites
			// (canonical source: QSMxT/qsmxt.github.io → qsm-nav.js).
			head: [
				...Object.entries(split).map(([page, { anchors }]) => ({
					tag: 'script',
					content: `if(location.pathname===${JSON.stringify(base + page)})${hashForwarder(anchors, null)}`,
				})),
				// Actually load Inter + JetBrains Mono (the theme only *names* them);
				// without this, Starlight falls back to a system font and looks unlike
				// the rest of the QSM family.
				{ tag: 'link', attrs: { rel: 'preconnect', href: 'https://fonts.googleapis.com' } },
				{ tag: 'link', attrs: { rel: 'preconnect', href: 'https://fonts.gstatic.com', crossorigin: true } },
				{
					tag: 'link',
					attrs: {
						rel: 'stylesheet',
						href: 'https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&family=JetBrains+Mono:wght@400;500&display=swap',
					},
				},
				{
					// Dark-first, to match the rest of the QSM family (users can still toggle).
					tag: 'script',
					content:
						"(function(){try{if(!localStorage.getItem('starlight-theme')){" +
						"localStorage.setItem('starlight-theme','dark');" +
						"document.documentElement.dataset.theme='dark';}}catch(e){" +
						"document.documentElement.dataset.theme='dark';}})();",
				},
				{
					// Preselect the install tab (syncKey "os") matching the visitor's OS. Starlight
					// restores synced tabs from this localStorage key, by label, while the page parses,
					// so seeding it here avoids a flash of the wrong command. A tab the visitor picked
					// is kept; a value that names no tab (an old label) is replaced.
					tag: 'script',
					content:
						"(function(){try{var k='starlight-synced-tabs__os',v=localStorage.getItem(k);" +
						"if(v==='Windows'||v==='macOS / Linux')return;" +
						"var d=navigator.userAgentData,p=(d&&d.platform)||navigator.userAgent||'';" +
						"localStorage.setItem(k,/windows/i.test(p)?'Windows':'macOS / Linux');}catch(e){}})();",
				},
				{
					tag: 'script',
					content:
						"(function(){var hosted='https://qsmxt.github.io/qsm-nav.js';" +
						"var local=location.hostname==='localhost'||location.hostname==='127.0.0.1';" +
						"function load(src,onfail){var s=document.createElement('script');" +
						"s.src=src;s.dataset.current='xt';s.onerror=onfail||null;" +
						"document.head.appendChild(s);}" +
						// Locally, prefer a checked-out copy of the bar so it can be edited
						// alongside the site — but fall back to the hosted one when there
						// isn't one, so dev doesn't render a headerless dead strip.
						"if(local){load('/qsm-nav.js',function(){load(hosted);});}" +
						"else{load(hosted);}})();",
				},
			],
			social: [
				{ icon: 'github', label: 'GitHub', href: 'https://github.com/QSMxT/QSMxT' },
			],
			editLink: {
				baseUrl: 'https://github.com/QSMxT/QSMxT/edit/main/docs/',
			},
			lastUpdated: true,
			plugins: [
				// Fails the build on a broken internal link or #heading. The 8.x site is copied
				// into dist/v8 after this build (legacy/build.sh), and the browser QSMxT into dist/app
				// (docs.yml), so links into them can't be checked.
				// (A preview under another path skips it: the pages' links name /QSMxT.)
				...(process.env.DOCS_BASE ? [] : [starlightLinksValidator({ exclude: [`${base}/v8/`, `${base}/v8/**`, `${base}/app/`, `${base}/app/**`] })]),
			],
			sidebar: [
				{
					label: 'Get started',
					items: [
						{ label: 'Home', link: '/' },
						{ label: 'Install', slug: 'start/install' },
						{ label: 'Quick start', slug: 'start/quick-start' },
					],
				},
				{
					label: 'Guides',
					items: [
						{ label: 'Convert DICOM to BIDS', slug: 'how-to/convert-dicom' },
						{ label: 'Run QSMxT on your data', slug: 'how-to/run-qsm' },
						{ label: 'Look at your results', slug: 'how-to/results' },
						{ label: 'Save and reuse pipelines', slug: 'how-to/save-pipelines' },
						{ label: 'Compare pipelines side by side', slug: 'how-to/compare-pipelines' },
						{ label: 'Sweep settings', slug: 'how-to/sweep' },
						{ label: 'Export results as DICOM', slug: 'how-to/export-dicom' },
						{ label: 'Run on a cluster', slug: 'how-to/slurm' },
						{ label: 'Use QSMxT in your browser', slug: 'how-to/browser' },
						{ label: 'Run QSMxT web as a service', slug: 'how-to/web' },
						{ label: 'Update QSMxT', slug: 'how-to/update' },
						{ label: 'Cite QSMxT and write the methods', slug: 'how-to/cite' },
					],
				},
				{
					label: 'Your data',
					items: [
						{ label: 'Overview', slug: 'data' },
						{ label: 'GE and real/imaginary data', slug: 'data/ge-real-imaginary' },
						{ label: 'Uncombined coil data', slug: 'data/uncombined-coils' },
						{ label: 'Oblique slices', slug: 'data/oblique' },
						{ label: '2D acquisitions and slice gaps', slug: 'data/2d-slice-gaps' },
						{ label: 'Single-echo data', slug: 'data/single-echo' },
						{ label: 'Bipolar readouts', slug: 'data/bipolar' },
						{ label: '7 T and low field', slug: 'data/field-strength' },
						{ label: 'Rodent and other non-human data', slug: 'data/non-human' },
						{ label: 'Source separation and MESE', slug: 'data/source-separation' },
						{ label: 'Multiple head orientations', slug: 'data/multi-orientation' },
						{ label: 'Non-BIDS or partial data', slug: 'data/non-bids' },
					],
				},
				{
					label: 'Reference',
					items: [
						{ label: 'Settings', slug: 'reference/configuration' },
						{ label: 'Command line', slug: 'reference/cli' },
						{ label: 'Methods index', slug: 'reference/methods' },
						{ label: 'Mask recipes', slug: 'reference/masking' },
						{ label: 'Input data layout', slug: 'reference/inputs' },
						{ label: 'Output files', slug: 'reference/outputs' },
						{ label: 'Sweep files', slug: 'reference/sweep-file' },
						{ label: 'Source separation', slug: 'reference/source-separation' },
						{ label: 'Multi-orientation', slug: 'reference/multi-orientation' },
						{
							label: 'Toolbox pipelines',
							// The overview and one page per pipeline (each page's `sidebar.order`).
							items: [{ autogenerate: { directory: 'toolbox-pipelines' } }],
						},
					],
				},
				{
					label: 'How it works',
					items: [
						{ label: 'How the pipeline works', slug: 'background/pipeline' },
						{ label: 'How QSMxT reads your data', slug: 'background/input-handling' },
						{ label: 'Recommendations', slug: 'background/recommendations' },
						{ label: 'Geometry', slug: 'background/geometry' },
						{ label: 'TUI layout and keys', slug: 'background/tui' },
					],
				},
			],
		}),
	],
});
