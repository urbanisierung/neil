//! Plan 3.x: the Cmds of the reducer that act through `AppHandle` leave `Host::unrun` and
//! reach the right hook. A minimal `AppHandle` (in-memory orchestrator, stub hooks) and the
//! live path (`App::live`: read_board -> Views -> Board -> Host -> lens) end to end.

use neil_backend::CloudCliBackend;
use neil_board::{BoardFilter, Gate, SessionView};
use neil_core::config::{GuardCeiling, load_str};
use neil_core::{EventBus, Light, SessionId};
use neil_orchestrator::{Deps, GroupEdit, Orchestrator, SpawnRequest, TestClock};
use neil_rules::{Rules, SessionFacts};
use neil_runner::Redactor;
use neil_storage::Db;
use neil_tui::app::{App, Jobs};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::wake::{self, Wake};
use neil_tui::views::lens::host::{self, Host};
use neil_tui::{Msg, views};
use neil_ui::handle::{AppHandle, HubHooks, PluginHooks};
use neil_ui::registry::ViewId;
use neil_ui::stage::LensId;
use neil_ui::views::{ViewData, prs};
use neil_ui::{BrowserLink, ClaudeLink, Cmd, Toast};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const NOW: i64 = 1_700_000_000;
const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[
        "view",
        "answer",
        "send_line",
        "archive",
        "spawn",
        "terminate",
    ],
    shapes: &[],
    fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn session(i: usize) -> SessionView {
    SessionView {
        facts: SessionFacts {
            id: format!("s{i:05}").parse().unwrap(),
            repo: Some("acme/demo-0".into()),
            status: "running".into(),
            state: "needs_me".into(),
            light: Light::Red,
            age_secs: 60,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: format!("Live task {i}"),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Default::default(),
        agent: Default::default(),
        discovered: false,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: NOW - 60,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

/// What the stub hooks saw.
#[derive(Default)]
struct Calls {
    open: Mutex<Vec<String>>,
    pr_task: Mutex<Vec<(String, u64)>>,
    cloud_check: AtomicUsize,
    loads: Mutex<Vec<ViewId>>,
}

struct Rig {
    j: Jobs,
    rx: mpsc::Receiver<Wake<Msg>>,
    calls: Arc<Calls>,
    cfg_arc: Arc<neil_core::config::Config>,
    _rt: tokio::runtime::Runtime,
}

fn handle(rt: tokio::runtime::Handle, calls: Arc<Calls>, cloud: bool) -> AppHandle {
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    let gate = Gate::from_config(&cfg, &CEIL).unwrap();
    let o = Orchestrator::new(Deps {
        profile: neil_core::config::active_profile_name(&cfg, None, None).unwrap(),
        gate,
        rules: Arc::new(Rules::compile(&cfg).unwrap()),
        cfg: Arc::new(cfg.clone()),
        db: Db::open_in_memory().unwrap(),
        bus: EventBus::new(16),
        backend: Arc::new(CloudCliBackend::new()),
        bridges: vec![],
        clock: Arc::new(TestClock::new(1_000_000)),
        redactor: Arc::new(Redactor::default()),
    });
    let c = calls.clone();
    let hub = HubHooks {
        load: {
            let c = calls.clone();
            Arc::new(move |v| {
                c.loads.lock().unwrap().push(v);
                (v == ViewId::Prs).then(|| ViewData::Prs(prs::Data::default()))
            })
        },
        changed: tokio::sync::broadcast::channel(4).0,
        last_view: None,
        save_view: Arc::new(|_| {}),
        set_kv: Arc::new(|_, _| {}),
        diary: Arc::new(|_| Ok(String::new())),
        pr_task: Arc::new(move |_, repo, n| {
            c.pr_task.lock().unwrap().push((repo, n));
            Box::pin(async { Ok("Fix the failing check".to_string()) })
        }),
        pr_write: Arc::new(|_| Box::pin(async { Ok(String::new()) })),
        pr_detail: None,
        local_request: None,
        search: None,
        record: None,
        detail: None,
        artifacts: None,
        shell_history: None,
        cloud_check: cloud.then(|| {
            let c = calls.clone();
            Arc::new(move || {
                c.cloud_check.fetch_add(1, Ordering::SeqCst);
            }) as Arc<neil_ui::handle::CloudCheckFn>
        }),
        workflows: None,
        rows: None,
        review_loop: None,
    };
    let (open_calls, cfg2) = (calls.clone(), Arc::new(cfg));
    AppHandle {
        cfg: cfg2.clone(),
        orch: o,
        bus: EventBus::new(16),
        rt,
        views: Arc::new(|| vec![session(0), session(1)]),
        scope_hidden: Arc::new(|| 0),
        build: Arc::new(move |v, f: BoardFilter| {
            let rank = neil_core::LightRank::default_rank();
            neil_board::build(&neil_board::BoardInput {
                cfg: &cfg2,
                rank: &rank,
                sessions: v,
                now: NOW,
                filter: f,
                user_groups: &[],
            })
        }),
        term: Arc::new(|_, _| None),
        notices: Arc::new(Vec::new),
        tools: Arc::new(Vec::new),
        workflows: Arc::new(Vec::new),
        run_workflow: Arc::new(|_| Ok(())),
        schedules: Arc::new(Vec::new),
        schedule: Arc::new(|_, _| Ok(String::new())),
        subs: Arc::new(Vec::new),
        sub_pause: Arc::new(|_, _| Ok(String::new())),
        wf_log: Arc::new(Vec::new),
        detail: Arc::new(|_| Default::default()),
        events: Arc::new(|_| Default::default()),
        why: Arc::new(|_| Default::default()),
        open: Arc::new(move |l, p| {
            let kind = match l {
                BrowserLink::Pr(_) => "pr",
                BrowserLink::Compare(_) => "compare",
                BrowserLink::Claude(_) => "claude",
                BrowserLink::Artifact(_) => "artifact",
                BrowserLink::Web(_) => "web",
                BrowserLink::Issue(_) => "issue",
                BrowserLink::Run(_) => "run",
                BrowserLink::Item(_) => "item",
            };
            open_calls
                .open
                .lock()
                .unwrap()
                .push(format!("{kind}:{p:?}"));
            Ok(())
        }),
        switch_profile: Arc::new(|_| Ok(())),
        anu: None,
        prefs_dir: None,
        stage_seed: None,
        find_repos: None,
        plugins: PluginHooks::default(),
        setup: None,
        integrations: None,
        feedback: None,
        cloud_guide: None,
        organize: None,
        slack: None,
        hub: Some(Arc::new(hub)),
    }
}

fn rig(cloud: bool) -> Rig {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let calls = Arc::new(Calls::default());
    let h = handle(rt.handle().clone(), calls.clone(), cloud);
    let cfg_arc = h.cfg.clone();
    let (w, rx) = wake::channel();
    Rig {
        j: Jobs::new(Arc::new(h), w),
        rx,
        calls,
        cfg_arc,
        _rt: rt,
    }
}

impl Rig {
    fn cfg(&self) -> Arc<neil_core::config::Config> {
        self.cfg_arc.clone()
    }

    /// The next message a job sent to the loop.
    fn next(&self) -> Msg {
        loop {
            match self
                .rx
                .recv_timeout(Duration::from_secs(10))
                .expect("job answer")
            {
                Wake::Msg(m) => return m,
                _ => continue,
            }
        }
    }

    /// The next `Done` toast (a board read may come between).
    fn toast(&self) -> Option<Toast> {
        loop {
            if let Msg::Lens(views::lens::Msg::Done(t)) = self.next() {
                return t;
            }
        }
    }
}

fn is_ok(t: &Option<Toast>) -> bool {
    t.as_ref()
        .is_some_and(|t| !format!("{t:?}").contains("Not done"))
}

#[test]
fn opens_call_the_open_hook_off_the_loop() {
    let r = rig(true);
    let pr = neil_ui::model::PrLink::new("acme/api", 7).unwrap();
    let cmp = neil_ui::model::CompareLink::new("acme/api", "feat/x").unwrap();
    let link = ClaudeLink::session("session_01ABCDEFGHJKLMNPQRSTUVWX").expect("link");
    for c in [
        Cmd::OpenPr(pr),
        Cmd::OpenCompare(cmp),
        Cmd::OpenClaude {
            link,
            profile: "default".into(),
            by: "default".into(),
        },
    ] {
        assert!(r.j.run_cmd(c).is_none(), "wired");
        let _ = r.toast(); // an open that worked says nothing
    }
    let seen = r.calls.open.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "{seen:?}");
    for k in ["pr:", "compare:", "claude:"] {
        assert!(seen.iter().any(|s| s.starts_with(k)), "{k} in {seen:?}");
    }
}

#[test]
fn pr_task_reads_through_the_hub_and_opens_the_wizard() {
    let r = rig(true);
    let cmd = Cmd::PrTask {
        kind: prs::TaskKind::FixCi,
        repo: "acme/api".into(),
        number: 7,
    };
    assert!(r.j.run_cmd(cmd).is_none());
    let mut a = App::with_fleet(neil_tui::app::Fleet::demo(1));
    a.host = Host::new(r.cfg());
    let mut t = TestLoop::new(a, 100, 30);
    let m = r.next();
    t.msg(m);
    assert_eq!(
        r.calls.pr_task.lock().unwrap().clone(),
        [("acme/api".into(), 7)]
    );
    assert!(
        t.core.app.host.st.wizard.is_some(),
        "{:?}",
        t.core.app.host.st.toast
    );
    assert_eq!(t.core.app.host.st.follow_task, "Fix the failing check");
}

#[test]
fn cloud_check_calls_the_source_and_without_one_says_so() {
    let r = rig(true);
    assert!(r.j.run_cmd(Cmd::CloudCheck).is_none());
    let _ = r.next(); // the board read that follows the check
    assert_eq!(r.calls.cloud_check.load(Ordering::SeqCst), 1);
    let r = rig(false);
    assert!(r.j.run_cmd(Cmd::CloudCheck).is_none());
    assert!(r.toast().is_some());
    assert_eq!(r.calls.cloud_check.load(Ordering::SeqCst), 0);
}

#[test]
fn reload_view_loads_off_the_loop_and_feeds_the_host() {
    let r = rig(true);
    assert!(r.j.run_cmd(Cmd::ReloadView(ViewId::Prs)).is_none());
    let mut t = TestLoop::new(App::with_fleet(neil_tui::app::Fleet::demo(1)), 100, 30);
    let m = r.next();
    t.msg(m);
    assert_eq!(r.calls.loads.lock().unwrap().clone(), [ViewId::Prs]);
    // A view the lens does not own goes to the state's hub store.
    assert!(r.j.run_cmd(Cmd::ReloadView(ViewId::Sessions)).is_none());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(r.calls.loads.lock().unwrap().len(), 2);
}

#[test]
fn orchestrator_cmds_leave_unrun_and_answer_with_a_toast() {
    let r = rig(true);
    let id: SessionId = "s99999".parse().unwrap();
    let cmds = vec![
        Cmd::Resume(id.clone()),
        Cmd::Terminate(id.clone()),
        Cmd::CancelClone(id.clone()),
        Cmd::Spawn(SpawnRequest {
            task: "x".into(),
            repo: Some("nobody/nothing".parse().unwrap()),
            ..Default::default()
        }),
    ];
    for c in cmds {
        let dbg = format!("{c:?}");
        assert!(r.j.run_cmd(c).is_none(), "{dbg} is wired");
        let t = r.toast();
        // The in-memory orchestrator knows none of these: it is asked, and says why.
        assert!(t.is_some(), "{dbg} got a toast");
    }
    // A group edit is a real write: it works.
    let g = Cmd::Group(GroupEdit::Create {
        title: "Epic".into(),
        sessions: vec![],
        auto: false,
    });
    assert!(r.j.run_cmd(g).is_none());
    assert!(is_ok(&r.toast()));
}

#[test]
fn what_stays_unrun_is_named() {
    let r = rig(true);
    // Not a Cmd of this lane (the shell copies): it comes back to `Host::unrun`.
    assert!(r.j.run_cmd(Cmd::CopyText("x".into())).is_some());
}

#[test]
fn live_path_feeds_the_lenses_and_alt_keys_open_them() {
    let r = rig(true);
    let rig_rx = &r.rx;
    let mut t = TestLoop::new(App::live(r.j.clone()), 120, 40);
    // The first board read: one stage Read (the views and the board).
    for _ in 0..1 {
        loop {
            if let Wake::Msg(m) = rig_rx.recv_timeout(Duration::from_secs(10)).expect("read") {
                t.msg(m);
                break;
            }
        }
    }
    for (key, lens, word) in [
        ("alt+s", LensId::Sessions, "Live task"),
        ("alt+g", LensId::Queue, "Live task"),
    ] {
        t.press(key);
        assert_eq!(t.core.app.host.lens(), Some(lens));
        assert!(t.render().contains(word), "{key}:\n{}", t.render());
    }
    t.press("alt+r");
    assert_eq!(t.core.app.host.lens(), Some(LensId::PullRequests));
    let _ = host::run; // the entry the keys use
    let _ = Host::new;
}

#[test]
fn allow_fetch_answers_the_stage_reducer() {
    let r = rig(true);
    let a = neil_ui::stage::allow_lens::AllowCmd::Fetch;
    assert!(r.j.run_cmd(Cmd::Allow(a)).is_none());
    assert!(matches!(
        r.next(),
        Msg::Lens(views::lens::Msg::Allow(
            neil_ui::stage::allow_lens::AllowIn::Suggestions(_)
        ))
    ));
}
