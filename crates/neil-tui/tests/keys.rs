//! Plan 0.4: every default chord of the registry, delivered as a legacy terminal and as the
//! kitty keyboard protocol deliver it, read back through the TUI's key adapter. With the
//! kitty protocol every chord must arrive as itself; the legacy result (which chords are
//! unreachable and what arrives instead) is the golden file `tests/golden/keys.txt`, which
//! phase 1.7 empties of unreachable defaults (E4). `UPDATE_SNAPSHOTS=1` rewrites it.

use neil_tui::rt::input::{Proto, SetScope, chord_on, deliver};
use neil_ui::keymap::{ChordFocus, ChordOutcome, KeyChord, Platform};
use std::collections::HashSet;

fn table() -> (String, usize, usize) {
    let binds = neil_ui::keymap::default_bindings();
    let bound: HashSet<KeyChord> = binds
        .iter()
        .filter_map(|(c, _)| c.parse::<KeyChord>().ok().map(KeyChord::normalized))
        .collect();
    let scope = SetScope {
        bound: &bound,
        focus: ChordFocus::Object,
    };
    let mut out = String::new();
    let (mut legacy_bad, mut kitty_bad) = (0, 0);
    for (text, action) in &binds {
        let chord = text
            .parse::<KeyChord>()
            .expect("registry chord")
            .normalized();
        let read = |p: Proto| -> Result<(), String> {
            let Some(ev) = deliver(&chord, p) else {
                return Err("nothing arrives".into());
            };
            match chord_on(&ev, &scope, Platform::Linux) {
                ChordOutcome::Chord(c) if c == chord => Ok(()),
                ChordOutcome::Chord(c) => Err(format!(
                    "arrives as {}",
                    c.label_for(Platform::Linux, neil_ui::keymap::GoMod::Alt)
                )),
                o => Err(format!("arrives as {o:?}")),
            }
        };
        if read(Proto::Kitty).is_err() {
            kitty_bad += 1;
        }
        let legacy = match read(Proto::Legacy) {
            Ok(()) => "ok".to_string(),
            Err(e) => {
                legacy_bad += 1;
                format!("UNREACHABLE ({e})")
            }
        };
        let kitty = if read(Proto::Kitty).is_ok() {
            "ok"
        } else {
            "UNREACHABLE"
        };
        out.push_str(&format!(
            "{text} => {action:?} | legacy: {legacy} | kitty: {kitty}\n"
        ));
    }
    out.push_str(&format!(
        "-- {} chords; unreachable: legacy {legacy_bad}, kitty {kitty_bad}\n",
        binds.len()
    ));
    (out, legacy_bad, kitty_bad)
}

#[test]
fn registry_chords_in_legacy_and_kitty_terminals() {
    let (got, legacy_bad, kitty_bad) = table();
    // The kitty protocol restores every chord, except the meta key on Linux, where the
    // chord builder reads Super as its own modifier (the registry has none by default).
    assert_eq!(kitty_bad, 0, "{got}");
    assert!(
        legacy_bad > 0,
        "E4 lists chords a legacy terminal cannot send"
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/keys.txt");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).expect("golden file; UPDATE_SNAPSHOTS=1");
    assert_eq!(
        want, got,
        "key table changed; review and run with UPDATE_SNAPSHOTS=1"
    );
}

/// Plan 1.7, E4: every stage action keeps, in every scope that binds it, one chord a legacy
/// terminal (no kitty protocol) can send and the TUI reads back as that chord. Kitty-only
/// chords may stay as extra bindings. A text field may leave out the global chords (in a
/// field `Alt` and a character type nothing, K5): `Esc` leaves the field first. An action
/// of the field itself is reachable in it.
#[test]
fn every_stage_action_has_a_legacy_chord_in_each_scope() {
    use neil_ui::stage::keys::{Scope, all_bindings};
    use std::collections::{BTreeMap, BTreeSet};
    let reach = |s: Scope, c: &KeyChord| -> bool {
        let Some(ev) = deliver(c, Proto::Legacy) else {
            return false;
        };
        matches!(chord_on(&ev, &s, Platform::Linux), ChordOutcome::Chord(got) if got == *c)
    };
    // (scope, action) -> (any legacy chord, chords)
    let mut seen: BTreeMap<(String, &str), (bool, BTreeSet<String>)> = BTreeMap::new();
    for (s, b) in all_bindings() {
        let Some(a) = b.action else { continue };
        let e = seen.entry((s.name(), a.name)).or_default();
        e.0 |= reach(s, &b.chord);
        e.1.insert(format!(
            "{:?}",
            b.chord
                .label_for(Platform::Linux, neil_ui::keymap::GoMod::Alt)
        ));
    }
    // The actions some scope that is no text field reaches.
    let outside: BTreeSet<&str> = (seen.iter())
        .filter(|((s, _), (ok, _))| *ok && !s.starts_with("field:") && s != "find_field")
        .map(|((_, a), _)| *a)
        .collect();
    let bad: Vec<String> = (seen.iter())
        .filter(|((s, a), _)| {
            !((s.starts_with("field:") || s == "find_field") && outside.contains(a))
        })
        .filter(|(_, (ok, _))| !ok)
        .map(|((s, a), (_, c))| format!("{s}: {a} {c:?}"))
        .collect();
    assert!(
        bad.is_empty(),
        "{} unreachable:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// E1 (tui8): the commit key `Ctrl+S` reaches every confirm and every sending field as
/// itself in a legacy terminal (no kitty protocol), and is no key of terminal focus.
#[test]
fn ctrl_s_commits_in_a_legacy_terminal() {
    use neil_ui::stage::keys::{FieldKind, Scope, act};
    let c: KeyChord = "ctrl+s".parse().unwrap();
    for (s, a) in [
        (Scope::Confirm, &act::CONFIRM_ACCEPT),
        (Scope::Field(FieldKind::Reply), &act::FIELD_SEND),
    ] {
        let ev = deliver(&c, Proto::Legacy).expect("a legacy terminal sends Ctrl+S");
        assert!(
            matches!(chord_on(&ev, &s, Platform::Linux), ChordOutcome::Chord(got) if got == c),
            "{}",
            s.name()
        );
        assert_eq!(s.resolve(&c), Some(a), "{}", s.name());
    }
    assert!(!Scope::Terminal.reserves(&c));
}
