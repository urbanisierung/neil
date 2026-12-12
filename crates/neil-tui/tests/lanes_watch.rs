//! Watches and the command palette (docs/WATCHES.md, lane `tui12-watch`): a service row
//! whose output a parser reads shows that reading on the row and as a table in Details,
//! needs you when it goes bad; `!` starts a saved or typed command, newest first. Demo data
//! only (namespace `demo`, pods `widgets-*`). Snapshots: `tests/snapshots/lanes_watch/`.
use neil_core::commands::{Command, Mode as CmdMode, Source};
use neil_core::project::{ActivityId, ActivityKind as K, NewActivity, ProjectId};
use neil_core::watch::{Parser, Watcher};
use neil_orchestrator::service::{Act, Mode, Phase, View};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, rows::ASel};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_797_000_000;
const PODS_W: &str = include_str!("../../neil-core/tests/fixtures/watch/kubectl_pods_w.txt");
const ROLL_OK: &str = include_str!("../../neil-core/tests/fixtures/watch/kubectl_rollout_ok.txt");

struct Demo {
    db: Db,
    services: Mutex<Vec<(ActivityId, View)>>,
    acts: Mutex<Vec<(ActivityId, Act)>>,
    ran: Mutex<Vec<(ProjectId, Command, Option<String>)>>,
    saved: Vec<Command>,
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
        Ok(Snapshot {
            services: self.services.lock().unwrap().clone(),
            now: NOW,
            ..self.db.snapshot()?
        })
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, r: &[String]) -> Result<ProjectId, String> {
        self.db.create_project(n, note, r)
    }
    fn service(&self, a: ActivityId, act: Act) -> Result<String, String> {
        self.acts.lock().unwrap().push((a, act));
        Ok("Restarting the service".into())
    }
    fn commands(
        &self,
        _project: &str,
        _repos: &[String],
    ) -> Result<(Vec<Command>, Option<String>), String> {
        Ok((self.saved.clone(), None))
    }
    fn run_command(
        &self,
        p: ProjectId,
        c: &Command,
        repo: Option<String>,
    ) -> Result<String, String> {
        self.ran.lock().unwrap().push((p, c.clone(), repo));
        Ok(format!("Running {}", c.name))
    }
}

