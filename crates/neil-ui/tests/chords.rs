//! `chord_from_event` (stage-spec §13, K1 to K8) and `keys.go_modifier` (§13.4), for the
//! three platforms on one machine.
use neil_core::config::GoModifier;
use neil_ui::{
    ChordFocus::{self, *},
    ChordOutcome::{self, *},
    ChordScope, GoMod, KeyChord, KeyMods,
    LogicalKey::{self, *},
    Platform::{self, *},
    chord_from_event, resolve_go_modifier,
};

struct Scope {
    focus: ChordFocus,
    bound: Vec<KeyChord>,
    go: GoMod,
}

impl ChordScope for Scope {
    fn is_bound(&self, c: &KeyChord) -> bool {
        self.bound.contains(c)
    }
    fn focus(&self) -> ChordFocus {
        self.focus
    }
    fn go_modifier(&self) -> GoMod {
        self.go
    }
}

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

fn scope(focus: ChordFocus, bound: &[&str]) -> Scope {
    Scope {
        focus,
        bound: bound.iter().map(|s| k(s)).collect(),
        go: GoMod::Alt,
    }
}

fn chord(s: &str) -> ChordOutcome {
    Chord(k(s))
}

fn text(s: &str) -> ChordOutcome {
    Text(s.into())
}

/// `mods("ctrl alt")`: the named modifiers held. `ralt` is the right Alt key (and Alt),
/// `altgr` the AltGr flag.
fn mods(names: &str) -> KeyMods {
    let mut m = KeyMods::default();
    for n in names.split_whitespace() {
        match n {
            "ctrl" => m.ctrl = true,
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            "ralt" => (m.alt, m.right_alt) = (true, true),
            "altgr" => m.alt_graph = true,
            "meta" => m.meta = true,
            _ => panic!("{n}"),
        }
    }
    m
}

fn ev(l: LogicalKey, code: &str, m: &str, p: Platform, s: &Scope) -> ChordOutcome {
    chord_from_event(l, code, mods(m), p, s)
}

#[test]
fn chord_syntax_has_cmd_and_super() {
    let c = k("super+shift+g");
    assert!(c.meta && c.shift && !c.ctrl && !c.alt && c.key == "g");
    assert_eq!(k("cmd+g"), k("super+g"));
    assert_ne!(k("cmd+g"), k("g"));
    assert!(!k("ctrl+alt+g").meta);
    assert_eq!(c.label_for(Linux, GoMod::Alt), "Super+Shift+G");
    assert_eq!(c.label_for(MacOs, GoMod::Alt), "Cmd+Shift+G");
    // The map prints the go modifier in use.
    assert_eq!(k("alt+g").label_for(Linux, GoMod::Super), "Super+G");
    assert_eq!(k("alt+g").label_for(Linux, GoMod::Alt), "Alt+G");
    assert_eq!(k("alt+g").label(), "Alt+G");
}

/// K1 and §13.1: on a German Mac `[` `]` are Option+5 / 6.
#[test]
fn german_mac_brackets() {
    // (1) The typed ASCII character is a bound key of the object: it is that key.
    let object = scope(Object, &["[", "]", "alt+5", "alt+l"]);
    assert_eq!(
        ev(Character("["), "Digit5", "alt", MacOs, &object),
        chord("[")
    );
    assert_eq!(
        ev(Character("]"), "Digit6", "alt", MacOs, &object),
        chord("]")
    );
    // (2) Not bound as a key: the chord of the physical key, if that is bound.
    let tabs = scope(Object, &["alt+5", "alt+l"]);
    assert_eq!(
        ev(Character("["), "Digit5", "alt", MacOs, &tabs),
        chord("alt+5")
    );
    // (3) Else the character, as typed.
    let none = scope(Object, &[]);
    assert_eq!(ev(Character("["), "Digit5", "alt", MacOs, &none), text("["));
    // Option+L types `@` there; the physical chord is bound, so it is `alt+l`.
    assert_eq!(
        ev(Character("@"), "KeyL", "alt", MacOs, &object),
        chord("alt+l")
    );
    // In the find field no text key counts as bound, even if the scope says so: (1) is
    // skipped, the ledger opens, and an unbound Option key types.
    let find = scope(FindField, &["[", "alt+l"]);
    assert_eq!(
        ev(Character("@"), "KeyL", "alt", MacOs, &find),
        chord("alt+l")
    );
    assert_eq!(ev(Character("["), "Digit5", "alt", MacOs, &find), text("["));
    // US Mac: Option+G types `©`; Option+E is a dead key and not in the K8 set.
    assert_eq!(
        ev(
            Character("©"),
            "KeyG",
            "alt",
            MacOs,
            &scope(Object, &["alt+g"])
        ),
        chord("alt+g")
    );
    assert_eq!(ev(Dead, "KeyE", "alt", MacOs, &none), Nothing);
    // Option with a named key is a chord.
    assert_eq!(
        ev(Named("Enter"), "Enter", "alt", MacOs, &none),
        chord("alt+enter")
    );
}

