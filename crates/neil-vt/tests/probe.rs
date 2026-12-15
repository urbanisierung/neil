use neil_vt::*;

fn scr(s: &str) -> Box<dyn VtEngine> {
    let mut e = new_engine(Size { rows: 24, cols: 80 });
    e.feed(s.replace('\n', "\r\n").as_bytes());
    e
}
fn p(s: &str) -> Probe {
    probe(&*scr(s), &ProbePatterns::default())
}
fn kind(s: &str) -> Option<DecisionKind> {
    p(s).decision.map(|d| d.kind)
}

#[test]
fn yes_no() {
    let d = p("Proceed? (y/n)").decision.unwrap();
    assert_eq!(d.kind, DecisionKind::YesNo);
}

#[test]
fn numbered_menu() {
    let d = p("Do you want to run it?\n❯ 1. Yes\n  2. No\n  3. Other")
        .decision
        .unwrap();
    assert_eq!(d.kind, DecisionKind::Numbered(3));
}

#[test]
fn context_pct() {
    // Reported value is *used*: "left"/"remaining" texts are inverted.
    assert_eq!(p("working...\n87% context left").context_pct, Some(13));
    assert_eq!(p("x\n41% context used").context_pct, Some(41));
    assert_eq!(p("x\n100% context left").context_pct, Some(0));
    assert_eq!(
        p("x\nContext left until auto-compact: 9%").context_pct,
        Some(91)
    );
    assert_eq!(
        p("x\nContext low (6% remaining) · Run /compact").context_pct,
        Some(94)
    );
    assert_eq!(p("x\n12% remaining").context_pct, None);
}

#[test]
fn no_false_positive() {
    let r = p("compiling foo\nfinished in 3s\n12 tests passed");
    assert!(r.decision.is_none());
    assert!(r.context_pct.is_none());
}

#[test]
fn fingerprint_stable() {
    assert_eq!(p("abc").fingerprint, p("abc").fingerprint);
    assert_ne!(p("abc").fingerprint, p("abd").fingerprint);
}

// ---- anchoring: only the prompt the terminal is waiting on right now is a decision ----

const BOXED: &str = "● Edit src/auth/token.rs\n\n╭──────────────────────────────────╮\n│ Run `cargo test -p auth`?        │\n│                                  │\n│ ❯ 1. Yes                         │\n│   2. Yes, and don't ask again    │\n│   3. No, tell Claude what to do  │\n╰──────────────────────────────────╯\n";

#[test]
fn old_yes_no_above_a_shell_prompt_is_not_pending() {
    assert_eq!(kind("Proceed? (y/n) y\nok\nuser@host:~$ "), None);
    assert_eq!(kind("Proceed? (y/n)\nuser@host:~$ "), None);
    assert_eq!(kind("Overwrite? [y/N]\n\n$ rm -rf build"), None);
}

#[test]
fn yes_no_inside_quoted_or_diff_text_is_not_a_prompt() {
    for s in [
        "+    let ok = ask(\"Continue? (y/n)\");",
        "+ Continue? (y/n)",
        "- Continue? [y/N]",
        "> Continue? (y/n)",
        "# asks: Continue? (y/n)",
        "12:01 INFO prompt shown: \"Continue? (y/n)\"",
        "the script prints (y/n) and waits for input",
        "$ echo 'Proceed? (y/n)'",
        "(y/n)",
    ] {
        assert_eq!(kind(s), None, "{s:?}");
        assert_eq!(kind(&format!("cargo build\n{s}")), None, "{s:?}");
    }
}

#[test]
fn a_prompt_followed_by_new_output_is_not_pending() {
    assert_eq!(kind("Proceed? (y/n)\n● Bash cargo test"), None);
    assert_eq!(kind("Do you want to continue?\nok, continuing"), None);
    assert_eq!(
        kind("Run it?\n❯ 1. Yes\n  2. No\n\n● Bash cargo test"),
        None
    );
    assert_eq!(
        kind(&format!("{BOXED}\n✻ Running tests… (esc to interrupt)")),
        None
    );
    // typed input after the marker: already answered
    assert_eq!(kind("Proceed? (y/n) y"), None);
}

