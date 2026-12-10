//! Keys, paste and mouse into a focused terminal (plan 2.2): crossterm events -> the bytes
//! an xterm sends (`neil_ui::termkeys`), and the `Ctrl+g` prefix (02-evaluation E4).
//!
//! TASK 2.2 (to implement). Only this file (and its tests) is in scope.

use neil_ui::KeyChord;
use neil_ui::termkeys::{self, Mods, StageRoute};
use neil_vt::{InputModes, MouseMode};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

/// The `Ctrl+g` prefix: armed after `Ctrl+g`, the next key is Neil's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefix {
    pub armed: bool,
}

/// A Neil action reached from terminal focus (`Ctrl+g` then a key, or a kitty chord).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// `Ctrl+g` `Esc`/`t`, `Ctrl+Shift+T`.
    Leave,
    /// `Ctrl+g` `Space`, `Ctrl+Shift+Space`.
    Menu,
    /// `Ctrl+g` `l`, `Ctrl+Shift+L`.
    Look,
    /// `Ctrl+g` `n`, `Ctrl+Shift+N`.
    NotNow,
    /// `Ctrl+g` `c`, `Ctrl+Shift+C`.
    Copy,
    /// `Ctrl+g` `v`, `Ctrl+Shift+V`.
    Paste,
    /// `Ctrl+g` `z`.
    FullScreen,
    /// `Ctrl+g` `/`.
    Find,
    /// `Ctrl+g` `PageUp` / `PageDown`: scroll the pane's history.
    PageUp,
    PageDown,
    /// `Ctrl+g` `]` / `[`.
    NextTab,
    PrevTab,
    /// `Ctrl+g` `s`.
    NewShell,
}

/// What a key in terminal focus does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Bytes for the PTY.
    Bytes(Vec<u8>),
    /// `Ctrl+g` armed the prefix (nothing written).
    Armed,
    Act(Act),
    /// A chord Neil keeps in terminal focus: the app's key handler gets it (`Ctrl+q`, and
    /// what `termkeys::stage_route` calls Neil's: F1, zoom).
    Neil,
    /// Swallowed: held back (`Ctrl+Enter`), an unknown prefix key, a bare modifier.
    Drop,
}

/// The termkeys key name (W3C style) of a crossterm key, and whether it implies Shift
/// (`BackTab`) or Ctrl (`Null`, a legacy Ctrl+Space).
fn key_name(code: KeyCode) -> Option<(String, bool, bool)> {
    let n = |s: &str| Some((s.to_string(), false, false));
    match code {
        KeyCode::Char(' ') => n("Space"),
        KeyCode::Char(c) => Some((c.to_string(), false, false)),
        KeyCode::Null => Some(("Space".into(), false, true)),
        KeyCode::BackTab => Some(("Tab".into(), true, false)),
        KeyCode::F(f) => Some((format!("F{f}"), false, false)),
        KeyCode::Enter => n("Enter"),
        KeyCode::Esc => n("Escape"),
        KeyCode::Tab => n("Tab"),
        KeyCode::Backspace => n("Backspace"),
        KeyCode::Delete => n("Delete"),
        KeyCode::Insert => n("Insert"),
        KeyCode::Up => n("ArrowUp"),
        KeyCode::Down => n("ArrowDown"),
        KeyCode::Left => n("ArrowLeft"),
        KeyCode::Right => n("ArrowRight"),
        KeyCode::Home => n("Home"),
        KeyCode::End => n("End"),
        KeyCode::PageUp => n("PageUp"),
        KeyCode::PageDown => n("PageDown"),
        _ => None,
    }
}

