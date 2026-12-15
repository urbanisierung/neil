//! Plan §2.5: the review queue lens on demo data and the mock ports.
//! Snapshots: `tests/snapshots/lens/review_queue_*`.

use neil_core::review_loop::{
    Finding, FindingSource, LoopState, MockCall, MockSession, MockThread, PortError, ThreadRef,
};
use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program, RtMsg};
use neil_tui::ui::Node;
use neil_tui::views::lens::review_queue::{
    self as rq, Io, Item, LoopRow, MockLoop, Ports, Section,
};
use neil_tui::views::lens::{self as lenses, Msg as L};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

struct P(App);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        match m {
            Msg::Rt(RtMsg::Resized(..)) => fx.focus = Some(rq::ID.into()),
            Msg::Lens(m) => lenses::update(&mut self.0, m, fx),
            _ => {}
        }
    }
    fn view(&self) -> Node<Msg> {
        rq::view(&self.0)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        rq::mouse(ev)
    }
    fn key(&self, _: &KeyEvent, _: bool) -> Option<Msg> {
        None
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        Some(Msg::Rt(RtMsg::Resized(c, r)))
    }
}

const NOW: i64 = 1_800_000_000;

fn finding(t: &str) -> Finding {
    Finding {
        source: FindingSource::Copilot,
        author: "copilot".into(),
        path: "src/lib.rs".into(),
        line: 12,
        text: t.into(),
    }
}

fn lp(state: LoopState, af: Option<bool>) -> LoopRow {
    LoopRow {
        state,
        round: 2,
        max_rounds: 3,
        looks: 5,
        max_looks: 24,
        auto_fix: af,
        session: Some("sess-demo".into()),
        thread: None,
        cursor: String::new(),
        findings: vec![finding("Unwrap can panic"), finding("Name is unclear\u{7}")],
        slack_root: None,
        slack_reply: None,
    }
}

fn it(pr: u32, sec: Section, age_h: i64, l: Option<LoopRow>) -> Item {
    Item {
        repo: "acme/widgets".into(),
        pr,
        title: format!("Demo change {pr}"),
        section: sec,
        at: NOW - age_h * 3600,
        lp: l,
    }
}

fn items() -> Vec<Item> {
    let mut th = lp(LoopState::SlackWait, Some(false));
    th.thread = Some(ThreadRef::new("#reviews", "1700000000.000001"));
    vec![
        it(1, Section::Needs, 2, None),
        it(
            2,
            Section::Returned,
            5,
            Some(lp(LoopState::CopilotFindings, Some(true))),
        ),
        it(
            3,
            Section::WaitBot,
            3,
            Some(lp(LoopState::CopilotWait, None)),
        ),
        it(4, Section::WaitHuman, 60, Some(th)),
        it(
            5,
            Section::Clean,
            1,
            Some(lp(LoopState::CopilotClean, Some(false))),
        ),
        it(6, Section::Done, 1, None),
    ]
}

struct Rig {
    t: TestLoop<P>,
    jobs: Arc<Mutex<Vec<rq::Job>>>,
    thread: Arc<MockThread>,
    session: Arc<MockSession>,
    lp: Arc<MockLoop>,
}

fn rig(c: u16, r: u16) -> Rig {
    let jobs = Arc::new(Mutex::new(vec![]));
    let mut a = App::with_fleet(Fleet::demo(1));
    let j = jobs.clone();
    a.lenses.review_queue.io = Io(Some(Arc::new(move |x| j.lock().unwrap().push(x))));
    a.lenses.review_queue.channel = Some("#reviews".into());
    let mut t = TestLoop::new(P(a), c, r);
    t.msg(Msg::Lens(L::ReviewQueue(rq::Msg::Loaded(items(), NOW))));
    Rig {
        t,
        jobs,
        thread: Arc::new(MockThread::new()),
        session: Arc::new(MockSession::idle()),
        lp: Arc::new(MockLoop::default()),
    }
}

