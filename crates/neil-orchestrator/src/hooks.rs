//! Claude Code hooks as wake hints (improve PLAN phase 3). A local `claude` gets a
//! per-session settings file whose hooks run `neil hook-event <event>`; that helper sends
//! one datagram here. A datagram never sets a state and never answers anything: with the
//! session's nonce it asks for one read of that session's screen, nothing more.

/// The events the helper may name: the turn ended, a permission prompt is up, the person
/// sent a prompt.
pub const EVENTS: [&str; 3] = ["stop", "permission", "prompt"];
/// Longest datagram accepted.
pub const MAX_DATAGRAM: usize = 256;
const MAGIC: &str = "neil-hook1";

fn word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The helper's one datagram: `neil-hook1 <session id> <nonce> <event>`. `None` when a
/// part is not a plain word or the event is not one of [`EVENTS`].
pub fn datagram(session_id: &str, nonce: &str, event: &str) -> Option<Vec<u8>> {
    (word(session_id) && word(nonce) && EVENTS.contains(&event))
        .then(|| format!("{MAGIC} {session_id} {nonce} {event}").into_bytes())
}

/// (session id, nonce, event) of a well-formed datagram.
pub fn parse(b: &[u8]) -> Option<(&str, &str, &'static str)> {
    if b.len() > MAX_DATAGRAM {
        return None;
    }
    let mut it = std::str::from_utf8(b).ok()?.split(' ');
    let (magic, id, nonce, ev) = (it.next()?, it.next()?, it.next()?, it.next()?);
    let ev = EVENTS.iter().find(|e| **e == ev)?;
    (magic == MAGIC && it.next().is_none() && word(id) && word(nonce)).then_some((id, nonce, ev))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagram_round_trips_and_refuses_anything_else() {
        let d = datagram("0190-ab", "00ff", "stop").unwrap();
        assert_eq!(parse(&d), Some(("0190-ab", "00ff", "stop")));
        assert_eq!(datagram("a b", "00ff", "stop"), None);
        assert_eq!(datagram("a", "", "stop"), None);
        assert_eq!(datagram("a", "b", "idle"), None);
        for bad in [
            &b"neil-hook1 a b stop extra"[..],
            b"neil-hook0 a b stop",
            b"neil-hook1 a b nope",
            b"neil-hook1 a  stop",
            b"neil-hook1 a b stop\n",
            b"\xff\xfe",
            &[b'a'; 300],
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}