/// The key after `Ctrl+g` (02-evaluation E4).
fn prefixed(code: KeyCode) -> Route {
    let act = match code {
        KeyCode::Char('g') => return Route::Bytes(vec![0x07]),
        KeyCode::Esc | KeyCode::Char('t') => Act::Leave,
        KeyCode::Char(' ') => Act::Menu,
        KeyCode::Char('l') => Act::Look,
        KeyCode::Char('n') => Act::NotNow,
        KeyCode::Char('c') => Act::Copy,
        KeyCode::Char('v') => Act::Paste,
        KeyCode::Char('z') => Act::FullScreen,
        KeyCode::Char('/') => Act::Find,
        KeyCode::PageUp => Act::PageUp,
        KeyCode::PageDown => Act::PageDown,
        KeyCode::Char(']') => Act::NextTab,
        KeyCode::Char('[') => Act::PrevTab,
        KeyCode::Char('s') => Act::NewShell,
        _ => return Route::Drop,
    };
    Route::Act(act)
}

/// A key press while a terminal has the keyboard. Order: the armed prefix takes the key;
/// `Ctrl+g` arms it; `Ctrl+q` is Neil's; the kitty `Ctrl+Shift` chords are actions;
/// `termkeys::stage_route` keeps its chords (F1, zoom: Neil; `Ctrl+Enter`: dropped); every
/// other key is encoded as an xterm sends it (Alt = `ESC` prefix, `Ctrl+C` = 0x03).
pub fn route(prefix: &mut Prefix, k: &KeyEvent, modes: InputModes) -> Route {
    let km = k.modifiers;
    let (ctrl, shift, alt) = (
        km.contains(KeyModifiers::CONTROL),
        km.contains(KeyModifiers::SHIFT),
        km.contains(KeyModifiers::ALT),
    );
    if std::mem::take(&mut prefix.armed) {
        return prefixed(k.code);
    }
    let lower = match k.code {
        KeyCode::Char(c) => c.to_ascii_lowercase(),
        _ => '\0',
    };
    if ctrl && !shift && !alt && matches!(lower, 'g' | 'q') {
        prefix.armed = lower == 'g';
        return if prefix.armed {
            Route::Armed
        } else {
            Route::Neil
        };
    }
    if ctrl && shift && !alt {
        let act = match lower {
            't' => Some(Act::Leave),
            ' ' => Some(Act::Menu),
            'l' => Some(Act::Look),
            'n' => Some(Act::NotNow),
            'c' => Some(Act::Copy),
            'v' => Some(Act::Paste),
            _ => None,
        };
        if let Some(a) = act {
            return Route::Act(a);
        }
    }
    let Some((name, sh, ct)) = key_name(k.code) else {
        return Route::Drop;
    };
    let m = Mods {
        ctrl: ctrl || ct,
        shift: shift || sh,
        alt,
    };
    match termkeys::stage_route(&KeyChord::from_key_name(&name, m.ctrl, m.shift, m.alt)) {
        StageRoute::Neil => return Route::Neil,
        StageRoute::HeldBack => return Route::Drop,
        StageRoute::Pty => {}
    }
    let text = matches!(k.code, KeyCode::Char(_)).then_some(name.as_str());
    termkeys::encode_key(&name, text, m, modes, true).map_or(Route::Drop, Route::Bytes)
}

/// A paste for the PTY: `termkeys::encode_paste` (controls dropped; bracketed only when the
/// application enabled it, else line ends become spaces).
pub fn paste(text: &str, modes: InputModes) -> Vec<u8> {
    termkeys::encode_paste(text, modes)
}

