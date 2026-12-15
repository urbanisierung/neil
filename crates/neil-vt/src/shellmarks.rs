//! Streaming scanner for shell-integration marks (Neil's form of VS Code OSC 633) in the raw
//! PTY output of a manual shell. It runs beside the VT engine and never changes it.
//!
//! Wire form, terminated by BEL or ST (`ESC \`):
//! `ESC ] 633 ; E ; <cmd> ; <nonce>`, `ESC ] 633 ; P ; Cwd=<path> ; <nonce>`,
//! `ESC ] 633 ; D ; <exit> ; <nonce>`. Fields escape `\` as `\\` and any byte as `\xHH`.
//! Records without the session nonce (for example the output of `cat evil.txt`) are dropped.

/// Longest accepted OSC 633 payload; a longer one is dropped and scanning resumes.
pub const MAX_PAYLOAD: usize = 8 * 1024;

const PREFIX: &[u8] = b"633;";

/// One decoded mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    Command(String),
    Cwd(String),
    Done(i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Plain output; looking for ESC.
    Plain,
    /// Saw ESC.
    Esc,
    /// Inside `ESC ]`, matching the `633;` prefix (index of next expected byte).
    Prefix(u8),
    /// Collecting the payload of an OSC 633.
    Payload,
    /// ESC inside the payload (maybe ST).
    PayloadEsc,
    /// Inside another OSC (or an over-long one): skip to its terminator.
    Skip,
    /// ESC inside a skipped OSC.
    SkipEsc,
}

/// Streaming scanner; feed it chunks split anywhere.
pub struct Scanner {
    nonce: Vec<u8>,
    state: State,
    buf: Vec<u8>,
    rejected: u64,
}

impl Scanner {
    pub fn new(nonce: impl Into<String>) -> Self {
        Self {
            nonce: nonce.into().into_bytes(),
            state: State::Plain,
            buf: Vec::new(),
            rejected: 0,
        }
    }

    /// Records with a wrong or missing nonce, or over the size cap, dropped so far.
    pub fn rejected(&self) -> u64 {
        self.rejected
    }

    /// Scan `bytes`, appending complete marks to `out`.
    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<Mark>) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == State::Plain {
                match bytes[i..].iter().position(|&b| b == 0x1b) {
                    Some(p) => {
                        i += p + 1;
                        self.state = State::Esc;
                    }
                    None => return,
                }
                continue;
            }
            let b = bytes[i];
            i += 1;
            self.step(b, out);
        }
    }

    fn step(&mut self, b: u8, out: &mut Vec<Mark>) {
        match self.state {
            State::Plain => {}
            State::Esc => {
                self.state = match b {
                    b']' => State::Prefix(0),
                    0x1b => State::Esc,
                    _ => State::Plain,
                }
            }
            State::Prefix(n) => {
                if b == PREFIX[n as usize] {
                    self.state = if n as usize + 1 == PREFIX.len() {
                        self.buf.clear();
                        State::Payload
                    } else {
                        State::Prefix(n + 1)
                    };
                } else {
                    self.skip_byte(b);
                }
            }
            State::Payload => match b {
                0x07 => self.finish(out),
                0x1b => self.state = State::PayloadEsc,
                _ => {
                    if self.buf.len() >= MAX_PAYLOAD {
                        self.buf.clear();
                        self.rejected += 1;
                        self.state = State::Skip;
                    } else {
                        self.buf.push(b);
                    }
                }
            },
            State::PayloadEsc => {
                if b == b'\\' {
                    self.finish(out);
                } else {
                    // Aborted OSC; the byte follows a fresh ESC.
                    self.buf.clear();
                    self.state = State::Esc;
                    self.step(b, out);
                }
            }
            State::Skip => self.skip_byte(b),
            State::SkipEsc => {
                if b == b'\\' {
                    self.state = State::Plain;
                } else {
                    self.state = State::Esc;
                    self.step(b, out);
                }
            }
        }
    }

    /// One byte of an OSC whose payload is ignored (also the first mismatching prefix byte).
    fn skip_byte(&mut self, b: u8) {
        self.state = match b {
            0x07 => State::Plain,
            0x1b => State::SkipEsc,
            _ => State::Skip,
        };
    }

    fn finish(&mut self, out: &mut Vec<Mark>) {
        self.state = State::Plain;
        let buf = std::mem::take(&mut self.buf);
        match self.parse(&buf) {
            Parsed::Mark(m) => out.push(m),
            Parsed::Ignore => {}
            Parsed::Reject => self.rejected += 1,
        }
        self.buf = buf;
        self.buf.clear();
    }

    fn parse(&self, p: &[u8]) -> Parsed {
        let kind = match p.first() {
            Some(k @ (b'E' | b'P' | b'D')) if p.get(1) == Some(&b';') => *k,
            Some(b'E' | b'P' | b'D') => return Parsed::Reject,
            _ => return Parsed::Ignore,
        };
        let rest = &p[2..];
        let Some(semi) = rest.iter().rposition(|&b| b == b';') else {
            return Parsed::Reject;
        };
        let (field, nonce) = (&rest[..semi], &rest[semi + 1..]);
        if self.nonce.is_empty() || nonce != self.nonce.as_slice() {
            return Parsed::Reject;
        }
        let text = decode(field);
        match kind {
            b'E' => Parsed::Mark(Mark::Command(text)),
            b'P' => match text.strip_prefix("Cwd=") {
                Some(path) => Parsed::Mark(Mark::Cwd(path.to_string())),
                None => Parsed::Ignore,
            },
            _ => match text.trim().parse::<i32>() {
                Ok(n) => Parsed::Mark(Mark::Done(n)),
                Err(_) => Parsed::Reject,
            },
        }
    }
}

