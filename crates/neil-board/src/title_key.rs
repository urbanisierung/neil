//! The title key text functions (stage-spec §9.3; the rules and the reading are in
//! `neil_ui::stage::title_key`). Here, not in neil-ui, for the opt-level: neil-board is built at
//! 3 and neil-ui at "z" (binary size); the key is made for every new or changed title, and
//! its budget (`title_key x2000`, neil-ui bench `budgets`) needs the faster code.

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
    if s.is_ascii() {
        // Most titles: nothing but lower case to make. Else the same as below, by bytes.
        let b = s.as_bytes();
        let plain =
            !b.iter().any(|c| matches!(c, 0x09..=0x0d)) && !b.windows(2).any(|w| w == b"  ");
        if plain {
            return s.to_ascii_lowercase();
        }
        let mut key = String::with_capacity(s.len());
        let mut gap = false;
        for b in s.bytes() {
            if matches!(b, b' ' | 0x09..=0x0d) {
                gap = true;
            } else {
                if gap {
                    key.push(' ');
                    gap = false;
                }
                key.push(char::from(b.to_ascii_lowercase()));
            }
        }
        return key;
    }
    let mut key = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !key.is_empty() {
            key.push(' ');
        }
        if word.is_ascii() {
            let at = key.len();
            key.push_str(word);
            key[at..].make_ascii_lowercase();
        } else {
            key.extend(word.chars().flat_map(char::to_lowercase));
        }
    }
    key
}
