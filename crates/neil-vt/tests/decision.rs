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
