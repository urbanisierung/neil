//! The Run kind (`tui10-run`, docs/design/tui/12-activities-r3-plan.md §2.3): rows of
//! workflow runs, "needs you" until seen or a newer green run, the 30 s / 120 s cadence, the
//! failed log, one notification per new failure, the brief that is shown before anything
//! starts. Demo data only (acme/widgets). Snapshots: `tests/snapshots/lanes_run/`.
use neil_core::kind::{ItemState, State};
use neil_core::plan::Step;
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_core::run::{RunLine, RunRead, RunSpec, item_state};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::kinds::poll::{self, Polled};
use neil_tui::views::lanes::kinds::{self, run};
use neil_tui::views::lanes::{Msg as L, rows::ASel};
use neil_tui::{Msg, views};
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_797_000_000;

fn line(id: u64, status: &str, conclusion: &str, ago: i64) -> RunLine {
    RunLine {
        id,
        status: status.into(),
        conclusion: conclusion.into(),
        branch: "main".into(),
        sha: format!("{id:07x}{:033}", 0),
        event: "push".into(),
        created_at: time::OffsetDateTime::from_unix_timestamp(NOW - ago)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap(),
        url: format!("https://github.com/acme/widgets/actions/runs/{id}"),
        ..Default::default()
    }
}

fn spec(w: &str) -> RunSpec {
    RunSpec {
        workflow: Some(w.into()),
        branch: "main".into(),
    }
}

/// The three demo rows: CI green, deploy running, nightly failed.
fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    let rows = [
        ("CI", vec![line(9012, "completed", "success", 600)], None),
        ("deploy", vec![line(9013, "in_progress", "", 120)], None),
        (
            "nightly",
            vec![
                line(9010, "completed", "failure", 14_400),
                line(9002, "completed", "success", 100_800),
            ],
            Some("test · cargo test"),
        ),
    ];
    for (w, runs, step) in rows {
        let s = spec(w);
        let a = NewActivity {
            kind: K::Run,
            key: s.key("acme/widgets"),
            title: s.title(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        };
        db.activities_sync(std::slice::from_ref(&a), 1_000).unwrap();
        let r = db.activity_by_key(K::Run, &a.key).unwrap().unwrap();
        db.activity_file(r.id, Some(p), 1_000).unwrap();
        db.activity_spec_put(r.id, &s.to_json().to_string())
            .unwrap();
        db.activity_state_put(r.id, &item_state(&runs, step, None, NOW))
            .unwrap();
    }
    db
}

fn app(db: &Db) -> App {
    let snap = Snapshot {
        now: NOW,
        ..db.snapshot().unwrap()
    };
    let mut app = App::with_fleet(Fleet::demo(0));
    app.home.snap = Arc::new(snap);
    app.home.loaded = true;
    app.lanes.on = true;
    app.clock = std::rc::Rc::new(|| NOW * 1000);
    app
}

fn row(app: &App, title: &str) -> neil_storage::ActivityRow {
    (app.home.snap.acts.iter())
        .find(|x| x.title == title)
        .unwrap_or_else(|| panic!("no row {title}"))
        .clone()
}

fn lane_rows(s: &str) -> Vec<String> {
    s.lines()
        .filter_map(|l| {
            let a = l.find('┃')?;
            let rest = &l[a + '┃'.len_utf8()..];
            let b = rest.find('┃')?;
            Some(rest[..b].to_string())
        })
        .filter(|x| !x.trim().is_empty())
        .collect()
}

#[test]
fn the_demo_rows_show_green_running_and_failed_in_two_columns_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = TestLoop::new(app(&db()), c, r);
        t.msg(Msg::Lanes(L::Focus(views::lanes::Lane::Activities)));
        let s = t.render();
        let rows = lane_rows(&s);
        for l in &rows {
            assert!(
                neil_tui::views::lanes::rows::columns(l) <= 2,
                "more than two columns: {l:?}"
            );
        }
        let find = |w: &str| {
            rows.iter()
                .find(|l| l.contains(w))
                .unwrap_or_else(|| panic!("{w}: {s}"))
                .clone()
        };
        // Colour never carries the meaning: the glyph and `!` do.
        // The title is cut in the narrow lane; the status is not.
        assert!(find("CI · main").contains('✓'), "{s}");
        assert!(find("deploy").contains('◔'), "{s}");
        let n = find("nightly");
        assert!(n.contains('✗'), "{n}");
        assert!(find("CI · main").contains('≫'), "the kind's mark");
        assert!(n.contains('!'), "needs you: {n}");
        t.snapshot("lanes_run", &format!("rows_{c}x{r}"));
    }
}

