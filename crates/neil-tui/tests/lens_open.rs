//! Opening the lenses in the real `App` (in place of the Stage), their loader jobs through a
//! fake spawner, and the unavailable state when there is none.

use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::lens::artifacts::{self, Io, Job};
use neil_tui::views::lens::{self, feed, workflows};
use neil_ui::artifacts::{Artifact, Loaded};
use neil_ui::registry::ViewId;
use neil_ui::stage::LensId;
use neil_ui::views::feed::Event;
use neil_ui::views::workflows::{Data, Workflow};
use std::sync::{Arc, Mutex};

type Jobs = Arc<Mutex<Vec<Job>>>;

fn app() -> (App, Jobs) {
    let jobs: Jobs = Arc::default();
    let mut a = App::with_fleet(Fleet::demo(3));
    let j = jobs.clone();
    let io = Io(Some(Arc::new(move |x| j.lock().unwrap().push(x))));
    a.lenses.io = io.clone();
    a.lenses.artifacts.io = io;
    (a, jobs)
}

fn open(t: &mut TestLoop<App>, w: LensId) {
    t.msg(Msg::Lens(lens::Msg::Open(w)));
}

#[test]
fn without_a_spawner_the_lens_says_unavailable() {
    let mut t = TestLoop::new(App::with_fleet(Fleet::demo(3)), 100, 30);
    assert!(t.render().contains("demo session 00000"));
    open(&mut t, LensId::Artifacts);
    let s = t.render();
    assert!(s.contains("Unavailable"), "{s}");
    assert!(
        !s.contains("demo session 00000"),
        "the lens replaces the Stage:\n{s}"
    );
    t.press("esc");
    assert!(t.render().contains("demo session 00000"));
    assert_eq!(t.core.app.host.lens(), None);
}

#[test]
fn artifacts_open_load_and_esc_closes() {
    let (a, jobs) = app();
    let mut t = TestLoop::new(a, 100, 30);
    open(&mut t, LensId::Artifacts);
    assert!(matches!(jobs.lock().unwrap()[..], [Job::Artifacts]));
    assert!(t.render().contains("Reading"));
    let art = |i: usize| Artifact {
        id: format!("demo{i}"),
        url: format!("https://claude.ai/public/artifacts/demo{i}"),
        title: Some(format!("Demo artifact {i}")),
        updated_at: 1_000_000,
        ..Default::default()
    };
    let l = Loaded {
        profile: "demo".into(),
        rows: (0..3).map(art).collect(),
        scanned_at: None,
    };
    t.msg(Msg::Lens(lens::Msg::Artifacts(artifacts::Msg::Loaded(
        l, 1_000_100,
    ))));
    assert!(t.render().contains("Demo artifact 2"));
    t.press("j").click(10, 3);
    t.press("esc");
    assert!(t.render().contains("demo session 00001"));
}

fn feed_data() -> feed::Data {
    let events = (1..=3)
        .rev()
        .map(|i| Event {
            id: i,
            ts: 1_765_000_000 - i * 600,
            kind: "gh.ci_failed".into(),
            sub: "acme-ci".into(),
            title: format!("demo event {i}"),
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
fn feed_loads_reloads_and_writes_through_jobs() {
    let (a, jobs) = app();
    let mut t = TestLoop::new(a, 120, 30);
    open(&mut t, LensId::Feed);
    assert!(matches!(jobs.lock().unwrap()[..], [Job::Hub(ViewId::Feed)]));
    t.msg(Msg::Lens(lens::Msg::Feed(feed::Msg::Loaded(Arc::new(
        feed_data(),
    )))));
    assert!(t.render().contains("demo event 3"));
    t.press("r");
    t.press("space");
    let j = jobs.lock().unwrap();
    assert!(matches!(j[1], Job::Hub(ViewId::Feed)), "{j:?}");
    assert!(
        matches!(&j[2], Job::Kv(k, v) if k.contains("read") && v == "3"),
        "{j:?}"
    );
    drop(j);
    assert!(!t.core.app.lenses.feed.0.reload);
    t.press("esc");
    assert_eq!(t.core.app.host.lens(), None);
}

#[test]
fn workflows_open_load_and_leave() {
    let (a, jobs) = app();
    let mut t = TestLoop::new(a, 120, 30);
    open(&mut t, LensId::Workflows);
    assert!(matches!(jobs.lock().unwrap()[..], [Job::Workflows]));
    assert!(t.render().contains("Reading the workflows"));
    let d = Data {
        items: vec![Workflow {
            name: "nightly-build".into(),
            ..Workflow::default()
        }],
        loaded: true,
        ..Data::default()
    };
    t.msg(Msg::Lens(lens::Msg::Workflows(workflows::Msg::Loaded(
        Arc::new(d),
    ))));
    assert!(t.render().contains("nightly-build"));
    t.press("r");
    assert!(matches!(jobs.lock().unwrap()[1], Job::Workflows));
    t.press("esc");
    assert_eq!(t.core.app.host.lens(), None);
}
