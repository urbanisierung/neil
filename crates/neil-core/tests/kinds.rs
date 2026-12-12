//! The kind table (`tui10-kind`): one row per variant, unique marks and letters, stored
//! strings unchanged, and the `add_item` allow-list.
use neil_core::kind::{ActivityKind, ItemState, KINDS, Origin, State, add_item_allowed};
use std::collections::HashSet;

#[test]
fn every_variant_has_its_row() {
    assert_eq!(ActivityKind::ALL.len(), KINDS.len());
    for (i, k) in ActivityKind::ALL.iter().enumerate() {
        assert_eq!(k.spec().kind, *k);
        assert_eq!(KINDS[i].kind, *k);
    }
}

#[test]
fn stored_strings_are_todays() {
    let want = [
        "local",
        "cloud",
        "terminal",
        "pr",
        "slack",
        "watch_pr",
        "watch_cmd",
        "note",
    ];
    for (k, s) in ActivityKind::ALL.iter().zip(want) {
        assert_eq!(k.as_str(), s);
        assert_eq!(ActivityKind::parse(s), Some(*k));
    }
    assert_eq!(ActivityKind::parse("issue_later"), None);
}

#[test]
fn marks_and_letters_are_unique() {
    let marks: HashSet<char> = KINDS.iter().map(|k| k.mark).collect();
    assert_eq!(marks.len(), KINDS.len());
    let letters: Vec<char> = KINDS.iter().filter_map(|k| k.add).collect();
    let set: HashSet<char> = letters.iter().copied().collect();
    assert_eq!(set.len(), letters.len());
    // The picker's own entries (subscribe, Slack thread, quick session, opencode).
    for c in ['s', 'k', 'q', 'o'] {
        assert!(!set.contains(&c), "{c} is the picker's own");
    }
    for k in KINDS {
        if let Some(c) = k.add {
            assert!(c.is_ascii_lowercase());
            assert_eq!(ActivityKind::of_letter(c), Some(k.kind));
        }
    }
}

#[test]
fn hidden_kinds_have_no_letter_and_only_need_kinds_can_need() {
    for k in KINDS {
        if k.origin == Origin::Hidden {
            assert_eq!(k.add, None, "{}", k.stored);
        }
    }
    assert!(!ActivityKind::Pr.spec().can_need);
    assert!(ActivityKind::WatchPr.spec().polled);
}

#[test]
fn add_item_refuses_derived_hidden_and_own_step_kinds() {
    // Only item kinds a user adds directly (`item: true`, `Direct`).
    for k in KINDS {
        assert_eq!(
            add_item_allowed(k),
            k.item && k.origin == Origin::Direct,
            "{}",
            k.stored
        );
        if k.origin != Origin::Direct || k.kind == ActivityKind::WatchPr {
            assert!(!add_item_allowed(k), "{}", k.stored);
        }
    }
    assert!(add_item_allowed(ActivityKind::Issue.spec()));
    let item = neil_core::kind::KindSpec {
        item: true,
        origin: Origin::Direct,
        ..*ActivityKind::WatchCmd.spec()
    };
    assert!(add_item_allowed(&item));
    let derived = neil_core::kind::KindSpec {
        origin: Origin::Derived,
        ..item
    };
    assert!(!add_item_allowed(&derived));
}

#[test]
fn states_have_eight_distinct_glyphs() {
    let g: HashSet<&str> = State::ALL.iter().map(|s| s.glyph()).collect();
    assert_eq!(g.len(), 8);
    assert_eq!(State::default(), State::Unknown);
}

#[test]
fn item_state_is_capped_and_keeps_only_https() {
    let s = ItemState {
        state: State::Open,
        text: format!("a\nb{}", "x".repeat(500)),
        url: Some("http://acme.example/1".into()),
        facts: (0..40).map(|i| (format!("k{i}"), "v".into())).collect(),
        ..Default::default()
    }
    .clean();
    assert!(!s.text.contains('\n'));
    assert!(s.text.chars().count() <= 201);
    assert_eq!(s.url, None);
    assert_eq!(s.facts.len(), 16);
    let ok = ItemState {
        url: Some("https://github.com/acme/widgets/issues/1".into()),
        ..Default::default()
    }
    .clean();
    assert!(ok.url.is_some());
    for bad in [
        "https://user:pw@github.com/acme/widgets",
        "https://github.com/acme/widgets?access_token=abc",
    ] {
        let s = ItemState {
            url: Some(bad.into()),
            ..Default::default()
        }
        .clean();
        assert_eq!(s.url, None, "{bad}");
    }
}

#[test]
fn the_note_is_a_direct_item_kind_that_never_needs_you() {
    let n = ActivityKind::Note.spec();
    assert_eq!((n.stored, n.mark, n.add), ("note", '✎', Some('n')));
    assert!(n.item && !n.polled && !n.can_need && !n.parent_of_sessions);
    assert_eq!(n.origin, Origin::Direct);
}

#[test]
fn slack_is_hidden_and_has_no_letter() {
    let s = ActivityKind::Slack.spec();
    assert_eq!(s.origin, Origin::Hidden);
    assert_eq!(s.add, None);
    assert!(!s.item);
    assert_eq!(ActivityKind::parse("slack"), Some(ActivityKind::Slack));
}
