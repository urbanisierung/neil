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
  ['phone', { width: 390, height: 844 }, true],
];

(async () => {
  const browser = await chromium.launch();
  try {
    for (const [size, viewport, isMobile] of sizes) {
      const ctx = await browser.newContext({ viewport, deviceScaleFactor: 2, isMobile, hasTouch: isMobile });
      const page = await ctx.newPage();
      // The launch URL sets the token cookie and redirects to `/`.
      const r = await page.goto(launchUrl);
      if (!r || !r.ok()) throw new Error(`auth: HTTP ${r && r.status()}`);
      for (const [name, path] of pages) {
        const res = await page.goto(base + path);
        if (!res || !res.ok()) throw new Error(`${path}: HTTP ${res && res.status()}`);
        const file = `${out}/web-${name}-${size}.png`;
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
