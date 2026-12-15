use crate::engine::{CellRef, Color, VtEngine};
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

fn key(c: &CellRef<'_>, cursor: bool) -> Key {
    (c.fg, c.bg, c.bold, c.italic, c.underline, c.inverse, cursor)
}

fn open(k: &Key, p: &str, out: &mut String) {
    let (fg, bg, b, i, u, inv, cur) = *k;
    // Written straight into `out`: no class list or style string per span.
    out.push_str("<span");
    let mut first = true;
    let mut class = |out: &mut String, name: std::fmt::Arguments<'_>| {
        out.push_str(if first { " class=\"" } else { " " });
        first = false;
        let _ = out.write_fmt(name);
    };
    if let Color::Idx(n) = fg {
        class(out, format_args!("{p}-fg-{n}"));
    }
    if let Color::Idx(n) = bg {
        class(out, format_args!("{p}-bg-{n}"));
    }
    for (on, c) in [(b, "b"), (i, "i"), (u, "u"), (inv, "inv"), (cur, "cursor")] {
        if on {
            class(out, format_args!("{p}-{c}"));
        }
    }
    if !first {
        out.push('"');
    }
    let rgb_fg = matches!(fg, Color::Rgb(..));
    let rgb_bg = matches!(bg, Color::Rgb(..));
    if rgb_fg || rgb_bg {
        out.push_str(" style=\"");
        if let Color::Rgb(r, g, b) = fg {
            let _ = write!(out, "color:#{r:02x}{g:02x}{b:02x};");
        }
        if let Color::Rgb(r, g, b) = bg {
            let _ = write!(out, "background-color:#{r:02x}{g:02x}{b:02x};");
        }
        out.push('"');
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
    // ~40 bytes of markup per cell is a fair first guess; avoids most regrowth.
    let mut out = String::with_capacity(usize::from(rows) * usize::from(size.cols) * 4 + 64);
    let _ = write!(out, "<pre class=\"{p}\">");
    for r in 0..rows {
        let _ = write!(out, "<div class=\"{p}-row\">");
        let mut cur: Option<Key> = None;
        // `(col, was a single wide char)` of the previous cell, for wide continuations.
        let mut prev: Option<(u16, bool)> = None;
        vt.for_row_cells(r, &mut |c, cell| {
            let prev_wide = prev.is_some_and(|(pc, w)| c > 0 && pc == c - 1 && w);
            prev = Some((c, is_wide(cell.ch) && cell.ch.chars().count() == 1));
            if cell.ch.is_empty() && prev_wide {
                return; // wide continuation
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
                esc(cell.ch, &mut out);
            }
        });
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
