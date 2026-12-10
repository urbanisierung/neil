//! Search in terminal history: which match is current and how it is worded. The matches
//! themselves (`back` offsets, newest first) come from `Orchestrator::vt_search` in the GUI
//! shell; this module is the pure part: stepping through them and the header tag.

/// Longest query accepted (typed text beyond it is dropped).
pub const MAX_QUERY: usize = 64;

/// Index of the next (`dir > 0`, older) or previous (`dir < 0`, newer) match, wrapping.
pub fn step(hit: usize, n: usize, dir: i32) -> usize {
    if n == 0 {
        return 0;
    }
    let hit = hit.min(n - 1) as i64;
    (hit + i64::from(dir.signum())).rem_euclid(n as i64) as usize
}

/// Header tag: `match 2/7 · Ctrl+G next`, or `no match for “x”`. `None` without a query.
pub fn label(query: &str, hit: usize, n: usize, next_key: Option<&str>) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    Some(if n == 0 {
        format!(
            "no match for “{}”",
            crate::view::ellipsize(query, 140.0, 12.0, false)
        )
    } else {
        let key = next_key.map(|k| format!(" · {k} next")).unwrap_or_default();
        format!("match {}/{n}{key}", hit.min(n - 1) + 1)
    })
}

/// Lines in `text` as the toast counts them: trailing blank lines do not count.
pub fn line_count(text: &str) -> usize {
    text.trim_end().lines().count()
}

/// The first `k` of `items` in the order `less` gives, stable (equal items keep their
/// order): a bounded insertion, `O(n·k)`. For the few rows a block or a detail shows (a
/// PR's checks, the moving sessions of the clear frame); far less code than a
/// `sort_by` instantiation per comparator (the release size budget).
pub fn top_by<T: Copy>(items: &[T], k: usize, less: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let at = top_at(items.len(), k, &|a, b| less(&items[a], &items[b]));
    at.into_iter().map(|i| items[i]).collect()
}

/// [`top_by`] on indices, one copy for every item type.
#[inline(never)]
fn top_at(n: usize, k: usize, less: &dyn Fn(usize, usize) -> bool) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for x in 0..n {
        let at = out.iter().position(|&y| less(x, y)).unwrap_or(out.len());
        if at < k {
            out.insert(at, x);
            out.truncate(k);
        }
    }
    out
}

/// The view to show the match at `back` offset `m` (`Orchestrator::vt_search`: the view at
/// `m` shows it on its top row): scrolled `rows - 1 - rows / 3` lines further back, so the
/// match sits a third of the grid above its bottom row. The terminal is drawn pinned to its
/// bottom, and the pane's top (the find line, a card above the terminal) may cover the
/// grid's first rows; the lines after the match show too. A match on the live screen (`0`)
/// stays live; with no grid known (`rows == 0`) the match is the top row.
pub fn back_for(m: usize, rows: usize) -> usize {
    if m == 0 {
        return 0;
    }
    m + rows.saturating_sub(1 + rows / 3)
}

/// The rows of the shown view (`0` is its top row) a search marks: the current match and
/// the other matches it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub current: Option<usize>,
    pub others: Vec<usize>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.current.is_none() && self.others.is_empty()
    }
}

/// [`needle`] for a painter (the terminal surface marks the same cells as [`mark_html`]).
pub fn needle_chars(query: &str) -> Vec<char> {
    needle(query)
}

/// [`found`] for a painter: which chars of a row's text `q` (a [`needle_chars`]) covers.
pub fn found_chars(t: &[char], q: &[char]) -> Vec<bool> {
    found(t, q)
}