enum Parsed {
    Mark(Mark),
    Ignore,
    Reject,
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Undo `\\` and `\xHH`, decode UTF-8 lossily, drop C0 controls except `\n` and `\t`.
fn decode(f: &[u8]) -> String {
    let mut raw = Vec::with_capacity(f.len());
    let mut i = 0;
    while i < f.len() {
        if f[i] == b'\\' {
            if f.get(i + 1) == Some(&b'\\') {
                raw.push(b'\\');
                i += 2;
                continue;
            }
            if f.get(i + 1) == Some(&b'x')
                && let (Some(h), Some(l)) = (
                    f.get(i + 2).copied().and_then(hex),
                    f.get(i + 3).copied().and_then(hex),
                )
            {
                raw.push(h << 4 | l);
                i += 4;
                continue;
            }
        }
        raw.push(f[i]);
        i += 1;
    }
    String::from_utf8_lossy(&raw)
        .chars()
        .filter(|c| !c.is_ascii_control() || *c == '\n' || *c == '\t')
        .collect()
}

/// A finished (or abandoned) command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub cmd: String,
    pub cwd: Option<String>,
    pub ts_start_ms: i64,
    pub ts_end_ms: i64,
    pub exit: Option<i32>,
}

/// Joins marks into records.
#[derive(Default)]
pub struct Assembler {
    cwd: Option<String>,
    /// Command, folder, start time, and whether recording was on when it started.
    pending: Option<(String, Option<String>, i64, bool)>,
}

impl Assembler {
    pub fn on(&mut self, m: Mark, now_ms: i64) -> Option<Record> {
        self.on_recording(m, now_ms, true)
    }

