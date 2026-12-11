//! Plan 3.6: the Artifacts lens on demo data. Snapshots: `tests/snapshots/lens/artifacts_*`.

use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program, RtMsg};
use neil_tui::ui::Node;
use neil_tui::views::lens::artifacts::{self as lens, Io, Job};
use neil_tui::views::lens::{self as lenses, Msg as L};
use neil_ui::artifacts::{Artifact, Loaded};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

struct P(App);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        match m {
            Msg::Rt(RtMsg::Resized(..)) => fx.focus = Some(lens::ID.into()),
            Msg::Lens(m) => lenses::update(&mut self.0, m, fx),
            _ => {}
        }
    }
    fn view(&self) -> Node<Msg> {
        lens::view(&self.0)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        lens::mouse(ev)
    }
    fn key(&self, _: &KeyEvent, _: bool) -> Option<Msg> {
        None
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        Some(Msg::Rt(RtMsg::Resized(c, r)))
    }
}

fn art(i: usize) -> Artifact {
    Artifact {
        id: format!("demo{i:02}"),
        url: format!("https://claude.ai/public/artifacts/demo{i:02}"),
        title: Some(format!("Demo artifact {i}")),
        published: i.is_multiple_of(2),
        session_id: Some(format!("demo-session-{i:04}")),
        cloud: i % 3 == 1,
        local_file: (i.is_multiple_of(2) && i % 3 != 1).then(|| format!("/demo/notes{i}.md")),
        updated_at: 1_000_000 - (i as i64) * 4000,
    }
}

fn app(jobs: &Arc<Mutex<Vec<Job>>>) -> App {
    let mut a = App::with_fleet(Fleet::demo(1));
    let j = jobs.clone();
    a.lenses.artifacts.io = Io(Some(Arc::new(move |x| j.lock().unwrap().push(x))));
    a
}

fn loaded(n: usize) -> Msg {
    Msg::Lens(L::Artifacts(lens::Msg::Loaded(
        Loaded {
            profile: "demo".into(),
            rows: (0..n).map(art).collect(),
            scanned_at: Some(999_000),
        },
        1_000_100,
    )))
}

fn tl(n: usize, c: u16, r: u16) -> (TestLoop<P>, Arc<Mutex<Vec<Job>>>) {
    let jobs = Arc::new(Mutex::new(vec![]));
    let mut t = TestLoop::new(P(app(&jobs)), c, r);
    t.msg(Msg::Lens(L::Artifacts(lens::Msg::Opened)));
    t.msg(loaded(n));
    (t, jobs)
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (t, jobs) = tl(12, c, r);
        assert!(matches!(jobs.lock().unwrap()[0], Job::Artifacts));
        let s = t.render();
        assert!(s.contains("Demo artifact 0"), "{s}");
        assert!(s.contains("12 of 12"), "{s}");
        t.snapshot("lens", &format!("artifacts_{c}x{r}"));
    }
}

#[test]
fn keys_kind_filter_and_quick_look() {
    let (mut t, jobs) = tl(12, 120, 40);
    t.press("j").press("j");
    assert_eq!(t.core.app.0.lenses.artifacts.sel, 2);
    t.press("v");
    assert!(t.render().contains("kind: published"));
    assert!(t.render().contains("6 of 12"));
    t.press("v").press("v");
    // filter
    t.press("/").type_text("artifact 7").press("enter");
    assert!(t.render().contains("1 of 12"), "{}", t.render());
    t.press("esc");
    assert!(t.render().contains("12 of 12"));
    // quick look: item 0 is published, local, with a .md file
    t.press("g").press("enter");
    assert!(matches!(jobs.lock().unwrap().last(), Some(Job::Quick(a)) if a.id == "demo00"));
    assert!(t.render().contains("Reading"));
    t.msg(Msg::Lens(L::Artifacts(lens::Msg::Quick(
        "demo00".into(),
        Ok("# Notes\nline two\nline three".into()),
    ))));
    let s = t.render();
    assert!(s.contains("line two") && s.contains("quick look"), "{s}");
    t.press("j");
    assert!(!t.render().contains("# Notes"));
    t.snapshot("lens", "artifacts_quick_120x40");
    t.press("esc");
    assert!(t.render().contains("12 of 12"));
    // r reloads
    t.press("r");
    assert!(matches!(jobs.lock().unwrap().last(), Some(Job::Artifacts)));
    // Enter on a non-quick artifact opens the page
    t.press("j").press("enter");
    assert!(matches!(jobs.lock().unwrap().last(), Some(Job::Open(u)) if u.contains("demo01")));
}

#[test]
fn mouse_selects_and_wheel_scrolls() {
    let (mut t, _) = tl(60, 120, 40);
    t.click(10, 3);
    assert_eq!(t.core.app.0.lenses.artifacts.sel, 1);
    t.wheel(10, 10, 2);
    assert_eq!(t.core.app.0.lenses.artifacts.sel, 1);
}

#[test]
fn unavailable_without_a_spawner() {
    let mut t = TestLoop::new(P(App::with_fleet(Fleet::demo(1))), 80, 24);
    t.msg(Msg::Lens(L::Artifacts(lens::Msg::Opened)));
    assert!(t.render().contains("Unavailable"));
}