#[test]
fn a_failed_latest_run_needs_you_until_seen_or_a_newer_green_run() {
    let db = db();
    let mut t = TestLoop::new(app(&db), 120, 40);
    let x = row(&t.core.app, "nightly · main");
    // Not seen: it needs you, and `g` would reach it.
    let b = views::lanes::status::badge(&t.core.app, &x);
    assert!(b.needs, "{}", b.glyphs());
    // Selecting the row marks it seen: the `!` goes, the `✗` stays.
    let i = t
        .core
        .app
        .home
        .snap
        .acts
        .iter()
        .position(|a| a.id == x.id)
        .unwrap();
    for k in 0..=i {
        t.msg(Msg::Lanes(L::SelAct(k)));
    }
    assert_eq!(
        views::lanes::selected(&t.core.app),
        Some(ASel::Act(x.id)),
        "the row is selected"
    );
    let b = views::lanes::status::badge(&t.core.app, &x);
    assert!(!b.needs && b.glyphs().contains('✗'), "{}", b.glyphs());
    // A newer run that is red again is a new thing to see.
    let again = item_state(
        &[
            line(9020, "completed", "failure", 60),
            line(9010, "completed", "failure", 14_400),
        ],
        None,
        None,
        NOW,
    );
    t.msg(Msg::Lanes(L::Polled(
        x.id,
        x.key.clone(),
        Polled::Item(Some(again)),
    )));
    assert!(views::lanes::status::badge(&t.core.app, &x).needs);
    // A newer green run: nothing needs you.
    let green = item_state(
        &[
            line(9021, "completed", "success", 30),
            line(9020, "completed", "failure", 60),
        ],
        None,
        None,
        NOW,
    );
    t.msg(Msg::Lanes(L::Polled(
        x.id,
        x.key.clone(),
        Polled::Item(Some(green)),
    )));
    let b = views::lanes::status::badge(&t.core.app, &x);
    assert!(!b.needs && b.glyphs().contains('✓'), "{}", b.glyphs());
}

#[test]
fn the_cadence_is_30_s_while_running_and_120_s_otherwise() {
    let db = db();
    let mut app = app(&db);
    let (ci, deploy) = (row(&app, "CI · main"), row(&app, "deploy · main"));
    // Never read: all three are due.
    assert_eq!(poll::due(&app).len(), 3);
    for x in app.home.snap.acts.clone() {
        app.lanes.poll.at.insert(x.id, NOW);
    }
    let due_at = |app: &mut App, dt: i64| {
        app.home.snap = Arc::new(Snapshot {
            now: NOW + dt,
            ..(*app.home.snap).clone()
        });
        let mut v: Vec<String> = poll::due(app).into_iter().map(|(x, _)| x.title).collect();
        v.sort();
        v
    };
    assert!(due_at(&mut app, 29).is_empty());
    // Running: every 30 s (its state is `running`, stored by the last read).
    assert_eq!(due_at(&mut app, 30), vec![deploy.title.clone()]);
    assert_eq!(due_at(&mut app, 119), vec![deploy.title.clone()]);
    // The others wait for 120 s.
    let all = due_at(&mut app, 120);
    assert_eq!(all.len(), 3, "{all:?}");
    assert!(all.contains(&ci.title));
}

/// A store that reads from a script, counts notifications and keeps states in a database.
struct Fake {
    db: Db,
    runs: Mutex<Vec<RunRead>>,
    notes: Mutex<Vec<(String, String)>>,
    log: String,
}

impl Store for Fake {
    fn snapshot(&self) -> Result<Snapshot, String> {
        Ok(Snapshot {
            now: NOW,
            ..self.db.snapshot()?
        })
    }
    fn file(&self, _: i64, _: Option<i64>) -> Result<(), String> {
        Ok(())
    }
    fn create_project(&self, _: &str, _: &str, _: &[String]) -> Result<i64, String> {
        Err("no".into())
    }
    fn runs(&self, _a: i64, _repo: &str) -> Result<RunRead, String> {
        let mut v = self.runs.lock().unwrap();
        if v.len() > 1 {
            Ok(v.remove(0))
        } else {
            v.first().cloned().ok_or("gh is not installed".into())
        }
    }
    fn run_failed_step(&self, _repo: &str, _id: u64) -> Option<String> {
        Some("test · cargo test".into())
    }
    fn run_log(&self, _repo: &str, _id: u64) -> Result<String, String> {
        Ok(self.log.clone())
    }
    fn activity_state_get(&self, a: i64) -> Option<ItemState> {
        self.db.activity_state(a).ok().flatten()
    }
    fn activity_state_put(&self, a: i64, s: &ItemState) -> Result<(), String> {
        self.db.activity_state_put(a, s).map_err(|e| e.to_string())
    }
    fn notify_failure(&self, title: &str, body: &str) {
        self.notes.lock().unwrap().push((title.into(), body.into()));
    }
}

