//! Keys, paste and mouse into a focused terminal (plan 2.2): crossterm events -> the bytes
//! an xterm sends (`neil_ui::termkeys`), and the `Ctrl+g` prefix (02-evaluation E4).
//!
//! TASK 2.2 (to implement). Only this file (and its tests) is in scope.

use neil_vt::InputModes;
use ratatui::crossterm::event::{KeyEvent, MouseEvent};

/// The `Ctrl+g` prefix: armed after `Ctrl+g`, the next key is Neil's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefix {
    pub armed: bool,
}

/// A Neil action reached from terminal focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Leave,
    Menu,
    Look,
    NotNow,
    Copy,
    Paste,
    FullScreen,
    Find,
    PageUp,
    PageDown,
    NextTab,
    PrevTab,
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
    /// A chord Neil keeps in terminal focus: the app's key handler gets it.
    Neil,
    /// Swallowed: held back, an unknown prefix key, a bare modifier.
    Drop,
}

pub fn route(prefix: &mut Prefix, k: &KeyEvent, modes: InputModes) -> Route {
    let _ = (prefix, k, modes);
    todo!("2.2")
}

pub fn paste(text: &str, modes: InputModes) -> Vec<u8> {
    let _ = (text, modes);
    todo!("2.2")
}

/// A mouse event at grid cell (`col`, `row`), 0-based, as the report the application asked
/// for; `None` when it asked for none of this kind (or `Shift` is held: Neil selects).
pub fn mouse(ev: &MouseEvent, col: u16, row: u16, modes: InputModes) -> Option<Vec<u8>> {
    let _ = (ev, col, row, modes);
    todo!("2.2")
}