/// The query as `neil_vt::search` matches it: trimmed, case-insensitive (per char).
fn needle(query: &str) -> Vec<char> {
    query.trim().chars().map(low).collect()
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Where `q` is in `t` (non-overlapping, from the left), as one flag per char of `t`.
fn found(t: &[char], q: &[char]) -> Vec<bool> {
    let mut on = vec![false; t.len()];
    let n = q.len();
    let mut i = 0;
    while n > 0 && i + n <= t.len() {
        if t[i..i + n].iter().zip(q).all(|(a, b)| low(*a) == *b) {
            on[i..i + n].fill(true);
            i += n;
        } else {
            i += 1;
        }
    }
    on
}

/// The rows to mark in the view `back` lines back (the snapshot's real offset), from the
/// matches (`back` offsets, newest first) and the current one (`hit`). By contract the
/// view `back` shows the match at offset `m > 0` on row `back - m`, and live-screen line
/// `j` on row `back + j`; matches on the live screen are all offset `0`, so their rows
/// come from `screen` (the live screen's text), the newest of them being the current one
/// when `hit` is a `0`. Rows below the grid are the caller's to drop.
pub fn marks(query: &str, matches: &[usize], hit: usize, back: usize, screen: &str) -> Marks {
    let q = needle(query);
    let mut m = Marks::default();
    if q.is_empty() || matches.is_empty() {
        return m;
    }
    let cur = matches[hit.min(matches.len() - 1)];
    let mut rows: Vec<usize> = vec![];
    for &x in matches {
        if x > 0 && x <= back {
            rows.push(back - x);
        }
    }
    if cur > 0 && cur <= back {
        m.current = Some(back - cur);
    }
    if matches.contains(&0) {
        for (j, l) in screen.lines().enumerate() {
            if found(&l.chars().collect::<Vec<_>>(), &q).contains(&true) {
                rows.push(back + j);
                if cur == 0 {
                    m.current = Some(back + j);
                }
            }
        }
    }
    rows.sort_unstable();
    rows.dedup();
    rows.retain(|r| Some(*r) != m.current);
    m.others = rows;
    m
}

/// A search to mark on the terminal the window draws: the query, its matches (`back`
/// offsets, newest first) and the current one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hits {
    pub query: String,
    pub matches: Vec<usize>,
    pub hit: usize,
}

impl Hits {
    /// The snapshot's HTML with this search marked ([`marks`], [`mark_html`]): `back` is
    /// the snapshot's real offset, `screen` its live screen's text.
    pub fn mark(&self, html: &str, back: usize, screen: &str) -> String {
        let m = marks(&self.query, &self.matches, self.hit, back, screen);
        mark_html(html, &self.query, &m)
    }
}

const ROW: &str = "<div class=\"vt-row\">";

/// Rows in a terminal's HTML (`neil_vt::html`).
pub fn rows_of(html: &str) -> usize {
    html.matches(ROW).count()
}

