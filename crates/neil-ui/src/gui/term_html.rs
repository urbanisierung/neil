//! The terminal's markup into DOM nodes, without an HTML parser (docs/design/native/03-plan.md,
//! P0.5). The terminal is the only `dangerous_inner_html` in the app, and its markup is
//! Neil's own (`neil_vt::html`): `<pre>`, `<div>` and `<span>` with double-quoted
//! `class` and `style` attributes, and the four entities that `esc` writes. This reads
//! exactly that shape, so dioxus-native's `html` feature (html5ever, ~0.8 MB) stays off.
//!
//! Anything else is kept as text: a stray `<` or `&` is shown, never run. Unclosed tags close
//! at the end; a closing tag with no open element is dropped.
use blitz_dom::{Attribute, DocumentMutator, HtmlParserProvider, LocalName, NodeId, QualName, ns};

/// The window's inner-HTML parser (set through vendor/blitz-shell `HTML_PARSER` in
/// [`super::launch`]).
pub struct TermHtml;

pub fn provider() -> std::sync::Arc<dyn HtmlParserProvider> {
    std::sync::Arc::new(TermHtml)
}

impl HtmlParserProvider for TermHtml {
    fn parse_inner_html<'m, 'doc>(
        &self,
        mutr: &'m mut DocumentMutator<'doc>,
        element_id: NodeId,
        html: &str,
    ) {
        build(html, &mut Mutr(mutr), element_id);
    }
}

/// What the parser does to a tree: a seam for the tests.
pub(crate) trait Sink {
    type Id: Copy;
    fn element(&mut self, name: &str, attrs: Vec<(&str, String)>) -> Self::Id;
    fn text(&mut self, text: &str) -> Self::Id;
    fn append(&mut self, parent: Self::Id, child: Self::Id);
}

struct Mutr<'a, 'doc>(&'a mut DocumentMutator<'doc>);

impl Sink for Mutr<'_, '_> {
    type Id = NodeId;
    fn element(&mut self, name: &str, attrs: Vec<(&str, String)>) -> NodeId {
        let q = |n: &str| QualName::new(None, ns!(html), LocalName::from(n));
        let attrs = attrs
            .into_iter()
            .map(|(n, value)| Attribute { name: q(n), value })
            .collect();
        self.0.create_element(q(name), attrs)
    }
    fn text(&mut self, text: &str) -> NodeId {
        self.0.create_text_node(text)
    }
    fn append(&mut self, parent: NodeId, child: NodeId) {
        self.0.append_children(parent, &[child]);
    }
}

const TAGS: [&str; 3] = ["pre", "div", "span"];

/// Builds `html` under `root`.
pub(crate) fn build<S: Sink>(html: &str, s: &mut S, root: S::Id) {
    let mut stack = vec![root];
    let mut text = String::new();
    let mut rest = html;
    while !rest.is_empty() {
        let Some(at) = rest.find(['<', '&']) else {
            text.push_str(rest);
            break;
        };
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some((n, r)) = entity(rest) {
            text.push(n);
            rest = r;
            continue;
        }
        let Some((tag, r)) = tag(rest) else {
            // Not markup of ours: shown as it is.
            text.push(rest.as_bytes()[0] as char);
            rest = &rest[1..];
            continue;
        };
        rest = r;
        flush(&mut text, s, &stack);
        match tag {
            Tag::Open(name, attrs) => {
                let id = s.element(name, attrs);
                s.append(*stack.last().unwrap_or(&root), id);
                stack.push(id);
            }
            Tag::Close => {
                if stack.len() > 1 {
                    stack.pop();
                }
            }
        }
    }
    flush(&mut text, s, &stack);
}

fn flush<S: Sink>(text: &mut String, s: &mut S, stack: &[S::Id]) {
    if !text.is_empty() {
        let id = s.text(text);
        s.append(stack[stack.len() - 1], id);
        text.clear();
    }
}

fn entity(s: &str) -> Option<(char, &str)> {
    [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&amp;", '&'),
        ("&quot;", '"'),
    ]
    .into_iter()
    .find_map(|(e, c)| s.strip_prefix(e).map(|r| (c, r)))
}

enum Tag<'a> {
    Open(&'a str, Vec<(&'a str, String)>),
    Close,
}

