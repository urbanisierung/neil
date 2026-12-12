//! Plan 4.3: the new-session wizard as a script on the test loop, the select picker, and
//! snapshots at three sizes. Demo data only; blocking work runs on a real runtime and is fed
//! back as the loop would feed it.

use neil_core::config::{Config, ensure_spawn_wizard, load_str};
use neil_core::onboard::pick::{Found, Source};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::RtMsg;
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::wake::{Wake, channel};
use neil_tui::views::layers::{Layer, wizard::Hooks};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

fn cfg() -> Arc<Config> {
    let mut c = load_str(
        r#"
[[repos]]
slug = "acme/api"
[[repos]]
slug = "acme/web"
[[repos]]
slug = "acme/docs"
[profiles.work]
label = "Work"
[profiles.personal]
label = "Personal"
"#,
    )
    .expect("demo config");
    ensure_spawn_wizard(&mut c);
    // No agent program of the machine is used: the test must not depend on the dev's `PATH`.
    for n in ["codex", "gemini", "aider"] {
        c.agent.push(neil_core::config::schema::AgentEntry {
            name: n.into(),
            bin: Some("/nonexistent/neil-test-agent".into()),
            ..Default::default()
        });
    }
    Arc::new(c)
}

fn open(cols: u16, rows: u16) -> TestLoop<App> {
    let mut app = App::with_fleet(Fleet::demo(20));
    app.lu.wizard.cfg = cfg();
    let mut tl = TestLoop::new(app, cols, rows);
    tl.msg(neil_tui::Msg::Rt(RtMsg::OpenLayer(Layer::Wizard)));
    tl
}

fn step(tl: &TestLoop<App>) -> Option<usize> {
    tl.core.app.lu.wizard.step()
}

type Rx = Receiver<Wake<neil_tui::Msg>>;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_time()
        .build()
        .unwrap()
}

/// Waits for `n` job answers and feeds them to the loop.
fn pump(tl: &mut TestLoop<App>, rx: &Rx, n: usize) {
    for _ in 0..n {
        match rx.recv_timeout(Duration::from_secs(5)).expect("job answer") {
            Wake::Msg(m) => {
                tl.msg(m);
            }
            _ => panic!("unexpected wake"),
        }
    }
}

#[test]
fn steps_one_at_a_time_to_a_started_session() {
    let mut tl = open(120, 40);
    assert_eq!(step(&tl), Some(0));
    let s = tl.render();
    assert!(s.contains("New session · 1/5"), "{s}");
    assert!(s.contains("acme/api") && s.contains("acme/web"), "{s}");
    // type to filter, Enter takes the highlighted row
    tl.type_text("we");
    assert_eq!(tl.core.app.lu.wizard.row_labels(), ["acme/web"]);
    tl.press("enter");
    assert_eq!(step(&tl), Some(1));
    let s = tl.render();
    assert!(s.contains("✓ Repository") && s.contains("acme/web"), "{s}");
    // where: Down chooses the second row
    tl.press("down").press("enter");
    let run = tl.core.app.lu.wizard.run().unwrap();
    let where_ = run.answers["where"].clone();
    assert!(where_ == "cloud" || where_ == "local");
    // directory is optional: Enter leaves it empty (the agent step is hidden: claude only)
    while tl.core.app.lu.wizard.run().is_some_and(|r| r.step < 4) {
        tl.press("enter");
    }
    assert_eq!(step(&tl), Some(4));
    tl.type_text("fix the flaky build");
    assert!(tl.render().contains("fix the flaky build"));
    assert!(tl.core.app.lu.wizard.started.is_empty());
    tl.press("enter");
    let st = &tl.core.app.lu.wizard;
    assert_eq!(st.started.len(), 1);
    let neil_ui::actions::Cmd::Spawn(r) = &st.started[0] else {
        panic!("not a spawn")
    };
    assert_eq!(r.repo.as_ref().unwrap().as_str(), "acme/web");
    assert_eq!(r.task, "fix the flaky build");
    assert!(tl.core.app.layers.is_empty(), "the layer closes on start");
    assert_eq!(st.recent_repos.len(), 1);
}

#[test]
fn up_down_choose_rows() {
    let mut tl = open(120, 40);
    tl.press("down").press("enter");
    let r = tl.core.app.lu.wizard.run().unwrap();
    assert_eq!(r.answers["repo"], "acme/web");
    tl.press("up");
    assert_eq!(tl.core.app.lu.wizard.highlight(), 0);
}

#[test]
fn back_with_esc_and_backspace_and_esc_closes_at_step_zero() {
    let mut tl = open(120, 40);
    // Backspace on an empty first step does nothing; the layer stays
    tl.press("backspace");
    assert_eq!(tl.core.app.layers.len(), 1);
    tl.press("enter");
    assert_eq!(step(&tl), Some(1));
    tl.press("backspace");
    assert_eq!(step(&tl), Some(0));
    // the old pick comes back highlighted
    tl.press("down").press("enter");
    tl.press("esc");
    assert_eq!(step(&tl), Some(0));
    assert_eq!(tl.core.app.lu.wizard.highlight(), 1);
    tl.press("esc");
    assert!(tl.core.app.layers.is_empty());
    assert!(tl.core.app.lu.wizard.started.is_empty());
}