/// K8: digit chords are read from the physical key on every platform.
#[test]
fn azerty_digits() {
    let s = scope(Object, &[]);
    for p in [Linux, Windows] {
        assert_eq!(ev(Character("&"), "Digit1", "alt", p, &s), chord("alt+1"));
        assert_eq!(ev(Character("("), "Digit5", "alt", p, &s), chord("alt+5"));
        assert_eq!(ev(Character("à"), "Digit0", "ctrl", p, &s), chord("ctrl+0"));
        // Not a digit chord: `Alt+6` is the logical key.
        assert_eq!(ev(Character("-"), "Digit6", "alt", p, &s), chord("alt+-"));
    }
    let mac = scope(Object, &["alt+1"]);
    assert_eq!(
        ev(Character("&"), "Digit1", "alt", MacOs, &mac),
        chord("alt+1")
    );
    assert_eq!(
        ev(Character("à"), "Digit0", "ctrl", MacOs, &mac),
        chord("ctrl+0")
    );
    assert_eq!(
        ev(Character("à"), "Digit0", "meta", MacOs, &mac),
        chord("ctrl+0")
    );
    // US layout: the same chords.
    assert_eq!(
        ev(Character("1"), "Digit1", "alt", Linux, &s),
        chord("alt+1")
    );
    assert_eq!(
        ev(Character("0"), "Digit0", "ctrl", Linux, &s),
        chord("ctrl+0")
    );
}

/// §13.1: on QWERTZ `=` is Shift+0, so `Ctrl+=` is `Ctrl+Shift+=` there.
#[test]
fn ctrl_equals_and_minus_keys() {
    let s = scope(Object, &[]);
    assert_eq!(
        ev(Character("="), "Equal", "ctrl", Linux, &s),
        chord("ctrl+=")
    );
    assert_eq!(
        ev(Character("="), "Digit0", "ctrl shift", Linux, &s),
        chord("ctrl+=")
    );
    assert_eq!(
        ev(Character("-"), "Minus", "ctrl", Linux, &s),
        chord("ctrl+-")
    );
    assert_eq!(
        ev(Character("-"), "Slash", "ctrl", Linux, &s),
        chord("ctrl+-")
    );
}

/// K2: a logical key that is not ASCII takes the US name of its physical key with `Ctrl`
/// or `Alt`; without, it is text with no binding.
#[test]
fn cyrillic() {
    for p in [Linux, Windows, MacOs] {
        let object = scope(Object, &["alt+k", "k"]);
        assert_eq!(
            ev(Character("к"), "KeyR", "ctrl", p, &object),
            chord("ctrl+r")
        );
        assert_eq!(
            ev(Character("К"), "KeyK", "ctrl", p, &object),
            chord("ctrl+k")
        );
        assert_eq!(
            ev(Character("К"), "KeyK", "ctrl shift", p, &object),
            chord("ctrl+shift+k")
        );
        assert_eq!(
            ev(Character("л"), "KeyK", "alt", p, &object),
            chord("alt+k")
        );
        assert_eq!(ev(Character("к"), "KeyR", "", p, &object), text("к"));
        assert_eq!(
            ev(Character("к"), "KeyR", "", p, &scope(TextField, &[])),
            text("к")
        );
        assert_eq!(ev(Dead, "Quote", "ctrl", p, &object), chord("ctrl+'"));
        assert_eq!(ev(Dead, "Quote", "", p, &object), Nothing);
    }
    assert_eq!(
        ev(Character("к"), "KeyK", "meta", MacOs, &scope(Object, &[])),
        chord("ctrl+k")
    );
}

