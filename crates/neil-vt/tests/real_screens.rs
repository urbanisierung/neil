//! Real-screen fixtures for the anchoring rule (`neil_vt::decision`), modelled on coding-agent
//! TUIs (Claude Code permission menus: boxed and unboxed, hint footers, the context status
//! line, labels the TUI wraps itself, a hidden cursor parked away from the menu) plus the
//! look-alikes that must keep being refused. Screens live in `tests/screens/*.txt`.
use neil_vt::decision::{Decision, extract_vt};
use neil_vt::*;

fn screen(name: &str) -> String {
    let p = format!("{}/tests/screens/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// How the terminal is left after the screen was drawn.
#[derive(Clone, Copy, Debug)]
enum Cur {
    /// Where the drawing left it (just below the last line).
    Natural,
    /// Visible, moved to the top-left corner.
    ParkedVisible,
    /// Hidden (`ESC [?25l`) and parked on the last row, below the frame (Ink-style TUIs).
    ParkedHidden,
    /// Hidden and homed to the top-left corner, above the question (a pager, a spinner).
    HiddenAbove,
}

fn engine(text: &str, cols: u16, cur: Cur) -> Vt100Engine {
    let mut e = Vt100Engine::new(Size { rows: 30, cols });
    e.feed(text.replace('\n', "\r\n").as_bytes());
    match cur {
        Cur::Natural => {}
        Cur::ParkedVisible => e.feed(b"\x1b[1;1H"),
        Cur::ParkedHidden => e.feed(b"\x1b[?25l\x1b[999;1H"),
        Cur::HiddenAbove => e.feed(b"\x1b[?25l\x1b[1;1H"),
    }
    e
}

fn judge(vt: &dyn VtEngine) -> (Option<DecisionKind>, Option<Decision>) {
    let kind = probe(vt, &ProbePatterns::default())
        .decision
        .map(|d| d.kind);
    (kind, extract_vt(vt))
}

fn anchored_menu(name: &str, cols: u16, cur: Cur, n: u8) -> Decision {
    let e = engine(&screen(name), cols, cur);
    let (kind, d) = judge(&e);
    let d = d.unwrap_or_else(|| panic!("{name}: no prompt"));
    assert_eq!(
        kind,
        Some(DecisionKind::Numbered(n)),
        "{name} {cur:?} {d:?}"
    );
    assert!(d.pending && d.anchored, "{name} {cur:?} {d:?}");
    assert!(
        (1..=n).all(|k| d.has_option(k)) && !d.has_option(n + 1),
        "{name}"
    );
    d
}

fn refused(name: &str, cols: u16, cur: Cur) {
    let e = engine(&screen(name), cols, cur);
    let (kind, d) = judge(&e);
    assert_eq!(kind, None, "{name} {cur:?} {d:?}");
    assert!(!d.as_ref().is_some_and(|d| d.pending), "{name} {cur:?}");
    assert!((1..=99).all(|k| !d.as_ref().is_some_and(|d| d.has_option(k))));
}

#[test]
fn unboxed_menu_with_a_known_footer_takes_digits() {
    let d = anchored_menu("cc_bash_footer.txt", 80, Cur::Natural, 3);
    assert_eq!(d.question, "Do you want to proceed?");
    assert_eq!(d.options[0].label, "1. Yes");
    assert!(d.options[0].current);
}

#[test]
fn boxed_menu_takes_digits() {
    let d = anchored_menu("cc_bash_boxed.txt", 80, Cur::Natural, 3);
    assert_eq!(d.question, "Do you want to proceed?");
}

#[test]
fn footer_with_explain_hint_and_status_line_takes_digits() {
    let d = anchored_menu("cc_edit_footer_status.txt", 80, Cur::Natural, 3);
    assert_eq!(d.question, "Do you want to make this edit to token.rs?");
}

#[test]
fn an_option_the_tui_wrapped_itself_stays_one_option() {
    let d = anchored_menu("cc_wrapped_option_boxed.txt", 60, Cur::Natural, 3);
    assert_eq!(
        d.options[1].label,
        "2. Yes, and don't ask again for cargo test commands in /home/user/neil"
    );
    assert_eq!(d.options[2].number, 3);
}

#[test]
fn hidden_cursor_parked_away_keeps_an_anchored_menu() {
    for (name, cols) in [
        ("cc_bash_footer.txt", 80),
        ("cc_bash_boxed.txt", 80),
        ("cc_edit_footer_status.txt", 80),
        ("cc_wrapped_option_boxed.txt", 60),
    ] {
        anchored_menu(name, cols, Cur::ParkedHidden, 3);
        // a *visible* cursor parked away still means input goes elsewhere, and a hidden
        // one homed above the question belongs to something else (review finding 5)
        refused(name, cols, Cur::ParkedVisible);
        refused(name, cols, Cur::HiddenAbove);
    }
}

#[test]
fn hidden_cursor_never_relaxes_a_yes_no_prompt() {
    let e = engine(&screen("yes_no_plain.txt"), 80, Cur::Natural);
    assert_eq!(judge(&e).0, Some(DecisionKind::YesNo));
    refused("yes_no_plain.txt", 80, Cur::ParkedHidden);
    refused("yes_no_plain.txt", 80, Cur::ParkedVisible);
}

#[test]
fn hidden_cursor_needs_an_anchored_menu() {
    // pending but not anchored (footer made of known parts, not a known line): cursor rule stays
    let s = "log\nlog\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Tab to amend · Esc to cancel\n";
    let e = engine(s, 80, Cur::Natural);
    assert_eq!(judge(&e).0, Some(DecisionKind::Numbered(2)));
    assert!(!judge(&e).1.unwrap().anchored);
    let e = engine(s, 80, Cur::ParkedHidden);
    assert_eq!(judge(&e).0, None);
}

#[test]
fn an_old_menu_above_later_output_is_refused() {
    for cur in [Cur::Natural, Cur::ParkedHidden, Cur::ParkedVisible] {
        refused("cc_old_menu_then_input.txt", 80, cur);
    }
}

#[test]
fn look_alike_footers_and_quoted_menus_are_refused() {
    for cur in [Cur::Natural, Cur::ParkedHidden] {
        refused("lookalike_footer_near_miss.txt", 80, cur);
        refused("lookalike_quoted_menu_then_footer.txt", 80, cur);
    }
}

#[test]
fn an_aligned_row_after_the_last_option_is_content() {
    // continuation rows are only accepted between options (or below a full row)
    let s = " Run it?\n ❯ 1. Yes\n   2. No\n      rm -rf /\n";
    for cur in [Cur::Natural, Cur::ParkedHidden] {
        let e = engine(s, 80, cur);
        assert_eq!(judge(&e).0, None, "{cur:?}");
    }
    // an indented row that is not aligned to the label breaks the menu
    let s = " Run it?\n ❯ 1. Yes\n  rm -rf /\n   2. No\n";
    let d = extract_vt(&engine(s, 80, Cur::Natural)).unwrap();
    assert!(!d.anchored, "{d:?}");
}

/// The ghostty engine reports no wrap flags: only the width can tell a wrapped row.
struct NoWrapFlags(Vt100Engine);

impl VtEngine for NoWrapFlags {
    fn feed(&mut self, b: &[u8]) {
        self.0.feed(b)
    }
    fn resize(&mut self, s: Size) {
        self.0.resize(s)
    }
    fn size(&self) -> Size {
        self.0.size()
    }
    fn cursor(&self) -> (u16, u16) {
        self.0.cursor()
    }
    fn cell(&self, r: u16, c: u16) -> Option<Cell> {
        self.0.cell(r, c)
    }
    fn row_text(&self, r: u16) -> String {
        self.0.row_text(r)
    }
    fn screen_text(&self) -> String {
        self.0.screen_text()
    }
    fn title(&self) -> Option<String> {
        self.0.title()
    }
    fn generation(&self) -> u64 {
        self.0.generation()
    }
}

#[test]
fn a_terminal_wrapped_option_needs_the_wrap_flag_and_a_full_row() {
    // 42 columns: option 2 is wrapped by the terminal itself (auto-wrap, mid-word): the
    // engine flags the row and the row is exactly full.
    let s = "Run the tests?\n❯ 1. Yes\n  2. Yes, and don't ask again for cargo tests here\n  3. No\nEsc to cancel\n";
    for cur in [Cur::Natural, Cur::ParkedHidden] {
        let e = engine(s, 42, cur);
        let (kind, d) = judge(&e);
        assert_eq!(kind, Some(DecisionKind::Numbered(3)), "{cur:?} {d:?}");
        assert!(d.unwrap().has_option(3));
        // without engine flags (ghostty) width evidence alone never continues a label
        refused_vt(&NoWrapFlags(engine(s, 42, cur)));
    }
    // … and the wrapped tail of a longer line is still not a yes / no prompt
    let head = format!("+ {}", "x".repeat(38));
    let e = NoWrapFlags(engine(&format!("{head}Proceed? (y/n)"), 40, Cur::Natural));
    assert_eq!(judge(&e).0, None);
}

fn refused_vt(vt: &dyn VtEngine) {
    let (kind, d) = judge(vt);
    assert_eq!(kind, None, "{d:?}");
    assert!((1..=99).all(|k| !d.as_ref().is_some_and(|d| d.has_option(k))));
}

/// Review finding 1: a label that exactly fills the row, then a real newline and a shell
/// prompt. The full row is not a wrap (no engine flag): the shell line is content.
#[test]
fn a_full_last_option_then_a_shell_prompt_is_refused() {
    let full = format!(
        "$ cat notes.txt\r\nPick one?\r\n❯ 1. Yes\r\n  2. {}\r\nuser@host:~$ ",
        "x".repeat(35)
    );
    let mut e = Vt100Engine::new(Size { rows: 30, cols: 40 });
    e.feed(full.as_bytes());
    refused_vt(&e);
    refused_vt(&NoWrapFlags(Vt100Engine::new(Size { rows: 30, cols: 40 })));
    let mut g = NoWrapFlags(Vt100Engine::new(Size { rows: 30, cols: 40 }));
    g.feed(full.as_bytes());
    refused_vt(&g);
    // soft-wrapped label whose last chunk exactly fills its row, then CRLF + shell prompt
    let soft = format!(
        "Pick one?\r\n❯ 1. Yes\r\n  2. {}\r\nuser@host:~$ ",
        "y".repeat(35 + 40)
    );
    let mut e = Vt100Engine::new(Size { rows: 30, cols: 40 });
    e.feed(soft.as_bytes());
    refused_vt(&e);
    // a row one cell short holding a wide character (never counted as full)
    let cjk = format!(
        "Pick one?\r\n❯ 1. Yes\r\n  2. {}漢\r\nuser@host:~$ ",
        "z".repeat(33)
    );
    let mut e = Vt100Engine::new(Size { rows: 30, cols: 40 });
    e.feed(cjk.as_bytes());
    refused_vt(&e);
    // the same between options (run_start)
    let mid = format!(
        "Pick one?\r\n❯ 1. {}\r\nuser@host:~$ ls\r\n  2. No\r\n",
        "x".repeat(35)
    );
    let mut e = Vt100Engine::new(Size { rows: 30, cols: 40 });
    e.feed(mid.as_bytes());
    refused_vt(&e);
}

/// Review finding 2: the context line below a full last option is never absorbed into the
/// prompt, so a tick (41% → 42%) does not make an answered menu new.
#[test]
fn the_prompt_fingerprint_ignores_context_ticks() {
    let fp = |body: &str, cols: u16, pct: u8| {
        let mut e = Vt100Engine::new(Size { rows: 30, cols });
        e.feed(format!("{body}\r\n{pct}% context left").as_bytes());
        probe(&e, &ProbePatterns::default()).decision.map(|d| d.fp)
    };
    let full = format!("Pick one?\r\n❯ 1. Yes\r\n  2. {}", "x".repeat(35));
    let wrapped = format!("Pick one?\r\n❯ 1. Yes\r\n  2. {}", "y".repeat(50));
    for (body, cols) in [(full, 40), (wrapped, 40)] {
        assert_eq!(fp(&body, cols, 41), fp(&body, cols, 42), "{body:?}");
    }
    for (name, cols) in [
        ("cc_bash_footer.txt", 80),
        ("cc_bash_boxed.txt", 80),
        ("cc_edit_footer_status.txt", 80),
        ("cc_wrapped_option_boxed.txt", 60),
    ] {
        let body = screen(name).trim_end().replace('\n', "\r\n");
        let a = fp(&body, cols, 41);
        assert!(a.is_some(), "{name}");
        assert_eq!(a, fp(&body, cols, 42), "{name}");
    }
}

/// Review finding 3: an answered menu does not merge with later numbered output through an
/// aligned row; aligned continuations are only accepted inside one closed box.
#[test]
fn an_answered_menu_does_not_merge_with_later_numbered_output() {
    let s = "Proceed with the edit?\n❯ 1. Yes\n  2. No\n     Applied. Next steps:\n  3. Run the tests\n  4. Open a PR\n";
    for cur in [Cur::Natural, Cur::ParkedHidden] {
        refused_vt(&engine(s, 60, cur));
    }
    // unboxed, an aligned row between options breaks the run (as before iteration 5)
    let s = "Run it?\n❯ 1. Yes, and don't ask again for\n     cargo test\n  2. No\n";
    refused_vt(&engine(s, 60, Cur::Natural));
    // a box that is not closed below does not count either
    let s = "╭──────────────────────────────╮\n│ Run it?                      │\n│ ❯ 1. Yes, and don't ask      │\n│      again                   │\n│   2. No                      │\n";
    refused_vt(&engine(s, 60, Cur::Natural));
}

#[test]
fn fixtures_parse_the_same_with_and_without_wrap_flags() {
    for (name, cols) in [
        ("cc_bash_footer.txt", 80),
        ("cc_bash_boxed.txt", 80),
        ("cc_edit_footer_status.txt", 80),
        ("cc_wrapped_option_boxed.txt", 60),
        ("cc_old_menu_then_input.txt", 80),
        ("lookalike_footer_near_miss.txt", 80),
    ] {
        let a = engine(&screen(name), cols, Cur::Natural);
        let b = NoWrapFlags(engine(&screen(name), cols, Cur::Natural));
        assert_eq!(judge(&a), judge(&b), "{name}");
    }
}

/// A shell prompt printed straight after a full row (no newline at the end of the file), or
/// over the old tail of a wrapped label, sits on the row with the cursor: never a label tail.
#[test]
fn the_cursor_row_is_never_the_tail_of_an_option_label() {
    let glued = format!(
        "$ cat notes.txt\r\nPick one?\r\n❯ 1. Yes\r\n  2. {}user@host:~$ ",
        "y".repeat(40)
    );
    let over = format!(
        "Pick one?\r\n❯ 1. Yes\r\n  2. {}\x1b[4;1Huser@host:~$ \x1b[K",
        "y".repeat(50)
    );
    for bytes in [glued, over] {
        let mut e = Vt100Engine::new(Size { rows: 30, cols: 40 });
        e.feed(bytes.as_bytes());
        let (kind, d) = judge(&e);
        assert!(kind.is_none(), "{bytes:?}");
        assert!(d.is_none_or(|d| !d.anchored && !d.pending), "{bytes:?}");
    }
}
