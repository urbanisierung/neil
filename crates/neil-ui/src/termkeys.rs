//! Terminal focus: keys, pastes and wheel turns encoded as the bytes an xterm sends, for
//! typing straight into a session's terminal. Pure (no window types): the shell passes the
//! platform key name (`ArrowUp`, `F5`, `a`, `A`, …, as for [`crate::KeyChord::from_key_name`]),
//! the text the key typed and the modifiers; the application's input modes come from the
//! terminal engine.
use neil_vt::{InputModes, MouseMode};

/// What the stage layout does with a key-down while a terminal has the keyboard
/// (stage-spec §12.2). Resolved before the key is encoded, in every tab, a shell tab too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageRoute {
    /// The key is the terminal's: it is encoded ([`encode_key`]) and written.
    Pty,
    /// One of Neil's reserved chords with an action: it goes to the stage reducer only.
    Neil,
    /// `Ctrl+Enter` (on macOS also `Cmd+Enter`, which `keymap::chord_from_event` reads as
    /// the same chord): never written to the PTY (I21). The stage reducer gets it and
    /// sets `StageVm::commit_held`.
    HeldBack,
}

/// The route of a chord in terminal focus, from the registry (`stage::keys::Scope::Terminal`;
/// no chord is written here): a chord the scope reserves with an action is Neil's (the
/// seven chords of §12.2 less `Ctrl+Enter`, F1, and the legacy-terminal twins of E4: `F10`
/// and `Alt+Shift+T` `L` `N` `C` `V`), the chord it reserves with no
/// action is held back (`Ctrl+Enter`), every other key is the terminal's. The stage layout
/// asks before it encodes a key, in every tab; classic never asks.
pub fn stage_route(chord: &crate::KeyChord) -> StageRoute {
    let scope = crate::stage::keys::Scope::Terminal;
    if scope.resolve(chord).is_some() {
        StageRoute::Neil
    } else if scope.reserves(chord) {
        StageRoute::HeldBack
    } else {
        StageRoute::Pty
    }
}

/// Modifiers held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Mods {
    /// xterm's modifier parameter (`1 + shift + 2·alt + 4·ctrl`); `None` without modifiers.
    fn param(self) -> Option<u8> {
        let m = u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl);
        (m > 0).then_some(m + 1)
    }
}

const ESC: u8 = 0x1b;

/// What a terminal sends for a bare F1 (`ESC O P`): `send F1 to the terminal` writes it.
pub const F1: [u8; 3] = [ESC, b'O', b'P'];

/// `ESC [ <n> ~` or, with modifiers, `ESC [ <n> ; <m> ~`.
fn tilde(n: u8, m: Mods) -> Vec<u8> {
    match m.param() {
        Some(p) => format!("\x1b[{n};{p}~"),
        None => format!("\x1b[{n}~"),
    }
    .into_bytes()
}

/// Cursor-style keys (`A`–`D`, `H`, `F`, `P`–`S`): `ESC O x` in application mode (and for
/// F1–F4 always), `ESC [ x` otherwise, `ESC [ 1 ; <m> x` with modifiers.
fn ss3(c: char, m: Mods, app: bool) -> Vec<u8> {
    match m.param() {
        Some(p) => format!("\x1b[1;{p}{c}"),
        None if app => format!("\x1bO{c}"),
        None => format!("\x1b[{c}"),
    }
    .into_bytes()
}

