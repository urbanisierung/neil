//! Services in the lanes (docs/SERVICES.md, lane `tui10-service`): the badge of every
//! state, Details with the live output, the row's keys, the add form `a d` and its stored
//! spec, presence in another instance, and the frame time while a service floods output.
//! Demo data only (acme/widgets). Snapshots: `tests/snapshots/lanes_service/`.
use neil_core::instance::{Peer, Snapshot as Instances};
use neil_core::plan::Step;
use neil_core::project::{ActivityId, ActivityKind as K, NewActivity, ProjectId};
use neil_orchestrator::service::{Act, Mode, Phase, Spec, View};
use neil_storage::{ActivityScope, Db};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, rows::ASel};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const NOW: i64 = 1_797_000_000;

/// The Db, what the service host shows, and what the rows asked for.
struct Demo {
    db: Db,
    services: Mutex<Vec<(ActivityId, View)>>,
    acts: Mutex<Vec<(ActivityId, Act)>>,
    added: Mutex<Vec<Step>>,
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
        Ok("Service started".into())
    }
    fn add_activity(&self, _p: ProjectId, step: &Step) -> Result<String, String> {
        // What the executor checks before the row exists.
        if let Step::AddItem { spec: Some(v), .. } = step {
            neil_core::plan::check_item_spec(v)?;
        }
        self.added.lock().unwrap().push(step.clone());
        Ok("service added".into())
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

const ROWS: [(&str, &str); 5] = [
    ("keep acme/widgets npm run dev", "npm run dev"),
    ("once acme/widgets cargo test", "cargo test"),
    ("keep acme/widgets bacon check", "bacon check"),
    ("keep acme/widgets storybook dev", "storybook dev"),
    ("keep acme/widgets mkdocs serve", "mkdocs serve"),
];

fn lines(n: usize, from: usize) -> Arc<[String]> {
    (from..from + n)
        .map(|i| format!("[{i:05}] GET /src/main.ts 200 in 3 ms"))
        .collect::<Vec<_>>()
        .into()
}

fn up(port: Option<u16>, restarts: u32, out: Arc<[String]>) -> View {
    View {
        phase: Phase::Up,
        mode: Mode::Keep,
        restarts,
        port,
        started_at: Some(NOW - 125),
        dir: "~/src/widgets".into(),
        lines: out,
        ..Default::default()
    }
}

/// Five service rows of acme/widgets in one project: up with a port, a failed test run, a
/// watcher that restarted twice, one never started, one that runs in another instance.
fn demo() -> (Arc<Demo>, Vec<ActivityId>) {
    let db = Db::open_in_memory().unwrap();
    let rows: Vec<NewActivity> = ROWS
        .iter()
        .map(|(k, t)| NewActivity {
            kind: K::Service,
            key: (*k).into(),
            title: (*t).into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        })
        .collect();
    db.activities_sync(&rows, 1_000).unwrap();
    let p = db
        .create_project("Widgets", "", &["acme/widgets".to_string()])
        .unwrap();
    let all = db.activities(ActivityScope::All).unwrap();
    for a in &all {
        db.activity_file(a.id, Some(p), 1_000).unwrap();
    }
    let id = |k: &str| all.iter().find(|a| a.key == k).unwrap().id;
    let ids: Vec<ActivityId> = ROWS.iter().map(|(k, _)| id(k)).collect();
    let vite: Vec<String> = [
        "> widgets@1.0.0 dev",
        "> vite",
        "",
        "  VITE v5.4.0  ready in 312 ms",
        "",
        "  ➜  Local:   http://localhost:5173/",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let services = vec![
        (ids[0], up(Some(5173), 0, vite.into())),
        (
            ids[1],
            View {
                phase: Phase::Exited(101),
                mode: Mode::Once,
                started_at: Some(NOW - 40),
                dir: "~/src/widgets".into(),
                lines: vec![
                    "running 12 tests".to_string(),
                    "test cache::evicts ... FAILED".into(),
                    "test result: FAILED. 11 passed; 1 failed".into(),
                ]
                .into(),
                ..Default::default()
            },
        ),
        (ids[2], up(None, 2, lines(3, 0))),
    ];
    let d = Arc::new(Demo {
        db,
        services: Mutex::new(services),
        acts: Mutex::default(),
        added: Mutex::default(),
    });
    (d, ids)
}

fn peer(nonce: &str, name: &str, started: i64, sessions: Vec<String>) -> Peer {
    Peer {
        nonce: nonce.into(),
        name: name.into(),
        profile: "work".into(),
        pid: 4242,
        started_ms: started,
        beat_ms: NOW * 1000,
        sessions,
    }
}

fn at(c: u16, r: u16) -> (TestLoop<P>, Arc<Demo>, Vec<ActivityId>) {
    let (d, ids) = demo();
    let mut app = App::with_fleet(Fleet::demo(0));
    app.home.store = Some(d.clone());
    app.lanes.on = true;
    app.clock = std::rc::Rc::new(|| NOW * 1000);
    let key = neil_orchestrator::service::registry_key(ids[4]);
    app.lanes.instances.snap = Some(Arc::new(Instances {
        me: "a".into(),
        peers: vec![
            peer("a", "main", 1, vec![]),
            peer("b", "review", 2, vec![key]),
        ],
        at_ms: NOW * 1000,
        ok: true,
    }));
    let mut t = TestLoop::new(P(app, d.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    t.press("tab");
    (t, d, ids)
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
fn every_state_has_its_glyph_and_a_failed_run_needs_you() {
    let (t, _, ids) = at(120, 40);
    let g: Vec<String> = ids.iter().map(|a| badge(&t, *a).glyphs()).collect();
    assert_eq!(g, [" ▶", "!✗", " ↻", " ◦", " ⧉"]);
    assert!(badge(&t, ids[1]).needs);
    assert!(
        ids.iter()
            .filter(|a| **a != ids[1])
            .all(|a| !badge(&t, *a).needs)
    );
    let s = t.render();
    assert!(s.contains("⇄"), "the kind's mark: {s}");
}

#[test]
fn rows_and_details_at_three_sizes_without_colour() {
    use neil_tui::ui::ColorDepth;
    use neil_tui::views::lanes::rows::columns;
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (mut t, _, ids) = at(c, r);
        t.core.theme = t.core.theme.quantize(ColorDepth::None);
        select(&mut t, ids[0]);
        t.input(neil_tui::rt::Input::Resize(c, r));
        let s = t.render();
        for l in s.lines() {
            let Some(a) = l.find('┃') else { continue };
            let rest = &l[a + '┃'.len_utf8()..];
            let Some(b) = rest.find('┃') else { continue };
            assert!(columns(&rest[..b]) <= 2, "{c}x{r}: {:?}", &rest[..b]);
        }
        if c >= 120 {
            assert!(s.contains("$ npm run dev"), "{s}");
            assert!(s.contains("5173"), "{s}");
            assert!(s.contains("Local:   http://localhost:5173/"), "{s}");
        }
        t.snapshot("lanes_service", &format!("service_{c}x{r}"));
    }
}

#[test]
fn details_say_the_state_folder_port_and_uptime() {
    let (mut t, _, ids) = at(200, 60);
    select(&mut t, ids[0]);
    let s = t.render();
    for want in [
        "State      up",
        "Folder     ~/src/widgets",
        "Port       5173",
        "Up for     2 min",
        "s start/stop",
    ] {
        assert!(s.contains(want), "{want:?} missing:\n{s}");
    }
    select(&mut t, ids[1]);
    let s = t.render();
    assert!(s.contains("exited 101"), "{s}");
    assert!(s.contains("test result: FAILED"), "{s}");
    select(&mut t, ids[2]);
    assert!(t.render().contains("up · restarted 2 times"));
    select(&mut t, ids[4]);
    assert!(t.render().contains("runs in instance review"));
    select(&mut t, ids[3]);
    assert!(t.render().contains("Not started here"));
}

#[test]
fn the_row_keys_ask_the_store() {
    let (mut t, d, ids) = at(120, 40);
    select(&mut t, ids[0]);
    t.press("s").press("r").press("b").press("t");
    assert_eq!(
        *d.acts.lock().unwrap(),
        [
            (ids[0], Act::Toggle),
            (ids[0], Act::Restart),
            (ids[0], Act::Browse),
            (ids[0], Act::Autostart),
        ]
    );
    assert!(t.render().contains("Service started"));
}

#[test]
fn a_d_adds_a_service_whose_spec_has_no_environment() {
    let (mut t, d, _) = at(120, 40);
    t.press("a").press("d");
    t.type_text("once: cargo test -p cache @ ~/src/widgets");
    t.press("enter");
    let added = d.added.lock().unwrap().clone();
    let [
        Step::AddItem {
            item,
            title,
            repo,
            spec: Some(v),
            ..
        },
    ] = added.as_slice()
    else {
        panic!("{added:?}");
    };
    assert_eq!(item, "service");
    assert_eq!(title, "cargo test -p cache");
    assert_eq!(repo.as_deref(), Some("acme/widgets"));
    let s = Spec::parse(v).unwrap();
    assert_eq!(s.mode, Mode::Once);
    assert_eq!(s.dir.as_deref(), Some("~/src/widgets"));
    assert!(!s.autostart, "never starts by itself unless asked (P3)");
    assert!(v.get("env").is_none() && v.get("environment").is_none());
    neil_core::plan::check_item_spec(v).unwrap();
}

#[test]
fn a_command_with_a_secret_is_refused_before_it_is_stored() {
    let (mut t, d, _) = at(120, 40);
    t.press("a").press("d");
    let fake = format!("--token=gh{}_{}", "p", "Q7".repeat(14));
    t.type_text(&format!("npm run deploy {fake}"));
    t.press("enter");
    assert!(d.added.lock().unwrap().is_empty());
    let spec = Spec::from_text(&format!("npm run deploy {fake}"), None).unwrap();
    assert!(neil_core::plan::check_item_spec(&spec.to_json()).is_err());
}

/// A service that prints 10 MB/s: the host keeps 5,000 lines and announces at most every
/// 250 ms, so the loop sees a reload with a full ring four times a second. Key plus frame
/// stays inside the debug sanity bound (the release probe is G1's).
#[test]
fn a_flooding_service_keeps_key_to_frame_fast() {
    let (mut t, d, ids) = at(200, 60);
    select(&mut t, ids[2]);
    // Details has the focus: j/k scroll the output.
    t.press("tab");
    let mut times = vec![];
    for i in 0..60 {
        d.services.lock().unwrap()[2].1.lines = lines(5_000, i * 40_000);
        let start = Instant::now();
        t.msg(Msg::Home(H::Reload));
        t.press(if i % 2 == 0 { "j" } else { "k" });
        let _ = t.render();
        times.push(start.elapsed());
    }
    times.sort();
    let p99 = times[times.len() * 99 / 100 - 1];
    assert!(
        p99 < std::time::Duration::from_millis(250),
        "p99 {p99:?} (debug)"
    );
    assert!(t.render().contains("GET /src/main.ts"));
}
