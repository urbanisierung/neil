//! "Nothing blocks" for kept sessions (improve PLAN 10.2): a dead, silent or stuck holder
//! costs its caller a bounded time and never a blocked write.
#![cfg(unix)]
use neil_backend::holder::*;
use neil_backend::{BackendError, PtyHost};
use neil_core::ids::SessionId;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

const NONCE: &str = "0123456789abcdef0123456789abcdef";

fn dir_with_key(id: &SessionId) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(key_path(d.path(), id), NONCE).unwrap();
    d
}

#[test]
fn a_dead_holder_socket_fails_at_once() {
    let id = SessionId::new();
    let d = dir_with_key(&id);
    drop(UnixListener::bind(sock_path(d.path(), &id)).unwrap()); // the file stays, nobody listens
    let t = Instant::now();
    assert!(PtyHost::new().attach(&id, d.path()).is_err());
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    // No socket, no key: the same.
    let other = SessionId::new();
    assert!(PtyHost::new().attach(&other, d.path()).is_err());
    assert!(t.elapsed() < Duration::from_millis(500));
}

#[test]
fn a_holder_that_never_answers_costs_a_bounded_wait() {
    let id = SessionId::new();
    let d = dir_with_key(&id);
    let _listening_but_stopped = UnixListener::bind(sock_path(d.path(), &id)).unwrap();
    let t = Instant::now();
    let r = PtyHost::new().attach(&id, d.path());
    assert!(matches!(r, Err(BackendError::Io(_))));
    assert!(
        t.elapsed() < IO_TIMEOUT * 2 + Duration::from_secs(1),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn a_holder_that_stops_reading_never_blocks_a_write() {
    let id = SessionId::new();
    let d = dir_with_key(&id);
    let l = UnixListener::bind(sock_path(d.path(), &id)).unwrap();
    // Says "attached", then never reads again.
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut h = [0u8; HELLO_LEN];
        s.read_exact(&mut h).unwrap();
        let mut r = [0u8; REPLY_LEN];
        (r[0], r[1], r[5], r[7], r[9]) = (VERSION, ST_OK, 1, 24, 80);
        s.write_all(&r).unwrap();
        std::thread::sleep(Duration::from_secs(60));
    });
    let host = PtyHost::new();
    let _s = host.attach(&id, d.path()).unwrap();
    let chunk = vec![b'x'; 256 << 10];
    let (mut worst, mut refused) = (Duration::ZERO, false);
    for _ in 0..64 {
        let t = Instant::now();
        refused |= host.write(&id, &chunk).is_err();
        let _ = host.resize(&id, 30, 100);
        worst = worst.max(t.elapsed());
    }
    assert!(
        worst < Duration::from_millis(250),
        "a write waited {worst:?}"
    );
    assert!(
        refused,
        "16 MB into a holder that does not read must be refused, not queued"
    );
}
