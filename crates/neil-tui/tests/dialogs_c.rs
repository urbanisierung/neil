//! Dialog gaps (p4b round 2): the cloud guide spawns its session, Slack takes the command's
//! prefill, Updates opens its rows, Memory picks by id, dialogs take the mouse and the
//! action row shows their keys. Demo data and fakes only (no network, no browser).

#[path = "support/stage.rs"]
mod stage;

use neil_core::Location;
use neil_orchestrator::SpawnRequest;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::dialogs::{self, Kind, Msg as D, cloud_guide, updates};
use neil_tui::{Msg, views};
use neil_ui::handle::{CloudGuideHooks, HubLoadFn, OpenFn};
use neil_ui::slack_thread::Prefill;
use neil_ui::updates::RunResult;
use neil_ui::views::{ViewData, feed};
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_800_000_000;

fn at(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(60)), cols, rows)
}

fn open(t: &mut TestLoop<App>, k: Kind) {
    t.msg(Msg::Dialog(D::Open(k)));
}

fn is_open(t: &TestLoop<App>) -> bool {
    t.core.app.dialogs.open.is_some()
}

/// Screen position of the first cell of `needle`.
fn find(t: &TestLoop<App>, needle: &str) -> (u16, u16) {
    let s = t.render();
    for (y, l) in s.lines().enumerate() {
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle} not on screen:\n{s}");
}

fn guide_hooks() -> CloudGuideHooks {
    use neil_ui::cloud_guide::ConfigFacts;
    CloudGuideHooks {
        doctor: Arc::new(|| Err("the demo runs no checks".into())),
        gh_user: Arc::new(|| {
            Ok(
                "HTTP/2.0 200 OK\r\nX-OAuth-Scopes: gist, repo\r\n\r\n{\"login\":\"octo-demo\"}"
                    .into(),
            )
        }),
        gh_events: Arc::new(|_| Ok("[]".into())),
        gh_refs: Arc::new(|_| Ok("[]".into())),
        config: Arc::new(|| {
            Ok(ConfigFacts {
                has_source: true,
                ..ConfigFacts::default()
            })
        }),
        add_source: Arc::new(|| Err("the demo writes nothing".into())),
        set_status_ref: Arc::new(|_| Err("the demo writes nothing".into())),
        undo: Arc::new(|| Err("the demo writes nothing".into())),
        start: None,
    }
}

type Reqs = Arc<Mutex<Vec<SpawnRequest>>>;

fn guide_to_try_it(t: &mut TestLoop<App>, reply: Result<String, String>) -> Reqs {
    let reqs = Reqs::default();
    let r = reqs.clone();
    t.core.app.dialogs.cloud_guide.hooks = Some(guide_hooks());
    t.core.app.dialogs.cloud_guide.spawner = Some(Arc::new(move |q: SpawnRequest| {
        r.lock().unwrap().push(q);
        reply.clone()
    }));
    open(t, Kind::CloudGuide);
    t.press("j").press("j").press("j");
    reqs
}

#[test]
fn cloud_guide_new_session_spawns_a_cloud_session_and_toasts() {
    let mut t = at(120, 40);
    let reqs = guide_to_try_it(&mut t, Ok("s1".into()));
    t.press("n");
    let q = reqs.lock().unwrap().clone();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].task, neil_ui::cloud_guide::PROMPT);
    assert_eq!(q[0].location, Some(Location::Cloud));
    assert!(!is_open(&t), "the guide hands over and closes");
    assert!(t.render().contains("Started"), "{}", t.render());
}

#[test]
fn cloud_guide_spawn_failure_is_toasted_and_keeps_the_guide() {
    let mut t = at(120, 40);
    let _ = guide_to_try_it(&mut t, Err("no cloud login".into()));
    t.press("n");
    assert!(t.render().contains("no cloud login"), "{}", t.render());
    assert!(is_open(&t));
}

