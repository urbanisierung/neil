//! Grapheme, word and soft-wrap helpers for [`super::LineEdit`].

/// Combining marks and variation selectors extend the previous char's cluster.
fn is_extend(c: char) -> bool {
    matches!(c as u32,
        0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE00..=0xFE0F)
}

/// Start of the grapheme ending at byte `at`.
pub fn prev_boundary(s: &str, at: usize) -> usize {
    let mut chars = s[..at].char_indices().rev();
    let Some((mut start, _)) = chars.next() else {
        return 0;
    };
    let mut cur = s[start..].chars().next().unwrap_or(' ');
    for (i, c) in chars {
        if is_extend(cur) || c == '\u{200D}' || cur == '\u{200D}' {
            start = i;
            cur = c;
        } else {
            break;
        }
    }
    start
}

/// End of the grapheme starting at byte `at`.
pub fn next_boundary(s: &str, at: usize) -> usize {
    let mut it = s[at..].char_indices();
    let Some((_, first)) = it.next() else {
        return at;
    };
    let mut end = at + first.len_utf8();
    let mut prev = first;
    for (i, c) in it {
        if is_extend(c) || c == '\u{200D}' || prev == '\u{200D}' {
            end = at + i + c.len_utf8();
            prev = c;
        } else {
            break;
        }
    }
    end
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Display columns of the grapheme starting with `c`: 2 for East-Asian wide and emoji.
fn char_width(c: char) -> usize {
    match c as u32 {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// Columns of the grapheme at `s[at..]`.
pub fn grapheme_width(s: &str, at: usize) -> usize {
    s[at..].chars().next().map_or(0, char_width)
}

/// Columns of a whole string.
pub fn str_width(s: &str) -> usize {
    let (mut at, mut w) = (0, 0);
    while at < s.len() {
        w += grapheme_width(s, at);
        at = next_boundary(s, at);
    }
    w
}

/// Soft-wrap one logical line `text[start..end]` into visual byte ranges.
fn wrap_line(text: &str, start: usize, end: usize, wrap: usize, out: &mut Vec<(usize, usize)>) {
    let (mut from, mut width, mut last_space) = (start, 0, None::<usize>);
    let mut at = start;
    while at < end {
        let next = next_boundary(text, at).min(end);
        let w = grapheme_width(text, at);
        while width + w > wrap && width > 0 {
            match last_space.take() {
                Some(sp) if sp > from => {
                    out.push((from, sp));
                    from = sp;
                    width = str_width(&text[from..at]);
                }
                _ => {
                    out.push((from, at));
                    from = at;
                    width = 0;
                }
            }
        }
        width += w;
        if &text[at..next] == " " {
            last_space = Some(next);
        }
        at = next;
    }
    out.push((from, end));
}

/// Visual line byte ranges (newlines excluded). `wrap == 0` or `!multiline`: no soft wrap.
pub fn layout(text: &str, wrap: usize, multiline: bool) -> Vec<(usize, usize)> {
    if !multiline {
        return vec![(0, text.len())];
    }
    let mut out = Vec::new();
    let mut start = 0;
    loop {
        let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
        if wrap == 0 {
            out.push((start, end));
        } else {
            wrap_line(text, start, end, wrap, &mut out);
        }
        if end >= text.len() {
            break;
        }
        start = end + 1;
    }
    out
}
