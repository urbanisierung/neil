//! HTML post-processing of rendered pages: heading ids and the table of contents, link
//! rewriting inside doc articles, section anchors on the landing page, screenshot sizes.

use std::collections::{BTreeMap, BTreeSet};

use crate::util::{escape_html, heading_id, rewrite_url, strip_tags};

/// Marker in the doc layout that is replaced by the "On this page" list.
pub const TOC_MARK: &str = "<!--toc-->";
const ARTICLE_OPEN: &str = "<article class=\"prose\">";

/// Applies `f(attr, value)` to every `href="…"` and `src="…"` attribute value in `html`.
pub fn map_urls(html: &str, f: impl Fn(&str, &str) -> String) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let next = ["href=\"", "src=\""]
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        let Some((i, pat)) = next else { break };
        let boundary = i == 0 || rest.as_bytes()[i - 1].is_ascii_whitespace();
        let start = i + pat.len();
        let Some(len) = rest[start..].find('"') else {
            break;
        };
        out.push_str(&rest[..start]);
        let value = &rest[start..start + len];
        if boundary {
            out.push_str(&f(&pat[..pat.len() - 2], value));
        } else {
            out.push_str(value);
        }
        rest = &rest[start + len..];
    }
    out.push_str(rest);
    out
}

/// One doc page: rewrites relative links in the article, gives headings ids and anchors,
/// wraps tables for horizontal scrolling, and fills the table of contents.
pub fn doc_page(html: &str, from: &str, docs_by_path: &BTreeMap<String, String>) -> String {
    let Some(a) = html.find(ARTICLE_OPEN) else {
        return html.to_string();
    };
    let Some(b) = html[a..].find("</article>").map(|b| a + b) else {
        return html.to_string();
    };
    let article = map_urls(&html[a..b], |attr, v| {
        let decoded = v.replace("&amp;", "&");
        escape_html(&rewrite_url(&decoded, from, docs_by_path, attr == "src"))
            .replace("&quot;", "%22")
    });
    let (article, toc) = headings(&article);
    let article = article
        .replace("<table>", "<div class=\"table-wrap\"><table>")
        .replace("</table>", "</table></div>")
        // Column alignment as a data attribute: the CSP allows no style attributes.
        .replace(" style=\"text-align: left\"", " data-align=\"left\"")
        .replace(" style=\"text-align: center\"", " data-align=\"center\"")
        .replace(" style=\"text-align: right\"", " data-align=\"right\"");
    let toc_html = if toc.len() > 1 {
        let items: String = toc
            .iter()
            .map(|(id, text)| format!("<li><a href=\"#{id}\">{text}</a></li>"))
            .collect();
        format!("<p class=\"side-label\">On this page</p><ul>{items}</ul>")
    } else {
        String::new()
    };
    format!("{}{article}{}", &html[..a], &html[b..]).replacen(TOC_MARK, &toc_html, 1)
}

/// Adds `id` and an anchor link to `<h1>`…`<h6>` (without attributes); returns the h2 list.
pub fn headings(html: &str) -> (String, Vec<(String, String)>) {
    let mut seen = BTreeMap::new();
    let mut toc = Vec::new();
    let mut out = String::with_capacity(html.len() + 256);
    let mut rest = html;
    while let Some(i) = rest.find("<h") {
        let b = rest.as_bytes();
        let level = b.get(i + 2).copied().unwrap_or(0);
        if !(b'1'..=b'6').contains(&level) || b.get(i + 3) != Some(&b'>') {
            out.push_str(&rest[..i + 2]);
            rest = &rest[i + 2..];
            continue;
        }
        let close = format!("</h{}>", level as char);
        let Some(end) = rest[i + 4..].find(&close).map(|e| i + 4 + e) else {
            break;
        };
        let inner = &rest[i + 4..end];
        let text = strip_tags(inner);
        let id = heading_id(&text, &mut seen);
        if level == b'2' {
            toc.push((id.clone(), escape_html(&text)));
        }
        let anchor = if level > b'1' {
            format!(" <a class=\"anchor\" href=\"#{id}\" aria-label=\"Link to this section\">#</a>")
        } else {
            String::new()
        };
        out.push_str(&rest[..i]);
        out.push_str(&format!(
            "<h{l} id=\"{id}\">{inner}{anchor}</h{l}>",
            l = level as char
        ));
        rest = &rest[end + close.len()..];
    }
    out.push_str(rest);
    (out, toc)
}

