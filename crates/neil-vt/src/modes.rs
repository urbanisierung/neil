//! Input modes read straight off an output stream, for an engine that cannot report them
//! itself (the ghostty snapshot carries none). Only private-mode `CSI ? Pn h` / `l` and a
//! full reset (`ESC c`) are understood; a sequence may be split across feeds.
use crate::engine::{InputModes, MouseMode};

#[derive(Clone, Debug, Default)]
enum St {
    #[default]
    Ground,
    Esc,
    /// Inside `CSI`: `private` once `?` came first, the finished params, the one being read.
    Csi {
        private: bool,
        params: Vec<u32>,
        cur: Option<u32>,
        bad: bool,
    },
}

/// Longest parameter list kept (a longer one is ignored as a whole).
const MAX_PARAMS: usize = 16;

#[derive(Clone, Debug, Default)]
pub struct ModeTracker {
    st: St,
    modes: InputModes,
    /// The alternate screen is shown (`DECSET 47 / 1047 / 1049`).
    alt: bool,
    /// A synchronized update is open (`DECSET 2026`): the screen is mid-frame.
    sync: bool,
}

impl ModeTracker {
    pub fn modes(&self) -> InputModes {
        self.modes
    }

    /// Whether the application switched to the alternate screen.
    pub fn alt_screen(&self) -> bool {
        self.alt
    }

    /// Whether a synchronized update (`DECSET 2026`) is open: the application is drawing a
    /// frame and has not ended it yet.
    pub fn synced_update(&self) -> bool {
        self.sync
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.byte(b);
        }
    }

    fn byte(&mut self, b: u8) {
        self.st = match std::mem::take(&mut self.st) {
            St::Ground if b == 0x1b => St::Esc,
            St::Ground => St::Ground,
            St::Esc => match b {
                b'[' => St::Csi {
                    private: false,
                    params: vec![],
                    cur: None,
                    bad: false,
                },
                b'c' => {
                    self.modes = InputModes::default();
                    self.alt = false;
                    self.sync = false;
                    St::Ground
                }
                0x1b => St::Esc,
                _ => St::Ground,
            },
            St::Csi {
                mut private,
                mut params,
                mut cur,
                mut bad,
            } => match b {
                b'?' if params.is_empty() && cur.is_none() && !private => {
                    private = true;
                    St::Csi {
                        private,
                        params,
                        cur,
                        bad,
                    }
                }
                b'0'..=b'9' => {
                    let d = u32::from(b - b'0');
                    cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(d));
                    St::Csi {
                        private,
                        params,
                        cur,
                        bad,
                    }
                }
                b';' => {
                    params.push(cur.take().unwrap_or(0));
                    bad |= params.len() > MAX_PARAMS;
                    if bad {
                        params.clear();
                    }
                    St::Csi {
                        private,
                        params,
                        cur,
                        bad,
                    }
                }
                // Final byte: the sequence is complete.
                0x40..=0x7e => {
                    if let Some(c) = cur {
                        params.push(c);
                    }
                    if private && !bad && matches!(b, b'h' | b'l') {
                        for p in params {
                            self.set(p, b == b'h');
                        }
                    }
                    St::Ground
                }
                0x1b => St::Esc,
                // Intermediates and anything else: not a mode change this tracker reads.
                _ => St::Csi {
                    private,
                    params,
                    cur,
                    bad: true,
                },
            },
        };
    }

    fn set(&mut self, mode: u32, on: bool) {
        if matches!(mode, 47 | 1047 | 1049) {
            self.alt = on;
            return;
        }
        if mode == 2026 {
            self.sync = on;
            return;
        }
        let m = &mut self.modes;
        let mouse = match mode {
            1 => {
                m.app_cursor = on;
                return;
            }
            2004 => {
                m.bracketed_paste = on;
                return;
            }
            1006 => {
                m.sgr_mouse = on;
                return;
            }
            9 => MouseMode::Press,
            1000 => MouseMode::PressRelease,
            1002 => MouseMode::ButtonMotion,
            1003 => MouseMode::AnyMotion,
            _ => return,
        };
        if on {
            m.mouse = mouse;
        } else if m.mouse == mouse {
            m.mouse = MouseMode::Off;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synchronized_update_opens_and_ends_across_feeds() {
        let mut t = ModeTracker::default();
        assert!(!t.synced_update());
        t.feed(b"a\x1b[?20");
        t.feed(b"26hframe");
        assert!(t.synced_update());
        t.feed(b"\x1b[?2026l");
        assert!(!t.synced_update());
        t.feed(b"\x1b[?2026h\x1bc");
        assert!(!t.synced_update(), "a reset ends it");
    }

    fn fed(chunks: &[&[u8]]) -> InputModes {
        let mut t = ModeTracker::default();
        for c in chunks {
            t.feed(c);
        }
        t.modes()
    }

    #[test]
    fn reads_private_modes_also_split_across_feeds() {
        let m = fed(&[b"hi\x1b[?1h\x1b[?20", b"04h\x1b[?1000;1006h"]);
        assert!(m.app_cursor && m.bracketed_paste && m.sgr_mouse);
        assert_eq!(m.mouse, MouseMode::PressRelease);
        let m = fed(&[b"\x1b[?1h\x1b[?2004h\x1b[?1000h\x1b[?1l\x1b[?2004l\x1b[?1000l"]);
        assert_eq!(m, InputModes::default());
    }

    #[test]
    fn reads_the_alternate_screen() {
        let mut t = ModeTracker::default();
        assert!(!t.alt_screen());
        t.feed(b"\x1b[?10");
        t.feed(b"49h");
        assert!(t.alt_screen());
        t.feed(b"\x1b[?1049l");
        assert!(!t.alt_screen());
        t.feed(b"\x1b[?47h\x1bc");
        assert!(!t.alt_screen(), "a full reset shows the main screen");
    }

    #[test]
    fn ignores_public_modes_other_resets_and_resets_on_ris() {
        // `CSI 4 h` (insert mode) is not private; `?1003 l` does not end 1000.
        let m = fed(&[b"\x1b[4h\x1b[?1000h\x1b[?1003l"]);
        assert_eq!(m.mouse, MouseMode::PressRelease);
        assert!(!m.app_cursor);
        assert_eq!(fed(&[b"\x1b[?1;2004h\x1bc"]), InputModes::default());
        // An intermediate byte makes it another sequence (DECRQM `CSI ? 1 $ p`).
        assert!(!fed(&[b"\x1b[?1$h"]).app_cursor);
    }
}
