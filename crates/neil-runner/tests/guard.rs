use neil_core::SessionId;
use neil_runner::*;
use std::time::{Duration, Instant};

struct Src(Option<(SessionId, u32, String, u64)>);
impl GuardSource for Src {
    fn current(&self, id: &SessionId) -> Option<(u32, String, u64)> {
        self.0
            .as_ref()
            .filter(|(s, ..)| s == id)
            .map(|(_, p, st, g)| (*p, st.clone(), *g))
    }
}

fn guard(id: &SessionId) -> PtyGuard {
    PtyGuard {
        session_id: id.clone(),
        pid: 42,
        state: "needs_me".into(),
        generation: 9,
        fingerprint: None,
        issued_at: Instant::now(),
    }
}
const MAX: Duration = Duration::from_secs(30);

#[test]
fn fresh_guard_passes_and_each_mismatch_is_stale() {
    let id = SessionId::new();
    let ok = Src(Some((id.clone(), 42, "needs_me".into(), 9)));
    check_guard(&guard(&id), &ok, MAX).unwrap();
    for src in [
        Src(None),
        Src(Some((SessionId::new(), 42, "needs_me".into(), 9))),
        Src(Some((id.clone(), 43, "needs_me".into(), 9))),
        Src(Some((id.clone(), 42, "working".into(), 9))),
        Src(Some((id.clone(), 42, "needs_me".into(), 10))),
    ] {
        assert!(matches!(
            check_guard(&guard(&id), &src, MAX),
            Err(GuardError::Stale(_))
        ));
    }
}

#[test]
fn expired_guard_is_stale() {
    let id = SessionId::new();
    let ok = Src(Some((id.clone(), 42, "needs_me".into(), 9)));
    let mut g = guard(&id);
    g.issued_at = Instant::now() - Duration::from_secs(31);
    assert!(matches!(
        check_guard(&g, &ok, MAX),
        Err(GuardError::Stale(_))
    ));
}

#[test]
fn sanitize_line_rules() {
    assert_eq!(sanitize_line("yes please").unwrap(), b"yes please\r");
    assert_eq!(sanitize_line("").unwrap(), b"\r");
    for bad in [
        "a\x1b[2J",
        "\x03",
        "\x04",
        "a\nb",
        "a\rb",
        "\t",
        "\x7f",
        "a\u{9b}b",
        "a\u{2028}",
    ] {
        assert!(
            matches!(sanitize_line(bad), Err(GuardError::Invalid(_))),
            "{bad:?}"
        );
    }
    assert!(sanitize_line(&"a".repeat(4096)).is_ok());
    assert!(sanitize_line(&"a".repeat(4097)).is_err());
}

#[test]
fn answer_bytes() {
    assert_eq!(Answer::Yes.bytes(), b"y\r");
    assert_eq!(Answer::No.bytes(), b"n\r");
    assert_eq!(Answer::Enter.bytes(), b"\r");
}