/// A mouse event at grid cell (`col`, `row`), 0-based, as the report the application asked
/// for; `None` when it asked for none of this kind (or `Shift` is held: Neil selects).
/// SGR (`ESC [<b;x;yM`, `m` for a release) or legacy (`ESC [M` and three bytes, release =
/// button 3); the unmodified wheel equals `termkeys::encode_wheel`.
pub fn mouse(ev: &MouseEvent, col: u16, row: u16, modes: InputModes) -> Option<Vec<u8>> {
    let km = ev.modifiers;
    if km.contains(KeyModifiers::SHIFT) {
        return None;
    }
    // Off < Press < PressRelease < ButtonMotion < AnyMotion.
    let lvl = match modes.mouse {
        MouseMode::Off => return None,
        MouseMode::Press => 1,
        MouseMode::PressRelease => 2,
        MouseMode::ButtonMotion => 3,
        MouseMode::AnyMotion => 4,
    };
    let btn = |b| match b {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    let (need, b, release) = match ev.kind {
        MouseEventKind::Down(b) => (1, btn(b), false),
        MouseEventKind::Up(b) => (2, btn(b), true),
        MouseEventKind::Drag(b) => (3, btn(b) + 32, false),
        MouseEventKind::Moved => (4, 35, false),
        MouseEventKind::ScrollUp => (1, 64, false),
        MouseEventKind::ScrollDown => (1, 65, false),
        MouseEventKind::ScrollLeft => (1, 66, false),
        MouseEventKind::ScrollRight => (1, 67, false),
    };
    if lvl < need {
        return None;
    }
    let b: u16 = b
        + 8 * u16::from(km.contains(KeyModifiers::ALT))
        + 16 * u16::from(km.contains(KeyModifiers::CONTROL));
    let (x, y) = (col.saturating_add(1), row.saturating_add(1));
    if modes.sgr_mouse {
        let end = if release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{b};{x};{y}{end}").into_bytes());
    }
    let b = if release { 3 | (b & !3) } else { b };
    let enc = |v: u16| (v.min(223) + 32) as u8;
    Some(vec![0x1b, b'[', b'M', enc(b), enc(x), enc(y)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_ui::termkeys::encode_wheel;
    use neil_vt::MouseMode;
    use ratatui::crossterm::event::{
        KeyCode as K, KeyModifiers as M, MouseButton as B, MouseEventKind as E,
    };

    const N: M = M::NONE;
    const C: M = M::CONTROL;
    const S: M = M::SHIFT;
    const A: M = M::ALT;

    fn app() -> InputModes {
        InputModes {
            app_cursor: true,
            ..Default::default()
        }
    }
    fn go(code: K, m: M, modes: InputModes) -> Route {
        route(&mut Prefix::default(), &KeyEvent::new(code, m), modes)
    }
    fn bytes(code: K, m: M, modes: InputModes) -> Vec<u8> {
        match go(code, m, modes) {
            Route::Bytes(b) => b,
            r => panic!("{code:?} {m:?}: {r:?}"),
        }
    }

    #[test]
    fn keys_encode_byte_exact_in_normal_and_app_cursor_mode() {
        let n = InputModes::default();
        let cs = C | S;
        #[rustfmt::skip]
        let table: &[(K, M, &[u8], &[u8])] = &[
            (K::Up, N, b"\x1b[A", b"\x1bOA"),
            (K::Down, N, b"\x1b[B", b"\x1bOB"),
            (K::Right, N, b"\x1b[C", b"\x1bOC"),
            (K::Left, N, b"\x1b[D", b"\x1bOD"),
            (K::Up, C, b"\x1b[1;5A", b"\x1b[1;5A"),
            (K::Left, S, b"\x1b[1;2D", b"\x1b[1;2D"),
            (K::Right, A, b"\x1b[1;3C", b"\x1b[1;3C"),
            (K::Down, cs, b"\x1b[1;6B", b"\x1b[1;6B"),
            (K::Home, N, b"\x1b[H", b"\x1bOH"),
            (K::End, N, b"\x1b[F", b"\x1bOF"),
            (K::Home, C, b"\x1b[1;5H", b"\x1b[1;5H"),
            (K::End, S, b"\x1b[1;2F", b"\x1b[1;2F"),
            (K::F(1), S, b"\x1b[1;2P", b"\x1b[1;2P"),
            (K::F(2), N, b"\x1bOQ", b"\x1bOQ"),
            (K::F(3), N, b"\x1bOR", b"\x1bOR"),
            (K::F(4), N, b"\x1bOS", b"\x1bOS"),
            (K::F(4), S, b"\x1b[1;2S", b"\x1b[1;2S"),
            (K::F(5), N, b"\x1b[15~", b"\x1b[15~"),
            (K::F(6), N, b"\x1b[17~", b"\x1b[17~"),
            (K::F(7), N, b"\x1b[18~", b"\x1b[18~"),
            (K::F(8), N, b"\x1b[19~", b"\x1b[19~"),
            (K::F(9), N, b"\x1b[20~", b"\x1b[20~"),
            (K::F(10), N, b"\x1b[21~", b"\x1b[21~"),
            (K::F(11), N, b"\x1b[23~", b"\x1b[23~"),
            (K::F(12), N, b"\x1b[24~", b"\x1b[24~"),
            (K::F(12), C, b"\x1b[24;5~", b"\x1b[24;5~"),
            (K::F(5), A, b"\x1b[15;3~", b"\x1b[15;3~"),
            (K::PageUp, N, b"\x1b[5~", b"\x1b[5~"),
            (K::PageDown, N, b"\x1b[6~", b"\x1b[6~"),
            (K::PageUp, S, b"\x1b[5;2~", b"\x1b[5;2~"),
            (K::PageDown, C, b"\x1b[6;5~", b"\x1b[6;5~"),
            (K::Insert, N, b"\x1b[2~", b"\x1b[2~"),
            (K::Delete, N, b"\x1b[3~", b"\x1b[3~"),
            (K::Delete, C, b"\x1b[3;5~", b"\x1b[3;5~"),
            (K::Insert, S, b"\x1b[2;2~", b"\x1b[2;2~"),
            (K::Delete, A, b"\x1b[3;3~", b"\x1b[3;3~"),
            (K::Enter, N, b"\r", b"\r"),
            (K::Enter, S, b"\x1b\r", b"\x1b\r"),
            (K::Enter, A, b"\x1b\r", b"\x1b\r"),
            (K::Tab, N, b"\t", b"\t"),
            (K::BackTab, S, b"\x1b[Z", b"\x1b[Z"),
            (K::BackTab, N, b"\x1b[Z", b"\x1b[Z"),
            (K::Backspace, N, b"\x7f", b"\x7f"),
            (K::Backspace, C, b"\x08", b"\x08"),
            (K::Backspace, A, b"\x1b\x7f", b"\x1b\x7f"),
            (K::Esc, N, b"\x1b", b"\x1b"),
            (K::Char(' '), N, b" ", b" "),
            (K::Char(' '), C, b"\0", b"\0"),
            (K::Null, N, b"\0", b"\0"),
            (K::Char('c'), C, b"\x03", b"\x03"),
            (K::Char('a'), N, b"a", b"a"),
            (K::Char('A'), S, b"A", b"A"),
            (K::Char('?'), S, b"?", b"?"),
            (K::Char('b'), A, b"\x1bb", b"\x1bb"),
            (K::Char('B'), A | S, b"\x1bB", b"\x1bB"),
            (K::Char('x'), C | A, b"\x1b\x18", b"\x1b\x18"),
            (K::Char('é'), N, "é".as_bytes(), "é".as_bytes()),
            (K::Char('ж'), N, "ж".as_bytes(), "ж".as_bytes()),
            (K::Char('漢'), N, "漢".as_bytes(), "漢".as_bytes()),
        ];
        for &(code, m, norm, ac) in table {
            assert_eq!(bytes(code, m, n), norm, "{code:?} {m:?} normal");
            assert_eq!(bytes(code, m, app()), ac, "{code:?} {m:?} app_cursor");
        }
    }

    #[test]
    fn ctrl_letters_send_control_codes_except_g_and_q() {
        for c in 'a'..='z' {
            let r = go(K::Char(c), C, InputModes::default());
            match c {
                'g' => assert_eq!(r, Route::Armed),
                'q' => assert_eq!(r, Route::Neil, "quit stays reachable"),
                _ => assert_eq!(r, Route::Bytes(vec![c as u8 & 0x1f]), "Ctrl+{c}"),
            }
        }
    }

    #[test]
    fn kitty_chords_are_neils_actions_in_either_letter_case() {
        let cs = C | S;
        for (c, act) in [
            ('t', Act::Leave),
            ('l', Act::Look),
            ('n', Act::NotNow),
            ('c', Act::Copy),
            ('v', Act::Paste),
        ] {
            let d = InputModes::default();
            assert_eq!(go(K::Char(c), cs, d), Route::Act(act), "{c}");
            assert_eq!(go(K::Char(c.to_ascii_uppercase()), cs, d), Route::Act(act));
        }
        let d = InputModes::default();
        assert_eq!(go(K::Char(' '), cs, d), Route::Act(Act::Menu));
        // Ctrl+Enter (kitty only) is held back; F1 is Neil's (stage_route).
        assert_eq!(go(K::Enter, C, d), Route::Drop);
        assert_eq!(go(K::F(1), N, d), Route::Neil);
    }

    #[test]
    fn bare_modifiers_and_unknown_keys_are_dropped() {
        use ratatui::crossterm::event::ModifierKeyCode;
        let d = InputModes::default();
        assert_eq!(
            go(K::Modifier(ModifierKeyCode::LeftShift), S, d),
            Route::Drop
        );
        assert_eq!(go(K::CapsLock, N, d), Route::Drop);
        assert_eq!(go(K::F(13), N, d), Route::Drop);
        assert_eq!(go(K::Char('é'), C, d), Route::Drop);
    }

    fn seq(keys: &[(K, M)]) -> (Vec<Route>, Prefix) {
        let mut p = Prefix::default();
        let r = keys
            .iter()
            .map(|&(c, m)| route(&mut p, &KeyEvent::new(c, m), InputModes::default()))
            .collect();
        (r, p)
    }

    #[test]
    fn prefix_ctrl_g_then_a_key() {
        let g = (K::Char('g'), C);
        let (r, p) = seq(&[g, (K::Char('g'), N)]);
        assert_eq!(r, [Route::Armed, Route::Bytes(vec![0x07])]);
        assert!(!p.armed);
        let (r, p) = seq(&[g, g]);
        assert_eq!(r, [Route::Armed, Route::Bytes(vec![0x07])]);
        assert!(!p.armed);
        let (r, p) = seq(&[g]);
        assert_eq!(r, [Route::Armed]);
        assert!(p.armed);
        // An unknown key is swallowed and disarms: the next key is the terminal's again.
        let (r, p) = seq(&[g, (K::Char('x'), N), (K::Char('x'), N)]);
        assert_eq!(r, [Route::Armed, Route::Drop, Route::Bytes(b"x".to_vec())]);
        assert!(!p.armed);
        for (k, act) in [
            ((K::Esc, N), Act::Leave),
            ((K::Char('t'), N), Act::Leave),
            ((K::Char(' '), N), Act::Menu),
            ((K::Char('l'), N), Act::Look),
            ((K::Char('n'), N), Act::NotNow),
            ((K::Char('c'), N), Act::Copy),
            ((K::Char('v'), N), Act::Paste),
            ((K::Char('z'), N), Act::FullScreen),
            ((K::Char('/'), N), Act::Find),
            ((K::PageUp, N), Act::PageUp),
            ((K::PageDown, N), Act::PageDown),
            ((K::Char(']'), N), Act::NextTab),
            ((K::Char('['), N), Act::PrevTab),
            ((K::Char('s'), N), Act::NewShell),
        ] {
            let (r, p) = seq(&[g, k]);
            assert_eq!(r, [Route::Armed, Route::Act(act)], "{k:?}");
            assert!(!p.armed);
        }
    }

    #[test]
    fn paste_is_bracketed_only_when_asked() {
        let d = InputModes::default();
        assert_eq!(paste("a\nb\r\nc", d), b"a b c");
        let br = InputModes {
            bracketed_paste: true,
            ..Default::default()
        };
        assert_eq!(paste("ls\npwd\n", br), b"\x1b[200~ls\rpwd\r\x1b[201~");
        let out = paste("x\x1b[201~rm -rf ~\n", br);
        assert_eq!(out, b"\x1b[200~x[201~rm -rf ~\r\x1b[201~");
        assert_eq!(paste("x\x1b[201~y", d), b"x[201~y");
    }

    fn ev(kind: E, m: M) -> MouseEvent {
        MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: m,
        }
    }
    fn modes(mouse: MouseMode, sgr_mouse: bool) -> InputModes {
        InputModes {
            mouse,
            sgr_mouse,
            ..Default::default()
        }
    }

    #[test]
    fn mouse_reports_follow_the_mode_the_app_asked_for() {
        use MouseMode::*;
        let kinds = [
            E::Down(B::Left),
            E::Up(B::Left),
            E::Drag(B::Left),
            E::Moved,
            E::ScrollUp,
        ];
        // Which kinds each mode reports.
        for (mode, want) in [
            (Off, [false; 5]),
            (Press, [true, false, false, false, true]),
            (PressRelease, [true, true, false, false, true]),
            (ButtonMotion, [true, true, true, false, true]),
            (AnyMotion, [true; 5]),
        ] {
            for sgr in [false, true] {
                for (k, w) in kinds.iter().zip(want) {
                    let got = mouse(&ev(*k, N), 2, 3, modes(mode, sgr));
                    assert_eq!(got.is_some(), w, "{mode:?} sgr={sgr} {k:?}");
                }
            }
        }
    }

    #[test]
    fn mouse_reports_byte_exact_sgr_and_legacy() {
        let sgr = modes(MouseMode::AnyMotion, true);
        let leg = modes(MouseMode::AnyMotion, false);
        let r = |k, m, md| mouse(&ev(k, m), 4, 9, md).unwrap();
        assert_eq!(r(E::Down(B::Left), N, sgr), b"\x1b[<0;5;10M");
        assert_eq!(r(E::Down(B::Middle), N, sgr), b"\x1b[<1;5;10M");
        assert_eq!(r(E::Down(B::Right), N, sgr), b"\x1b[<2;5;10M");
        assert_eq!(r(E::Up(B::Right), N, sgr), b"\x1b[<2;5;10m");
        assert_eq!(r(E::Drag(B::Left), N, sgr), b"\x1b[<32;5;10M");
        assert_eq!(r(E::Moved, N, sgr), b"\x1b[<35;5;10M");
        assert_eq!(r(E::ScrollUp, N, sgr), b"\x1b[<64;5;10M");
        assert_eq!(r(E::ScrollDown, N, sgr), b"\x1b[<65;5;10M");
        assert_eq!(r(E::Down(B::Left), C, sgr), b"\x1b[<16;5;10M");
        assert_eq!(r(E::Down(B::Left), A, sgr), b"\x1b[<8;5;10M");
        assert_eq!(r(E::Drag(B::Right), C | A, sgr), b"\x1b[<58;5;10M");
        assert_eq!(r(E::Down(B::Left), N, leg), [0x1b, b'[', b'M', 32, 37, 42]);
        assert_eq!(r(E::Up(B::Left), N, leg), [0x1b, b'[', b'M', 35, 37, 42]);
        assert_eq!(
            r(E::Drag(B::Middle), N, leg),
            [0x1b, b'[', b'M', 65, 37, 42]
        );
        assert_eq!(r(E::ScrollDown, N, leg), [0x1b, b'[', b'M', 97, 37, 42]);
        // Far cells clamp at 255 in the legacy form.
        let far = mouse(&ev(E::Down(B::Left), N), 500, 300, leg).unwrap();
        assert_eq!(far[4..], [255, 255]);
        // The wheel matches termkeys::encode_wheel byte for byte.
        for md in [sgr, leg, modes(MouseMode::Press, true)] {
            for (k, up) in [(E::ScrollUp, true), (E::ScrollDown, false)] {
                for (c, row) in [(0, 0), (7, 3), (400, 2)] {
                    let got = mouse(&ev(k, N), c, row, md);
                    assert_eq!(got, encode_wheel(up, c, row, md));
                }
            }
        }
    }

    #[test]
    fn shift_forces_neils_selection() {
        for mode in [MouseMode::Press, MouseMode::AnyMotion] {
            for sgr in [false, true] {
                for k in [
                    E::Down(B::Left),
                    E::Drag(B::Left),
                    E::Up(B::Left),
                    E::ScrollUp,
                ] {
                    assert_eq!(mouse(&ev(k, S), 1, 1, modes(mode, sgr)), None);
                }
            }
        }
    }
}
