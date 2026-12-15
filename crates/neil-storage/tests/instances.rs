//! The instance registry: file rules, the leader rule across two registries on one file
//! with a virtual clock, slot claims (each slot runs once, none lost on takeover), and a
//! registry that is locked, missing or corrupt.

use neil_core::instance::{DEAD_MS, Peer, Slot, Snapshot};
use neil_storage::instances::{Registry, data_root, registry_path, slot};
use std::path::Path;
use std::time::Instant;

fn peer(nonce: &str, name: &str, started: i64) -> Peer {
    Peer {
        nonce: nonce.into(),
        name: name.into(),
        profile: "work".into(),
        pid: 4242,
        started_ms: started,
        beat_ms: started,
        sessions: vec![],
    }
}

/// One simulated instance: its row, its registry connection and its last snapshot.
struct Inst {
    me: Peer,
    reg: Registry,
    snap: Snapshot,
}

impl Inst {
    fn new(path: &Path, nonce: &str, name: &str, started: i64) -> Self {
        Self {
            me: peer(nonce, name, started),
            reg: Registry::open(path).unwrap(),
            snap: Snapshot::default(),
        }
    }
    fn beat(&mut self, now: i64) {
        self.me.beat_ms = now;
        let peers = self.reg.beat(&self.me).unwrap();
        self.snap = Snapshot {
            me: self.me.nonce.clone(),
            peers,
            at_ms: now,
            ok: true,
        };
    }
    /// `key` is `wf:x:<due ms>`.
    fn slot(&self, key: &str, now: i64) -> Slot {
        let due = key.rsplit(':').next().unwrap().parse().unwrap();
        slot(&self.reg, &self.snap, "work", key, due, now)
    }
}

#[test]
fn file_is_owner_only_wal_and_holds_no_secret_columns() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(&d.path().join("sub"));
    let mut a = Inst::new(&p, "n1", "work", 1_000);
    a.beat(1_000);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(m & 0o777, 0o600, "registry is 0600");
        let dm = std::fs::metadata(p.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dm & 0o077, 0, "a new data root is owner-only");
    }
    let c = rusqlite::Connection::open(&p).unwrap();
    let mode: String = c
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    let cols: Vec<String> = c
        .prepare("SELECT name FROM pragma_table_info('peers')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        cols,
        [
            "nonce",
            "name",
            "profile",
            "pid",
            "started_ms",
            "beat_ms",
            "sessions"
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_registry_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().join("elsewhere.db");
    std::fs::write(&real, b"").unwrap();
    let p = registry_path(d.path());
    std::os::unix::fs::symlink(&real, &p).unwrap();
    assert!(Registry::open(&p).is_err());
}

#[test]
fn data_root_drops_the_instance_tail_only() {
    let base = Path::new("/home/u/.local/share/neil");
    assert_eq!(data_root(&base.join("instances/work"), Some("work")), base);
    assert_eq!(data_root(base, None), base);
    // A data dir set elsewhere is its own root.
    assert_eq!(
        data_root(Path::new("/x/y"), Some("work")),
        Path::new("/x/y")
    );
}

#[test]
fn oldest_leads_follower_waits_then_sees_done() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    let mut b = Inst::new(&p, "bb", "b", 2_000);
    a.beat(2_000);
    b.beat(2_000);
    a.beat(2_000);
    assert!(a.snap.is_leader("work", 2_000));
    assert!(!b.snap.is_leader("work", 2_000));
    assert_eq!(b.snap.run_by("work", 2_000), Some("a"));
    // The follower asks first: the slot stays due for it.
    assert_eq!(b.slot("wf:x:60", 2_000), Slot::Wait);
    assert_eq!(a.slot("wf:x:60", 2_001), Slot::Run);
    assert_eq!(b.slot("wf:x:60", 2_002), Slot::Done);
    // Asking again never starts it twice.
    assert_eq!(a.slot("wf:x:60", 2_003), Slot::Done);
}

#[test]
fn a_slot_the_leader_skipped_does_not_stall_the_follower() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    let mut b = Inst::new(&p, "bb", "b", 2_000);
    a.beat(10_000);
    b.beat(10_000);
    // The leader never claims slot 10 000 (overlap = skip): the follower waits a while,
    // then counts it as decided.
    assert_eq!(b.slot("wf:x:10000", 10_000), Slot::Wait);
    a.beat(69_000);
    b.beat(69_000);
    assert_eq!(b.slot("wf:x:10000", 69_000), Slot::Wait);
    a.beat(71_000);
    b.beat(71_000);
    assert_eq!(b.slot("wf:x:10000", 71_000), Slot::Done);
}

#[test]
fn killed_leader_is_taken_over_and_no_slot_is_lost_or_doubled() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    let mut b = Inst::new(&p, "bb", "b", 2_000);
    let mut runs: Vec<(&str, String)> = vec![];
    // Slots every 10 s; a dies (stops beating) at 30 s. Both tick every 5 s like the
    // schedulers; the follower keeps a slot due until it is done.
    let mut due_b: Vec<String> = vec![];
    let mut due_a: Vec<String> = vec![];
    for t in (5_000..=90_000).step_by(5_000) {
        let alive_a = t < 30_000;
        if alive_a {
            a.beat(t);
        }
        b.beat(t);
        if t % 10_000 == 0 {
            let key = format!("wf:x:{t}");
            due_b.push(key.clone());
            if alive_a {
                due_a.push(key);
            }
        }
        for (who, inst, due) in [("a", &a, &mut due_a), ("b", &b, &mut due_b)] {
            if who == "a" && !alive_a {
                continue;
            }
            due.retain(|k| match inst.slot(k, t) {
                Slot::Run => {
                    runs.push((who, k.clone()));
                    false
                }
                Slot::Done => false,
                Slot::Wait => true,
            });
        }
    }
    let mut keys: Vec<&str> = runs.iter().map(|(_, k)| k.as_str()).collect();
    keys.sort();
    let n = keys.len();
    keys.dedup();
    assert_eq!(n, keys.len(), "no slot ran twice: {runs:?}");
    let want: Vec<String> = (1..=9).map(|i| format!("wf:x:{}", i * 10_000)).collect();
    let mut got: Vec<String> = keys.iter().map(|s| s.to_string()).collect();
    got.sort();
    let mut w = want.clone();
    w.sort();
    assert_eq!(got, w, "every slot ran once");
    // a ran the early ones, b took over within DEAD_MS of a's last beat.
    assert!(runs.iter().any(|(w, k)| *w == "a" && k == "wf:x:20000"));
    let first_b = runs.iter().find(|(w, _)| *w == "b").unwrap();
    assert_eq!(first_b.1, "wf:x:30000");
    assert!(b.snap.is_leader("work", 90_000));
}

