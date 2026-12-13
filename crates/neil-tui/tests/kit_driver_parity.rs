//! The kit's loop driver (`cascivo_tui::driver`, 0.6.0) against what Neil's loop must do
//! (docs/design/tui/19-loop-handoff.md, step G). The tests that assert a kit GAP are
//! tripwires: when a kit upgrade closes the gap they fail, and moving `rt/loop_.rs` onto the
//! driver is worth another look.
//!
//! This file may name cascivo-tui directly (it is a comparison, not a view).

use cascivo_tui::driver::{DrawCx, Driver, EventCx, Painted, Surface};
use cascivo_tui::prelude::*;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::time::Duration;

/// A surface that records the keys it sees (a terminal pane forwards every key to its PTY).
#[derive(Default)]
struct Pane {
    seen: Vec<KeyEvent>,
}

impl Surface for Pane {
    type Msg = ();
    fn update(&mut self, (): ()) -> Cmd<()> {
        Cmd::none()
    }
    fn render(&mut self, _: Rect, _: &mut Buffer, _: &DrawCx<'_>) -> Painted {
        Painted::default()
    }
    fn event(&mut self, ev: &Event, _: &EventCx<'_>) -> Option<()> {
        if let Event::Key(k) = ev {
            self.seen.push(*k);
        }
        None
    }
}

/// GAP: `Driver::step` quits on `Ctrl+C` before the surface sees it. Neil's terminal pane
/// must send it to the PTY as 0x03 (interrupt the running command), and Neil quits on its own
/// keys only.
#[test]
fn gap_ctrl_c_never_reaches_the_surface() {
    let mut d = Driver::new(Pane::default(), Theme::default(), 10, 2);
    d.start(Duration::ZERO);
    let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    d.draw(buf.area, &mut buf);
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    let out = d.step(Event::Key(ctrl_c), Duration::ZERO);
    assert!(out.quit && d.quit_requested(), "kit still quits on Ctrl+C");
    assert!(d.surface().seen.is_empty(), "kit still hides Ctrl+C");
}
