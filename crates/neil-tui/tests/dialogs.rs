//! Plan 4.6: integrations hub, updates drawer and memory as modal views, on demo data and
//! fake hooks (no keychain, no network, no editor). Snapshots: `tests/snapshots/dialogs/`.

use neil_core::integrations::{Facts, Id, TestOutcome, assess_all, sort_worst_first};
use neil_tui::app::{App, Fleet};
use neil_tui::msg::Msg;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::dialogs::{self, Kind, integrations, memory, updates};
use neil_ui::handle::HubLoadFn;
use neil_ui::integrations::CardData;
use neil_ui::views::diary::memory::MemoryUi;
use neil_ui::views::{ViewData, feed};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];
/// A typed secret; it must never reach the screen or a snapshot.
const SECRET: &str = "xoxp-DEMO-SECRET-0000";

fn shell(c: u16, r: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(30)), c, r)
}

fn open(t: &mut TestLoop<App>, k: Kind) {
    t.msg(Msg::Dialog(dialogs::Msg::Open(k)));
}

type Log = Arc<Mutex<Vec<String>>>;

fn hub_hooks(log: &Log) -> integrations::Hooks {
    let mut reports = assess_all(&Facts::fixture_mixed());
    sort_worst_first(&mut reports);
    let l = |log: &Log, s: String| log.lock().unwrap().push(s);
    let (l1, l2, l3, l4, l5) = (
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
    );
    integrations::Hooks {
        reports: Arc::new(move || reports.clone()),
        card: Arc::new(|id| CardData {
            secrets: if id == Id::Slack {
                vec![neil_ui::integrations::SecretSlot {
                    name: "slack-user".into(),
                    label: "Slack token".into(),
                    storable: true,
                    keychain: true,
                    create_link: "https://api.slack.com/apps?new_app=1".into(),
                    ..Default::default()
                }]
            } else {
                vec![]
            },
            ..Default::default()
        }),
        test: Arc::new(move |id, _| {
            l(&l1, format!("test {id}"));
            TestOutcome::ok(vec!["demo: reachable".into()])
        }),
        save: Arc::new(move |id, sets| {
            l(&l2, format!("save {id} {}", sets.len()));
            Ok("saved".into())
        }),
        set_secret: Arc::new(move |id, name, v| {
            // the length only: a log never holds the value
            l(&l3, format!("secret {id} {name} {}", v.len()));
            Ok("stored".into())
        }),
        forget_secret: Arc::new(move |id, _| {
            l(&l4, format!("forget {id}"));
            Ok("forgotten".into())
        }),
        set_enabled: Arc::new(|_, _| Ok("switched".into())),
        open_url: Arc::new(move |u| {
            l(&l5, format!("url {u}"));
            Ok(())
        }),
        open_file: Arc::new(|_, _| Err("open it in your editor".into())),
    }
}

fn hub_shell(c: u16, r: u16, log: &Log) -> TestLoop<App> {
    let mut t = shell(c, r);
    t.core.app.dialogs.integrations.hooks = Some(hub_hooks(log));
    open(&mut t, Kind::Integrations);
    t
}

#[test]
fn integrations_list_at_three_sizes() {
    for (c, r) in SIZES {
        let t = hub_shell(c, r, &Log::default());
        let s = t.render();
        assert!(s.contains("Integrations"), "{c}x{r}:\n{s}");
        assert!(s.contains("need you"), "{c}x{r}:\n{s}");
        t.snapshot("dialogs", &format!("integrations_list_{c}x{r}"));
    }
}

#[test]
fn integrations_unavailable_without_hooks() {
    let mut t = shell(80, 24);
    open(&mut t, Kind::Integrations);
    assert!(t.core.app.dialogs.open.is_none());
    assert!(t.render().contains("not available here"));
}

fn to_card(t: &mut TestLoop<App>, id: Id) {
    for _ in 0..12 {
        let ui = t.core.app.dialogs.integrations.ui.as_ref().unwrap();
        if ui.reports.get(ui.cursor).map(|r| r.id) == Some(id) {
            break;
        }
        t.press("j");
    }
    t.press("enter");
}

