//! Read-only search in a terminal's history (scrollback + live screen), on frozen copies:
//! the live screen is never scrolled, so probes, guards and answers are unaffected.
use crate::engine::VtEngine;

/// Longest query accepted (longer: no matches).
pub const MAX_QUERY: usize = 200;
/// Most matches reported.
pub const MAX_MATCHES: usize = 500;

/// Lines containing `query` (case-insensitive, per screen row), newest first, as the
/// `back` offset (for [`VtEngine::scrollback_view`]) of the view that shows the match on
/// its top row; matches on the live screen are `0`. Duplicates are merged, at most
/// [`MAX_MATCHES`]. An empty or over-long query matches nothing.
pub fn search(vt: &dyn VtEngine, query: &str) -> Vec<usize> {
    let lines = vt.history_lines();
    let history = lines.len().saturating_sub(usize::from(vt.size().rows));
    search_lines(&lines, history, query)
}

/// [`search`] over lines already copied out with [`VtEngine::history_lines`] (`history` of
/// them are scrollback), so a caller can drop its terminal lock before matching.
pub fn search_lines(lines: &[String], history: usize, query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || q.chars().count() > MAX_QUERY {
        return vec![];
    }
    let mut out: Vec<usize> = vec![];
    for (abs, line) in lines.iter().enumerate().rev() {
        if !line.to_lowercase().contains(&q) {
            continue;
        }
        let back = history.saturating_sub(abs);
        if out.last() != Some(&back) {
            out.push(back);
        }
        if out.len() >= MAX_MATCHES {
            break;
        }
    }
    out
}

/// Plain text of the view whose last row is `back` lines above the live bottom (clamped),
/// rows joined by `\n` as [`VtEngine::screen_text`]; `back == 0` (or an engine without
/// history) is the live screen. Read-only.
pub fn text_at(vt: &dyn VtEngine, back: usize) -> String {
    match (back > 0).then(|| vt.scrollback_view(back)).flatten() {
        Some((view, _)) => view.screen_text(),
        None => vt.screen_text(),
    }
}

/// The last `n` lines of the history then the live screen, oldest first, rows joined by
/// `\n` as [`VtEngine::screen_text`] (blank rows below the screen's content are not
/// lines): what a terminal of `n` rows would show at its bottom. Reads only the pages of
/// history it needs (at most `n / rows + 1` views, never the whole history). Read-only:
/// the live screen is never scrolled. An engine without history gives its screen.
pub fn tail_text(vt: &dyn VtEngine, n: usize) -> String {
    let screen = vt.screen_text();
    let mut lines: Vec<&str> = screen.lines().collect();
    if lines.len() >= n {
        return lines[lines.len() - n..].join("\n");
    }
    let rows = usize::from(vt.size().rows).max(1);
    let want = (n - lines.len()).min(vt.scrollback_len());
    // The view `b` back has history line `b` above the screen's top on its top row.
    let mut older: Vec<String> = Vec::with_capacity(want);
    let mut b = want;
    while b > 0 {
        let Some((view, got)) = vt.scrollback_view(b) else {
            break;
        };
        if got != b {
            break;
        }
        let take = b.min(rows);
        older.extend((0..take).map(|r| view.row_text(r as u16)));
        b -= take;
    }
    let mut out: Vec<&str> = older.iter().map(String::as_str).collect();
    out.append(&mut lines);
    out.join("\n")
}
