//! Answers to the queries a program writes to its terminal (device attributes, cursor
//! position, colours, modes, ...). A program waiting for a reply would otherwise stall or
//! fall back; claude 2.1.335 asks `OSC 11 ; ?`, `CSI > 0 q`, `CSI ? u`, `CSI ? 2026 $ p`,
//! `CSI 16 t` and `CSI ? 1016 $ p` at startup, each followed by DA1 (`CSI c`).
//!
//! [`QueryScanner`] finds the queries in an output stream (split anywhere across feeds,
//! never inside an OSC / DCS / APC / PM / SOS string); [`reply`] answers one from the
//! terminal's state; [`Responder`] does both, keeping its own screen so a cursor position
//! report gives the cursor exactly where the query was written.
use crate::engine::{InputModes, MouseMode, Size, VtEngine};

/// A query the terminal answers (or deliberately leaves unanswered, see [`reply`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    /// `CSI 5 n`: operating status.
    Status,
    /// `CSI 6 n` (`dec`: `CSI ? 6 n`): cursor position.
    CursorPosition { dec: bool },
    /// `CSI c` / `CSI 0 c`: primary device attributes.
    PrimaryDa,
    /// `CSI > c` / `CSI > 0 c`: secondary device attributes.
    SecondaryDa,
    /// `CSI > q` / `CSI > 0 q`: terminal name and version.
    XtVersion,
    /// `OSC 10 ; ?` (foreground) or `OSC 11 ; ?` (background); `st`: ended by `ESC \`
    /// rather than BEL (the reply ends the same way).
    Colour { which: u8, st: bool },
    /// `CSI ? u`: kitty keyboard protocol flags.
    KittyKeyboard,
    /// `CSI ? Pn $ p` (`private`) or `CSI Pn $ p`: is mode `Pn` set?
    Mode { private: bool, mode: u32 },
    /// `CSI Ps t` window report (14, 16, 18, 19, ...).
    Window(u32),
    /// `DCS $ q ... ST`: a setting's value.
    Setting,
}

#[derive(Clone, Debug, Default)]
enum St {
    #[default]
    Ground,
    Esc,
    Csi {
        prefix: Option<u8>,
        params: Vec<u32>,
        cur: Option<u32>,
        inter: Option<u8>,
        bad: bool,
    },
    /// OSC / DCS payload (first bytes only; `over` once longer than kept).
    Osc {
        buf: Vec<u8>,
        over: bool,
    },
    OscEsc {
        buf: Vec<u8>,
        over: bool,
    },
    Dcs {
        buf: Vec<u8>,
        over: bool,
    },
    DcsEsc {
        buf: Vec<u8>,
        over: bool,
    },
    /// SOS / PM / APC payload: skipped.
    Str,
    StrEsc,
}

/// Payload bytes kept of an OSC / DCS string (a query is a few bytes).
const KEEP: usize = 16;
const MAX_PARAMS: usize = 16;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// Finds queries in an output stream; state carries across [`Self::feed`] calls.
#[derive(Clone, Debug, Default)]
pub struct QueryScanner {
    st: St,
}

