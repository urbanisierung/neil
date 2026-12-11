//! Gate G1 (plan phase 1): workflows W1-W3 and W9-W11 of `docs/UX.md` as terminal scripts
//! on demo data (fixture F of neil-ui), through the real key path: crossterm key events ->
//! chord -> stage reducer -> view. Each runs as a kitty and as a legacy terminal where the
//! keys exist in both.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::stage::Msg as StageMsg;
use neil_tui::{App, Msg};
use neil_ui::stage::answer::Layer;
use stage::*;

const PROTOS: [Proto; 2] = [Proto::Kitty, Proto::Legacy];

fn started(fx: Fixture, cols: u16, rows: u16, proto: Proto) -> TestLoop<App> {
    let (mut t, clock) = tui(fx, cols, rows);
    t.proto = proto;
    // The stage starts on its first event (as after the first board read).
    t.msg(Msg::Stage(StageMsg::Tick(clock.get())));
    t
}

/// W1 Triage: the Line counts what waits, the oldest item is on stage with why, `Down`
/// takes the next, `Alt+G` opens the queue.
#[test]
fn w1_triage() {
    for p in PROTOS {
        let mut t = started(hosted_asks(), 120, 40, p);
        let s = t.render();
        let line = s.lines().next().unwrap();
        assert!(line.contains("3 waiting"), "{p:?}: {line}");
        assert!(s.contains("here because"), "{p:?}:\n{s}");
        assert_eq!(on_stage(&t), Some(fid(ASK_YES_NO)), "{p:?}");
        t.press("down");
        assert_eq!(on_stage(&t), Some(fid(ASK_NUMBERED)), "{p:?}");
        t.press("alt+g");
        assert_eq!(
            neil_ui::stage::lens::lens_in_focus(&t.core.app.host.st),
            Some(neil_ui::stage::LensId::Queue),
            "{p:?}"
        );
        assert!(
            t.core.app.host.unrun.is_empty(),
            "{p:?}: {:?}",
            t.core.app.host.unrun
        );
    }
}

/// W2 Answer: `y`/`n` or a digit selects, `Enter` sends what is drawn as selected.
#[test]
fn w2_answer() {
    for p in PROTOS {
        let mut t = started(hosted_asks(), 120, 40, p);
        t.press("y");
        assert!(answers(&t).is_empty(), "select only");
        t.press("enter");
        assert_eq!(
            answers(&t),
            [(fid(ASK_YES_NO), neil_runner::Answer::Yes.bytes().to_vec())],
            "{p:?}"
        );
        // the numbered ask, after the delivery and its hold
        let at = t.core.app.now_ms();
        let ev = neil_tui::views::stage::drive::In::Delivered(fid(ASK_YES_NO));
        t.msg(Msg::Stage(StageMsg::In(ev, at)));
        t.msg(Msg::Stage(StageMsg::Tick(
            at + i64::from(neil_ui::model::HOLD_MS),
        )));
    }
}

/// W3 Send a line: `i`, type, the send chord. Kitty terminals send with `Ctrl+Enter`;
/// a legacy terminal cannot tell `Ctrl+Enter` from `Enter` (task 1.7 gives it a default).
#[test]
fn w3_send_a_line() {
    let mut t = started(hosted_asks(), 120, 40, Proto::Kitty);
    t.press("i").type_text("use redis.");
    assert!(t.render().contains("use redis."));
    t.press("ctrl+enter");
    let id = fid(ASK_YES_NO);
    assert!(
        matches!(&t.core.app.host.unrun[..], [neil_ui::Cmd::SendLine { guard, line }]
            if guard.session_id == id && line == "use redis."),
        "{:?}",
        t.core.app.host.unrun
    );
}

/// W9 Housekeeping: `a` archive asks first, `Ctrl+Enter` accepts; `.` lists the object's
/// keys with archive among them.
#[test]
fn w9_housekeeping() {
    let mut t = started(hosted_asks(), 120, 40, Proto::Kitty);
    t.press(".");
    assert_eq!(t.core.app.host.st.stage_vm.layer, Some(Layer::DotList));
    let s = t.render();
    assert!(s.to_lowercase().contains("archive"), "{s}");
    t.press("esc");
    assert_eq!(t.core.app.host.st.stage_vm.layer, None);
    t.press("a");
    assert!(t.core.app.host.unrun.is_empty(), "a confirm comes first");
    t.press("ctrl+enter");
    assert!(
        matches!(&t.core.app.host.unrun[..], [neil_ui::Cmd::Archive(id)] if *id == fid(ASK_YES_NO)),
        "{:?}",
        t.core.app.host.unrun
    );
}

/// W10 Why is it here: `w` shows the why view; the head always says "here because".
#[test]
fn w10_why() {
    for p in PROTOS {
        let mut t = started(hosted_asks(), 120, 40, p);
        let before = t.render();
        t.press("w");
        let after = t.render();
        assert_ne!(before, after, "{p:?}: `w` changes the pane");
        assert!(after.contains("in the queue"), "{p:?}:\n{after}");
        // the view covers the card's rows: no text of the card shows through on them
        let row = after.lines().nth(2).unwrap();
        assert!(!row.contains("(y/n)"), "{p:?}: {row}");
        assert!(t.core.app.host.unrun.is_empty());
    }
}

/// W11 Learn the keys: the action row shows keys, `.` lists them, `?` opens help.
#[test]
fn w11_learn_the_keys() {
    for p in PROTOS {
        let mut t = started(hosted_asks(), 120, 40, p);
        let s = t.render();
        let last = s.lines().last().unwrap();
        assert!(last.contains('.') && last.contains(','), "{p:?}: {last}");
        t.press("?");
        assert_eq!(
            t.core.app.host.st.stage_vm.layer,
            Some(Layer::Help),
            "{p:?}"
        );
        t.press("esc").press(".");
        assert_eq!(
            t.core.app.host.st.stage_vm.layer,
            Some(Layer::DotList),
            "{p:?}"
        );
    }
}

/// G1: one view build at 2000 sessions with the stage running. The budget (p99 <= 200 us)
/// is checked in release by the `frame` bench (`stage_view_2000`); here a debug sanity
/// bound catches a view that copies the fleet.
#[test]
fn view_build_at_2000_sessions() {
    use neil_tui::rt::Program;
    let fx = fixture_f();
    let mut t = started(fx, 200, 60, Proto::Kitty);
    t.press("alt+v");
    let mut d: Vec<u128> = (0..200)
        .map(|_| {
            let s = std::time::Instant::now();
            std::hint::black_box(t.core.app.view());
            s.elapsed().as_micros()
        })
        .collect();
    d.sort_unstable();
    assert!(d[197] < 20_000, "p99 {} us (debug)", d[197]);
}
