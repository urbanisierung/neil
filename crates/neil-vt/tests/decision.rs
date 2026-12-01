use neil_vt::decision::extract;

#[test]
fn only_an_anchored_menu_offers_numbers() {
    let d = extract("Run it?\n❯ 1. Yes\n  2. No\n").unwrap();
    assert!(d.anchored && d.has_option(2) && !d.has_option(3));
    // boxed: borders below the options are not content
    let d = extract("╭────╮\n│ Run it?   │\n│ ❯ 1. Yes  │\n│   2. No   │\n╰────╯\n").unwrap();
    assert!(d.anchored && d.question == "Run it?");
    // text below, `>` cursor, gaps, more than nine, two cursors: shown, never answerable
    for s in [
        "Run it?\n❯ 1. Yes\n  2. No\n$ ",
        "Run it?\n> 1. Yes\n  2. No\n",
        "Run it?\n❯ 1. Yes\n  3. No\n",
        "Run it?\n❯ 2. Yes\n  3. No\n",
        "Run it?\n❯ 1. a\n❯ 2. b\n",
        "❯ 1. a\n 2. b\n 3. c\n 4. d\n 5. e\n 6. f\n 7. g\n 8. h\n 9. i\n 10. j\n",
    ] {
        let d = extract(s).unwrap();
        assert!(!d.anchored, "{s:?}");
        assert!((1..=99).all(|n| !d.has_option(n)), "{s:?}");
    }
    // a list glued above the menu is cut off at the menu's own "1."
    let d = extract("Plan:\n1. one\n2. two\n3. three\n❯ 1. Yes\n  2. No\n").unwrap();
    assert_eq!(d.options.len(), 2);
    assert!(d.anchored && !d.has_option(3));
}

#[test]
fn the_card_and_the_probe_share_one_notion_of_pending() {
    use neil_vt::decision::extract_at;
    // waiting prompts
    for s in [
        "building...\nOverwrite config.toml? (y/n) ",
        "Run it?\n❯ 1. Yes\n  2. No\n",
        "Run it?\n❯ 1. Yes\n  2. No\n  Esc to cancel · Tab to amend\n\n  41% context used",
        "Do you want to proceed?",
    ] {
        assert!(extract(s).unwrap().pending, "{s:?}");
    }
    // shown (the card may say what is on screen), but nothing may be typed into them
    for s in [
        "Overwrite config.toml? (y/n) y\n$ ",
        // `>` is quoted text or a draft, never the menu cursor (safety review, iteration 5)
        "Run it?\n> 1. Yes\n  2. No\n",
        // a lone option, and options under a rule instead of a question
        "Run it?\n❯ 1. Yes\n",
        "output\n────────\n❯ 1. alpha\n  2. beta\n────────\n",
        // a numbered diff / gutter row
        " 12 + # Proceed? (y/n)",
        "12 │ - Do you want to proceed?",
        "+ Overwrite config.toml? (y/n)",
        "Run it?\n❯ 1. Yes\n  2. No\n$ ",
        "Run it?\n❯ 1. Yes\n  2. No\n● Bash cargo test",
        "Plan:\n1. one\n2. two",
        "Do you want to proceed?\nyes please",
    ] {
        let d = extract(s).unwrap();
        assert!(!d.pending && !d.anchored, "{s:?}");
    }
    // a known footer line (whole line, exact) keeps a menu anchored (iteration 5) …
    let d = extract("Run it?\n❯ 1. Yes\n  2. No\n  Esc to cancel").unwrap();
    assert!(d.pending && d.anchored && d.has_option(1));
    // … a footer that is only made of known parts keeps it pending (Enter), numbers stay off
    let d = extract("Run it?\n❯ 1. Yes\n  2. No\n  Tab to amend · Esc to cancel").unwrap();
    assert!(d.pending && !d.anchored && !d.has_option(1));
    // the cursor (when known) must be at the prompt: rows 0..=3 here
    let s = "Run it?\n❯ 1. Yes\n  2. No\n";
    assert!(extract_at(s, Some((3, 0)), None).unwrap().anchored);
    assert!(extract_at(s, Some((1, 2)), None).unwrap().pending);
    assert!(!extract_at(s, Some((9, 0)), None).unwrap().pending);
    let below = format!("log\n{s}");
    assert!(!extract_at(&below, Some((0, 0)), None).unwrap().pending);
}

/// Safety review, iteration 5: "quoted text" is judged per logical line, not per screen row.
#[test]
fn the_wrapped_tail_of_a_longer_line_is_not_a_prompt() {
    use neil_vt::decision::extract_at;
    let pending = |s: &str, cols| extract_at(s, None, Some(cols)).unwrap().pending;
    let head = format!("+ {}", "x".repeat(18)); // 20 cells
    for tail in ["Proceed? (y/n)", "Do you want to proceed?"] {
        let s = format!("{head}\n{tail}");
        assert!(!pending(&s, 20), "{s:?}");
        assert!(pending(&s, 21), "the row above ends before the edge: {s:?}");
        assert!(
            extract_at(&s, None, None).unwrap().pending,
            "no width, no claim"
        );
    }
    // wide characters: two cells each, never under-counted
    assert!(!pending(
        &format!("{}\nProceed? (y/n)", "漢".repeat(10)),
        20
    ));
    // full-width chrome above is not a wrap: a rule, a box edge, a row of the same box
    let rule = "─".repeat(20);
    assert!(pending(&format!("{rule}\nProceed? (y/n)"), 20));
    let edge = format!("╭{}╮", "─".repeat(18));
    assert!(pending(&format!("{edge}\n│ Overwrite? (y/n)  │"), 20));
    let row = format!("│ {:<16} │", "config.toml");
    assert!(pending(
        &format!("{edge}\n{row}\n│ Overwrite? (y/n)  │"),
        20
    ));
    // … but a boxed row above an unboxed tail is
    assert!(!pending(&format!("{row}\nProceed? (y/n)"), 20));
}

#[test]
fn only_known_chrome_may_follow_a_prompt() {
    use neil_vt::decision::is_chrome;
    for l in [
        "",
        "   ",
        "╰────╯",
        "│    │",
        "  Esc to cancel",
        "(esc to cancel)",
        "↑/↓ to navigate · Enter to select",
        "7% context left",
        "100% context left",
        "0% context left",
    ] {
        assert!(is_chrome(l), "{l:?}");
    }
    for l in [
        "$ ",
        "user@host:~$",
        "Esc to cancel everything",
        "esc to interrupt",
        "Esc to cancel · y to wipe the disk",
        "41% context used by rm -rf",
        "1234% context",
        "999% context left",
        "101% context used",
        "000% context left",
        "07% context left",
        "% context",
        "ok",
    ] {
        assert!(!is_chrome(l), "{l:?}");
    }
}