/// K3: otherwise the logical key; `Alt` does not change the letter on Windows and Linux.
#[test]
fn logical_keys() {
    for p in [Linux, Windows, MacOs] {
        let object = scope(Object, &[]);
        assert_eq!(ev(Character("j"), "KeyJ", "", p, &object), chord("j"));
        assert_eq!(
            ev(Character("J"), "KeyJ", "shift", p, &object),
            chord("shift+j")
        );
        assert_eq!(ev(Character("?"), "Slash", "shift", p, &object), chord("?"));
        assert_eq!(ev(Named("Space"), "Space", "", p, &object), chord("space"));
        assert_eq!(
            ev(Named("Space"), "Space", "ctrl shift", p, &object),
            chord("ctrl+shift+space")
        );
        assert_eq!(
            ev(Named("ArrowDown"), "ArrowDown", "shift", p, &object),
            chord("shift+down")
        );
        assert_eq!(ev(Named("Escape"), "Escape", "", p, &object), chord("esc"));
        assert_eq!(
            ev(Character("k"), "KeyK", "ctrl", p, &object),
            chord("ctrl+k")
        );
        assert_eq!(ev(Unidentified, "", "", p, &object), Nothing);
        // In a field or a terminal a character is text, as typed; named keys stay chords.
        for focus in [FindField, TextField, Terminal] {
            let f = scope(focus, &[]);
            assert_eq!(ev(Character("J"), "KeyJ", "shift", p, &f), text("J"));
            assert_eq!(ev(Named("Space"), "Space", "", p, &f), text(" "));
            assert_eq!(ev(Named("Enter"), "Enter", "", p, &f), chord("enter"));
            assert_eq!(ev(Character("k"), "KeyK", "ctrl", p, &f), chord("ctrl+k"));
        }
    }
    // Dvorak on Linux: the letter printed on the key (physical KeyI types `c`).
    let s = scope(Object, &[]);
    assert_eq!(ev(Character("c"), "KeyI", "alt", Linux, &s), chord("alt+c"));
    assert_eq!(
        ev(Character("G"), "KeyG", "alt shift", Windows, &s),
        chord("alt+shift+g")
    );
}

/// K4: no chord uses `Ctrl+Alt`; AltGr types; with AltGr only the left `Alt` makes a chord.
#[test]
fn alt_gr() {
    let object = scope(Object, &["[", "alt+q"]);
    let field = scope(TextField, &[]);
    let find = scope(FindField, &["alt+q"]);
    // Windows, German: AltGr is Ctrl + right Alt. AltGr+Q types `@`.
    for s in [&field, &find] {
        assert_eq!(
            ev(Character("@"), "KeyQ", "ctrl ralt", Windows, s),
            text("@")
        );
    }
    // On an object the typed character is the key: AltGr+8 is `[`.
    assert_eq!(
        ev(Character("["), "Digit8", "ctrl ralt", Windows, &object),
        chord("[")
    );
    // Linux: AltGr is not Alt; the caller may know it is held.
    assert_eq!(
        ev(Character("@"), "KeyQ", "altgr", Linux, &field),
        text("@")
    );
    assert_eq!(
        ev(Character("@"), "KeyQ", "ralt altgr", Linux, &find),
        text("@")
    );
    // Ctrl+Alt is never a chord, on any platform, bound or not.
    for p in [Linux, Windows, MacOs] {
        let all = scope(Object, &["ctrl+alt+x", "alt+x", "ctrl+x", "x"]);
        assert_eq!(ev(Character("x"), "KeyX", "ctrl alt", p, &all), Nothing);
        assert_eq!(ev(Named("Enter"), "Enter", "ctrl alt", p, &all), Nothing);
    }
    assert_eq!(
        ev(Character("x"), "KeyX", "ctrl ralt", Linux, &object),
        Nothing
    );
    // The left Alt makes the chord on the same layout; so does a right Alt that is not AltGr.
    assert_eq!(
        ev(Character("l"), "KeyL", "alt", Windows, &object),
        chord("alt+l")
    );
    assert_eq!(
        ev(Character("l"), "KeyL", "ralt", Windows, &object),
        chord("alt+l")
    );
    assert_eq!(
        ev(Character("l"), "KeyL", "ralt", Linux, &object),
        chord("alt+l")
    );
}