/// The terminal's HTML (`neil_vt::html`: one `vt-row` div per row, spans of escaped
/// text) with the marked rows classed — `vt-match` the current one, `vt-hit` the others —
/// and the query's text in them wrapped in `<span class="vt-q">`. Other rows are
/// untouched. One pass over the HTML, as the classic layout's row mark.
pub fn mark_html(html: &str, query: &str, marks: &Marks) -> String {
    let q = needle(query);
    if marks.is_empty() || q.is_empty() {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len() + 256);
    let mut rest = html;
    let mut r = 0;
    while let Some(at) = rest.find(ROW) {
        out.push_str(&rest[..at]);
        rest = &rest[at + ROW.len()..];
        let class = if marks.current == Some(r) {
            Some("vt-match")
        } else if marks.others.contains(&r) {
            Some("vt-hit")
        } else {
            None
        };
        r += 1;
        let Some(c) = class else {
            out.push_str(ROW);
            continue;
        };
        let end = rest.find("</div>").unwrap_or(rest.len());
        out.push_str("<div class=\"vt-row ");
        out.push_str(c);
        out.push_str("\">");
        highlight(&rest[..end], &q, &mut out);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The next piece of a row's HTML: its length, and the char of text it decodes to (`None`
/// for a tag).
fn bit(rest: &str) -> (usize, Option<char>) {
    let Some(c) = rest.chars().next() else {
        return (0, None);
    };
    if c == '<' {
        return (rest.find('>').map_or(rest.len(), |e| e + 1), None);
    }
    for (e, d) in [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&amp;", '&'),
        ("&quot;", '"'),
    ] {
        if rest.starts_with(e) {
            return (e.len(), Some(d));
        }
    }
    (c.len_utf8(), Some(c))
}

/// A row's inner HTML with the text that matches `q` wrapped in `vt-q` spans, closed
/// before every tag and opened again after it, so the markup stays nested.
fn highlight(row: &str, q: &[char], out: &mut String) {
    let mut text = vec![];
    let mut i = 0;
    while i < row.len() {
        let (n, c) = bit(&row[i..]);
        text.extend(c);
        i += n;
    }
    let on = found(&text, q);
    let (mut open, mut i, mut t) = (false, 0, 0);
    while i < row.len() {
        let (n, c) = bit(&row[i..]);
        // A tag closes the span; text opens or closes it where the match starts or ends.
        let want = c.is_some() && on[t];
        if want != open {
            out.push_str(if want {
                "<span class=\"vt-q\">"
            } else {
                "</span>"
            });
            open = want;
        }
        out.push_str(&row[i..i + n]);
        t += usize::from(c.is_some());
        i += n;
    }
    if open {
        out.push_str("</span>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_match_sits_a_third_above_the_bottom() {
        // A 30-row grid: the match at 40 back is on row 19 of the view 59 back.
        assert_eq!(back_for(40, 30), 59);
        assert_eq!(back_for(40, 30) - 40, 30 - 1 - 10);
        assert_eq!(back_for(0, 30), 0, "a match on the live screen stays live");
        assert_eq!(back_for(40, 0), 40, "no grid known: the top row");
    }

    #[test]
    fn marks_follow_the_offsets_and_the_live_screen() {
        // View 59 back, 30 rows: matches 40 and 50 are on rows 19 and 9; 90 is off it.
        let m = marks("Err", &[40, 50, 90], 0, 59, "");
        assert_eq!(
            m,
            Marks {
                current: Some(19),
                others: vec![9]
            }
        );
        // The current one is the older match now.
        assert_eq!(marks("err", &[40, 50], 1, 59, "").current, Some(9));
        // Live view: every live-screen row with the query; the newest is the current one.
        let screen = "ok\nan ERR here\nfine\nerr again";
        let m = marks(" err ", &[0, 12], 0, 0, screen);
        assert_eq!(
            m,
            Marks {
                current: Some(3),
                others: vec![1]
            }
        );
        // Scrolled 2 back: live line j is row 2 + j; match 1 back is row 1.
        let m = marks("err", &[0, 1], 1, 2, screen);
        assert_eq!(
            m,
            Marks {
                current: Some(1),
                others: vec![3, 5]
            }
        );
        assert!(marks("", &[4], 0, 4, "").is_empty(), "no query, no marks");
        assert!(
            marks("err", &[], 0, 4, "err").is_empty(),
            "no matches, no marks"
        );
    }

    #[test]
    fn mark_html_classes_rows_and_wraps_the_matched_text() {
        let html = "<pre class=\"vt\"><div class=\"vt-row\"><span>a TE</span><span class=\"vt-fg-2\">st &amp; b</span></div>\
            <div class=\"vt-row\"><span>test</span></div><div class=\"vt-row\"><span>x</span></div></pre>";
        assert_eq!(rows_of(html), 3);
        let m = Marks {
            current: Some(0),
            others: vec![1],
        };
        assert_eq!(
            mark_html(html, "test", &m),
            "<pre class=\"vt\"><div class=\"vt-row vt-match\"><span>a <span class=\"vt-q\">TE</span></span>\
             <span class=\"vt-fg-2\"><span class=\"vt-q\">st</span> &amp; b</span></div>\
             <div class=\"vt-row vt-hit\"><span><span class=\"vt-q\">test</span></span></div>\
             <div class=\"vt-row\"><span>x</span></div></pre>"
        );
        // An escaped char is one char of the text.
        let h = "<div class=\"vt-row\"><span>a &lt;b&gt;</span></div>";
        let one = Marks {
            current: Some(0),
            others: vec![],
        };
        assert_eq!(
            mark_html(h, "<b>", &one),
            "<div class=\"vt-row vt-match\"><span>a <span class=\"vt-q\">&lt;b&gt;</span></span></div>"
        );
        assert_eq!(
            mark_html(h, "x", &Marks::default()),
            h,
            "no marks: as it was"
        );
    }
}