struct P(App, Arc<Demo>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |s: &Demo| Msg::Home(H::Loaded(s.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        // The palette's job (the test loop has no job runner).
        let jobs = (self.0.lanes.commands.as_mut()).map(|s| std::mem::take(&mut s.pending));
        for j in jobs.unwrap_or_default() {
            let out = std::cell::RefCell::new(vec![]);
            views::lanes::commands::run(j, self.1.as_ref(), &|m| out.borrow_mut().push(m));
            for m in out.into_inner() {
                views::update(&mut self.0, views::lanes::commands::wrap(m), fx);
            }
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
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

/// What the parser reads from a recorded output.
fn read(p: Parser, out: &str, once: bool, code: Option<i32>, cmd: (&str, &str)) -> View {
    let mut w = Watcher::new(p, &[], &[], once).unwrap();
    for l in out.lines() {
        w.feed(l);
    }
    if let Some(c) = code {
        w.finish(c);
    }
    View {
        phase: code.map_or(Phase::Up, Phase::Exited),
        mode: if once { Mode::Once } else { Mode::Keep },
        started_at: Some(NOW - 300),
        dir: "~/src/widgets".into(),
        lines: out.lines().map(String::from).collect::<Vec<_>>().into(),
        watch: w.summary(),
        name: Some(cmd.0.into()),
        line: cmd.1.into(),
        ..Default::default()
    }
}

fn cmd(name: &str, argv: &str, mode: CmdMode, source: Source) -> Command {
    Command {
        name: name.into(),
        argv: argv.split_whitespace().map(String::from).collect(),
        project: None,
        cwd: None,
        mode,
        parser: None,
        ok: vec![],
        fail: vec![],
        source,
    }
}

/// Project Widgets with two command rows: `rollout` (older, done) and `pods` (newest, a
/// pod in CrashLoopBackOff). Saved: `pods` (shown once, as recent), `logs`, `compose` (repo).
fn demo() -> (Arc<Demo>, ProjectId, Vec<ActivityId>) {
    let db = Db::open_in_memory().unwrap();
    let p = db
        .create_project("Widgets", "", &["acme/widgets".to_string()])
        .unwrap();
    for (key, title, at) in [
        ("cmd:1:rollout", "rollout", 1_000),
        ("cmd:1:pods", "pods", 2_000),
    ] {
        db.activities_sync(
            &[NewActivity {
                kind: K::Service,
                key: key.into(),
                title: title.into(),
                repo: Some("acme/widgets".into()),
                account: None,
                parent: None,
            }],
            at,
        )
        .unwrap();
    }
    let all = db.activities(ActivityScope::All).unwrap();
    for a in &all {
        db.activity_file(a.id, Some(p), a.updated_at).unwrap();
    }
    let id = |k: &str| all.iter().find(|a| a.key == k).unwrap().id;
    let ids = vec![id("cmd:1:pods"), id("cmd:1:rollout")];
    let services = vec![
        (
            ids[0],
            read(
                Parser::KubectlPods,
                PODS_W,
                false,
                None,
                ("pods", "kubectl get pods -n demo -w"),
            ),
        ),
        (
            ids[1],
            read(
                Parser::KubectlRollout,
                ROLL_OK,
                true,
                Some(0),
                (
                    "rollout",
                    "kubectl rollout status deploy/widgets-api -n demo",
                ),
            ),
        ),
    ];
    let saved = vec![
        cmd(
            "pods",
            "kubectl get pods -n demo -w",
            CmdMode::Watch,
            Source::User,
        ),
        cmd(
            "logs",
            "kubectl logs -f deploy/widgets-api -n demo",
            CmdMode::Watch,
            Source::User,
        ),
        cmd("compose", "docker compose ps", CmdMode::Once, Source::Repo),
    ];
    let d = Arc::new(Demo {
        db,
        services: Mutex::new(services),
        acts: Mutex::default(),
        ran: Mutex::default(),
        saved,
    });
    (d, p, ids)
}

fn at(c: u16, r: u16) -> (TestLoop<P>, Arc<Demo>, ProjectId, Vec<ActivityId>) {
    let (d, p, ids) = demo();
    let mut app = App::with_fleet(Fleet::demo(0));
    app.home.store = Some(d.clone());
    app.lanes.on = true;
    app.clock = std::rc::Rc::new(|| NOW * 1000);
    let mut t = TestLoop::new(P(app, d.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    select_project(&mut t, p);
    t.press("tab");
    (t, d, p, ids)
}

fn select_project(t: &mut TestLoop<P>, p: ProjectId) {
    for i in 0..20 {
        if views::lanes::project(&t.core.app.0) == Some(p) {
            return;
        }
        t.msg(Msg::Lanes(L::SelProject(i)));
    }
    panic!("project {p} not found");
}

fn select(t: &mut TestLoop<P>, a: ActivityId) {
    for i in 0..40 {
        if views::lanes::selected(&t.core.app.0) == Some(ASel::Act(a)) {
            return;
        }
        t.msg(Msg::Lanes(L::SelAct(i)));
    }
    panic!("row {a} not found");
}

fn badge(t: &TestLoop<P>, a: ActivityId) -> neil_tui::views::status::Badge {
    let x = (t.core.app.0.home.snap.acts.iter())
        .find(|x| x.id == a)
        .unwrap()
        .clone();
    views::lanes::status::badge(&t.core.app.0, &x)
}

#[test]
fn a_bad_pod_shows_on_the_row_and_needs_you() {
    let (t, _, _, ids) = at(120, 40);
    let b = badge(&t, ids[0]);
    assert_eq!(b.glyphs(), "!✗");
    assert!(b.needs);
    assert_eq!(
        b.row.as_deref(),
        Some("pods · 3 pods · 2 ready · 1 CrashLoopBackOff · 1 restart")
    );
    let r = badge(&t, ids[1]);
    assert_eq!(r.glyphs(), " ✓");
    assert!(!r.needs);
    let s = t.render();
    assert!(s.contains("pods · 3 pods · 2 ready"), "{s}");
}

#[test]
fn details_show_the_reading_as_a_table() {
    let (mut t, _, _, ids) = at(200, 60);
    select(&mut t, ids[0]);
    let s = t.render();
    for want in [
        "$ kubectl get pods -n demo -w",
        "Watch      3 pods · 2 ready · 1 CrashLoopBackOff · 1 restart",
        "NAME",
        "RESTARTS",
        "widgets-worker-6b7c8d9f-p4r5s  0/1    CrashLoopBackOff  1 (3s ago)",
    ] {
        assert!(s.contains(want), "{want:?} missing:\n{s}");
    }
    select(&mut t, ids[1]);
    assert!(
        t.render()
            .contains("last: deployment \"widgets-api\" successfully rolled out")
    );
}

#[test]
fn bang_enter_reruns_the_newest_command() {
    let (mut t, d, _, ids) = at(120, 40);
    t.press("!");
    let s = t.render();
    assert!(s.contains("Run a command"), "{s}");
    let (a, b, c) = (s.find("↺ pods"), s.find("↺ rollout"), s.find("logs"));
    assert!(a < b && b < c, "recent first, newest first:\n{s}");
    assert!(s.contains("compose"), "{s}");
    t.press("enter");
    assert_eq!(*d.acts.lock().unwrap(), [(ids[0], Act::Restart)]);
    assert!(t.core.app.0.lanes.commands.is_none());
}

#[test]
fn typing_filters_and_enter_runs_a_saved_command() {
    let (mut t, d, p, _) = at(120, 40);
    t.press("!");
    t.type_text("compo");
    t.press("enter");
    let ran = d.ran.lock().unwrap().clone();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].0, p);
    assert_eq!(ran[0].1.name, "compose");
    assert_eq!(ran[0].1.source, Source::Repo);
    assert_eq!(ran[0].2.as_deref(), Some("acme/widgets"));
}

#[test]
fn a_typed_command_runs_as_typed_without_a_shell() {
    let (mut t, d, _, _) = at(120, 40);
    t.press("!");
    t.type_text("once: kubectl rollout status deploy/widgets-web -n demo");
    // Nothing saved matches every letter: the typed line is the last entry; go there.
    for _ in 0..6 {
        t.press("down");
    }
    t.press("enter");
    let ran = d.ran.lock().unwrap().clone();
    assert_eq!(ran.len(), 1, "{:?}", t.core.app.0.lanes.status);
    let c = &ran[0].1;
    assert_eq!(c.argv[0], "kubectl");
    assert_eq!(c.argv.len(), 6);
    assert_eq!(c.mode, CmdMode::Once);
}

#[test]
fn esc_closes_and_typing_does_not_reach_the_lanes() {
    let (mut t, d, _, _) = at(120, 40);
    t.press("!");
    // `x` would archive and `s` would start a service outside the palette.
    t.type_text("xs");
    assert!(d.acts.lock().unwrap().is_empty());
    assert_eq!(t.core.app.0.lanes.commands.as_ref().unwrap().query, "xs");
    t.press("esc");
    assert!(t.core.app.0.lanes.commands.is_none());
}

#[test]
fn snapshots() {
    use neil_tui::ui::ColorDepth;
    for (c, r) in [(80, 24), (120, 40)] {
        let (mut t, _, _, ids) = at(c, r);
        t.core.theme = t.core.theme.quantize(ColorDepth::None);
        select(&mut t, ids[0]);
        t.input(neil_tui::rt::Input::Resize(c, r));
        t.snapshot("lanes_watch", &format!("watch_{c}x{r}"));
        t.press("!");
        t.snapshot("lanes_watch", &format!("palette_{c}x{r}"));
    }
}