/// `<section … aria-label="Install">` (cascivo `section "Install"`) gets `id="install"`, so the
/// navigation can link to `/#install`.
pub fn section_ids(html: &str) -> String {
    let mut seen = BTreeMap::new();
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let pat = "<section class=\"cv-section-section\" aria-label=\"";
    while let Some(i) = rest.find(pat) {
        let start = i + pat.len();
        let Some(len) = rest[start..].find('"') else {
            break;
        };
        let label = &rest[start..start + len];
        let id = heading_id(&strip_tags(label), &mut seen);
        out.push_str(&rest[..i]);
        out.push_str(&format!("<section id=\"{id}\""));
        out.push_str(&pat["<section".len()..]);
        rest = &rest[start..];
    }
    out.push_str(rest);
    out
}

/// Screenshot `<img src="/screenshots/NAME">` tags: adds intrinsic `width`/`height` (from
/// `size`), `loading="lazy"` (eager for images before byte `eager_before`) and
/// `decoding="async"`. Records which names were used and which were not found.
pub fn screenshots(
    html: &str,
    size: impl Fn(&str) -> Option<(u32, u32)>,
    eager_before: usize,
    used: &mut BTreeSet<String>,
    missing: &mut BTreeSet<String>,
) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut offset = 0;
    while let Some(i) = rest.find("<img") {
        let Some(len) = rest[i..].find('>') else {
            break;
        };
        let tag = &rest[i..i + len];
        out.push_str(&rest[..i]);
        let name = tag
            .split_once("src=\"/screenshots/")
            .and_then(|(_, r)| r.split_once('"'))
            .map(|(n, _)| n.to_string());
        let mut tag = tag.to_string();
        if let Some(name) = name {
            match size(&name) {
                Some((w, h)) => {
                    used.insert(name);
                    if !tag.contains(" width=") {
                        tag.push_str(&format!(" width=\"{w}\" height=\"{h}\""));
                    }
                    if !tag.contains(" loading=") {
                        let eager = offset + i < eager_before;
                        tag.push_str(if eager {
                            " loading=\"eager\""
                        } else {
                            " loading=\"lazy\""
                        });
                    }
                    if !tag.contains(" decoding=") {
                        tag.push_str(" decoding=\"async\"");
                    }
                }
                None => {
                    missing.insert(name);
                }
            }
        }
        out.push_str(&tag);
        offset += i + len;
        rest = &rest[i + len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_get_ids_anchors_and_toc() {
        let (h, toc) = headings("<h1>Title</h1><h2>A <code>b</code></h2><h2>A b</h2><hr>");
        assert!(h.starts_with("<h1 id=\"title\">Title</h1>"), "{h}");
        assert!(h.contains("<h2 id=\"a-b\">A <code>b</code> <a class=\"anchor\" href=\"#a-b\""));
        assert!(h.contains("<h2 id=\"a-b-1\">"));
        assert!(h.ends_with("<hr>"));
        assert_eq!(toc.len(), 2);
    }

    #[test]
    fn doc_links_are_rewritten_only_inside_the_article() {
        let docs = BTreeMap::from([("docs/CONFIG.md".to_string(), "config".to_string())]);
        let html = format!(
            "<a href=\"CONFIG.md\">x</a>{ARTICLE_OPEN}<p><a href=\"CONFIG.md#a\">c</a><img src=\"screenshots/1.png\" alt=\"\"></p><table></table></article><aside>{TOC_MARK}</aside>"
        );
        let out = doc_page(&html, "docs/UX.md", &docs);
        assert!(out.starts_with("<a href=\"CONFIG.md\">"), "{out}");
        assert!(out.contains("href=\"/docs/config/#a\""), "{out}");
        assert!(out.contains("src=\"/screenshots/1.png\""), "{out}");
        assert!(out.contains("<div class=\"table-wrap\"><table>"), "{out}");
        assert!(!out.contains(TOC_MARK));
    }

    #[test]
    fn sections_get_ids() {
        let s =
            section_ids("<section class=\"cv-section-section\" aria-label=\"Install\" data-x><p>");
        assert_eq!(
            s,
            "<section id=\"install\" class=\"cv-section-section\" aria-label=\"Install\" data-x><p>"
        );
    }

    #[test]
    fn screenshots_get_sizes_and_loading() {
        let mut used = BTreeSet::new();
        let mut missing = BTreeSet::new();
        let html = "<img src=\"/screenshots/a.png\" alt=\"a\"><p><img src=\"/screenshots/b.png\"><img src=\"/screenshots/zz.png\">";
        let out = screenshots(
            html,
            |n| (n != "zz.png").then_some((10, 5)),
            5,
            &mut used,
            &mut missing,
        );
        assert!(out.starts_with("<img src=\"/screenshots/a.png\" alt=\"a\" width=\"10\" height=\"5\" loading=\"eager\" decoding=\"async\">"), "{out}");
        assert!(
            out.contains("b.png\" width=\"10\" height=\"5\" loading=\"lazy\""),
            "{out}"
        );
        assert_eq!(used.len(), 2);
        assert!(missing.contains("zz.png"));
    }
}
