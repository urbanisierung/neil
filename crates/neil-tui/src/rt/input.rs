//! Terminal input → Neil (plan 0.4).
//!
//! - Keys: crossterm's [`KeyEvent`] → the platform-neutral `LogicalKey` / `KeyMods` of
//!   `neil_ui::keymap`, then the one chord builder ([`chord_from_event`]) every front end uses.
//! - The kitty keyboard protocol is asked for at start and used when the terminal confirms;
//!   without it the legacy encodings apply ([`legacy_event`] models what then arrives).
//! - Bracketed paste: capped at [`PASTE_CAP`], control characters (ESC included) stripped.
//! - Focus in/out and resize pass through as [`Input`] values.

use neil_ui::keymap::{
    ChordFocus, ChordOutcome, ChordScope, KeyChord, KeyMods, LogicalKey, Platform, chord_from_event,
};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent};

/// Most bytes one paste delivers (as the GUI and `termkeys` do).
pub const PASTE_CAP: usize = 512 * 1024;

/// One input the loop routes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Key(KeyEvent),
    Mouse(MouseEvent),
    /// Pasted text, already sanitized ([`sanitize_paste`]).
    Paste(String),
    Focus(bool),
    Resize(u16, u16),
}

/// crossterm event → [`Input`]; `None` for key releases (only presses and repeats act).
pub fn from_event(ev: Event) -> Option<Input> {
    Some(match ev {
        Event::Key(k) if k.kind == KeyEventKind::Release => return None,
        Event::Key(k) => Input::Key(k),
        Event::Mouse(m) => Input::Mouse(m),
        Event::Paste(s) => Input::Paste(sanitize_paste(&s)),
        Event::FocusGained => Input::Focus(true),
        Event::FocusLost => Input::Focus(false),
        Event::Resize(w, h) => Input::Resize(w, h),
    })
}

/// Pasted text as Neil keeps it: line ends as `\n`, tabs kept, every other control character
/// (ESC, C0, DEL, C1) dropped, cut at [`PASTE_CAP`] bytes on a character boundary. A paste
/// never carries a terminal escape into a field or a PTY, and never sends by itself.
pub fn sanitize_paste(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(PASTE_CAP));
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let c = match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                '\n'
            }
            '\n' | '\t' => c,
            c if c.is_control() => continue,
            c => c,
        };
        if out.len() + c.len_utf8() > PASTE_CAP {
            break;
        }
        out.push(c);
    }
    out
}

const F_NAMES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// The modifiers of a crossterm key event.
pub fn mods_of(m: KeyModifiers) -> KeyMods {
    KeyMods {
        ctrl: m.contains(KeyModifiers::CONTROL),
        shift: m.contains(KeyModifiers::SHIFT),
        alt: m.contains(KeyModifiers::ALT),
        right_alt: false,
        alt_graph: false,
        meta: m.contains(KeyModifiers::SUPER) || m.contains(KeyModifiers::META),
    }
}

/// The US physical key name (W3C `code`) where crossterm's key implies one: letters and
/// digits. Others are empty (the chord builder then reads the logical key).
fn physical(code: KeyCode) -> String {
    match code {
        KeyCode::Char(c) if c.is_ascii_digit() => format!("Digit{c}"),
        KeyCode::Char(c) if c.is_ascii_alphabetic() => {
            format!("Key{}", c.to_ascii_uppercase())
        }
        _ => String::new(),
    }
}

/// The chord (or text) of a key press in `scope`, by the same rules as the GUI
/// (`neil_ui::keymap::chord_from_event`), on the platform Neil runs on.
pub fn chord_of(ev: &KeyEvent, scope: &dyn ChordScope) -> ChordOutcome {
    chord_on(ev, scope, Platform::current())
}