/// K8: an `Alt` letter outside the set is no chord, unless the scope binds it (`[[bind]]`,
/// the classic layout's `alt+w`).
#[test]
fn alt_letters() {
    let s = scope(Object, &["alt+w"]);
    for p in [Linux, Windows] {
        assert_eq!(ev(Character("e"), "KeyE", "alt", p, &s), Nothing);
        assert_eq!(ev(Character("u"), "KeyU", "alt", p, &s), Nothing);
        assert_eq!(ev(Character("w"), "KeyW", "alt", p, &s), chord("alt+w"));
        for l in neil_ui::ALT_LETTERS.chars() {
            let (lower, code) = (l.to_string(), format!("Key{}", l.to_ascii_uppercase()));
            assert_eq!(
                ev(Character(&lower), &code, "alt", p, &s),
                chord(&format!("alt+{l}"))
            );
        }
    }
    assert_eq!(neil_ui::ALT_LETTERS.len(), 16);
    // macOS: Option+E is a dead key; a typed character without a bound chord types.
    assert_eq!(ev(Dead, "KeyE", "alt", MacOs, &s), Nothing);
    assert_eq!(ev(Character("∑"), "KeyW", "alt", MacOs, &s), chord("alt+w"));
    assert_eq!(ev(Character("π"), "KeyP", "alt", MacOs, &s), text("π"));
}

/// K5: `Alt` chords are live in the find field and in no other field, but `Alt+Enter` on
/// Windows and Linux: the send key of a terminal without the kitty protocol (TUI plan E4).
#[test]
fn find_field_and_reply_field() {
    let bound = ["alt+g", "alt+enter", "alt+left"];
    let (find, reply) = (scope(FindField, &bound), scope(TextField, &bound));
    for p in [Linux, Windows] {
        assert_eq!(ev(Character("g"), "KeyG", "alt", p, &find), chord("alt+g"));
        assert_eq!(
            ev(Named("Enter"), "Enter", "alt", p, &find),
            chord("alt+enter")
        );
        assert_eq!(ev(Character("g"), "KeyG", "alt", p, &reply), Nothing);
        assert_eq!(
            ev(Named("Enter"), "Enter", "alt", p, &reply),
            chord("alt+enter")
        );
    }
    assert_eq!(
        ev(Character("©"), "KeyG", "alt", MacOs, &find),
        chord("alt+g")
    );
    assert_eq!(
        ev(Named("Enter"), "Enter", "alt", MacOs, &find),
        chord("alt+enter")
    );
    // In the reply field Option types.
    assert_eq!(ev(Character("©"), "KeyG", "alt", MacOs, &reply), text("©"));
    assert_eq!(
        ev(Character("["), "Digit5", "alt", MacOs, &reply),
        text("[")
    );
    assert_eq!(ev(Named("Enter"), "Enter", "alt", MacOs, &reply), Nothing);
    // Word movement is the field's own.
    for p in [Linux, Windows, MacOs] {
        assert_eq!(
            ev(Named("ArrowLeft"), "ArrowLeft", "alt", p, &reply),
            chord("alt+left")
        );
    }
}