impl Rig {
    fn ports(&self) -> Ports {
        Ports {
            thread: self.thread.clone(),
            session: self.session.clone(),
            lp: self.lp.clone(),
        }
    }
    /// Runs the queued jobs on the mock ports (what the job thread does) and feeds the answers.
    fn pump(&mut self) {
        let jobs: Vec<_> = self.jobs.lock().unwrap().drain(..).collect();
        for j in jobs {
            let m = rq::run(&self.ports(), j);
            self.t.msg(m);
        }
    }
    fn goto(&mut self, pr: u32) {
        for key in ["j", "k"] {
            for _ in 0..12 {
                if self
                    .t
                    .core
                    .app
                    .0
                    .lenses
                    .review_queue
                    .current()
                    .map(|i| i.pr)
                    == Some(pr)
                {
                    return;
                }
                self.t.press(key);
            }
        }
        panic!("pr {pr} not reachable");
    }
    fn status(&self) -> String {
        self.t.core.app.0.lenses.review_queue.status.clone()
    }
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let g = rig(c, r);
        let s = g.t.render();
        for want in [
            "Needs my review",
            "Returned to me",
            "Done today",
            "round 2/3",
            "looks 5/24",
        ] {
            assert!(
                s.contains(want) || c == 80 && want == "looks 5/24",
                "{want}\n{s}"
            );
        }
        g.t.snapshot("lens", &format!("review_queue_{c}x{r}"));
    }
}

#[test]
fn h23_warning_and_stale_marker_show() {
    let mut g = rig(200, 60);
    g.goto(2);
    let s = g.t.render();
    assert!(s.contains("Auto-fix is on"), "{s}");
    g.goto(3);
    assert!(g.t.render().contains("Auto-fix state unknown"));
    g.goto(4);
    assert!(g.t.render().contains("stale"), "{}", g.t.render());
}

#[test]
fn selection_skips_headers() {
    let mut g = rig(120, 40);
    assert_eq!(
        g.t.core.app.0.lenses.review_queue.current().map(|i| i.pr),
        Some(1)
    );
    for _ in 0..20 {
        g.t.press("j");
        assert!(g.t.core.app.0.lenses.review_queue.current().is_some());
    }
}

#[test]
fn brief_preview_edit_send_and_sanitise() {
    let mut g = rig(120, 40);
    g.goto(2);
    g.t.press("b");
    let s = g.t.render();
    assert!(
        s.contains("Preview") && s.contains("Unwrap can panic"),
        "{s}"
    );
    assert!(!s.contains('\u{7}'));
    // Every letter types into the field, shortcuts included.
    g.t.type_text("b c p x.?q");
    assert!(g.jobs.lock().unwrap().is_empty(), "no write before Enter");
    g.t.press("enter");
    g.pump();
    let calls = g.session.calls();
    assert_eq!(calls.len(), 1);
    let MockCall::SendBrief { session_id, brief } = &calls[0] else {
        panic!()
    };
    assert_eq!(session_id, "sess-demo");
    assert!(
        brief.ends_with("b c p x.?q") && brief.contains("src/lib.rs:12"),
        "{brief}"
    );
    assert_eq!(g.status(), "Brief sent");
}

#[test]
fn esc_cancels_and_writes_nothing() {
    let mut g = rig(120, 40);
    g.goto(2);
    g.t.press("c").press("esc");
    assert!(g.jobs.lock().unwrap().is_empty());
    assert!(g.t.core.app.0.lenses.review_queue.preview.is_none());
}

#[test]
fn busy_session_and_unknown_idle_refuse_the_brief() {
    let mut g = rig(120, 40);
    g.goto(2);
    g.session.set_idle(Some(false));
    g.t.press("b").press("enter");
    g.pump();
    assert!(g.session.calls().is_empty());
    assert!(g.status().contains("busy"), "{}", g.status());
    g.session.set_idle(None);
    g.t.press("b").press("enter");
    g.pump();
    assert!(g.session.calls().is_empty());
    assert!(g.status().contains("cannot tell"));
}