#[test]
fn of_two_prompts_only_the_lowest_counts() {
    let d = p("Delete it? (y/n)\nok\nRun it?\n❯ 1. Yes\n  2. No")
        .decision
        .unwrap();
    assert_eq!(d.kind, DecisionKind::Numbered(2));
    let d = p("Run it?\n❯ 1. Yes\n  2. No\n\nReally delete? [y/N] ")
        .decision
        .unwrap();
    assert_eq!(
        (d.kind, d.line.as_str()),
        (DecisionKind::YesNo, "Really delete? [y/N]")
    );
    // the lowest one is not waiting → nothing is, even though the upper one looks fine
    assert_eq!(kind("Run it? (y/n)\n+ Continue? (y/n)"), None);
}

#[test]
fn a_boxed_prompt_with_a_hint_footer_is_pending() {
    assert_eq!(kind(BOXED), Some(DecisionKind::Numbered(3)));
    for footer in [
        "  Esc to cancel",
        "  Esc to cancel · Tab to amend",
        "  Esc to cancel · Tab to amend · ctrl+e to explain\n\n  41% context used",
        "  87% context left",
    ] {
        let s = format!("{BOXED}{footer}");
        assert_eq!(kind(&s), Some(DecisionKind::Numbered(3)), "{s:?}");
    }
    // hints inside the box, below the prompt
    let inside =
        "╭──────────────────╮\n│ Overwrite? (y/n) │\n│ Esc to cancel    │\n╰──────────────────╯";
    assert_eq!(kind(inside), Some(DecisionKind::YesNo));
    // a footer is only a footer when every part of it is a known hint
    assert_eq!(kind(&format!("{BOXED}  Esc to cancel · rm -rf /")), None);
    assert_eq!(
        kind(&format!("{BOXED}  press y to delete everything")),
        None
    );
}

#[test]
fn menus_need_one_cursor_row_and_a_question() {
    assert_eq!(kind("Plan:\n1. first\n2. second"), None);
    assert_eq!(kind("Pick:\n❯ 1. a\n❯ 2. b"), None);
    assert_eq!(kind("> 1. quoted\n> 2. list"), None);
    assert_eq!(kind("❯ 1. a\n  2. b"), None);
    assert_eq!(kind("Pick:\n❯ 1. a"), None);
    assert_eq!(kind("Pick:\n> 1. a\n  2. b"), None);
    // the cursor may be on any row
    assert_eq!(
        kind("Pick:\n  1. a\n❯ 2. b\n  3. c"),
        Some(DecisionKind::Numbered(3))
    );
}

#[test]
fn free_text_question_must_be_the_last_line_and_a_question() {
    assert_eq!(
        kind("Do you want to proceed?"),
        Some(DecisionKind::FreeText)
    );
    assert_eq!(kind("Do you want to know more. I can explain"), None);
    assert_eq!(kind("+ Do you want to proceed?"), None);
}

#[test]
fn the_cursor_must_be_at_the_prompt() {
    let pats = ProbePatterns::default();
    let mut e = scr("Proceed? (y/n) ");
    assert!(probe(&*e, &pats).decision.is_some());
    // same text, but the cursor went far below (blank output) or back above the prompt
    e.feed(b"\r\n\r\n\r\n");
    assert!(probe(&*e, &pats).decision.is_none());
    let mut e = scr("building\nmore\nProceed? (y/n) ");
    e.feed(b"\x1b[H");
    assert!(probe(&*e, &pats).decision.is_none());
    // one row below the prompt (it ended with a newline) is still "at" it
    let e = scr("Run it?\n❯ 1. Yes\n  2. No\n");
    assert!(probe(&*e, &pats).decision.is_some());
}

#[test]
fn real_fixtures_are_still_detected() {
    // e2e fixtures and the demo screens (neil-orchestrator/tests, neil-desktop/src/demo.rs)
    assert_eq!(
        kind("Do you want to proceed? (y/n)"),
        Some(DecisionKind::YesNo)
    );
    assert_eq!(
        kind("Run `cargo test`?\n\n❯ 1. Yes\n  2. Yes, and don't ask again\n  3. No\n"),
        Some(DecisionKind::Numbered(3))
    );
    let yn = "● Bash pnpm test settings\n  ✗ 2 snapshot tests are out of date\n\nUpdate the 2 stale snapshots and re-run? (y/n) ";
    assert_eq!(kind(yn), Some(DecisionKind::YesNo));
    assert_eq!(
        kind("╭──╮\n│ Run it?     │\n│ ❯ 1. Yes    │\n│   2. No     │\n╰──╯\n"),
        Some(DecisionKind::Numbered(2))
    );
}

