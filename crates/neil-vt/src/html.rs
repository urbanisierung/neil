use crate::engine::{Cell, Color, VtEngine};
use std::fmt::Write;

pub struct HtmlOpts {
    pub class_prefix: &'static str,
    pub show_cursor: bool,
}

impl Default for HtmlOpts {
    fn default() -> Self {
        Self {
            class_prefix: "vt",
            show_cursor: true,
        }
    }
}

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

type Key = (Color, Color, bool, bool, bool, bool, bool);

fn key(c: &Cell, cursor: bool) -> Key {
    (c.fg, c.bg, c.bold, c.italic, c.underline, c.inverse, cursor)
}

fn open(k: &Key, p: &str, out: &mut String) {
    let (fg, bg, b, i, u, inv, cur) = *k;
    let mut cls: Vec<String> = vec![];
    let mut style = String::new();
    match fg {
        Color::Idx(n) => cls.push(format!("{p}-fg-{n}")),
        Color::Rgb(r, g, b) => {
            let _ = write!(style, "color:#{r:02x}{g:02x}{b:02x};");
        }
        Color::Default => {}
    }
    match bg {
        Color::Idx(n) => cls.push(format!("{p}-bg-{n}")),
        Color::Rgb(r, g, b) => {
            let _ = write!(style, "background-color:#{r:02x}{g:02x}{b:02x};");
        }
        Color::Default => {}
    }
    for (on, c) in [(b, "b"), (i, "i"), (u, "u"), (inv, "inv"), (cur, "cursor")] {
        if on {
            cls.push(format!("{p}-{c}"));
        }
    }
    out.push_str("<span");
    if !cls.is_empty() {
        let _ = write!(out, " class=\"{}\"", cls.join(" "));
    }
    if !style.is_empty() {
        let _ = write!(out, " style=\"{style}\"");
    }
    out.push('>');
}

pub fn render_html(vt: &dyn VtEngine, o: &HtmlOpts) -> String {
    render_rows(vt, o, vt.size().rows)
}

/// Rows in use: through the last non-blank row or the cursor row, whichever is lower.
pub fn used_rows(vt: &dyn VtEngine) -> u16 {
    let size = vt.size();
    let last = (0..size.rows)
        .rev()
        .find(|r| !vt.row_text(*r).trim().is_empty())
        .map_or(0, |r| r + 1);
    last.max(vt.cursor().0 + 1).min(size.rows)
}

/// Like [`render_html`] without the blank rows below the content (the pane pins the tail).
pub fn render_html_trimmed(vt: &dyn VtEngine, o: &HtmlOpts) -> String {
    render_rows(vt, o, used_rows(vt))
}

fn render_rows(vt: &dyn VtEngine, o: &HtmlOpts, rows: u16) -> String {
    let p = o.class_prefix;
    let size = vt.size();
    let (cr, cc) = vt.cursor();
    let mut out = format!("<pre class=\"{p}\">");
    for r in 0..rows {
        let _ = write!(out, "<div class=\"{p}-row\">");
        let mut cur: Option<Key> = None;
        for c in 0..size.cols {
            let Some(cell) = vt.cell(r, c) else { continue };
            if cell.ch.is_empty()
                && c > 0
                && vt
                    .cell(r, c - 1)
                    .is_some_and(|x| x.ch.chars().count() == 1 && is_wide(&x.ch))
            {
                continue; // wide continuation
            }
            let k = key(&cell, o.show_cursor && r == cr && c == cc);
            if cur != Some(k) {
                if cur.is_some() {
                    out.push_str("</span>");
                }
                open(&k, p, &mut out);
                cur = Some(k);
            }
            if cell.ch.is_empty() {
                out.push(' ');
            } else {
                esc(&cell.ch, &mut out);
            }
        }
        if cur.is_some() {
            out.push_str("</span>");
        }
        out.push_str("</div>");
    }
    out.push_str("</pre>");
    out
}

fn is_wide(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| (c as u32) >= 0x1100 && !c.is_ascii())
        && s.chars().next().is_some_and(|c| {
            let u = c as u32;
            (0x1100..=0x115F).contains(&u)
                || (0x2E80..=0xA4CF).contains(&u)
                || (0xAC00..=0xD7A3).contains(&u)
                || (0xF900..=0xFAFF).contains(&u)
                || (0xFE30..=0xFE6F).contains(&u)
                || (0xFF00..=0xFF60).contains(&u)
                || (0x1F300..=0x1FAFF).contains(&u)
        })
}
