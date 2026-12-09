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
        let report = neil_site::build(&site(), &dir).expect("site builds");
        assert!(
            report.missing.is_empty(),
            "missing screenshots: {:?}",
            report.missing
        );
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
fn landing_keeps_anchors_install_commands_and_screenshots() {
    let html = fs::read_to_string(out().join("index.html")).unwrap();
    for id in ["main", "features", "safety", "keyboard", "install"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "no #{id}");
    }
    assert!(html.contains("github.com/urbanisierung/neil/releases/latest/download/install.sh"));
    assert!(html.contains("github.com/urbanisierung/neil/releases/latest/download/install.ps1"));
    assert!(
        !html.contains("data:image/png"),
        "screenshots must be files, not data URIs"
    );
    for shot in [
        "302-stage-triage-ask.png",
        "366-stage-triage-light.png",
        "307-stage-stray-key-lock.png",
    ] {
        assert!(out().join("screenshots").join(shot).is_file(), "{shot}");
    }
    assert!(out().join("_headers").is_file() && out().join("404.html").is_file());
}
