// Screenshots of the loopback web surface (`neil demo` with NEIL_DEMO_WEB=<port>).
//   node scripts/web-shots.cjs <launch url http://127.0.0.1:<port>/auth/<token>> <out dir>
// Called by scripts/ui-shots.sh; needs `playwright` (require-able) and its chromium.
const { chromium } = require('playwright');

const [launchUrl, out] = process.argv.slice(2);
if (!launchUrl || !out) {
  console.error('usage: web-shots.cjs <launch url> <out dir>');
  process.exit(2);
}
const base = new URL(launchUrl).origin;
const pages = [
  ['index', '/'],
  ['active', '/view/active'],
  ['needs-me', '/view/fleet'],
];
const sizes = [
  ['desktop', { width: 1280, height: 800 }, false],
  ['phone', { width: 375, height: 812 }, true],
];
// Light is the plain name, dark gets a `-dark` suffix (prefers-color-scheme drives the CSS).
const schemes = [
  ['light', ''],
  ['dark', '-dark'],
];

(async () => {
  const browser = await chromium.launch();
  try {
    for (const [size, viewport, isMobile] of sizes) for (const [colorScheme, suffix] of schemes) {
      const ctx = await browser.newContext({ viewport, deviceScaleFactor: 2, isMobile, hasTouch: isMobile, colorScheme });
      const page = await ctx.newPage();
      // A CSP refusal or a failed stylesheet shows up as a console error: fail loudly.
      const errors = [];
      page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
      // The launch URL sets the token cookie and redirects to `/`.
      const r = await page.goto(launchUrl);
      if (!r || !r.ok()) throw new Error(`auth: HTTP ${r && r.status()}`);
      for (const [name, path] of pages) {
        const res = await page.goto(base + path);
        if (!res || !res.ok()) throw new Error(`${path}: HTTP ${res && res.status()}`);
        const styled = await page.evaluate(() => getComputedStyle(document.body).fontFamily.includes('Inter'));
        if (!styled) throw new Error(`${path}: stylesheet not applied`);
        const over = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
        if (over > 0) throw new Error(`${path} (${size}): ${over}px horizontal scroll`);
        if (errors.length) throw new Error(`${path}: console errors: ${errors.join('; ')}`);
        const file = `${out}/web-${name}-${size}${suffix}.png`;
        await page.screenshot({ path: file });
        console.log(`saved ${file}`);
      }
      await ctx.close();
    }
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(`FAIL: ${e.message}`);
  process.exit(1);
});
