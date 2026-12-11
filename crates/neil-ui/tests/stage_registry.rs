//! Registry tests of stage-spec §14.3 and invariant I13 (§18) against the Stage key table
//! (`neil_ui::stage::keys`). Every test walks every scope of `Scope::all()`; none of them
//! reads a hand-copied copy of the table. Test 9 (`chips_resolve_to_enabled_commands`) is in
//! `stage_safety.rs`, which has the fixtures and the harness; so is what the reducer does
//! with the ways of test 4 (I7, I8: the fuzz, the confirms, the fields, `Alt+X`).
use neil_ui::stage::keys::{
    self, Binding, KeyClass, ObjectKind, Repeat, Risk, Scope, StageAction, Verb, Way,
};
use neil_ui::{
    ALT_LETTERS, ChordOutcome, KeyChord, KeyMods, LogicalKey, Platform, chord_from_event,
};
use std::collections::BTreeSet;

const PLATFORMS: [Platform; 3] = [Platform::Linux, Platform::Windows, Platform::MacOs];

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

fn text(c: &KeyChord) -> String {
    keys::chord_text(c)
}

fn mods(ctrl: bool, alt: bool) -> KeyMods {
    KeyMods {
        ctrl,
        alt,
        ..KeyMods::default()
    }
}

fn name(a: Option<&StageAction>) -> &str {
    a.map_or("(held back)", |a| a.name)
}

// --- I13, registry test 1 ---

/// A chord is bound at most once in each table of a scope. A later table may take a chord
/// from an earlier one on purpose (the object's own table over the shared one); a chord
/// twice in one table is two actions on one key.
#[test]
fn one_chord_one_action_per_scope() {
    let mut faults = Vec::new();
    for scope in Scope::all() {
        for (i, layer) in scope.layers().iter().enumerate() {
            for (j, b) in layer.iter().enumerate() {
                for other in &layer[j + 1..] {
                    if other.chord == b.chord {
                        faults.push(format!(
                            "{} layer {i}: {} is {} and {}",
                            scope.name(),
                            text(&b.chord),
                            name(b.action),
                            name(other.action),
                        ));
                    }
                }
            }
        }
        // The effective table answers one action per chord.
        let chords: BTreeSet<String> = scope.bindings().iter().map(|b| text(&b.chord)).collect();
        assert_eq!(
            chords.len(),
            scope.bindings().len(),
            "{}: effective bindings repeat a chord",
            scope.name()
        );
    }
    assert!(
        faults.is_empty(),
        "chords bound twice:\n{}",
        faults.join("\n")
    );
}

// --- I13, registry test 2 ---

fn harmless(a: Option<&StageAction>) -> bool {
    a.is_some_and(|a| a.risk == Risk::Harmless)
}

/// The listed exceptions of §14.2 (a): `Enter`, and `Shift+Down` / `Shift+Up` between a
/// lens with marks (extend) and any other object scope (queue order).
fn listed_exception(c: &KeyChord, a: Scope, b: Scope) -> bool {
    if c.key == "enter" && !c.ctrl && !c.alt && !c.shift {
        return true;
    }
    let order = !c.ctrl && !c.alt && c.shift && matches!(c.key.as_str(), "down" | "up");
    let marks = |s: Scope| matches!(s, Scope::Lens { marks: true, .. });
    order && (marks(a) != marks(b))
}