/// K6: on macOS `Cmd` is an alias for `Ctrl`; `Cmd`+`Q` `W` `H` `M` stay the system's.
#[test]
fn mac_cmd() {
    let s = scope(Object, &[]);
    for (l, code) in [("q", "KeyQ"), ("w", "KeyW"), ("h", "KeyH"), ("m", "KeyM")] {
        assert_eq!(ev(Character(l), code, "meta", MacOs, &s), Nothing);
    }
    assert_eq!(
        ev(Character("k"), "KeyK", "meta", MacOs, &s),
        chord("ctrl+k")
    );
    assert_eq!(
        ev(Character(","), "Comma", "meta", MacOs, &s),
        chord("ctrl+,")
    );
    assert_eq!(
        ev(Named("Enter"), "Enter", "meta", MacOs, &s),
        chord("ctrl+enter")
    );
    assert_eq!(
        ev(
            Character("k"),
            "KeyK",
            "meta",
            MacOs,
            &scope(TextField, &[])
        ),
        chord("ctrl+k")
    );
    assert_eq!(
        ev(Character("P"), "KeyP", "meta shift", MacOs, &s),
        chord("ctrl+shift+p")
    );
    // A chord bound with `cmd` in `[[bind]]` is that chord.
    let own = scope(Object, &["cmd+k", "cmd+q"]);
    assert_eq!(
        ev(Character("k"), "KeyK", "meta", MacOs, &own),
        chord("cmd+k")
    );
    assert_eq!(ev(Character("q"), "KeyQ", "meta", MacOs, &own), Nothing);
    assert_eq!(ev(Character("k"), "KeyK", "meta alt", MacOs, &s), Nothing);
    // Ctrl itself still works.
    assert_eq!(
        ev(Character("k"), "KeyK", "ctrl", MacOs, &s),
        chord("ctrl+k")
    );
}

/// K6, §12.2: in terminal focus only `Cmd+C`, `Cmd+V` and `Cmd+Enter` are Neil's.
#[test]
fn mac_cmd_in_terminal() {
    let t = scope(Terminal, &["ctrl+shift+c", "ctrl+shift+v", "ctrl+shift+t"]);
    assert_eq!(
        ev(Character("c"), "KeyC", "meta", MacOs, &t),
        chord("ctrl+shift+c")
    );
    assert_eq!(
        ev(Character("v"), "KeyV", "meta", MacOs, &t),
        chord("ctrl+shift+v")
    );
    assert_eq!(
        ev(Named("Enter"), "Enter", "meta", MacOs, &t),
        chord("ctrl+enter")
    );
    for (l, code) in [("k", "KeyK"), ("t", "KeyT"), ("=", "Equal"), ("q", "KeyQ")] {
        assert_eq!(ev(Character(l), code, "meta", MacOs, &t), Nothing);
    }
    assert_eq!(ev(Character("C"), "KeyC", "meta shift", MacOs, &t), Nothing);
    // The other keys are chords for the caller: reserved ones act, the rest go to the PTY.
    assert_eq!(
        ev(Character("c"), "KeyC", "ctrl", MacOs, &t),
        chord("ctrl+c")
    );
    assert_eq!(
        ev(Character("T"), "KeyT", "ctrl shift", MacOs, &t),
        chord("ctrl+shift+t")
    );
    assert_eq!(ev(Character("©"), "KeyG", "alt", MacOs, &t), text("©"));
}

/// K7: Super is the `Alt` class on Linux when `keys.go_modifier` comes to Super.
#[test]
fn super_as_go_modifier() {
    let mut s = scope(Object, &[]);
    // Go modifier Alt: Super makes a chord of its own (`[[bind]] key = "super+g"`).
    assert_eq!(
        ev(Character("g"), "KeyG", "meta", Linux, &s),
        chord("super+g")
    );
    assert_eq!(
        ev(Character("g"), "KeyG", "meta", Windows, &s),
        chord("super+g")
    );
    s.go = GoMod::Super;
    assert_eq!(
        ev(Character("g"), "KeyG", "meta", Linux, &s),
        chord("alt+g")
    );
    assert_eq!(
        ev(Character("&"), "Digit1", "meta", Linux, &s),
        chord("alt+1")
    );
    assert_eq!(
        ev(Named("Enter"), "Enter", "meta", Linux, &s),
        chord("alt+enter")
    );
    assert_eq!(ev(Character("e"), "KeyE", "meta", Linux, &s), Nothing);
    assert_eq!(ev(Character("g"), "KeyG", "alt", Linux, &s), Nothing);
    assert_eq!(ev(Character("g"), "KeyG", "ctrl meta", Linux, &s), Nothing);
    assert_eq!(
        ev(Character("k"), "KeyK", "ctrl", Linux, &s),
        chord("ctrl+k")
    );
    s.focus = TextField;
    assert_eq!(ev(Character("g"), "KeyG", "meta", Linux, &s), Nothing);
    s.focus = FindField;
    assert_eq!(
        ev(Character("g"), "KeyG", "meta", Linux, &s),
        chord("alt+g")
    );
    // Not offered on Windows and macOS: the scope's value is not read there.
    assert_eq!(
        ev(Character("g"), "KeyG", "alt", Windows, &s),
        chord("alt+g")
    );
    assert_eq!(
        ev(Character("k"), "KeyK", "meta", MacOs, &s),
        chord("ctrl+k")
    );
}

