//! Terminal modes and the hand-over (plan 0.6): enter and leave Neil's modes (alternate
//! screen, raw mode, mouse, bracketed paste, focus events, the kitty keyboard protocol), and
//! suspend Neil while another program owns the terminal (`$EDITOR`, full-screen hand-over).

use ratatui::crossterm::{
    cursor::{Hide, Show},
    event::{
        DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
        EnableFocusChange, EnableMouseCapture,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::Write;

/// The modes Neil turns on, and whether the kitty protocol was confirmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub kitty: bool,
}

/// Writes the escape sequences that turn Neil's modes on (raw mode is separate: it is a
/// termios setting, see [`enter`]).
pub fn write_enter(out: &mut impl Write) -> std::io::Result<()> {
    execute!(
        out,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange,
        Hide
    )
}

/// Writes the sequences that undo [`write_enter`], in reverse order.
pub fn write_leave(out: &mut impl Write, modes: Modes) -> std::io::Result<()> {
    if modes.kitty {
        crate::rt::input::kitty_off(out);
    }
    execute!(
        out,
        Show,
        ratatui::crossterm::cursor::SetCursorStyle::DefaultUserShape,
        DisableFocusChange,
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen
    )
}

/// Raw mode plus every mode; asks for the kitty protocol.
pub fn enter(out: &mut impl Write) -> std::io::Result<Modes> {
    ratatui::crossterm::terminal::enable_raw_mode()?;
    write_enter(out)?;
    Ok(Modes {
        kitty: crate::rt::input::kitty_on(out),
    })
}

/// Undoes [`enter`]. Safe to call twice (the panic hook and the normal exit both may).
pub fn leave(out: &mut impl Write, modes: Modes) {
    let _ = write_leave(out, modes);
    let _ = ratatui::crossterm::terminal::disable_raw_mode();
    let _ = out.flush();
}

/// Leaves the terminal to `f` (the user's editor, a full-screen program) and takes it back:
/// every mode is restored and the next frame repaints everything.
pub fn suspend<R>(
    out: &mut impl Write,
    modes: Modes,
    gate: &crate::rt::wake::ReaderGate,
    f: impl FnOnce() -> R,
) -> std::io::Result<(R, Modes)> {
    gate.pause(true);
    leave(out, modes);
    let r = f();
    let m = enter(out);
    gate.pause(false);
    Ok((r, m?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leave_undoes_every_mode_enter_sets() {
        let mut on = Vec::new();
        write_enter(&mut on).unwrap();
        let mut off = Vec::new();
        write_leave(&mut off, Modes { kitty: true }).unwrap();
        let (on, off) = (
            String::from_utf8(on).unwrap(),
            String::from_utf8(off).unwrap(),
        );
        for (set, reset) in [
            ("\x1b[?1049h", "\x1b[?1049l"),
            ("\x1b[?2004h", "\x1b[?2004l"),
            ("\x1b[?1004h", "\x1b[?1004l"),
            ("\x1b[?1000h", "\x1b[?1000l"),
            ("\x1b[?1006h", "\x1b[?1006l"),
            ("\x1b[?25l", "\x1b[?25h"),
        ] {
            assert!(on.contains(set), "enter lacks {set:?}");
            assert!(off.contains(reset), "leave lacks {reset:?}");
        }
        assert!(off.contains("\x1b[<1u"), "kitty flags popped");
        // the alternate screen is left last: nothing else lands in the user's scrollback
        assert!(off.ends_with("\x1b[?1049l"));
    }
}
