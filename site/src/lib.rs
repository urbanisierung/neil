//! Builds the Neil website into a folder of static files.
//!
//! - The landing page is `site/landing.cv`, rendered by cascivo-html.
//! - The docs are every `docs/*.md` and `site/docs/*.md`, rendered by cascivo-web as the
//!   `docs` content collection (`site/web/pages/docs/[docs].html`). Discovery is automatic: a
//!   new Markdown file becomes a page with no other change.
//! - Both share the page shell in `site/web/layouts/base.html`.
//!
//! See `site/README.md`.

pub mod post;
pub mod util;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use cascivo_web::content::{Collection, Entry};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

use crate::util::{BLOB, Nav, order_nav, png_size, short_hash, slug_of};

/// What a build produced.
#[derive(Debug, Default)]
pub struct Report {
    /// Output paths of the HTML pages, e.g. `docs/config/index.html`.
    pub pages: Vec<String>,
    /// Doc slugs in sidebar order.
    pub docs: Vec<String>,
    /// Screenshot file names copied to `screenshots/`.
    pub screenshots: Vec<String>,
    /// Screenshot names that pages reference but `docs/screenshots/` does not have.
    pub missing: Vec<String>,
}

/// One Markdown file that becomes `/docs/<slug>/`.
#[derive(Debug, Clone)]
pub struct Doc {
    pub slug: String,
    /// Repo-relative path, e.g. `docs/CONFIG.md`.
    pub rel: String,
    pub src: String,
    pub title: String,
    pub summary: String,
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

fn md_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|x| x == "md")
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("readme.md"))
        })
        .collect();
    files.sort();
    Ok(files)
}

/// First `# Heading` and the plain text of the first paragraph (at most 180 characters).
pub fn title_and_summary(md: &str) -> (Option<String>, String) {
    let mut title = None;
    let mut summary = None;
    let mut buf: Option<String> = None;
    let mut in_h1 = false;
    let mut in_p = false;
    for ev in Parser::new(md) {
        match ev {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H1,
                ..
            }) if title.is_none() => {
                in_h1 = true;
                buf = Some(String::new());
            }
            Event::End(TagEnd::Heading(HeadingLevel::H1)) if in_h1 => {
                in_h1 = false;
                title = buf.take().map(|s| s.trim().to_string());
            }
            Event::Start(Tag::Paragraph) if summary.is_none() && !in_h1 => {
                in_p = true;
                buf = Some(String::new());
            }
            Event::End(TagEnd::Paragraph) if in_p => {
                in_p = false;
                summary = buf.take();
            }
            Event::Text(t) | Event::Code(t) if in_h1 || in_p => {
                if let Some(b) = buf.as_mut() {
                    b.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak if in_p => {
                if let Some(b) = buf.as_mut() {
                    b.push(' ');
                }
            }
            _ => {}
        }
        if title.is_some() && summary.is_some() {
            break;
        }
    }
    let summary: String = summary.unwrap_or_default().chars().take(180).collect();
    (title, summary)
}

/// Every doc, keyed by slug. `site/docs` wins over `docs` on a slug collision.
pub fn collect_docs(repo: &Path, nav: &Nav) -> Result<BTreeMap<String, Doc>, String> {
    let mut docs = BTreeMap::new();
    for dir in [repo.join("docs"), repo.join("site").join("docs")] {
        for file in md_files(&dir)? {
            let src = fs::read_to_string(&file).map_err(|e| io(&file, e))?;
            let rel = file
                .strip_prefix(repo)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let slug = slug_of(&rel);
            let (h1, summary) = title_and_summary(&src);
            let title = nav
                .titles
                .get(&slug)
                .cloned()
                .or(h1)
                .unwrap_or_else(|| slug.clone());
            docs.insert(
                slug.clone(),
                Doc {
                    slug,
                    rel,
                    src,
                    title,
                    summary,
                },
            );
        }
    }
    Ok(docs)
}

fn s(v: &str) -> toml::Value {
    toml::Value::String(v.to_string())
}

