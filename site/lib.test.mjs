import test from 'node:test';
import assert from 'node:assert/strict';
import { slugOf, headingId, rewriteUrl, orderNav, pngSize, BLOB, RAW } from './lib.mjs';

test('slugOf lowercases the basename', () => {
  assert.equal(slugOf('docs/CONFIG.md'), 'config');
  assert.equal(slugOf('site/docs/getting-started.md'), 'getting-started');
});

test('headingId is unique per page', () => {
  const seen = new Map();
  assert.equal(headingId('1. Who uses it?', seen), '1-who-uses-it');
  assert.equal(headingId('Install', seen), 'install');
  assert.equal(headingId('Install', seen), 'install-1');
});

test('rewriteUrl maps docs, screenshots and repo files', () => {
  const docs = new Map([['docs/CONFIG.md', 'config'], ['site/docs/install.md', 'install']]);
  assert.equal(rewriteUrl('CONFIG.md#layering', 'docs/SECURITY.md', docs), '/docs/config/#layering');
  assert.equal(rewriteUrl('install.md', 'site/docs/faq.md', docs), '/docs/install/');
  assert.equal(rewriteUrl('../../docs/CONFIG.md', 'site/docs/faq.md', docs), '/docs/config/');
  assert.equal(rewriteUrl('screenshots/02-fleet.png', 'docs/UX.md', docs, { image: true }), '/screenshots/02-fleet.png');
  assert.equal(rewriteUrl('../examples/neil.toml', 'docs/CONFIG.md', docs), BLOB + 'examples/neil.toml');
  assert.equal(rewriteUrl('../assets/x.png', 'docs/UX.md', docs, { image: true }), RAW + 'assets/x.png');
  assert.equal(rewriteUrl('MISSING.md', 'docs/UX.md', docs), BLOB + 'docs/MISSING.md');
  for (const abs of ['https://example.com', '#top', '/docs/', 'mailto:a@b.c']) assert.equal(rewriteUrl(abs, 'docs/UX.md', docs), abs);
});

test('orderNav skips missing docs and appends unlisted ones', () => {
  const nav = { groups: [{ title: 'Start', items: ['install', 'profiles'] }, { title: 'Empty', items: ['backup'] }], other: 'More' };
  assert.deepEqual(orderNav(nav, ['zeta', 'install', 'alpha']), [
    { title: 'Start', items: ['install'] },
    { title: 'More', items: ['alpha', 'zeta'] },
  ]);
});

test('pngSize reads IHDR', () => {
  const b = Buffer.alloc(24);
  b.write('\x89PNG', 0, 'latin1'); b.writeUInt32BE(1440, 16); b.writeUInt32BE(900, 20);
  assert.deepEqual(pngSize(b), { width: 1440, height: 900 });
  assert.equal(pngSize(Buffer.from('nope')), null);
});