#[test]
fn same_verb_across_object_scopes() {
    let scopes: Vec<Scope> = Scope::all().into_iter().filter(|s| s.is_object()).collect();
    assert!(scopes.len() > 20, "object scopes: {}", scopes.len());
    let mut faults = BTreeSet::new();
    let mut compared = 0;
    for (i, &sa) in scopes.iter().enumerate() {
        for &sb in &scopes[i + 1..] {
            for b in sa.bindings() {
                let Some(other) = sb.binding(&b.chord) else {
                    continue;
                };
                if b.action.map(|a| a.name) == other.action.map(|a| a.name) {
                    continue;
                }
                compared += 1;
                let same_verb = matches!((b.action, other.action),
                    (Some(x), Some(y)) if x.verb == y.verb);
                let both_harmless = harmless(b.action) && harmless(other.action);
                if !(same_verb || both_harmless || listed_exception(&b.chord, sa, sb)) {
                    faults.insert(format!(
                        "{}: {} in {} but {} in {}",
                        text(&b.chord),
                        name(b.action),
                        sa.name(),
                        name(other.action),
                        sb.name()
                    ));
                }
            }
        }
    }
    assert!(
        compared > 10,
        "the table has too few shared chords: {compared}"
    );
    assert!(
        faults.is_empty(),
        "one chord, two verbs:\n{}",
        faults.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// The exceptions are real: they do differ, so the allowance is not dead code.
#[test]
fn the_listed_exceptions_exist() {
    let shift_down = k("shift+down");
    let stage = Scope::Object(ObjectKind::HostedSession).resolve(&shift_down);
    let marked = Scope::Lens {
        kind: keys::LensKind::Queue,
        marks: true,
    }
    .resolve(&shift_down);
    assert_ne!(stage.map(|a| a.verb), marked.map(|a| a.verb));
    let enter = k("enter");
    let verbs: BTreeSet<String> = Scope::all()
        .into_iter()
        .filter(|s| s.is_object())
        .filter_map(|s| s.resolve(&enter))
        .map(|a| format!("{:?}", a.verb))
        .collect();
    assert!(verbs.len() > 1, "Enter: {verbs:?}");
}

// --- registry test 4 (complete: PLAN task 12.1) ---

/// The acts of the first way of §10, as its table lists them: a `Shift` key, then a
/// confirm that names the object.
const SHIFT_CONFIRM: [&str; 14] = [
    "approve",
    "auto_merge",
    "rerun",
    "discard",
    "terminate",
    "skip",
    "attach",
    "shell_with_command",
    "approve_all",
    "allow_accept",
    "allow_revoke",
    "teleport",
    "from_pr",
    "alongside",
];

/// The acts of the second way: a field or a dialog. `start_session_on` is "start a
/// session on it…"; `new_session`, `resume_session`, `run_workflow` and `edit_config` are
/// the dialogs.
const FIELD_OR_DIALOG: [&str; 10] = [
    "reply",
    "follow_up",
    "start_session_on",
    "browser_check",
    "result",
    "new_session",
    "resume_session",
    "run_workflow",
    "edit_config",
    // B53: post to anu… (a dialog; the preview, then the post).
    "anu_post",
];

/// The final key of the first two ways: `Ctrl+Enter`, as the action of a confirm scope and
/// of a field whose content leaves Neil.
const FINAL_KEYS: [(&str, Way); 2] = [
    ("confirm_accept", Way::ShiftConfirm),
    ("field_send", Way::Field),
];

/// A hosted object: Neil has its terminal, so it can have shell tabs (§10 "Shell tabs").
fn hosted_kind(k: ObjectKind) -> bool {
    matches!(
        k,
        ObjectKind::HostedAskYesNo
            | ObjectKind::HostedAskNumbered
            | ObjectKind::HostedSession
            | ObjectKind::HostedSending
    )
}

/// Registry test 4, first half: every action with an outside effect, and every destroy, is
/// reached by exactly one of the three ways of §10, and the chords that reach it are the
/// chords of that way. The shell tab chords `Alt+T` and `Alt+X` are the stated case of I7.
#[test]
fn every_outside_effect_is_reached_by_one_of_the_three_ways() {
    // E4: without the kitty protocol the final key is `Ctrl+J` in a confirm and
    // `Alt+Enter` in the reply field.
    let final_chords = [k("ctrl+j"), k("alt+enter"), k("ctrl+enter")];
    let finals: BTreeSet<&str> = FINAL_KEYS.iter().map(|(n, _)| *n).collect();
    let mut by_way: std::collections::BTreeMap<String, BTreeSet<&str>> = Default::default();
    for a in keys::actions() {
        // One way each, and no way without an outside effect (but `Alt+T`: a new shell is
        // inside Neil and still the stated case, by chord only).
        match a.way {
            Some(w) => {
                assert!(
                    a.is_outside() || (w == Way::ShellChord && a.name == "shell_new"),
                    "{}: a way of §10 ({w:?}) on an act with risk {:?}",
                    a.name,
                    a.risk
                );
                by_way.entry(format!("{w:?}")).or_default().insert(a.name);
            }
            None => assert!(
                !a.is_outside(),
                "{}: {:?} with none of the three ways",
                a.name,
                a.risk
            ),
        }
    }
    let names = |w: Way| by_way.get(&format!("{w:?}")).cloned().unwrap_or_default();
    let with_final = |list: &[&'static str], w: Way| -> BTreeSet<&str> {
        let last = FINAL_KEYS
            .iter()
            .filter(|(_, fw)| *fw == w)
            .map(|(n, _)| *n);
        list.iter().copied().chain(last).collect()
    };
    assert_eq!(
        names(Way::ShiftConfirm),
        with_final(&SHIFT_CONFIRM, Way::ShiftConfirm),
        "the first way of §10"
    );
    assert_eq!(
        names(Way::Field),
        with_final(&FIELD_OR_DIALOG, Way::Field),
        "the second way of §10"
    );
    // `send_now` is `Enter` in the cancel window (§11, task 15.3): the same answer path.
    assert_eq!(
        names(Way::AnswerPath),
        BTreeSet::from(["answer_enter", "send_now"])
    );
    assert_eq!(
        names(Way::ShellChord),
        BTreeSet::from(["shell_new", "shell_close"])
    );

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (scope, b) in keys::all_bindings() {
        let Some(a) = b.action else { continue };
        let Some(way) = a.way else { continue };
        seen.insert(a.name);
        let c = &b.chord;
        let at = format!("{}: {} is {}", scope.name(), text(c), a.name);
        match way {
            // The final key: `Ctrl+Enter`, or for a terminal without the kitty protocol
            // (E4) `Ctrl+J` in a confirm and `Alt+Enter` in a field whose content leaves
            // Neil, and nothing else.
            _ if finals.contains(a.name) => {
                assert!(final_chords.contains(c), "{at}");
                if a.name == "confirm_accept" {
                    assert!(*c != k("alt+enter"), "{at}");
                } else {
                    assert!(*c != k("ctrl+j"), "{at}");
                }
                let home = match a.name {
                    "confirm_accept" => scope.is_confirm(),
                    _ => scope.is_outside_effect_field(),
                };
                assert!(home, "{at}");
            }
            // A `Shift` key (`Ctrl+Shift+A` for approve all, and its legacy twin
            // `Alt+Shift+A` (E4), in the PR lens only): never a key without `Shift`, never
            // `Alt` but that twin, never `Enter`. It opens the confirm; it is bound where an
            // object or a row has the keyboard, in no field, no layer and not in a terminal.
            Way::ShiftConfirm => {
                assert!(c.shift && !c.meta && !(c.ctrl && c.alt), "{at}");
                assert!(c.key.chars().all(|ch| ch.is_ascii_alphabetic()), "{at}");
                assert_eq!(c.ctrl || c.alt, a.name == "approve_all", "{at}");
                assert!(scope.is_object(), "{at}");
            }
            // The key that opens the field or the dialog. It sends nothing: a text key of
            // the object, or `Ctrl+N`. Never `Enter`, never `Ctrl+Enter`; inside a field
            // only the chord that works in every field (`Ctrl+N`, E4).
            Way::Field => {
                assert!(c.key != "enter", "{at}");
                let opener = match a.name {
                    "new_session" => *c == k("ctrl+n"),
                    _ => keys::is_text_key(c) && scope.is_object(),
                };
                assert!(opener, "{at}");
            }
            // The answer path: plain `Enter` on a hosted ask on the stage (a visit is a
            // stage pane), gated by T3.
            // `send_now` is `Enter` again while the cancel window holds that answer (§11):
            // T3 gated the first `Enter`.
            Way::AnswerPath if a.name == "send_now" => {
                assert_eq!(*c, k("enter"), "{at}");
                assert_eq!(scope.object_kind(), Some(ObjectKind::HostedSending), "{at}");
            }
            Way::AnswerPath => {
                assert_eq!(*c, k("enter"), "{at}");
                assert!(a.first_key, "{at}: not gated by T3");
                assert!(
                    matches!(
                        scope.object_kind(),
                        Some(ObjectKind::HostedAskYesNo | ObjectKind::HostedAskNumbered)
                    ),
                    "{at}"
                );
            }
            // `Alt+T`, `Alt+X`: by chord only, on a hosted object only. No text key
            // reaches them, in terminal focus the keys are the PTY's (§12.2), and a
            // watched session has neither.
            Way::ShellChord => {
                let want = if a.name == "shell_new" {
                    "alt+t"
                } else {
                    "alt+x"
                };
                assert_eq!(*c, k(want), "{at}");
                assert!(!keys::is_text_key(c), "{at}");
                assert!(scope.object_kind().is_some_and(hosted_kind), "{at}");
            }
        }
    }
    // Every act with a way has a chord, but the three dialogs that are found by name in
    // the menu (§9.6): there the find field's `Enter` only opens the dialog.
    let by_name: BTreeSet<&str> = keys::BY_NAME
        .iter()
        .filter(|a| a.way.is_some())
        .map(|a| a.name)
        .collect();
    // Enterprise track C: `teleport` and `from_pr` are found by name too; there the
    // menu opens their confirm and nothing more (I7).
    assert_eq!(
        by_name,
        BTreeSet::from([
            "resume_session",
            "run_workflow",
            "edit_config",
            "teleport",
            "from_pr",
            // B53: the anu composer is a dialog found by name.
            "anu_post"
        ])
    );
    for a in keys::actions().into_iter().filter(|a| a.way.is_some()) {
        assert!(
            seen.contains(a.name) != by_name.contains(a.name),
            "{}: bound {} and by name {}",
            a.name,
            seen.contains(a.name),
            by_name.contains(a.name)
        );
    }

    // No text key and no plain `Enter` is the last key of an act, but `Enter` on the
    // answer path. A text key with an outside-effect tag only opens: a letter opens a
    // field (the second way), a capital letter opens a confirm (the first).
    for (scope, b) in keys::all_bindings() {
        let Some(a) = b.action.filter(|a| a.is_outside()) else {
            continue;
        };
        let c = &b.chord;
        let opens = match a.way {
            Some(Way::AnswerPath) => *c == k("enter"),
            Some(Way::Field) => keys::is_text_key(c) && !c.shift,
            Some(Way::ShiftConfirm) => keys::is_text_key(c) && c.shift,
            _ => false,
        };
        if keys::is_text_key(c) || *c == k("enter") {
            assert!(opens, "{}: {} is {}", scope.name(), text(c), a.name);
        }
    }

    // `Alt+X` (§10 "Shell tabs"): a destroy, on every hosted object and in its visit, with
    // `Alt+T` beside it; in no lens, no layer, no field, not in a locked pane and not in
    // terminal focus. `Alt+C` closes the pane, not the process: no way, no destroy.
    let alt_x = k("alt+x");
    for scope in Scope::all() {
        let got = scope.resolve(&alt_x).map(|a| a.name);
        let want = scope
            .object_kind()
            .is_some_and(hosted_kind)
            .then_some("shell_close");
        assert_eq!(got, want, "{}: Alt+X", scope.name());
        let alt_t = scope.resolve(&k("alt+t")).map(|a| a.name);
        assert_eq!(alt_t, want.map(|_| "shell_new"), "{}: Alt+T", scope.name());
    }
    let close = keys::action("shell_close").unwrap();
    assert_eq!(
        (close.risk, close.way),
        (Risk::Destroy, Some(Way::ShellChord))
    );
    let pane = Scope::Normal.resolve(&k("alt+c")).unwrap();
    assert_eq!(
        (pane.name, pane.risk, pane.way),
        ("close_pane", Risk::Harmless, None)
    );
}

/// Registry test 4, second half: every confirm scope binds exactly `Ctrl+Enter` and, for a
/// terminal without the kitty protocol (TUI plan E4), `Ctrl+J`, both to the accept, and
/// treats every other key as cancel-and-consume (T2). Over every table of the scope, not
/// only the winning one: no chord of §12.1 is under it (no `Esc` back, no `Ctrl+Z`, no
/// lens chord), so nothing but the two accept chords acts while it is open.
#[test]
fn confirm_scope_binds_exactly_ctrl_enter() {
    let accept = [k("ctrl+j"), k("ctrl+enter")];
    let confirms: Vec<Scope> = (Scope::all().into_iter())
        .filter(|s| s.is_confirm())
        .collect();
    assert!(!confirms.is_empty());
    for scope in &confirms {
        let all: Vec<Binding> = scope.layers().into_iter().flatten().collect();
        assert_eq!(all.len(), 2, "{}: {all:?}", scope.name());
        assert_eq!(scope.bindings().len(), 2, "{}", scope.name());
        let got: Vec<KeyChord> = scope.bindings().iter().map(|b| b.chord.clone()).collect();
        assert_eq!(got, accept, "{}", scope.name());
        for b in scope.bindings() {
            let a = b.action.expect("the chord accepts");
            assert_eq!(a.name, "confirm_accept", "{}", scope.name());
            assert!(a.is_outside() && !a.repeats() && !a.first_key, "{}", a.name);
        }
        assert_eq!(
            scope.stray(),
            keys::Stray::CloseAndConsume,
            "{}",
            scope.name()
        );
        // Every other chord any scope knows, and the keys a person answers with: not
        // reserved here, so the stray rule takes them.
        let others = (keys::all_bindings().map(|(_, b)| b.chord.clone()))
            .chain(["enter", "y", "n", "1", "esc", "space", "shift+enter"].map(k));
        for c in others.filter(|c| !accept.contains(c)) {
            assert!(
                !scope.reserves(&c),
                "{}: {} is bound",
                scope.name(),
                text(&c)
            );
        }
    }
    // The accept has no other chord and no other scope, and no other scope closes on a
    // stray key.
    for (scope, b) in keys::all_bindings() {
        if name(b.action) == "confirm_accept" {
            assert!(scope.is_confirm(), "{}", scope.name());
        }
    }
    for scope in Scope::all() {
        assert_eq!(
            scope.stray() == keys::Stray::CloseAndConsume,
            scope.is_confirm(),
            "{}",
            scope.name()
        );
    }
}

// --- registry test 6 ---

#[test]
fn no_outside_effect_field_binds_plain_enter() {
    let enter = k("enter");
    let mut outside_fields = 0;
    for scope in Scope::all().into_iter().filter(|s| s.is_field()) {
        let bound = scope.resolve(&enter);
        if scope.is_outside_effect_field() {
            outside_fields += 1;
            assert!(
                !bound.is_some_and(StageAction::is_outside),
                "{}: Enter is {}",
                scope.name(),
                name(bound)
            );
            // Enter is a new line, and the send is Ctrl+Enter.
            assert_eq!(name(bound), "field_newline", "{}", scope.name());
            let send = scope.resolve(&k("ctrl+enter"));
            assert!(
                send.is_some_and(|a| a.is_outside()),
                "{}: Ctrl+Enter is {}",
                scope.name(),
                name(send)
            );
        }
        // No field at all has an outside effect on plain Enter.
        assert!(
            !bound.is_some_and(StageAction::is_outside),
            "{}: Enter is {}",
            scope.name(),
            name(bound)
        );
    }
    assert!(outside_fields >= 1);
    // An outside-effect act in a field sits on a Ctrl or Alt chord, never on a plain key.
    for (scope, b) in keys::all_bindings().filter(|(s, _)| s.is_field()) {
        if b.action.is_some_and(StageAction::is_outside) {
            assert!(
                b.chord.ctrl || b.chord.alt,
                "{}: {} sends",
                scope.name(),
                text(&b.chord)
            );
        }
    }
}

// --- registry test 7 ---

#[test]
fn terminal_scope_reserves_exactly_eight_chords() {
    // The eight chords of §12.2 (F1 opens the quick sheet from anywhere) and, for a
    // terminal without the kitty protocol (TUI plan E4), `F10` for the menu and the
    // `Alt+Shift` twins of `Ctrl+Shift+T` `L` `N` `C` `V`. Zoom is the terminal's (E4).
    let eight = [
        "f1",
        "ctrl+shift+t",
        "ctrl+shift+space",
        "ctrl+shift+l",
        "ctrl+shift+n",
        "ctrl+shift+c",
        "ctrl+shift+v",
        "ctrl+enter",
    ];
    let legacy = [
        "f10",
        "alt+shift+t",
        "alt+shift+l",
        "alt+shift+n",
        "alt+shift+c",
        "alt+shift+v",
    ];
    let want: BTreeSet<String> = eight.iter().chain(&legacy).map(|s| s.to_string()).collect();
    let got: BTreeSet<String> = Scope::Terminal
        .bindings()
        .iter()
        .map(|b| text(&b.chord))
        .collect();
    assert_eq!(got, want, "terminal scope chords");
    assert_eq!(Scope::Terminal.bindings().len(), 14);
    // Each legacy chord does what its kitty twin does.
    for (l, twin) in legacy.iter().zip([
        "ctrl+shift+space",
        "ctrl+shift+t",
        "ctrl+shift+l",
        "ctrl+shift+n",
        "ctrl+shift+c",
        "ctrl+shift+v",
    ]) {
        assert_eq!(
            name(Scope::Terminal.resolve(&k(l))),
            name(Scope::Terminal.resolve(&k(twin))),
            "{l}"
        );
    }
    for z in ["ctrl+=", "ctrl+-", "ctrl+0"] {
        assert!(
            !Scope::Terminal.reserves(&k(z)),
            "{z}: zoom is the terminal's"
        );
    }
    // Ctrl+Enter is reserved and held back.
    let b: &Binding = Scope::Terminal.binding(&k("ctrl+enter")).unwrap();
    assert!(b.action.is_none());
    assert!(Scope::Terminal.reserves(&k("ctrl+enter")));
    assert!(Scope::Terminal.resolve(&k("ctrl+enter")).is_none());
    // The others do something.
    for c in want.iter().filter(|c| *c != "ctrl+enter") {
        assert!(
            Scope::Terminal.resolve(&k(c)).is_some(),
            "{c} has no action"
        );
    }
    // Ctrl+Enter has an action elsewhere only in a confirm or a reply field.
    for scope in Scope::all() {
        let bound = scope.resolve(&k("ctrl+enter")).is_some();
        let allowed = scope.is_confirm() || scope.is_outside_effect_field();
        if bound {
            assert!(
                allowed || !scope.reserves(&k("ctrl+enter")) || scope.is_field(),
                "{}",
                scope.name()
            );
        }
        if !allowed && scope.reserves(&k("ctrl+enter")) {
            assert!(
                scope.resolve(&k("ctrl+enter")).is_none() || scope.is_field(),
                "{}: Ctrl+Enter acts outside a confirm and a reply field",
                scope.name()
            );
        }
    }
    // Nothing else is Neil's in a terminal: plain keys and other chords go to the PTY.
    for c in [
        "ctrl+k",
        "ctrl+n",
        "ctrl+t",
        "ctrl+p",
        "1",
        "alt+,",
        "alt+shift+p",
        "alt+g",
        "alt+enter",
        "esc",
        "ctrl+z",
        "y",
    ] {
        assert!(!Scope::Terminal.reserves(&k(c)), "{c} reserved in terminal");
    }
}

/// §12.2 with §13 (K2, K3, K6): `Ctrl+Shift+L` and `Ctrl+Shift+N` are read as the same
/// chord on every platform, whatever the layout types on the key (upper case with
/// `Shift`, lower case with Caps Lock, a letter that is not ASCII), and the terminal scope
/// resolves it to look and not now. Without `Shift` the key is the terminal's (`Ctrl+L`,
/// `Ctrl+N`); with `Alt` too it is no chord of Neil's.
#[test]
fn terminal_look_and_not_now_are_read_on_every_platform() {
    let held = |ctrl, shift, alt| KeyMods {
        ctrl,
        shift,
        alt,
        ..KeyMods::default()
    };
    let rows = [
        ("KeyL", ["L", "l", "Д"], "ctrl+shift+l", "look"),
        ("KeyN", ["N", "n", "Т"], "ctrl+shift+n", "not_now"),
    ];
    for p in PLATFORMS {
        for (phys, typed, want, action) in rows {
            for t in typed {
                let ev =
                    |m| chord_from_event(LogicalKey::Character(t), phys, m, p, &Scope::Terminal);
                let what = format!("{p:?} {t} on {phys}");
                let ChordOutcome::Chord(c) = ev(held(true, true, false)) else {
                    panic!("{what}: Ctrl+Shift is no chord in terminal focus");
                };
                assert_eq!(c, k(want), "{what}");
                assert_eq!(name(Scope::Terminal.resolve(&c)), action, "{what}");
                // A missed Shift: the terminal's key.
                let ChordOutcome::Chord(c) = ev(held(true, false, false)) else {
                    panic!("{what}: Ctrl is no chord in terminal focus");
                };
                assert!(!c.shift && !Scope::Terminal.reserves(&c), "{what}: {c:?}");
                // No modifier: text for the terminal.
                assert!(
                    matches!(ev(held(false, false, false)), ChordOutcome::Text(_)),
                    "{what}"
                );
                // Ctrl+Alt is never a chord (registry test 10).
                assert_eq!(ev(held(true, true, true)), ChordOutcome::Nothing, "{what}");
            }
        }
    }
    // macOS: `Cmd+Shift+L` and `Cmd+Shift+N` are not aliases (only `Cmd+C`, `Cmd+V` and
    // `Cmd+Enter` are, §12.2).
    let cmd = KeyMods {
        meta: true,
        shift: true,
        ..KeyMods::default()
    };
    for (key, phys) in [("L", "KeyL"), ("N", "KeyN")] {
        let o = chord_from_event(
            LogicalKey::Character(key),
            phys,
            cmd,
            Platform::MacOs,
            &Scope::Terminal,
        );
        assert_eq!(o, ChordOutcome::Nothing, "Cmd+Shift+{key}");
    }
    // The action of each of the six chords that act, by name.
    for (c, action) in [
        ("ctrl+shift+t", "leave_terminal"),
        ("ctrl+shift+space", "menu"),
        ("ctrl+shift+l", "look"),
        ("ctrl+shift+n", "not_now"),
        ("ctrl+shift+c", "copy"),
        ("ctrl+shift+v", "paste"),
    ] {
        assert_eq!(name(Scope::Terminal.resolve(&k(c))), action, "{c}");
    }
}

#[test]
fn terminal_scope_on_macos_reads_cmd_c_v_enter() {
    let cmd = KeyMods {
        meta: true,
        ..KeyMods::default()
    };
    let ev = |key: &'static str, phys: &str, m: KeyMods| {
        chord_from_event(
            if key == "Enter" {
                LogicalKey::Named("Enter")
            } else {
                LogicalKey::Character(key)
            },
            phys,
            m,
            Platform::MacOs,
            &Scope::Terminal,
        )
    };
    for (key, phys, want) in [
        ("c", "KeyC", "ctrl+shift+c"),
        ("v", "KeyV", "ctrl+shift+v"),
        ("Enter", "Enter", "ctrl+enter"),
    ] {
        let ChordOutcome::Chord(c) = ev(key, phys, cmd) else {
            panic!("Cmd+{key} is not a chord in terminal focus");
        };
        assert_eq!(c, k(want));
        assert!(Scope::Terminal.reserves(&c), "{want}");
    }
    assert!(Scope::Terminal.resolve(&k("ctrl+shift+c")).is_some());
    assert!(Scope::Terminal.resolve(&k("ctrl+enter")).is_none());
    // The rest of Cmd is the system's or the PTY's, never a Neil chord.
    for (key, phys) in [("k", "KeyK"), ("t", "KeyT"), ("p", "KeyP"), ("z", "KeyZ")] {
        assert_eq!(ev(key, phys, cmd), ChordOutcome::Nothing, "Cmd+{key}");
    }
    // Off macOS the same keys are Super chords the scope does not bind.
    for p in [Platform::Linux, Platform::Windows] {
        let o = chord_from_event(LogicalKey::Character("c"), "KeyC", cmd, p, &Scope::Terminal);
        if let ChordOutcome::Chord(c) = o {
            assert!(!Scope::Terminal.reserves(&c), "{p:?} Super+C");
        }
    }
}

// --- registry test 10 ---

#[test]
fn no_chord_uses_ctrl_alt() {
    let mut n = 0;
    for (scope, b) in keys::all_bindings() {
        n += 1;
        assert!(
            !(b.chord.ctrl && b.chord.alt),
            "{}: {}",
            scope.name(),
            text(&b.chord)
        );
    }
    assert!(n > 200);
    for c in KeyClass::ALL.iter().filter_map(|c| c.members()).flatten() {
        assert!(!(c.ctrl && c.alt), "class member {}", text(&c));
    }
    // And the event side: Ctrl+Alt (not AltGr) is never a chord, on any platform and in
    // every kind of focus.
    for p in PLATFORMS {
        for scope in [
            Scope::Normal,
            Scope::FindField,
            Scope::Field(keys::FieldKind::Note),
            Scope::Terminal,
        ] {
            for (key, phys) in [("g", "KeyG"), ("t", "KeyT"), ("l", "KeyL"), ("1", "Digit1")] {
                let o = chord_from_event(
                    LogicalKey::Character(key),
                    phys,
                    mods(true, true),
                    p,
                    &scope,
                );
                assert!(
                    !matches!(&o, ChordOutcome::Chord(c) if c.ctrl && c.alt),
                    "{p:?} {} ctrl+alt+{key}: {o:?}",
                    scope.name()
                );
            }
        }
    }
}

#[test]
fn alt_chords_use_stable_letters() {
    // K8: B C D F G H J K L O P R S T V X.
    let mut set: Vec<char> = ALT_LETTERS.chars().collect();
    set.sort_unstable();
    assert_eq!(
        set.iter().collect::<String>(),
        "bcdfghjklOprstvx".to_lowercase()
    );
    assert_eq!(set.len(), 16);
    let mut alt_chords = 0;
    for (scope, b) in keys::all_bindings().filter(|(_, b)| b.chord.alt) {
        let key = b.chord.key.as_str();
        // E4: the `Alt+Shift` twins of the `Ctrl+Shift` chords, for a terminal without the
        // kitty protocol: a letter, class `AltShift` and nothing else. A letter outside the
        // set is a chord only where the scope binds it (K8).
        if b.chord.shift {
            assert!(
                key.len() == 1 && key.starts_with(|k: char| k.is_ascii_lowercase()),
                "{}: {}",
                scope.name(),
                text(&b.chord)
            );
            assert_eq!(keys::key_class(&b.chord), Some(KeyClass::AltShift));
            continue;
        }
        alt_chords += 1;
        // `Alt+,`: the settings without the kitty protocol (E4), a sign, not a letter.
        let ok = key == "enter"
            || key == ","
            || (key.len() == 1 && ALT_LETTERS.contains(key))
            || (key.len() == 1 && "12345".contains(key));
        assert!(ok, "{}: {}", scope.name(), text(&b.chord));
        // A letter on Alt is a class `Alt` chord and nothing else.
        assert_eq!(keys::key_class(&b.chord), Some(KeyClass::Alt));
    }
    assert!(alt_chords > 20);
    // Every Alt chord of §12 that is a letter is in the set.
    for c in KeyClass::Alt.members().unwrap() {
        let key = c.key.as_str();
        assert!(
            key == "enter" || key == "," || "12345".contains(key) || ALT_LETTERS.contains(key),
            "{}",
            text(&c)
        );
    }
}

#[test]
fn digit_chords_match_the_physical_key() {
    // AZERTY: the digit row types symbols; the chord is read from the physical key.
    let azerty = [
        ("&", "Digit1", "1"),
        ("\u{e9}", "Digit2", "2"),
        ("\"", "Digit3", "3"),
        ("'", "Digit4", "4"),
        ("(", "Digit5", "5"),
    ];
    let mut digit_bindings = 0;
    for (scope, b) in keys::all_bindings().filter(|(_, b)| keys::is_physical_digit_chord(&b.chord))
    {
        digit_bindings += 1;
        // The table never binds a digit chord with Shift (a different physical symbol).
        assert!(!b.chord.shift, "{}: {}", scope.name(), text(&b.chord));
        for p in PLATFORMS {
            let (logical, phys) = if b.chord.alt {
                let (l, ph, _) = azerty.iter().find(|a| a.2 == b.chord.key).unwrap();
                (*l, *ph)
            } else {
                ("\u{e0}", "Digit0")
            };
            let m = if b.chord.alt {
                mods(false, true)
            } else {
                mods(true, false)
            };
            let o = chord_from_event(LogicalKey::Character(logical), phys, m, p, &scope);
            assert_eq!(
                o,
                ChordOutcome::Chord(b.chord.clone()),
                "{p:?} {} {}",
                scope.name(),
                text(&b.chord)
            );
        }
    }
    assert!(
        digit_bindings >= 6,
        "digit chords in the table: {digit_bindings}"
    );
    // Every digit with Alt or Ctrl in the table is one of the physical-key chords.
    for (scope, b) in keys::all_bindings() {
        let digit = b.chord.key.len() == 1 && b.chord.key.chars().all(|c| c.is_ascii_digit());
        if digit && (b.chord.alt || b.chord.ctrl) {
            assert!(
                keys::is_physical_digit_chord(&b.chord),
                "{}: {}",
                scope.name(),
                text(&b.chord)
            );
        }
    }
    // Option+1 on a US Mac types `¡`, which is not ASCII: the physical key decides.
    let o = chord_from_event(
        LogicalKey::Character("\u{a1}"),
        "Digit1",
        mods(false, true),
        Platform::MacOs,
        &Scope::Object(ObjectKind::HostedSession),
    );
    assert_eq!(o, ChordOutcome::Chord(k("alt+1")));
}

// --- registry tests 11, 12 ---

#[test]
fn no_text_key_gives_terminal_focus() {
    let mut focus_chords = 0;
    for (scope, b) in keys::all_bindings() {
        let Some(a) = b.action else { continue };
        if a.terminal_focus {
            focus_chords += 1;
            assert!(
                !keys::is_text_key(&b.chord),
                "{}: text key {} is {} (terminal focus)",
                scope.name(),
                text(&b.chord),
                a.name
            );
        }
    }
    assert!(focus_chords >= 1, "no chord gives terminal focus");
    // Also by name, for an action no chord reaches.
    for a in keys::actions().into_iter().filter(|a| a.terminal_focus) {
        assert!(
            keys::all_bindings().any(|(_, b)| b.action.is_some_and(|x| x.name == a.name)),
            "{} gives terminal focus and has no chord",
            a.name
        );
    }
}

#[test]
fn no_housekeeping_action_on_a_text_key() {
    let housekeeping: BTreeSet<&str> = keys::actions()
        .into_iter()
        .filter(|a| a.housekeeping)
        .map(|a| a.name)
        .collect();
    assert_eq!(housekeeping, BTreeSet::from(["mute", "pin", "snooze"]));
    let mut bound = 0;
    for (scope, b) in keys::all_bindings() {
        let Some(a) = b.action else { continue };
        if a.housekeeping {
            bound += 1;
            assert!(
                !keys::is_text_key(&b.chord),
                "{}: {} on text key {}",
                scope.name(),
                a.name,
                text(&b.chord)
            );
        }
    }
    assert!(bound >= 3);
}

// --- registry test 13 ---

#[test]
fn alt_chords_live_in_the_find_field_only() {
    let alt_members: Vec<KeyChord> = KeyClass::Alt.members().unwrap();
    // In the find field: the chords marked † of §12.1 and §12.5 resolve.
    for c in ["g", "s", "r", "o", "f", "l", "d", "v", "c", "b", "enter"] {
        let chord = k(&format!("alt+{c}"));
        assert!(
            Scope::FindField.resolve(&chord).is_some(),
            "find field: alt+{c} has no action"
        );
    }
    assert!(Scope::FindField.bindings().iter().any(|b| b.chord.alt));
    // In no other field scope, but `Alt+Enter`, the send of the reply field (TUI plan E4:
    // the send key of a terminal without the kitty protocol; K5 reads it on Windows and
    // Linux).
    let send = (Scope::Field(keys::FieldKind::Reply), k("alt+enter"));
    assert_eq!(send.0.resolve(&send.1).map(|a| a.name), Some("field_send"));
    let mut fields = 0;
    for scope in Scope::all().into_iter().filter(|s| s.is_field()) {
        if scope == Scope::FindField {
            continue;
        }
        fields += 1;
        for b in scope.bindings() {
            if (scope, &b.chord) == (send.0, &send.1) {
                continue;
            }
            assert!(!b.chord.alt, "{}: {}", scope.name(), text(&b.chord));
        }
        for c in alt_members
            .iter()
            .filter(|c| (scope, *c) != (send.0, &send.1))
        {
            assert!(
                scope.resolve(c).is_none(),
                "{}: {} resolves",
                scope.name(),
                text(c)
            );
        }
    }
    assert!(fields >= 3);
    // The event side (K5): the chord is built before the field sees the key.
    let l = |scope: Scope, p: Platform, logical: &'static str| {
        chord_from_event(
            LogicalKey::Character(logical),
            "KeyL",
            mods(false, true),
            p,
            &scope,
        )
    };
    for scope in Scope::all()
        .into_iter()
        .filter(|s| s.is_field() && *s != Scope::FindField)
    {
        for p in [Platform::Linux, Platform::Windows] {
            assert_eq!(
                l(scope, p, "l"),
                ChordOutcome::Nothing,
                "{p:?} {}",
                scope.name()
            );
        }
        // Option types its character on a Mac.
        assert!(
            matches!(l(scope, Platform::MacOs, "\u{ac}"), ChordOutcome::Text(_)),
            "macOS {}",
            scope.name()
        );
        // Alt+Enter is not a chord in a text field on macOS (Option+Return); on Windows
        // and Linux it is, the send key of a terminal without the kitty protocol (K5, E4).
        for p in PLATFORMS {
            let o = chord_from_event(
                LogicalKey::Named("Enter"),
                "Enter",
                mods(false, true),
                p,
                &scope,
            );
            assert_eq!(
                matches!(o, ChordOutcome::Chord(_)),
                p != Platform::MacOs,
                "{p:?} {} alt+enter: {o:?}",
                scope.name()
            );
        }
    }
    for p in PLATFORMS {
        let logical = if p == Platform::MacOs { "\u{ac}" } else { "l" };
        assert_eq!(
            l(Scope::FindField, p, logical),
            ChordOutcome::Chord(k("alt+l")),
            "{p:?} find field"
        );
        assert_eq!(
            l(Scope::Menu, p, logical),
            ChordOutcome::Chord(k("alt+l")),
            "{p:?} menu"
        );
    }
}