/// The `docs` collection entries: front matter built here instead of read from files.
fn doc_entries(docs: &BTreeMap<String, Doc>, groups: &[util::NavGroup]) -> Vec<Entry> {
    let order: Vec<&String> = groups.iter().flat_map(|g| &g.items).collect();
    let sidebar = toml::Value::Array(
        groups
            .iter()
            .map(|g| {
                let items = g
                    .items
                    .iter()
                    .map(|slug| {
                        toml::Value::Table(toml::Table::from_iter([
                            ("slug".to_string(), s(slug)),
                            ("title".to_string(), s(&docs[slug].title)),
                            ("summary".to_string(), s(&docs[slug].summary)),
                        ]))
                    })
                    .collect();
                toml::Value::Table(toml::Table::from_iter([
                    ("title".to_string(), s(&g.title)),
                    ("items".to_string(), toml::Value::Array(items)),
                ]))
            })
            .collect(),
    );
    order
        .iter()
        .enumerate()
        .map(|(i, slug)| {
            let d = &docs[*slug];
            let mut data = toml::Table::new();
            data.insert("title".into(), s(&d.title));
            data.insert(
                "description".into(),
                s(if d.summary.is_empty() {
                    &d.title
                } else {
                    &d.summary
                }),
            );
            data.insert("edit".into(), s(&format!("{BLOB}{}", d.rel)));
            data.insert("sidebar".into(), sidebar.clone());
            for (key, j) in [("prev", i.checked_sub(1)), ("next", Some(i + 1))] {
                if let Some(other) = j.and_then(|j| order.get(j)) {
                    data.insert(
                        key.into(),
                        toml::Value::Table(toml::Table::from_iter([
                            ("slug".to_string(), s(other)),
                            ("title".to_string(), s(&docs[*other].title)),
                        ])),
                    );
                }
            }
            Entry {
                slug: d.slug.clone(),
                file: d.rel.clone(),
                data,
                body: d.src.clone(),
                body_line: 1,
            }
        })
        .collect()
}

/// The landing page body, its stylesheet and its scripts.
struct Landing {
    html: String,
    css: String,
    js: String,
}

