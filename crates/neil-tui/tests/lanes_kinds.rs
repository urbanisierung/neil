//! The kind seam (`tui10-kind`, docs/design/tui/12-activities-r3-plan.md §2.1): no `match`
//! on `ActivityKind` outside the kind table and `view_of` (H18), and the generic poll:
//! selected first, oldest next, a batch of 8, a failed read keeps the last value, a
//! non-leader reads nothing, and a slow reader never reaches the loop. Demo data only.
use neil_core::instance::{Peer, Snapshot as Instances};
use neil_core::kind::{ItemState, State};
use neil_core::pr_status::{Ci, Merge, PrState, PrStatus, Review};
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::kinds::poll::{self, Polled};
use neil_tui::views::lanes::{Msg as L, kinds};
use neil_tui::{Msg, views};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// A line that matches on a kind: an arm `ActivityKind::X =>` (or `K::X =>` where `K` is the
/// kind), an or-pattern `| ActivityKind::X`, or `matches!(…, ActivityKind::X …)`.
fn matches_on_kind(line: &str, alias: Option<&str>) -> bool {
    let l = line.trim();
    if l.starts_with("//") {
        return false;
    }
    let mut names = vec!["ActivityKind::".to_string()];
    if let Some(a) = alias {
        names.push(format!("{a}::"));
    }
    names.iter().any(|n| {
        let arm = l.find("=>").is_some_and(|i| l[..i].contains(n));
        let or = l.starts_with(&format!("| {n}"));
        let mac = l.contains("matches!(") && l.contains(n);
        arm || or || mac
    })
}