// --- registry test 15 ---

#[test]
fn only_movement_editing_and_zoom_repeat() {
    let mut repeating = 0;
    for a in keys::actions() {
        match a.repeat {
            Some(Repeat::Movement) => {
                repeating += 1;
                assert!(
                    matches!(a.verb, Verb::Move | Verb::Next | Verb::Page),
                    "{}: {:?} repeats as movement",
                    a.name,
                    a.verb
                );
            }
            Some(Repeat::Editing) => {
                repeating += 1;
                assert_eq!(a.verb, Verb::Edit, "{}", a.name);
            }
            Some(Repeat::Zoom) => {
                repeating += 1;
                assert_eq!(a.verb, Verb::Zoom, "{}", a.name);
            }
            None => {}
        }
        if a.repeats() {
            assert_eq!(
                a.risk,
                Risk::Harmless,
                "{} repeats and is not harmless",
                a.name
            );
            assert!(
                !a.housekeeping && !a.first_key && !a.terminal_focus,
                "{}",
                a.name
            );
            assert!(a.way.is_none(), "{}", a.name);
        }
        // Every zoom action repeats (a held `Ctrl+=` zooms on).
        if a.verb == Verb::Zoom {
            assert_eq!(a.repeat, Some(Repeat::Zoom), "{}", a.name);
        }
    }
    assert!(repeating >= 6);
    // F5: a held `y`, `Enter` or `Shift+Down` is one act, on every object and lens.
    let held = ["y", "n", "enter", "shift+down", "shift+up", "shift+right"];
    let mut seen = 0;
    for scope in Scope::all().into_iter().filter(|s| !s.is_field()) {
        for c in held {
            if let Some(a) = scope.resolve(&k(c)) {
                seen += 1;
                let movement = a.repeat == Some(Repeat::Movement);
                // `Enter` moves nothing; in the `.` list and the menu it is accept.
                assert!(
                    !movement || c == "enter" && a.verb == Verb::Next,
                    "{}: {c}",
                    scope.name()
                );
                assert!(
                    !a.repeats(),
                    "{}: {c} is {} and repeats",
                    scope.name(),
                    a.name
                );
            }
        }
    }
    assert!(seen > 20);
    // The send and the confirm never repeat, in any scope.
    for (scope, b) in keys::all_bindings() {
        if let Some(a) = b.action
            && (a.is_outside() || a.name == "confirm_accept")
        {
            assert!(!a.repeats(), "{}: {}", scope.name(), a.name);
        }
    }
}

