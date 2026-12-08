//! The title key (stage-spec §9.3 "Same title, one row"; PLAN tasks 10b.0, 10b.2). Pure
//! text: no state, no clock. Two titles are similar when their keys are equal, and only
//! then: no word distance, no prefix match.
//!
//! ```text
//! title_key(title):
//!   1. trim white space at both ends
//!   2. repeat: when the text ends with a counter, remove it and trim.
//!      A counter is "(" 1–4 digits ")" or "[" 1–4 digits "]".
//!   3. remove one "." or "…" at the end
//!   4. lower case; every run of white space becomes one space
//! ```
//!
//! The key is made when a title changes and kept as a number with the session (the key
//! table, task 10b.2); the row pass of a lens never calls [`title_key`].
//!
//! Reading:
//! - **Steps 2 and 3 run until the text stays as it is.** §18 asks that the key of a key
//!   is the key (`title_key` is idempotent). With one pass that does not hold: "Tidy up
//!   (3)." would give "tidy up (3)", whose key is "tidy up". So "Tidy up (3)." and
//!   "Wait..." have the keys "tidy up" and "wait". A title with one "." or one "…" at its
//!   end, the case the spec names, has the key of the spec.
//! - A digit is an ASCII digit. `#479`, a bare number and a counter of five digits stay.

/// `title` without its end counters (steps 1 and 2): what a title row shows of its
/// newest session ("Add the CSV import (12)" → "Add the CSV import").
pub fn without_counters(title: &str) -> &str {
    let mut s = title.trim();
    while let Some(rest) = strip_counter(s) {
        s = rest;
    }
    s
}

/// `s` without the counter at its end, trimmed; `None` when it ends with none.
fn strip_counter(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let open = match b.last()? {
        b')' => b'(',
        b']' => b'[',
        _ => return None,
    };
    let end = b.len() - 1;
    let digits = (b[..end].iter().rev())
        .take_while(|c| c.is_ascii_digit())
        .count();
    let at = end - digits;
    if !(1..=4).contains(&digits) || at == 0 || b[at - 1] != open {
        return None;
    }
    Some(s[..at - 1].trim_end())
}

/// The key of a title (module doc). Equal keys: one title row inside a group. An empty
/// key ("(3)", "…", blank) makes no title row.
pub fn title_key(title: &str) -> String {
    let mut s = title.trim();
    loop {
        let before = s.len();
        s = without_counters(s);
        let cut = s.strip_suffix('.').or_else(|| s.strip_suffix('…'));
        s = cut.unwrap_or(s).trim_end();
        if s.len() == before {
            break;
        }
    }
    let mut key = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !key.is_empty() {
            key.push(' ');
        }
        for c in word.chars() {
            if c.is_ascii() {
                key.push(c.to_ascii_lowercase());
            } else {
                key.extend(c.to_lowercase());
            }
        }
    }
    key
}
