//! Task 3.4: the Workflows lens at three sizes, keys and mouse. Snapshots:
//! `tests/snapshots/lens/workflows_*`.

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::lens::{self, workflows};
use neil_tui::views::update;
use neil_ui::views::workflows::{Data, Level, Run, Step, Workflow};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

struct Host(App);

impl Program for Host {
    type Msg = neil_tui::Msg;
    fn update(&mut self, m: Self::Msg, fx: &mut Fx) {
        update(&mut self.0, m, fx);
    }
    fn view(&self) -> Node<Self::Msg> {
        workflows::view(&self.0)
    }
    fn key(&self, k: &KeyEvent, _: bool) -> Option<Self::Msg> {
        workflows::key(k)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Self::Msg> {
        Some(neil_tui::Msg::Rt(neil_tui::rt::RtMsg::Resized(c, r)))
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Self::Msg> {
        workflows::mouse(ev)
    }
}

const NOW: i64 = 1_800_000_000;

fn step(id: &str, status: &str, out: usize) -> Step {
    Step {
        id: id.into(),
        attempt: 1,
        status: status.into(),
        started: NOW - 600,
        ended: Some(NOW - 540),
        error: (status == "failed").then(|| "exit status 1".into()),
        results: vec![("files".into(), "12".into())],
        output: (0..out).map(|i| format!("line {i}: demo output")).collect(),
        output_total: out + 5,
    }
}

fn run(id: &str, status: &str, steps: bool) -> Run {
    Run {
        id: id.into(),
        trigger: "schedule".into(),
        status: status.into(),
        started: NOW - 3600,
        ended: Some(NOW - 3500),
        steps: steps.then(|| vec![step("fetch", "ok", 3), step("build", status, 40)]),
        ..Run::default()
    }
}

fn data() -> Data {
    let wf = |name: &str, rule: &str, runs: Vec<Run>| Workflow {
        name: name.into(),
        description: format!("Demo workflow {name}"),
        rule: rule.into(),
        enabled: true,
        runs,
        ..Workflow::default()
    };
    Data {
        items: vec![
            wf(
                "nightly-build",
                "cron 30 2 * * * UTC",
                vec![
                    run("run-0001-aaaa", "failed", true),
                    run("run-0000-bbbb", "ok", false),
                ],
            ),
            wf(
                "triage-inbox",
                "every 6h",
                vec![run("run-0002-cccc", "ok", true)],
            ),
            wf("release-notes", "", vec![]),
        ],
        dir: "~/.neil/workflows".into(),
        loaded: true,
        ..Data::default()
    }
}

fn lens_at(cols: u16, rows: u16) -> TestLoop<Host> {
    let mut t = TestLoop::new(Host(App::with_fleet(Fleet::demo(1))), cols, rows);
    let m = |m| neil_tui::Msg::Lens(lens::Msg::Workflows(m));
    t.core.msg(m(workflows::Msg::Now(NOW)));
    t.core.msg(m(workflows::Msg::Loaded(Arc::new(data()))));
    t.press("ctrl+l"); // an ignored key: draws
    t
}

fn nav(t: &TestLoop<Host>) -> &neil_ui::views::workflows::State {
    &t.core.app.0.lenses.workflows.nav
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = lens_at(c, r);
        let s = t.render();
        assert!(s.contains("nightly-build"), "{c}x{r}:\n{s}");
        assert!(s.contains("Schedule"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("workflows_{c}x{r}"));
    }
}

#[test]
fn levels_open_and_close_by_keys() {
    let mut t = lens_at(120, 40);
    t.press("l");
    assert_eq!(nav(&t).level, Level::Runs);
    assert!(t.render().contains("Runs of nightly-build"));
    t.press("j").press("k").press("enter");
    assert_eq!(nav(&t).level, Level::Steps);
    let s = t.render();
    assert!(s.contains("Output, lines"), "{s}");
    t.snapshot("lens", "workflows_steps_120x40");
    t.press("]");
    assert!(nav(&t).out_top == 0, "3 lines of output do not page");
    t.press("esc").press("esc");
    assert_eq!(nav(&t).level, Level::Workflows);
    t.press("esc"); // at the top: stays
    assert_eq!(nav(&t).level, Level::Workflows);
}

#[test]
fn run_without_steps_is_not_entered() {
    let mut t = lens_at(120, 40);
    t.press("enter").press("j").press("enter");
    assert_eq!(nav(&t).level, Level::Runs);
    assert!(t.render().contains("not loaded"));
}

#[test]
fn click_selects_and_double_click_opens() {
    let mut t = lens_at(120, 40);
    t.click(5, 2);
    assert_eq!(nav(&t).wf.sel, 1);
    assert!(t.render().contains("Demo workflow triage-inbox"));
    t.click(5, 2).click(5, 2);
    assert_eq!(nav(&t).level, Level::Runs);
}

#[test]
fn empty_and_loading_say_so() {
    let mut t = TestLoop::new(Host(App::with_fleet(Fleet::demo(1))), 80, 24);
    assert!(t.render().contains("Reading the workflows"));
    let m = workflows::Msg::Loaded(Arc::new(Data {
        loaded: true,
        ..Data::default()
    }));
    t.core.msg(neil_tui::Msg::Lens(lens::Msg::Workflows(m)));
    t.press("ctrl+l");
    assert!(t.render().contains("No workflows"), "{}", t.render());
}
