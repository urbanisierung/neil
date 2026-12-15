//! Properties of the anchoring rule (`neil_vt::decision`, module docs) over generated screens,
//! on the text (`extract`) and through a terminal engine (`probe`, which adds the cursor).
use neil_vt::decision::{extract, extract_at, extract_vt, is_chrome, tidy};
use neil_vt::*;
use proptest::prelude::*;

const ROWS: u16 = 60;
const COLS: u16 = 120;

/// A prompt that waits, as screen lines, with the kind the probe must report.
#[derive(Clone, Debug)]
struct Prompt {
    lines: Vec<String>,
    kind: DecisionKind,
}

fn question() -> impl Strategy<Value = String> {
    "[A-Za-z][A-Za-z ]{0,20}\\?"
}

fn yes_no() -> impl Strategy<Value = Prompt> {
    (
        question(),
        prop::sample::select(vec!["(y/n)", "[y/N]", "[Y/n]", "(Y/N)"]),
        prop::sample::select(vec!["", " ", ": ", "?"]),
    )
        .prop_map(|(q, marker, tail)| Prompt {
            lines: vec![format!("{q} {marker}{tail}")],
            kind: DecisionKind::YesNo,
        })
}

fn free() -> impl Strategy<Value = Prompt> {
    "[a-z]{1,8}( [a-z]{1,8}){0,3}".prop_map(|w| Prompt {
        lines: vec![format!("Do you want to {w}?")],
        kind: DecisionKind::FreeText,
    })
}

fn menu() -> impl Strategy<Value = Prompt> {
    (
        question(),
        prop::collection::vec("[A-Za-z][A-Za-z ,']{0,15}", 2..=6),
        any::<prop::sample::Index>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(q, labels, at, gap, boxed)| {
            let at = at.index(labels.len());
            let mut lines = vec![q];
            if gap {
                lines.push(String::new());
            }
            for (i, l) in labels.iter().enumerate() {
                let mark = if i == at { '❯' } else { ' ' };
                lines.push(format!("{mark} {}. {l}", i + 1));
            }
            if boxed {
                let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                let bar = "─".repeat(w + 2);
                let mut b = vec![format!("╭{bar}╮")];
                b.extend(lines.iter().map(|l| format!("│ {l:<w$} │")));
                b.push(format!("╰{bar}╯"));
                lines = b;
            }
            Prompt {
                lines,
                kind: DecisionKind::Numbered(labels.len() as u8),
            }
        })
}

fn footer() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(
        prop::sample::select(vec![
            "",
            "   ",
            "  Esc to cancel",
            "Esc to cancel · Tab to amend",
            "(esc to cancel)",
            "  ↑/↓ to navigate · Enter to select · Esc to cancel",
            " Esc to cancel · Tab to amend · ctrl+e to explain",
            "  ? for shortcuts",
            "  41% context used",
            "100% context left",
            "╰──────────────╯",
            "│              │",
        ]),
        0..4,
    )
    .prop_map(|v| v.into_iter().map(String::from).collect())
}

/// An anchored prompt: one of the shapes, optionally with chrome below it.
fn anchored() -> impl Strategy<Value = Prompt> {
    (prop_oneof![yes_no(), free(), menu()], footer()).prop_map(|(mut p, f)| {
        p.lines.extend(f);
        // trailing blank rows would only move where the engine's cursor ends up
        while p.lines.last().is_some_and(|l| l.trim().is_empty()) {
            p.lines.pop();
        }
        p
    })
}

/// Nothing in `s` could be (part of) a prompt.
fn shapeless(s: &str) -> bool {
    !s.to_lowercase().contains("y/n") && !s.contains(". ") && !s.contains("Do you want to")
}

/// Content: not blank, not chrome, not prompt-shaped.
fn content(s: &str) -> bool {
    !is_chrome(s) && shapeless(s)
}

fn any_line() -> impl Strategy<Value = String> {
    "\\PC{0,60}"
}
fn ascii_line() -> impl Strategy<Value = String> {
    prop_oneof!["[ -~]{0,60}", "[ -~│─❯●✻…]{0,60}"]
}

