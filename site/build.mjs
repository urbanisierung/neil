#!/usr/bin/env node
// Static build: site/src + docs/*.md + site/docs/*.md -> site/dist. See site/README.md.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';
import { slugOf, headingId, escapeHtml, rewriteUrl, orderNav, pngSize, REPO, BLOB } from './lib.mjs';

const SITE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(SITE, '..');
const DIST = path.join(SITE, 'dist');
const SHOTS = path.join(ROOT, 'docs', 'screenshots');
const read = (p) => fs.readFileSync(p, 'utf8');
const write = (rel, body) => {
  const out = path.join(DIST, rel);
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, body);
};
const listMd = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir).filter((f) => f.endsWith('.md') && f.toLowerCase() !== 'readme.md').sort().map((f) => path.join(dir, f)) : []);

fs.rmSync(DIST, { recursive: true, force: true });

// ---- assets (cache-busted by content hash) -------------------------------------------
const assets = {};
for (const f of fs.readdirSync(path.join(SITE, 'assets'))) {
  const buf = fs.readFileSync(path.join(SITE, 'assets', f));
  assets[f] = `/assets/${f}?v=${crypto.createHash('sha1').update(buf).digest('hex').slice(0, 8)}`;
  write(`assets/${f}`, buf);
}
for (const f of ['favicon.svg', '_headers', 'robots.txt']) write(f, fs.readFileSync(path.join(SITE, 'src', f)));

// ---- docs: repo docs first, site/docs wins on a slug collision ------------------------
const docs = new Map();
for (const file of [...listMd(path.join(ROOT, 'docs')), ...listMd(path.join(SITE, 'docs'))]) {
  docs.set(slugOf(file), { slug: slugOf(file), rel: path.relative(ROOT, file).split(path.sep).join('/'), src: read(file) });
}
const docsByPath = new Map([...docs.values()].map((d) => [d.rel, d.slug]));
const nav = JSON.parse(read(path.join(SITE, 'nav.json')));

for (const d of docs.values()) {
  const seen = new Map();
  d.toc = [];
  const md = new Marked({
    gfm: true,
    walkTokens(t) {
      if (t.type === 'link') t.href = rewriteUrl(t.href, d.rel, docsByPath);
      if (t.type === 'image') t.href = rewriteUrl(t.href, d.rel, docsByPath, { image: true });
    },
    renderer: {
      heading({ tokens, depth }) {
        const html = this.parser.parseInline(tokens);
        const text = html.replace(/<[^>]+>/g, '');
        if (depth === 1 && !d.title) d.title = text;
        const id = headingId(text, seen);
        if (depth === 2) d.toc.push({ id, text });
        const anchor = depth > 1 ? ` <a class="anchor" href="#${id}" aria-label="Link to this section">#</a>` : '';
        return `<h${depth} id="${id}">${html}${anchor}</h${depth}>\n`;
      },
    },
  });
  d.html = md.parse(d.src).replace(/<table>/g, '<div class="table-wrap"><table>').replace(/<\/table>/g, '</table></div>');
  d.title = nav.titles?.[d.slug] ?? d.title ?? d.slug;
  d.summary = (d.html.match(/<p>([\s\S]*?)<\/p>/)?.[1] ?? '').replace(/<[^>]+>/g, '').slice(0, 180);
}
const groups = orderNav(nav, [...docs.keys()]);
const order = groups.flatMap((g) => g.items);

// ---- templates -----------------------------------------------------------------------
const GH = `https://github.com/${REPO}`;
const themeBtn = `<button class="theme-toggle" type="button" data-theme-toggle aria-label="Switch between light and dark theme"><span aria-hidden="true"></span></button>`;
const header = (active) => `<a class="skip" href="#main">Skip to content</a>
<header class="topbar"><div class="topbar-in">
  <a class="brand" href="/"><span class="dot dot-red" aria-hidden="true"></span>Neil</a>
  <nav aria-label="Site">
    <a href="/#features"${active === 'home' ? '' : ' class="wide"'}>Features</a>
    <a href="/#safety" class="wide">Safety</a>
    <a href="/#install">Install</a>
    <a href="/docs/"${active === 'docs' ? ' aria-current="true"' : ''}>Docs</a>
    <a href="${GH}">GitHub</a>
  </nav>
  ${themeBtn}
</div></header>`;
const footer = `<footer class="foot"><div class="foot-in">
  <span><span class="mode">NEIL</span> Pure Rust. Open source.</span>
  <span class="foot-links"><a href="/docs/">Docs</a><a href="${GH}">GitHub</a><a href="${GH}/releases">Releases</a><a href="${GH}/issues">Issues</a></span>
</div></footer>`;
const page = ({ title, description, body, active, url }) => `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(title)}</title>
<meta name="description" content="${escapeHtml(description)}">
<meta property="og:title" content="${escapeHtml(title)}">
<meta property="og:description" content="${escapeHtml(description)}">
<meta property="og:type" content="website">
<meta name="color-scheme" content="dark light">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="${assets['site.css']}">
<script src="${assets['site.js']}"></script>
</head>
<body class="page-${active}">
${header(active)}
${body}
${footer}
</body>
</html>
`;

