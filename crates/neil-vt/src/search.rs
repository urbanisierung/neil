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