#[test]
fn slack_takes_the_prefill_of_the_command() {
    let mut t = at(120, 40);
    t.core.app.dialogs.slack.hooks = Some(neil_ui::handle::SlackHooks {
        post: Arc::new(|_, _, _| neil_ui::slack_thread::SlackOutcome::ThreadRetried),
        retry: Arc::new(|_, _, _| neil_ui::slack_thread::SlackOutcome::ThreadRetried),
    });
    let p = Prefill {
        channel: "#demo-room".into(),
        root: "@Claude look at demo-root".into(),
        thread: "Session: demo-thread".into(),
    };
    let c = neil_ui::Cmd::OpenSlackThread(p);
    assert!(dialogs::open_cmd(&mut t.core.app, &c));
    t.resize(121, 40);
    let s = t.render();
    for w in ["#demo-room", "demo-root", "demo-thread"] {
        assert!(s.contains(w), "{w}:\n{s}");
    }
}

// --- updates --------------------------------------------------------------------------

fn runs(session: Option<String>) -> feed::Data {
    feed::Data {
        now: NOW,
        runs: vec![RunResult {
            id: "r1".into(),
            workflow: "nightly-triage".into(),
            trigger: "schedule".into(),
            status: "ok".into(),
            started: NOW - 3600,
            ended: Some(NOW - 3500),
            summary: "triaged: 12".into(),
            sessions: session.into_iter().collect(),
            ..Default::default()
        }],
        routines: neil_ui::routines::Data {
            runs: vec![neil_ui::routines::RoutineRun {
                run: neil_core::cloud_routines::Run {
                    profile: "work".into(),
                    session_id: "session_01DEMODEMO0001".into(),
                    trigger_id: "trig_DEMODEMO01".into(),
                    title: "Morning sweep".into(),
                    verdict: "failed".into(),
                    started: NOW - 7200,
                    ended: Some(NOW - 7100),
                },
                local: None,
            }],
            ..Default::default()
        },
        ..Default::default()
    }
}

type Opened = Arc<Mutex<Vec<String>>>;

fn updates_on(t: &mut TestLoop<App>, d: feed::Data, open_res: Result<(), String>) -> Opened {
    let log = Opened::default();
    let l = log.clone();
    let load: Arc<HubLoadFn> = Arc::new(move |_| Some(ViewData::Feed(d.clone())));
    t.core.app.dialogs.updates.hooks = Some(updates::Hooks {
        load,
        set_kv: Arc::new(|_, _| {}),
    });
    let o: Arc<OpenFn> = Arc::new(move |link, _| {
        l.lock().unwrap().push(format!("{link:?}"));
        open_res.clone()
    });
    t.core.app.dialogs.updates.open = Some(o);
    open(t, Kind::Updates);
    log
}

#[test]
fn updates_enter_puts_the_session_of_the_row_on_the_stage() {
    let (mut t, _) = stage::tui(stage::hosted_asks(), 120, 40);
    let sid = stage::fid(stage::ASK_YES_NO);
    // The routine row (older) is second: the workflow run is first.
    updates_on(&mut t, runs(Some(sid.to_string())), Ok(()));
    t.press("enter");
    assert!(!is_open(&t));
    assert_eq!(stage::on_stage(&t), Some(sid));
}

#[test]
fn updates_enter_on_a_row_without_a_session_says_so() {
    let (mut t, _) = stage::tui(stage::hosted_asks(), 120, 40);
    updates_on(&mut t, runs(None), Ok(()));
    t.press("enter");
    assert!(t.render().contains("no session"), "{}", t.render());
}

#[test]
fn updates_o_opens_the_routine_on_claude_ai_and_tells_a_failure() {
    let mut t = at(120, 40);
    let log = updates_on(&mut t, runs(None), Ok(()));
    // The workflow row has no link; the routine row (second) has.
    t.press("o");
    assert!(log.lock().unwrap().is_empty());
    assert!(t.render().contains("Nothing to open"), "{}", t.render());
    t.press("j").press("o");
    let l = log.lock().unwrap().clone();
    assert_eq!(l.len(), 1);
    assert!(
        l[0].contains("claude.ai/code/routines/trig_DEMODEMO01"),
        "{l:?}"
    );

    let mut t = at(120, 40);
    updates_on(&mut t, runs(None), Err("no browser (demo)".into()));
    t.press("j").press("o");
    assert!(t.render().contains("no browser (demo)"), "{}", t.render());
}

