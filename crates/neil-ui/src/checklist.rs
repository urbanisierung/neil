//! A note's checklist (`kinds/note.rs`, docs/design/tui/12-activities-r2.md S5). Pure text in,
//! text out: a line `- [ ] item` or `- [x] item` (marker `-`, `*` or `+`, any indent) is a
//! box; every other line is plain. `toggle` flips one box and changes nothing else.

/// One line of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The line as typed (no line break).
    pub text: String,
    /// `Some(done)` for a box line.
    pub item: Option<bool>,
}

/// The box of `line`: `(done, byte of the mark)`, when it is one.
fn boxed(line: &str) -> Option<(bool, usize)> {
    let t = line.trim_start_matches([' ', '\t']);
    let off = line.len() - t.len();
    let b = t.as_bytes();
    if b.len() < 5 || !matches!(b[0], b'-' | b'*' | b'+') || b[1] != b' ' || b[2] != b'[' {
        return None;
    }
    let done = match b[3] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    if b[4] != b']' || (b.len() > 5 && b[5] != b' ') {
        return None;
    }
    Some((done, off + 3))
}

/// The display columns `(first, last)` of the box `[ ]` / `[x]` of `line`, when it is a box
/// line. Everything before the box is ASCII (indent, marker, space), so a byte is a column.
pub fn box_span(line: &str) -> Option<(usize, usize)> {
    let (_, at) = boxed(line.strip_suffix('\r').unwrap_or(line))?;
    Some((at - 1, at + 1))
}

/// The byte of the mark inside the box of `line` (`- [x]`: the `x`), when it is a box line.
pub fn box_mark(line: &str) -> Option<usize> {
    boxed(line.strip_suffix('\r').unwrap_or(line)).map(|(_, at)| at)
}

/// `(done, total, lines)` of `text`. Plain text has `total == 0`.
pub fn parse(text: &str) -> (usize, usize, Vec<Line>) {
    let lines: Vec<Line> = text
        .split('\n')
        .map(|l| {
            let l = l.strip_suffix('\r').unwrap_or(l);
            Line {
                text: l.to_string(),
                item: boxed(l).map(|(d, _)| d),
            }
        })
        .collect();
    let total = lines.iter().filter(|l| l.item.is_some()).count();
    let done = lines.iter().filter(|l| l.item == Some(true)).count();
    (done, total, lines)
}

/// `text` with the box of line `line` (0-based) flipped; `None` when that line is no box.
pub fn toggle(text: &str, line: usize) -> Option<String> {
    let mut parts: Vec<String> = text.split('\n').map(String::from).collect();
    let l = parts.get_mut(line)?;
    let (done, at) = boxed(l.strip_suffix('\r').unwrap_or(l))?;
    // `at` is the byte of the mark inside the brackets.
    l.replace_range(at..=at, if done { " " } else { "x" });
    Some(parts.join("\n"))
}

/// The tally for a row: `2/5`, `✓` when all are done, empty for plain text.
pub fn tally(done: usize, total: usize) -> String {
    match (done, total) {
        (_, 0) => String::new(),
        (d, t) if d == t => "✓".into(),
        (d, t) => format!("{d}/{t}"),
    }
}

/// The first `https://` address on `line`, without the punctuation that ends a sentence.
/// The caller still validates it (`neil_ui::model::WebLink`).
pub fn first_url(line: &str) -> Option<&str> {
    let s = line.find("https://")?;
    let rest = &line[s..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '`'))
        .unwrap_or(rest.len());
    let u = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '\'']);
    (u.len() > "https://".len()).then_some(u)
}

/// The title of a note: its first line with text, capped.
pub fn title_of(text: &str) -> String {
    let t = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let t = t
        .trim_start_matches(['#', ' '])
        .trim_start_matches(['-', '*', '+'])
        .trim_start();
    let t = t
        .strip_prefix("[ ] ")
        .or_else(|| t.strip_prefix("[x] "))
        .unwrap_or(t);
    t.chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "Release\n- [ ] tag v1\n- [x] changelog\n  * [X] notes https://acme.example/w.\nplain\n-[ ] no\n- [] no\n- [ ]x no";

    #[test]
    fn counts_boxes() {
        let (d, t, l) = parse(T);
        assert_eq!((d, t), (2, 3));
        assert_eq!(l.len(), 8);
        assert_eq!(l[1].item, Some(false));
        assert_eq!(l[3].item, Some(true));
        assert!(l[4..].iter().all(|x| x.item.is_none()));
    }

    #[test]
    fn plain_text_has_no_tally() {
        let (d, t, _) = parse("just words\nand more");
        assert_eq!(tally(d, t), "");
        assert_eq!(tally(0, 0), "");
        assert_eq!(parse("").1, 0);
    }

    #[test]
    fn tally_shows_progress_then_check() {
        assert_eq!(tally(2, 5), "2/5");
        assert_eq!(tally(0, 3), "0/3");
        assert_eq!(tally(5, 5), "✓");
    }

    #[test]
    fn box_columns() {
        assert_eq!(box_span("- [ ] a"), Some((2, 4)));
        assert_eq!(box_span("  * [x] a"), Some((4, 6)));
        assert_eq!(box_mark("  * [x] a"), Some(5));
        assert_eq!(box_span("plain"), None);
        assert_eq!(box_span("- [y] a"), None);
    }

    #[test]
    fn toggle_flips_one_box_and_nothing_else() {
        let a = toggle(T, 1).unwrap();
        assert_eq!(a.replace("- [x] tag v1", "- [ ] tag v1"), T);
        let b = toggle(&a, 1).unwrap();
        assert_eq!(b, T);
        let c = toggle(T, 3).unwrap();
        assert!(c.contains("  * [ ] notes"));
        assert_eq!(parse(&c).0, 1);
    }

    #[test]
    fn toggle_refuses_plain_and_missing_lines() {
        assert_eq!(toggle(T, 0), None);
        assert_eq!(toggle(T, 4), None);
        assert_eq!(toggle(T, 99), None);
        assert_eq!(toggle("", 0), None);
    }

    #[test]
    fn toggle_keeps_line_endings_and_a_trailing_newline() {
        let t = "- [ ] a\r\n- [x] b\n";
        let r = toggle(t, 0).unwrap();
        assert_eq!(r, "- [x] a\r\n- [x] b\n");
        assert_eq!(parse(&r).1, 2);
    }

    #[test]
    fn toggle_handles_multibyte_text() {
        let t = "é\n\t+ [ ] ünï ✓";
        assert_eq!(toggle(t, 1).unwrap(), "é\n\t+ [x] ünï ✓");
    }

    #[test]
    fn first_url_trims_the_sentence_end() {
        assert_eq!(
            first_url("see https://acme.example/a?b=1."),
            Some("https://acme.example/a?b=1")
        );
        assert_eq!(
            first_url("(https://acme.example/x) now"),
            Some("https://acme.example/x")
        );
        assert_eq!(first_url("http://acme.example"), None);
        assert_eq!(first_url("https://"), None);
        assert_eq!(first_url("no link"), None);
    }

    #[test]
    fn title_is_the_first_line_of_text() {
        assert_eq!(title_of("\n  Release plan\n- [ ] a"), "Release plan");
        assert_eq!(title_of("# Heading"), "Heading");
        assert_eq!(title_of("- [ ] first box"), "first box");
        assert_eq!(title_of(""), "");
        assert_eq!(title_of(&"x".repeat(200)).chars().count(), 80);
    }
}
