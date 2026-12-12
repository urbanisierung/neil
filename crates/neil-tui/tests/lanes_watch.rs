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

/// Your config: comments the editor must keep.
const CONFIG: &str = r#"# Widgets commands
[global]
x = 1

# pods in the demo namespace
[[command]]
name = "pods"
argv = ["kubectl", "get", "pods", "-n", "demo", "-w"]

[[command]]
name = "logs"  # follow the api
argv = ["kubectl", "logs", "-f", "deploy/widgets-api", "-n", "demo"]
"#;

struct Demo {
    db: Db,
    services: Mutex<Vec<(ActivityId, View)>>,
    acts: Mutex<Vec<(ActivityId, Act)>>,
    ran: Mutex<Vec<(ProjectId, Command, Option<String>)>>,
    /// Your config file (a temp one) and the repo's commands.
    cfg: std::path::PathBuf,
    _dir: tempfile::TempDir,
    repo: Vec<Command>,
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
        let mut v = neil_core::commands::parse_user(&std::fs::read_to_string(&self.cfg).unwrap())?;
        v.extend(self.repo.clone());
        Ok((v, None))
    }
    fn edit_command(&self, e: &neil_core::commands::Edit) -> Result<String, String> {
        let out = e.apply(&std::fs::read_to_string(&self.cfg).unwrap())?;
        neil_core::onboard::write::write(&self.cfg, &out).map_err(|e| e.to_string())?;
        Ok(e.done())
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
        // (An edit queues a reload: take jobs until none is left.)
        while let Some(jobs) = (self.0.lanes.commands.as_mut())
            .map(|s| std::mem::take(&mut s.pending))
            .filter(|j| !j.is_empty())
        {
            for j in jobs {
                let out = std::cell::RefCell::new(vec![]);
                views::lanes::commands::run(j, self.1.as_ref(), &|m| out.borrow_mut().push(m));
                for m in out.into_inner() {
                    views::update(&mut self.0, views::lanes::commands::wrap(m), fx);
                }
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
        every: None,
        notify: neil_core::commands::Notify::On,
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
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("neil.toml");
    std::fs::write(&cfg, CONFIG).unwrap();
    let repo = vec![cmd(
        "compose",
        "docker compose ps",
        CmdMode::Once,
        Source::Repo,
    )];
    let d = Arc::new(Demo {
        db,
        services: Mutex::new(services),
        acts: Mutex::default(),
        ran: Mutex::default(),
        cfg,
        _dir: dir,
        repo,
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

fn cfg_text(d: &Demo) -> String {
    std::fs::read_to_string(&d.cfg).unwrap()
}

#[test]
fn palette_rows_show_the_live_state_of_a_running_command() {
    let (mut t, _, _, _) = at(120, 40);
    t.press("!");
    let s = t.render();
    // `pods` has a bad pod, `rollout` is done; `logs` has no row: its command line shows.
    let line = |w: &str| {
        s.lines()
            .find(|l| l.contains(w))
            .unwrap_or_default()
            .to_string()
    };
    let pods = line("↺ pods");
    assert!(
        pods.contains("✗") && pods.contains("3 pods · 2 ready"),
        "{s}"
    );
    let roll = line("↺ rollout");
    assert!(roll.contains("✓") && roll.contains("deployment"), "{s}");
    let logs = line("logs");
    assert!(
        logs.contains("$ kubectl logs") && !logs.contains('✗'),
        "{s}"
    );
}

#[test]
fn ctrl_e_edits_a_saved_command_in_your_config_only() {
    let (mut t, d, _, _) = at(120, 40);
    t.press("!");
    t.type_text("logs");
    t.press("ctrl+e");
    let s = t.render();
    assert!(
        s.contains("Edit command") && s.contains("kubectl logs -f"),
        "{s}"
    );
    // Name, then the command: add a flag; kind once; every 30s.
    t.press("down");
    t.type_text(" --tail=20");
    t.press("down");
    t.press("space");
    t.press("down");
    t.type_text("30s");
    t.press("enter");
    let text = cfg_text(&d);
    let err = (t.core.app.0.lanes.commands.as_ref()).and_then(|s| s.form.as_ref()?.err.clone());
    assert!(err.is_none(), "{err:?}");
    assert!(text.contains("# Widgets commands") && text.contains("# pods in the demo namespace"));
    assert!(text.contains("name = \"logs\"  # follow the api"), "{text}");
    assert!(
        text.contains("\"--tail=20\"") && text.contains("kind = \"once\""),
        "{text}"
    );
    assert!(text.contains("every = \"30s\""), "{text}");
    assert!(text.contains("x = 1"));
    // The form closed and the list was read again.
    let st = t.core.app.0.lanes.commands.as_ref().unwrap();
    assert!(st.form.is_none());
    let logs = (st.saved.iter().flatten())
        .find(|c| c.name == "logs")
        .unwrap();
    assert_eq!(logs.every, Some(30));
    assert_eq!(logs.argv.last().map(String::as_str), Some("--tail=20"));
}

#[test]
fn a_bad_edit_stays_in_the_form_and_writes_nothing() {
    let (mut t, d, _, _) = at(120, 40);
    let before = cfg_text(&d);
    t.press("!");
    t.type_text("logs");
    t.press("ctrl+e");
    t.type_text("!");
    t.press("enter");
    let st = t.core.app.0.lanes.commands.as_ref().unwrap();
    assert!(st.form.as_ref().is_some_and(|f| f.err.is_some() && !f.busy));
    assert_eq!(cfg_text(&d), before);
    t.press("esc");
    assert!(t.core.app.0.lanes.commands.as_ref().unwrap().form.is_none());
}

#[test]
fn ctrl_n_adds_and_ctrl_d_twice_deletes() {
    let (mut t, d, _, _) = at(120, 40);
    t.press("!");
    t.press("ctrl+n");
    t.type_text("top");
    t.press("down");
    t.type_text("top -b -n1");
    t.press("enter");
    assert!(
        cfg_text(&d).contains("name = \"top\"\nargv = [\"top\", \"-b\", \"-n1\"]"),
        "{}",
        cfg_text(&d)
    );
    t.type_text("top");
    t.press("ctrl+e");
    t.press("ctrl+d");
    assert!(cfg_text(&d).contains("name = \"top\""), "asks first");
    t.press("ctrl+d");
    let text = cfg_text(&d);
    assert!(
        !text.contains("top") && text.contains("# pods in the demo namespace"),
        "{text}"
    );
    assert!(t.core.app.0.lanes.commands.as_ref().unwrap().form.is_none());
}

#[test]
fn repo_commands_are_read_only_here_and_copy_to_your_config() {
    let (mut t, d, _, _) = at(120, 40);
    t.press("!");
    t.type_text("compose");
    t.press("ctrl+e");
    let s = t.render();
    assert!(
        s.contains("Copy to your config") && s.contains("repo command: read only"),
        "{s}"
    );
    assert!(!cfg_text(&d).contains("compose"));
    t.press("enter");
    let text = cfg_text(&d);
    assert!(
        text.contains("name = \"compose\"") && text.contains("kind = \"once\""),
        "{text}"
    );
    assert!(!d.cfg.with_file_name("commands.toml").exists());
}

#[test]
fn edit_form_snapshot() {
    use neil_tui::ui::ColorDepth;
    let (mut t, _, _, _) = at(80, 24);
    t.core.theme = t.core.theme.quantize(ColorDepth::None);
    t.press("!");
    t.type_text("logs");
    t.press("ctrl+e");
    t.snapshot("lanes_watch", "edit_80x24");
}

/// `project:<name>` in the `!` palette limits the saved commands to a declared Claude Code
/// project: the commands that name it or one of its repositories (none other, no recent
/// rows), and the rest of the query filters as always.
#[test]
fn project_filter_limits_the_saved_commands_to_a_declared_project() {
    use views::lanes::commands::{Entry, State, entries, split_project};
    let (mut t, _, _, _) = at(120, 40);
    t.core.app.0.host.cfg = Arc::new(neil_core::config::Config {
        project: vec![neil_core::config::ProjectEntry {
            name: "Widgets".into(),
            url: "https://claude.ai/code/proj_acme_widgets".into(),
            repos: vec!["acme/widgets".into()],
            dirs: vec![],
        }],
        ..Default::default()
    });
    let mut by_repo = cmd("pods-api", "kubectl get pods", CmdMode::Watch, Source::User);
    by_repo.project = Some("acme/widgets".into());
    let mut by_name = cmd("logs-api", "kubectl logs", CmdMode::Watch, Source::User);
    by_name.project = Some("widgets".into());
    let mut other = cmd("other", "ls", CmdMode::Once, Source::User);
    other.project = Some("acme/other".into());
    let global = cmd("global", "uptime", CmdMode::Once, Source::User);
    let st = |q: &str| State {
        query: q.into(),
        saved: Some(vec![
            by_repo.clone(),
            by_name.clone(),
            other.clone(),
            global.clone(),
        ]),
        ..Default::default()
    };
    let names = |q: &str| -> Vec<String> {
        entries(&t.core.app.0, &st(q))
            .into_iter()
            .filter_map(|e| match e {
                Entry::Saved(c) => Some(c.name),
                _ => None,
            })
            .collect()
    };
    assert_eq!(names("project:Widgets"), ["pods-api", "logs-api"]);
    assert_eq!(names("project:widgets logs"), ["logs-api"]);
    assert_eq!(names("project:\"Widgets\" pods"), ["pods-api"]);
    // An unknown project shows no saved command; no prefix shows all of them.
    assert!(names("project:Nope").is_empty());
    assert_eq!(names("").len(), 4);
    // No recent rows under a project filter (they belong to the selected project).
    assert!(
        !entries(&t.core.app.0, &st("project:Widgets"))
            .iter()
            .any(|e| matches!(e, Entry::Recent(..)))
    );
    assert_eq!(
        split_project("project:\"My App\" x y"),
        (Some("My App"), "x y")
    );
    assert_eq!(split_project("pods"), (None, "pods"));
    assert_eq!(split_project("project:"), (None, ""));
}
