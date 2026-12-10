//! Plan 3.6: the Notices lens on demo data. Snapshots: `tests/snapshots/lens/notices_*`.

use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program, RtMsg};
use neil_tui::ui::Node;
use neil_tui::views::lens::artifacts::{Io, Job};
use neil_tui::views::lens::notices::{self as lens, Item};
use neil_tui::views::lens::{self as lenses, Msg as L};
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

fn items(n: usize) -> Vec<Item> {
    (0..n)
        .map(|i| Item {
            session: format!("sess{i:04}-demo"),
            reason: ["needs_me", "failed", "done"][i % 3].into(),
            bridge: ["os", "slack"][i % 2].into(),
            at: 1_000_000 - i as i64 * 700,
        })
        .collect()
}

fn tl(n: usize, c: u16, r: u16) -> (TestLoop<P>, Arc<Mutex<Vec<Job>>>) {
    let jobs = Arc::new(Mutex::new(vec![]));
    let mut a = App::with_fleet(Fleet::demo(1));
    let j = jobs.clone();
    a.lenses.notices.io = Io(Some(Arc::new(move |x| j.lock().unwrap().push(x))));
    let mut t = TestLoop::new(P(a), c, r);
    t.msg(Msg::Lens(L::Notices(lens::Msg::Opened)));
    t.msg(Msg::Lens(L::Notices(lens::Msg::Loaded(
        items(n),
        1_000_100,
    ))));
    (t, jobs)
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (t, jobs) = tl(9, c, r);
        assert!(matches!(jobs.lock().unwrap()[0], Job::Notices));
        let s = t.render();
        assert!(
            s.contains("needs you") && s.contains("desktop notification"),
            "{s}"
        );
        t.snapshot("lens", &format!("notices_{c}x{r}"));
    }
}

#[test]
fn keys_filter_pick_and_reload() {
    let (mut t, jobs) = tl(9, 120, 40);
    t.press("j").press("j");
    assert_eq!(t.core.app.0.lenses.notices.sel, 2);
    t.press("enter");
    assert_eq!(
        t.core.app.0.lenses.notices.goto.as_deref(),
        Some("sess0002-demo")
    );
    t.press("/").type_text("failed").press("enter");
    assert!(t.render().contains("3 of 9"), "{}", t.render());
    t.press("esc");
    assert!(t.render().contains("9 of 9"));
    t.press("r");
    assert!(matches!(jobs.lock().unwrap().last(), Some(Job::Notices)));
}

#[test]
fn click_selects_and_empty_says_so() {
    let (mut t, _) = tl(9, 120, 40);
    t.click(10, 4);
    assert_eq!(t.core.app.0.lenses.notices.sel, 2);
    t.msg(Msg::Lens(L::Notices(lens::Msg::Loaded(vec![], 1))));
    assert!(t.render().contains("Notices is empty."));
    let mut u = TestLoop::new(P(App::with_fleet(Fleet::demo(1))), 80, 24);
    u.msg(Msg::Lens(L::Notices(lens::Msg::Opened)));
    assert!(u.render().contains("Unavailable"));
}
