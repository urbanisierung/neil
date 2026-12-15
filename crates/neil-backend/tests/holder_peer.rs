//! Attach guard of the PTY holder (improve PLAN 10.1, round 4 §2 K2): who may attach, and
//! that nothing but an authorised read-write attach reaches the program's input.
#![cfg(target_os = "linux")]
mod holder_util;
use holder_util::*;
use neil_backend::holder::*;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Prints a line, then runs every input line as a command: input that reaches the program
/// leaves a file behind.
const SCRIPT: &str = "echo demo-ready; while read -r l; do eval \"$l\"; done";
const TTL: Duration = Duration::from_secs(3600);

fn hello_bytes(version: u8, op: u8, nonce: &str) -> Vec<u8> {
    let mut h = MAGIC.to_vec();
    h.extend([version, op]);
    h.extend(nonce.as_bytes());
    h
}

fn touch_frame(name: &str) -> Vec<u8> {
    frame(F_INPUT, format!("touch $OUT/{name}\n").as_bytes())
}

/// Shows the program is alive and takes input from the rightful owner; returns its output.
fn owner_can_type(h: &Held) -> String {
    let (mut s, hi) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    assert_eq!((hi.status, hi.pid), (ST_OK, h.pid));
    let seen = output_until(&mut s, "demo-ready", Duration::from_secs(10));
    s.write_all(&touch_frame("owner")).unwrap();
    wait_for("owner input", || h.out().join("owner").exists());
    seen
}

#[test]
fn another_uid_is_dropped_before_a_byte_even_with_the_nonce() {
    // The holder accepts one uid; this process is not it.
    let opts = ServeOpts {
        uid: uid() + 1,
        ..Default::default()
    };
    let h = start(SCRIPT, opts, TTL);
    let mut s = UnixStream::connect(sock_path(&h.dir, &h.id)).unwrap();
    let _ = s.write_all(&hello_bytes(VERSION, OP_ATTACH, NONCE));
    let _ = s.write_all(&touch_frame("forged"));
    assert!(raw_bytes(&mut s, Duration::from_millis(600)).is_empty());
    // The stop op is refused the same way.
    let mut s = UnixStream::connect(sock_path(&h.dir, &h.id)).unwrap();
    let _ = s.write_all(&hello_bytes(VERSION, OP_STOP, NONCE));
    assert!(raw_bytes(&mut s, Duration::from_millis(600)).is_empty());
    assert!(!h.out().join("forged").exists());
    assert!(alive(h.pid), "a stop from another uid must not stop it");
}

#[test]
fn a_wrong_nonce_gets_no_output_and_types_nothing() {
    let h = start(SCRIPT, ServeOpts::default(), TTL);
    for bad in [
        "ffffffffffffffffffffffffffffffff",
        "0123456789abcdef0123456789abcdeF",
    ] {
        let mut s = UnixStream::connect(sock_path(&h.dir, &h.id)).unwrap();
        s.write_all(&hello_bytes(VERSION, OP_ATTACH, bad)).unwrap();
        let _ = s.write_all(&touch_frame("forged"));
        let got = raw_bytes(&mut s, Duration::from_millis(600));
        assert_eq!(got.len(), REPLY_LEN, "the refusal and nothing else");
        assert_eq!(got[1], ST_REFUSED);
        assert_eq!(&got[2..], &[0u8; REPLY_LEN - 2], "no pid, no size");
        let mut s = UnixStream::connect(sock_path(&h.dir, &h.id)).unwrap();
        s.write_all(&hello_bytes(VERSION, OP_STOP, bad)).unwrap();
        assert_eq!(raw_bytes(&mut s, Duration::from_millis(300))[1], ST_REFUSED);
    }
    // No hello at all, a wrong magic, input frames first: nothing comes back.
    for junk in [
        touch_frame("forged"),
        b"HTTP/1.1 demo demo demo demo demo demo demo demo".to_vec(),
    ] {
        let mut s = UnixStream::connect(sock_path(&h.dir, &h.id)).unwrap();
        let _ = s.write_all(&junk);
        let _ = s.write_all(&[0u8; 64]);
        assert!(raw_bytes(&mut s, Duration::from_millis(300)).is_empty());
    }
    let seen = owner_can_type(&h);
    assert!(seen.contains("demo-ready"));
    assert!(
        !h.out().join("forged").exists(),
        "forged input reached the program"
    );
    assert!(alive(h.pid));
}

#[test]
fn info_is_not_an_input_path() {
    let h = start(SCRIPT, ServeOpts::default(), TTL);
    let (mut s, hi) = h.connect(OP_INFO, VERSION, NONCE).unwrap();
    assert_eq!((hi.status, hi.pid, hi.attached), (ST_OK, h.pid, false));
    let _ = s.write_all(&touch_frame("forged"));
    assert!(
        raw_bytes(&mut s, Duration::from_millis(400)).is_empty(),
        "info gives no output"
    );
    owner_can_type(&h);
    assert!(!h.out().join("forged").exists());
}

#[test]
fn socket_and_dir_are_private_and_the_nonce_is_not_the_programs() {
    let h = start("env; echo demo-ready; sleep 30", ServeOpts::default(), TTL);
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&h.dir), 0o700);
    assert_eq!(mode(&sock_path(&h.dir, &h.id)), 0o600);
    let (mut s, _) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    let env = output_until(&mut s, "demo-ready", Duration::from_secs(10));
    assert!(env.contains("PATH=/usr/bin:/bin"), "{env}");
    assert!(
        !env.contains(NONCE),
        "the nonce is in the program's environment"
    );
    let cmdline = std::fs::read(format!("/proc/{}/cmdline", h.pid)).unwrap();
    assert!(!String::from_utf8_lossy(&cmdline).contains(NONCE));
}

#[test]
fn a_new_attach_replaces_the_old_one_and_the_ring_is_bounded() {
    // 3 MB of output before anyone attaches: the replay is the newest 1 MB at most.
    let h = start(
        "head -c 3000000 /dev/zero | tr '\\0' 'x'; echo; echo demo-end; while read -r l; do eval \"$l\"; done",
        ServeOpts::default(),
        TTL,
    );
    std::thread::sleep(Duration::from_millis(1500));
    let (mut a, _) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    let seen = output_until(&mut a, "demo-end", Duration::from_secs(10));
    assert!(seen.contains("demo-end"));
    assert!(seen.len() <= RING_MAX, "replayed {} bytes", seen.len());
    let (mut b, hi) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    assert_eq!(hi.status, ST_OK);
    assert!(output_until(&mut b, "demo-end", Duration::from_secs(10)).contains("demo-end"));
    // The old connection is closed: what it sends goes nowhere.
    std::thread::sleep(Duration::from_millis(200));
    let _ = a.write_all(&touch_frame("old"));
    b.write_all(&touch_frame("new")).unwrap();
    wait_for("new client input", || h.out().join("new").exists());
    assert!(!h.out().join("old").exists());
}
