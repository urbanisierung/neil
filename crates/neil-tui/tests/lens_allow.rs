//! Plan 3.6: the Allow-rules lens on demo data. Snapshots: `tests/snapshots/lens/allow_*`.

use neil_core::config::AllowRule;
use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program, RtMsg};
use neil_tui::ui::Node;
use neil_tui::views::lens::allow::{self as lens, Suggestion};
use neil_tui::views::lens::artifacts::{Io, Job};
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

fn rule(cmd: &str, dir: &str) -> AllowRule {
    AllowRule {
        cwd: format!("/home/demo/{dir}"),
        command: cmd.into(),
    }
}

fn load() -> Msg {
    Msg::Lens(L::AllowRules(lens::Msg::Loaded {
        suggestions: vec![
            Suggestion {
                rule: rule("git status", "acme-api"),
                asks: 5,
                sessions: 3,
                days: 2,
            },
            Suggestion {
                rule: rule("cargo check", "acme-web"),
                asks: 1,
                sessions: 1,
                days: 1,
            },
        ],
        active: vec![rule("git diff", "acme-api"), rule("ls", "acme-web")],
    }))
}

fn tl(c: u16, r: u16) -> (TestLoop<P>, Arc<Mutex<Vec<Job>>>) {
    let jobs = Arc::new(Mutex::new(vec![]));
    let mut a = App::with_fleet(Fleet::demo(1));
    let j = jobs.clone();
    a.lenses.allow.io = Io(Some(Arc::new(move |x| j.lock().unwrap().push(x))));
    let mut t = TestLoop::new(P(a), c, r);
    t.msg(Msg::Lens(L::AllowRules(lens::Msg::Opened)));
    t.msg(load());
    (t, jobs)
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (t, jobs) = tl(c, r);
        assert!(matches!(jobs.lock().unwrap()[0], Job::AllowFetch));
        let s = t.render();
        assert!(
            s.contains("Bash(git status)") && s.contains("asked 5 times in 3 sessions over 2 days"),
            "{s}"
        );
        t.snapshot("lens", &format!("allow_{c}x{r}"));
    }
}

#[test]
fn accept_goes_through_a_confirm_and_a_job() {
    let (mut t, jobs) = tl(120, 40);
    // X on a suggestion does nothing; A opens the confirm
    t.press("shift+x");
    assert!(t.core.app.0.lenses.allow.confirm.is_none());
    t.press("shift+a");
    let s = t.render();
    assert!(
        s.contains("Allow Bash(git status) without asking") && s.contains("applies to sessions"),
        "{s}"
    );
    t.snapshot("lens", "allow_confirm_120x40");
    // any other key cancels and writes nothing
    t.press("n");
    assert!(t.core.app.0.lenses.allow.confirm.is_none());
    assert_eq!(jobs.lock().unwrap().len(), 1);
    // y writes: one job, off the loop thread
    t.press("shift+a").press("y");
    assert!(matches!(
        jobs.lock().unwrap().last(),
        Some(Job::AllowSet { accept: true, .. })
    ));
    assert!(t.core.app.0.lenses.allow.writing);
    t.press("shift+a"); // one write at a time
    assert!(t.core.app.0.lenses.allow.confirm.is_none());
    t.msg(Msg::Lens(L::AllowRules(lens::Msg::Done {
        rule: rule("git status", "acme-api"),
        accept: true,
        result: Ok(()),
    })));
    let st = &t.core.app.0.lenses.allow;
    assert_eq!((st.suggestions.len(), st.active.len()), (1, 3));
    assert!(t.render().contains("allowed: sessions started from now on"));
}

#[test]
fn revoke_and_errors() {
    let (mut t, jobs) = tl(120, 40);
    t.press("shift+g").press("shift+x").press("y");
    assert!(
        matches!(jobs.lock().unwrap().last(), Some(Job::AllowSet { accept: false, rule }) if rule.command == "ls")
    );
    t.msg(Msg::Lens(L::AllowRules(lens::Msg::Done {
        rule: rule("ls", "acme-web"),
        accept: false,
        result: Err("no config file".into()),
    })));
    assert!(t.render().contains("Nothing changed: no config file"));
    assert_eq!(t.core.app.0.lenses.allow.active.len(), 2);
}

#[test]
fn unavailable_without_a_spawner_and_click() {
    let mut u = TestLoop::new(P(App::with_fleet(Fleet::demo(1))), 80, 24);
    u.msg(Msg::Lens(L::AllowRules(lens::Msg::Opened)));
    u.msg(load());
    u.press("shift+a").press("y");
    assert!(u.render().contains("Unavailable"));
    u.click(10, 4);
    assert_eq!(u.core.app.0.lenses.allow.sel, 2);
}
