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

/// Free-text line → bytes: no control characters, ≤ 4 KiB, single trailing `\r`.
pub fn sanitize_line(s: &str) -> Result<Vec<u8>, GuardError> {
    if s.len() > MAX_LINE {
        return Err(GuardError::Invalid("line too long".into()));
    }
    if s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(GuardError::Invalid("control character".into()));
    }
    let mut v = s.as_bytes().to_vec();
    v.push(b'\r');
    Ok(v)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Enter,
}
impl Answer {
    pub fn bytes(&self) -> &'static [u8] {
        match self {
            Answer::Yes => b"y\r",
            Answer::No => b"n\r",
            Answer::Enter => b"\r",
        }
    }
}
