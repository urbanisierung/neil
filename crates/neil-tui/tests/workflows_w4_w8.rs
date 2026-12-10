//! G3, the part the lenses own: W7 (a PR from the Feed) and W8 (find with `/` in a lens), as
//! scripts on the real `App` with demo data and a fake spawner. W4 (type into the session),
//! W5 (start) and W6 (read the terminal) need the terminal pane, the wizard and the PRs lens
//! of other lanes; their scripts belong to those lanes.

use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::lens::artifacts::{self, Io, Job};
use neil_tui::views::lens::{self, feed, notices};
use neil_ui::artifacts::{Artifact, Loaded};
use neil_ui::stage::LensId;
use neil_ui::views::feed::Event;
use std::sync::{Arc, Mutex};

fn start() -> (TestLoop<App>, Arc<Mutex<Vec<Job>>>) {
    let jobs: Arc<Mutex<Vec<Job>>> = Arc::default();
    let mut a = App::with_fleet(Fleet::demo(3));
    let j = jobs.clone();
    let io = Io(Some(Arc::new(move |x| j.lock().unwrap().push(x))));
    (a.lenses.io, a.lenses.artifacts.io, a.lenses.notices.io) = (io.clone(), io.clone(), io);
    (TestLoop::new(a, 120, 30), jobs)
}

fn open(t: &mut TestLoop<App>, w: LensId) {
    t.msg(Msg::Lens(lens::Msg::Open(w)));
}

fn events() -> feed::Data {
    let events = (1..=4)
        .rev()
        .map(|i| Event {
            id: i,
            ts: 1_765_000_000 - i * 600,
            kind: "gh.pr_merged".into(),
            sub: "acme-prs".into(),
            title: format!("demo PR {i} merged"),
            repo: Some("acme/demo".into()),
            number: Some(40 + i as u64),
            ..Default::default()
        })
        .collect();
    feed::Data {
        events,
        now: 1_765_000_000,
        ..Default::default()
    }
}

#[test]
fn w7_open_the_pull_request_of_a_feed_event() {
    let (mut t, jobs) = start();
    open(&mut t, LensId::Feed);
    t.msg(Msg::Lens(lens::Msg::Feed(feed::Msg::Loaded(Arc::new(
        events(),
    )))));
    assert!(t.render().contains("demo PR 4 merged"), "{}", t.render());
    t.press("j").press("enter");
    let j = jobs.lock().unwrap();
    assert!(
        matches!(j.last(), Some(Job::OpenPr(l)) if l.label().starts_with("acme/demo#")),
        "{j:?}"
    );
}

#[test]
fn w8_find_in_the_feed_by_typing_after_slash() {
    let (mut t, _) = start();
    open(&mut t, LensId::Feed);
    t.msg(Msg::Lens(lens::Msg::Feed(feed::Msg::Loaded(Arc::new(
        events(),
    )))));
    t.press("/").type_text("PR 2");
    let s = t.render();
    assert!(
        s.contains("/ PR 2") && s.contains("demo PR 2 merged"),
        "{s}"
    );
    assert!(!s.contains("demo PR 3 merged"), "{s}");
    t.press("enter").press("esc");
    assert!(t.render().contains("demo PR 3 merged"));
    // Esc with nothing to clear leaves the lens
    t.press("esc");
    assert!(t.render().contains("demo session 00001"));
}

#[test]
fn w8_find_in_artifacts_and_notices() {
    let (mut t, _) = start();
    open(&mut t, LensId::Artifacts);
    let art = |i: usize| Artifact {
        id: format!("demo{i}"),
        url: format!("https://claude.ai/public/artifacts/demo{i}"),
        title: Some(format!("Demo artifact {i}")),
        updated_at: 1_000_000,
        ..Default::default()
    };
    let l = Loaded {
        profile: "demo".into(),
        rows: (0..5).map(art).collect(),
        scanned_at: None,
    };
    t.msg(Msg::Lens(lens::Msg::Artifacts(artifacts::Msg::Loaded(
        l, 1_000_100,
    ))));
    t.press("/").type_text("artifact 3").press("enter");
    let s = t.render();
    assert!(s.contains("1 of 5") && s.contains("Demo artifact 3"), "{s}");
    t.press("esc").press("esc");
    // the Stage is back; the notices lens finds by reason
    open(&mut t, LensId::Notices);
    let items = (0..6)
        .map(|i| notices::Item {
            session: format!("sess{i:04}-demo"),
            reason: ["needs_me", "failed"][i % 2].into(),
            bridge: "os".into(),
            at: 1_000_000 - i as i64 * 700,
        })
        .collect();
    t.msg(Msg::Lens(lens::Msg::Notices(notices::Msg::Loaded(
        items, 1_000_100,
    ))));
    t.press("/").type_text("failed").press("enter");
    assert!(t.render().contains("3 of 6"), "{}", t.render());
    t.press("esc").press("j");
    t.press("enter");
    // Enter asked for the session: the lens is left
    assert_eq!(t.core.app.host.lens(), None);
}