fn read_of(runs: Vec<RunLine>) -> RunRead {
    RunRead { runs, note: None }
}

/// Runs the poll's read of `x` against `s` once, as the batch does (storing the state).
fn poll_once(app: &App, s: &Fake, x: &neil_storage::ActivityRow) -> Option<ItemState> {
    let req = kinds::view_of(x.kind)
        .poll(app, x)
        .expect("a Run row polls");
    let v = (req.read)(s, x);
    let Polled::Item(st) = v else {
        panic!("an item")
    };
    if let Some(st) = &st {
        s.db.activity_state_put(x.id, st).unwrap();
    }
    st
}

fn fake(runs: Vec<RunRead>) -> (Fake, App) {
    let db = db();
    let app = app(&db);
    (
        Fake {
            db,
            runs: Mutex::new(runs),
            notes: Mutex::default(),
            log: neil_core::run::clean_log(
                "test\tcargo test\t2026-12-01T10:00:01Z error: boom\nmore\n",
                neil_core::run::LOG_CAP,
            ),
        },
        app,
    )
}

#[test]
fn one_notification_per_new_failure_and_none_for_the_baseline() {
    let red = |id| read_of(vec![line(id, "completed", "failure", 60)]);
    let ci_green = read_of(vec![line(9012, "completed", "success", 600)]);
    // CI starts green (stored), then goes red twice, the second time on a new run.
    let (s, app) = fake(vec![ci_green, red(9100), red(9100), red(9101)]);
    let x = row(&app, "CI · main");
    poll_once(&app, &s, &x);
    assert!(s.notes.lock().unwrap().is_empty(), "green: nothing");
    let st = poll_once(&app, &s, &x).unwrap();
    assert_eq!((st.state, st.needs), (State::Failed, true));
    assert_eq!(
        s.notes.lock().unwrap().len(),
        1,
        "a new failure notifies once"
    );
    poll_once(&app, &s, &x);
    assert_eq!(
        s.notes.lock().unwrap().len(),
        1,
        "the same failure never again"
    );
    poll_once(&app, &s, &x);
    assert_eq!(
        s.notes.lock().unwrap().len(),
        2,
        "a newer failed run is new"
    );
    let (title, body) = s.notes.lock().unwrap()[0].clone();
    assert!(title.contains("CI · main") && body.contains("acme/widgets"));
    // The failed step is read once per failed run.
    let st = poll_once(&app, &s, &x).unwrap();
    assert!(
        st.facts
            .contains(&("failed".into(), "test · cargo test".into()))
    );
}

#[test]
fn a_row_that_was_never_read_says_what_to_run_and_a_read_row_keeps_its_state() {
    let (s, app) = fake(vec![]);
    // `nightly` has a stored state: a failed read keeps it (None).
    let x = row(&app, "nightly · main");
    assert_eq!(poll_once(&app, &s, &x), None);
    // A row without any state gets a line instead of a blank.
    s.db.activity_state_put(x.id, &ItemState::default())
        .unwrap();
    let fresh = Db::open_in_memory().unwrap();
    let a = NewActivity {
        kind: K::Run,
        key: "acme/widgets:x:main".into(),
        title: "x · main".into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    };
    fresh.activities_sync(&[a], 1).unwrap();
    let r = fresh.activities(ActivityScope::All).unwrap().remove(0);
    let s2 = Fake {
        db: fresh,
        runs: Mutex::default(),
        notes: Mutex::default(),
        log: String::new(),
    };
    let st = poll_once(&app, &s2, &r).unwrap();
    assert_eq!(st.state, State::Unknown);
    assert!(st.text.contains("gh"), "{}", st.text);
}

#[test]
fn details_lead_with_the_failure_and_list_the_last_runs() {
    let mut t = TestLoop::new(app(&db()), 120, 40);
    let x = row(&t.core.app, "nightly · main");
    let i = t
        .core
        .app
        .home
        .snap
        .acts
        .iter()
        .position(|a| a.id == x.id)
        .unwrap();
    for k in 0..=i {
        t.msg(Msg::Lanes(L::SelAct(k)));
    }
    let s = t.render();
    let (f, r) = (s.find("Failed     test · cargo test"), s.find("Last runs"));
    assert!(f.is_some() && r.is_some() && f < r, "{s}");
    assert!(s.contains("Enter loads the failed log"), "{s}");
    assert!(s.contains("4 h ago") || s.contains("240 min ago"), "{s}");
    t.snapshot("lanes_run", "details_120x40");
}

