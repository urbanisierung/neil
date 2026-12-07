//! "Post to Slack thread": the form's keys, validation, and the partial-failure retry.
mod common;
use common::*;
use neil_ui::{
    Action, Cmd, KeyChord, ReduceCtx, UiState, palette, reduce as reduce_action,
    slack_thread::{
        Phase, Prefill, SlackCmd, SlackEvent, SlackOutcome, SlackThreadUi, reduce, view,
    },
};

fn type_text(u: &mut SlackThreadUi, s: &str) {
    reduce(u, SlackEvent::Paste(s.into()));
}
fn key(u: &mut SlackThreadUi, k: &str) -> Vec<SlackCmd> {
    reduce(u, SlackEvent::Key(KeyChord::plain(k), None))
}

fn filled() -> SlackThreadUi {
    let mut u = SlackThreadUi::open(Prefill::default());
    type_text(&mut u, "#team-dev");
    key(&mut u, "tab");
    type_text(&mut u, "@Claude look at PR 12");
    key(&mut u, "tab");
    type_text(&mut u, "CI is red");
    u
}

#[test]
fn enter_on_thread_posts_all_three_fields() {
    let mut u = filled();
    assert_eq!(
        key(&mut u, "enter"),
        [SlackCmd::Post {
            channel: "#team-dev".into(),
            root: "@Claude look at PR 12".into(),
            thread: "CI is red".into()
        }]
    );
    assert_eq!(u.phase, Phase::Posting);
    // Busy: nothing else goes out, Esc closes.
    assert!(key(&mut u, "enter").is_empty());
    key(&mut u, "esc");
    assert!(u.closed);
}

#[test]
fn enter_on_other_fields_moves_on_and_empty_fields_block() {
    let mut u = SlackThreadUi::open(Prefill::default());
    assert!(key(&mut u, "enter").is_empty()); // channel empty: moves to root
    key(&mut u, "tab");
    assert!(
        reduce(
            &mut u,
            SlackEvent::Key(
                KeyChord {
                    ctrl: true,
                    shift: false,
                    alt: false,
                    meta: false,
                    key: "enter".into()
                },
                None
            )
        )
        .is_empty()
    );
    assert_eq!(u.note.as_deref(), Some("Channel is empty"));
    assert_eq!(u.phase, Phase::Editing);
}

#[test]
fn prefill_focuses_thread_when_channel_known() {
    let u = SlackThreadUi::open(Prefill {
        channel: "C1".into(),
        root: "r".into(),
        thread: "t".into(),
    });
    assert!(view(&u).fields[2].focus);
}

#[test]
fn root_failure_returns_to_the_form_with_text_kept() {
    let mut u = filled();
    key(&mut u, "enter");
    reduce(
        &mut u,
        SlackEvent::Result(SlackOutcome::Failed("channel_not_found".into())),
    );
    assert_eq!(u.phase, Phase::Editing);
    assert_eq!(u.note.as_deref(), Some("channel_not_found"));
    assert_eq!(u.thread.as_str(), "CI is red");
}

#[test]
fn partial_failure_retries_only_the_thread() {
    let mut u = filled();
    key(&mut u, "enter");
    reduce(
        &mut u,
        SlackEvent::Result(SlackOutcome::Partial {
            channel: "C1".into(),
            ts: "1.2".into(),
            error: "ratelimited".into(),
        }),
    );
    assert!(matches!(u.phase, Phase::Partial { .. }));
    // Typing does not edit; Enter does not re-post the root.
    assert!(key(&mut u, "enter").is_empty());
    let cmds = key(&mut u, "r");
    assert_eq!(
        cmds,
        [SlackCmd::RetryThread {
            channel: "C1".into(),
            ts: "1.2".into(),
            thread: "CI is red".into()
        }]
    );
    // Retry fails: offered again.
    reduce(
        &mut u,
        SlackEvent::Result(SlackOutcome::Failed("still down".into())),
    );
    assert!(matches!(&u.phase, Phase::Partial { error, .. } if error == "still down"));
    key(&mut u, "r");
    reduce(&mut u, SlackEvent::Result(SlackOutcome::ThreadRetried));
    assert_eq!(
        u.phase,
        Phase::Done {
            channel: "C1".into(),
            ts: "1.2".into()
        }
    );
    key(&mut u, "enter");
    assert!(u.closed);
}

#[test]
fn palette_entry_opens_the_dialog() {
    let c = cfg();
    let items = palette::snapshot(&UiState::default(), &c, None, None, 0);
    assert!(
        items
            .iter()
            .any(|i| i.label == "Post to Slack thread" && i.action == Action::OpenSlackThread)
    );
    let mut st = UiState::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce_action(&mut st, Action::OpenSlackThread, &ctx);
    assert!(matches!(cmds.as_slice(), [Cmd::OpenSlackThread(p)] if p.root.is_empty()));
}
