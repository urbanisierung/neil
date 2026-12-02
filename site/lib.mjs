// Pure helpers for the site build. No I/O here, so they are unit-tested (lib.test.mjs).
import path from 'node:path';

export const REPO = 'urbanisierung/neil';
export const BLOB = `https://github.com/${REPO}/blob/main/`;
export const RAW = `https://raw.githubusercontent.com/${REPO}/main/`;

/** `docs/CONFIG.md` -> `config` */
export const slugOf = (file) => path.basename(file, '.md').toLowerCase().replace(/[^a-z0-9]+/g, '-');

/** GitHub-style heading id, unique within `seen`. */
export function headingId(text, seen = new Map()) {
  const base = text.toLowerCase().replace(/<[^>]+>/g, '').replace(/[^\p{L}\p{N}\s-]/gu, '').trim().replace(/\s+/g, '-') || 'section';
  const n = seen.get(base) ?? 0;
  seen.set(base, n + 1);
  return n ? `${base}-${n}` : base;
}

export const escapeHtml = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/**
 * Rewrite a link or image target found in a Markdown file.
 * `from` is the repo-relative path of the Markdown file, `docsByPath` maps repo-relative
 * Markdown paths to slugs. Docs become site URLs, screenshots become /screenshots/*, any
 * other repo file points at GitHub.
 */
export function rewriteUrl(href, from, docsByPath, { image = false } = {}) {
  if (!href || /^([a-z][a-z0-9+.-]*:|\/\/|#|\/)/i.test(href)) return href;
  const [file, hash = ''] = href.split('#');
  const target = path.posix.normalize(path.posix.join(path.posix.dirname(from), file));
  if (target.startsWith('..')) return href;
  const frag = hash ? `#${hash}` : '';
  const slug = docsByPath.get(target);
  if (slug && !image) return `/docs/${slug}/${frag}`;
  if (target.startsWith('docs/screenshots/')) return `/screenshots/${path.posix.basename(target)}`;
  return (image ? RAW : BLOB) + target + frag;
}

/**
 * Order docs for the sidebar. Slugs listed in `nav.groups` come first, in that order;
 * listed slugs without a doc are skipped; docs that are not listed land in `nav.other`.
 */
export function orderNav(nav, slugs) {
  const have = new Set(slugs);
  const used = new Set();
  const groups = [];
  for (const g of nav.groups ?? []) {
    const items = g.items.filter((s) => have.has(s) && !used.has(s));
    items.forEach((s) => used.add(s));
    if (items.length) groups.push({ title: g.title, items });
  }
  const rest = [...have].filter((s) => !used.has(s)).sort();
  if (rest.length) groups.push({ title: nav.other ?? 'More', items: rest });
  return groups;
}

/** Width and height of a PNG from its IHDR chunk, or null. */
export function pngSize(buf) {
  if (buf.length < 24 || buf.toString('latin1', 1, 4) !== 'PNG') return null;
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}