/// [`chord_of`] for a named platform (tests).
pub fn chord_on(ev: &KeyEvent, scope: &dyn ChordScope, platform: Platform) -> ChordOutcome {
    let mut buf = [0u8; 4];
    let mut mods = mods_of(ev.modifiers);
    let logical = match ev.code {
        KeyCode::Char(c) => LogicalKey::Character(c.encode_utf8(&mut buf)),
        KeyCode::Enter => LogicalKey::Named("Enter"),
        KeyCode::Esc => LogicalKey::Named("Escape"),
        KeyCode::Tab => LogicalKey::Named("Tab"),
        KeyCode::BackTab => {
            mods.shift = true;
            LogicalKey::Named("Tab")
        }
        KeyCode::Backspace => LogicalKey::Named("Backspace"),
        KeyCode::Delete => LogicalKey::Named("Delete"),
        KeyCode::Insert => LogicalKey::Named("Insert"),
        KeyCode::Up => LogicalKey::Named("ArrowUp"),
        KeyCode::Down => LogicalKey::Named("ArrowDown"),
        KeyCode::Left => LogicalKey::Named("ArrowLeft"),
        KeyCode::Right => LogicalKey::Named("ArrowRight"),
        KeyCode::Home => LogicalKey::Named("Home"),
        KeyCode::End => LogicalKey::Named("End"),
        KeyCode::PageUp => LogicalKey::Named("PageUp"),
        KeyCode::PageDown => LogicalKey::Named("PageDown"),
        KeyCode::F(n) => match F_NAMES.get(usize::from(n).wrapping_sub(1)) {
            Some(f) => LogicalKey::Named(f),
            None => LogicalKey::Unidentified,
        },
        // Ctrl+Space in a legacy terminal is NUL; crossterm already reports Char(' ').
        KeyCode::Null => LogicalKey::Character(" "),
        _ => LogicalKey::Unidentified,
    };
    chord_from_event(logical, &physical(ev.code), mods, platform, scope)
}

/// A scope that binds exactly the given chords, with a fixed focus (tests, probes).
pub struct SetScope<'a> {
    pub bound: &'a std::collections::HashSet<KeyChord>,
    pub focus: ChordFocus,
}

impl ChordScope for SetScope<'_> {
    fn is_bound(&self, chord: &KeyChord) -> bool {
        self.bound.contains(chord)
    }
    fn focus(&self) -> ChordFocus {
        self.focus
    }
}

/// How the terminal delivers keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    /// Legacy xterm encodings (no kitty keyboard protocol).
    Legacy,
    /// The kitty keyboard protocol, flag "disambiguate escape codes".
    Kitty,
}

fn key(code: KeyCode, m: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, m)
}

fn named_code(k: &str) -> Option<KeyCode> {
    Some(match k {
        "enter" => KeyCode::Enter,
        "esc" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        f if f.starts_with('f') && f.len() > 1 => KeyCode::F(f[1..].parse().ok()?),
        _ => return None,
    })
}