#[test]
fn enter_loads_the_failed_log_and_it_scrolls_and_closes() {
    let (s, app) = fake(vec![]);
    let mut app = app;
    let x = row(&app, "nightly · main");
    app.home.store = Some(Arc::new(s));
    let mut t = TestLoop::new(app, 120, 40);
    let i = t
        .core
        .app
        .home
        .snap
        .acts
        .iter()
        .position(|a| a.id == x.id)
        .unwrap();
    for k in 0..=i {
        t.msg(Msg::Lanes(L::SelAct(k)));
    }
    t.msg(Msg::Lanes(L::Focus(views::lanes::Lane::Details)));
    t.press("enter");
    let s = t.render();
    assert!(s.contains("Failed log of run 9010"), "{s}");
    assert!(s.contains("test · cargo test │ error: boom"), "{s}");
    t.snapshot("lanes_run", "log_120x40");
    // `b` goes back to the runs; the CI row (not failed) has no log to load.
    t.press("b");
    assert!(t.render().contains("Last runs"));
    t.msg(Msg::Lanes(L::SelAct(0)));
    let ci = row(&t.core.app, "CI · main");
    t.msg(Msg::Lanes(L::RunKind(run::Msg::Load(ci.id))));
    assert!(t.core.app.lanes.status.contains("did not fail"));
}

#[test]
fn s_opens_the_brief_and_starts_nothing() {
    let (s, app) = fake(vec![]);
    let mut app = app;
    let x = row(&app, "nightly · main");
    app.home.store = Some(Arc::new(s));
    let mut t = TestLoop::new(app, 120, 40);
    let i = t
        .core
        .app
        .home
        .snap
        .acts
        .iter()
        .position(|a| a.id == x.id)
        .unwrap();
    for k in 0..=i {
        t.msg(Msg::Lanes(L::SelAct(k)));
    }
    t.press("s");
    let p = t.core.app.lanes.picker.as_ref().expect("the brief opens");
    let (_, text) = p.input.clone().unwrap();
    assert!(
        text.contains("nightly · main") && text.contains("acme/widgets"),
        "{text}"
    );
    assert!(text.contains("test · cargo test"), "{text}");
    assert!(text.chars().count() <= run::BRIEF_CAP);
    assert!(
        t.core.app.lanes.pending.is_empty(),
        "nothing started before Enter"
    );
    // The field is editable: a typed character lands in it.
    t.press("!");
    let (_, text2) = t
        .core
        .app
        .lanes
        .picker
        .as_ref()
        .unwrap()
        .input
        .clone()
        .unwrap();
    assert_eq!(text2.len(), text.len() + 1);
    // A row that is not failed has no brief.
    t.press("esc");
    t.msg(Msg::Lanes(L::SelAct(0)));
    t.press("s");
    assert!(t.core.app.lanes.picker.is_none());
}

#[test]
fn the_add_field_makes_one_generic_step_and_nothing_else() {
    let v = kinds::view_of(K::Run);
    assert_eq!(v.adds()[0].letter, 'r');
    let op = v.add_op(1, 'r', "acme/widgets CI@main", None).unwrap();
    let neil_tui::views::lanes::Op::Add(1, step) = op else {
        panic!("{op:?}")
    };
    let Step::AddItem {
        item,
        key,
        title,
        repo,
        spec,
    } = &step
    else {
        panic!("{step:?}")
    };
    assert_eq!(item, "run");
    assert_eq!(
        (key.as_str(), title.as_str()),
        ("acme/widgets:CI:main", "CI · main")
    );
    assert_eq!(repo.as_deref(), Some("acme/widgets"));
    assert_eq!(spec.as_ref().unwrap()["workflow"], "CI");
    let plan = neil_core::plan::Plan {
        title: "Watch CI".into(),
        summary: String::new(),
        steps: vec![step.clone()],
    };
    neil_core::plan::validate(&plan, &neil_core::plan::PlanContext::default()).unwrap();
    // One repository in the project: the repository may be left out.
    let op = v
        .add_op(1, 'r', "nightly@main", Some("acme/widgets".into()))
        .unwrap();
    assert!(format!("{op:?}").contains("acme/widgets:nightly:main"));
    assert!(v.add_op(1, 'r', "nightly@main", None).is_err());
    assert!(v.add_op(1, 'r', "", None).is_err());
}

#[test]
fn the_page_opens_through_a_checked_link() {
    let t = TestLoop::new(app(&db()), 120, 40);
    let x = row(&t.core.app, "nightly · main");
    match kinds::view_of(K::Run).target(&t.core.app, &x) {
        Ok(neil_tui::views::lanes::open::Target::Link(l)) => assert_eq!(
            l.checked_url().as_deref(),
            Some("https://github.com/acme/widgets/actions/runs/9010")
        ),
        _ => panic!("a run page"),
    }
}