// --- I5, registry test 5 ---

/// `Enter` on the stage (an object on the stage or in a visit) is bound only to
/// `answer_enter` (a hosted ask), `send_now` (the same ask inside the cancel window, §11:
/// the selection that was drawn leaves now) and `away_open` (the away card), never two in
/// one scope, and all are gated by T3. No other chord reaches the two, and no other stage scope gives
/// plain `Enter` an action: with no object and in a locked pane it does nothing.
#[test]
fn enter_on_the_stage_is_answer_enter_or_away_open() {
    let enter = k("enter");
    let mut seen = BTreeSet::new();
    for scope in Scope::all() {
        let Some(kind) = scope.object_kind() else {
            continue;
        };
        // Over every table of the scope, not only the winning one: one action at most.
        let bound: BTreeSet<&str> = (scope.layers().iter().flatten())
            .filter(|b| b.chord == enter)
            .map(|b| name(b.action))
            .collect();
        assert!(bound.len() <= 1, "{}: Enter is {bound:?}", scope.name());
        let want = match kind {
            ObjectKind::HostedAskYesNo | ObjectKind::HostedAskNumbered => Some("answer_enter"),
            ObjectKind::HostedSending => Some("send_now"),
            ObjectKind::WatchedAsk => Some("away_open"),
            _ => None,
        };
        let got = scope.resolve(&enter);
        assert_eq!(got.map(|a| a.name), want, "{}", scope.name());
        if let Some(a) = got {
            assert!(a.first_key, "{}: {} is not T3-gated", scope.name(), a.name);
            seen.insert(a.name);
        }
    }
    assert_eq!(
        seen,
        BTreeSet::from(["answer_enter", "away_open", "send_now"])
    );
    for scope in [Scope::Normal, Scope::Locked] {
        assert!(scope.resolve(&enter).is_none(), "{}", scope.name());
    }
    // The two actions have no other key and no other scope.
    for (scope, b) in keys::all_bindings() {
        if b.action.is_some_and(|a| seen.contains(a.name)) {
            assert_eq!(b.chord, enter, "{}: {}", scope.name(), text(&b.chord));
            assert!(scope.object_kind().is_some(), "{}", scope.name());
        }
    }
    // Only the sends have an outside effect (§14.2 a): they are the answer path of §10.
    for send in ["answer_enter", "send_now"] {
        let send = keys::action(send).unwrap();
        assert!(send.is_outside() && send.way == Some(keys::Way::AnswerPath));
    }
    // Inside the cancel window no answer key is bound (T3), and `Esc` only cancels.
    for scope in Scope::all() {
        if scope.object_kind() != Some(ObjectKind::HostedSending) {
            continue;
        }
        for c in ["y", "n", "1", "2", "3", "4", "5", "6", "7", "8", "9"] {
            assert!(scope.resolve(&k(c)).is_none(), "{}: {c}", scope.name());
        }
        let esc = scope.resolve(&k("esc")).expect("Esc");
        assert!(!esc.is_outside(), "{}: Esc is {}", scope.name(), esc.name);
    }
    assert!(!keys::action("away_open").unwrap().is_outside());
    // The keys that draw the selection are first keys too, and send nothing.
    let select = keys::action("answer_select").unwrap();
    assert!(select.first_key && !select.is_outside());
}

