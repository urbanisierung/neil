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

proptest! {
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
        let text = extract_at(&e.screen_text(), Some(e.cursor()), Some(cols));
        prop_assert!(p.decision.is_none() || text.is_some_and(|d| d.pending));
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