/// The control code `Ctrl+<c>` sends, if it has one.
fn ctrl_code(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 & 0x1f,
        '@' | ' ' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// The bytes for one key press, or `None` when it sends nothing (a bare modifier, an unknown
/// key). `alt_is_meta`: Alt prefixes the key with `ESC` (off on macOS, where Option types
/// characters).
pub fn encode_key(
    name: &str,
    text: Option<&str>,
    m: Mods,
    modes: InputModes,
    alt_is_meta: bool,
) -> Option<Vec<u8>> {
    let app = modes.app_cursor;
    // Keys whose sequence carries the modifiers itself.
    let seq = match name {
        "ArrowUp" => Some(ss3('A', m, app)),
        "ArrowDown" => Some(ss3('B', m, app)),
        "ArrowRight" => Some(ss3('C', m, app)),
        "ArrowLeft" => Some(ss3('D', m, app)),
        "Home" => Some(ss3('H', m, app)),
        "End" => Some(ss3('F', m, app)),
        "F1" => Some(ss3('P', m, true)),
        "F2" => Some(ss3('Q', m, true)),
        "F3" => Some(ss3('R', m, true)),
        "F4" => Some(ss3('S', m, true)),
        "Insert" => Some(tilde(2, m)),
        "Delete" => Some(tilde(3, m)),
        "PageUp" => Some(tilde(5, m)),
        "PageDown" => Some(tilde(6, m)),
        _ => None,
    };
    if seq.is_some() {
        return seq;
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        let code = match n {
            5 => 15,
            6 => 17,
            7 => 18,
            8 => 19,
            9 => 20,
            10 => 21,
            11 => 23,
            12 => 24,
            _ => return None,
        };
        return Some(tilde(code, m));
    }
    // The rest: a byte string, with `ESC` in front for Alt.
    let base: Vec<u8> = match name {
        "Enter" if m.shift && !m.ctrl => {
            // Shift+Enter: a new line in Claude Code's prompt (what its terminal setup
            // makes a terminal send), not "submit".
            return Some(vec![ESC, b'\r']);
        }
        "Enter" => vec![b'\r'],
        "Tab" if m.shift => return Some(b"\x1b[Z".to_vec()),
        "Tab" => vec![b'\t'],
        "Backspace" if m.ctrl => vec![0x08],
        "Backspace" => vec![0x7f],
        "Escape" => vec![ESC],
        "Space" if m.ctrl => vec![0],
        "Space" => vec![b' '],
        _ => {
            let mut chars = name.chars();
            let one = chars.next().filter(|_| chars.next().is_none());
            if m.ctrl {
                // Ctrl+<key>: the control code, from the key itself (the typed text is
                // already the code on some platforms and missing on others).
                vec![one.and_then(ctrl_code)?]
            } else {
                // Printable text, any script: what the key typed, else the key's character.
                let t = text
                    .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
                    .or_else(|| one.filter(|c| !c.is_control()).map(|_| name))?;
                t.as_bytes().to_vec()
            }
        }
    };
    if m.alt && alt_is_meta {
        let mut v = vec![ESC];
        v.extend(base);
        Some(v)
    } else {
        Some(base)
    }
}

/// A paste. C0 controls (except tab and line ends), DEL, ESC and C1 controls are always
/// dropped, so pasted text can not drive the application as keys. When the application asked
/// for bracketed paste it is wrapped in `ESC [200~` … `ESC [201~` and line ends become `\r`
/// (the dropped ESC also keeps an embedded end marker from ending the paste early). Without
/// it a line end becomes a space: a paste never presses Enter.
pub fn encode_paste(text: &str, modes: InputModes) -> Vec<u8> {
    let t = text.replace("\r\n", "\n").replace('\r', "\n");
    let eol = if modes.bracketed_paste { '\r' } else { ' ' };
    let clean: String = t
        .chars()
        .filter_map(|c| match c {
            '\n' => Some(eol),
            '\t' => Some(c),
            c if c.is_control() => None, // C0, DEL, ESC, C1
            c => Some(c),
        })
        .collect();
    if !modes.bracketed_paste {
        return clean.into_bytes();
    }
    let mut v = b"\x1b[200~".to_vec();
    v.extend_from_slice(clean.as_bytes());
    v.extend_from_slice(b"\x1b[201~");
    v
}

/// A wheel notch at cell (`col`, `row`), 0-based, as a mouse report when the application
/// asked for the mouse; `None` means "not wanted: scroll Neil's own view".
pub fn encode_wheel(up: bool, col: u16, row: u16, modes: InputModes) -> Option<Vec<u8>> {
    if modes.mouse == MouseMode::Off {
        return None;
    }
    let b: u16 = if up { 64 } else { 65 };
    let (x, y) = (col.saturating_add(1), row.saturating_add(1));
    if modes.sgr_mouse {
        return Some(format!("\x1b[<{b};{x};{y}M").into_bytes());
    }
    // Legacy encoding: one byte per value, offset by 32 (positions past 223 are clamped).
    let enc = |v: u16| (v.min(223) + 32) as u8;
    Some(vec![ESC, b'[', b'M', enc(b), enc(x), enc(y)])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: false,
    };
    fn m(ctrl: bool, shift: bool, alt: bool) -> Mods {
        Mods { ctrl, shift, alt }
    }
    fn key(name: &str, text: Option<&str>, mods: Mods) -> Option<Vec<u8>> {
        encode_key(name, text, mods, InputModes::default(), true)
    }
    fn app() -> InputModes {
        InputModes {
            app_cursor: true,
            ..Default::default()
        }
    }

    /// Every key name the window can pass, with every set of modifiers.
    fn every_chord() -> Vec<crate::KeyChord> {
        let mut names: Vec<String> = ('a'..='z')
            .chain('A'..='Z')
            .chain('0'..='9')
            .chain("`~!@#$%^&*()-_=+[]{}\\|;:'\",<.>/?éжß".chars())
            .map(String::from)
            .collect();
        let named = [
            "Enter",
            "Escape",
            "Tab",
            "Backspace",
            "Space",
            "Delete",
            "Insert",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "ArrowUp",
            "ArrowDown",
            "ArrowLeft",
            "ArrowRight",
            "CapsLock",
            "Dead",
        ];
        names.extend(named.map(String::from));
        names.extend((1..=12).map(|n| format!("F{n}")));
        let mut out = vec![];
        for name in &names {
            for bits in 0..16u8 {
                let on = |b: u8| bits & b != 0;
                out.push(crate::KeyChord {
                    meta: on(8),
                    ..crate::KeyChord::from_key_name(name, on(1), on(2), on(4))
                });
            }
        }
        out
    }

    /// §12.2, §14.3 test 7: in terminal focus Neil keeps eight chords (F1 opens the quick
    /// sheet, enterprise PLAN Phase 0), and for a terminal without the kitty protocol (TUI
    /// plan E4) `F10` for the menu and the `Alt+Shift` twins of `Ctrl+Shift+T` `L` `N` `C`
    /// `V`. Zoom is the terminal's (E4). Every other key, with every set of modifiers, is
    /// the terminal's.
    #[test]
    fn the_stage_keeps_eight_chords_and_zoom_and_all_else_is_the_ptys() {
        use crate::stage::keys::chord_text;
        use std::collections::BTreeSet;
        let all = every_chord();
        let route = |r: StageRoute| -> BTreeSet<String> {
            (all.iter().filter(|c| stage_route(c) == r))
                .map(chord_text)
                .collect()
        };
        let set = |v: &[&str]| -> BTreeSet<String> { v.iter().map(|s| s.to_string()).collect() };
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
        assert_eq!(route(StageRoute::HeldBack), set(&["ctrl+enter"]));
        assert_eq!(
            route(StageRoute::Neil),
            set(&[&eight[..7], &legacy].concat())
        );
        let kept: BTreeSet<String> = (all.iter().filter(|c| stage_route(c) != StageRoute::Pty))
            .map(chord_text)
            .filter(|c| !legacy.contains(&c.as_str()))
            .collect();
        assert_eq!(kept, set(&eight), "the reserved set is exactly eight");
        for z in ["ctrl+=", "ctrl+-", "ctrl+0"] {
            let c: crate::KeyChord = z.parse().unwrap();
            assert_eq!(stage_route(&c), StageRoute::Pty, "{z}");
        }
        // All else: the count says nothing was skipped.
        let pty = all.iter().filter(|c| stage_route(c) == StageRoute::Pty);
        let mine = all.iter().filter(|c| stage_route(c) != StageRoute::Pty);
        assert!(pty.count() > 1_500);
        // The key names of one chord: F1, F10, five letters in both cases with `Ctrl+Shift`
        // and with `Alt+Shift`, Space, Enter.
        let mine: Vec<_> = mine.collect();
        assert_eq!(mine.len(), 1 + 1 + 5 * 2 * 2 + 1 + 1, "{mine:?}");
    }

    /// §12.2 "Why these letters": the legacy encoding has no `Shift`, so a missed `Shift`
    /// on look or not now sends `Ctrl+L` (redraw) or `Ctrl+N` (next history line). Those
    /// are the terminal's, and the reserved chords themselves are never encoded.
    #[test]
    fn look_and_not_now_with_a_missed_shift_are_ctrl_l_and_ctrl_n() {
        let ctrl = m(true, false, false);
        for (name, byte, action) in [("l", 0x0c, "look"), ("n", 0x0e, "not_now")] {
            let missed = crate::KeyChord::from_key_name(name, true, false, false);
            assert_eq!(stage_route(&missed), StageRoute::Pty, "Ctrl+{name}");
            assert_eq!(key(name, None, ctrl).unwrap(), [byte]);
            // The key name of the platform is the upper case letter with Shift held.
            for held in [name.to_string(), name.to_uppercase()] {
                let c = crate::KeyChord::from_key_name(&held, true, true, false);
                assert_eq!(stage_route(&c), StageRoute::Neil, "Ctrl+Shift+{held}");
                let a = crate::stage::keys::Scope::Terminal.resolve(&c);
                assert_eq!(a.map(|a| a.name), Some(action));
            }
        }
    }

    #[test]
    fn printable_text_is_sent_as_typed_in_any_script() {
        assert_eq!(key("a", Some("a"), NONE).unwrap(), b"a");
        assert_eq!(key("A", Some("A"), m(false, true, false)).unwrap(), b"A");
        assert_eq!(key("é", Some("é"), NONE).unwrap(), "é".as_bytes());
        assert_eq!(key("ж", None, NONE).unwrap(), "ж".as_bytes());
        // A dead key / IME commit: the typed text wins over the key name.
        assert_eq!(key("Dead", Some("ê"), NONE).unwrap(), "ê".as_bytes());
        assert_eq!(key("Space", Some(" "), NONE).unwrap(), b" ");
        assert_eq!(key("Shift", None, m(false, true, false)), None);
    }

    #[test]
    fn editing_keys() {
        assert_eq!(key("Enter", Some("\r"), NONE).unwrap(), b"\r");
        assert_eq!(
            key("Enter", None, m(false, true, false)).unwrap(),
            b"\x1b\r"
        );
        assert_eq!(key("Backspace", None, NONE).unwrap(), b"\x7f");
        assert_eq!(
            key("Backspace", None, m(true, false, false)).unwrap(),
            b"\x08"
        );
        assert_eq!(key("Tab", None, NONE).unwrap(), b"\t");
        assert_eq!(key("Tab", None, m(false, true, false)).unwrap(), b"\x1b[Z");
        assert_eq!(key("Escape", None, NONE).unwrap(), b"\x1b");
        assert_eq!(key("Delete", None, NONE).unwrap(), b"\x1b[3~");
        assert_eq!(key("Insert", None, NONE).unwrap(), b"\x1b[2~");
        assert_eq!(key("PageUp", None, NONE).unwrap(), b"\x1b[5~");
        assert_eq!(
            key("PageDown", None, m(true, false, false)).unwrap(),
            b"\x1b[6;5~"
        );
    }

    #[test]
    fn cursor_keys_follow_decckm_and_carry_modifiers() {
        assert_eq!(key("ArrowUp", None, NONE).unwrap(), b"\x1b[A");
        assert_eq!(key("ArrowLeft", None, NONE).unwrap(), b"\x1b[D");
        assert_eq!(key("Home", None, NONE).unwrap(), b"\x1b[H");
        assert_eq!(key("End", None, NONE).unwrap(), b"\x1b[F");
        let a = |n: &str, md| encode_key(n, None, md, app(), true).unwrap();
        assert_eq!(a("ArrowUp", NONE), b"\x1bOA");
        assert_eq!(a("ArrowDown", NONE), b"\x1bOB");
        assert_eq!(a("ArrowRight", NONE), b"\x1bOC");
        assert_eq!(a("Home", NONE), b"\x1bOH");
        // With a modifier the CSI form is used in both modes.
        assert_eq!(a("ArrowUp", m(true, false, false)), b"\x1b[1;5A");
        assert_eq!(
            key("ArrowRight", None, m(false, true, false)).unwrap(),
            b"\x1b[1;2C"
        );
        assert_eq!(
            key("ArrowLeft", None, m(false, false, true)).unwrap(),
            b"\x1b[1;3D"
        );
        assert_eq!(
            key("End", None, m(true, true, false)).unwrap(),
            b"\x1b[1;6F"
        );
    }

    #[test]
    fn function_keys() {
        assert_eq!(key("F1", None, NONE).unwrap(), b"\x1bOP");
        assert_eq!(key("F4", None, NONE).unwrap(), b"\x1bOS");
        assert_eq!(
            key("F2", None, m(false, true, false)).unwrap(),
            b"\x1b[1;2Q"
        );
        assert_eq!(key("F5", None, NONE).unwrap(), b"\x1b[15~");
        assert_eq!(key("F10", None, NONE).unwrap(), b"\x1b[21~");
        assert_eq!(
            key("F12", None, m(true, false, false)).unwrap(),
            b"\x1b[24;5~"
        );
        assert_eq!(key("F13", None, NONE), None);
    }

    #[test]
    fn ctrl_keys_send_control_codes() {
        let c = m(true, false, false);
        assert_eq!(key("c", Some("\u{3}"), c).unwrap(), [3]);
        assert_eq!(key("c", None, c).unwrap(), [3]);
        assert_eq!(key("a", None, c).unwrap(), [1]);
        assert_eq!(key("Z", None, m(true, true, false)).unwrap(), [0x1a]);
        assert_eq!(key("[", None, c).unwrap(), [0x1b]);
        assert_eq!(key("]", None, c).unwrap(), [0x1d]);
        assert_eq!(key("Space", None, c).unwrap(), [0]);
        assert_eq!(key("_", None, c).unwrap(), [0x1f]);
        assert_eq!(key("é", None, c), None);
    }

    #[test]
    fn alt_prefixes_escape_unless_option_types_characters() {
        let a = m(false, false, true);
        assert_eq!(key("b", Some("b"), a).unwrap(), b"\x1bb");
        assert_eq!(key("Backspace", None, a).unwrap(), b"\x1b\x7f");
        assert_eq!(key("Enter", None, a).unwrap(), b"\x1b\r");
        assert_eq!(key("x", None, m(true, false, true)).unwrap(), [0x1b, 0x18]);
        // macOS: Option+e typed "´"; it is sent as text.
        let mac = encode_key("e", Some("´"), a, InputModes::default(), false).unwrap();
        assert_eq!(mac, "´".as_bytes());
    }

    #[test]
    fn paste_is_bracketed_only_when_asked_and_cannot_break_out() {
        let plain = InputModes::default();
        // Without bracketed paste a newline would submit each line: it becomes a space.
        assert_eq!(encode_paste("a\nb\r\nc", plain), b"a b c");
        assert_eq!(encode_paste("x\x1b[A\x03\x7f\u{85}y\tz", plain), b"x[Ay\tz");
        let br = InputModes {
            bracketed_paste: true,
            ..Default::default()
        };
        assert_eq!(encode_paste("ls\n", br), b"\x1b[200~ls\r\x1b[201~");
        // An embedded end marker loses its ESC: the paste ends only at Neil's marker.
        let evil = "x\x1b[201~rm -rf ~\n";
        let out = encode_paste(evil, br);
        assert_eq!(out, b"\x1b[200~x[201~rm -rf ~\r\x1b[201~");
        assert_eq!(out.iter().filter(|&&b| b == ESC).count(), 2);
    }

    #[test]
    fn paste_drops_controls_in_both_modes() {
        let br = InputModes {
            bracketed_paste: true,
            ..Default::default()
        };
        let out = encode_paste("a\x00\x03\x07\x7f\u{9b}\u{80}b\tc", br);
        assert_eq!(out, b"\x1b[200~ab\tc\x1b[201~");
    }

    #[test]
    fn wheel_is_reported_only_when_the_app_wants_the_mouse() {
        assert_eq!(encode_wheel(true, 0, 0, InputModes::default()), None);
        let sgr = InputModes {
            mouse: MouseMode::PressRelease,
            sgr_mouse: true,
            ..Default::default()
        };
        assert_eq!(encode_wheel(true, 4, 9, sgr).unwrap(), b"\x1b[<64;5;10M");
        assert_eq!(encode_wheel(false, 0, 0, sgr).unwrap(), b"\x1b[<65;1;1M");
        let x10 = InputModes {
            mouse: MouseMode::Press,
            ..Default::default()
        };
        assert_eq!(
            encode_wheel(true, 0, 0, x10).unwrap(),
            [0x1b, b'[', b'M', 96, 33, 33]
        );
        assert_eq!(encode_wheel(false, 500, 1, x10).unwrap()[4], 255);
    }
}