// --- registry test 8 (I19) ---

/// No action whose `needs` is `stream` or `send` is offered for an object with
/// `stream: none`: a watched object on the stage or in a visit binds none, and a lens,
/// whose keys are the same for every row, offers none for a watched row
/// (`lens::offered`, the test the reducer makes). Nothing gives such an object the
/// keyboard of a terminal either.
#[test]
fn no_stream_or_send_action_for_an_object_with_stream_none() {
    use neil_ui::stage::{lens, reach};
    let watched = reach::Reach {
        stream: reach::Stream::None,
        answer: reach::Answer::Away,
        attach: reach::Attach::Off,
    };
    assert!(watched.watched() && reach::Reach::HOSTED.hosted());
    let needs = |a: &StageAction| a.needs.stream || a.needs.send || a.terminal_focus;
    let mut faults = vec![];
    let mut kinds = 0;
    for kind in ObjectKind::ALL.into_iter().filter(|k| k.is_watched()) {
        kinds += 1;
        for scope in [Scope::Object(kind), Scope::Visit(kind)] {
            // A visit comes from the terminal of another session: its `Esc` goes back
            // there, which is no key of the watched object.
            let back = |a: &StageAction| matches!(scope, Scope::Visit(_)) && a.name == "visit_back";
            for b in scope.bindings() {
                if let Some(a) = b.action.filter(|a| needs(a) && !back(a)) {
                    faults.push(format!(
                        "{}: {} is {}",
                        scope.name(),
                        text(&b.chord),
                        a.name
                    ));
                }
            }
        }
    }
    assert_eq!(kinds, 3, "watched ask, watched session, watched failed");
    let mut gated = BTreeSet::new();
    for scope in Scope::all().into_iter().filter(|s| s.is_lens()) {
        for b in scope.bindings() {
            let Some(a) = b.action else { continue };
            assert!(lens::offered(a, reach::Reach::HOSTED), "{}", a.name);
            if lens::offered(a, watched) == needs(a) {
                faults.push(format!(
                    "{}: {} ({}) offered for a watched row: {}",
                    scope.name(),
                    text(&b.chord),
                    a.name,
                    !needs(a)
                ));
            }
            if needs(a) {
                gated.insert(a.name);
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    // Not vacuous: a lens has the terminal view and "go type in it" for a hosted row.
    assert!(
        gated.contains("terminal_view") && gated.contains("go_type"),
        "{gated:?}"
    );
}

// --- registry test 14 ---

/// In a lens scope with marks `Shift+Down` and `Shift+Up` resolve to the actions of
/// `Shift+J` and `Shift+K`; `Shift+Right` resolves to nothing and is not reserved. With no
/// marks the three are the queue order of the row (§12.4).
#[test]
fn marks_turn_shift_arrows_into_extend() {
    let lenses: Vec<Scope> = Scope::all().into_iter().filter(|s| s.is_lens()).collect();
    assert_eq!(lenses.len(), 2 * keys::LensKind::ALL.len());
    for scope in lenses {
        let Scope::Lens { marks, .. } = scope else {
            unreachable!()
        };
        let what = scope.name();
        let (down, up) = (scope.resolve(&k("shift+j")), scope.resolve(&k("shift+k")));
        assert_eq!(name(down), "extend_down", "{what}");
        assert_eq!(name(up), "extend_up", "{what}");
        let arrows = ["shift+down", "shift+up", "shift+right"].map(|c| scope.resolve(&k(c)));
        if marks {
            assert_eq!(arrows[0], down, "{what}: Shift+Down");
            assert_eq!(arrows[1], up, "{what}: Shift+Up");
            assert_eq!(arrows[2], None, "{what}: Shift+Right");
            assert!(!scope.reserves(&k("shift+right")), "{what}: Shift+Right");
            // The marked rows have their own archive (a confirm with the list).
            assert_eq!(name(scope.resolve(&k("a"))), "archive_marked", "{what}");
        } else {
            let names = arrows.map(name);
            assert_eq!(names, ["snooze", "pin", "mute"], "{what}");
            assert!(arrows.iter().flatten().all(|a| a.housekeeping), "{what}");
        }
    }
}

// --- registry test 3, invariant I12 ---

/// A key the menu may bind without a modifier: `Esc` closes the panel, `Tab` and `F1` are
/// on the map of §9.6, and the find field has `Up`, `Down` and `Enter` (§12.5).
// `F10`: the menu in a terminal without the kitty protocol (E4), a key that types nothing.
const MENU_BARE: [&str; 4] = ["esc", "tab", "f1", "f10"];
const FIND_BARE: [&str; 7] = ["esc", "tab", "f1", "f10", "up", "down", "enter"];

fn bare(c: &KeyChord) -> bool {
    !c.ctrl && !c.alt && !c.shift && !c.meta
}

/// I12, §9.6: the menu scope binds no plain key. A plain character is text for the find
/// field, so neither scope binds a text key at all; the keys with no modifier are the few
/// of the lists above, and none of them is a letter, a digit or a sign.
#[test]
fn menu_scope_binds_no_plain_key() {
    for (scope, allowed) in [
        (Scope::Menu, &MENU_BARE[..]),
        (Scope::FindField, &FIND_BARE[..]),
    ] {
        assert!(!scope.bindings().is_empty(), "{}", scope.name());
        for b in scope.bindings() {
            let t = text(&b.chord);
            assert!(
                !keys::is_text_key(&b.chord),
                "{}: {t} is a key that types",
                scope.name()
            );
            assert!(
                !bare(&b.chord) || allowed.contains(&b.chord.key.as_str()),
                "{}: {t} is bound with no modifier",
                scope.name()
            );
        }
    }
    // The keys of the find field's own rows are those of §12.5.
    let own: BTreeSet<String> = [
        "up",
        "down",
        "enter",
        "alt+enter",
        "shift+enter",
        "ctrl+o",
        "ctrl+z",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let find_own: BTreeSet<String> = Scope::FindField
        .layers()
        .into_iter()
        .take(2)
        .flatten()
        .map(|b| text(&b.chord))
        .collect();
    assert_eq!(find_own, own);
    // The panel's own text keys stay unbound: `,` opens it and is text inside it.
    for c in [",", "/", ".", "?", "a", "y", "n", "1", "shift+p", "space"] {
        for scope in [Scope::Menu, Scope::FindField] {
            assert!(!scope.reserves(&k(c)), "{}: {c} must be text", scope.name());
        }
    }
}

/// §14.3 test 3, second half: every chord the menu lists resolves to the same action in
/// the Normal scope. The menu scope has no table of its own; the find field adds only the
/// keys of §12.5 (its own rows) and holds back `Ctrl+Z` for the field. The map of §9.6
/// (GO, PANES, NEIL) resolves the same in Normal, the menu and the find field.
#[test]
fn menu_scope_lists_only_chords_that_match_normal() {
    let own = [
        "up",
        "down",
        "enter",
        "alt+enter",
        "shift+enter",
        "ctrl+o",
        "ctrl+z",
    ];
    for scope in [Scope::Menu, Scope::FindField] {
        let mut listed = 0;
        for b in scope.bindings() {
            let t = text(&b.chord);
            if scope == Scope::FindField && own.contains(&t.as_str()) {
                continue;
            }
            listed += 1;
            assert_eq!(
                b.action.map(|a| a.name),
                Scope::Normal.resolve(&b.chord).map(|a| a.name),
                "{}: {t} is not what Normal does",
                scope.name()
            );
            assert!(
                Scope::Normal.reserves(&b.chord),
                "{}: {t} is not a chord of Normal",
                scope.name()
            );
        }
        assert!(listed >= 20, "{}: {listed}", scope.name());
    }
    let map = keys::menu_map();
    let groups: Vec<&str> = map.iter().map(|(g, _)| *g).collect();
    assert_eq!(groups, ["GO", "PANES", "NEIL"]);
    let want: [&[&str]; 3] = [
        &[
            "alt+g", "alt+s", "alt+r", "alt+o", "alt+f", "alt+l", "alt+d", "alt+,",
        ],
        &["alt+v", "alt+c", "alt+b", "tab"],
        &["ctrl+n", "ctrl+t", "alt+shift+p", "f1"],
    ];
    for ((group, rows), want) in map.iter().zip(want) {
        let got: Vec<String> = rows.iter().map(|(c, _)| text(c)).collect();
        assert_eq!(got, want, "{group}");
        for (c, a) in rows {
            // Every key on the map does the same with the panel open or closed.
            for scope in [Scope::Normal, Scope::Menu, Scope::FindField] {
                assert_eq!(
                    scope.resolve(c).map(|x| x.name),
                    Some(a.name),
                    "{group} {}: {}",
                    text(c),
                    scope.name()
                );
            }
        }
    }
}

// --- PLAN task 10b.0: the Sessions lens for people (§12.4, §14.2, §14.3). Written before
// --- the keys of task 10b.5.

/// The rows of a lens whose keys differ (§12.4): a session row, a title row, a fold line,
/// the more line of Needs you, a group head.
fn lens_rows() -> [(&'static str, neil_ui::stage::lens::LensRow); 5] {
    use neil_ui::stage::{ObjectRef, lens::LensRow, lens::TitleId};
    let id = |n: u8| -> neil_core::SessionId { format!("f000{n}").parse().unwrap() };
    [
        ("session", LensRow::Object(ObjectRef::Session(id(0)))),
        (
            "title",
            LensRow::Title {
                id: TitleId {
                    group: "acme/api".into(),
                    key: "add the csv import".into(),
                },
                ids: vec![id(1), id(2)],
                of: 2,
                above: 0,
                open: false,
            },
        ),
        (
            "fold",
            LensRow::Fold {
                key: neil_ui::stage::lens::STALE_FOLD.into(),
                ids: vec![id(3)],
                open: false,
            },
        ),
        ("more", LensRow::More { ids: vec![id(4)] }),
        (
            "head",
            LensRow::Head {
                name: "acme/api".into(),
            },
        ),
    ]
}

/// §12.4: `[` and `]` are the group head before and the next one in a lens with groups
/// (Sessions, Queue, pull requests), with and without marks; `Home` is the first row in
/// every lens. All three only move: harmless, the verb of `End`, no housekeeping.
#[test]
fn lens_scope_has_group_and_home_keys() {
    let lenses: Vec<Scope> = Scope::all().into_iter().filter(|s| s.is_lens()).collect();
    assert_eq!(lenses.len(), 2 * keys::LensKind::ALL.len());
    for scope in lenses {
        let Scope::Lens { kind, .. } = scope else {
            unreachable!()
        };
        let what = scope.name();
        let end = scope.resolve(&k("end")).expect("End is the last row");
        let home = scope.resolve(&k("home"));
        assert_eq!(name(home), "row_home", "{what}: Home");
        let home = home.unwrap();
        assert_eq!((home.verb, home.risk), (end.verb, Risk::Harmless), "{what}");
        if kind == keys::LensKind::Other {
            // The Ledger keeps its period keys (task 11.2): the same chords, the same verb,
            // only moving, and `Shift+X` discards the Settings draft (a confirm).
            for (chord, action) in [("[", "period_prev"), ("]", "period_next")] {
                let a = scope.resolve(&k(chord));
                assert_eq!(name(a), action, "{what}: {chord}");
                let a = a.unwrap();
                assert_eq!(a.risk, Risk::Harmless, "{what}: {chord}");
                assert!(!a.housekeeping && !a.terminal_focus, "{what}: {chord}");
                assert!(!a.needs.stream && !a.needs.send, "{what}: {chord}");
            }
            assert_eq!(name(scope.resolve(&k("shift+x"))), "discard", "{what}");
            continue;
        }
        if kind == keys::LensKind::AllowRules {
            // Allow rules (improve 12.4): no groups; `Shift+A` and `Shift+X` only open the
            // confirm that writes the user config.
            for chord in ["[", "]"] {
                assert!(!scope.reserves(&k(chord)), "{what}: {chord}");
            }
            for (chord, action) in [("shift+a", "allow_accept"), ("shift+x", "allow_revoke")] {
                let a = scope.resolve(&k(chord));
                assert_eq!(name(a), action, "{what}: {chord}");
                assert_eq!(a.unwrap().way, Some(keys::Way::ShiftConfirm), "{what}");
            }
            continue;
        }
        for (chord, action) in [("[", "group_prev"), ("]", "group_next")] {
            let a = scope.resolve(&k(chord));
            assert_eq!(name(a), action, "{what}: {chord}");
            let a = a.unwrap();
            assert_eq!(a.risk, Risk::Harmless, "{what}: {chord}");
            assert!(!a.housekeeping && !a.terminal_focus, "{what}: {chord}");
            assert!(!a.needs.stream && !a.needs.send, "{what}: {chord}");
        }
        let (prev, next) = (scope.resolve(&k("[")), scope.resolve(&k("]")));
        assert_eq!(prev.map(|a| a.verb), next.map(|a| a.verb), "{what}");
    }
}

/// §9.3, §12.4: no housekeeping chord on a title row. `Shift+Down`, `Shift+Up` and
/// `Shift+Right` (snooze, pin, mute), `t` (terminal view) and `Alt+Enter` (go type in it)
/// are not offered on a title row; every other key of the lens is ("a title row has the
/// lens keys except `t`", §14.1). A head, a fold line and the more line have no queue
/// order either. A session row has them all (`lens::offered_on_row`, the test the reducer
/// and the action row make).
#[test]
fn no_housekeeping_chord_on_a_title_row() {
    use neil_ui::stage::lens;
    let rows = lens_rows();
    let row = |name: &str| &rows.iter().find(|r| r.0 == name).unwrap().1;
    let off: BTreeSet<&str> = ["snooze", "pin", "mute", "terminal_view", "go_type"].into();
    let mut gated = BTreeSet::new();
    for scope in Scope::all().into_iter().filter(|s| s.is_lens()) {
        let Scope::Lens { marks, .. } = scope else {
            unreachable!()
        };
        let what = scope.name();
        for b in scope.bindings() {
            let Some(a) = b.action else { continue };
            let on = |name: &str| lens::offered_on_row(a, row(name));
            assert!(on("session"), "{what}: {} on a session row", a.name);
            assert_eq!(
                on("title"),
                !off.contains(a.name),
                "{what}: {} ({}) on a title row",
                text(&b.chord),
                a.name
            );
            if a.housekeeping {
                for r in ["fold", "more", "head"] {
                    assert!(!on(r), "{what}: {} on a {r} row", a.name);
                }
            }
            if !on("title") {
                gated.insert(text(&b.chord));
            }
        }
        // The chords by name, with no marks (with marks `Shift+Down` extends).
        if !marks {
            for c in ["shift+down", "shift+up", "shift+right", "t", "alt+enter"] {
                let a = scope
                    .resolve(&k(c))
                    .unwrap_or_else(|| panic!("{what}: {c}"));
                assert!(off.contains(a.name), "{what}: {c} is {}", a.name);
                assert!(!lens::offered_on_row(a, row("title")), "{what}: {c}");
            }
        }
        // What a title row keeps: unfold, fold, mark, archive, unread, the list keys.
        for c in [
            "enter", "l", "h", "space", "a", "u", "/", "v", "s", "j", "k",
        ] {
            let a = scope
                .resolve(&k(c))
                .unwrap_or_else(|| panic!("{what}: {c}"));
            assert!(lens::offered_on_row(a, row("title")), "{what}: {c}");
        }
    }
    let want: BTreeSet<String> = ["shift+down", "shift+up", "shift+right", "t", "alt+enter"]
        .map(|c| text(&k(c)))
        .into();
    assert_eq!(gated, want);
}

/// Registry test 2 with the type (a) rows of §14.2 that the Sessions lens adds:
/// - `[` `]`: facts page on an object, group head before and next in a lens. Two
///   meanings, view only on every side: both harmless.
/// - `a`: archive… on a session row, archive all in it… on a title row and a fold. One
///   action, one verb; it only opens a confirm.
/// - `Enter`: opens the row; on a title row, a fold and the more line the same key
///   unfolds. The stated exception: harmless in a lens, and offered on every such row.
#[test]
fn same_verb_on_the_rows_of_a_lens() {
    use neil_ui::stage::lens;
    let rows = lens_rows();
    let objects: Vec<Scope> = (Scope::all().into_iter())
        .filter(|s| matches!(s, Scope::Object(_) | Scope::Visit(_)))
        .collect();
    let grouped = |s: &Scope| match s {
        Scope::Lens { kind, .. } => {
            !matches!(kind, keys::LensKind::Other | keys::LensKind::AllowRules)
        }
        _ => false,
    };
    let lenses: Vec<Scope> = Scope::all().into_iter().filter(grouped).collect();
    assert_eq!(lenses.len(), 6);
    let mut pages = 0;
    for chord in ["[", "]"] {
        for &lens in &lenses {
            let here = lens.resolve(&k(chord));
            assert!(harmless(here), "{}: {chord} is {}", lens.name(), name(here));
            for &object in &objects {
                let Some(there) = object.resolve(&k(chord)) else {
                    continue;
                };
                pages += 1;
                assert!(harmless(Some(there)), "{}: {chord}", object.name());
                assert_ne!(
                    name(here),
                    there.name,
                    "{chord}: one meaning, no row of §14.2"
                );
            }
        }
    }
    assert!(pages > 20, "objects have facts pages on `[` `]`: {pages}");
    for scope in Scope::all().into_iter().filter(|s| s.is_lens()) {
        let Scope::Lens { marks, .. } = scope else {
            unreachable!()
        };
        let what = scope.name();
        let archive = scope.resolve(&k("a")).expect("a");
        assert_eq!(archive.verb, Verb::Archive, "{what}");
        assert_eq!(archive.name == "archive_marked", marks, "{what}");
        let enter = scope.resolve(&k("enter")).expect("Enter");
        assert_eq!(
            (enter.name, enter.risk),
            ("row_open", Risk::Harmless),
            "{what}"
        );
        for (row, r) in &rows {
            let on = |a: &StageAction| lens::offered_on_row(a, r);
            let selects = *row != "head";
            assert_eq!(on(enter), selects, "{what}: Enter on a {row} row");
            // One verb: a session row, a title row and a fold are archived by `a`.
            let archived = matches!(*row, "session" | "title" | "fold");
            assert_eq!(on(archive), archived || marks, "{what}: a on a {row} row");
        }
    }
}

/// A direct key for "new local session alongside…" on a cloud session (it was only in the
/// menu by name): `Shift+L`, through the same confirm. Not on a hosted session.
#[test]
fn shift_l_starts_a_local_session_alongside_a_cloud_one() {
    for kind in [
        ObjectKind::WatchedSession,
        ObjectKind::WatchedFailed,
        ObjectKind::WatchedAsk,
    ] {
        let a = Scope::Object(kind).resolve(&k("shift+l"));
        assert_eq!(a.map(|a| a.name), Some("alongside"), "{}", kind.name());
        assert_eq!(a.unwrap().way, Some(Way::ShiftConfirm));
    }
    assert_ne!(
        Scope::Object(ObjectKind::HostedSession)
            .resolve(&k("shift+l"))
            .map(|a| a.name),
        Some("alongside")
    );
}