/// `<name attr="v" ...>` or `</name>`; `None` when it is not one of ours.
fn tag(s: &str) -> Option<(Tag<'_>, &str)> {
    let s = s.strip_prefix('<')?;
    if let Some(s) = s.strip_prefix('/') {
        let end = s.find('>')?;
        return TAGS
            .contains(&&s[..end])
            .then(|| (Tag::Close, &s[end + 1..]));
    }
    let n = s.find(['>', ' '])?;
    let name = TAGS.into_iter().find(|t| *t == &s[..n])?;
    let mut s = &s[n..];
    let mut attrs = Vec::new();
    loop {
        s = s.trim_start_matches(' ');
        if let Some(r) = s.strip_prefix('>') {
            return Some((Tag::Open(name, attrs), r));
        }
        let eq = s.find("=\"")?;
        let attr = &s[..eq];
        if attr.is_empty() || !attr.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-') {
            return None;
        }
        let v = &s[eq + 2..];
        let end = v.find('"')?;
        let mut value = String::with_capacity(end);
        let mut raw = &v[..end];
        while let Some(at) = raw.find('&') {
            value.push_str(&raw[..at]);
            match entity(&raw[at..]) {
                Some((c, r)) => {
                    value.push(c);
                    raw = r;
                }
                None => {
                    value.push('&');
                    raw = &raw[at + 1..];
                }
            }
        }
        value.push_str(raw);
        attrs.push((attr, value));
        s = &v[end + 1..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree as text: `name[attrs](children)` and `"text"`.
    #[derive(Default)]
    struct Tree {
        nodes: Vec<(String, Vec<usize>)>,
    }
    impl Sink for Tree {
        type Id = usize;
        fn element(&mut self, name: &str, attrs: Vec<(&str, String)>) -> usize {
            let a: Vec<_> = attrs.iter().map(|(n, v)| format!("{n}={v}")).collect();
            self.nodes
                .push((format!("{name}[{}]", a.join(",")), vec![]));
            self.nodes.len() - 1
        }
        fn text(&mut self, text: &str) -> usize {
            self.nodes.push((format!("{text:?}"), vec![]));
            self.nodes.len() - 1
        }
        fn append(&mut self, parent: usize, child: usize) {
            self.nodes[parent].1.push(child);
        }
    }
    impl Tree {
        fn show(&self, id: usize) -> String {
            let (n, kids) = &self.nodes[id];
            if kids.is_empty() {
                return n.clone();
            }
            let k: Vec<_> = kids.iter().map(|k| self.show(*k)).collect();
            format!("{n}({})", k.join(" "))
        }
    }
    fn parse(html: &str) -> String {
        let mut t = Tree::default();
        t.nodes.push(("root".into(), vec![]));
        build(html, &mut t, 0);
        t.show(0)
    }

    #[test]
    fn reads_the_terminal_markup() {
        assert_eq!(
            parse(
                "<pre class=\"vt\"><div class=\"vt-row\"><span class=\"vt-fg-1 vt-b\">a &lt;b&gt; &amp; &quot;</span>\
                 <span style=\"color:#ff0000;\">x</span></div><div class=\"vt-row\"></div></pre>"
            ),
            "root(pre[class=vt](div[class=vt-row](span[class=vt-fg-1 vt-b](\"a <b> & \\\"\") \
             span[style=color:#ff0000;](\"x\")) div[class=vt-row]))"
        );
    }

    #[test]
    fn foreign_markup_is_text() {
        assert_eq!(parse("plain"), "root(\"plain\")");
        assert_eq!(
            parse("<script>x</script>&nbsp;<b>"),
            "root(\"<script>x</script>&nbsp;<b>\")"
        );
        assert_eq!(parse("<span onclick=x>y"), "root(\"<span onclick=x>y\")");
        // Unclosed: closes at the end. A stray close: dropped.
        assert_eq!(parse("</div><pre>a"), "root(pre[](\"a\"))");
    }

    /// In a document, as the window sets it up (`HTML_PARSER`): the terminal's inner HTML,
    /// whole and as keyed rows (`Terminal`'s HTML-only path), becomes the DOM text.
    #[test]
    fn a_document_reads_the_terminal_markup() {
        use blitz_dom::Document as _;
        use dioxus::prelude::*;
        use dioxus_native::{DioxusDocument, DocumentConfig};
        static HTML: GlobalSignal<String> = Signal::global(String::new);
        #[component]
        fn Host() -> Element {
            let h = HTML();
            let rows = crate::gui::terminal::term_rows(&h).unwrap_or_default();
            rsx! {
                div { id: "whole", dangerous_inner_html: "{h}" }
                div { id: "rows",
                    for (k , r) in rows {
                        div { key: "{k}", dangerous_inner_html: "{r}" }
                    }
                }
            }
        }
        let cfg = DocumentConfig {
            html_parser_provider: Some(provider()),
            ..Default::default()
        };
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), cfg);
        doc.initial_build();
        let page = |rows: &[&str]| {
            let mut h = String::from("<pre class=\"vt\">");
            for r in rows {
                h.push_str(&format!(
                    "<div class=\"vt-row\"><span class=\"vt-b\">{r}</span></div>"
                ));
            }
            h + "</pre>"
        };
        for (rows, want) in [
            (&["a &lt;b&gt;", "two"][..], "a <b>two"),
            (&["two", "x &amp; y"][..], "twox & y"),
            (&[][..], ""),
        ] {
            doc.vdom.in_runtime(|| *HTML.write() = page(rows));
            doc.poll(None);
            let d = doc.inner.borrow();
            for id in ["#whole", "#rows"] {
                let n = d.query_selector(id).unwrap().expect("the host");
                assert_eq!(d.get_node(n).unwrap().text_content(), want, "{id}");
            }
        }
    }

    #[test]
    fn the_vt_renderer_round_trips() {
        use neil_vt::Size;
        use neil_vt::html::{HtmlOpts, render_html};
        let mut vt = neil_vt::new_engine(Size { rows: 2, cols: 8 });
        vt.feed(b"\x1b[31ma<&>\x1b[0m b");
        let out = parse(&render_html(&*vt, &HtmlOpts::default()));
        assert!(
            out.starts_with("root(pre[class=vt](div[class=vt-row]("),
            "{out}"
        );
        assert!(out.contains("span[class=vt-fg-1](\"a<&>\")"), "{out}");
    }
}
