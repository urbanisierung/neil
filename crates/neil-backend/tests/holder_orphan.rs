//! No orphans (improve PLAN 10.1): a holder ends with its program, when its socket path is
//! gone, and after its time with nobody attached; it leaves no socket and no key.
#![cfg(target_os = "linux")]
mod holder_util;
use holder_util::*;
use neil_backend::holder::*;
use std::time::Duration;

const FAST: Duration = Duration::from_millis(50);
const LONG: Duration = Duration::from_secs(3600);

fn opts() -> ServeOpts {
    ServeOpts {
        poll: FAST,
        ..Default::default()
    }
}

fn nothing_left(h: &Held) {
    wait_for("program gone", || !alive(h.pid));
    assert!(!sock_path(&h.dir, &h.id).exists());
    assert!(!key_path(&h.dir, &h.id).exists());
    assert!(list(&h.dir).is_empty());
}

#[test]
fn ends_when_the_program_exits_and_reports_the_code() {
    let h = start("echo demo-bye; sleep 0.3; exit 7", opts(), LONG);
    std::fs::write(key_path(&h.dir, &h.id), NONCE).unwrap();
    let (mut s, _) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::ChildExit(Some(7))
    );
    // The attached client got the last output, then the exit frame.
    use std::io::Read;
    let mut all = vec![];
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.read_to_end(&mut all).unwrap();
    assert!(String::from_utf8_lossy(&all).contains("demo-bye"));
    assert_eq!(&all[all.len() - 10..], &[F_EXIT, 0, 0, 0, 5, 1, 0, 0, 0, 7]);
    nothing_left(&h);
}

#[test]
fn ends_and_stops_the_program_when_the_socket_path_is_gone() {
    let h = start("sleep 300 & sleep 300", opts(), LONG);
    assert!(alive(h.pid));
    std::fs::remove_file(sock_path(&h.dir, &h.id)).unwrap();
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::SocketGone
    );
    nothing_left(&h);
}

#[test]
fn ends_when_the_holders_dir_is_deleted() {
    let h = start("sleep 300", opts(), LONG);
    std::fs::remove_dir_all(&h.dir).unwrap();
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::SocketGone
    );
    wait_for("program gone", || !alive(h.pid));
}

#[test]
fn ends_after_its_time_with_nobody_attached() {
    let h = start("sleep 300", opts(), Duration::from_millis(300));
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::Unattached
    );
    nothing_left(&h);
}

#[test]
fn stays_while_attached_and_the_clock_starts_at_detach() {
    let h = start("sleep 300", opts(), Duration::from_millis(400));
    let (s, _) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    assert!(
        h.ended.recv_timeout(Duration::from_millis(1200)).is_err(),
        "ended while attached"
    );
    assert!(alive(h.pid));
    drop(s);
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::Unattached
    );
    nothing_left(&h);
}

#[test]
fn a_stop_ends_the_whole_tree() {
    let h = start("sleep 300 & echo $! > $OUT/bg; wait", opts(), LONG);
    wait_for("background pid", || h.out().join("bg").exists());
    std::thread::sleep(Duration::from_millis(100));
    let bg: u32 = std::fs::read_to_string(h.out().join("bg"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(alive(bg));
    let (_, r) = h.connect(OP_STOP, VERSION, NONCE).unwrap();
    assert_eq!(r.status, ST_OK);
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::Stopped
    );
    wait_for("background gone", || !alive(bg));
    nothing_left(&h);
}

#[test]
fn a_program_that_ends_before_the_first_attach_still_reports() {
    let h = start("echo demo-early; exit 4", opts(), LONG);
    std::thread::sleep(Duration::from_millis(400));
    let (mut s, hi) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    assert_eq!(hi.status, ST_OK);
    use std::io::Read;
    let mut all = vec![];
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.read_to_end(&mut all).unwrap();
    assert!(String::from_utf8_lossy(&all).contains("demo-early"));
    assert_eq!(&all[all.len() - 10..], &[F_EXIT, 0, 0, 0, 5, 1, 0, 0, 0, 4]);
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::ChildExit(Some(4))
    );
    nothing_left(&h);
}