#[test]
fn copilot_slack_fixed_look_done_snooze() {
    let mut g = rig(120, 40);
    // Copilot re-request on a PR with rounds left: round 2 of 3.
    g.goto(2);
    g.t.press("c");
    assert!(g.t.render().contains("Re-request Copilot"));
    g.t.press("enter");
    g.pump();
    assert_eq!(g.lp.calls.lock().unwrap()[0], "copilot acme/widgets#2");
    // Slack root post for the clean PR; the template is the preview.
    g.goto(5);
    g.t.press("p");
    assert!(g.t.render().contains("Review requested: acme/widgets#5"));
    g.t.press("enter");
    g.pump();
    assert!(
        matches!(&g.thread.calls()[0], MockCall::PostRoot { channel, .. } if channel == "#reviews")
    );
    assert!(g.lp.calls.lock().unwrap()[1].starts_with("thread acme/widgets#5"));
    // Reply and look on the PR that has a thread.
    g.goto(4);
    g.t.press("f").press("enter");
    g.pump();
    assert!(
        matches!(&g.thread.calls()[1], MockCall::Reply { text, .. } if text.starts_with("Fixed:"))
    );
    g.t.press("l").press("enter");
    g.pump();
    assert!(matches!(&g.thread.calls()[2], MockCall::Look { .. }));
    // Snooze hides the row; done moves it.
    g.t.press("z").press("enter");
    g.pump();
    assert!(
        g.lp.calls
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .starts_with("snooze acme/widgets#4")
    );
    g.goto(1);
    g.t.press("d").press("enter");
    g.pump();
    let q = &g.t.core.app.0.lenses.review_queue;
    assert!(
        q.items
            .iter()
            .any(|i| i.pr == 1 && i.section == Section::Done)
    );
    assert!(!q.items.iter().any(|i| i.pr == 4));
}

#[test]
fn caps_and_missing_pieces_refuse_without_a_job() {
    let mut g = rig(120, 40);
    // No loop: Copilot, Slack, fixed, look are refused.
    for k in ["c", "p", "f", "l", "b"] {
        g.t.press(k);
        assert!(g.t.core.app.0.lenses.review_queue.preview.is_none(), "{k}");
    }
    // Round cap.
    let mut capped = items();
    if let Some(l) = capped[1].lp.as_mut() {
        l.round = 3;
    }
    g.t.msg(Msg::Lens(L::ReviewQueue(rq::Msg::Loaded(capped, NOW))));
    g.goto(2);
    g.t.press("c");
    assert!(g.status().contains("capped"), "{}", g.status());
    assert!(g.jobs.lock().unwrap().is_empty());
}

#[test]
fn port_cap_error_shows_and_busy_is_released() {
    let mut g = rig(120, 40);
    g.goto(2);
    *g.lp.fail.lock().unwrap() = Some(PortError::Capped("rate".into()));
    g.t.press("c").press("enter");
    g.pump();
    assert!(g.status().contains("capped: rate"), "{}", g.status());
    g.t.press("c");
    assert!(
        g.t.core.app.0.lenses.review_queue.preview.is_some(),
        "can retry"
    );
}

#[test]
fn one_write_per_pr_and_action_while_it_runs() {
    let mut g = rig(120, 40);
    g.goto(2);
    g.t.press("c").press("enter");
    g.t.press("c");
    assert!(g.status().contains("already running"), "{}", g.status());
    assert_eq!(g.jobs.lock().unwrap().len(), 1);
}

#[test]
fn empty_says_so() {
    let mut g = rig(120, 40);
    g.t.msg(Msg::Lens(L::ReviewQueue(rq::Msg::Loaded(vec![], NOW))));
    assert!(g.t.render().contains("Nothing to review."));
}

/// The `typing.rs` rule for the brief field: every printable character reaches it, key by
/// key and pasted. (`typing.rs` opens inputs on the real `App` by `LensId`; this lens has none
/// until the wiring lane registers one, so the same table is checked here.)
#[test]
fn brief_field_takes_every_printable_character() {
    const ALL: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~äé€";
    let mut g = rig(120, 40);
    g.goto(2);
    g.t.press("b");
    let base =
        g.t.core
            .app
            .0
            .lenses
            .review_queue
            .preview
            .clone()
            .unwrap()
            .text;
    g.t.type_text(ALL);
    let got =
        g.t.core
            .app
            .0
            .lenses
            .review_queue
            .preview
            .clone()
            .unwrap()
            .text;
    assert_eq!(got, format!("{base}{ALL}"));
    g.t.press("esc");
    assert!(g.jobs.lock().unwrap().is_empty());
}

