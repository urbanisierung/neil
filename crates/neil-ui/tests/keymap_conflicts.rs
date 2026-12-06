//! The Settings key (`Ctrl+,`; the integrations hub's key before the views) conflicts with nothing: not another binding, not a
//! mode's own chord, not a key Neil sends to a session, not a terminal or shell key.
mod common;
use common::*;
use neil_ui::{Action, KeyChord, Keymap, Mode, SETTINGS_KEY, UiState, default_bindings, palette};
use std::collections::{BTreeSet, HashSet};

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

/// Keys a terminal, shell (readline) or terminal emulator already uses. Ctrl+letter is a
/// control code; the rest are the common word / line / copy / paste chords.
fn terminal_and_shell_keys() -> BTreeSet<String> {
    let mut v: BTreeSet<String> = ('a'..='z').map(|c| format!("ctrl+{c}")).collect();
    for extra in [
        "ctrl+\\",
        "ctrl+]",
        "ctrl+^",
        "ctrl+_",
        "ctrl+space",
        "ctrl+shift+c",
        "ctrl+shift+v",
        "ctrl+insert",
        "shift+insert",
        "ctrl+left",
        "ctrl+right",
        "ctrl+backspace",
        "ctrl+delete",
        "alt+b",
        "alt+f",
        "alt+d",
        "alt+backspace",
        "alt+.",
        "alt+left",
        "alt+right",
    ] {
        v.insert(extra.into());
    }
    v
}

/// What the window sends to a session's terminal: answers, and text typed into a prompt
/// (`i`, `f`, wizard text). No raw Ctrl or Alt chord is ever forwarded.
fn session_keys() -> Vec<KeyChord> {
    let mut v = vec![k("y"), k("n"), k("enter"), k("esc")];
    v.extend((1..=9).map(|n| k(&n.to_string())));
    v
}

/// Chords a mode or the shell handles itself, ahead of (or beside) the keymap.
const MODAL_CHORDS: &[&str] = &[
    "ctrl+g", // search: next match
    "ctrl+y", // search: copy the matched line
    "ctrl+v", // paste into the hub's box / a prompt
    "ctrl+=", // zoom (physical keys, handled by the shell)
    "ctrl+-", "ctrl+0",
];

#[test]
fn no_default_chord_is_bound_twice() {
    // Views have chords of their own (`m` mutes in Sessions, pauses in Feed): a chord may
    // repeat across views, never within one scope, and a view chord never shadows a global.
    let mut seen = HashSet::new();
    let mut global = HashSet::new();
    for (key, a) in default_bindings() {
        let scope = neil_ui::registry::scope_of(&a);
        assert!(seen.insert((scope, k(key))), "{key} is bound twice");
        if scope == neil_ui::registry::Scope::Global {
            global.insert(k(key));
        }
    }
    for (key, a) in default_bindings() {
        if neil_ui::registry::scope_of(&a) != neil_ui::registry::Scope::Global {
            assert!(!global.contains(&k(key)), "{key} shadows a global chord");
        }
    }
}

#[test]
fn the_hub_key_has_ctrl_or_alt_and_resolves_to_the_hub() {
    let c = k(SETTINGS_KEY);
    assert!(c.ctrl || c.alt, "{SETTINGS_KEY}");
    let km = Keymap::defaults();
    assert_eq!(
        km.resolve(&c, &Mode::Normal),
        Some(Action::GoView(neil_ui::registry::ViewId::Settings))
    );
    assert_eq!(
        km.key_for(&Action::GoView(neil_ui::registry::ViewId::Settings))
            .as_deref(),
        Some("Ctrl+,")
    );
    // Exactly one binding uses it.
    let n = default_bindings()
        .into_iter()
        .filter(|(key, _)| k(key) == c)
        .count();
    assert_eq!(n, 1);
}

#[test]
fn the_hub_key_conflicts_with_nothing() {
    let c = k(SETTINGS_KEY);
    // Terminal and shell keys (compared as parsed chords, so spelling does not matter).
    for t in terminal_and_shell_keys() {
        assert_ne!(k(&t), c, "{t} is a terminal / shell key");
    }
    // Keys sent to a session.
    assert!(!session_keys().contains(&c));
    // A mode's own chords.
    for m in MODAL_CHORDS {
        assert_ne!(k(m), c, "{m}");
    }
    // Every other default binding, including the Ctrl ones.
    for (key, a) in default_bindings() {
        if k(key) == c {
            assert_eq!(a, Action::GoView(neil_ui::registry::ViewId::Settings));
        }
    }
    // No other chord reads like it once Shift is folded in (`Ctrl+Shift+,` is a different key
    // on some layouts but must not be bound to something else by default either).
    let shifted = KeyChord {
        shift: true,
        ..c.clone()
    };
    assert!(!default_bindings().iter().any(|(key, _)| k(key) == shifted));
}

#[test]
fn the_hub_key_does_nothing_while_typing() {
    // In every text or list mode the chord goes to Settings (a go-to-view chord works
    // everywhere); with Ctrl held it is never text.
    let c = k(SETTINGS_KEY);
    let km = Keymap::defaults();
    for m in [
        Mode::Wizard,
        Mode::Filter,
        Mode::Palette,
        Mode::Search,
        Mode::Notices,
        Mode::Inbox,
    ] {
        assert_eq!(
            km.resolve(&c, &m),
            Some(Action::GoView(neil_ui::registry::ViewId::Settings)),
            "{m:?}"
        );
    }
}

#[test]
fn the_old_key_is_free_and_no_default_chord_has_two_meanings() {
    let km = Keymap::defaults();
    assert_eq!(km.resolve(&k("shift+c"), &Mode::Normal), None);
    // The palette never shows one key for two entries.
    let c = cfg();
    let st = UiState {
        integrations: Some(neil_ui::integrations::HubInfo::default()),
        ..Default::default()
    };
    let items = palette::snapshot(&st, &c, None, Some(&km), 0);
    for p in items.iter().filter(|p| p.light.is_none()) {
        if let Some(keys) = &p.keys {
            // Entries sharing one action (an alias) show the same key; different actions never do.
            let same: Vec<_> = items
                .iter()
                .filter(|q| {
                    q.light.is_none() && q.keys.as_ref() == Some(keys) && q.action != p.action
                })
                .map(|q| q.label.clone())
                .collect();
            assert!(same.is_empty(), "{keys} on {} and {same:?}", p.label);
        }
    }
}