fn feed(lines: &[String]) -> Box<dyn VtEngine> {
    let mut e = new_engine(Size {
        rows: ROWS,
        cols: COLS,
    });
    e.feed(lines.join("\r\n").as_bytes());
    e
}

fn kind_of(lines: &[String]) -> Option<DecisionKind> {
    probe(&*feed(lines), &ProbePatterns::default())
        .decision
        .map(|d| d.kind)
}

fn pending(lines: &[String]) -> bool {
    extract(&lines.join("\n")).is_some_and(|d| d.pending)
}

/// Whole footer lines that keep a menu anchored (`decision::FOOTERS` + the status line).
fn known_footer() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(
        prop::sample::select(vec![
            "",
            " Esc to cancel",
            " Esc to cancel · Tab to amend",
            "  esc to cancel  ·  tab to amend  ",
            " Esc to cancel · Tab to amend · ctrl+e to explain",
            " Enter to confirm · Esc to cancel",
            "  ? for shortcuts",
            "  37% context left",
            "╰──────────────╯",
        ]),
        0..4,
    )
    .prop_map(|v| v.into_iter().map(String::from).collect())
}

/// Feed, then hide the cursor and park it on the last row of the screen, below the frame
/// (Ink-style TUIs).
fn feed_hidden(lines: &[String]) -> Box<dyn VtEngine> {
    let mut e = feed(lines);
    e.feed(b"\x1b[?25l\x1b[999;1H");
    e
}

/// Feed, then hide the cursor and home it to the top-left corner, above the prompt.
fn feed_hidden_above(lines: &[String]) -> Box<dyn VtEngine> {
    let mut e = feed(lines);
    e.feed(b"\x1b[?25l\x1b[1;1H");
    e
}

fn kind_hidden(lines: &[String]) -> Option<DecisionKind> {
    probe(&*feed_hidden(lines), &ProbePatterns::default())
        .decision
        .map(|d| d.kind)
}

/// `lead` filler rows above, so the prompt never sits on the row the cursor is parked on.
fn filler() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec("[a-z]{1,10}( [a-z]{1,10}){0,3}", 1..4)
}

/// Whether the line is a numbered menu option (`N. text`, optional cursor / quote marker).
fn reads_as_option(l: &str) -> bool {
    let c = l.trim_matches(|c: char| c.is_whitespace() || c == '|');
    let c = c.strip_prefix(['❯', '>']).map_or(c, str::trim_start);
    c.split_once(". ").is_some_and(|(n, t)| {
        !n.is_empty() && n.len() <= 2 && n.chars().all(|d| d.is_ascii_digit()) && !t.is_empty()
    })
}

/// Regression for the shrunk case of (h): a footer phrase with a number in front continues
/// the numbering, so it is a real option 7 (the generator, not the parser, was wrong).
#[test]
fn numbered_footer_text_continues_the_menu() {
    let s: Vec<String> = [
        "a?",
        "❯ 1. a",
        "  2. A",
        "  3. A",
        "  4. a",
        "  5. a",
        "  6. A",
        "7. Esc to cancel",
    ]
    .map(String::from)
    .to_vec();
    assert!(reads_as_option(&s[7]));
    let d = extract(&s.join("\n")).unwrap();
    assert!(d.has_option(7), "{d:?}");
}

