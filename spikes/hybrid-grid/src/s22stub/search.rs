//! Stand-in for neil-ui's `search` (the two calls of `term_paint.rs`). The harness paints no
//! search marks, so these never run; same signatures as neil-ui.
pub fn needle_chars(query: &str) -> Vec<char> {
    query.trim().chars().flat_map(char::to_lowercase).collect()
}
pub fn found_chars(t: &[char], q: &[char]) -> Vec<bool> {
    let _ = q;
    vec![false; t.len()]
}
