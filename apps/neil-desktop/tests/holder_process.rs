//! The real holder process (`neil pty-holder`, improve PLAN 10.1): it leaves Neil's
//! session, shows nothing in `ps`, and a second host attaches to the same program.
#![cfg(target_os = "linux")]
use neil_backend::{HolderLayer, PtyHost, PtySize, SpawnedSession, holder};
use neil_core::ids::SessionId;
use portable_pty::CommandBuilder;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn layer(dir: &std::path::Path) -> HolderLayer {
    HolderLayer {
        dir: dir.join("holders"),
        exe: env!("CARGO_BIN_EXE_neil").into(),
        ttl: Duration::from_secs(600),
    }
}

fn stat_fields(pid: u32) -> Option<Vec<String>> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // after "pid (comm) ": state ppid pgrp session ...
    Some(
        s.rsplit(')')
            .next()?
            .split_whitespace()
            .map(String::from)
            .collect(),
    )
}

fn alive(pid: u32) -> bool {
    stat_fields(pid).is_some_and(|f| f[0] != "Z")
}

async fn until(s: &mut SpawnedSession, needle: &str) -> String {
    let mut acc = String::new();
    tokio::time::timeout(Duration::from_secs(15), async {
        while !acc.contains(needle) {
            match s.output.recv().await {
                Some(b) => acc.push_str(&String::from_utf8_lossy(&b)),
                None => break,
            }
        }
    })
    .await
    .expect("timeout");
    acc
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < end, "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_session_outlives_its_host_and_is_attached_again() {
    let tmp = tempfile::tempdir().unwrap();
    let keep = layer(tmp.path());
    let id = SessionId::new();
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.env_clear();
    cmd.env("PATH", "/usr/bin:/bin");
    cmd.env("DEMO_SECRET", "demo-value-1");
    cmd.env("OUT", tmp.path());
    cmd.args([
        "-c",
        "echo demo-ready; while read -r l; do eval \"$l\"; done",
    ]);
    let size = PtySize { rows: 24, cols: 80 };

    let first = PtyHost::new();
    let mut s = first
        .spawn_command_keep(&id, cmd, size, None, Some(&keep))
        .unwrap();
    until(&mut s, "demo-ready").await;
    let pid = s.pid;
    assert_eq!(first.pid(&id), Some(pid));

    // The holder: the program's parent, leader of its own session, nothing in argv or env.
    let holder_pid: u32 = stat_fields(pid).unwrap()[1].parse().unwrap();
    assert_ne!(
        holder_pid,
        std::process::id(),
        "the program is our own child: no holder"
    );
    let hs = stat_fields(holder_pid).unwrap();
    assert_eq!(
        hs[3],
        holder_pid.to_string(),
        "the holder leads its own session"
    );
    assert_ne!(hs[3], stat_fields(std::process::id()).unwrap()[3]);
    let cmdline = std::fs::read(format!("/proc/{holder_pid}/cmdline")).unwrap();
    let words: Vec<_> = cmdline
        .split(|b| *b == 0)
        .filter(|w| !w.is_empty())
        .collect();
    assert_eq!(words.len(), 2, "{:?}", String::from_utf8_lossy(&cmdline));
    assert_eq!(words[1], b"pty-holder");
    assert!(
        std::fs::read(format!("/proc/{holder_pid}/environ"))
            .unwrap()
            .is_empty()
    );
    let key = holder::key_path(&keep.dir, &id);
    assert_eq!(
        std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let nonce = std::fs::read_to_string(&key).unwrap();
    let child_env = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
    assert!(!String::from_utf8_lossy(&child_env).contains(nonce.trim()));

    // "Neil restarts": the first host is gone, a new one attaches to the same program.
    drop(s);
    drop(first);
    let second = PtyHost::new();
    let dir = keep.dir.clone();
    let (h2, id2) = (second.clone(), id.clone());
    let mut s = tokio::task::spawn_blocking(move || h2.attach(&id2, &dir))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s.pid, pid, "the same program, not a new one");
    assert!(
        until(&mut s, "demo-ready").await.contains("demo-ready"),
        "the ring is replayed"
    );
    second
        .write(&id, b"echo $DEMO_SECRET-again; touch $OUT/again\n")
        .unwrap();
    until(&mut s, "demo-value-1-again").await;
    wait_for("input reached the program", || {
        tmp.path().join("again").exists()
    });
    second.resize(&id, 30, 100).unwrap();
    second.write(&id, b"stty size\n").unwrap();
    until(&mut s, "30 100").await;

    // Stopping the session ends the program and its holder; nothing is left behind.
    second.terminate(&id).unwrap();
    wait_for("program and holder gone", || {
        !alive(pid) && !alive(holder_pid)
    });
    wait_for("socket and key removed", || {
        holder::list(&keep.dir).is_empty() && !key.exists()
    });
    assert_eq!(s.exit.await.ok().map(|_| ()), Some(()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_exits_ends_its_holder_and_reports_the_code() {
    let tmp = tempfile::tempdir().unwrap();
    let keep = layer(tmp.path());
    let id = SessionId::new();
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.env_clear();
    cmd.args(["-c", "echo demo-bye; exit 3"]);
    let host = PtyHost::new();
    let mut s = host
        .spawn_command_keep(&id, cmd, PtySize { rows: 24, cols: 80 }, None, Some(&keep))
        .unwrap();
    assert!(until(&mut s, "demo-bye").await.contains("demo-bye"));
    let st = tokio::time::timeout(Duration::from_secs(15), s.exit)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(st.code, Some(3));
    wait_for("no holder left", || holder::list(&keep.dir).is_empty());
    assert!(host.pid(&id).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_that_cannot_start_falls_back_to_a_plain_session() {
    let tmp = tempfile::tempdir().unwrap();
    let mut keep = layer(tmp.path());
    keep.exe = "/nonexistent/demo-neil".into();
    let id = SessionId::new();
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.env_clear();
    cmd.args(["-c", "echo demo-plain"]);
    let host = PtyHost::new();
    let mut s = host
        .spawn_command_keep(&id, cmd, PtySize { rows: 24, cols: 80 }, None, Some(&keep))
        .unwrap();
    assert!(until(&mut s, "demo-plain").await.contains("demo-plain"));
    assert!(holder::list(&keep.dir).is_empty());
    assert!(!holder::key_path(&keep.dir, &id).exists());
}