impl QueryScanner {
    /// Each query completed in `bytes`, with the offset just past its last byte.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<(usize, Query)> {
        let mut out = vec![];
        for (i, &b) in bytes.iter().enumerate() {
            if let Some(q) = self.byte(b) {
                out.push((i + 1, q));
            }
        }
        out
    }

    fn byte(&mut self, b: u8) -> Option<Query> {
        let mut found = None;
        self.st = match std::mem::take(&mut self.st) {
            St::Ground => match b {
                0x1b => St::Esc,
                _ => St::Ground,
            },
            St::Str => match b {
                0x1b => St::StrEsc,
                CAN | SUB => St::Ground,
                _ => St::Str,
            },
            St::Esc => Self::esc(b),
            St::StrEsc => match b {
                b'\\' => St::Ground,
                _ => Self::esc(b),
            },
            St::Csi {
                mut prefix,
                mut params,
                mut cur,
                mut inter,
                mut bad,
            } => match b {
                0x1b => St::Esc,
                CAN | SUB => St::Ground,
                b'0'..=b'9' => {
                    let d = u32::from(b - b'0');
                    cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(d));
                    bad |= inter.is_some();
                    St::Csi {
                        prefix,
                        params,
                        cur,
                        inter,
                        bad,
                    }
                }
                b';' => {
                    params.push(cur.take().unwrap_or(0));
                    bad |= inter.is_some() || params.len() > MAX_PARAMS;
                    if bad {
                        params.clear();
                    }
                    St::Csi {
                        prefix,
                        params,
                        cur,
                        inter,
                        bad,
                    }
                }
                b'<'..=b'?' => {
                    if prefix.is_none() && params.is_empty() && cur.is_none() && inter.is_none() {
                        prefix = Some(b);
                    } else {
                        bad = true;
                    }
                    St::Csi {
                        prefix,
                        params,
                        cur,
                        inter,
                        bad,
                    }
                }
                // `:` sub-parameters: none of the queries has them.
                b':' => St::Csi {
                    prefix,
                    params,
                    cur,
                    inter,
                    bad: true,
                },
                0x20..=0x2f => {
                    bad |= inter.is_some();
                    inter = Some(b);
                    St::Csi {
                        prefix,
                        params,
                        cur,
                        inter,
                        bad,
                    }
                }
                0x40..=0x7e => {
                    if !bad {
                        if let Some(c) = cur {
                            params.push(c);
                        }
                        found = csi(prefix, &params, inter, b);
                    }
                    St::Ground
                }
                // Other controls act in place; the sequence goes on.
                _ => St::Csi {
                    prefix,
                    params,
                    cur,
                    inter,
                    bad,
                },
            },
            St::Osc { mut buf, mut over } => match b {
                0x07 => {
                    found = osc(&buf, over, false);
                    St::Ground
                }
                0x1b => St::OscEsc { buf, over },
                CAN | SUB => St::Ground,
                _ => {
                    keep(&mut buf, &mut over, b);
                    St::Osc { buf, over }
                }
            },
            St::OscEsc { buf, over } => match b {
                b'\\' => {
                    found = osc(&buf, over, true);
                    St::Ground
                }
                // ESC ends the string unfinished and starts a new sequence.
                _ => Self::esc(b),
            },
            St::Dcs { mut buf, mut over } => match b {
                0x1b => St::DcsEsc { buf, over },
                CAN | SUB => St::Ground,
                _ => {
                    keep(&mut buf, &mut over, b);
                    St::Dcs { buf, over }
                }
            },
            St::DcsEsc { buf, over } => match b {
                b'\\' => {
                    if buf.starts_with(b"$q") {
                        found = Some(Query::Setting);
                    }
                    let _ = over;
                    St::Ground
                }
                _ => Self::esc(b),
            },
        };
        found
    }

    /// The state after `ESC b`.
    fn esc(b: u8) -> St {
        match b {
            b'[' => St::Csi {
                prefix: None,
                params: vec![],
                cur: None,
                inter: None,
                bad: false,
            },
            b']' => St::Osc {
                buf: vec![],
                over: false,
            },
            b'P' => St::Dcs {
                buf: vec![],
                over: false,
            },
            b'X' | b'^' | b'_' => St::Str,
            0x1b => St::Esc,
            // ESC + intermediate (charset designation `ESC ( B` and the like) then a final
            // byte: the final byte is printable and harmless in ground state.
            _ => St::Ground,
        }
    }
}

fn keep(buf: &mut Vec<u8>, over: &mut bool, b: u8) {
    if buf.len() < KEEP {
        buf.push(b);
    } else {
        *over = true;
    }
}

fn csi(prefix: Option<u8>, params: &[u32], inter: Option<u8>, fin: u8) -> Option<Query> {
    let zero = matches!(params, [] | [0]);
    Some(match (prefix, inter, fin) {
        (None, None, b'n') if params == [5] => Query::Status,
        (None, None, b'n') if params == [6] => Query::CursorPosition { dec: false },
        (Some(b'?'), None, b'n') if params == [6] => Query::CursorPosition { dec: true },
        (None, None, b'c') if zero => Query::PrimaryDa,
        (Some(b'>'), None, b'c') if zero => Query::SecondaryDa,
        (Some(b'>'), None, b'q') if zero => Query::XtVersion,
        (Some(b'?'), None, b'u') if params.is_empty() => Query::KittyKeyboard,
        (None | Some(b'?'), Some(b'$'), b'p') => match params {
            [mode] => Query::Mode {
                private: prefix.is_some(),
                mode: *mode,
            },
            _ => return None,
        },
        (None, None, b't') => match params {
            [n, ..] => Query::Window(*n),
            _ => return None,
        },
        _ => return None,
    })
}

fn osc(buf: &[u8], over: bool, st: bool) -> Option<Query> {
    match (over, buf) {
        (false, b"10;?") => Some(Query::Colour { which: 10, st }),
        (false, b"11;?") => Some(Query::Colour { which: 11, st }),
        _ => None,
    }
}

