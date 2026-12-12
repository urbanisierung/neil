//! Kept sessions (improve PLAN 10.3, `global.keep_sessions`): after a restart Neil attaches
//! to a session's holder before it marks the session lost. The holder here is the real
//! `serve` run in this process, with a `sh` script as the agent. Demo data only.
#![cfg(target_os = "linux")]
mod common;
use common::*;
use neil_backend::holder::{self, Ended, HolderSpec, ServeOpts};
use neil_backend::{HolderLayer, LocalClaudeBackend, PtySize};
use neil_board::Surface;
use neil_core::{Location, SessionId, config::Config, config::load_str};
use neil_orchestrator::{OrchError, SpawnRequest};
use neil_storage::{ResumeState, SessionStatus};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

const NONCE: &str = "0123456789abcdef0123456789abcdef";
const SCRIPT: &str = "echo demo-ready; while read -r l; do eval \"$l\"; done";

fn cfg_with(root: &Path, keep: bool) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            &format!("default_environment = \"default\"\ndefault_profile = \"work\"\nkeep_sessions = {keep}")
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn local(dir: &Path) -> SpawnRequest {
    SpawnRequest {
        task: "work".into(),
        location: Some(Location::Local),
        dir: Some(dir.to_path_buf()),
        ..Default::default()
    }
}

struct Kept {
    id: SessionId,
    data: PathBuf,
    pid: u32,
    ended: mpsc::Receiver<Ended>,
    root: tempfile::TempDir,
}

impl Kept {
    fn dir(&self) -> PathBuf {
        HolderLayer::dir_in(&self.data)
    }
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| {
            s.rsplit(')')
                .next()
                .map(|r| !r.trim_start().starts_with('Z'))
        })
        .unwrap_or(false)
}

/// A local session as the previous Neil left it (Running in the DB, nothing live here),
/// its agent still running under a holder of `version`.
async fn kept(h: &H, root: tempfile::TempDir, version: u8) -> Kept {
    let mut row = {
        let id = h.o.spawn(local(root.path())).await.unwrap();
        h.db.get_session(&id).unwrap()
    };
    row.id = SessionId::new();
    row.status = SessionStatus::Running;
    h.db.insert_session(&row).unwrap();
    h.db.set_resume_claude_id(&row.id, row.id.as_str()).unwrap();
    let data = root.path().join("data");
    let dir = HolderLayer::dir_in(&data);
    let spec = HolderSpec {
        id: row.id.clone(),
        dir: dir.clone(),
        nonce: NONCE.to_string().into(),
        argv: vec!["/bin/sh".into(), "-c".into(), SCRIPT.into()],
        env: vec![
            ("PATH".into(), "/usr/bin:/bin".to_string().into()),
            (
                "OUT".into(),
                root.path().to_str().unwrap().to_string().into(),
            ),
        ],
        cwd: Some(root.path().to_str().unwrap().into()),
        size: PtySize { rows: 24, cols: 80 },
        ttl: Duration::from_secs(3600),
    };
    let (rtx, rrx) = mpsc::channel();
    let (etx, ended) = mpsc::channel();
    let opts = ServeOpts {
        version,
        poll: Duration::from_millis(50),
        ..Default::default()
    };
    std::thread::spawn(move || {
        let _ = etx.send(holder::serve(spec, opts, |r| rtx.send(r).unwrap()));
    });
    let pid = rrx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    std::fs::write(holder::key_path(&dir, &row.id), NONCE).unwrap();
    h.db.set_resume_proc(&row.id, pid, None).unwrap();
    Kept {
        id: row.id,
        data,
        pid,
        ended,
        root,
    }
}

async fn until(what: &str, h: &H, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < end, "timeout: {what}");
        h.o.pump_all();
        h.o.tick().await;
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

