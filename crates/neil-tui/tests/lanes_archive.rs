//! Archiving from the lanes: every activity kind and projects (`x`), the rows leave the
//! lists, what runs behind them stops, and a refresh does not bring them back.
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db, WatchPrRow};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::{Msg as L, rows::ASel};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

struct P(App, Arc<Db>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for op in std::mem::take(&mut self.0.lanes.pending) {
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
            views::update(&mut self.0, loaded(&self.1), fx);
        }
    }
    fn view(&self) -> Node<Msg> {
        self.0.view()
    }
    fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
        self.0.key(k, kitty)
    }
    fn intercept(&self, k: &KeyEvent, kitty: bool, f: Option<&str>) -> Option<Msg> {
        self.0.intercept(k, kitty, f)
    }
    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        self.0.text_key(k)
    }
    fn typing(&self) -> bool {
        self.0.typing()
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
    }
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

fn act(kind: K, key: &str, parent: Option<(K, &str)>) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: format!("title of {key}"),
        repo: Some("acme/billing".into()),
        account: None,
        parent: parent.map(|(k, p)| (k, p.into())),
    }
}

/// A project "Billing" holding one activity of `kind` (plus `kids`), selected in Activities.
fn rig(items: &[NewActivity], key: &str, kind: K) -> (TestLoop<P>, Arc<Db>, i64) {
    let db = Db::open_in_memory().unwrap();
    db.activities_sync(items, 1_000).unwrap();
    let p = db.project_create_under("Billing", None, 1_000).unwrap();
    let id = db.activity_by_key(kind, key).unwrap().unwrap().id;
    db.activity_file(id, Some(p), 1_000).unwrap();
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db.clone()), 120, 40);
    t.msg(Msg::Home(H::Reload));
    t.core.app.0.lanes.proj = Some(p);
    t.core.app.0.lanes.act = Some(ASel::Act(id));
    t.press("tab");
    t.msg(Msg::Home(H::Reload));
    (t, db, id)
}

/// Archives with `x`; the activity (and its children) leave every list for good.
fn archived(items: &[NewActivity], key: &str, kind: K) -> (TestLoop<P>, Arc<Db>) {
    let (mut t, db, id) = rig(items, key, kind);
    assert!(
        t.render().contains(&format!("title of {key}")),
        "{}",
        t.render()
    );
    t.press("x");
    let status = t.core.app.0.lanes.status.clone();
    assert!(status.starts_with("Archived"), "{status}");
    // The lane is empty (the status line still names it).
    assert!(
        views::lanes::act_rows(&t.core.app.0).0.is_empty(),
        "{}",
        t.render()
    );
    assert!(
        db.activities(ActivityScope::All)
            .unwrap()
            .iter()
            .all(|a| a.id != id)
    );
    // The next refresh derives it again; it stays archived.
    db.activities_sync(items, 2_000).unwrap();
    t.msg(Msg::Home(H::Reload));
    assert!(
        db.activities(ActivityScope::All)
            .unwrap()
            .iter()
            .all(|a| a.id != id)
    );
    (t, db)
}

#[test]
fn archive_a_local_session_with_its_terminal_and_pr() {
    let items = [
        act(K::Local, "l1", None),
        act(K::Terminal, "l1/0", Some((K::Local, "l1"))),
        act(K::Pr, "acme/billing#3", Some((K::Local, "l1"))),
    ];
    let (_, db) = archived(&items, "l1", K::Local);
    assert!(db.activities(ActivityScope::All).unwrap().is_empty());
}

#[test]
fn archive_a_cloud_session() {
    archived(&[act(K::Cloud, "c1", None)], "c1", K::Cloud);
}

#[test]
fn archive_a_terminal_activity() {
    archived(
        &[act(K::Terminal, "terminal:1", None)],
        "terminal:1",
        K::Terminal,
    );
}

#[test]
fn archive_a_discovered_session_archives_the_stored_session_too() {
    use neil_core::Light;
    use neil_storage::{SessionRow, SessionStatus};
    let items = [act(K::Local, "disc1", None)];
    let (mut t, db, _) = rig(&items, "disc1", K::Local);
    let id: neil_core::SessionId = "disc1".parse().unwrap();
    db.insert_session(&SessionRow {
        id: id.clone(),
        parent_id: None,
        env_id: "default".into(),
        repo: None,
        title: "t".into(),
        status: SessionStatus::Exited,
        state: "unknown".into(),
        light: Light::Green,
        pid: None,
        cloud_session_id: None,
        prompt_sha: "x".into(),
        created_at: 1,
        updated_at: 1,
        archived_at: None,
        profile: "default".into(),
        location: "local".into(),
        work_dir: None,
        agent: "claude".into(),
    })
    .unwrap();
    t.press("x");
    assert!(db.get_session(&id).unwrap().archived_at.is_some());
    assert!(views::lanes::act_rows(&t.core.app.0).0.is_empty());
}

