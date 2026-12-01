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
        "Run it?\n> 1. Yes\n  2. No\n",
        "Run it?\n❯ 1. Yes\n  2. No\n  Esc to cancel · Tab to amend\n\n  41% context used",
        "Do you want to proceed?",
    ] {
        assert!(extract(s).unwrap().pending, "{s:?}");
    }
    // shown (the card may say what is on screen), but nothing may be typed into them
    for s in [
        "Overwrite config.toml? (y/n) y\n$ ",
        "+ Overwrite config.toml? (y/n)",
        "Run it?\n❯ 1. Yes\n  2. No\n$ ",
        "Run it?\n❯ 1. Yes\n  2. No\n● Bash cargo test",
        "Plan:\n1. one\n2. two",
        "Do you want to proceed?\nyes please",
    ] {
        let d = extract(s).unwrap();
        assert!(!d.pending && !d.anchored, "{s:?}");
    }
    // a hint footer keeps a menu pending (Enter works); numbers stay off, as before
    let d = extract("Run it?\n❯ 1. Yes\n  2. No\n  Esc to cancel").unwrap();
    assert!(d.pending && !d.anchored && !d.has_option(1));
    // the cursor (when known) must be at the prompt: rows 0..=3 here
    let s = "Run it?\n❯ 1. Yes\n  2. No\n";
    assert!(extract_at(s, Some((3, 0))).unwrap().anchored);
    assert!(extract_at(s, Some((1, 2))).unwrap().pending);
    assert!(!extract_at(s, Some((9, 0))).unwrap().pending);
    let below = format!("log\n{s}");
    assert!(!extract_at(&below, Some((0, 0))).unwrap().pending);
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
        "% context",
        "ok",
    ] {
        assert!(!is_chrome(l), "{l:?}");
    }
}
