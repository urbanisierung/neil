//! Pure helpers for the site build. No I/O, so they are unit-tested here.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

pub const REPO: &str = "urbanisierung/neil";
pub const GH: &str = "https://github.com/urbanisierung/neil";
pub const BLOB: &str = "https://github.com/urbanisierung/neil/blob/main/";
pub const RAW: &str = "https://raw.githubusercontent.com/urbanisierung/neil/main/";

/// `docs/CONFIG.md` -> `config`, `docs/SLACK_THREADS.md` -> `slack-threads`.
pub fn slug_of(file: &str) -> String {
    let base = file.rsplit('/').next().unwrap_or(file);
    let stem = base.strip_suffix(".md").unwrap_or(base).to_lowercase();
    let mut out = String::new();
    let mut dash = false;
    for c in stem.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out
}

/// GitHub-style heading id, unique within `seen`. `text` is plain text (no tags).
pub fn heading_id(text: &str, seen: &mut BTreeMap<String, usize>) -> String {
    let kept: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == '-')
        .collect();
    let mut base = kept.split_whitespace().collect::<Vec<_>>().join("-");
    if base.is_empty() {
        base = "section".into();
    }
    let n = seen.entry(base.clone()).or_insert(0);
    let id = if *n == 0 {
        base.clone()
    } else {
        format!("{base}-{n}")
    };
    *n += 1;
    id
}

pub fn escape_html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

