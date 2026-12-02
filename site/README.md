# Neil website

Landing page and docs, deployed to Cloudflare Pages. Plain HTML and CSS, one small script
(theme toggle, copy buttons), one build dependency (`marked`).

```sh
cd site
npm ci
npm test         # unit tests for the build helpers
npm run build    # writes site/dist
npm run serve    # http://127.0.0.1:4321
```

## What the build does

- `src/index.html` is the landing page body. `assets/` holds the stylesheet and script.
  Colours mirror the app tokens in `crates/neil-ui/assets/neil.css`.
- Every `docs/*.md` and `site/docs/*.md` becomes `/docs/<slug>/`. The slug is the lowercase
  file name (`docs/CONFIG.md` → `/docs/config/`). A file in `site/docs/` wins over a file
  with the same slug in `docs/`. `README.md` files are skipped.
- `nav.json` sets the sidebar order and optional titles. Slugs without a file are skipped.
  Files that are not listed appear under "More". A new `docs/*.md` needs no other change.
- Relative links between Markdown files become site links. Links to other repo files point
  at GitHub.
- Screenshots come from `docs/screenshots/`. The build copies only the files that pages
  reference. Do not add copies under `site/`.

## Deployment

`.github/workflows/pages.yml` builds on pull requests and on pushes to `main`. Pushes to
`main` also deploy `site/dist` to the Cloudflare Pages project `neil`.

Set these repository secrets (Settings → Secrets and variables → Actions):

| Secret | Value |
|---|---|
| `CLOUDFLARE_API_TOKEN` | API token with the permission Account → Cloudflare Pages → Edit |
| `CLOUDFLARE_ACCOUNT_ID` | The account ID from the Cloudflare dashboard |

If a secret is missing, the deploy job prints a notice and ends without an error.

The workflow creates the Pages project `neil` (production branch `main`) when it does not
exist. To create it by hand: `npx wrangler pages project create neil --production-branch main`.
Do not connect the project to Git in the Cloudflare dashboard, because the workflow uploads
the build. Add a custom domain in the dashboard under the project's "Custom domains".
