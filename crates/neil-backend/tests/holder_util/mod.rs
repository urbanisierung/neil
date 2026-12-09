//! A holder run in this process (the same `serve` the real one runs), with a `sh` script
//! as the session's program. Demo data only.
#![allow(dead_code)]
use neil_backend::PtySize;
use neil_backend::holder::*;
use neil_core::ids::SessionId;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const NONCE: &str = "0123456789abcdef0123456789abcdef";

pub struct Held {
    pub id: SessionId,
    pub dir: PathBuf,
    pub pid: u32,
    pub ended: mpsc::Receiver<Ended>,
    _tmp: tempfile::TempDir,
}

pub fn uid() -> u32 {
    std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").unwrap())
}

pub fn start(script: &str, opts: ServeOpts, ttl: Duration) -> Held {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("holders");
    let id = SessionId::new();
    let spec = HolderSpec {
        id: id.clone(),
        dir: dir.clone(),
        nonce: NONCE.to_string().into(),
        argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
        env: vec![
            ("PATH".into(), "/usr/bin:/bin".to_string().into()),
            (
                "OUT".into(),
                tmp.path().to_str().unwrap().to_string().into(),
            ),
        ],
        cwd: Some(tmp.path().to_str().unwrap().into()),
        size: PtySize { rows: 24, cols: 80 },
        ttl,
    };
    let (rtx, rrx) = mpsc::channel();
    let (etx, ended) = mpsc::channel();
    std::thread::spawn(move || {
        let e = serve(spec, opts, |r| rtx.send(r).unwrap());
        let _ = etx.send(e);
    });
    let pid = rrx
        .recv_timeout(Duration::from_secs(10))
        .expect("holder ready")
        .expect("program started");
    Held {
        id,
        dir,
        pid,
        ended,
        _tmp: tmp,
    }
}

impl Held {
    /// The session's scratch folder (`$OUT` of the script).
    pub fn out(&self) -> &Path {
        self._tmp.path()
    }
    pub fn connect(
        &self,
        op: u8,
        version: u8,
        nonce: &str,
    ) -> std::io::Result<(UnixStream, Hello)> {
        connect(&self.dir, &self.id, op, version, nonce)
    }
}

/// Output frames of `s` until `needle` shows or `for_` is over. The stream stays usable.
pub fn output_until(s: &mut UnixStream, needle: &str, for_: Duration) -> String {
    let end = Instant::now() + for_;
    let mut acc = String::new();
    while !acc.contains(needle) && Instant::now() < end {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let mut head = [0u8; 5];
        match s.read_exact(&mut head) {
            Ok(()) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => break,
        }
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut p = vec![0u8; u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize];
        if s.read_exact(&mut p).is_err() {
            break;
        }
        if head[0] == F_OUTPUT {
            acc.push_str(&String::from_utf8_lossy(&p));
        }
    }
    acc
}

/// Every byte `s` gives within `for_` (raw, no framing).
pub fn raw_bytes(s: &mut UnixStream, for_: Duration) -> Vec<u8> {
    let end = Instant::now() + for_;
    let mut acc = vec![];
    let mut buf = [0u8; 4096];
    s.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    while Instant::now() < end {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => acc.extend_from_slice(&buf[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    acc
}

pub fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn alive(pid: u32) -> bool {
    // A zombie counts as gone.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| {
            s.rsplit(')')
                .next()
                .map(|r| !r.trim_start().starts_with('Z'))
        })
        .unwrap_or(false)
}