// ---- landing ---------------------------------------------------------------------------
const pages = [];
pages.push(['index.html', page({
  title: 'Neil: mission control for Claude Code cloud sessions',
  description: 'A pure-Rust desktop orchestrator for Claude Code cloud sessions: a fleet tree with traffic lights, a live terminal per session and a keyboard-first "needs me" queue.',
  body: read(path.join(SITE, 'src', 'index.html')).replaceAll('{{GH}}', GH),
  active: 'home',
})]);
pages.push(['404.html', page({
  title: 'Not found · Neil', description: 'Page not found.', active: 'plain',
  body: `<main id="main" class="plain-main"><p class="eyebrow">404</p><h1>Nothing is running here.</h1><p>Go back to the <a href="/">start page</a> or open the <a href="/docs/">docs</a>.</p></main>`,
})]);

// ---- docs pages ------------------------------------------------------------------------
const sidebar = (current) => `<nav class="side" aria-label="Documentation"><details open><summary>Documentation</summary>
${groups.map((g) => `<p class="side-label">${escapeHtml(g.title)}</p><ul>${g.items.map((s) => `<li><a href="/docs/${s}/"${s === current ? ' aria-current="page"' : ''}>${escapeHtml(docs.get(s).title)}</a></li>`).join('')}</ul>`).join('\n')}
</details></nav>`;
const docPage = (current, main, toc = '') => `<div class="docs">${sidebar(current)}<main id="main" class="doc">${main}</main>${toc}</div>`;

for (const d of docs.values()) {
  const i = order.indexOf(d.slug);
  const link = (s, cls, label) => (s ? `<a class="${cls}" href="/docs/${s}/"><small>${label}</small>${escapeHtml(docs.get(s).title)}</a>` : '<span></span>');
  const toc = d.toc.length > 1 ? `<aside class="toc" aria-label="On this page"><p class="side-label">On this page</p><ul>${d.toc.map((t) => `<li><a href="#${t.id}">${t.text}</a></li>`).join('')}</ul></aside>` : '<aside class="toc"></aside>';
  const main = `<article class="prose">${d.html}</article>
<nav class="pager" aria-label="Pages">${link(order[i - 1], 'prev', 'Previous')}${link(order[i + 1], 'next', 'Next')}</nav>
<p class="edit"><a href="${BLOB}${d.rel}">Edit this page on GitHub</a></p>`;
  pages.push([`docs/${d.slug}/index.html`, page({ title: `${d.title} · Neil docs`, description: d.summary || d.title, body: docPage(d.slug, main, toc), active: 'docs' })]);
}
const index = `<article class="prose"><h1 id="docs">Documentation</h1><p>Install Neil, run a first session, then tune the rules.</p></article>
${groups.map((g) => `<h2 class="side-label idx-label">${escapeHtml(g.title)}</h2><ul class="idx">${g.items.map((s) => `<li><a href="/docs/${s}/"><strong>${escapeHtml(docs.get(s).title)}</strong><span>${escapeHtml(docs.get(s).summary)}</span></a></li>`).join('')}</ul>`).join('\n')}`;
pages.push(['docs/index.html', page({ title: 'Documentation · Neil', description: 'Install, configure and use Neil.', body: docPage(null, index, '<aside class="toc"></aside>'), active: 'docs' })]);

// ---- screenshots: copy only what pages reference; add intrinsic sizes ---------------------
const used = new Set();
const missing = new Set();
for (const [rel, html] of pages) {
  write(rel, html.replace(/<img\b([^>]*?)src="\/screenshots\/([^"]+)"([^>]*)>/g, (m, a, name, b) => {
    const src = path.join(SHOTS, name);
    if (!fs.existsSync(src)) { missing.add(name); return m; }
    used.add(name);
    const size = /\bwidth=/.test(a + b) ? null : pngSize(fs.readFileSync(src));
    const lazy = /\bloading=/.test(a + b) ? '' : ' loading="lazy"';
    return `<img${a}src="/screenshots/${name}"${b}${size ? ` width="${size.width}" height="${size.height}"` : ''}${lazy} decoding="async">`;
  }));
}
for (const name of used) fs.copyFileSync(path.join(SHOTS, name), (fs.mkdirSync(path.join(DIST, 'screenshots'), { recursive: true }), path.join(DIST, 'screenshots', name)));
for (const name of missing) console.warn(`warn: screenshot not found, left as is: ${name}`);
console.log(`built ${pages.length} pages (${docs.size} docs), ${used.size} screenshots -> ${path.relative(process.cwd(), DIST) || '.'}`);