    /// [`Self::on`] with the shell's pause switch: a command is returned only when
    /// recording was on both when it started and when it ended, so a command typed while
    /// paused is not stored after a resume.
    pub fn on_recording(&mut self, m: Mark, now_ms: i64, recording: bool) -> Option<Record> {
        let done = |(cmd, cwd, ts, on): (String, Option<String>, i64, bool), exit| {
            (on && recording).then_some(Record {
                cmd,
                cwd,
                ts_start_ms: ts,
                ts_end_ms: now_ms,
                exit,
            })
        };
        match m {
            Mark::Cwd(c) => {
                self.cwd = Some(c);
                None
            }
            Mark::Command(cmd) => {
                let prev = self.pending.take().and_then(|p| done(p, None));
                let cwd = self.cwd.take();
                if !(cmd.trim().is_empty() || cmd.starts_with(' ')) {
                    self.pending = Some((cmd, cwd, now_ms, recording));
                }
                prev
            }
            Mark::Done(code) => self.pending.take().and_then(|p| done(p, Some(code))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: &str = "n0nce";

    #[test]
    fn a_command_started_or_ended_while_paused_is_not_returned() {
        let mut a = Assembler::default();
        let cmd = |c: &str| Mark::Command(c.into());
        // started paused, resumed before it ended
        assert!(a.on_recording(cmd("mysql -psecret"), 1, false).is_none());
        assert!(a.on_recording(Mark::Done(0), 2, true).is_none());
        // started recording, paused before it ended
        assert!(a.on_recording(cmd("a"), 3, true).is_none());
        assert!(a.on_recording(Mark::Done(0), 4, false).is_none());
        // recording throughout
        a.on_recording(cmd("b"), 5, true);
        assert_eq!(a.on_recording(Mark::Done(1), 6, true).unwrap().cmd, "b");
    }

    fn scan(chunks: &[&[u8]], nonce: &str) -> (Vec<Mark>, u64) {
        let mut s = Scanner::new(nonce);
        let mut out = Vec::new();
        for c in chunks {
            s.feed(c, &mut out);
        }
        (out, s.rejected())
    }

    fn sample() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"prompt$ \x1b[32mgreen\x1b[0m\r\n");
        v.extend_from_slice(b"\x1b]0;title\x07");
        v.extend_from_slice(b"\x1b]633;P;Cwd=/home/u/my\\x3bdir;n0nce\x07");
        v.extend_from_slice(b"\x1b]633;E;echo a\\x3b echo b\\\\ \xc3\xa9;n0nce\x1b\\");
        v.extend_from_slice(b"\x1b]133;A\x07out\r\n");
        v.extend_from_slice(b"\x1b]633;D;3;n0nce\x07$ ");
        v
    }

    fn expected() -> Vec<Mark> {
        vec![
            Mark::Cwd("/home/u/my;dir".into()),
            Mark::Command("echo a; echo b\\ é".into()),
            Mark::Done(3),
        ]
    }

    #[test]
    fn whole_stream() {
        assert_eq!(scan(&[&sample()], N), (expected(), 0));
    }

    #[test]
    fn split_at_every_offset() {
        let s = sample();
        for i in 0..=s.len() {
            let (a, b) = s.split_at(i);
            assert_eq!(scan(&[a, b], N), (expected(), 0), "split {i}");
        }
        let singles: Vec<&[u8]> = s.chunks(1).collect();
        assert_eq!(scan(&singles, N), (expected(), 0));
    }

    #[test]
    fn bel_and_st() {
        let (m, _) = scan(&[b"\x1b]633;D;0;n0nce\x07\x1b]633;D;1;n0nce\x1b\\"], N);
        assert_eq!(m, vec![Mark::Done(0), Mark::Done(1)]);
    }

    #[test]
    fn wrong_nonce_rejected() {
        let (m, r) = scan(&[b"\x1b]633;D;0;bad\x07\x1b]633;D;0;n0nc\x07"], N);
        assert!(m.is_empty());
        assert_eq!(r, 2);
    }

    #[test]
    fn missing_nonce_rejected() {
        let (m, r) = scan(
            &[b"$ cat evil.txt\r\n\x1b]633;E;rm -rf /\x07\x1b]633;D;0\x07"],
            N,
        );
        assert!(m.is_empty());
        assert_eq!(r, 2);
    }

    #[test]
    fn empty_nonce_rejects_all() {
        let (m, r) = scan(&[b"\x1b]633;D;0;\x07"], "");
        assert!(m.is_empty());
        assert_eq!(r, 1);
    }

    #[test]
    fn escapes_decode() {
        let (m, _) = scan(
            &[b"\x1b]633;E;a\\x3bb\\x0ac\\x1bd\\x07e\\\\x41\\xZZ;n0nce\x07"],
            N,
        );
        assert_eq!(m, vec![Mark::Command("a;b\ncde\\x41\\xZZ".into())]);
    }

    #[test]
    fn other_osc_ignored() {
        let (m, r) = scan(&[b"\x1b]0;title\x07\x1b]133;A\x1b\\\x1b]633;A\x07text"], N);
        assert!(m.is_empty());
        assert_eq!(r, 0);
    }

    #[test]
    fn oversize_dropped_then_resumes() {
        let mut s = b"\x1b]633;E;".to_vec();
        s.extend(std::iter::repeat_n(b'a', MAX_PAYLOAD + 10));
        s.extend_from_slice(b";n0nce\x07\x1b]633;D;0;n0nce\x07");
        let mut sc = Scanner::new(N);
        let mut out = Vec::new();
        for c in s.chunks(100) {
            sc.feed(c, &mut out);
            assert!(sc.buf.len() <= MAX_PAYLOAD);
        }
        assert_eq!(out, vec![Mark::Done(0)]);
        assert_eq!(sc.rejected(), 1);
    }

    #[test]
    fn esc_inside_payload_aborts() {
        let (m, _) = scan(&[b"\x1b]633;E;ab\x1b]633;D;2;n0nce\x07"], N);
        assert_eq!(m, vec![Mark::Done(2)]);
    }

    fn asm(ms: &[(Mark, i64)]) -> Vec<Option<Record>> {
        let mut a = Assembler::default();
        ms.iter().map(|(m, t)| a.on(m.clone(), *t)).collect()
    }

    #[test]
    fn assembler_basic() {
        let r = asm(&[
            (Mark::Cwd("/x".into()), 1),
            (Mark::Command("ls".into()), 10),
            (Mark::Done(0), 25),
        ]);
        assert_eq!(r[0], None);
        assert_eq!(r[1], None);
        assert_eq!(
            r[2],
            Some(Record {
                cmd: "ls".into(),
                cwd: Some("/x".into()),
                ts_start_ms: 10,
                ts_end_ms: 25,
                exit: Some(0)
            })
        );
    }

    #[test]
    fn assembler_second_command_emits_first() {
        let r = asm(&[
            (Mark::Command("a".into()), 1),
            (Mark::Command("b".into()), 5),
            (Mark::Done(1), 9),
        ]);
        let first = r[1].clone().unwrap();
        assert_eq!(
            (first.cmd.as_str(), first.exit, first.ts_end_ms),
            ("a", None, 5)
        );
        let second = r[2].clone().unwrap();
        assert_eq!(
            (second.cmd.as_str(), second.cwd, second.exit),
            ("b", None, Some(1))
        );
    }

    #[test]
    fn assembler_done_without_pending() {
        assert_eq!(asm(&[(Mark::Done(0), 1)]), vec![None]);
    }

    #[test]
    fn assembler_skips_blank_and_leading_space() {
        let r = asm(&[
            (Mark::Command("   ".into()), 1),
            (Mark::Done(0), 2),
            (Mark::Command(" secret".into()), 3),
            (Mark::Done(0), 4),
        ]);
        assert!(r.iter().all(Option::is_none));
    }

    #[test]
    fn assembler_cwd_applies_to_next_only() {
        let mut a = Assembler::default();
        a.on(Mark::Cwd("/a".into()), 0);
        a.on(Mark::Command("x".into()), 1);
        a.on(Mark::Done(0), 2);
        a.on(Mark::Command("y".into()), 3);
        assert_eq!(a.on(Mark::Done(0), 4).unwrap().cwd, None);
    }
}
