//! Plan 3.5: the Diary lens on demo data, standalone in a small host program.
//! Snapshots: `tests/snapshots/lens/diary_*`.

use neil_core::diary::{Entry, Learning, Topic};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::lens::{self, diary};
use neil_tui::{Msg, views};
use std::sync::Arc;

struct Host(App);

impl Program for Host {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        views::update(&mut self.0, m, fx);
    }
    fn view(&self) -> Node<Msg> {
        diary::view(&self.0)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        diary::mouse(ev).map(|m| Msg::Lens(lens::Msg::Diary(m)))
    }
}

const T0: i64 = 1796720400;

fn data() -> diary::Data {
    let topic = |id, parent, title: &str| Topic {
        id,
        parent,
        title: title.into(),
        archived: false,
    };
    let entries = (0..8)
        .map(|i| Entry {
            id: format!("demo-session-{i}"),
            title: format!("demo session {i}: refactor module {i}"),
            repo: Some("acme/demo".into()),
            profile: "default".into(),
            location: "local".into(),
            created_at: T0 + i * 21_600,
            updated_at: T0 + i * 21_600 + 2_400 + i * 300,
            topic: [Some(2), Some(2), Some(3), None][(i % 4) as usize],
            topic_origin: Some("user".into()),
            summary: (i % 2 == 0).then(|| "Demo summary of what the session did.".into()),
            pr_titles: vec![format!("Demo PR {i}")],
            outcome: ["merged #482", "PR open", "no PR", ""][(i % 4) as usize].into(),
            cost: format!("~${}.10", i + 1),
            cost_usd: Some(i as f64 + 1.1),
            ..Default::default()
        })
        .collect();
    let learning = |id, text: &str, status: &str| Learning {
        id,
        topic_id: Some(2),
        kind: "learning".into(),
        text: text.into(),
        status: status.into(),
        origin: "user".into(),
        ..Default::default()
    };
    diary::Data {
        entries,
        topics: vec![
            topic(1, None, "Platform"),
            topic(2, Some(1), "CI"),
            topic(3, None, "Docs"),
        ],
        learnings: vec![
            learning(1, "Run the demo suite before pushing.", "accepted"),
            learning(2, "Pin the demo toolchain.", "proposed"),
        ],
        today: "2026-12-10".into(),
        ..Default::default()
    }
}

fn host(c: u16, r: u16) -> TestLoop<Host> {
    let mut t = TestLoop::new(Host(App::with_fleet(Fleet::default())), c, r);
    t.core.focus.set(diary::ID);
    t.msg(Msg::Lens(lens::Msg::Diary(diary::Msg::Loaded(Arc::new(
        data(),
    )))));
    t
}

fn title(t: &TestLoop<Host>) -> String {
    t.core.app.0.lenses.diary.0.screen().title.clone()
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = host(c, r);
        t.press("j");
        let s = t.render();
        assert!(s.contains("demo session"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("diary_{c}x{r}"));
    }
}

#[test]
fn keys_switch_mode_search_and_select() {
    let mut t = host(120, 40);
    assert_eq!(title(&t), "Diary · timeline");
    t.press("v");
    assert_eq!(title(&t), "Diary · topics");
    let s = t.render();
    assert!(
        s.contains("Platform") && s.contains("CI") && s.contains("No topic"),
        "{s}"
    );
    t.press("j").press("j");
    assert!(t.render().contains("learnings"), "{}", t.render());
    t.press("v");
    t.press("/").type_text("module 5").press("enter");
    let s = t.render();
    assert!(
        s.contains("demo session 5") && !s.contains("demo session 4"),
        "{s}"
    );
    t.press("esc");
    assert!(t.render().contains("demo session 4"));
}

#[test]
fn click_selects_and_empty_says_so() {
    let mut t = host(120, 40);
    t.click(10, 3);
    assert!(
        t.core
            .app
            .0
            .lenses
            .diary
            .0
            .screen()
            .rows
            .iter()
            .any(|r| r.selected)
    );
    t.msg(Msg::Lens(lens::Msg::Diary(diary::Msg::Loaded(Arc::new(
        Default::default(),
    )))));
    assert!(t.render().contains("No sessions yet"), "{}", t.render());
}