#[test]
fn bad_input_is_refused_in_words_and_stays_in_the_field() {
    let mut tl = open(120, 40);
    tl.type_text("zzz");
    let s = tl.render();
    assert!(s.contains("! "), "inline check shows: {s}");
    tl.press("enter");
    assert_eq!(step(&tl), Some(0), "stays on the step");
    assert_eq!(tl.core.app.lu.wizard.input(), "zzz");
    tl.press("backspace").press("backspace").press("backspace");
    assert!(tl.core.app.lu.wizard.row_labels().len() >= 3);
}

#[test]
fn paste_goes_into_the_field_on_one_line() {
    let mut tl = open(120, 40);
    tl.paste("acme/\nweb");
    assert_eq!(tl.core.app.lu.wizard.input(), "acme/ web");
}

#[test]
fn profile_picker_filters_and_restarts_under_the_new_profile() {
    let mut tl = open(120, 40);
    tl.proto = Proto::Legacy;
    tl.press("enter");
    assert_eq!(step(&tl), Some(1));
    tl.press("alt+p");
    let s = tl.render();
    assert!(
        s.contains("Run new sessions as") && s.contains("Personal"),
        "{s}"
    );
    tl.type_text("pers");
    tl.press("enter");
    let run = tl.core.app.lu.wizard.run().unwrap();
    assert_eq!(run.profile.as_deref(), Some("personal"));
    assert_eq!(run.step, 0, "answers start over");
    assert!(tl.render().contains("Runs as Personal"));
    // Esc closes the picker only
    tl.press("alt+p").press("esc");
    assert_eq!(tl.core.app.layers.len(), 1);
    assert_eq!(step(&tl), Some(0));
}

#[test]
fn group_picker_fills_the_field() {
    let mut tl = open(120, 40);
    tl.press("alt+g");
    assert!(tl.render().contains("acme/demo-3"));
    tl.type_text("demo-3").press("enter");
    assert_eq!(tl.core.app.lu.wizard.input(), "acme/demo-3");
}

#[test]
fn repo_search_runs_off_the_loop_and_late_answers_are_dropped() {
    let rt = runtime();
    let (waker, rx): (_, Rx) = channel();
    let mut tl = open(120, 40);
    let mut h = Hooks::new(rt.handle().clone(), waker);
    h.debounce = Duration::from_millis(1);
    let me = std::thread::current().id();
    h.find = Some(Arc::new(move |q: &str| {
        assert_ne!(std::thread::current().id(), me, "never on the loop thread");
        vec![Found {
            slug: format!("acme/{q}-lib").parse().unwrap(),
            source: Source::GitHub,
            path: None,
        }]
    }));
    tl.core.app.lu.wizard.hooks = Some(h);
    tl.msg(neil_tui::Msg::Rt(RtMsg::CloseLayer));
    tl.msg(neil_tui::Msg::Rt(RtMsg::OpenLayer(Layer::Wizard)));
    tl.type_text("qu");
    pump(&mut tl, &rx, 1); // debounce
    pump(&mut tl, &rx, 1); // found
    let labels = tl.core.app.lu.wizard.row_labels().join(",");
    assert!(labels.contains("acme/qu-lib"), "{labels}");
    assert!(tl.render().contains("GitHub"), "{}", tl.render());
    // typing on makes the answer for the old text stale: nothing new is shown for it
    tl.type_text("x");
    tl.press("backspace");
    pump(&mut tl, &rx, 1);
    assert!(tl.core.app.lu.wizard.row_labels().contains(&"acme/qu-lib"));
}

