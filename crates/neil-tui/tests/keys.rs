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
