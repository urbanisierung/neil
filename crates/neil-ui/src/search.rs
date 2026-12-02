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