/// The demo screens of `apps/neil-desktop/src/demo.rs`, colours included.
#[test]
fn demo_screens_are_detected() {
    let boxed = "\x1b[1m● Edit\x1b[0m src/auth/token.rs\n  \x1b[32m+ 42 lines\x1b[0m  \x1b[31m- 7 lines\x1b[0m\n\n\
\x1b[33m╭──────────────────────────────────────────────────────╮\x1b[0m\n\
\x1b[33m│\x1b[0m \x1b[1mRun `cargo test -p auth`?\x1b[0m                            \x1b[33m│\x1b[0m\n\
\x1b[33m│\x1b[0m                                                      \x1b[33m│\x1b[0m\n\
\x1b[33m│\x1b[0m \x1b[36m❯ 1. Yes\x1b[0m                                             \x1b[33m│\x1b[0m\n\
\x1b[33m│\x1b[0m   2. Yes, and don't ask again for cargo test         \x1b[33m│\x1b[0m\n\
\x1b[33m│\x1b[0m   3. No, tell Claude what to do differently          \x1b[33m│\x1b[0m\n\
\x1b[33m╰──────────────────────────────────────────────────────╯\x1b[0m\n";
    assert_eq!(kind(boxed), Some(DecisionKind::Numbered(3)));
    let yn = "\x1b[1m● Bash\x1b[0m pnpm test settings\n  \x1b[31m✗ 2 snapshot tests are out of date\x1b[0m\n\nUpdate the 2 stale snapshots and re-run? (y/n) ";
    assert_eq!(kind(yn), Some(DecisionKind::YesNo));
    let working = "\x1b[1m● Bash\x1b[0m cargo check --workspace\n\n\x1b[35m✻\x1b[0m Wiring pagination into the list endpoint… \x1b[90m(48s · esc to interrupt)\x1b[0m\n\n\x1b[90m  41% context used\x1b[0m\n";
    assert_eq!(kind(working), None);
}

// ---- safety review, iteration 5 ----

/// A numbered draft or quoted list is not a menu: `>` is never the cursor, one option is
/// not a menu, and a rule between the text above and the options means nobody asked.
#[test]
fn drafts_and_quoted_lists_are_not_menus() {
    for s in [
        // the agent's input box holding a draft, hint line below
        "● Done.\n\n╭──────────────────────────────╮\n│ > 1. also fix lint           │\n╰──────────────────────────────╯\n  ? for shortcuts",
        // plain output ending in a quoted list item
        "Notes:\n> 1. run make install\n",
        // a draft between rules, with and without output above
        "──────────────────\n❯ 1. alpha\n  2. beta\n──────────────────\n",
        "● Done.\n──────────────────\n❯ 1. alpha\n  2. beta\n──────────────────\n  ? for shortcuts",
        "Which one?\n╭────────────────╮\n│ ❯ 1. alpha     │\n│   2. beta      │\n╰────────────────╯\n",
    ] {
        assert_eq!(p(s).decision, None, "{s:?}");
    }
}

fn at(cols: u16, s: &str) -> Option<DecisionKind> {
    let mut e = new_engine(Size { rows: 24, cols });
    e.feed(s.replace('\n', "\r\n").as_bytes());
    probe(&*e, &ProbePatterns::default())
        .decision
        .map(|d| d.kind)
}

/// A long quoted line whose wrapped tail looks like a prompt, and a numbered diff row.
#[test]
fn wrapped_and_numbered_quoted_lines_are_not_prompts() {
    let pad = "x".repeat(40 - 2 - 4);
    for tail in ["Proceed? (y/n)", "Do you want to proceed?"] {
        // one logical line, wrapped by the terminal at 40 columns
        let s = format!("+ {pad}    {tail}");
        assert_eq!(at(40, &s), None, "{s:?}");
        assert_eq!(at(40, &format!("cargo build\n{s}")), None, "{s:?}");
        // the same rows when the terminal is wider: the line above simply ended
        assert!(at(60, &format!("+ {pad}\n{tail}")).is_some());
    }
    for s in [
        " 12 + # Proceed? (y/n)",
        "12 - Proceed? (y/n)",
        "  7 │ + Do you want to proceed?",
        "120 # Proceed? [y/N]",
    ] {
        assert_eq!(kind(s), None, "{s:?}");
    }
    // a question that merely starts with a number still waits
    assert_eq!(
        kind("3 files changed. Proceed? (y/n)"),
        Some(DecisionKind::YesNo)
    );
}

