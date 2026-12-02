mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::Light;
use neil_ui::{Action::*, view::*, *};

fn views() -> Vec<SessionView> {
    vec![view("a", Light::Green, "working", None)]
}

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 1000,
        }
    };
}

fn item(id: i64, unread: u32, at: i64) -> SlackThreadItem {
    SlackThreadItem {
        id,
        title: format!("thread {id}"),
        unread,
        claude_active: id % 2 == 0,
        last_author: "U1".into(),
        last_text: "hello there".into(),
        link_ok: true,
        updated_at: at,
    }
}

fn open_state(c: &neil_core::config::Config, v: &[SessionView]) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board(c, v, BoardFilter::default()));
    st.slack_on = true;
    set_slack(
        &mut st,
        vec![item(1, 0, 900), item(2, 2, 800), item(3, 1, 950)],
    );
    reduce(&mut st, ToggleSlack, &ctx!(c, v));
    st
}

#[test]
fn palette_offers_slack_only_when_available() {
    let (c, v) = (cfg(), views());
    let mut st = UiState::default();
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    let has = |st: &UiState, l: &str| {
        palette::snapshot(st, &c, None, None, 0)
            .iter()
            .any(|i| i.label == l)
    };
    assert!(!has(&st, "Slack threads"));
    assert!(!has(&st, "Slack: follow thread link"));
    st.slack_on = true;
    assert!(has(&st, "Slack threads"));
    assert!(has(&st, "Slack: follow thread link"));
}

#[test]
fn toggle_is_refused_when_the_feature_is_off() {
    let (c, v) = (cfg(), views());
    let mut st = UiState::default();
    assert!(reduce(&mut st, ToggleSlack, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Normal));
    assert!(st.toast.is_some());
    reduce(&mut st, SlackFollowOpen, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn view_lists_unread_first_with_age_and_total() {
    let (c, v) = (cfg(), views());
    let st = open_state(&c, &v);
    let sv = slack_threads_view(&st, 1000).unwrap();
    let ids: Vec<i64> = sv.rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![3, 2, 1], "unread first, newest first within");
    assert_eq!(sv.unread_total, 3);
    assert_eq!(sv.rows[0].ago, "50s ago");
    assert_eq!(sv.rows[0].preview, "hello there");
    assert_eq!((sv.picked, sv.start, sv.total), (0, 0, 3));
    assert!(
        top_bar_for(&st)
            .filters
            .iter()
            .any(|p| p.label == "slack 3" && p.active)
    );
}

#[test]
fn view_is_none_outside_the_list_and_badge_hidden_when_off() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    st.mode = Mode::Normal;
    assert!(slack_threads_view(&st, 0).is_none());
    st.slack_on = false;
    assert!(
        !top_bar_for(&st)
            .filters
            .iter()
            .any(|p| p.label.starts_with("slack"))
    );
}

#[test]
fn view_redacts_flattens_and_clips_untrusted_text() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    let mut t = item(9, 1, 999);
    t.last_text = format!(
        "token=ghp_abcdefghijklmnopqrstuvwxyz0123456789\n\x1b[31m{}",
        "x".repeat(300)
    );
    t.title = "a\tb\x07c".into();
    set_slack(&mut st, vec![t]);
    let sv = slack_threads_view(&st, 1000).unwrap();
    assert!(
        !sv.rows[0].preview.contains("ghp_"),
        "{}",
        sv.rows[0].preview
    );
    assert!(!sv.rows[0].preview.contains('\x1b'));
    assert!(sv.rows[0].preview.chars().count() <= 90);
    assert_eq!(sv.rows[0].title, "a b c");
}

#[test]
fn view_pages_with_the_highlight() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    st.slack_pick = None;
    set_slack(&mut st, (1..=20).map(|i| item(i, 1, 100 + i)).collect());
    for _ in 0..12 {
        reduce(&mut st, ChoiceNext, &ctx!(c, v));
    }
    let sv = slack_threads_view(&st, 1000).unwrap();
    assert_eq!(sv.rows.len(), SLACK_ROWS);
    assert_eq!(sv.total, 20);
    assert_eq!(sv.start + sv.picked, 12);
    // wraps
    for _ in 0..8 {
        reduce(&mut st, ChoiceNext, &ctx!(c, v));
    }
    assert_eq!(
        slack_threads_view(&st, 1000).unwrap().picked
            + slack_threads_view(&st, 1000).unwrap().start,
        0
    );
}

#[test]
fn highlight_follows_the_thread_when_the_list_reorders() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    reduce(&mut st, ChoiceNext, &ctx!(c, v)); // thread 2
    assert_eq!(st.slack_pick, Some(2));
    // thread 1 becomes unread and newest: it moves above, 2 stays highlighted
    set_slack(
        &mut st,
        vec![item(1, 5, 2000), item(2, 2, 800), item(3, 1, 950)],
    );
    assert_eq!(st.slack[st.choice].id, 2);
}