proptest! {
    /// (f) A menu followed only by known footer lines is anchored: digits are accepted, with
    /// the cursor where the drawing left it or hidden and parked away.
    #[test]
    fn f_known_footer_keeps_a_menu_anchored(
        p in menu(),
        above in filler(),
        f in known_footer(),
    ) {
        let mut s = above;
        s.extend(p.lines);
        s.extend(f);
        while s.last().is_some_and(|l| l.trim().is_empty()) {
            s.pop();
        }
        let d = extract(&s.join("\n")).unwrap();
        prop_assert!(d.anchored && d.has_option(1) && d.has_option(2), "{s:?} {d:?}");
        prop_assert_eq!(kind_of(&s), Some(p.kind.clone()), "{:?}", s);
        prop_assert_eq!(kind_hidden(&s), Some(p.kind), "{:?}", s);
    }

    /// (g) Content anywhere below the menu (before or after the footer): no decision, no
    /// digit, whatever the cursor (hidden and parked included).
    #[test]
    fn g_content_below_a_footed_menu_unanchors_it(
        p in menu(),
        above in filler(),
        f1 in known_footer(),
        line in ascii_line().prop_filter("content", |l| content(l)),
        f2 in known_footer(),
    ) {
        let mut s = above;
        s.extend(p.lines);
        s.extend(f1);
        s.push(line);
        s.extend(f2);
        let d = extract(&s.join("\n"));
        prop_assert!(!d.as_ref().is_some_and(|d| d.pending), "{s:?} {d:?}");
        prop_assert!((1..=99).all(|n| !d.as_ref().is_some_and(|d| d.has_option(n))));
        prop_assert_eq!(kind_of(&s), None, "{:?}", s);
        prop_assert_eq!(kind_hidden(&s), None, "{:?}", s);
    }

    /// (h) A known footer with anything added to it is not a known footer: never anchored.
    #[test]
    fn h_near_miss_footer_is_not_known(
        p in menu(),
        foot in prop::sample::select(vec![
            "Esc to cancel", "Esc to cancel · Tab to amend", "? for shortcuts",
        ]),
        extra in "[ -~]{1,20}".prop_filter("visible", |x| !x.trim().is_empty()),
        before in any::<bool>(),
    ) {
        let line = if before { format!("{extra} {foot}") } else { format!("{foot} {extra}") };
        prop_assume!(!neil_vt::decision::is_anchor_footer(&line));
        // `7. Esc to cancel` under a six-option menu is a seventh option, not a footer.
        prop_assume!(!reads_as_option(&line));
        let mut s = p.lines;
        s.push(line);
        let d = extract(&s.join("\n")).unwrap();
        prop_assert!(!d.anchored && (1..=99).all(|n| !d.has_option(n)), "{s:?} {d:?}");
        let e = feed_hidden(&s);
        prop_assert!(extract_vt(&*e).is_none_or(|d| !d.anchored), "{:?}", s);
    }

    /// (i) A hidden cursor never makes a yes / no or free-text prompt pending when the cursor
    /// is elsewhere, and never revives a prompt that has content (or quoting) around it.
    #[test]
    fn i_hidden_cursor_only_helps_anchored_menus(
        p in prop_oneof![yes_no(), free()],
        above in filler(),
        more in footer(),
    ) {
        let mut s = above;
        s.extend(p.lines.clone());
        s.extend(more);
        prop_assert_eq!(kind_hidden(&s), None, "{:?}", s);
        // a quoted menu (`> ` in front of every row) is no menu, hidden cursor or not
        let quoted: Vec<String> = p.lines.iter().map(|l| format!("> {l}")).collect();
        prop_assert_eq!(kind_hidden(&quoted), None, "{:?}", quoted);
    }

    /// (k) A hidden cursor above the question (homed by a pager, a spinner) waives nothing.
    #[test]
    fn k_hidden_cursor_above_the_question_is_refused(
        p in menu(),
        above in filler(),
        f in known_footer(),
    ) {
        let mut s = above;
        s.extend(p.lines);
        s.extend(f);
        let e = feed_hidden_above(&s);
        prop_assert!(probe(&*e, &ProbePatterns::default()).decision.is_none(), "{:?}", s);
    }

    /// (l) A context status line below a menu is never part of the prompt: its fingerprint
    /// is the same whatever the percentage (else an answered menu would re-arm on a tick).
    #[test]
    fn l_status_line_never_changes_the_prompt_fp(
        p in menu(),
        a in 0u8..=100,
        b in 0u8..=100,
        cols in 8u16..60,
    ) {
        let fp = |pct: u8| {
            let mut s = p.lines.clone();
            s.push(format!("{pct}% context left"));
            let mut e = new_engine(Size { rows: ROWS, cols });
            e.feed(s.join("\r\n").as_bytes());
            probe(&*e, &ProbePatterns::default()).decision.map(|d| d.fp)
        };
        // A status line too long for the row wraps and is no longer a known line: the
        // menu is then refused (fails closed), which is not a re-arm.
        if let (Some(x), Some(y)) = (fp(a), fp(b)) {
            prop_assert_eq!(x, y);
        }
    }

    /// (j) An old anchored menu above later output stays old with a hidden cursor.
    #[test]
    fn j_old_menu_above_output_with_hidden_cursor(
        p in menu(),
        f in known_footer(),
        later in prop::collection::vec(ascii_line().prop_filter("content", |l| content(l)), 1..4),
        f2 in known_footer(),
    ) {
        let mut s = vec!["start".to_string()];
        s.extend(p.lines);
        s.extend(f);
        s.extend(later);
        s.extend(f2);
        prop_assert_eq!(kind_hidden(&s), None, "{:?}", s);
    }

    /// The generator really produces prompts that wait (otherwise (a) and (c) say nothing).
    #[test]
    fn generated_prompts_are_anchored(p in anchored()) {
        prop_assert!(pending(&p.lines), "{:?}", p.lines);
        prop_assert_eq!(kind_of(&p.lines), Some(p.kind));
    }

    /// (a) Any content line below an anchored prompt: no decision.
    #[test]
    fn a_content_below_the_prompt_unanchors_it_text(
        p in anchored(),
        above in prop::collection::vec(any_line(), 0..5),
        line in any_line().prop_filter("content", |l| content(l)),
        more in footer(),
    ) {
        let mut s = above;
        s.extend(p.lines);
        s.push(line);
        s.extend(more);
        let d = extract(&s.join("\n"));
        prop_assert!(!d.as_ref().is_some_and(|d| d.pending || d.anchored), "{s:?} {d:?}");
        prop_assert!((1..=99).all(|n| !d.as_ref().is_some_and(|d| d.has_option(n))));
    }

    #[test]
    fn a_content_below_the_prompt_unanchors_it_probe(
        p in anchored(),
        line in ascii_line().prop_filter("content", |l| content(l)),
        more in footer(),
    ) {
        let mut s = p.lines;
        s.push(line);
        s.extend(more);
        prop_assert_eq!(kind_of(&s), None, "{:?}", s);
    }

    /// (e) A yes / no or free-text row that is the wrapped tail of a longer line, or that
    /// follows a line number and a quote mark, is never a decision.
    #[test]
    fn e_wrapped_tail_is_not_a_prompt(
        p in prop_oneof![yes_no(), free()],
        head in "[!-~][ -~]{0,200}",
        pad in prop::sample::select(vec!['x', ' ']),
        above in prop::collection::vec(ascii_line(), 0..5),
    ) {
        // pad the logical line so that the prompt text starts exactly on a new row
        // (blank padding leaves nothing to see at the edge: only the engine knows it wrapped)
        let fill = COLS as usize - head.len() % COLS as usize;
        let mut s = above;
        s.push(format!("{head}{}{}", pad.to_string().repeat(fill), p.lines[0]));
        prop_assert_eq!(kind_of(&s), None, "{:?}", s);
    }

    #[test]
    fn e_numbered_quoted_row_is_not_a_prompt(
        p in prop_oneof![yes_no(), free()],
        n in 0u32..100_000,
        pad in " {0,3}",
        gutter in prop::sample::select(vec!["", " ", "  ", " │ ", "| "]),
        mark in prop::sample::select(vec!["+", "-", ">", "#", "$", "//", "\""]),
    ) {
        let s = vec![format!("{pad}{n}{gutter}{mark} {}", p.lines[0])];
        prop_assert!(!pending(&s), "{:?}", s);
        prop_assert_eq!(kind_of(&s), None, "{:?}", s);
    }

    /// (b) No prompt pattern anywhere: never a decision, not even a card.
    #[test]
    fn b_no_pattern_no_decision_text(
        lines in prop::collection::vec(any_line(), 0..20),
        cursor in any::<Option<(u16, u16)>>(),
    ) {
        let s = lines.join("\n");
        prop_assume!(shapeless(&s));
        prop_assert_eq!(extract_at(&s, cursor, None), None);
    }

    #[test]
    fn b_no_pattern_no_decision_probe(lines in prop::collection::vec(any_line(), 0..20)) {
        let e = feed(&lines);
        // judged on what the engine shows (it may drop or fold characters)
        prop_assume!(shapeless(&e.screen_text()));
        prop_assert!(probe(&*e, &ProbePatterns::default()).decision.is_none());
    }

    /// (c) Whatever is above an anchored prompt, it stays detected, with the same kind.
    #[test]
    fn c_lines_above_do_not_matter_text(
        p in anchored(),
        above in prop::collection::vec(any_line(), 0..20),
    ) {
        let alone = extract(&p.lines.join("\n")).unwrap();
        let mut s = above;
        s.extend(p.lines);
        let d = extract(&s.join("\n")).unwrap();
        prop_assert!(d.pending, "{s:?}");
        prop_assert_eq!(d, alone);
    }

    #[test]
    fn c_lines_above_do_not_matter_probe(
        p in anchored(),
        above in prop::collection::vec(ascii_line(), 0..20),
    ) {
        let mut s = above;
        s.extend(p.lines);
        prop_assert_eq!(kind_of(&s), Some(p.kind), "{:?}", s);
    }

    /// (d) Never panics; and what it reports is consistent, whatever the screen.
    #[test]
    fn d_arbitrary_text_never_panics(
        s in any::<String>(),
        cursor in any::<Option<(u16, u16)>>(),
        cols in any::<Option<u16>>(),
    ) {
        let _ = (is_chrome(&s), tidy(&s));
        if let Some(d) = extract_at(&s, cursor, cols) {
            prop_assert!(!d.anchored || d.pending);
            prop_assert!(d.pending || (1..=99).all(|n| !d.has_option(n)));
            // a cursor and a width can only take the claim away
            let free = extract(&s).unwrap();
            prop_assert!(!d.pending || free.pending);
        }
    }

    #[test]
    fn d_arbitrary_unicode_screens_never_panic(
        s in "(\\PC|[\\r\\n\\t ]|\\(y/n\\)|❯ 1\\. |  2\\. |Do you want to |│|\u{1b}\\[[0-9;]{0,5}[A-Za-z]){0,200}",
        rows in 1u16..40,
        cols in 1u16..100,
    ) {
        let mut e = new_engine(Size { rows, cols });
        e.feed(s.as_bytes());
        let p = probe(&*e, &ProbePatterns::default());
        // the probe reports exactly the pending prompt of the one shared parser
        let d = extract_vt(&*e);
        prop_assert_eq!(p.decision.is_some(), d.as_ref().is_some_and(|d| d.pending));
        // what the engine knows beyond the text (wrapped rows) can only take the claim away
        // (a hidden cursor tells nothing: the text is then judged without one). Wrap flags
        // can *add* one claim (an option label continuing on a flagged, full row), so the
        // text-only judgement is only an upper bound when no row is flagged.
        let cursor = e.cursor_visible().then(|| e.cursor());
        let text = extract_at(&e.screen_text(), cursor, Some(cols));
        let flagged = (0..rows).any(|r| e.row_wrapped(r));
        prop_assert!(flagged || p.decision.is_none() || text.is_some_and(|d| d.pending));
    }

    #[test]
    fn d_arbitrary_bytes_never_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..400),
        rows in 1u16..40,
        cols in 1u16..100,
    ) {
        let mut e = new_engine(Size { rows, cols });
        e.feed(&bytes);
        let _ = probe(&*e, &ProbePatterns::default());
    }
}