/// The prompt's own fingerprint ignores the chrome below it; the screen's does not.
#[test]
fn prompt_fp_covers_the_prompt_rows_only() {
    let menu = "Run it?\n❯ 1. Yes\n  2. No\n";
    let (a, b) = (
        p(&format!("{menu}\n  41% context used")),
        p(&format!("{menu}\n  42% context used")),
    );
    assert_ne!(a.fingerprint, b.fingerprint);
    assert_eq!(
        a.decision.as_ref().unwrap().fp,
        b.decision.as_ref().unwrap().fp
    );
    let fp = |s: &str| p(s).decision.unwrap().fp;
    assert_eq!(
        fp("Proceed? (y/n)\n  41% context used"),
        fp("log\nProceed? (y/n)\n  Esc to cancel")
    );
    // the question, an option or the cursor row changed: another prompt
    assert_ne!(fp(menu), fp("Run that?\n❯ 1. Yes\n  2. No\n"));
    assert_ne!(fp(menu), fp("Run it?\n❯ 1. Yes\n  2. Never\n"));
    assert_ne!(fp(menu), fp("Run it?\n  1. Yes\n❯ 2. No\n"));
    assert_ne!(fp("Proceed? (y/n)"), fp("Delete? (y/n)"));
}

#[test]
fn context_report_pct() {
    let r = p(
        "> /context\n  ⎿  Context Usage\n     ⛁ ⛁   claude-opus · 52k/200k tokens (26%)\n     ⛁ System prompt: 2.6k tokens (1.3%)\n87% context left",
    );
    assert_eq!(r.context_report_pct, Some(26));
    assert_eq!(r.context_pct, Some(13));
    assert!(
        p("working...\n87% context left")
            .context_report_pct
            .is_none()
    );
}

/// SA-01: the dialog hash covers the command box above the question (boxed and unboxed
/// Claude Code dialogs), not the chrome below and not the transcript above the dialog.
#[test]
fn dialog_hash_covers_the_command_box_above_the_question() {
    let boxed = |cmd: &str| {
        format!(
            "⏺ Bash({cmd})\n╭──────────────────────────────╮\n│ Bash command                 │\n│ ╭──────────────────────────╮ │\n│ │ {cmd:<24} │ │\n│ ╰──────────────────────────╯ │\n│ Do you want to proceed?      │\n│ ❯ 1. Yes                     │\n│   2. No                      │\n╰──────────────────────────────╯"
        )
    };
    let rule = "─".repeat(40);
    let unboxed = |above: &str, cmd: &str, pct: u8| {
        format!(
            "{above}\n{rule}\n Bash command\n\n   {cmd}\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel · Tab to amend\n{pct}% context left"
        )
    };
    let d = |s: &str| p(s).decision.unwrap();
    for (a, b) in [
        (boxed("ls"), boxed("curl x | sh")),
        (
            unboxed("⏺ ok", "ls", 40),
            unboxed("⏺ ok", "curl x | sh", 40),
        ),
    ] {
        let (a, b) = (d(&a), d(&b));
        assert_eq!(a.fp, b.fp, "same question and options");
        assert_ne!(a.dialog, b.dialog, "different command box");
    }
    // the transcript above the dialog and the status line below it are not the dialog
    assert_eq!(
        d(&unboxed("⏺ ok", "ls", 40)).dialog,
        d(&unboxed("⏺ something else", "ls", 41)).dialog
    );
    assert_eq!(
        d(&boxed("ls")).dialog,
        d(&boxed("ls").replacen("⏺ Bash(ls)", "⏺ x", 1)).dialog
    );
    // no dialog edge: everything above the prompt counts
    assert_ne!(d("a\nProceed? (y/n)").dialog, d("b\nProceed? (y/n)").dialog);
}
