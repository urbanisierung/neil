# Neil website

Landing page and docs, deployed to Cloudflare Pages. Built in Rust with
[cascivo](https://github.com/cascivo/cascivo): `cascivo-html` 0.4.0 renders the landing page,
`cascivo-web` 0.2.1 renders the docs. No Node toolchain. `site/` is its own Cargo workspace
(excluded from the app workspace), so `cargo build --workspace` never compiles it.

```sh
cargo test --manifest-path site/Cargo.toml          # helper unit tests + checks on a full build
cargo run  --manifest-path site/Cargo.toml -- build # writes site/dist
cargo run  --manifest-path site/Cargo.toml -- serve # builds, then http://127.0.0.1:4321
```

## Layout

| Path | What it is |
|---|---|
| `landing.cv` | The landing page in cascivo `.cv`. A `section "Name"` gets the anchor `#name`. |
| `web/` | The cascivo-web site: `site.toml`, `layouts/` (page shell, sidebar), `pages/`, `public/` |
| `web/pages/docs/[docs].html` | One page per doc, from the `docs` collection |
| `assets/` | `site.css` (Neil palette, also mapped onto cascivo tokens) and `site.js` (theme toggle) |
| `docs/` | Site-only Markdown pages |
| `nav.json` | Sidebar order and optional titles |
| `src/` | The build (`lib.rs`), HTML post-processing (`post.rs`), pure helpers (`util.rs`) |
| `tests/site.rs` | Builds the site and checks links, doc pages, CSP safety and the landing page |

## What the build does

- Every `docs/*.md` and `site/docs/*.md` becomes `/docs/<slug>/`. The slug is the lowercase
  file name (`docs/CONFIG.md` → `/docs/config/`). A file in `site/docs/` wins over a file
  with the same slug in `docs/`. `README.md` files are skipped. The build fills the `docs`
  collection itself, so the Markdown files need no front matter.
- `nav.json` sets the sidebar order and optional titles. Slugs without a file are skipped.
  Files that are not listed appear under "More". A new `docs/*.md` needs no other change.
- Relative links between Markdown files become site links. Links to other repo files point
  at GitHub. Headings get ids and anchors; `##` headings make the "On this page" list.
- Screenshots come from `docs/screenshots/`. The build copies only the files that pages
  reference and adds their sizes. Do not add copies under `site/`.
- The output is safe for the strict CSP in `web/public/_headers`: no inline scripts, no
  inline styles. The landing page CSS and scripts go to content-hashed files under `/_cw/`.

To check the landing page with the cascivo CLI
(`cargo install --locked cascivo-html-cli@0.4.0`):
`cascivo-html render site/landing.cv --assets docs -o /tmp/landing.html`.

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
exist. To create it by hand: `wrangler pages project create neil --production-branch main`.
Do not connect the project to Git in the Cloudflare dashboard, because the workflow uploads
the build. Add a custom domain in the dashboard under the project's "Custom domains".