// --- memory ---------------------------------------------------------------------------

#[test]
fn memory_picks_the_session_by_id_not_by_title() {
    let mut views = vec![
        stage::pool(false).views[3].clone(),
        stage::pool(false).views[4].clone(),
    ];
    views[1].title = views[0].title.clone();
    for v in &mut views {
        v.work_dir = Some("/demo".into());
    }
    let want = views[1].facts.id.clone();
    let v = neil_tui::views::dialogs::memory::pick_view(&views, Some(&want)).unwrap();
    assert_eq!(v.facts.id, want);
    // No id: the first session with a folder.
    let v = neil_tui::views::dialogs::memory::pick_view(&views, None).unwrap();
    assert_eq!(v.facts.id, views[0].facts.id);
}

#[test]
fn the_command_hands_its_session_id_to_the_memory_dialog() {
    let mut t = at(120, 40);
    let c = neil_ui::Cmd::OpenMemory(stage::fid(3));
    // Taken by the open: nothing is left to go stale for a later key.
    assert!(dialogs::open_cmd(&mut t.core.app, &c));
    assert_eq!(t.core.app.dialogs.memory.session, None);
    assert_eq!(t.core.app.dialogs.open, Some(Kind::Memory));
}

// --- mouse and hints ------------------------------------------------------------------

#[test]
fn updates_rows_take_a_click_and_the_wheel_and_the_close_button() {
    let mut t = at(120, 40);
    updates_on(&mut t, runs(None), Ok(()));
    let choice = |t: &TestLoop<App>| t.core.app.dialogs.updates.choice();
    assert_eq!(choice(&t), 0);
    let (x, y) = find(&t, "Morning sweep");
    t.click(x, y);
    assert_eq!(choice(&t), 1);
    let (x, y) = find(&t, "nightly-triage");
    t.click(x, y);
    assert_eq!(choice(&t), 0);
    t.wheel(x, y, 1);
    assert_eq!(choice(&t), 1);
    let (x, y) = find(&t, "[x]");
    t.click(x, y);
    assert!(!is_open(&t));
}

#[test]
fn a_click_behind_a_dialog_does_nothing() {
    let mut t = at(120, 40);
    updates_on(&mut t, runs(None), Ok(()));
    t.click(1, 1);
    assert!(is_open(&t));
}

#[test]
fn kit_dialogs_close_with_their_button_too() {
    let mut t = at(120, 40);
    t.core.app.dialogs.cloud_guide.hooks = Some(guide_hooks());
    open(&mut t, Kind::CloudGuide);
    let (x, y) = find(&t, "[x]");
    t.click(x, y);
    assert!(!is_open(&t));
}

#[test]
fn the_action_row_shows_the_keys_of_the_open_dialog() {
    let mut t = at(120, 40);
    updates_on(&mut t, runs(None), Ok(()));
    let last = t.render().lines().last().unwrap().to_string();
    assert!(
        last.contains("Enter select") && last.contains("o open"),
        "{last}"
    );
    t.press("esc");
    let last = t.render().lines().last().unwrap().to_string();
    assert!(!last.contains("Enter select"), "{last}");
    let _ = views::dialogs::hints; // the hook the action row consults
}

#[test]
fn cloud_guide_step_click_selects_it() {
    let mut t = at(120, 40);
    t.core.app.dialogs.cloud_guide.hooks = Some(guide_hooks());
    open(&mut t, Kind::CloudGuide);
    let (x, y) = find(&t, "3. ");
    t.click(x, y);
    let c = t
        .core
        .app
        .dialogs
        .cloud_guide
        .guide
        .as_ref()
        .unwrap()
        .cursor;
    assert_eq!(c, 2);
    let _ = cloud_guide::State::default;
}
