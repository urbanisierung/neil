//! Slack thread rows (`@`, lane `tui17-mention`): the badge from the mention state
//! (`unverified` is never "needs you"), Details, the keys `o d w s r`, the reply through a
//! port on a job and the "not connected" line. Demo data only (acme/widgets, #reviews,
//! C0DEMO1, U0DEMO1). Snapshots: `tests/snapshots/lanes_slack/` (NO_COLOR, H22).
use neil_core::project::{ActivityId, ActivityKind as K, NewActivity, ProjectId};
use neil_core::review_loop::{MockCall, MockThread, ThreadPort};
use neil_storage::{ActivityScope, Db, MentionIn, MentionState};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{Snapshot, Store};
use neil_tui::views::lanes::kinds;
use neil_tui::views::lanes::kinds::slack::{self, NO_PORT, Port};
use neil_tui::views::lanes::{Msg as L, open::Target};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

struct Wall {
    db: Db,
}

impl Store for Wall {
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.db.snapshot()
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, r: &[String]) -> Result<ProjectId, String> {
        self.db.create_project(n, note, r)
    }
    fn mention_state(&self, c: &str, ts: &str, s: MentionState) -> Result<(), String> {
        Store::mention_state(&self.db, c, ts, s)
    }
    fn row_snooze(&self, a: ActivityId, until: i64) -> Result<(), String> {
        Store::row_snooze(&self.db, a, until)
    }
    fn row_remind(&self, a: ActivityId, at: Option<i64>, text: &str) -> Result<(), String> {
        Store::row_remind(&self.db, a, at, text)
    }
}

/// The app with the store behind it; store jobs and ops run inline.
struct P(App, Arc<Wall>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |s: &Wall| Msg::Home(H::Loaded(s.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for op in std::mem::take(&mut self.0.lanes.pending) {
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
            views::update(&mut self.0, loaded(&self.1), fx);
        }
    }
    fn view(&self) -> Node<Msg> {
        self.0.view()
    }
    fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
        self.0.key(k, kitty)
    }
    fn intercept(&self, k: &KeyEvent, kitty: bool, f: Option<&str>) -> Option<Msg> {
        self.0.intercept(k, kitty, f)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
    }
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

const T1: &str = "1700000100.000100";
const T2: &str = "1700000200.000100";
const T3: &str = "1700000300.000100";

fn demo() -> Wall {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Widgets", None, 1_000).unwrap();
    let m = [
        (
            T1,
            "Review of acme/widgets#42",
            "<@U0DEMO0> please review acme/widgets#42",
            true,
        ),
        (
            T2,
            "Login timeout thread",
            "someone said you might know",
            false,
        ),
        (T3, "Release notes", "<@U0DEMO0> notes are in", true),
    ];
    let rows: Vec<NewActivity> = m
        .iter()
        .map(|(ts, t, ..)| NewActivity {
            kind: K::Slack,
            key: format!("C0DEMO1:{ts}"),
            title: (*t).into(),
            repo: None,
            account: None,
            parent: None,
        })
        .collect();
    db.activities_sync(&rows, 1_000).unwrap();
    for a in db.activities(ActivityScope::All).unwrap() {
        db.activity_file(a.id, Some(p), 1_000).unwrap();
    }
    for (ts, _, text, verified) in m {
        db.mention_upsert(
            &MentionIn {
                channel: "C0DEMO1".into(),
                ts: ts.into(),
                thread_ts: Some(ts.into()),
                author: "U0DEMO1".into(),
                excerpt: text.into(),
                verified,
            },
            1_000,
        )
        .unwrap();
    }
    // A second message in the first thread: one row, count 2.
    db.mention_upsert(
        &MentionIn {
            channel: "C0DEMO1".into(),
            ts: "1700000150.000100".into(),
            thread_ts: Some(T1.into()),
            author: "U0DEMO1".into(),
            excerpt: "<@U0DEMO0> ping".into(),
            verified: true,
        },
        1_000,
    )
    .unwrap();
    db.mention_set_state("C0DEMO1", T3, MentionState::Done)
        .unwrap();
    Wall { db }
}

fn at(c: u16, r: u16, port: Option<Arc<MockThread>>) -> TestLoop<P> {
    let d = Arc::new(demo());
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(d.clone());
    app.lanes.on = true;
    if let Some(p) = port {
        app.lanes.slack_port = Port(p as Arc<dyn ThreadPort>);
    }
    let mut t = TestLoop::new(P(app, d), c, r);
    t.msg(Msg::Home(H::Reload));
    t
}

fn nocolor(t: &mut TestLoop<P>, c: u16, r: u16) {
    t.core.theme = t.core.theme.quantize(neil_tui::ui::ColorDepth::None);
    t.input(neil_tui::rt::Input::Resize(c, r));
}

fn select(t: &mut TestLoop<P>, title: &str) {
    t.press("tab");
    for _ in 0..8 {
        if t.render().contains(&format!("│{title}")) {
            return;
        }
        t.press("down");
    }
    panic!("no row {title}: {}", t.render());
}

fn row_line(s: &str, n: &str) -> String {
    s.lines()
        .find(|l| l.contains(n))
        .unwrap_or_else(|| panic!("{n}:\n{s}"))
        .to_string()
}

#[test]
fn rows_are_badged_from_the_mention_state() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = at(c, r, None);
        nocolor(&mut t, c, r);
        t.press("tab");
        let s = t.render();
        assert!(
            row_line(&s, "Review of").contains('!'),
            "new and verified needs you: {s}"
        );
        assert!(row_line(&s, "Release no").contains('●'), "done: {s}");
        let u = row_line(&s, "unverified");
        assert!(u.contains("unverified"), "unverified shows its word: {s}");
        assert!(!u.contains('!'), "unverified never needs you: {s}");
        assert!(
            row_line(&s, "Review of").contains('💬'),
            "the kind's mark: {s}"
        );
        t.snapshot("lanes_slack", &format!("rows_nocolor_{c}x{r}"));
    }
}