/// What the replies are made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyState {
    /// 0-based (row, col).
    pub cursor: (u16, u16),
    pub size: Size,
    pub modes: InputModes,
    pub cursor_visible: bool,
    /// The alternate screen is shown; `None` when the engine cannot tell.
    pub alt_screen: Option<bool>,
    /// A synchronized update (`DECSET 2026`) is open; `None` when the engine does not track
    /// it.
    pub synced: Option<bool>,
}

impl ReplyState {
    /// From any engine (the alternate screen is then unknown).
    pub fn of(vt: &dyn VtEngine) -> Self {
        Self {
            cursor: vt.cursor(),
            size: vt.size(),
            modes: vt.input_modes(),
            cursor_visible: vt.cursor_visible(),
            alt_screen: None,
            synced: vt.synced_update(),
        }
    }
}

/// Default foreground and background reported for `OSC 10` / `OSC 11` (dark theme).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            fg: (0xd8, 0xd8, 0xd8),
            bg: (0x1e, 0x1e, 0x1e),
        }
    }
}

/// Primary device attributes: a VT220-class terminal with ANSI colour, nothing more
/// (no sixel, no locator, no rectangular editing).
pub const PRIMARY_DA: &[u8] = b"\x1b[?62;22c";

/// The answer to `q`, or `None` when the honest answer is none: the kitty keyboard
/// protocol and pixel sizes are not supported, so those queries go unanswered (the program
/// learns it from the DA1 reply it asks for after them), as do window reports other than
/// the text area / screen size in characters.
pub fn reply(q: Query, s: &ReplyState, palette: &Palette) -> Option<Vec<u8>> {
    Some(match q {
        Query::Status => b"\x1b[0n".to_vec(),
        Query::CursorPosition { dec } => {
            let (r, c) = s.cursor;
            let (r, c) = (u32::from(r) + 1, u32::from(c) + 1);
            if dec {
                format!("\x1b[?{r};{c}R").into_bytes()
            } else {
                format!("\x1b[{r};{c}R").into_bytes()
            }
        }
        Query::PrimaryDa => PRIMARY_DA.to_vec(),
        Query::SecondaryDa => b"\x1b[>0;0;0c".to_vec(),
        Query::XtVersion => {
            format!("\x1bP>|neil({})\x1b\\", env!("CARGO_PKG_VERSION")).into_bytes()
        }
        Query::Colour { which, st } => {
            let (r, g, b) = if which == 10 { palette.fg } else { palette.bg };
            let end = if st { "\x1b\\" } else { "\x07" };
            format!("\x1b]{which};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}")
                .into_bytes()
        }
        Query::KittyKeyboard => return None,
        Query::Mode { private, mode } => {
            // 0 not recognised, 1 set, 2 reset
            let v = match private.then(|| private_mode(s, mode)).flatten() {
                Some(true) => 1,
                Some(false) => 2,
                None => 0,
            };
            let q = if private { "?" } else { "" };
            format!("\x1b[{q}{mode};{v}$y").into_bytes()
        }
        Query::Window(n @ (18 | 19)) => {
            let Size { rows, cols } = s.size;
            format!("\x1b[{};{rows};{cols}t", n - 10).into_bytes()
        }
        Query::Window(_) => return None,
        // Every setting is reported invalid: none is read back.
        Query::Setting => b"\x1bP0$r\x1b\\".to_vec(),
    })
}

/// The state of a private mode neil-vt implements; `None` for one it does not (among
/// them 1004 focus events, 1016 pixel mouse). 2026 (synchronized output) is implemented
/// where the engine tracks it: the GUI holds the paint until the update ends.
fn private_mode(s: &ReplyState, mode: u32) -> Option<bool> {
    let m = &s.modes;
    Some(match mode {
        1 => m.app_cursor,
        25 => s.cursor_visible,
        9 => m.mouse == MouseMode::Press,
        1000 => m.mouse == MouseMode::PressRelease,
        1002 => m.mouse == MouseMode::ButtonMotion,
        1003 => m.mouse == MouseMode::AnyMotion,
        1006 => m.sgr_mouse,
        2004 => m.bracketed_paste,
        2026 => s.synced?,
        47 | 1047 | 1049 => s.alt_screen?,
        _ => return None,
    })
}

/// Scanner plus a screen of its own: [`Self::feed`] takes a program's output and gives the
/// bytes to write back to it. The screen is advanced up to each query before it is
/// answered, so the cursor reported is where the program left it.
pub struct Responder {
    scan: QueryScanner,
    vt: vt100::Parser,
    /// `DECSET 2026`, which vt100 does not parse.
    modes: crate::modes::ModeTracker,
    palette: Palette,
}