/// The event crossterm reports when the user presses `chord` on a terminal speaking `proto`;
/// `None` when nothing (or nothing Neil can see) arrives. Legacy rules (xterm defaults, as
/// crossterm decodes them): `Ctrl+letter` is a C0 byte (`Ctrl+I`/`M`/`[` are Tab, Enter,
/// Esc; `Shift` is lost); `Ctrl+Space` is NUL; `Ctrl+\ ] ^ _` (and `/`, `-`) are 0x1C-0x1F;
/// other `Ctrl+symbol` and `Ctrl+digit` arrive as the plain character; `Ctrl`/`Shift` +
/// `Enter`, `Tab`, `Space` lose the modifier; `Alt` is an ESC prefix; cursor and function
/// keys carry modifiers (CSI 1;m); the meta key never arrives.
pub fn deliver(chord: &KeyChord, proto: Proto) -> Option<KeyEvent> {
    use KeyModifiers as M;
    let mut m = M::empty();
    m.set(M::CONTROL, chord.ctrl);
    m.set(M::SHIFT, chord.shift);
    m.set(M::ALT, chord.alt);
    m.set(M::SUPER, chord.meta);
    let one = {
        let mut it = chord.key.chars();
        match (it.next(), it.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    };
    if proto == Proto::Kitty {
        return Some(match (one, named_code(&chord.key)) {
            (_, Some(KeyCode::Tab)) if chord.shift && !chord.ctrl && !chord.alt => {
                key(KeyCode::BackTab, m)
            }
            (_, Some(code)) => key(code, m),
            (Some(c), _) if chord.shift && c.is_alphabetic() => {
                key(KeyCode::Char(c.to_uppercase().next().unwrap_or(c)), m)
            }
            (Some(c), _) => key(KeyCode::Char(c), m),
            _ => return None,
        });
    }
    if chord.meta {
        return None;
    }
    let alt = if chord.alt { M::ALT } else { M::empty() };
    if let Some(code) = named_code(&chord.key) {
        return Some(match code {
            // CSI-encoded keys keep every modifier.
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Delete
            | KeyCode::Insert
            | KeyCode::F(_) => key(code, m),
            KeyCode::Tab if chord.shift => key(KeyCode::BackTab, M::SHIFT | alt),
            // Ctrl+Backspace is ^H on most terminals.
            KeyCode::Backspace if chord.ctrl => key(KeyCode::Char('h'), M::CONTROL | alt),
            // Enter, Tab, Esc, Backspace: one byte, only Alt survives (as an ESC prefix).
            code => key(code, alt),
        });
    }
    let c = one?;
    if chord.ctrl {
        let lower = c.to_ascii_lowercase();
        return Some(match lower {
            'i' => key(KeyCode::Tab, alt),
            'm' => key(KeyCode::Enter, alt),
            '[' => key(KeyCode::Esc, alt),
            'a'..='z' => key(KeyCode::Char(lower), M::CONTROL | alt),
            ' ' | '2' | '@' => key(KeyCode::Char(' '), M::CONTROL | alt),
            '\\' | '4' => key(KeyCode::Char('4'), M::CONTROL | alt),
            ']' | '5' => key(KeyCode::Char('5'), M::CONTROL | alt),
            '^' | '6' => key(KeyCode::Char('6'), M::CONTROL | alt),
            '_' | '/' | '-' | '7' => key(KeyCode::Char('7'), M::CONTROL | alt),
            other => key(KeyCode::Char(other), alt),
        });
    }
    if c == ' ' {
        return Some(key(KeyCode::Char(' '), alt));
    }
    if chord.shift && c.is_alphabetic() {
        let up = c.to_uppercase().next().unwrap_or(c);
        return Some(key(KeyCode::Char(up), M::SHIFT | alt));
    }
    Some(key(KeyCode::Char(c), alt))
}

/// Ask the terminal for the kitty keyboard protocol; true when it confirmed and the flags
/// were pushed (undo with [`kitty_off`]). Only on a real terminal.
pub fn kitty_on(out: &mut impl std::io::Write) -> bool {
    use ratatui::crossterm::event::{KeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
    let ok = matches!(
        ratatui::crossterm::terminal::supports_keyboard_enhancement(),
        Ok(true)
    );
    ok && ratatui::crossterm::execute!(
        out,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )
    .is_ok()
}

/// Pops the flags [`kitty_on`] pushed.
pub fn kitty_off(out: &mut impl std::io::Write) {
    use ratatui::crossterm::event::PopKeyboardEnhancementFlags;
    let _ = ratatui::crossterm::execute!(out, PopKeyboardEnhancementFlags);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn scope(bound: &HashSet<KeyChord>) -> SetScope<'_> {
        SetScope {
            bound,
            focus: ChordFocus::Object,
        }
    }

    #[test]
    fn paste_is_capped_and_cleaned() {
        assert_eq!(
            sanitize_paste("a\x1b[201~b\r\nc\rd\te\x07"),
            "a[201~b\nc\nd\te"
        );
        let big = "é".repeat(PASTE_CAP);
        let s = sanitize_paste(&big);
        assert!(s.len() <= PASTE_CAP && s.len() > PASTE_CAP - 2);
        assert!(s.chars().all(|c| c == 'é'));
        assert_eq!(
            from_event(Event::Paste("x\x1by".into())),
            Some(Input::Paste("xy".into()))
        );
    }

    #[test]
    fn releases_are_dropped_and_focus_passes() {
        let mut k = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        k.kind = KeyEventKind::Release;
        assert_eq!(from_event(Event::Key(k)), None);
        assert_eq!(from_event(Event::FocusLost), Some(Input::Focus(false)));
        assert_eq!(
            from_event(Event::Resize(80, 24)),
            Some(Input::Resize(80, 24))
        );
    }

    #[test]
    fn common_keys_make_their_chords() {
        let all: HashSet<KeyChord> = neil_ui::keymap::default_bindings()
            .iter()
            .filter_map(|(c, _)| c.parse::<KeyChord>().ok())
            .collect();
        let s = scope(&all);
        let ch = |c: KeyCode, m: KeyModifiers| chord_on(&key(c, m), &s, Platform::Linux);
        let want = |t: &str| ChordOutcome::Chord(t.parse::<KeyChord>().unwrap().normalized());
        assert_eq!(ch(KeyCode::Char('j'), KeyModifiers::NONE), want("j"));
        assert_eq!(
            ch(KeyCode::Char('k'), KeyModifiers::CONTROL),
            want("ctrl+k")
        );
        assert_eq!(ch(KeyCode::Enter, KeyModifiers::ALT), want("alt+enter"));
        assert_eq!(ch(KeyCode::Esc, KeyModifiers::NONE), want("esc"));
        assert_eq!(ch(KeyCode::Up, KeyModifiers::ALT), want("alt+up"));
        assert_eq!(ch(KeyCode::BackTab, KeyModifiers::SHIFT), want("shift+tab"));
        assert_eq!(ch(KeyCode::F(1), KeyModifiers::NONE), want("f1"));
        assert_eq!(ch(KeyCode::Char('?'), KeyModifiers::SHIFT), want("?"));
    }
}
