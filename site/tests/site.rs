//! Builds the real site into a temporary folder and checks the output.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn site() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// One build shared by all tests.
fn out() -> &'static Path {
    static OUT: OnceLock<PathBuf> = OnceLock::new();
    OUT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("neil-site-test-{}", std::process::id()));
        neil_site::build(&site(), &dir).expect("site builds");
        dir
    })
}

fn html_files(dir: &Path, acc: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            html_files(&p, acc);
        } else if p.extension().is_some_and(|x| x == "html") {
            acc.push(p);
        }
    }
}

fn pages() -> Vec<(String, String)> {
    let mut files = Vec::new();
    html_files(out(), &mut files);
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(out())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, fs::read_to_string(&p).unwrap())
        })
        .collect()
}

/// Values of `attr="…"` in `html`.
fn attrs<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let pat = format!(" {attr}=\"");
    html.match_indices(&pat)
        .filter_map(|(i, _)| {
            let rest = &html[i + pat.len()..];
            rest.find('"').map(|e| &rest[..e])
        })
        .collect()
}

#[test]
fn every_markdown_doc_becomes_a_page() {
    let mut slugs = BTreeSet::new();
    for dir in [site().join("../docs"), site().join("docs")] {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".md") && !name.eq_ignore_ascii_case("readme.md") {
                slugs.insert(neil_site::util::slug_of(&name));
            }
        }
    }
    assert!(slugs.len() > 5);
    let index = fs::read_to_string(out().join("docs/index.html")).unwrap();
    for slug in &slugs {
        let page = out().join(format!("docs/{slug}/index.html"));
        assert!(page.is_file(), "no page for {slug}");
        assert!(
            index.contains(&format!("href=\"/docs/{slug}/\"")),
            "{slug} missing from the docs index"
        );
    }
}

#[test]
fn internal_links_and_images_resolve() {
    let mut broken = Vec::new();
    for (rel, html) in pages() {
        let ids: BTreeSet<&str> = attrs(&html, "id").into_iter().collect();
        for url in attrs(&html, "href").into_iter().chain(attrs(&html, "src")) {
            if let Some(frag) = url.strip_prefix('#') {
                if !frag.is_empty() && !ids.contains(frag) {
                    broken.push(format!("{rel}: {url}"));
                }
                continue;
            }
            if !url.starts_with('/') || url.starts_with("//") {
                continue;
            }
            let (path, frag) = url.split_once('#').unwrap_or((url, ""));
            let path = path.split('?').next().unwrap();
            let mut file = out().join(path.trim_start_matches('/'));
            if path.ends_with('/') {
                file = file.join("index.html");
            }
            if !file.is_file() {
                broken.push(format!("{rel}: {url}"));
                continue;
            }
            if !frag.is_empty() {
                let target = fs::read_to_string(&file).unwrap();
                if !target.contains(&format!("id=\"{frag}\"")) {
                    broken.push(format!("{rel}: {url} (no #{frag})"));
                }
            }
        }
    }
    assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
}

#[test]
fn pages_are_csp_safe_with_no_external_scripts() {
    for (rel, html) in pages() {
        for (i, _) in html.match_indices("<script") {
            let tag = &html[i..i + html[i..].find('>').unwrap()];
            let src = attrs(tag, "src");
            assert_eq!(src.len(), 1, "{rel}: inline script {tag}");
            assert!(
                src[0].starts_with('/') && !src[0].starts_with("//"),
                "{rel}: external script {}",
                src[0]
            );
        }
        assert!(!html.contains("<style"), "{rel}: inline <style>");
        assert!(!html.contains(" style=\""), "{rel}: style attribute");
        for href in attrs(&html, "href")
            .into_iter()
            .filter(|h| h.ends_with(".css"))
        {
            assert!(href.starts_with('/'), "{rel}: external stylesheet {href}");
        }
    }
}

#[test]
fn every_page_has_title_and_description() {
    for (rel, html) in pages() {
        assert!(
            html.contains("<title>") && !html.contains("<title></title>"),
            "{rel}"
        );
        let desc = html
            .split_once("<meta name=\"description\" content=\"")
            .and_then(|(_, r)| r.split_once('"'))
            .map(|(d, _)| d)
            .unwrap_or_default();
        assert!(!desc.is_empty(), "{rel}: no description");
        assert!(
            html.contains("og:title") && html.contains("color-scheme"),
            "{rel}"
        );
    }
}

#[test]
fn landing_keeps_anchors_and_install_commands() {
    let html = fs::read_to_string(out().join("index.html")).unwrap();
    for id in [
        "main",
        "features",
        "lanes",
        "activities",
        "find",
        "prs",
        "sessions",
        "safety",
        "keyboard",
        "install",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "no #{id}");
    }
    assert!(html.contains("github.com/urbanisierung/neil/releases/latest/download/install.sh"));
    assert!(html.contains("github.com/urbanisierung/neil/releases/latest/download/install.ps1"));
    assert!(out().join("_headers").is_file() && out().join("404.html").is_file());
}

#[test]
fn more_group_is_empty() {
    let index = fs::read_to_string(out().join("docs/index.html")).unwrap();
    assert!(!index.contains(">More<"), "a doc is missing from nav.json");
}

/// Pages whose source is owned by the keys lane and still says "Ctrl+Enter" until it merges.
/// Empty this list when stage/tui8-keys is in.
const KEYS_LANE_PENDING: &[&str] = &[
    "docs/ux/",
    "docs/feedback/",
    "docs/security/",
    "docs/cloud-follow/",
];

#[test]
fn no_page_says_ctrl_enter() {
    for (rel, html) in pages() {
        let url = rel.trim_end_matches("index.html");
        if KEYS_LANE_PENDING.contains(&url) {
            continue;
        }
        assert!(
            !html.to_lowercase().contains("ctrl+enter"),
            "{rel} names the old commit chord"
        );
    }
}

/// Keys of the lanes keymap table (round 2, section 4). Copy from `keys::lanes` when it changes.
const LANES_KEYS: &[&str] = &[
    "Tab",
    "Shift+Tab",
    "Enter",
    "`o`",
    "`O`",
    "`/`",
    "`g`",
    "`a`",
    "`L`",
    "`Q`",
    "`S`",
    "`.`",
    "`@`",
    "`Ctrl+V`",
    "`G`",
    "`z`",
    "`?`",
    "`F1`",
    "`Esc`",
    "`Ctrl+S`",
    "`Ctrl+g`",
    "`Ctrl+K`",
    "`Ctrl+Q`",
];

#[test]
fn keyboard_md_names_every_lanes_key() {
    let md = fs::read_to_string(site().join("docs/keyboard.md")).unwrap();
    for k in LANES_KEYS {
        let bare = k.trim_matches('`');
        assert!(md.contains(k) || md.contains(bare), "keyboard.md lacks {k}");
    }
}