#[test]
fn no_match_on_the_kind_outside_the_table_and_view_of() {
    let r = root();
    let mut files = vec![];
    for d in [
        "crates/neil-tui/src",
        "crates/neil-core/src",
        "crates/neil-storage/src",
        "apps/neil-desktop/src",
    ] {
        rs_files(&r.join(d), &mut files);
    }
    let allowed = ["neil-core/src/kind.rs", "views/lanes/kinds/mod.rs"];
    let mut bad = vec![];
    for f in &files {
        let p = f.to_string_lossy().replace('\\', "/");
        if allowed.iter().any(|a| p.ends_with(a)) {
            continue;
        }
        let src = std::fs::read_to_string(f).unwrap();
        // `use …::ActivityKind::*` hides the name: refused outright.
        if src.contains("ActivityKind::*") {
            bad.push(format!("{p}: glob import of ActivityKind"));
        }
        let alias = src.split("ActivityKind as ").nth(1).and_then(|r| {
            let a: String = r
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (!a.is_empty()).then_some(a)
        });
        // A multi-line `matches!(` whose kinds sit on the next lines.
        let mut in_matches = false;
        for (i, line) in src.lines().enumerate() {
            if line.contains("matches!(") && !line.contains(')') {
                in_matches = true;
            }
            let hit = matches_on_kind(line, alias.as_deref())
                || (in_matches && line.trim_start().starts_with("ActivityKind::"));
            if hit {
                bad.push(format!("{p}:{}: {}", i + 1, line.trim()));
            }
            if line.contains(')') {
                in_matches = false;
            }
        }
    }
    assert!(
        bad.is_empty(),
        "match on ActivityKind (H18):\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_grep_sees_what_it_should() {
    assert!(matches_on_kind("        ActivityKind::Local => {}", None));
    assert!(matches_on_kind("            | ActivityKind::Cloud", None));
    assert!(matches_on_kind("matches!(x.kind, ActivityKind::Pr)", None));
    assert!(matches_on_kind("Kd::WatchPr => {", Some("Kd")));
    assert!(!matches_on_kind(
        "Group::Cloud => ActivityKind::Cloud,",
        None
    ));
    assert!(!matches_on_kind("if x.kind == ActivityKind::Local {", None));
}

// --- the generic poll -------------------------------------------------------------------

const NOW: i64 = 1_797_000_000;

fn act(key: &str) -> NewActivity {
    NewActivity {
        kind: K::WatchPr,
        key: key.into(),
        title: key.replace("acme/widgets#", "pr"),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    }
}

/// `n` watched PRs of acme/widgets in one project, the lanes on.
fn app_with(n: usize) -> (App, Arc<Db>) {
    let db = Db::open_in_memory().unwrap();
    let rows: Vec<NewActivity> = (1..=n).map(|i| act(&format!("acme/widgets#{i}"))).collect();
    db.activities_sync(&rows, 1_000).unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    for a in db.activities(ActivityScope::All).unwrap() {
        db.activity_file(a.id, Some(p), 1_000).unwrap();
    }
    let snap = Snapshot {
        now: NOW,
        ..db.snapshot().unwrap()
    };
    let mut app = App::with_fleet(Fleet::demo(0));
    app.home.snap = Arc::new(snap);
    app.home.loaded = true;
    app.lanes.on = true;
    app.clock = std::rc::Rc::new(|| NOW * 1000);
    (app, Arc::new(db))
}

fn keys(v: &[(neil_storage::ActivityRow, poll::PollReq)]) -> Vec<String> {
    v.iter().map(|(x, _)| x.key.clone()).collect()
}

#[test]
fn a_batch_is_eight_selected_first_then_the_oldest_read() {
    let (mut app, _) = app_with(20);
    let due = poll::due(&app);
    assert_eq!(due.len(), poll::BATCH);
    // Mark the first batch read: the next one is the rest, never the same rows again.
    let first = keys(&due);
    for (x, _) in &due {
        app.lanes.poll.at.insert(x.id, NOW);
    }
    let next = keys(&poll::due(&app));
    assert!(next.iter().all(|k| !first.contains(k)), "{next:?}");
    // Every row is read within ceil(20 / 8) passes: nothing starves.
    let mut seen: std::collections::BTreeSet<String> = first.into_iter().collect();
    for _ in 0..2 {
        let d = poll::due(&app);
        for (x, _) in &d {
            app.lanes.poll.at.insert(x.id, NOW);
            seen.insert(x.key.clone());
        }
    }
    assert_eq!(seen.len(), 20);
    assert!(poll::due(&app).is_empty(), "all fresh within the TTL");
    // An old read comes back once the TTL is over; the oldest first.
    let ids: Vec<i64> = app.home.snap.acts.iter().map(|a| a.id).collect();
    app.lanes.poll.at.insert(ids[5], NOW - poll::TTL - 10);
    app.lanes.poll.at.insert(ids[3], NOW - poll::TTL);
    let d = keys(&poll::due(&app));
    assert_eq!(d.len(), 2);
    assert_eq!(d[0], app.home.snap.acts[5].key);
}

#[test]
fn the_selected_row_is_read_first() {
    let mut t = TestLoop::new(app_with(12).0, 120, 40);
    // Activities lane, third row.
    t.msg(Msg::Lanes(L::SelAct(2)));
    let sel = match views::lanes::selected(&t.core.app) {
        Some(views::lanes::rows::ASel::Act(a)) => a,
        x => panic!("{x:?}"),
    };
    let d = poll::due(&t.core.app);
    assert_eq!(d[0].0.id, sel);
}

#[test]
fn a_non_leader_reads_nothing_and_shows_the_stored_state() {
    let (mut app, db) = app_with(3);
    let peer = |nonce: &str, started| Peer {
        nonce: nonce.into(),
        name: format!("demo-{nonce}"),
        profile: "work".into(),
        pid: 4242,
        started_ms: started,
        beat_ms: NOW * 1000,
        sessions: vec![],
    };
    app.lanes.instances.snap = Some(Arc::new(Instances {
        me: "b".into(),
        peers: vec![peer("a", 1), peer("b", 2)],
        at_ms: NOW * 1000,
        ok: true,
    }));
    assert!(!poll::leader(&app));
    assert!(poll::due(&app).is_empty());
    // The leader stored a state: the badge shows it, as the leader draws it.
    let x = app.home.snap.acts[0].clone();
    let failing = PrStatus {
        ci: Ci::Fail,
        ..green()
    };
    db.activity_state_put(x.id, &kinds::watch_pr::as_item(&failing, NOW))
        .unwrap();
    app.home.snap = Arc::new(Snapshot {
        now: NOW,
        ..db.snapshot().unwrap()
    });
    poll::refresh(&mut app);
    let b = views::lanes::status::badge(&app, &x);
    assert!(b.needs);
    assert_eq!(b, views::status::pr(&failing, false));
    // Alone (no registry), this instance leads.
    app.lanes.instances.snap = None;
    assert!(poll::leader(&app));
}

fn green() -> PrStatus {
    PrStatus {
        state: PrState::Open,
        ci: Ci::Pass,
        review: Review::Approved,
        merge: Merge::Clean,
        updated: "2026-12-01T10:00:00Z".into(),
    }
}

#[test]
fn a_failed_read_keeps_the_last_value() {
    let (app, _) = app_with(1);
    let mut t = TestLoop::new(app, 120, 40);
    let x = t.core.app.home.snap.acts[0].clone();
    let ok = Polled::Pr(Some(green()));
    t.msg(Msg::Lanes(L::Polled(x.id, x.key.clone(), ok)));
    t.msg(Msg::Lanes(L::Polled(x.id, x.key.clone(), Polled::Pr(None))));
    let b = views::lanes::status::badge(&t.core.app, &x);
    assert!(b.glyphs().contains('✓'), "{}", b.glyphs());
    // Items too: a failed read leaves the state as it was.
    let st = ItemState {
        state: State::Running,
        ..Default::default()
    };
    t.msg(Msg::Lanes(L::Polled(
        x.id,
        x.key.clone(),
        Polled::Item(Some(st.clone())),
    )));
    t.msg(Msg::Lanes(L::Polled(
        x.id,
        x.key.clone(),
        Polled::Item(None),
    )));
    assert_eq!(
        kinds::state(&t.core.app, &x).map(|s| s.state),
        Some(State::Running)
    );
}

/// A store whose PR read takes `delay` and counts the reads.
struct Slow {
    db: Db,
    delay: Duration,
    reads: std::sync::atomic::AtomicUsize,
}

impl Store for Slow {
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.db.snapshot()
    }
    fn file(&self, _: i64, _: Option<i64>) -> Result<(), String> {
        Ok(())
    }
    fn create_project(&self, _: &str, _: &str, _: &[String]) -> Result<i64, String> {
        Err("no".into())
    }
    fn pr_status(&self, _repo: &str, _n: u64) -> Option<PrStatus> {
        std::thread::sleep(self.delay);
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(green())
    }
    fn activity_state_put(&self, a: i64, s: &ItemState) -> Result<(), String> {
        self.db.activity_state_put(a, s).map_err(|e| e.to_string())
    }
}