/// §13.4: `super` on sway is Super; on GNOME Neil keeps `Alt` and says so.
#[test]
fn go_modifier_by_desktop() {
    let r = |v, p, d| resolve_go_modifier(v, p, d);
    for d in ["sway", "", "i3", "GNOME"] {
        let c = r(GoModifier::Alt, Linux, d);
        assert_eq!((c.modifier, c.notice), (GoMod::Alt, None), "{d}");
        let c = r(GoModifier::SuperForced, Linux, d);
        assert_eq!((c.modifier, c.notice), (GoMod::Super, None), "{d}");
    }
    for d in [
        "sway",
        "",
        "i3",
        "sway:wlroots",
        "XFCE",
        "GNOME-Flashback-like",
    ] {
        let c = r(GoModifier::Super, Linux, d);
        assert_eq!((c.modifier, c.notice), (GoMod::Super, None), "{d}");
    }
    let c = r(GoModifier::Super, Linux, "GNOME");
    assert_eq!(c.modifier, GoMod::Alt);
    assert_eq!(
        c.notice.as_deref(),
        Some(
            "`keys.go_modifier = super` is not used. GNOME takes Super+L, D, S, V, H and the \
             digits, and Neil cannot see a chord the desktop took. Neil keeps Alt. To use Super \
             anyway set `super!`. To move one chord use `[[bind]]`."
        )
    );
    for (d, name) in [
        ("ubuntu:GNOME", "GNOME"),
        ("gnome", "GNOME"),
        ("KDE", "KDE"),
        ("X-Cinnamon:cinnamon", "Cinnamon"),
        ("pop:COSMIC", "COSMIC"),
        ("Hyprland", "Hyprland"),
        ("Budgie:GNOME", "Budgie"),
        ("Unity:Unity7:ubuntu", "Unity"),
    ] {
        let c = r(GoModifier::Super, Linux, d);
        assert_eq!(c.modifier, GoMod::Alt, "{d}");
        let n = c.notice.unwrap();
        assert!(n.contains(&format!("{name} takes Super+L")), "{d}: {n}");
    }
    // K7: not offered on Windows or macOS.
    for p in [Windows, MacOs] {
        for v in [GoModifier::Super, GoModifier::SuperForced] {
            let c = r(v, p, "sway");
            assert_eq!((c.modifier, c.notice), (GoMod::Alt, None));
        }
    }
}

// ---- Recorded key delivery (docs/UX.md "Key delivery") ----------------------------------
// Rows replayed from `neil keyprobe` on Linux, X11 (Xvfb, no window manager), 2026-12-07.
// Each row: (logical key, physical key, modifiers held, chord of §12 expected).

/// One recorded press: how the key arrived and the chord Neil must read from it.
type Row = (
    LogicalKey<'static>,
    &'static str,
    &'static str,
    ChordOutcome,
);

fn replay(layout: &str, rows: &[Row], focus: ChordFocus) {
    let s = scope(focus, &[]);
    for (l, code, m, want) in rows {
        let got = ev(*l, code, m, Linux, &s);
        assert_eq!(&got, want, "{layout}: {l:?} {code} [{m}] in {focus:?}");
    }
}

