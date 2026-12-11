//! The Stage key registry as data (stage-spec §12): a golden listing of scope → chord →
//! action, and that the table loads and answers lookups. The registry tests of §14.3 are
//! in `tests/stage_registry.rs`.
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p neil-ui --test stage_keys`.
use neil_ui::stage::keys::{
    self, FieldKind, KeyClass, LensKind, ObjectKind, Risk, Scope, Stray, Way, act,
};
use neil_ui::{
    ChordFocus, ChordOutcome, GoMod, KeyChord, KeyMods, LogicalKey, Platform, chord_from_event,
};
use std::fmt::Write;

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

fn render() -> String {
    let mut out = String::new();
    writeln!(
        out,
        "## actions (name | label | verb | risk | needs | tags)"
    )
    .unwrap();
    for a in keys::actions() {
        let mut tags = Vec::new();
        if let Some(r) = a.repeat {
            tags.push(format!("repeat:{r:?}"));
        }
        if a.terminal_focus {
            tags.push("terminal-focus".into());
        }
        if a.housekeeping {
            tags.push("housekeeping".into());
        }
        if a.first_key {
            tags.push("first-key".into());
        }
        if let Some(w) = a.way {
            tags.push(format!("way:{w:?}"));
        }
        writeln!(
            out,
            "{} | {} | {:?} | {:?} | {} | {}",
            a.name,
            a.label,
            a.verb,
            a.risk,
            a.needs.text(),
            tags.join(" ")
        )
        .unwrap();
    }
    writeln!(out, "## menu map").unwrap();
    for (group, rows) in keys::menu_map() {
        let rows: Vec<String> = rows
            .iter()
            .map(|(c, a)| format!("{} {}", keys::chord_text(c), a.name))
            .collect();
        writeln!(out, "{group}: {}", rows.join(" · ")).unwrap();
    }
    writeln!(out, "## help notes").unwrap();
    for n in keys::HELP_NOTES {
        writeln!(out, "{}: {}", n.id, n.text).unwrap();
    }
    for s in Scope::all() {
        writeln!(
            out,
            "## scope {} (focus {:?}, stray {:?})",
            s.name(),
            s.focus(),
            s.stray()
        )
        .unwrap();
        for b in s.bindings() {
            let class = keys::key_class(&b.chord).map_or("no class".into(), |c| format!("{c:?}"));
            let chord = keys::chord_text(&b.chord);
            match b.action {
                None => writeln!(out, "{chord} [{class}] => (held back)").unwrap(),
                Some(a) => writeln!(
                    out,
                    "{chord} [{class}] => {} | {:?} | {:?} | {} | {}",
                    a.name,
                    a.verb,
                    a.risk,
                    a.needs.text(),
                    if a.repeats() { "repeat" } else { "once" }
                )
                .unwrap(),
            }
        }
    }
    out
}

#[test]
fn stage_keys_equal_the_snapshot() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/stage_keys.txt");
    let now = render();
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(path, &now).unwrap();
    }
    let want = std::fs::read_to_string(path).expect("golden file");
    assert_eq!(
        now, want,
        "the stage key table changed; see tests/golden/stage_keys.txt"
    );
}

#[test]
fn every_chord_is_in_one_class_and_a_member_of_it() {
    assert_eq!(keys::class_faults(), vec![]);
    assert_eq!(keys::key_class(&k("shift+a")), Some(KeyClass::ShiftOutside));
    assert_eq!(keys::key_class(&k("shift+o")), Some(KeyClass::ShiftInside));
    assert_eq!(
        keys::key_class(&k("shift+down")),
        Some(KeyClass::ShiftArrow)
    );
    assert_eq!(
        keys::key_class(&k("ctrl+shift+a")),
        Some(KeyClass::CtrlShift)
    );
    assert_eq!(keys::key_class(&k("alt+shift+a")), Some(KeyClass::AltShift));
    assert_eq!(keys::key_class(&k("alt+enter")), Some(KeyClass::Alt));
    assert_eq!(keys::key_class(&k("ctrl+,")), Some(KeyClass::Ctrl));
    assert_eq!(keys::key_class(&k("y")), Some(KeyClass::Plain));
    assert_eq!(keys::key_class(&k("ctrl+alt+g")), None);
    assert_eq!(keys::key_class(&k("shift+i")), None);
    for class in KeyClass::ALL {
        for c in class.members().unwrap_or_default() {
            assert_eq!(keys::classes_of(&c), vec![class], "{c:?}");
        }
    }
}

#[test]
fn every_class_member_is_bound_somewhere() {
    let bound: Vec<&KeyChord> = keys::all_bindings().map(|(_, b)| &b.chord).collect();
    for class in KeyClass::ALL {
        for c in class.members().unwrap_or_default() {
            assert!(bound.contains(&&c), "{c:?} of {class:?} is bound nowhere");
        }
    }
}

#[test]
fn a_chord_resolves_by_the_scope_in_focus() {
    let hosted = Scope::Object(ObjectKind::HostedAskYesNo);
    assert_eq!(hosted.resolve(&k("y")), Some(&act::ANSWER_SELECT));
    assert_eq!(hosted.resolve(&k("enter")), Some(&act::ANSWER_ENTER));
    assert_eq!(hosted.resolve(&k("shift+x")), Some(&act::TERMINATE));
    assert_eq!(hosted.resolve(&k("alt+enter")), Some(&act::TYPE_IN_IT));
    assert_eq!(hosted.resolve(&k("alt+g")), Some(&act::LENS_QUEUE));
    assert_eq!(hosted.resolve(&k("shift+down")), Some(&act::SNOOZE));
    // E4: a digit is a lens where no object has the keyboard, never on an object.
    assert_eq!(hosted.resolve(&k("1")), None);
    assert_eq!(Scope::Normal.resolve(&k("1")), Some(&act::LENS_QUEUE));
    assert_eq!(Scope::Normal.resolve(&k("8")), Some(&act::SETTINGS));
    let away = Scope::Object(ObjectKind::WatchedAsk);
    assert_eq!(away.resolve(&k("enter")), Some(&act::AWAY_OPEN));
    assert_eq!(away.resolve(&k("alt+enter")), Some(&act::OPEN_CLAUDE));
    assert_eq!(away.resolve(&k("t")), None);
    assert_eq!(
        Scope::Object(ObjectKind::ConfigChange).resolve(&k("shift+x")),
        Some(&act::DISCARD)
    );
    assert_eq!(
        Scope::Visit(ObjectKind::PullRequest).resolve(&k("esc")),
        Some(&act::VISIT_BACK)
    );
    assert_eq!(keys::action("approve"), Some(&act::APPROVE));
    assert_eq!(keys::action("resume_session"), Some(&act::RESUME_SESSION));
    assert_eq!(keys::action("nope"), None);
}

#[test]
fn approve_all_is_in_the_pr_lens_only() {
    for c in [k("alt+shift+a"), k("ctrl+shift+a")] {
        approve_all_of(&c);
    }
}

fn approve_all_of(c: &KeyChord) {
    for s in Scope::all() {
        let pr_lens = matches!(
            s,
            Scope::Lens {
                kind: LensKind::PullRequests,
                ..
            }
        );
        assert_eq!(s.resolve(c).is_some(), pr_lens, "{}", s.name());
    }
    let a = Scope::Lens {
        kind: LensKind::PullRequests,
        marks: false,
    }
    .resolve(c)
    .unwrap();
    assert_eq!(
        (a.name, a.risk, a.way),
        ("approve_all", Risk::OutsideEffect, Some(Way::ShiftConfirm))
    );
}

#[test]
fn marks_change_the_shift_arrows_of_a_lens() {
    let lens = |marks| Scope::Lens {
        kind: LensKind::Queue,
        marks,
    };
    assert_eq!(lens(false).resolve(&k("shift+down")), Some(&act::SNOOZE));
    assert_eq!(lens(false).resolve(&k("shift+right")), Some(&act::MUTE));
    assert_eq!(
        lens(true).resolve(&k("shift+down")),
        lens(true).resolve(&k("shift+j"))
    );
    assert_eq!(
        lens(true).resolve(&k("shift+up")),
        lens(true).resolve(&k("shift+k"))
    );
    assert_eq!(lens(true).resolve(&k("shift+right")), None);
    assert_eq!(lens(true).resolve(&k("a")), Some(&act::ARCHIVE_MARKED));
}

#[test]
fn scope_metadata() {
    let reply = Scope::Field(FieldKind::Reply);
    assert!(reply.is_field() && reply.is_outside_effect_field());
    assert!(!Scope::Field(FieldKind::Note).is_outside_effect_field());
    assert_eq!(reply.focus(), ChordFocus::TextField);
    assert_eq!(reply.resolve(&k("ctrl+enter")), Some(&act::FIELD_SEND));
    assert_eq!(reply.resolve(&k("enter")), Some(&act::FIELD_NEWLINE));
    assert_eq!(reply.resolve(&k("alt+enter")), Some(&act::FIELD_SEND));
    assert_eq!(reply.resolve(&k("ctrl+n")), Some(&act::NEW_SESSION));
    assert_eq!(reply.resolve(&k("ctrl+k")), Some(&act::MENU));
    assert_eq!(reply.resolve(&k("ctrl+z")), Some(&act::FIELD_UNDO));
    assert_eq!(Scope::FindField.focus(), ChordFocus::FindField);
    assert!(Scope::FindField.is_field() && !Scope::Menu.is_field());
    assert!(Scope::Confirm.is_confirm());
    assert_eq!(Scope::Confirm.stray(), Stray::CloseAndConsume);
    // E4: `Ctrl+J` for a terminal without the kitty protocol, `Ctrl+Enter` with it.
    // E1 (tui8): `Ctrl+S` first, the key the hints name.
    assert_eq!(Scope::Confirm.bindings().len(), 3);
    assert_eq!(
        Scope::Confirm.resolve(&k("ctrl+s")),
        Some(&act::CONFIRM_ACCEPT)
    );
    assert_eq!(reply.resolve(&k("ctrl+s")), Some(&act::FIELD_SEND));
    assert_eq!(Scope::Confirm.resolve(&k("alt+enter")), None);
    for c in ["ctrl+j", "ctrl+enter"] {
        assert_eq!(
            Scope::Confirm.resolve(&k(c)),
            Some(&act::CONFIRM_ACCEPT),
            "{c}"
        );
    }
    assert_eq!(Scope::Terminal.focus(), ChordFocus::Terminal);
    assert!(Scope::Terminal.reserves(&k("ctrl+enter")));
    assert_eq!(Scope::Terminal.resolve(&k("ctrl+enter")), None);
    // E4: `Ctrl+-` is the terminal's; `F10` is the menu there.
    assert_eq!(Scope::Terminal.resolve(&k("ctrl+-")), None);
    assert_eq!(Scope::Terminal.resolve(&k("f10")), Some(&act::MENU));
    assert!(Scope::Object(ObjectKind::PullRequest).is_object());
    assert_eq!(Scope::Locked.resolve(&k("esc")), Some(&act::BACK));
    assert_eq!(Scope::Locked.resolve(&k("ctrl+z")), Some(&act::UNDO));
    assert_eq!(Scope::Locked.resolve(&k("down")), None);
}

#[test]
fn the_menu_lists_what_normal_does() {
    let map = keys::menu_map();
    assert_eq!(
        map.iter().map(|(g, r)| (*g, r.len())).collect::<Vec<_>>(),
        [("GO", 8), ("PANES", 4), ("NEIL", 4)]
    );
    for (c, a) in map.iter().flat_map(|(_, rows)| rows) {
        assert_eq!(Scope::Menu.resolve(c), Some(*a), "{c:?}");
        assert_eq!(Scope::FindField.resolve(c), Some(*a), "{c:?}");
    }
}

#[test]
fn no_scope_binds_a_key_that_is_not_a_stage_key() {
    for s in keys::NOT_STAGE_KEYS {
        let c = k(s);
        for scope in Scope::all() {
            assert!(!scope.reserves(&c), "{s} in {}", scope.name());
        }
    }
}

#[test]
fn chord_from_event_asks_a_stage_scope() {
    let opt = KeyMods {
        alt: true,
        ..KeyMods::default()
    };
    let ev = |scope: Scope| {
        chord_from_event(
            LogicalKey::Character("©"),
            "KeyG",
            opt,
            Platform::MacOs,
            &scope,
        )
    };
    // K1 (2): Option+G on macOS is the queue lens on an object and in the find field.
    assert_eq!(ev(Scope::Normal), ChordOutcome::Chord(k("alt+g")));
    assert_eq!(ev(Scope::FindField), ChordOutcome::Chord(k("alt+g")));
    // K5: in every other field Option types.
    assert_eq!(
        ev(Scope::Field(FieldKind::Note)),
        ChordOutcome::Text("©".into())
    );
    // K7: the go modifier of the run travels with the scope.
    let sup = KeyMods {
        meta: true,
        ..KeyMods::default()
    };
    let scope = Scope::Normal.with_go(GoMod::Super);
    assert_eq!(
        chord_from_event(
            LogicalKey::Character("g"),
            "KeyG",
            sup,
            Platform::Linux,
            &scope
        ),
        ChordOutcome::Chord(k("alt+g"))
    );
}

#[test]
fn help_notes_say_what_the_spec_asks() {
    let ids: Vec<&str> = keys::HELP_NOTES.iter().map(|n| n.id).collect();
    assert_eq!(
        ids,
        [
            "option_follows_qwerty",
            "left_alt_only",
            "rebind",
            "ctrl_k_in_fields"
        ]
    );
}

/// Hints name the key the table binds, legacy-safe first (TUI plan 1.7): a rebind of the
/// table moves the hint with it.
#[test]
fn hints_name_the_keys_of_the_table() {
    use neil_ui::stage::keys::{Scope, accept_key, act, key_of, send_key};
    assert_eq!(accept_key(), "Ctrl+S");
    assert_eq!(send_key(), "Ctrl+S");
    assert_eq!(
        key_of(Scope::Normal, &act::NEW_SESSION).as_deref(),
        Some("Ctrl+N")
    );
    assert_eq!(key_of(Scope::Confirm, &act::NEW_SESSION), None);
}