#[test]
fn a_slow_reader_on_200_rows_never_reaches_the_loop() {
    let (app, db) = app_with(200);
    drop(db);
    let mut t = TestLoop::new(app, 120, 40);
    let want = poll::due(&t.core.app);
    assert_eq!(want.len(), poll::BATCH);
    let store = Arc::new(Slow {
        db: Db::open_in_memory().unwrap(),
        delay: Duration::from_millis(250),
        reads: Default::default(),
    });
    // The batch runs on another thread, as a job does.
    let (tx, rx) = std::sync::mpsc::channel();
    let s2 = store.clone();
    let job = std::thread::spawn(move || {
        poll::run_batch(s2.as_ref(), want, NOW, &|m| {
            let _ = tx.send(format!("{m:?}").len());
        })
    });
    // Meanwhile the loop takes keys and draws.
    let mut v: Vec<Duration> = (0..200)
        .map(|i| {
            let s = Instant::now();
            t.press(if i % 2 == 0 { "j" } else { "k" });
            let _ = t.render();
            s.elapsed()
        })
        .collect();
    v.sort();
    let p99 = v[197];
    // Debug build: a sanity bound far below one read (250 ms); the release probe is G1's.
    assert!(p99 < Duration::from_millis(100), "p99 {p99:?}");
    job.join().unwrap();
    assert_eq!(
        store.reads.load(std::sync::atomic::Ordering::SeqCst),
        poll::BATCH
    );
    // One message per row and one for the end of the batch.
    assert_eq!(rx.try_iter().count(), poll::BATCH + 1);
}

