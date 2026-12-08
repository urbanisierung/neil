#![cfg(unix)]
//! Hook datagrams are wake hints only (improve PLAN 3.3): a forged one, one with a wrong
//! nonce or a flood changes no state and records nothing; a valid one asks for one read of
//! that session's screen, at most two a second.
mod common;
use common::*;
use neil_core::{
    Location, SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::{SpawnRequest, hooks};
use std::{
    os::unix::{fs::PermissionsExt, net::UnixDatagram},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

fn cfg_with(root: &Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn local(dir: &Path) -> SpawnRequest {
    SpawnRequest {
        task: "demo".into(),
        location: Some(Location::Local),
        dir: Some(dir.to_path_buf()),
        ..Default::default()
    }
}

async fn wait_for(what: &str, ms: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_millis(ms),
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

struct Run {
    h: H,
    id: SessionId,
    nonce: String,
    sock: PathBuf,
    tx: UnixDatagram,
    stop: CancellationToken,
    _dirs: tempfile::TempDir,
}

/// A running orchestrator with hooks on and one local claude session that is working.
async fn running() -> Run {
    let d = tempfile::tempdir().unwrap();
    let (data, work) = (d.path().join("data"), d.path().join("work"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&work).unwrap();
    let h = harness(cfg_with(d.path()), vec![b"working".to_vec()]);
    h.o.enable_hooks(&data, "/opt/demo/neil".into());
    let stop = CancellationToken::new();
    tokio::spawn(h.o.clone().run(stop.clone()));
    let sock = data.join("hooks/sock");
    wait_for("the socket", 5000, || sock.exists()).await;
    let id = h.o.spawn(local(&work)).await.unwrap();
    let layer = h.fake.spawned()[0].extra.hooks.clone().expect("hook layer");
    assert_eq!(layer.sock, sock);
    assert_eq!(layer.dir, data.join("hooks"));
    assert_eq!(layer.nonce.len(), 32);
    wait_for("working", 8000, || {
        h.db.get_session(&id).is_ok_and(|r| r.state == "working")
    })
    .await;
    // Let the first reads (quiet edge, idle recheck) pass.
    tokio::time::sleep(Duration::from_millis(900)).await;
    let tx = UnixDatagram::unbound().unwrap();
    tx.set_nonblocking(true).unwrap();
    Run {
        nonce: layer.nonce.to_string(),
        h,
        id,
        sock,
        tx,
        stop,
        _dirs: d,
    }
}

impl Run {
    fn send(&self, b: &[u8]) {
        let _ = self.tx.send_to(b, &self.sock);
    }
    /// (state, number of events, hook counters).
    fn seen(&self) -> (String, usize, hooks::Snapshot) {
        (
            self.h.db.get_session(&self.id).unwrap().state,
            self.h.db.events_since(&self.id, 0).unwrap().len(),
            self.h.o.detect_counters(),
        )
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn socket_is_private() {
    let r = running().await;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&r.sock), 0o600);
    assert_eq!(mode(r.sock.parent().unwrap()), 0o700);
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forged_datagrams_change_nothing() {
    let r = running().await;
    let (state, events, before) = r.seen();
    let id = r.id.as_str();
    let other = SessionId::new();
    let forged: Vec<Vec<u8>> = vec![
        hooks::datagram(id, "00000000000000000000000000000000", "permission").unwrap(),
        hooks::datagram(id, "00000000000000000000000000000000", "stop").unwrap(),
        hooks::datagram(other.as_str(), &r.nonce, "permission").unwrap(),
        format!("neil-hook1 {id} {} idle", r.nonce).into_bytes(),
        format!("neil-hook1 {id} {} stop extra", r.nonce).into_bytes(),
        b"vt.decision".to_vec(),
        vec![0xff; 200],
        vec![b'a'; 4000],
        vec![],
    ];
    for f in &forged {
        r.send(f);
    }
    wait_for("the drops", 3000, || {
        r.h.o.detect_counters().dropped >= before.dropped + forged.len() as u64
    })
    .await;
    tokio::time::sleep(Duration::from_millis(2600)).await;
    let (s, e, after) = r.seen();
    assert_eq!((s, e), (state, events), "no state, no event");
    assert_eq!(after.accepted, before.accepted);
    assert_eq!(after.hook_reads, before.hook_reads, "no read either");
    assert!(r.h.os.sent().is_empty());
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_valid_datagram_asks_for_one_read_and_sets_no_state() {
    let r = running().await;
    let (state, events, before) = r.seen();
    let t = Instant::now();
    r.send(&hooks::datagram(r.id.as_str(), &r.nonce, "stop").unwrap());
    wait_for("the read", 1000, || {
        r.h.o.detect_counters().hook_reads == before.hook_reads + 1
    })
    .await;
    eprintln!("datagram -> screen read: {:?}", t.elapsed());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (s, e, after) = r.seen();
    assert_eq!((s, e), (state, events), "the screen decides, not the hook");
    assert_eq!(after.accepted, before.accepted + 1);
    assert_eq!(after.hook_reads, before.hook_reads + 1);
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_is_rate_limited_and_changes_nothing() {
    let r = running().await;
    let (state, events, before) = r.seen();
    let (good, bad) = (
        hooks::datagram(r.id.as_str(), &r.nonce, "stop").unwrap(),
        hooks::datagram(r.id.as_str(), "ffffffffffffffffffffffffffffffff", "stop").unwrap(),
    );
    let t = Instant::now();
    let mut sent = 0u64;
    while t.elapsed() < Duration::from_millis(2000) {
        for _ in 0..50 {
            r.send(&good);
            r.send(&bad);
            sent += 2;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (s, e, after) = r.seen();
    let reads = after.hook_reads - before.hook_reads;
    eprintln!("flood: {sent} datagrams -> {reads} reads");
    assert!(sent > 2000);
    assert!((1..=6).contains(&reads), "{reads} reads in 2.3 s");
    assert_eq!((s, e), (state, events));
    // Still listening.
    wait_for("a read after the flood", 2000, || {
        r.send(&good);
        r.h.o.detect_counters().hook_reads > after.hook_reads
    })
    .await;
    r.stop.cancel();
}

#[tokio::test]
async fn exit_deletes_the_settings_file_and_cloud_sessions_get_no_layer() {
    let d = tempfile::tempdir().unwrap();
    let (data, work) = (d.path().join("data"), d.path().join("work"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&work).unwrap();
    // A file a crashed run left behind is swept when hooks are switched on.
    std::fs::create_dir(data.join("hooks")).unwrap();
    std::fs::write(data.join("hooks/stale.json"), "{}").unwrap();
    let h = harness(cfg_with(d.path()), vec![b"working".to_vec()]);
    h.o.enable_hooks(&data, "/opt/demo/neil".into());
    assert!(!data.join("hooks/stale.json").exists());
    let cloud = h.o.spawn(req("demo")).await.unwrap();
    let id = h.o.spawn(local(&work)).await.unwrap();
    let specs = h.fake.spawned();
    let of = |id: &SessionId| specs.iter().find(|s| &s.session_id == id).unwrap();
    assert!(of(&cloud).extra.hooks.is_none());
    assert!(of(&id).extra.hooks.is_some());
    // The real backend writes this file at spawn; the orchestrator deletes it at exit.
    let file = neil_backend::settings_path(&data.join("hooks"), &id);
    std::fs::write(&file, "{}").unwrap();
    h.fake.exit(&id, 0).unwrap();
    h.o.tick().await;
    for _ in 0..200 {
        if !file.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!file.exists());
}