#[test]
fn folders_complete_with_tab_and_open_with_right() {
    let rt = runtime();
    let (waker, rx): (_, Rx) = channel();
    let root = std::env::temp_dir().join(format!("neil-wiz-{}", std::process::id()));
    for d in ["alpha-one", "alpha-two", "beta"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let mut tl = open(120, 40);
    let mut h = Hooks::new(rt.handle().clone(), waker);
    h.debounce = Duration::from_millis(1);
    tl.core.app.lu.wizard.hooks = Some(h);
    tl.msg(neil_tui::Msg::Rt(RtMsg::CloseLayer));
    tl.msg(neil_tui::Msg::Rt(RtMsg::OpenLayer(Layer::Wizard)));
    // repo, then where = local (the default is cloud, which has no directory), then the
    // directory step (the agent step is hidden: claude only)
    tl.press("enter").press("down").press("enter");
    assert_eq!(step(&tl), Some(3));
    let base = format!("{}/al", root.display());
    tl.paste(&base);
    pump(&mut tl, &rx, 1);
    assert_eq!(tl.core.app.lu.wizard.row_labels().len(), 2);
    tl.press("tab");
    assert_eq!(
        tl.core.app.lu.wizard.input(),
        format!("{}/alpha-", root.display())
    );
    pump(&mut tl, &rx, 1);
    tl.press("tab");
    assert!(tl.core.app.lu.wizard.input().ends_with("alpha-one"));
    pump(&mut tl, &rx, 1);
    tl.press("right");
    assert!(tl.core.app.lu.wizard.input().ends_with("alpha-one/"));
    pump(&mut tl, &rx, 1);
    // a path that is no folder says so
    tl.type_text("nope");
    pump(&mut tl, &rx, 4); // one answer per key; only the last is current
    assert!(tl.render().contains("! "), "{}", tl.render());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn ctrl_q_still_quits_from_the_wizard() {
    let mut tl = open(80, 24);
    tl.press("ctrl+q");
    assert!(tl.core.quit);
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut tl = open(c, r);
        tl.type_text("a");
        let s = tl.render();
        assert!(
            s.contains("New session") && s.contains("acme/api"),
            "{c}x{r}:\n{s}"
        );
        tl.snapshot("layers", &format!("wizard_{c}x{r}"));
    }
    // a later step with answers above it
    let mut tl = open(120, 40);
    tl.press("enter");
    tl.snapshot("layers", "wizard_step2_120x40");
    // the profile picker
    let mut tl = open(80, 24);
    tl.press("alt+p");
    tl.snapshot("layers", "wizard_profiles_80x24");
}

// ---------------------------------------------------------------- mouse (H7)

/// The cell of the first `needle` on screen.
fn at(tl: &TestLoop<App>, needle: &str) -> (u16, u16) {
    for (y, l) in tl.render().lines().enumerate() {
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle:?} not on screen:\n{}", tl.render());
}

#[test]
fn clicking_a_row_is_highlight_and_enter() {
    let mut tl = open(120, 40);
    let (x, y) = at(&tl, "acme/web");
    tl.click(x + 2, y);
    assert_eq!(step(&tl), Some(1));
    let run = tl.core.app.lu.wizard.run().unwrap();
    assert_eq!(run.answers["repo"], "acme/web");
    // the same as keys
    let mut k = open(120, 40);
    k.press("down").press("enter");
    assert_eq!(
        k.core.app.lu.wizard.run().unwrap().answers,
        tl.core.app.lu.wizard.run().unwrap().answers
    );
}

#[test]
fn the_wheel_moves_the_highlight_like_up_and_down() {
    let mut tl = open(120, 40);
    let (x, y) = at(&tl, "acme/web");
    tl.wheel(x, y, 2);
    assert_eq!(tl.core.app.lu.wizard.highlight(), 2);
    tl.wheel(x, y, -1);
    assert_eq!(tl.core.app.lu.wizard.highlight(), 1);
    assert_eq!(step(&tl), Some(0));
}

#[test]
fn footer_chips_press_their_keys_and_start_stays_on_the_key() {
    let mut tl = open(120, 40);
    let (x, y) = at(&tl, "Enter next");
    tl.click(x + 1, y);
    assert_eq!(step(&tl), Some(1));
    let (x, y) = at(&tl, "Esc back");
    tl.click(x + 1, y);
    assert_eq!(step(&tl), Some(0));
    let (x, y) = at(&tl, "Esc cancel");
    tl.click(x + 1, y);
    assert!(tl.core.app.layers.is_empty(), "Esc cancel closes");
    // the last step: its chip is plain text, nothing starts
    let mut tl = open(120, 40);
    while tl.core.app.lu.wizard.run().is_some_and(|r| r.step < 4) {
        tl.press("enter");
    }
    tl.type_text("task");
    let (x, y) = at(&tl, "Enter start");
    tl.click(x + 1, y);
    assert!(tl.core.app.lu.wizard.started.is_empty());
    assert_eq!(step(&tl), Some(4));
}

#[test]
fn clicks_and_wheel_outside_the_box_do_nothing() {
    let mut tl = open(120, 40);
    tl.click(1, 1).click(118, 38).wheel(1, 1, 3);
    assert_eq!(step(&tl), Some(0));
    assert_eq!(tl.core.app.lu.wizard.highlight(), 0);
    assert_eq!(tl.core.app.layers, vec![Layer::Wizard]);
}

#[test]
fn clicking_a_picker_row_chooses_it() {
    let mut tl = open(120, 40);
    tl.press("alt+p");
    assert!(tl.render().contains("Run new sessions as"));
    let (x, y) = at(&tl, "Personal");
    tl.click(x + 1, y);
    assert!(!tl.render().contains("Run new sessions as"));
    let run = tl.core.app.lu.wizard.run().unwrap();
    assert_eq!(run.profile.as_deref(), Some("personal"));
    // a chip opens it too
    let (x, y) = at(&tl, "Alt+P profile");
    tl.click(x + 1, y);
    assert!(tl.render().contains("Run new sessions as"));
}

#[test]
fn every_printable_key_types_into_the_filter() {
    let mut tl = open(120, 40);
    tl.type_text("jk1q8");
    assert!(tl.render().contains("jk1q8"), "{}", tl.render());
    assert_eq!(step(&tl), Some(0));
}
