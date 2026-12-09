//! Protocol skew (improve PLAN 10.1): a Neil of another version attaches read-only and can
//! still stop the holder; it never types into the session.
#![cfg(target_os = "linux")]
mod holder_util;
use holder_util::*;
use neil_backend::holder::*;
use std::io::Write;
use std::time::Duration;

const SCRIPT: &str = "echo demo-ready; while read -r l; do eval \"$l\"; done";
const TTL: Duration = Duration::from_secs(3600);

fn skewed(holder_version: u8, client_version: u8) {
    let opts = ServeOpts {
        version: holder_version,
        ..Default::default()
    };
    let h = start(SCRIPT, opts, TTL);
    let (mut s, hi) = h.connect(OP_ATTACH, client_version, NONCE).unwrap();
    assert_eq!(hi.status, ST_READ_ONLY, "resume instead");
    assert_eq!((hi.version, hi.pid), (holder_version, h.pid));
    assert!(output_until(&mut s, "demo-ready", Duration::from_secs(10)).contains("demo-ready"));
    s.write_all(&frame(F_INPUT, b"touch $OUT/typed\n")).unwrap();
    s.write_all(&frame(F_RESIZE, &[0, 10, 0, 10])).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!h.out().join("typed").exists(), "a read-only attach typed");
    let (_, info) = h.connect(OP_INFO, client_version, NONCE).unwrap();
    assert_eq!(
        (info.size.rows, info.size.cols),
        (24, 80),
        "a read-only attach resized"
    );
    // Stop keeps working across versions: the old program can be closed, then resumed.
    let (_, st) = h.connect(OP_STOP, client_version, NONCE).unwrap();
    assert_eq!(st.status, ST_OK);
    assert_eq!(
        h.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::Stopped
    );
    wait_for("program gone", || !alive(h.pid));
}

#[test]
fn an_older_neil_attaches_read_only_and_can_stop() {
    skewed(VERSION + 1, VERSION);
}

#[test]
fn a_newer_neil_attaches_read_only_and_can_stop() {
    skewed(VERSION, VERSION + 1);
}

#[test]
fn the_same_version_attaches_read_write() {
    let h = start(SCRIPT, ServeOpts::default(), TTL);
    let (mut s, hi) = h.connect(OP_ATTACH, VERSION, NONCE).unwrap();
    assert_eq!(hi.status, ST_OK);
    s.write_all(&frame(F_INPUT, b"touch $OUT/typed\n")).unwrap();
    wait_for("input", || h.out().join("typed").exists());
    s.write_all(&frame(F_RESIZE, &[0, 10, 0, 40])).unwrap();
    wait_for("resize", || {
        let (_, i) = h.connect(OP_INFO, VERSION, NONCE).unwrap();
        (i.size.rows, i.size.cols) == (10, 40)
    });
}