/// The rows every layout delivers the same way: Latin letters and the named keys.
fn common_rows() -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    for (c, code) in [
        ("b", "KeyB"),
        ("c", "KeyC"),
        ("d", "KeyD"),
        ("f", "KeyF"),
        ("g", "KeyG"),
        ("h", "KeyH"),
        ("j", "KeyJ"),
        ("k", "KeyK"),
        ("l", "KeyL"),
        ("o", "KeyO"),
        ("p", "KeyP"),
        ("r", "KeyR"),
        ("s", "KeyS"),
        ("t", "KeyT"),
        ("v", "KeyV"),
        ("x", "KeyX"),
    ] {
        let want = chord(&format!("alt+{c}"));
        rows.push((Character(c), code, "alt", want));
    }
    rows.extend([
        (Named("Enter"), "Enter", "alt", chord("alt+enter")),
        (Named("Enter"), "Enter", "ctrl", chord("ctrl+enter")),
        (
            Named("ArrowDown"),
            "ArrowDown",
            "shift",
            chord("shift+down"),
        ),
        (Named("ArrowUp"), "ArrowUp", "shift", chord("shift+up")),
        (
            Named("ArrowRight"),
            "ArrowRight",
            "shift",
            chord("shift+right"),
        ),
        (Character("l"), "KeyL", "meta", chord("super+l")),
        (Character("k"), "KeyK", "ctrl", chord("ctrl+k")),
        (Character("p"), "KeyP", "ctrl", chord("ctrl+p")),
        (Character("t"), "KeyT", "ctrl", chord("ctrl+t")),
        (Character("n"), "KeyN", "ctrl", chord("ctrl+n")),
        (Character(","), "Comma", "ctrl", chord("ctrl+,")),
        (
            Character(" "),
            "Space",
            "ctrl shift",
            chord("ctrl+shift+space"),
        ),
        (Character("T"), "KeyT", "ctrl shift", chord("ctrl+shift+t")),
        (Character("L"), "KeyL", "ctrl shift", chord("ctrl+shift+l")),
        (Character("N"), "KeyN", "ctrl shift", chord("ctrl+shift+n")),
        (Character("C"), "KeyC", "ctrl shift", chord("ctrl+shift+c")),
        (Character("V"), "KeyV", "ctrl shift", chord("ctrl+shift+v")),
        (Character("P"), "KeyP", "ctrl shift", chord("ctrl+shift+p")),
        (Character("A"), "KeyA", "ctrl shift", chord("ctrl+shift+a")),
    ]);
    rows
}

/// A layout's digit row, `Alt+1`..`Alt+5` and `Ctrl+0`: read from the physical key.
fn digit_rows(typed: [&'static str; 5], zero: &'static str) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    for (i, (t, code)) in typed
        .into_iter()
        .zip(["Digit1", "Digit2", "Digit3", "Digit4", "Digit5"])
        .enumerate()
    {
        rows.push((Character(t), code, "alt", chord(&format!("alt+{}", i + 1))));
    }
    rows.push((Character(zero), "Digit0", "ctrl", chord("ctrl+0")));
    rows
}

#[test]
fn linux_x11_us_rows() {
    let mut rows = common_rows();
    rows.extend(digit_rows(["1", "2", "3", "4", "5"], "0"));
    rows.extend([
        (Character("="), "Equal", "ctrl", chord("ctrl+=")),
        (Character("-"), "Minus", "ctrl", chord("ctrl+-")),
        (Character("["), "BracketLeft", "", chord("[")),
        (Character("]"), "BracketRight", "", chord("]")),
        (Character(","), "Comma", "", chord(",")),
        (Character("."), "Period", "", chord(".")),
        (Character("/"), "Slash", "", chord("/")),
        (Character("?"), "Slash", "shift", chord("?")),
    ]);
    replay("us", &rows, ChordFocus::Object);
    // The same keys in terminal focus: the reserved ones are still chords.
    let term: Vec<Row> = rows.into_iter().filter(|r| r.2.contains("ctrl")).collect();
    replay("us", &term, ChordFocus::Terminal);
}