#[test]
fn archive_a_watched_pr_stops_polling_it() {
    let items = [act(K::WatchPr, "acme/billing#12", None)];
    let (mut t, db, id) = rig(&items, "acme/billing#12", K::WatchPr);
    db.upsert_watch_pr(&WatchPrRow {
        repo: "acme/billing".into(),
        number: 12,
        source: "s".into(),
        title: "t".into(),
        url: "u".into(),
        author: "a".into(),
        mine: true,
        draft: false,
        head_sha: "x".into(),
        ready: false,
        reasons: String::new(),
        updated_at: 1,
        fetched_at: 1,
    })
    .unwrap();
    t.press("x");
    assert!(db.list_watch_prs().unwrap().is_empty());
    assert!(
        db.activities(ActivityScope::All)
            .unwrap()
            .iter()
            .all(|a| a.id != id)
    );
}

#[test]
fn archive_a_command_watch_so_the_scheduler_no_longer_sees_it() {
    let (t, db) = archived(&[act(K::WatchCmd, "watch1", None)], "watch1", K::WatchCmd);
    let _ = t;
    // The scheduler loads watches from the listed activities: none is left.
    assert!(
        db.activities(ActivityScope::All)
            .unwrap()
            .iter()
            .all(|a| a.kind != K::WatchCmd)
    );
}

#[test]
fn archive_a_project_takes_its_sub_projects_and_activities() {
    let db = Db::open_in_memory().unwrap();
    db.activities_sync(&[act(K::Local, "l1", None), act(K::Cloud, "c1", None)], 1)
        .unwrap();
    let b = db.project_create_under("Billing", None, 1).unwrap();
    let s = db.project_create_under("API", Some(b), 1).unwrap();
    let id = |k, key: &str| db.activity_by_key(k, key).unwrap().unwrap().id;
    db.activity_file(id(K::Local, "l1"), Some(b), 1).unwrap();
    db.activity_file(id(K::Cloud, "c1"), Some(s), 1).unwrap();
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db.clone()), 120, 40);
    t.msg(Msg::Home(H::Reload));
    t.core.app.0.lanes.proj = Some(b);
    // `x` asks first; Esc keeps everything.
    t.press("x");
    assert!(
        t.render().contains("Archive project Billing"),
        "{}",
        t.render()
    );
    t.press("esc");
    assert_eq!(
        db.projects_all()
            .unwrap()
            .iter()
            .filter(|p| p.archived_at.is_some())
            .count(),
        0
    );
    t.press("x").press("y");
    assert!(t.core.app.0.lanes.status.starts_with("Archived project"));
    let all = db.projects_all().unwrap();
    assert!(all.iter().all(|p| p.archived_at.is_some()));
    assert!(db.activities(ActivityScope::All).unwrap().is_empty());
    assert!(
        views::lanes::project_rows(&t.core.app.0).0.is_empty(),
        "{}",
        t.render()
    );
}

#[test]
fn archive_in_the_activities_lane_asks_nothing_for_a_group() {
    // A sub-project group row is not an activity: `x` does nothing there.
    let db = Db::open_in_memory().unwrap();
    let b = db.project_create_under("Billing", None, 1).unwrap();
    let s = db.project_create_under("API", Some(b), 1).unwrap();
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db.clone()), 120, 40);
    t.msg(Msg::Home(H::Reload));
    t.core.app.0.lanes.proj = Some(b);
    t.core.app.0.lanes.act = Some(ASel::Group(s));
    t.press("tab").press("x");
    assert!(
        db.projects_all()
            .unwrap()
            .iter()
            .all(|p| p.archived_at.is_none())
    );
}

// ---- the Details lane of a command watch: its live output ----

#[test]
fn a_command_watch_shows_its_output_and_exit_status_and_follows_the_end() {
    let (mut t, db, id) = rig(&[act(K::WatchCmd, "watch1", None)], "watch1", K::WatchCmd);
    // Nothing ran yet.
    assert!(t.render().contains("no run yet"), "{}", t.render());
    db.activity_log_add(id, 3600, "start", "").unwrap();
    db.activity_log_add(id, 3600, "out", "first line\n")
        .unwrap();
    db.activity_log_add(id, 3600, "err", "warn: demo\n")
        .unwrap();
    db.activity_log_add(id, 3601, "exit", "exit 2").unwrap();
    t.msg(Msg::Home(H::Reload));
    let r = t.render();
    for want in ["first line", "! warn: demo", "exit 2", "last run: exit 2"] {
        assert!(r.contains(want), "{want}\n{r}");
    }
    // A long run: the view follows the newest line; PageUp leaves it, End comes back.
    db.activity_log_add(id, 3700, "start", "").unwrap();
    for i in 0..80 {
        db.activity_log_add(id, 3700, "out", &format!("row {i}\n"))
            .unwrap();
    }
    t.msg(Msg::Home(H::Reload));
    t.msg(Msg::Home(H::Reload));
    let r = t.render();
    assert!(
        r.contains("row 79") && !r.contains("row 0\n") && r.contains("running since"),
        "{r}"
    );
    t.press("tab").press("pageup");
    assert!(!t.render().contains("row 79"), "{}", t.render());
    t.press("end");
    t.msg(Msg::Home(H::Reload));
    assert!(t.render().contains("row 79"), "{}", t.render());
    // New output while at the end keeps following.
    db.activity_log_add(id, 3701, "out", "row 80\n").unwrap();
    t.msg(Msg::Home(H::Reload));
    t.msg(Msg::Home(H::Reload));
    assert!(t.render().contains("row 80"), "{}", t.render());
}