fn kinds(h: &H, id: &SessionId) -> Vec<String> {
    h.db.events_since(id, 0)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

fn real(root: &Path) -> H {
    harness_backend(cfg_with(root, true), Arc::new(LocalClaudeBackend::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_keeps_running_session() {
    let root = tempfile::tempdir().unwrap();
    let h = real(root.path());
    let k = kept(&h, root, holder::VERSION).await;
    h.o.enable_keep(&k.data, Some("/opt/demo/neil".into()));
    h.o.recover().await.unwrap();

    // Not lost: still running, the same process, nothing offered for resume.
    let row = h.db.get_session(&k.id).unwrap();
    assert_eq!((row.status, row.pid), (SessionStatus::Running, Some(k.pid)));
    assert!(!kinds(&h, &k.id).contains(&"session.lost".to_string()));
    assert!(kinds(&h, &k.id).contains(&"session.reattached".to_string()));
    assert!(h.o.resume_entries().unwrap().iter().all(|e| e.id != k.id));
    until("its screen is read again", &h, || {
        h.o.screen_text(&k.id)
            .is_some_and(|s| s.contains("demo-ready"))
    })
    .await;

    // Input goes the usual, gated way and reaches the same agent.
    let no =
        h.o.send_keys(&k.id, b"touch $OUT/remote\n", Surface::Remote)
            .await;
    assert!(matches!(no, Err(OrchError::Denied(_))));
    h.o.send_keys(&k.id, b"touch $OUT/typed\n", Surface::Local)
        .await
        .unwrap();
    until("typed input", &h, || k.root.path().join("typed").exists()).await;
    assert!(!k.root.path().join("remote").exists());

    // The agent ends: the session ends, and no holder is left (well inside 60 s).
    h.o.send_keys(&k.id, b"exit 0\n", Surface::Local)
        .await
        .unwrap();
    until("session ended", &h, || {
        h.db.get_session(&k.id).unwrap().status == SessionStatus::Exited
    })
    .await;
    assert_eq!(
        k.ended.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ended::ChildExit(Some(0))
    );
    assert!(
        holder::list(&k.dir()).is_empty(),
        "a holder outlived its agent"
    );
    assert!(!alive(k.pid));
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_kept_session_ends_its_agent_and_holder() {
    let root = tempfile::tempdir().unwrap();
    let h = real(root.path());
    let k = kept(&h, root, holder::VERSION).await;
    h.o.enable_keep(&k.data, Some("/opt/demo/neil".into()));
    h.o.recover().await.unwrap();
    h.o.terminate(&k.id).await.unwrap();
    until("session ended", &h, || {
        h.db.get_session(&k.id).unwrap().status == SessionStatus::Terminated
    })
    .await;
    assert!(k.ended.recv_timeout(Duration::from_secs(10)).is_ok());
    assert!(holder::list(&k.dir()).is_empty());
    assert!(!alive(k.pid));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_of_another_version_is_not_attached_but_offered_for_resume() {
    let root = tempfile::tempdir().unwrap();
    let h = real(root.path());
    let k = kept(&h, root, holder::VERSION + 1).await;
    h.o.enable_keep(&k.data, Some("/opt/demo/neil".into()));
    h.o.recover().await.unwrap();
    assert_eq!(
        h.db.get_session(&k.id).unwrap().status,
        SessionStatus::Failed
    );
    let i = h.db.resume_info(&k.id).unwrap().unwrap();
    assert_eq!(i.state, ResumeState::Resumable);
    assert!(
        i.reason.contains("neil sessions holders --stop"),
        "{}",
        i.reason
    );
    let typed =
        h.o.send_keys(&k.id, b"touch $OUT/typed\n", Surface::Local)
            .await;
    assert!(matches!(typed, Err(OrchError::NotRunning)));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!k.root.path().join("typed").exists());
    assert!(alive(k.pid), "Neil never stops a holder by itself");
    assert_eq!(
        holder::stop_all(&k.dir(), Duration::from_secs(10)),
        (1, vec![])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cli_that_hosts_nothing_leaves_a_kept_session_alone() {
    let root = tempfile::tempdir().unwrap();
    let h = real(root.path());
    let k = kept(&h, root, holder::VERSION).await;
    h.o.enable_keep(&k.data, None);
    h.o.recover().await.unwrap();
    // Still running for the next window; not offered for resume, not attached here.
    assert_eq!(
        h.db.get_session(&k.id).unwrap().status,
        SessionStatus::Running
    );
    assert!(h.o.resume_entries().unwrap().iter().all(|e| e.id != k.id));
    assert!(h.o.screen_text(&k.id).is_none());
    let info = holder::status(&k.dir());
    assert_eq!(
        (info.len(), info[0].attached, info[0].pid),
        (1, false, k.pid)
    );
    holder::stop_all(&k.dir(), Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_holder_a_session_is_lost_as_before() {
    let root = tempfile::tempdir().unwrap();
    let h = real(root.path());
    let k = kept(&h, root, holder::VERSION).await;
    holder::stop_all(&k.dir(), Duration::from_secs(10));
    h.o.enable_keep(&k.data, Some("/opt/demo/neil".into()));
    h.o.recover().await.unwrap();
    assert_eq!(
        h.db.get_session(&k.id).unwrap().status,
        SessionStatus::Failed
    );
    assert!(kinds(&h, &k.id).contains(&"session.lost".to_string()));
}

#[tokio::test]
async fn a_local_session_gets_a_holder_only_when_the_setting_is_on() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let keep_of = |h: &H, id: &SessionId| {
        let sp = h
            .fake
            .spawned()
            .into_iter()
            .find(|s| &s.session_id == id)
            .unwrap();
        sp.extra.keep
    };
    // On, in a Neil that hosts sessions.
    let h = harness(cfg_with(root.path(), true), vec![]);
    h.o.enable_keep(&data, Some("/opt/demo/neil".into()));
    let id = h.o.spawn(local(root.path())).await.unwrap();
    let k = keep_of(&h, &id).expect("kept");
    assert_eq!(
        (k.dir, k.exe),
        (HolderLayer::dir_in(&data), PathBuf::from("/opt/demo/neil"))
    );
    assert_eq!(k.ttl, holder::TTL);
    let cloud = h.o.spawn(req("x")).await.unwrap();
    assert!(
        keep_of(&h, &cloud).is_none(),
        "cloud sessions are followed, not held"
    );
    // Off (the default).
    let h = harness(cfg_with(root.path(), false), vec![]);
    h.o.enable_keep(&data, Some("/opt/demo/neil".into()));
    let id = h.o.spawn(local(root.path())).await.unwrap();
    assert!(keep_of(&h, &id).is_none());
    // On, but nobody said where holders live (a CLI run): plain session.
    let h = harness(cfg_with(root.path(), true), vec![]);
    let id = h.o.spawn(local(root.path())).await.unwrap();
    assert!(keep_of(&h, &id).is_none());
}