impl Responder {
    pub fn new(size: Size) -> Self {
        let n = |v: u16| std::num::NonZeroU16::new(v.max(1)).unwrap_or(std::num::NonZeroU16::MIN);
        Self {
            scan: QueryScanner::default(),
            // No history: only the live screen's cursor and modes are read.
            vt: vt100::Parser::new(n(size.rows), n(size.cols), 0),
            modes: crate::modes::ModeTracker::default(),
            palette: Palette::default(),
        }
    }

    pub fn resize(&mut self, size: Size) {
        let n = |v: u16| std::num::NonZeroU16::new(v.max(1)).unwrap_or(std::num::NonZeroU16::MIN);
        self.vt.set_size(n(size.rows), n(size.cols));
    }

    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// The replies to every query completed in `bytes`, in order (empty: nothing to write).
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        let mut done = 0;
        for (end, q) in self.scan.feed(bytes) {
            self.vt.process(&bytes[done..end]);
            self.modes.feed(&bytes[done..end]);
            done = end;
            let s = self.vt.screen();
            let (rows, cols) = s.size();
            let st = ReplyState {
                cursor: s.cursor_position(),
                size: Size {
                    rows: rows.get(),
                    cols: cols.get(),
                },
                modes: crate::vt100_engine::modes_of(s),
                cursor_visible: !s.hide_cursor(),
                alt_screen: Some(s.alternate_screen()),
                synced: Some(self.modes.synced_update()),
            };
            if let Some(r) = reply(q, &st, &self.palette) {
                out.extend_from_slice(&r);
            }
        }
        self.vt.process(&bytes[done..]);
        self.modes.feed(&bytes[done..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<Query> {
        let mut s = QueryScanner::default();
        chunks
            .iter()
            .flat_map(|c| s.feed(c).into_iter().map(|(_, q)| q))
            .collect()
    }

    /// Every way of cutting `all` in two gives the same queries as one feed.
    fn every_split(all: &[u8]) -> Vec<Query> {
        let whole = scan(&[all]);
        for i in 0..=all.len() {
            assert_eq!(scan(&[&all[..i], &all[i..]]), whole, "split at {i}");
        }
        let bytes: Vec<&[u8]> = all.chunks(1).collect();
        assert_eq!(scan(&bytes), whole, "byte by byte");
        whole
    }

    #[test]
    fn finds_claude_startup_queries_split_anywhere() {
        let q = every_split(
            b"x\x1b]11;?\x07\x1b[c\x1b[>0q\x1b[?u\x1b[c\x1b[?2026$p\x1b[16t\x1b[?1016$p\x1b[c",
        );
        use Query::*;
        assert_eq!(
            q,
            vec![
                Colour {
                    which: 11,
                    st: false
                },
                PrimaryDa,
                XtVersion,
                KittyKeyboard,
                PrimaryDa,
                Mode {
                    private: true,
                    mode: 2026
                },
                Window(16),
                Mode {
                    private: true,
                    mode: 1016
                },
                PrimaryDa,
            ]
        );
    }

    #[test]
    fn finds_status_position_da2_colours_settings() {
        use Query::*;
        assert_eq!(
            every_split(
                b"\x1b[5n\x1b[6n\x1b[?6n\x1b[>c\x1b[0c\x1b]10;?\x1b\\\x1bP$qm\x1b\\\x1b[4$p\x1b[18t"
            ),
            vec![
                Status,
                CursorPosition { dec: false },
                CursorPosition { dec: true },
                SecondaryDa,
                PrimaryDa,
                Colour { which: 10, st: true },
                Setting,
                Mode {
                    private: false,
                    mode: 4
                },
                Window(18),
            ]
        );
    }

    #[test]
    fn nothing_inside_strings_or_other_sequences() {
        // A string holds no ESC but its terminator (any other ESC ends it, as in every
        // terminal and in the screen engine), so a query "inside" one is query text without
        // its ESC: `[6n`, or the C1 form `0x9b 6 n` that UTF-8 output never means as CSI.
        let q = every_split(
            b"\x1b]0;t [6n [c \xc2\x9b6n\x07\x1b]2;[c\x9bc\x1b\\\x1bP>|[5n[c\x1b\\\
              \x1b_Gm=1;[c\x1b\\\x1b^[c\x1b\\\x1bX[c\x1b\\^[[6n \x9b6n\x1b[1;2c\x1b[?5n\x1b[=c\
              \x1b[6;1n\x1b[38:2:1:2:3m\x1b]11;?;x\x07\x1b]111;?\x07\x1b[5\x18n\x1b[?2026;1$p\
              \x1b(B\x1b#8c",
        );
        assert!(q.is_empty(), "{q:?}");
        // An unfinished OSC is ended by the next ESC: the CSI after it counts.
        assert_eq!(scan(&[b"\x1b]0;unfinished\x1b[c"]), vec![Query::PrimaryDa]);
        // A long OSC (a hyperlink) is skipped whole.
        let long = [b"\x1b]8;;".as_slice(), &[b'a'; 500], b"\x1b\\\x1b[5n"].concat();
        assert_eq!(every_split(&long), vec![Query::Status]);
    }

    fn st() -> ReplyState {
        ReplyState {
            cursor: (4, 6),
            size: Size { rows: 24, cols: 80 },
            modes: InputModes {
                bracketed_paste: true,
                ..InputModes::default()
            },
            cursor_visible: false,
            alt_screen: None,
            synced: Some(false),
        }
    }

    fn r(q: Query) -> Option<String> {
        reply(q, &st(), &Palette::default())
            .map(|b| String::from_utf8(b).unwrap().replace('\x1b', "^["))
    }

    #[test]
    fn replies() {
        use Query::*;
        assert_eq!(r(Status).unwrap(), "^[[0n");
        assert_eq!(r(CursorPosition { dec: false }).unwrap(), "^[[5;7R");
        assert_eq!(r(CursorPosition { dec: true }).unwrap(), "^[[?5;7R");
        assert_eq!(r(PrimaryDa).unwrap(), "^[[?62;22c");
        assert_eq!(r(SecondaryDa).unwrap(), "^[[>0;0;0c");
        assert_eq!(
            r(XtVersion).unwrap(),
            format!("^[P>|neil({})^[\\", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            r(Colour {
                which: 11,
                st: false
            })
            .unwrap(),
            "^[]11;rgb:1e1e/1e1e/1e1e\x07"
        );
        assert_eq!(r(KittyKeyboard), None);
        let m = |private, mode| r(Mode { private, mode }).unwrap();
        assert_eq!(m(true, 2004), "^[[?2004;1$y");
        assert_eq!(m(true, 25), "^[[?25;2$y");
        assert_eq!(m(true, 2026), "^[[?2026;2$y");
        assert_eq!(m(true, 1049), "^[[?1049;0$y");
        assert_eq!(m(false, 2004), "^[[2004;0$y");
        assert_eq!(r(Window(18)).unwrap(), "^[[8;24;80t");
        assert_eq!(r(Window(19)).unwrap(), "^[[9;24;80t");
        assert_eq!(r(Window(14)), None);
        assert_eq!(r(Window(16)), None);
        assert_eq!(r(Setting).unwrap(), "^[P0$r^[\\");
    }

    #[test]
    fn responder_reports_the_cursor_where_the_query_was_written() {
        let mut rs = Responder::new(Size { rows: 24, cols: 80 });
        // the cursor moves on after the query, in the same chunk
        let out = rs.feed(b"\x1b[?1049h\x1b[3;4H\x1b[6n\x1b[10;10Hxx\x1b[?1049$p\x1b[6");
        assert_eq!(out, b"\x1b[3;4R\x1b[?1049;1$y");
        assert_eq!(rs.feed(b"n"), b"\x1b[10;12R");
        rs.resize(Size {
            rows: 30,
            cols: 100,
        });
        assert_eq!(rs.feed(b"\x1b[18t"), b"\x1b[8;30;100t");
        assert!(rs.feed(b"plain text").is_empty());
        // synchronized output: set while a frame is open
        assert_eq!(rs.feed(b"\x1b[?2026h\x1b[?2026$p"), b"\x1b[?2026;1$y");
        assert_eq!(rs.feed(b"\x1b[?2026l\x1b[?2026$p"), b"\x1b[?2026;2$y");
    }

    #[test]
    fn answers_a_real_claude_startup_capture() {
        let mut rs = Responder::new(Size {
            rows: 40,
            cols: 120,
        });
        let raw = include_bytes!("../tests/screens/real-2.1.335/perm_write_120x40.bin");
        let out = String::from_utf8(raw.chunks(97).flat_map(|c| rs.feed(c)).collect()).unwrap();
        let v = env!("CARGO_PKG_VERSION");
        assert_eq!(
            out.replace('\x1b', "^["),
            format!(
                "^[]11;rgb:1e1e/1e1e/1e1e\x07^[[?62;22c^[P>|neil({v})^[\\^[[?62;22c\
                 ^[[?2026;2$y^[[?1016;0$y^[[?62;22c"
            )
        );
    }
}
