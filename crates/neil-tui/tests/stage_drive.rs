//! The stage reducer driven through the terminal's key path (crossterm event -> chord ->
//! `stage::event`): scenarios S1 to S3 of stage-spec §19.1 on fixture F, as keys.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::rt::input::Proto;
use neil_tui::views::stage::Msg as StageMsg;
use neil_tui::{Msg, rt::test::TestLoop};
use stage::*;

fn deliver(t: &mut TestLoop<neil_tui::App>, i: usize, at: i64) {
    let ev = neil_tui::views::stage::drive::In::Delivered(fid(i));
    t.msg(Msg::Stage(StageMsg::In(ev, at)));
}

#[test]
fn s1_answer_the_oldest_question_by_keys() {
    for proto in [Proto::Kitty, Proto::Legacy] {
        let (mut t, _) = tui(hosted_asks(), 120, 40);
        t.proto = proto;
        t.press("y").press("enter");
        assert_eq!(
            answers(&t),
            [(fid(ASK_YES_NO), neil_runner::Answer::Yes.bytes().to_vec())],
            "{proto:?}"
        );
        assert_eq!(
            t.core.app.host.unrun.len(),
            1,
            "{:?}",
            t.core.app.host.unrun
        );
    }
}

#[test]
fn s2_three_asks_with_holds() {
    let (mut t, clock) = tui(hosted_asks(), 120, 40);
    for (i, (ask, keys)) in [
        (ASK_YES_NO, ["y", "enter"]),
        (ASK_NUMBERED, ["1", "enter"]),
        (NUMBERED_2, ["2", "enter"]),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            assert_eq!(on_stage(&t), Some(fid(ask)), "answer {i}");
        }
        for k in keys {
            t.press(k);
        }
        assert_eq!(answers(&t).len(), i + 1);
        if i < 2 {
            deliver(&mut t, ask, clock.get());
            // a blind key inside the hold after the advance is dropped
            clock.set(clock.get() + i64::from(neil_ui::model::HOLD_MS));
            let at = clock.get();
            t.msg(Msg::Stage(StageMsg::Tick(at)));
        }
    }
    let sent: Vec<_> = answers(&t).into_iter().map(|(_, b)| b).collect();
    assert_eq!(
        sent,
        [
            neil_runner::Answer::Yes.bytes().to_vec(),
            b"1".to_vec(),
            b"2".to_vec()
        ]
    );
}

#[test]
fn s3_typed_reply_leaves_as_one_line() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    t.press("i").type_text("use redis.").press("ctrl+enter");
    let id = fid(ASK_YES_NO);
    assert!(
        matches!(&t.core.app.host.unrun[..], [neil_ui::Cmd::SendLine { guard, line }]
            if guard.session_id == id && line == "use redis."),
        "{:?}",
        t.core.app.host.unrun
    );
}

#[test]
fn a_stray_letter_locks_and_answers_nothing() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    t.press("x").press("y").press("enter");
    assert!(answers(&t).is_empty(), "{:?}", t.core.app.host.unrun);
}

#[test]
fn ctrl_q_quits_while_the_stage_has_the_keys() {
    let (mut t, _) = tui(hosted_asks(), 80, 24);
    t.press("ctrl+q");
    assert!(t.core.quit);
}

#[test]
fn the_first_board_read_puts_the_oldest_item_on_stage() {
    use neil_tui::views::stage::read::Read;
    use std::sync::Arc;
    let fx = hosted_asks();
    let (clock, _) = neil_tui::views::stage::drive::fixed(fx.now * 1000);
    let ui = neil_ui::UiState {
        stage: fx.state.stage.clone(),
        ..Default::default()
    };
    let app = neil_tui::App::with_stage(ui, src(&fx), clock);
    let mut t = TestLoop::new(app, 120, 40);
    assert!(t.core.app.host.st.stage_vm.panes.is_empty());
    let r = Read {
        views: Arc::new(fx.views.clone()),
        board: fx.state.all.clone(),
        waits: fx.state.inbox_waits.clone(),
        perms: Default::default(),
        stalls: Default::default(),
        now: fx.now,
        row_snoozed: Default::default(),
    };
    t.msg(Msg::Stage(StageMsg::Read(Arc::new(r))));
    assert_eq!(on_stage(&t), Some(fid(ASK_YES_NO)));
}