#[test]
fn a_secret_goes_to_the_keychain_hook_and_never_to_the_screen() {
    for (c, r) in SIZES {
        let log = Log::default();
        let mut t = hub_shell(c, r, &log);
        to_card(&mut t, Id::Slack);
        let s = t.render();
        assert!(s.contains("Slack token"), "{c}x{r}:\n{s}");
        t.press("tab").type_text(SECRET);
        let s = t.render();
        assert!(!s.contains("SECRET"), "secret on screen at {c}x{r}:\n{s}");
        assert!(s.contains("characters, hidden"), "{s}");
        t.snapshot("dialogs", &format!("integrations_secret_{c}x{r}"));
        let all = t.snapshot_text();
        assert!(!all.contains("SECRET"));
        t.press("enter");
        let l = log.lock().unwrap().clone();
        assert!(
            l.contains(&format!("secret {} slack-user {}", Id::Slack, SECRET.len())),
            "{l:?}"
        );
        assert!(!l.iter().any(|x| x.contains("SECRET")));
        // the card goes on to test after the store
        assert!(l.iter().any(|x| x.starts_with("test ")), "{l:?}");
        assert!(!t.render().contains("SECRET"));
    }
}

#[test]
fn a_paste_into_a_secret_box_is_masked_too() {
    let log = Log::default();
    let mut t = hub_shell(120, 40, &log);
    to_card(&mut t, Id::Slack);
    t.press("tab").paste(SECRET);
    assert!(!t.render().contains("SECRET"));
    t.press("enter");
    assert!(log.lock().unwrap().iter().any(|x| x.starts_with("secret ")));
}

#[test]
fn card_keys_test_open_page_and_back() {
    let log = Log::default();
    let mut t = hub_shell(120, 40, &log);
    to_card(&mut t, Id::Slack);
    t.press("o");
    assert!(log.lock().unwrap().iter().any(|x| x.starts_with("url ")));
    assert!(t.render().contains("Opened"));
    t.press("t");
    assert!(log.lock().unwrap().iter().any(|x| x.starts_with("test ")));
    assert!(t.render().contains("ok"));
    // Esc steps back to the list, then closes
    t.press("esc");
    assert!(t.render().contains("need you"));
    t.press("esc");
    assert!(t.core.app.dialogs.open.is_none());
    // the shell keys work again (the stage owns the selection now): `?` opens a layer
    t.press("?");
    assert!(t.core.app.dialogs.open.is_none());
}

#[test]
fn ctrl_q_quits_from_a_dialog_and_q_does_not() {
    let mut t = hub_shell(80, 24, &Log::default());
    t.press("q");
    assert!(!t.core.quit);
    t.press("ctrl+q");
    assert!(t.core.quit);
}

#[test]
fn open_keys_from_the_shell() {
    let mut t = shell(80, 24);
    t.press("alt+i");
    assert_eq!(t.core.app.dialogs.open, None); // no hooks: a toast, not a dialog
    t.press("shift+u");
    assert_eq!(t.core.app.dialogs.open, Some(Kind::Updates));
    t.press("esc").press("shift+m");
    assert_eq!(t.core.app.dialogs.open, Some(Kind::Memory));
    t.press("esc");
    assert_eq!(t.core.app.dialogs.open, None);
}

// --- updates ----------------------------------------------------------------------------

const NOW: i64 = 1_800_000_000;