#[test]
fn reads_are_stored_for_other_instances() {
    let (app, _) = app_with(2);
    let want = poll::due(&app);
    let store = Slow {
        db: Db::open_in_memory().unwrap(),
        delay: Duration::ZERO,
        reads: Default::default(),
    };
    // The same rows in the store's own database.
    store
        .db
        .activities_sync(&[act("acme/widgets#1"), act("acme/widgets#2")], 1)
        .unwrap();
    poll::run_batch(&store, want, NOW, &|_| {});
    let st = store.db.activity_states().unwrap();
    assert_eq!(st.len(), 2);
    assert_eq!(st[0].1.state, State::Open);
    assert_eq!(st[0].1.text, "Ready to merge");
}

#[test]
fn a_non_leader_shows_the_leaders_pr_badge_and_lens() {
    let (mut app, db) = app_with(1);
    let x = app.home.snap.acts[0].clone();
    // The leader's batch stored the full status.
    db.activity_state_put(x.id, &kinds::watch_pr::as_item(&green(), NOW))
        .unwrap();
    app.home.snap = Arc::new(Snapshot {
        now: NOW,
        ..db.snapshot().unwrap()
    });
    let peer = |nonce: &str, started| Peer {
        nonce: nonce.into(),
        name: format!("demo-{nonce}"),
        profile: "work".into(),
        pid: 4242,
        started_ms: started,
        beat_ms: NOW * 1000,
        sessions: vec![],
    };
    app.lanes.instances.snap = Some(Arc::new(Instances {
        me: "b".into(),
        peers: vec![peer("a", 1), peer("b", 2)],
        at_ms: NOW * 1000,
        ok: true,
    }));
    poll::refresh(&mut app);
    // The PR cache the lens shares holds it; the badge is the PR badge.
    assert_eq!(
        app.lanes
            .status_cache
            .pr
            .get(&x.key)
            .and_then(|(s, _)| s.clone()),
        Some(green())
    );
    let b = views::lanes::status::badge(&app, &x);
    assert_eq!(b, views::status::pr(&green(), false));
}

#[test]
fn a_panicking_reader_still_ends_the_batch() {
    fn boom(_: &dyn Store, _: &neil_storage::ActivityRow) -> Polled {
        panic!("reader failed")
    }
    let (app, _) = app_with(1);
    let x = app.home.snap.acts[0].clone();
    let want = vec![(x, poll::PollReq::new(boom))];
    let n = std::sync::atomic::AtomicUsize::new(0);
    let store = Slow {
        db: Db::open_in_memory().unwrap(),
        delay: Duration::ZERO,
        reads: Default::default(),
    };
    poll::run_batch(&store, want, NOW, &|m| {
        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(format!("{m:?}").contains("Poll"), "{m:?}");
    });
    assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[test]
fn one_source_watched_twice_is_one_read() {
    let (mut app, _) = app_with(3);
    // Two rows of the same PR (another project, the same key).
    let mut acts = app.home.snap.acts.clone();
    let mut dup = acts[0].clone();
    dup.id = 999;
    acts.push(dup.clone());
    app.home.snap = Arc::new(Snapshot {
        acts,
        ..(*app.home.snap).clone()
    });
    let d = poll::due(&app);
    assert_eq!(d.iter().filter(|(x, _)| x.key == dup.key).count(), 1);
}