/// Renders `landing.cv` in cascivo-html's CSP-safe mode: no `style=""` attributes and no inline
/// scripts. Screenshots are given to cascivo as bytes (so the `.cv` also renders standalone with
/// `cascivo-html render landing.cv --assets ../docs`); the embedded copies are then swapped for
/// links to `/screenshots/<name>`.
fn landing(site: &Path, shots: &Path, js_url: &str) -> Result<Landing, String> {
    let path = site.join("landing.cv");
    let src = fs::read_to_string(&path).map_err(|e| io(&path, e))?;
    let mut assets = Vec::new();
    for word in src.split(['"', ' ', '\n']) {
        if let Some(name) = word.strip_prefix("screenshots/")
            && !assets.iter().any(|(k, _): &(String, Vec<u8>)| k == word)
        {
            let file = shots.join(name);
            let bytes = fs::read(&file).map_err(|e| io(&file, e))?;
            assets.push((word.to_string(), bytes));
        }
    }
    let opts = cascivo_html::Options {
        assets: assets.clone(),
        max_asset_bytes: Some(8 << 20),
        inline_styles: false,
        script_src: Some(js_url.to_string()),
        ..cascivo_html::Options::default()
    };
    let frag = cascivo_html::render_parts(&src, &opts).map_err(|d| {
        d.iter()
            .map(|x| format!("site/landing.cv: {x}"))
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let mut html = frag.html;
    for (key, bytes) in &assets {
        let mime = cascivo_html::asset::sniff_mime(bytes, key).unwrap_or("image/png");
        let uri = cascivo_html::asset::data_uri(mime, bytes);
        html = html.replace(&uri, &format!("/{key}"));
    }
    html = format!(
        "<main id=\"main\" class=\"landing\">{}</main>",
        post::section_ids(&html)
    );
    // Only what the landing page adds on top of the base and theme in cascivo.css.
    let base = cascivo_html::stylesheet("light", &BTreeSet::new());
    let full = cascivo_html::stylesheet("light", &frag.used);
    let css = format!(
        "{}{}",
        full.strip_prefix(&base).unwrap_or(&full),
        cascivo_html::render::style_rules(&frag.styles)
    );
    let names: BTreeSet<&str> = frag.scripts.iter().copied().collect();
    let js = if names.is_empty() {
        String::new()
    } else {
        cascivo_html::script_bundle(Some(&names))
    };
    Ok(Landing { html, css, js })
}

/// Wraps text so minijinja passes it through untouched.
fn raw(s: &str) -> String {
    format!("{{% raw %}}{s}{{% endraw %}}")
}

/// Builds the site: `site` is the `site/` folder (its parent is the repository), `out` the
/// output folder, which is replaced.
pub fn build(site: &Path, out: &Path) -> Result<Report, String> {
    let repo = site
        .parent()
        .ok_or("site folder has no parent")?
        .to_path_buf();
    let shots = repo.join("docs").join("screenshots");
    let nav_path = site.join("nav.json");
    let nav: Nav =
        serde_json::from_str(&fs::read_to_string(&nav_path).map_err(|e| io(&nav_path, e))?)
            .map_err(|e| format!("site/nav.json: {e}"))?;
    let docs = collect_docs(&repo, &nav)?;
    let slugs: Vec<String> = docs.keys().cloned().collect();
    let groups = order_nav(&nav, &slugs);
    let docs_by_path: BTreeMap<String, String> = docs
        .values()
        .map(|d| (d.rel.clone(), d.slug.clone()))
        .collect();

    let web = site.join("web");
    let mut cw = cascivo_web::Site::load(&web).map_err(|e| e.to_string())?;
    let coll: &mut Collection = cw
        .collections
        .get_mut("docs")
        .ok_or("site/web/content/docs/_schema.toml is missing")?;
    coll.entries = doc_entries(&docs, &groups);

    // Landing assets, content-hashed like cascivo-web's asset().
    let mut extra: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let js_probe = landing(site, &shots, "/_cw/landing.js")?;
    let js_url = format!("/_cw/landing.{}.js", short_hash(js_probe.js.as_bytes()));
    let page = landing(site, &shots, &js_url)?;
    let css_url = format!("/_cw/landing.{}.css", short_hash(page.css.as_bytes()));
    let mut head = format!("<link rel=\"stylesheet\" href=\"{css_url}\">");
    extra.insert(
        css_url.trim_start_matches('/').into(),
        page.css.into_bytes(),
    );
    if !page.js.is_empty() {
        head.push_str(&format!("<script src=\"{js_url}\" defer></script>"));
        extra.insert(js_url.trim_start_matches('/').into(), page.js.into_bytes());
    }
    cw.layouts.insert("landing-head.html".into(), raw(&head));
    cw.layouts.insert("landing.html".into(), raw(&page.html));

    let output = cw.render().map_err(|e| e.to_string())?;

    // Post-process and write.
    if out.exists() {
        fs::remove_dir_all(out).map_err(|e| io(out, e))?;
    }
    let mut report = Report {
        docs: groups.iter().flat_map(|g| g.items.clone()).collect(),
        ..Report::default()
    };
    let mut used = BTreeSet::new();
    let mut missing = BTreeSet::new();
    let size = |name: &str| -> Option<(u32, u32)> {
        if name.contains("..") || name.contains('/') {
            return None;
        }
        let mut f = fs::File::open(shots.join(name)).ok()?;
        let mut head = [0u8; 24];
        std::io::Read::read_exact(&mut f, &mut head).ok()?;
        png_size(&head)
    };
    let mut files = output.files;
    // cascivo-web 0.2 skips `_`-prefixed files in public/; Cloudflare Pages needs `_headers`.
    let headers = web.join("public").join("_headers");
    files.insert(
        "_headers".into(),
        fs::read(&headers).map_err(|e| io(&headers, e))?,
    );
    files.extend(extra);
    if let Some(nf) = files.remove("404/index.html") {
        files.insert("404.html".into(), nf);
    }
    for (rel, bytes) in files {
        let target = out.join(&rel);
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
        }
        let bytes = if rel.ends_with(".html") {
            let mut html = String::from_utf8(bytes).map_err(|_| format!("{rel}: not UTF-8"))?;
            if let Some(slug) = rel
                .strip_prefix("docs/")
                .and_then(|r| r.strip_suffix("/index.html"))
                && let Some(d) = docs.get(slug)
            {
                html = post::doc_page(&html, &d.rel, &docs_by_path);
            }
            let eager = if rel == "index.html" {
                html.find("</section>").unwrap_or(0)
            } else {
                0
            };
            html = post::screenshots(&html, size, eager, &mut used, &mut missing);
            report.pages.push(rel.clone());
            html.into_bytes()
        } else {
            bytes
        };
        fs::write(&target, bytes).map_err(|e| io(&target, e))?;
    }
    if !used.is_empty() {
        let dir = out.join("screenshots");
        fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        for name in &used {
            fs::copy(shots.join(name), dir.join(name)).map_err(|e| io(&shots.join(name), e))?;
        }
    }
    report.screenshots = used.into_iter().collect();
    report.missing = missing.into_iter().collect();
    Ok(report)
}