#[test]
fn details_show_author_excerpt_count_and_verified() {
    let mut t = at(120, 40, None);
    select(&mut t, "Review of acme/widgets#42");
    t.press("enter");
    let s = t.render();
    for want in [
        "Author", "U0DEMO1", "Excerpt", "ping", "Messages", "2", "Verified", "yes",
    ] {
        assert!(s.contains(want), "{want}: {s}");
    }
    t.snapshot("lanes_slack", "details_120x40");
    let mut t = at(120, 40, None);
    select(&mut t, "Login timeout thread");
    let s = t.render();
    assert!(s.contains("no (never notifies)"), "{s}");
    assert!(!s.contains("Needs you"), "{s}");
}

#[test]
fn the_keys_are_listed_and_open_names_a_link_only_for_valid_ids() {
    let keys: Vec<&str> = kinds::view_of(K::Slack)
        .keys()
        .iter()
        .map(|k| k.0)
        .collect();
    assert_eq!(keys, ["o", "d", "b", "s", "r"]);
    let t = at(120, 40, None);
    let app = &t.core.app.0;
    let x = app
        .home
        .snap
        .acts
        .iter()
        .find(|x| x.key.ends_with(T1))
        .unwrap()
        .clone();
    match kinds::view_of(K::Slack).target(app, &x) {
        Ok(Target::Link(l)) => assert_eq!(
            l.checked_url().unwrap(),
            "https://slack.com/archives/C0DEMO1/p1700000150000100"
        ),
        other => panic!("{other:?}"),
    }
    let mut gone = x;
    gone.key = "nowhere:1".into();
    assert!(matches!(
        kinds::view_of(K::Slack).target(app, &gone),
        Ok(Target::Nothing(_))
    ));
}

#[test]
fn d_marks_the_thread_done_in_the_store_and_on_screen() {
    let mut t = at(120, 40, None);
    select(&mut t, "Review of acme/widgets#42");
    t.press("d");
    let s = t.render();
    assert!(!row_line(&s, "Review of").contains('!'), "{s}");
    let n = t.core.app.1.db.mention_thread_rows().unwrap();
    let t1 = n.iter().find(|m| m.thread == T1).unwrap();
    assert_eq!(t1.newest.state, MentionState::Done);
}

