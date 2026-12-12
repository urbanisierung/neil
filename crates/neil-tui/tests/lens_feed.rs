//! Plan 3.5: the Feed lens on demo data, standalone in a small host program.
//! Snapshots: `tests/snapshots/lens/feed_*`.

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::lens::{self, feed};
use neil_tui::{Msg, views};
use neil_ui::chart::{Axis, Chart, Kind};
use neil_ui::views::feed::{Event, SubInfo};
use std::sync::Arc;

struct Host(App);

impl Program for Host {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        views::update(&mut self.0, m, fx);
    }
    fn view(&self) -> Node<Msg> {
        feed::view(&self.0)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        feed::mouse(ev).map(|m| Msg::Lens(lens::Msg::Feed(m)))
    }
}

const NOW: i64 = 1_765_000_000;

fn data() -> feed::Data {
    let kinds = [
        "gh.ci_failed",
        "gh.pr_merged",
        "sub.recovered",
        "claude.done",
    ];
    let events = (1..=14)
        .rev()
        .map(|i| Event {
            id: i,
            ts: NOW - (14 - i) * 5_400 - 600,
            kind: kinds[(i % 4) as usize].into(),
            sub: ["acme-prs", "acme-ci"][(i % 2) as usize].into(),
            title: format!("demo event {i}: checks on acme/demo#{}", 40 + i),
            detail: "Demo detail line one.\nSecond line of the demo message.".into(),
            repo: Some("acme/demo".into()),
            number: Some(40 + i as u64),
            link: None,
        })
        .collect();
    let sub = |id: &str, err: &str| SubInfo {
        id: id.into(),
        kind: "github".into(),
        paused: false,
        last_run: Some(NOW - 600),
        last_error: err.into(),
        runs_today: 3,
        runs_max: Some(20),
        spend_cents: Some(125),
    };
    let t0 = NOW - 6 * 86_400;
    let pts = |f: fn(i64) -> f64| (0..7).map(|d| ((t0 + d * 86_400) as f64, f(d))).collect();
    feed::Data {
        events,
        subs: vec![sub("acme-prs", ""), sub("acme-ci", "demo rate limit")],
        read_upto: 6,
        now: NOW,
        charts: vec![
            Chart::new("flow", "PR flow", Kind::Bar, Axis::Time, "")
                .series("opened", pts(|d| (d * 3 % 5 + 1) as f64)),
            Chart::new("ci", "CI pass rate", Kind::Line, Axis::Time, "%")
                .series("pass", pts(|d| 60.0 + (d * 7 % 4) as f64 * 10.0)),
        ],
        ..Default::default()
    }
}

fn host(c: u16, r: u16) -> TestLoop<Host> {
    let mut t = TestLoop::new(Host(App::with_fleet(Fleet::default())), c, r);
    t.core.focus.set(feed::ID);
    t.msg(Msg::Lens(lens::Msg::Feed(feed::Msg::Loaded(Arc::new(
        data(),
    )))));
    t
}

fn sel_title(t: &TestLoop<Host>) -> String {
    t.core.app.0.lenses.feed.0.screen().title.clone()
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = host(c, r);
        t.press("j");
        let s = t.render();
        assert!(s.contains("demo event 14:"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("feed_{c}x{r}"));
    }
    assert!(host(200, 60).render().contains("PR flow"));
}

#[test]
fn keys_move_filter_mode_and_reload() {
    let mut t = host(120, 40);
    assert!(sel_title(&t).starts_with("Feed"), "{}", sel_title(&t));
    t.press("j");
    assert!(sel_title(&t).contains("acme/demo#"), "{}", sel_title(&t));
    t.press("v");
    assert!(sel_title(&t).starts_with("Feed") || t.render().contains("acme-ci"));
    t.press("v").press("v");
    t.press("/").type_text("demo event 12");
    let s = t.render();
    assert!(s.contains("/ demo event 12"), "{s}");
    assert!(!s.contains("01:06"), "{s}");
    t.press("enter");
    assert!(t.render().contains("02:36") && !t.render().contains("01:06"));
    t.press("esc");
    assert!(t.render().contains("01:06"));
    assert!(!t.core.app.0.lenses.feed.0.reload);
    t.press("r");
    assert!(t.core.app.0.lenses.feed.0.reload);
}

#[test]
fn click_selects_and_wheel_scrolls_only() {
    let mut t = host(120, 40);
    // inner area starts at (1,1); header row 0, event rows follow
    t.click(10, 4);
    assert!(sel_title(&t).contains("acme/demo#"), "{}", sel_title(&t));
    let before = sel_title(&t);
    t.wheel(10, 6, 2);
    assert_eq!(sel_title(&t), before);
}

#[test]
fn empty_data_says_so() {
    let mut t = host(80, 24);
    t.msg(Msg::Lens(lens::Msg::Feed(feed::Msg::Loaded(Arc::new(
        Default::default(),
    )))));
    assert!(t.render().contains("No events"), "{}", t.render());
}
