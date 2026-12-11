//! "Post to Slack thread" over the window. No logic lives here: `crate::slack_thread::reduce`
//! decides; this module routes keys, runs the app's hooks off the UI thread and draws the
//! form. Styled like the other overlays.
use super::handle;
use crate::{
    KeyChord, Toast, UiState,
    slack_thread::{
        self as st, Prefill, SlackCmd, SlackEvent, SlackOutcome, SlackThreadUi, SlackView,
    },
};
use dioxus::prelude::*;

/// Open the dialog (`Cmd::OpenSlackThread`).
pub(crate) fn open(mut ui: Signal<UiState>, p: Prefill) {
    if handle().slack.is_none() {
        ui.write().toast = Some(Toast::warn("Posting to Slack is not available here"));
        return;
    }
    ui.write().slack_thread = Some(SlackThreadUi::open(p));
}

/// A key while the dialog is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: Signal<UiState>, c: &KeyChord, typed: Option<&str>) -> bool {
    if ui.peek().slack_thread.is_none() {
        return false;
    }
    let cmds = step(ui, SlackEvent::Key(c.clone(), typed.map(str::to_string)));
    exec(ui, cmds);
    true
}

fn step(mut ui: Signal<UiState>, ev: SlackEvent) -> Vec<SlackCmd> {
    let mut w = ui.write();
    let Some(u) = w.slack_thread.as_mut() else {
        return vec![];
    };
    let cmds = st::reduce(u, ev);
    if u.closed {
        w.slack_thread = None;
    }
    cmds
}

fn exec(ui: Signal<UiState>, cmds: Vec<SlackCmd>) {
    let Some(h) = handle().slack.as_ref() else {
        return;
    };
    for c in cmds {
        let (f, a, b, d) = match c {
            SlackCmd::Post {
                channel,
                root,
                thread,
            } => (h.post.clone(), channel, root, thread),
            SlackCmd::RetryThread {
                channel,
                ts,
                thread,
            } => (h.retry.clone(), channel, ts, thread),
        };
        let task = handle()
            .rt
            .spawn_blocking(neil_core::task::blocking(move || f(a, b, d)));
        spawn(async move {
            let out = tokio::task::unconstrained(task)
                .await
                .unwrap_or_else(|_| SlackOutcome::Failed("the post stopped unexpectedly".into()));
            let cmds = step(ui, SlackEvent::Result(out));
            exec(ui, cmds);
        });
    }
}

pub(crate) fn screen_view(s: &UiState) -> Option<SlackView> {
    s.slack_thread.as_ref().map(st::view)
}

#[component]
pub(crate) fn SlackThreadOverlay(v: SlackView) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card cap-card",
                div { class: "setup-head",
                    div { class: "setup-head-line", span { class: "setup-kicker", "Slack via Claude" } }
                    div { class: "setup-title", "{v.title}" }
                }
                div { class: "hub-rows",
                    for f in v.fields.into_iter() {
                        div { class: if f.focus { "hub-row cur" } else { "hub-row" }, key: "{f.label}",
                            div { class: "hub-row-text",
                                div { class: "hub-row-head",
                                    span { class: "hub-name", "{f.label}" }
                                    span { class: "hub-summary", "{f.chars}" }
                                }
                                for (i, l) in f.lines.iter().enumerate() {
                                    div { class: "hub-purpose cap-meta", key: "{i}", style: "white-space: pre-wrap;",
                                        "{l.text}"
                                        if f.focus && l.caret.is_some() { span { class: "caret", "▏" } }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(s) = v.status.clone() { div { class: "setup-note hub-empty", "{s}" } }
                    if let Some(n) = v.note.clone() { div { class: "setup-note hub-empty", "{n}" } }
                }
                div { class: "setup-foot",
                    super::widgets::Hints { hints: v.hints.clone(), show: vec![true; v.hints.len()] }
                }
            }
        }
    }
}