#[test]
fn a_reused_pid_is_a_new_instance() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut old = Inst::new(&p, "old", "a", 1_000);
    old.beat(1_000);
    // Same pid, new start: its own row; the old one dies by its heartbeat only.
    let mut new = Inst::new(&p, "new", "a", 50_000);
    new.beat(50_000);
    let live: Vec<String> = new.snap.peers.iter().map(|p| p.nonce.clone()).collect();
    assert_eq!(live, ["new"]);
    assert!(new.snap.is_leader("work", 50_000));
}

#[test]
fn clean_leave_hands_over_at_once() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    let mut b = Inst::new(&p, "bb", "b", 2_000);
    a.beat(2_000);
    b.beat(2_000);
    assert!(!b.snap.is_leader("work", 2_000));
    a.reg.leave("aa").unwrap();
    b.beat(3_000);
    assert!(b.snap.is_leader("work", 3_000));
}

#[test]
fn a_locked_registry_fails_fast() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    a.beat(1_000);
    let lock = rusqlite::Connection::open(&p).unwrap();
    lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let t = Instant::now();
    a.me.beat_ms = 2_000;
    assert!(a.reg.beat(&a.me).is_err());
    assert!(t.elapsed().as_millis() < 1_000, "gave up quickly");
    // The follower rule waits instead of guessing; a leader whose registry stayed
    // unreadable for DEAD_MS runs alone, as before.
    assert_eq!(a.slot("wf:x:1", 2_000), Slot::Wait);
    assert_eq!(a.slot("wf:x:1", 1_000 + DEAD_MS + 1), Slot::Run);
    lock.execute_batch("ROLLBACK").unwrap();
    a.beat(3_000);
}

#[test]
fn a_missing_registry_is_made_and_a_corrupt_one_moved_aside() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    std::fs::write(
        &p,
        b"this is not sqlite, it is garbage text that fills a page",
    )
    .unwrap();
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    a.beat(1_000);
    assert!(d.path().join("instances.db.corrupt").exists());
    assert_eq!(a.snap.peers.len(), 1);
    std::fs::remove_file(&p).unwrap();
    // Deleted under a running instance: the next open makes it again.
    let mut b = Inst::new(&p, "bb", "b", 2_000);
    b.beat(2_000);
    assert!(p.exists());
}

/// Child half of [`two_processes_claim_each_slot_once`]: one process, one registry.
#[test]
fn child_process_claims() {
    let Ok(path) = std::env::var("NEIL_TEST_REGISTRY") else {
        return;
    };
    let me = std::env::var("NEIL_TEST_NONCE").unwrap();
    let reg = Registry::open(Path::new(&path)).unwrap();
    for i in 0..200 {
        // A busy registry gives up after 50 ms; the scheduler asks again on its next tick.
        while reg.claim(&format!("wf:x:{i}"), &me, 1).is_err() {}
    }
}

#[test]
fn two_processes_claim_each_slot_once() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    Registry::open(&p).unwrap();
    let exe = std::env::current_exe().unwrap();
    let kids: Vec<_> = ["p1", "p2"]
        .iter()
        .map(|n| {
            std::process::Command::new(&exe)
                .args(["--exact", "child_process_claims", "-q"])
                .stdout(std::process::Stdio::null())
                .env("NEIL_TEST_REGISTRY", &p)
                .env("NEIL_TEST_NONCE", n)
                .spawn()
                .unwrap()
        })
        .collect();
    for mut k in kids {
        assert!(k.wait().unwrap().success());
    }
    let c = rusqlite::Connection::open(&p).unwrap();
    let (n, distinct): (i64, i64) = c
        .query_row(
            "SELECT count(*), count(DISTINCT key) FROM claims",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((n, distinct), (200, 200));
}

#[test]
fn a_replaced_file_is_noticed_and_a_bad_row_skipped() {
    let d = tempfile::tempdir().unwrap();
    let p = registry_path(d.path());
    let mut a = Inst::new(&p, "aa", "a", 1_000);
    a.beat(1_000);
    assert!(a.reg.same_file());
    std::fs::remove_file(&p).unwrap();
    assert!(!a.reg.same_file(), "deleted under it");
    let mut b = Inst::new(&p, "bb", "b", 2_000);
    b.beat(2_000);
    // A hand-made row that does not read is skipped, the others still are.
    let c = rusqlite::Connection::open(&p).unwrap();
    c.execute(
        "INSERT INTO peers VALUES('x','x','work',-1,1,2000,'[]')",
        [],
    )
    .unwrap();
    let ro = Registry::open_read_only(&p).unwrap();
    let names: Vec<String> = ro
        .peers(2_000)
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["b"]);
    // Read only: it cannot write.
    assert!(ro.claim("k", "n", 1).is_err());
}