#[test]
fn linux_x11_azerty_rows() {
    let mut rows = common_rows();
    // The digit row types `& é " ' (` and `à`: the physical key decides.
    rows.extend(digit_rows(["&", "é", "\"", "'", "("], "à"));
    rows.extend([
        (Character("="), "Equal", "ctrl", chord("ctrl+=")),
        // `-` is the 6 key on AZERTY.
        (Character("-"), "Digit6", "ctrl", chord("ctrl+-")),
        // `,` is on the M key; `.` and `/` need Shift; `?` is Shift+M.
        (Character(","), "KeyM", "ctrl", chord("ctrl+,")),
        (Character(","), "KeyM", "", chord(",")),
        (Character("."), "Comma", "shift", chord(".")),
        (Character("/"), "Period", "shift", chord("/")),
        (Character("?"), "KeyM", "shift", chord("?")),
        // `z` is on the W key.
        (Character("z"), "KeyW", "ctrl", chord("ctrl+z")),
    ]);
    // `[` and `]` are AltGr+5 and AltGr+6: X11 sends no AltGr modifier, so they are text keys.
    rows.extend([
        (Character("["), "Digit5", "", chord("[")),
        (Character("]"), "Minus", "", chord("]")),
    ]);
    replay("fr", &rows, ChordFocus::Object);
    // `Ctrl+)` is the key that is `-` on US: it is not `Ctrl+-`.
    let s = scope(ChordFocus::Object, &[]);
    assert_eq!(
        ev(Character(")"), "Minus", "ctrl", Linux, &s),
        chord("ctrl+)")
    );
}

#[test]
fn linux_x11_qwertz_rows() {
    let mut rows = common_rows();
    rows.extend(digit_rows(["1", "2", "3", "4", "5"], "0"));
    rows.extend([
        // `-` is on the US `/` key; `=` is Shift+0, so `Ctrl+=` is Ctrl+Shift+0, which is
        // `ctrl+=` after shift is dropped for symbols (§13.1), or Ctrl+´ (a dead key: K2).
        (Character("-"), "Slash", "ctrl", chord("ctrl+-")),
        (Character("="), "Digit0", "ctrl shift", chord("ctrl+=")),
        (Dead, "Equal", "ctrl", chord("ctrl+=")),
        // Ctrl+ß arrives as an unidentified key: nothing.
        (Unidentified, "Minus", "ctrl", Nothing),
        // `z` is on the Y key.
        (Character("z"), "KeyY", "ctrl", chord("ctrl+z")),
        (Character(","), "Comma", "", chord(",")),
        (Character("."), "Period", "", chord(".")),
        (Character("/"), "Digit7", "shift", chord("/")),
        (Character("?"), "Minus", "shift", chord("?")),
        // `[` `]` are AltGr+8 / AltGr+9: no AltGr modifier on X11, so plain text keys.
        (Character("["), "Digit8", "", chord("[")),
        (Character("]"), "Digit9", "", chord("]")),
        // AltGr+q types `@`: not an Alt chord.
        (Character("@"), "KeyQ", "", chord("@")),
        (Character("{"), "Digit7", "", chord("{")),
    ]);
    replay("de", &rows, ChordFocus::Object);
    // In a text field the AltGr characters are text.
    let field = [
        (Character("@"), "KeyQ", "", text("@")),
        (Character("["), "Digit8", "", text("[")),
    ];
    replay("de", &field, ChordFocus::TextField);
    // With the AltGr flag set (a platform that reports it), the key is read as typed too.
    let s = scope(ChordFocus::Object, &[]);
    assert_eq!(
        ev(Character("@"), "KeyQ", "altgr alt", Linux, &s),
        chord("@")
    );
}

/// A modifier pressed alone (winit sends its own key-down before the chord) is no key, in
/// every focus and on every platform, with or without the modifier flags already set.
/// (The bug: the `Control` key-down closed an open confirm before `Ctrl+Enter` came.)
#[test]
fn a_modifier_alone_is_no_key() {
    let names = [
        ("Control", "ControlLeft"),
        ("Shift", "ShiftLeft"),
        ("Alt", "AltLeft"),
        ("Super", "SuperLeft"),
        ("Meta", "MetaLeft"),
        ("AltGraph", "AltRight"),
        ("CapsLock", "CapsLock"),
    ];
    for p in [Linux, MacOs, Windows] {
        for f in [Object, TextField, FindField, Terminal] {
            let s = scope(f, &["ctrl+enter"]);
            for (n, code) in names {
                for m in ["", "ctrl", "shift", "alt", "meta"] {
                    assert_eq!(ev(Named(n), code, m, p, &s), Nothing, "{p:?} {f:?} {n} {m}");
                }
            }
        }
    }
    // The chord itself still comes.
    let s = scope(Object, &["ctrl+enter"]);
    assert_eq!(
        ev(Named("Enter"), "Enter", "ctrl", Linux, &s),
        chord("ctrl+enter")
    );
}
