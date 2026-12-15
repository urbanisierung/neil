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

/// S-19: bidi controls, zero-width and other invisible format characters are refused (they
/// make a line read differently from what is typed).
#[test]
fn sanitize_line_refuses_invisible_format_characters() {
    for c in [
        '\u{00AD}',
        '\u{061C}',
        '\u{200B}',
        '\u{200C}',
        '\u{200D}',
        '\u{200E}',
        '\u{200F}',
        '\u{202A}',
        '\u{202B}',
        '\u{202C}',
        '\u{202D}',
        '\u{202E}',
        '\u{2060}',
        '\u{2061}',
        '\u{2064}',
        '\u{2066}',
        '\u{2067}',
        '\u{2068}',
        '\u{2069}',
        '\u{FEFF}',
        '\u{E0000}',
        '\u{E0001}',
        '\u{E0041}',
        '\u{E007F}',
    ] {
        let line = format!("rm{c}x");
        assert!(
            matches!(sanitize_line(&line), Err(GuardError::Invalid(_))),
            "U+{:04X}",
            c as u32
        );
    }
    // visible non-ASCII text is still fine
    assert!(sanitize_line("héllo wörld — ok ✓ 日本").is_ok());
}

#[test]
fn answer_bytes() {
    assert_eq!(Answer::Yes.bytes(), b"y\r");
    assert_eq!(Answer::No.bytes(), b"n\r");
    assert_eq!(Answer::Enter.bytes(), b"\r");
}

#[test]
fn sanitize_block_rules() {
    let b = sanitize_block("line one\r\n\tline two\n\n").unwrap();
    assert_eq!(b, b"\x1b[200~line one\n\tline two\x1b[201~\r");
    for bad in [
        "",
        " \n ",
        "a\x1b[201~rm -rf /",
        "a\rb",
        "a\u{7}",
        "a\u{202E}b",
        "a\u{2028}b",
    ] {
        assert!(sanitize_block(bad).is_err(), "{bad:?}");
    }
    assert!(sanitize_block(&"x".repeat(MAX_BLOCK + 1)).is_err());
    assert!(sanitize_block(&"x".repeat(MAX_BLOCK)).is_ok());
}