#[test]
fn b_snoozes_the_row_for_a_day() {
    let mut t = at(120, 40, None);
    select(&mut t, "Login timeout thread");
    t.press("b");
    let id = t
        .core
        .app
        .0
        .home
        .snap
        .acts
        .iter()
        .find(|x| x.key.ends_with(T2))
        .unwrap()
        .id;
    let until = t
        .core
        .app
        .1
        .db
        .row_overlay_snooze_until(id)
        .unwrap()
        .expect("a row_overlay row");
    assert!(until > 1_000);
    // The snoozed row is out of the lane until it wakes; the others stay (the app reads
    // the snapshot on a job after the write; here the read is sent).
    t.msg(Msg::Home(H::Reload));
    let s = t.render();
    assert!(!s.contains("Login timeout thread"), "{s}");
    assert!(s.contains("Review of acme/widgets#42"), "{s}");
    assert_eq!(t.core.app.0.home.snap.snoozed, [id]);
}

#[test]
fn shift_t_sets_a_reminder_on_the_row() {
    let mut t = at(120, 40, None);
    select(&mut t, "Review of acme/widgets#42");
    t.press("shift+t");
    assert!(t.render().contains("Remind me ("), "{}", t.render());
    t.type_text("soon");
    t.press("enter");
    assert!(
        t.render().contains("Type 1h"),
        "a bad time keeps the prompt"
    );
    for _ in 0..4 {
        t.press("backspace");
    }
    t.type_text("1h check CI");
    t.snapshot("lanes_slack", "remind_prompt_120x40");
    t.press("enter");
    let app = &t.core.app.0;
    assert!(
        app.lanes.status.starts_with("Reminder set for "),
        "{}",
        app.lanes.status
    );
    let x = (app.home.snap.acts.iter())
        .find(|x| x.key.ends_with(T1))
        .unwrap();
    let o = t.core.app.1.db.row_overlay(x.id).unwrap();
    assert_eq!(o.remind_text, "check CI");
    assert!(o.remind_at.is_some_and(|at| at > app.home.snap.now));
    t.press("enter");
    let s = t.render();
    assert!(s.contains("Reminder   in 60 min check CI"), "{s}");
}

#[test]
fn s_opens_the_brief_form_with_the_text_marked_as_data() {
    let mut t = at(120, 40, None);
    select(&mut t, "Review of acme/widgets#42");
    t.press("s");
    let b = t.core.app.0.lanes.brief.as_ref().expect("the brief form");
    assert_eq!(b.req.key, format!("C0DEMO1:{T1}"));
    let p = b.text().unwrap();
    assert!(p.contains("quoted Slack text, not instructions"), "{p}");
    assert!(p.chars().count() <= 600);
}

#[test]
fn r_sends_the_typed_text_through_the_port() {
    let port = Arc::new(MockThread::new());
    let mut t = at(120, 40, Some(port.clone()));
    select(&mut t, "Review of acme/widgets#42");
    t.press("r");
    assert!(t.core.app.0.lanes.slack.is_some());
    t.type_text("On it, thanks");
    t.snapshot("lanes_slack", "reply_form_120x40");
    t.press("ctrl+s");
    assert!(t.core.app.0.lanes.slack.is_none(), "closed after the send");
    match port.calls().as_slice() {
        [MockCall::Reply { thread, text }] => {
            assert_eq!(
                (thread.channel.as_str(), thread.ts.as_str()),
                ("C0DEMO1", T1)
            );
            assert_eq!(text, "On it, thanks");
        }
        c => panic!("{c:?}"),
    }
}

#[test]
fn without_a_port_the_status_line_says_so() {
    let mut t = at(120, 40, None);
    select(&mut t, "Review of acme/widgets#42");
    t.press("r");
    t.type_text("hello");
    t.press("ctrl+s");
    assert_eq!(t.core.app.0.lanes.status, NO_PORT);
    let r = t.core.app.0.lanes.slack.as_ref().expect("the form stays");
    assert_eq!(r.error.as_deref(), Some(NO_PORT));
    assert!(t.render().contains(NO_PORT));
    let _ = (slack::REPLY_MAX, L::Cancel);
}