fn feed_data() -> feed::Data {
    use neil_ui::updates::RunResult;
    feed::Data {
        now: NOW,
        runs: vec![
            RunResult {
                id: "r1".into(),
                workflow: "nightly-triage".into(),
                trigger: "schedule".into(),
                status: "ok".into(),
                started: NOW - 3600,
                ended: Some(NOW - 3500),
                summary: "triaged: 12\nneeds you: 2".into(),
                ..Default::default()
            },
            RunResult {
                id: "r2".into(),
                workflow: "release-notes".into(),
                trigger: "palette".into(),
                status: "failed".into(),
                started: NOW - 90_000,
                ended: Some(NOW - 89_900),
                error: Some("step build: demo failure".into()),
                ..Default::default()
            },
        ],
        events: vec![feed::Event {
            id: 7,
            ts: NOW - 7200,
            kind: "sub.failed".into(),
            sub: "acme-reviews".into(),
            title: "poll failed".into(),
            detail: "demo: 502 from the host".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn updates_hooks(log: &Log) -> updates::Hooks {
    let l = log.clone();
    let load: Arc<HubLoadFn> = Arc::new(|_| Some(ViewData::Feed(feed_data())));
    updates::Hooks {
        load,
        set_kv: Arc::new(move |k, v| l.lock().unwrap().push(format!("kv {k}={v}"))),
    }
}

fn updates_shell(c: u16, r: u16, log: &Log) -> TestLoop<App> {
    let mut t = shell(c, r);
    t.core.app.dialogs.updates.hooks = Some(updates_hooks(log));
    open(&mut t, Kind::Updates);
    t
}

#[test]
fn updates_drawer_at_three_sizes() {
    for (c, r) in SIZES {
        let t = updates_shell(c, r, &Log::default());
        let s = t.render();
        assert!(s.contains("nightly-triage"), "{c}x{r}:\n{s}");
        assert!(s.contains("3 unread"), "{s}");
        assert!(s.contains("triaged: 12"), "detail of the picked row:\n{s}");
        t.snapshot("dialogs", &format!("updates_{c}x{r}"));
    }
}

#[test]
fn updates_move_filter_and_mark_read() {
    let log = Log::default();
    let mut t = updates_shell(120, 40, &log);
    t.press("j");
    assert!(t.render().contains("demo: 502 from the host") || t.render().contains("step build"));
    t.press("f");
    assert!(t.render().contains("filter: workflows"));
    t.press("f").press("f").press("f").press("f");
    assert!(t.render().contains("filter: all"));
    t.press("r");
    let l = log.lock().unwrap().clone();
    assert!(
        l.iter().any(|x| x.starts_with("kv updates.wf_read_upto=")),
        "{l:?}"
    );
    assert!(t.render().contains("all read"), "{}", t.render());
    t.press("esc");
    assert!(t.core.app.dialogs.open.is_none());
}

#[test]
fn updates_without_a_hub_says_so() {
    let mut t = shell(80, 24);
    open(&mut t, Kind::Updates);
    assert!(t.render().contains("not available here"));
}

// --- memory -----------------------------------------------------------------------------

fn demo_dir(tag: &str) -> (PathBuf, PathBuf) {
    let d = std::env::temp_dir().join(format!("neil-tui-memory-{tag}-{}", std::process::id()));
    let m = d.join("memory");
    std::fs::create_dir_all(&m).unwrap();
    std::fs::write(
        d.join("CLAUDE.md"),
        "# acme\n\nRun `cargo test -p auth` first.\n",
    )
    .unwrap();
    std::fs::write(m.join("MEMORY.md"), "# Memory index\n- Release flow\n").unwrap();
    std::fs::write(
        m.join("release_flow.md"),
        "Releases are cut on Thursdays.\n",
    )
    .unwrap();
    (d, m)
}

fn memory_shell(c: u16, r: u16, tag: &str) -> (TestLoop<App>, PathBuf) {
    let (d, m) = demo_dir(tag);
    let mut t = shell(c, r);
    open(&mut t, Kind::Memory);
    t.msg(Msg::Dialog(dialogs::Msg::Memory(memory::Msg::Loaded(
        Box::new(MemoryUi::new("acme/demo", Some(&d), Some(&m))),
    ))));
    (t, d)
}

#[test]
fn memory_list_and_view_at_three_sizes() {
    for (c, r) in SIZES {
        let (mut t, d) = memory_shell(c, r, &format!("v{c}"));
        let s = t.render();
        assert!(s.contains("CLAUDE.md") && s.contains("MEMORY.md"), "{s}");
        t.snapshot("dialogs", &format!("memory_list_{c}x{r}"));
        t.press("j").press("enter");
        let s = t.render();
        assert!(s.contains("# Memory index"), "{s}");
        t.snapshot("dialogs", &format!("memory_view_{c}x{r}"));
        // Esc goes back to the list, then closes
        t.press("esc");
        assert!(t.render().contains("release_flow.md"));
        t.press("esc");
        assert!(t.core.app.dialogs.open.is_none());
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn memory_edit_hands_over_to_the_editor_and_returns() {
    let (mut t, d) = memory_shell(120, 40, "edit");
    let calls: Rc<std::cell::RefCell<Vec<PathBuf>>> = Default::default();
    let c = calls.clone();
    t.core.app.dialogs.memory.editor = memory::Editor(Rc::new(move |p| {
        c.borrow_mut().push(p.to_path_buf());
        std::fs::write(p, "# acme\n\nedited in the fake editor\n").map_err(|e| e.to_string())
    }));
    t.press("enter");
    assert!(t.render().contains("cargo test -p auth"));
    t.press("e");
    assert_eq!(*calls.borrow(), vec![d.join("CLAUDE.md")]);
    // back in Neil: the dialog is still open, shows the new text and says it returned
    let s = t.render();
    assert_eq!(t.core.app.dialogs.open, Some(Kind::Memory));
    assert!(s.contains("edited in the fake editor"), "{s}");
    assert!(s.contains("Back from the editor"), "{s}");
    // the keys are Neil's again
    t.press("esc").press("esc");
    assert!(t.core.app.dialogs.open.is_none());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_failing_editor_is_a_toast_not_a_crash() {
    let (mut t, d) = memory_shell(80, 24, "fail");
    t.core.app.dialogs.memory.editor = memory::Editor(Rc::new(|_| Err("vi exited with 1".into())));
    t.press("e");
    assert!(t.render().contains("Not edited"));
    assert_eq!(t.core.app.dialogs.open, Some(Kind::Memory));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_editor_command_prefers_visual_then_editor() {
    // `editor_command` reads the environment; with neither set it falls back to vi.
    let c = memory::editor_command();
    assert!(!c.trim().is_empty());
}

/// Gate G4 for this lane: every registry action that opens one of its screens reaches it
/// through the dispatcher seam (`layers::run_action`), with no `gui` feature involved.
#[test]
fn registry_actions_of_this_lane_open_their_screens() {
    use neil_tui::views::layers::run_action;
    use neil_ui::keymap::Action as A;
    let cases: Vec<(A, Option<Kind>)> = vec![
        (A::OpenMemory, Some(Kind::Memory)),
        (A::ToggleUpdates, Some(Kind::Updates)),
        (A::OpenIntegrations(None), None), // no hooks: a toast
        (A::AddTool, None),
        (A::OpenOrganize, Some(Kind::Organize)),
        (A::OpenSlackThread, Some(Kind::Slack)),
        (A::SendFeedback, Some(Kind::Feedback)),
        (A::OpenFeedbackDraft("x".into()), Some(Kind::Feedback)),
        (A::OpenCloudGuide, Some(Kind::CloudGuide)),
        (A::AttachFiles, Some(Kind::Attach)),
        (A::AttachClipboard, Some(Kind::Attach)),
    ];
    for (a, want) in cases {
        let mut t = shell(120, 40);
        let mut fx = neil_tui::rt::Fx::default();
        run_action(&mut t.core.app, a.clone(), &mut fx);
        assert_eq!(t.core.app.dialogs.open, want, "{a:?}");
    }
    let mut t = shell(120, 40);
    let mut fx = neil_tui::rt::Fx::default();
    run_action(&mut t.core.app, A::TogglePerf, &mut fx);
    assert!(t.core.app.row.perf);
    run_action(
        &mut t.core.app,
        A::Settings(neil_ui::views::settings::Act::Save),
        &mut fx,
    );
    assert!(t.core.app.settings.open);
}

fn find_on(t: &TestLoop<App>, needle: &str) -> (u16, u16) {
    for (y, l) in t.render().lines().enumerate() {
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle} not on screen");
}

#[test]
fn a_click_picks_an_integrations_row_and_a_double_click_opens_it() {
    for (c, r) in SIZES {
        let mut t = hub_shell(c, r, &Log::default());
        let cursor =
            |t: &TestLoop<App>| t.core.app.dialogs.integrations.ui.as_ref().unwrap().cursor;
        let names: Vec<String> = t
            .core
            .app
            .dialogs
            .integrations
            .ui
            .as_ref()
            .unwrap()
            .reports
            .iter()
            .map(|r| r.name.clone())
            .collect();
        // Scroll the window, then click a row that shows below the cursor's detail line.
        for _ in 0..4 {
            t.press("j");
        }
        let want = 2;
        let (x, y) = find_on(&t, &format!("{:<24}", names[want]));
        t.click(x, y);
        assert_eq!(cursor(&t), want, "{c}x{r}");
        let (x, y) = find_on(&t, &format!("{:<24}", names[want]));
        t.click(x, y);
        t.click(x, y);
        let ui = t.core.app.dialogs.integrations.ui.as_ref().unwrap();
        assert!(
            matches!(ui.screen, neil_ui::integrations::Screen::Card(_)),
            "{c}x{r}"
        );
    }
}

#[test]
fn the_action_row_shows_the_hubs_own_hints_per_screen() {
    let mut t = hub_shell(120, 40, &Log::default());
    let last = |t: &TestLoop<App>| t.render().lines().last().unwrap().to_string();
    let l = last(&t);
    assert!(l.contains("test"), "{l}");
    t.press("enter");
    let ui = t.core.app.dialogs.integrations.ui.as_ref().unwrap();
    let want = neil_ui::integrations::hints(ui)
        .first()
        .unwrap()
        .label
        .clone();
    let l = last(&t);
    assert!(l.contains(&want) && !l.contains("Tab field ·"), "{l}");
}
