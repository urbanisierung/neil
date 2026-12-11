//! E1 (tui8): `keys.commit` moves the commit key, and every hint follows. One test in its
//! own binary: the commit key is process-wide (read once at start).

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_ui::keymap::KeyChord;
use neil_ui::stage::keys::{FieldKind, Scope, accept_key, act, commit, send_key};

fn ch(s: &str) -> KeyChord {
    s.parse::<KeyChord>().unwrap().normalized()
}

#[test]
fn keys_commit_moves_behaviour_and_every_hint() {
    // Default: Ctrl+S, named by every hint.
    assert_eq!(commit::set(""), Ok(()));
    assert_eq!(accept_key(), "Ctrl+S");
    assert_eq!(send_key(), "Ctrl+S");
    assert!(neil_tui::ui::textarea::hint().starts_with("Ctrl+S send"));
    let confirm = Scope::Confirm;
    let reply = Scope::Field(FieldKind::Reply);
    assert_eq!(confirm.resolve(&ch("ctrl+s")), Some(&act::CONFIRM_ACCEPT));
    assert_eq!(reply.resolve(&ch("ctrl+s")), Some(&act::FIELD_SEND));
    // The old chords stay bound, silently.
    for c in ["ctrl+j", "ctrl+enter"] {
        assert_eq!(confirm.resolve(&ch(c)), Some(&act::CONFIRM_ACCEPT), "{c}");
    }
    assert_eq!(reply.resolve(&ch("alt+enter")), Some(&act::FIELD_SEND));
    // Outside a confirm or a field the commit key does nothing.
    assert_eq!(Scope::Normal.resolve(&ch("ctrl+s")), None);
    assert!(
        !Scope::Terminal.reserves(&ch("ctrl+s")),
        "the PTY's in terminal focus"
    );

    // Not every terminal sends these: refused, Ctrl+S stays.
    for bad in [
        "ctrl+j",
        "ctrl+enter",
        "ctrl+shift+s",
        "ctrl+c",
        "enter",
        "y",
        "nonsense+",
    ] {
        assert!(commit::set(bad).is_err(), "{bad}");
        assert_eq!(accept_key(), "Ctrl+S", "{bad}");
    }

    // `keys.commit = "alt+s"`: Alt+S commits in a confirm and a field, and every hint
    // names it.
    assert_eq!(commit::set("alt+s"), Ok(()));
    assert_eq!(accept_key(), "Alt+S");
    assert_eq!(send_key(), "Alt+S");
    assert_eq!(confirm.resolve(&ch("alt+s")), Some(&act::CONFIRM_ACCEPT));
    assert_eq!(reply.resolve(&ch("alt+s")), Some(&act::FIELD_SEND));
    assert!(neil_tui::ui::textarea::hint().starts_with("Alt+S send"));
    let cap = neil_ui::stage::pane::chip_of(confirm, &commit::canon())
        .unwrap()
        .cap;
    assert_eq!(cap, "Alt+S", "the confirm bar's cap");
    // Alt+S keeps its meaning elsewhere (the sessions lens).
    assert_eq!(
        Scope::Normal.resolve(&ch("alt+s")),
        Some(&act::LENS_SESSIONS)
    );
    // The text area sends on it.
    let mut ta = neil_tui::ui::textarea::TextArea::with_text("hi");
    let ev = ratatui::crossterm::event::KeyEvent::new(
        ratatui::crossterm::event::KeyCode::Char('s'),
        ratatui::crossterm::event::KeyModifiers::ALT,
    );
    assert_eq!(ta.key(&ev), neil_tui::ui::textarea::Edit::Send);
    // The lanes confirm takes it; the help sheet and the confirm bar name it.
    let mut t = TestLoop::new(App::with_fleet(Fleet::demo(1)), 120, 40);
    t.core.app.lanes.on = true;
    assert!(neil_tui::views::lanes::confirms(&ev));
    let s = t.render();
    assert!(!s.contains("Ctrl+S"), "no hint names the old key:\n{s}");

    assert_eq!(commit::set("ctrl+s"), Ok(()));
    assert_eq!(accept_key(), "Ctrl+S");
    assert_eq!(confirm.resolve(&ch("alt+s")), None);
}