#[test]
fn start_key_on_a_pr_without_a_loop() {
    let mut g = rig(120, 40);
    // Someone else's PR (needs my review): refused, no job.
    g.goto(1);
    g.t.press("s");
    assert!(
        g.status().contains("not your pull request"),
        "{}",
        g.status()
    );
    // A PR under a loop: refused.
    g.goto(2);
    g.t.press("s");
    assert!(g.status().contains("already under a loop"));
    assert!(g.jobs.lock().unwrap().is_empty());
    // An own PR without a loop: preview, then the port's start.
    g.goto(6);
    g.t.press("s");
    assert!(
        g.t.render()
            .contains("Start a review loop on acme/widgets#6")
    );
    g.t.press("enter");
    g.pump();
    assert_eq!(
        g.lp.calls.lock().unwrap().last().unwrap(),
        "start acme/widgets#6"
    );
    assert_eq!(g.status(), "Review loop started");
    // The reload keeps the selection on the PR, in its new section.
    let mut v = items();
    v[5].section = Section::WaitBot;
    v[5].lp = Some(lp(LoopState::CopilotWait, None));
    g.t.msg(Msg::Lens(L::ReviewQueue(rq::Msg::Loaded(v, NOW))));
    let cur =
        g.t.core
            .app
            .0
            .lenses
            .review_queue
            .current()
            .cloned()
            .unwrap();
    assert_eq!((cur.pr, cur.section), (6, Section::WaitBot));
}

#[test]
fn brief_through_the_loop_is_not_edited_and_uses_the_loop_port() {
    let mut g = rig(120, 40);
    g.t.core.app.0.lenses.review_queue.by_loop = true;
    g.goto(2);
    g.t.press("b");
    assert!(
        g.t.render().contains("Preview: Send brief"),
        "{}",
        g.t.render()
    );
    let p = g.t.core.app.0.lenses.review_queue.preview.clone().unwrap();
    assert!(!p.editable && p.text.contains("Once per head commit"));
    g.t.type_text("xyz");
    g.t.press("enter");
    g.pump();
    assert!(g.session.calls().is_empty(), "the loop sends the brief");
    assert_eq!(
        g.lp.calls.lock().unwrap().last().unwrap(),
        "brief acme/widgets#2"
    );
    assert_eq!(g.status(), "Brief sent");
}

#[test]
fn slack_through_the_loop_shows_the_template_and_uses_the_loop_port() {
    let mut g = rig(200, 60);
    g.t.core.app.0.lenses.review_queue.by_loop = true;
    let mut v = items();
    if let Some(l) = v[4].lp.as_mut() {
        l.slack_root = Some("@Claude please review https://github.com/acme/widgets/pull/5.".into());
    }
    g.t.msg(Msg::Lens(L::ReviewQueue(rq::Msg::Loaded(v, NOW))));
    g.goto(5);
    g.t.press("p");
    assert!(
        g.t.render().contains("@Claude please review"),
        "{}",
        g.t.render()
    );
    g.t.press("enter");
    g.pump();
    assert!(g.thread.calls().is_empty(), "the loop port posts, keyed");
    assert_eq!(
        g.lp.calls.lock().unwrap().last().unwrap(),
        "root acme/widgets#5 #reviews"
    );
    // A row whose thread is stored: `p` is refused before any job.
    g.goto(4);
    g.t.press("p");
    assert!(g.status().contains("already posted"), "{}", g.status());
    g.t.press("f").press("enter");
    g.pump();
    assert_eq!(
        g.lp.calls.lock().unwrap().last().unwrap(),
        "reply acme/widgets#4"
    );
}

#[test]
fn done_keeps_the_selection_on_the_pr() {
    let mut g = rig(120, 40);
    g.goto(2);
    g.t.press("d").press("enter");
    g.pump();
    let cur =
        g.t.core
            .app
            .0
            .lenses
            .review_queue
            .current()
            .cloned()
            .unwrap();
    assert_eq!((cur.pr, cur.section), (2, Section::Done));
}
