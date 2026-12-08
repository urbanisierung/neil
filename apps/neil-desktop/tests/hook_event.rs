#![cfg(unix)]
//! `neil hook-event <name>` (improve PLAN 3.1): the helper claude's hooks run. One datagram,
//! never blocks, always exit 0, reads only its three variables and the event name.
use std::{
    os::unix::net::UnixDatagram,
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

const ID: &str = "0190aaaa-bbbb-7ccc-8ddd-eeeeeeeeeeee";
const NONCE: &str = "00112233445566778899aabbccddeeff";

fn helper(sock: &Path, ev: &str) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_neil"));
    c.args(["hook-event", ev])
        .env_clear()
        .env("NEIL_SESSION_ID", ID)
        .env("NEIL_HOOK_NONCE", NONCE)
        .env("NEIL_HOOK_SOCK", sock)
        .stdin(Stdio::null());
    c
}

fn quiet_ok(o: &Output) {
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty() && o.stderr.is_empty(), "{o:?}");
}

#[test]
fn hook_event_exits_under_20ms_with_no_listener() {
    let d = tempfile::tempdir().unwrap();
    let mut best = Duration::MAX;
    for _ in 0..20 {
        let t = Instant::now();
        let o = helper(&d.path().join("gone.sock"), "stop")
            .output()
            .unwrap();
        best = best.min(t.elapsed());
        quiet_ok(&o);
    }
    eprintln!("hook-event, no listener: best of 20 = {best:?}");
    assert!(best < Duration::from_millis(20), "{best:?}");
}

#[test]
fn hook_event_sends_one_datagram_and_never_reads_stdin() {
    let d = tempfile::tempdir().unwrap();
    let sock = d.path().join("s");
    let rx = UnixDatagram::bind(&sock).unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // A stdin that never ends: a helper that read its payload would hang here.
    let mut child = helper(&sock, "permission")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let t = Instant::now();
    while child.try_wait().unwrap().is_none() {
        assert!(t.elapsed() < Duration::from_secs(5), "waits for stdin");
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(stdin);
    quiet_ok(&child.wait_with_output().unwrap());
    let mut buf = [0u8; 512];
    let n = rx.recv(&mut buf).unwrap();
    assert_eq!(
        &buf[..n],
        neil_orchestrator::hooks::datagram(ID, NONCE, "permission")
            .unwrap()
            .as_slice()
    );
    rx.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    assert!(rx.recv(&mut buf).is_err(), "one datagram only");
}

#[test]
fn hook_event_always_exits_0_and_sends_nothing_it_should_not() {
    let d = tempfile::tempdir().unwrap();
    let sock = d.path().join("s");
    let rx = UnixDatagram::bind(&sock).unwrap();
    rx.set_nonblocking(true).unwrap();
    // No variables at all (also no HOME: the dispatch is before every other start-up step).
    let mut bare = Command::new(env!("CARGO_BIN_EXE_neil"));
    bare.args(["hook-event", "stop"])
        .env_clear()
        .stdin(Stdio::null());
    quiet_ok(&bare.output().unwrap());
    // Unknown event, no event, a nonce that is not a nonce, extra arguments.
    quiet_ok(&helper(&sock, "rm -rf").output().unwrap());
    quiet_ok(&helper(&sock, "stop").arg("--help").output().unwrap());
    quiet_ok(
        &helper(&sock, "stop")
            .env("NEIL_HOOK_NONCE", "a b\n")
            .output()
            .unwrap(),
    );
    let mut none = helper(&sock, "stop");
    let none = none.env_remove("NEIL_SESSION_ID");
    quiet_ok(&none.output().unwrap());
    let mut buf = [0u8; 512];
    assert!(rx.recv(&mut buf).is_err(), "nothing was sent");
}

#[test]
fn hook_event_spawns_no_shell() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let mark = d.path().join("shell-ran");
    let sh = d.path().join("sh");
    std::fs::write(&sh, format!("#!/bin/sh\necho x > {:?}\n", mark)).unwrap();
    std::fs::set_permissions(&sh, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A GUI-launch environment (minimal PATH, no terminal): the login-shell PATH import
    // would run `$SHELL` here.
    let o = helper(&d.path().join("gone"), "stop")
        .env("PATH", "/usr/bin:/bin")
        .env("SHELL", &sh)
        .env("HOME", d.path())
        .output()
        .unwrap();
    quiet_ok(&o);
    assert!(!mark.exists(), "the login shell was started");
}