#[test]
fn keys_in_the_list() {
    let (c, v) = (cfg(), views());
    let st = open_state(&c, &v);
    let km = Keymap::defaults();
    let r = |k: &str| km.resolve(&KeyChord::plain(k), &st.mode);
    assert_eq!(r("o"), Some(Submit));
    assert_eq!(r("enter"), Some(Submit));
    assert_eq!(r("r"), Some(SlackReplyStart));
    assert_eq!(r("m"), Some(SlackRead));
    assert_eq!(r("x"), Some(SlackUnfollow));
    assert_eq!(r("j"), Some(ChoiceNext));
    assert_eq!(r("esc"), Some(Cancel));
    assert_eq!(r("y"), None);
    let reply = Mode::SlackReply {
        buf: String::new(),
        id: 1,
        mention: true,
    };
    assert_eq!(
        km.resolve(&KeyChord::plain("tab"), &reply),
        Some(SlackToggleMention)
    );
    assert_eq!(km.resolve(&KeyChord::plain("r"), &reply), None, "text");
}

#[test]
fn open_emits_the_act_for_the_highlighted_thread() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert!(
        matches!(cmds.as_slice(), [Cmd::Slack(SlackAct::Open(2))]),
        "{cmds:?}"
    );
    assert!(matches!(st.mode, Mode::Slack), "the list stays open");
}

#[test]
fn open_is_refused_for_a_row_without_a_valid_link() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    let mut t = item(7, 1, 999);
    t.link_ok = false;
    set_slack(&mut st, vec![t]);
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(st.toast.is_some());
}

#[test]
fn mark_read_and_unfollow_emit_the_right_act() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    let cmds = reduce(&mut st, SlackRead, &ctx!(c, v));
    assert!(matches!(cmds.as_slice(), [Cmd::Slack(SlackAct::Read(3))]));
    let cmds = reduce(&mut st, SlackUnfollow, &ctx!(c, v));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::Slack(SlackAct::Unfollow(3))]
    ));
    // outside the list these keys do nothing
    st.mode = Mode::Normal;
    assert!(reduce(&mut st, SlackUnfollow, &ctx!(c, v)).is_empty());
}

#[test]
fn reply_flow_defaults_to_mention_and_refuses_empty_text() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    reduce(&mut st, SlackReplyStart, &ctx!(c, v));
    assert!(matches!(
        st.mode,
        Mode::SlackReply {
            id: 3,
            mention: true,
            ..
        }
    ));
    // empty and blank: refused, prompt stays
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    type_text(&mut st, "   ");
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::SlackReply { .. }));
    assert!(st.toast.is_some());
    // the prompt shows the mention state
    let p = prompt_view(&st, &c).unwrap();
    assert!(p.label.contains("@Claude on"), "{}", p.label);
    reduce(&mut st, SlackToggleMention, &ctx!(c, v));
    assert!(prompt_view(&st, &c).unwrap().label.contains("@Claude off"));
    reduce(&mut st, SlackToggleMention, &ctx!(c, v));
    type_text(&mut st, "ok");
    backspace(&mut st);
    type_text(&mut st, "k thanks");
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    match cmds.as_slice() {
        [
            Cmd::Slack(SlackAct::Reply {
                id: 3,
                text,
                mention: true,
            }),
        ] => {
            assert_eq!(text, "   ok thanks")
        }
        o => panic!("{o:?}"),
    }
    assert!(matches!(st.mode, Mode::Slack), "back in the list");
}

#[test]
fn reply_can_be_sent_without_mention_and_cancel_returns_to_the_list() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    reduce(&mut st, SlackReplyStart, &ctx!(c, v));
    reduce(&mut st, SlackToggleMention, &ctx!(c, v));
    type_text(&mut st, "hi");
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::Slack(SlackAct::Reply {
            id: 2,
            mention: false,
            ..
        })]
    ));
    reduce(&mut st, SlackReplyStart, &ctx!(c, v));
    type_text(&mut st, "draft");
    assert!(reduce(&mut st, Cancel, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Slack));
    assert_eq!(st.slack[st.choice].id, 2, "highlight kept");
}

#[test]
fn follow_takes_a_link_and_refuses_an_empty_one() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    st.mode = Mode::Normal;
    reduce(&mut st, SlackFollowOpen, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::SlackFollow { .. }));
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::SlackFollow { .. }));
    type_text(
        &mut st,
        " https://acme.slack.com/archives/C1/p1700000000000100 ",
    );
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    match cmds.as_slice() {
        [Cmd::Slack(SlackAct::Follow(l))] => {
            assert_eq!(l, "https://acme.slack.com/archives/C1/p1700000000000100")
        }
        o => panic!("{o:?}"),
    }
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn palette_entry_opens_the_list() {
    let (c, v) = (cfg(), views());
    let mut st = open_state(&c, &v);
    st.mode = Mode::Normal;
    st.palette = palette::snapshot(&st, &c, None, None, 0);
    let hit = st
        .palette
        .iter()
        .find(|i| i.label == "Slack threads")
        .cloned()
        .unwrap();
    reduce(&mut st, hit.action, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Slack));
    assert_eq!(mode_label(&st), "SLACK");
}
