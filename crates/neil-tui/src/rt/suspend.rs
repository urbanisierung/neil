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
    execute!(out, Show)?;
    cascivo_tui::reset_cursor_shape(out)?;
    execute!(
        out,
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
/// every mode is restored and the next frame repaints everything. The hand-over is the kit's
/// [`cascivo_tui::suspend_terminal_with`]: its hooks pause Neil's input reader before the
/// terminal is left and resume it once it is back (also when `f` panics), and it hides the
/// cursor again on re-entry.
pub fn suspend<R>(
    out: &mut impl Write,
    modes: Modes,
    gate: &crate::rt::wake::ReaderGate,
    f: impl FnOnce() -> R,
) -> std::io::Result<(R, Modes)> {
    let opts = cascivo_tui::RunOptions {
        mouse: true,
        paste: true,
        focus_events: true,
        kitty_keyboard: modes.kitty,
        ..Default::default()
    };
    let hooks = cascivo_tui::SuspendHooks::new()
        .before(|| {
            gate.pause(true);
            let _ = out.flush();
        })
        .after(|| gate.pause(false))
        .hide_cursor(true);
    let r = cascivo_tui::suspend_terminal_with(&opts, hooks, f);
    Ok((r, modes))
}

/// What the launcher registers so a view can hand the terminal over (see [`external`]).
struct Hand {
    modes: Modes,
    gate: crate::rt::wake::ReaderGate,
    /// Asks the loop for a full repaint (a resize input), once the terminal is back.
    repaint: Box<dyn Fn() + Send>,
}

static HAND: std::sync::Mutex<Option<Hand>> = std::sync::Mutex::new(None);

/// Registers the live terminal; [`external`] works only after this (and before [`forget`]).
pub fn install(
    modes: Modes,
    gate: crate::rt::wake::ReaderGate,
    repaint: impl Fn() + Send + 'static,
) {
    *HAND.lock().unwrap_or_else(|e| e.into_inner()) = Some(Hand {
        modes,
        gate,
        repaint: Box::new(repaint),
    });
}

/// Unregisters the terminal (before the final [`leave`]).
pub fn forget() {
    *HAND.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Runs `f` with the terminal handed over (the user's `$EDITOR`): modes off, `f`, modes back
/// on, full repaint. Called on the loop thread, which waits; nothing is drawn meanwhile. With
/// no terminal registered (tests, headless) it just runs `f`.
pub fn external<R>(f: impl FnOnce() -> R) -> std::io::Result<R> {
    let mut g = HAND.lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = g.as_mut() else {
        drop(g);
        return Ok(f());
    };
    let (r, m) = suspend(&mut std::io::stdout(), h.modes, &h.gate, f)?;
    h.modes = m;
    (h.repaint)();
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_runs_the_closure_without_a_terminal() {
        assert_eq!(external(|| 7).unwrap(), 7);
    }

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
        assert!(off.contains("\x1b[0 q"), "the user's cursor shape back");
        // the alternate screen is left last: nothing else lands in the user's scrollback
        assert!(off.ends_with("\x1b[?1049l"));
    }
}