/// Removes tags and decodes the few entities the Markdown renderer writes.
pub fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// `a/b/../c` -> `a/c`; `None` when the path climbs above its root.
fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// Rewrites a link or image target found in a Markdown file. `from` is the repo-relative path
/// of that file; `docs_by_path` maps repo-relative Markdown paths to slugs. Docs become site
/// URLs, screenshots become `/screenshots/*`, any other repo file points at GitHub.
pub fn rewrite_url(
    href: &str,
    from: &str,
    docs_by_path: &BTreeMap<String, String>,
    image: bool,
) -> String {
    let absolute = href.is_empty()
        || href.starts_with('#')
        || href.starts_with('/')
        || href.split_once(':').is_some_and(|(scheme, _)| {
            !scheme.is_empty()
                && scheme
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        });
    if absolute {
        return href.to_string();
    }
    let (file, hash) = href.split_once('#').unwrap_or((href, ""));
    let dir = from.rsplit_once('/').map_or("", |(d, _)| d);
    let Some(target) = normalize(&format!("{dir}/{file}")) else {
        return href.to_string();
    };
    let frag = if hash.is_empty() {
        String::new()
    } else {
        format!("#{hash}")
    };
    if !image && let Some(slug) = docs_by_path.get(&target) {
        return format!("/docs/{slug}/{frag}");
    }
    if let Some(name) = target.strip_prefix("docs/screenshots/") {
        return format!("/screenshots/{}", name.rsplit('/').next().unwrap_or(name));
    }
    format!("{}{target}{frag}", if image { RAW } else { BLOB })
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Nav {
    #[serde(default)]
    pub groups: Vec<NavGroup>,
    #[serde(default)]
    pub other: Option<String>,
    #[serde(default)]
    pub titles: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NavGroup {
    pub title: String,
    pub items: Vec<String>,
}

/// Orders docs for the sidebar. Slugs listed in `nav.groups` come first, in that order;
/// listed slugs without a doc are skipped; docs that are not listed land in `nav.other`.
pub fn order_nav(nav: &Nav, slugs: &[String]) -> Vec<NavGroup> {
    let have: BTreeSet<&String> = slugs.iter().collect();
    let mut used = BTreeSet::new();
    let mut groups = Vec::new();
    for g in &nav.groups {
        let items: Vec<String> = g
            .items
            .iter()
            .filter(|s| have.contains(s) && used.insert((*s).clone()))
            .cloned()
            .collect();
        if !items.is_empty() {
            groups.push(NavGroup {
                title: g.title.clone(),
                items,
            });
        }
    }
    let rest: Vec<String> = have
        .into_iter()
        .filter(|s| !used.contains(*s))
        .cloned()
        .collect();
    if !rest.is_empty() {
        groups.push(NavGroup {
            title: nav.other.clone().unwrap_or_else(|| "More".into()),
            items: rest,
        });
    }
    groups
}

/// Width and height of a PNG from its IHDR chunk.
pub fn png_size(buf: &[u8]) -> Option<(u32, u32)> {
    if buf.len() < 24 || &buf[1..4] != b"PNG" {
        return None;
    }
    let w = u32::from_be_bytes(buf[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(buf[20..24].try_into().ok()?);
    Some((w, h))
}

/// FNV-1a 64, the hash cascivo-web uses for asset names; first 8 hex digits.
pub fn short_hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")[..8].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_of_lowercases_the_basename() {
        assert_eq!(slug_of("docs/CONFIG.md"), "config");
        assert_eq!(slug_of("site/docs/getting-started.md"), "getting-started");
        assert_eq!(slug_of("docs/SLACK_THREADS.md"), "slack-threads");
    }

    #[test]
    fn heading_id_is_unique_per_page() {
        let mut seen = BTreeMap::new();
        assert_eq!(heading_id("1. Who uses it?", &mut seen), "1-who-uses-it");
        assert_eq!(heading_id("Install", &mut seen), "install");
        assert_eq!(heading_id("Install", &mut seen), "install-1");
        assert_eq!(heading_id("???", &mut seen), "section");
    }

    #[test]
    fn rewrite_url_maps_docs_screenshots_and_repo_files() {
        let docs = BTreeMap::from([
            ("docs/CONFIG.md".to_string(), "config".to_string()),
            ("site/docs/install.md".to_string(), "install".to_string()),
        ]);
        let r = |h: &str, f: &str, i: bool| rewrite_url(h, f, &docs, i);
        assert_eq!(
            r("CONFIG.md#layering", "docs/SECURITY.md", false),
            "/docs/config/#layering"
        );
        assert_eq!(r("install.md", "site/docs/faq.md", false), "/docs/install/");
        assert_eq!(
            r("../../docs/CONFIG.md", "site/docs/faq.md", false),
            "/docs/config/"
        );
        assert_eq!(
            r("screenshots/302-stage-triage-ask.png", "docs/UX.md", true),
            "/screenshots/302-stage-triage-ask.png"
        );
        assert_eq!(
            r("../examples/neil.toml", "docs/CONFIG.md", false),
            format!("{BLOB}examples/neil.toml")
        );
        assert_eq!(
            r("../assets/x.png", "docs/UX.md", true),
            format!("{RAW}assets/x.png")
        );
        assert_eq!(
            r("MISSING.md", "docs/UX.md", false),
            format!("{BLOB}docs/MISSING.md")
        );
        for abs in ["https://example.com", "#top", "/docs/", "mailto:a@b.c"] {
            assert_eq!(r(abs, "docs/UX.md", false), abs);
        }
        assert_eq!(r("../../../x.md", "docs/UX.md", false), "../../../x.md");
    }

    #[test]
    fn order_nav_skips_missing_docs_and_appends_unlisted_ones() {
        let nav = Nav {
            groups: vec![
                NavGroup {
                    title: "Start".into(),
                    items: vec!["install".into(), "profiles".into()],
                },
                NavGroup {
                    title: "Empty".into(),
                    items: vec!["backup".into()],
                },
            ],
            other: Some("More".into()),
            titles: BTreeMap::new(),
        };
        let slugs: Vec<String> = ["zeta", "install", "alpha"].map(String::from).to_vec();
        assert_eq!(
            order_nav(&nav, &slugs),
            vec![
                NavGroup {
                    title: "Start".into(),
                    items: vec!["install".into()]
                },
                NavGroup {
                    title: "More".into(),
                    items: vec!["alpha".into(), "zeta".into()]
                },
            ]
        );
    }

    #[test]
    fn png_size_reads_ihdr() {
        let mut b = vec![0u8; 24];
        b[..4].copy_from_slice(b"\x89PNG");
        b[16..20].copy_from_slice(&1440u32.to_be_bytes());
        b[20..24].copy_from_slice(&900u32.to_be_bytes());
        assert_eq!(png_size(&b), Some((1440, 900)));
        assert_eq!(png_size(b"nope"), None);
    }

    #[test]
    fn strip_tags_and_escape() {
        assert_eq!(strip_tags("<code>a &amp; b</code> c"), "a & b c");
        assert_eq!(escape_html("<a \"b\">&"), "&lt;a &quot;b&quot;&gt;&amp;");
    }
}
