use neil_core::SessionId;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuardError {
    #[error("stale guard: {0}")]
    Stale(String),
    #[error("rejected input: {0}")]
    Invalid(String),
}

/// Snapshot of what the caller believed about a session when it decided to type.
#[derive(Clone, Debug)]
pub struct PtyGuard {
    pub session_id: SessionId,
    pub pid: u32,
    pub state: String,
    pub generation: u64,
    /// Fingerprint of the decision screen the caller saw (None ⇒ no decision seen).
    pub fingerprint: Option<[u8; 32]>,
    pub issued_at: Instant,
}

pub trait GuardSource {
    /// `(pid, rule state, vt generation)` of a live session, `None` if gone.
    fn current(&self, id: &SessionId) -> Option<(u32, String, u64)>;
}

/// Any mismatch, missing session or expired guard ⇒ `Stale`.
pub fn check_guard(
    g: &PtyGuard,
    src: &dyn GuardSource,
    max_age: Duration,
) -> Result<(), GuardError> {
    if g.issued_at.elapsed() > max_age {
        return Err(GuardError::Stale("expired".into()));
    }
    let (pid, state, generation) = src
        .current(&g.session_id)
        .ok_or_else(|| GuardError::Stale("session gone".into()))?;
    if pid != g.pid {
        return Err(GuardError::Stale("pid changed".into()));
    }
    if state != g.state {
        return Err(GuardError::Stale("state changed".into()));
    }
    if generation != g.generation {
        return Err(GuardError::Stale("screen changed".into()));
    }
    Ok(())
}

pub const MAX_LINE: usize = 4096;

/// Invisible format characters that change how a line reads without being seen: soft
/// hyphen, Arabic letter mark, zero-width and direction marks, bidi embeddings / overrides /
/// isolates, word joiner and invisible operators, BOM / zero-width no-break space, tags.
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Free-text line → bytes: no control or invisible format characters, ≤ 4 KiB, single
/// trailing `\r`.
pub fn sanitize_line(s: &str) -> Result<Vec<u8>, GuardError> {
    if s.len() > MAX_LINE {
        return Err(GuardError::Invalid("line too long".into()));
    }
    if s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(GuardError::Invalid("control character".into()));
    }
    if s.chars().any(is_format_char) {
        return Err(GuardError::Invalid("invisible format character".into()));
    }
    let mut v = s.as_bytes().to_vec();
    v.push(b'\r');
    Ok(v)
}

/// Most bytes of a multi-line block ([`sanitize_block`]).
pub const MAX_BLOCK: usize = 16 * 1024;
/// Bracketed paste start / end (xterm). The terminal app takes the bytes between them as one
/// paste: line breaks inside do not submit.
pub const PASTE_START: &[u8] = b"\x1b[200~";
pub const PASTE_END: &[u8] = b"\x1b[201~";

/// Multi-line mode of [`sanitize_line`], for a result returned to a cloud session (gate verb
/// `SendCloud`). Line breaks (`\n`, `\r\n`) and tabs are kept, every other control (ESC included,
/// so the text cannot end the paste early) and invisible format character is refused. ≤
/// [`MAX_BLOCK`] bytes, not blank. Output: bracketed paste of the text, then one `\r`.
pub fn sanitize_block(s: &str) -> Result<Vec<u8>, GuardError> {
    let s = s.replace("\r\n", "\n");
    let s = s.trim_end_matches('\n');
    if s.trim().is_empty() {
        return Err(GuardError::Invalid("empty text".into()));
    }
    if s.len() > MAX_BLOCK {
        return Err(GuardError::Invalid("text too long".into()));
    }
    if s.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t')) || matches!(c, '\u{2028}' | '\u{2029}')
    }) {
        return Err(GuardError::Invalid("control character".into()));
    }
    if s.chars().any(is_format_char) {
        return Err(GuardError::Invalid("invisible format character".into()));
    }
    let mut v = PASTE_START.to_vec();
    v.extend_from_slice(s.as_bytes());
    v.extend_from_slice(PASTE_END);
    v.push(b'\r');
    Ok(v)
}

/// A menu option number that may be typed into a PTY. The only constructor accepts `1..=9`,
/// so an `Answer::Option` can never carry anything but one ASCII digit.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MenuDigit(u8);

impl MenuDigit {
    pub fn new(n: u8) -> Option<Self> {
        (1..=9).contains(&n).then_some(Self(n))
    }
    pub fn get(self) -> u8 {
        self.0
    }
}

/// The closed set of answers that can be typed into a prompt. No variant carries free bytes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Enter,
    /// Pick option `n` of a numbered menu: the digit alone, no Enter (the menu acts on the
    /// digit; an extra Enter could confirm whatever prompt comes next).
    Option(MenuDigit),
}
impl Answer {
    pub fn bytes(&self) -> &'static [u8] {
        const DIGITS: [&[u8]; 9] = [b"1", b"2", b"3", b"4", b"5", b"6", b"7", b"8", b"9"];
        match self {
            Answer::Yes => b"y\r",
            Answer::No => b"n\r",
            Answer::Enter => b"\r",
            Answer::Option(d) => DIGITS[(d.get() - 1) as usize],
        }
    }

    /// Name recorded in the event log and shown in feedback (`Yes`, `Option 2`).
    pub fn name(&self) -> String {
        match self {
            Answer::Yes => "Yes".into(),
            Answer::No => "No".into(),
            Answer::Enter => "Enter".into(),
            Answer::Option(d) => format!("Option {}", d.get()),
        }
    }
}
