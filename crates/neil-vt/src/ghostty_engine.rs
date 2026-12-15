//! libghostty-vt engine (feature `ghostty`, needs Zig 0.15.2).
//!
//! libghostty-vt types are `!Send`, so the `Terminal` lives on a dedicated
//! thread (as the crate docs recommend) and this handle talks to it over
//! channels. After every mutation the worker returns a snapshot, so all reads
//! are served from the cache without crossing threads.
use crate::engine::{Cell, InputModes, Size, VtEngine};
use crate::modes::ModeTracker;
use libghostty_vt::Terminal;
use libghostty_vt::terminal::{Options, Point, PointCoordinate};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

const SCROLLBACK: usize = 10_000;

enum Cmd {
    Feed(Vec<u8>),
    Resize(Size),
}

#[derive(Default)]
struct Snap {
    rows: Vec<String>,
    cursor: (u16, u16),
    title: Option<String>,
}

pub struct GhosttyEngine {
    tx: Sender<Cmd>,
    rx: Receiver<Snap>,
    snap: Snap,
    size: Size,
    gen_: u64,
    /// Input modes read off the output stream (the snapshot carries none).
    modes: ModeTracker,
}

fn row_text(t: &Terminal<'_, '_>, row: u16, cols: u16) -> String {
    let mut s = String::new();
    let mut buf = ['\0'; 16];
    for x in 0..cols {
        let p = Point::Active(PointCoordinate {
            x,
            y: u32::from(row),
        });
        let n = t
            .grid_ref(p)
            .and_then(|g| g.graphemes(&mut buf))
            .unwrap_or(0);
        if n == 0 {
            s.push(' ');
        } else {
            s.extend(&buf[..n]);
        }
    }
    s.trim_end().to_string()
}

fn snapshot(t: &Terminal<'_, '_>, size: Size) -> Snap {
    Snap {
        rows: (0..size.rows).map(|r| row_text(t, r, size.cols)).collect(),
        cursor: (t.cursor_y().unwrap_or(0), t.cursor_x().unwrap_or(0)),
        title: t.title().ok().filter(|s| !s.is_empty()).map(str::to_string),
    }
}

fn worker(mut size: Size, cmds: Receiver<Cmd>, out: Sender<Snap>) {
    let Ok(mut t) = Terminal::new(Options {
        cols: size.cols,
        rows: size.rows,
        max_scrollback: SCROLLBACK,
    }) else {
        return; // handle sees a closed channel and serves an empty screen
    };
    for c in cmds {
        match c {
            Cmd::Feed(b) => t.vt_write(&b),
            Cmd::Resize(s) => {
                if t.resize(s.cols, s.rows, 0, 0).is_ok() {
                    size = s;
                }
            }
        }
        if out.send(snapshot(&t, size)).is_err() {
            return;
        }
    }
}

impl GhosttyEngine {
    pub fn new(size: Size) -> Self {
        let (tx, crx) = channel();
        let (stx, rx) = channel();
        thread::Builder::new()
            .name("neil-ghostty".into())
            .spawn(move || worker(size, crx, stx))
            .expect("spawn ghostty thread");
        Self {
            tx,
            rx,
            snap: Snap::default(),
            size,
            gen_: 0,
            modes: ModeTracker::default(),
        }
    }

    fn apply(&mut self, c: Cmd) {
        if self.tx.send(c).is_err() {
            return;
        }
        if let Ok(s) = self.rx.recv() {
            if s.rows != self.snap.rows
                || s.cursor != self.snap.cursor
                || s.title != self.snap.title
            {
                self.gen_ += 1;
            }
            self.snap = s;
        }
    }
}

impl VtEngine for GhosttyEngine {
    fn feed(&mut self, bytes: &[u8]) {
        self.modes.feed(bytes);
        self.apply(Cmd::Feed(bytes.to_vec()));
    }
    fn resize(&mut self, size: Size) {
        self.apply(Cmd::Resize(size));
        self.size = size;
    }
    fn size(&self) -> Size {
        self.size
    }
    fn cursor(&self) -> (u16, u16) {
        self.snap.cursor
    }
    fn cell(&self, _row: u16, _col: u16) -> Option<Cell> {
        None // styled cells: v0.4 (use the render-state API)
    }
    fn row_text(&self, row: u16) -> String {
        self.snap
            .rows
            .get(usize::from(row))
            .cloned()
            .unwrap_or_default()
    }
    fn screen_text(&self) -> String {
        self.snap.rows.join("\n").trim_end().to_string()
    }
    fn title(&self) -> Option<String> {
        self.snap.title.clone()
    }
    fn generation(&self) -> u64 {
        self.gen_
    }
    fn input_modes(&self) -> InputModes {
        self.modes.modes()
    }
    fn alt_screen(&self) -> Option<bool> {
        Some(self.modes.alt_screen())
    }
    fn synced_update(&self) -> Option<bool> {
        Some(self.modes.synced_update())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feeds_text_and_title() {
        let mut e = GhosttyEngine::new(Size { cols: 20, rows: 3 });
        e.feed(b"\x1b]2;hi\x07hello\r\nworld");
        assert_eq!(e.row_text(0), "hello");
        assert_eq!(e.screen_text(), "hello\nworld");
        assert_eq!(e.title().as_deref(), Some("hi"));
        assert_eq!(e.cursor(), (1, 5));
        assert!(e.generation() > 0);
    }
}
