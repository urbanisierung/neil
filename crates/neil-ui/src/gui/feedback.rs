//! "Send feedback to Neil" over the window. No logic lives here: `crate::feedback` decides;
//! this module gathers the environment facts off the UI thread, routes keys and draws.
//! Nothing is sent by Neil: Ctrl+Enter hands a prefilled GitHub issue link to the browser.
use super::handle;
use crate::feedback::{FeedbackEvent, FeedbackUi, FeedbackView, Field};
use crate::{KeyChord, Toast, UiState};
use dioxus::prelude::*;
use neil_runner::feedback::Kind;

/// `Cmd::OpenFeedback`: read the environment facts on a blocking thread, then show the dialog.
pub(crate) fn open(mut ui: Signal<UiState>) {
    let h = handle();
    let Some(fb) = h.feedback.as_ref() else {
        ui.write().toast = Some(Toast::warn("Feedback is not available here"));
        return;
    };
    let env = fb.env.clone();
    let task = h.rt.spawn_blocking(move || env());
    spawn(async move {
        match tokio::task::unconstrained(task).await {
            Ok(facts) => {
                let home = std::env::var("HOME")
                    .or_else(|_| std::env::var("USERPROFILE"))
                    .ok();
                ui.write().feedback = Some(FeedbackUi::new(Kind::Bug, facts, home));
            }
            Err(_) => ui.write().toast = Some(Toast::error("Could not read the environment")),
        }
    });
}

/// A key while the dialog is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: &mut Signal<UiState>, c: &KeyChord, typed: Option<&str>) -> bool {
    let mut w = ui.write();
    let Some(f) = w.feedback.as_mut() else {
        return false;
    };
    let ev = f.key(c, typed);
    match ev {
        FeedbackEvent::None => {}
        FeedbackEvent::Close => w.feedback = None,
        FeedbackEvent::Invalid(m) => w.toast = Some(Toast::warn(m)),
        FeedbackEvent::Open(url) => {
            w.feedback = None;
            drop(w);
            open_link(*ui, url);
        }
    }
    true
}

/// Hands the link to the browser off the UI thread; the toast says what happens next.
fn open_link(mut ui: Signal<UiState>, url: String) {
    let h = handle();
    let Some(fb) = h.feedback.as_ref() else {
        return;
    };
    let open = fb.open.clone();
    let task = h.rt.spawn_blocking(move || open(&url));
    spawn(async move {
        let t = match tokio::task::unconstrained(task).await {
            Ok(Ok(())) => Toast::ok("Opened GitHub: review the issue and press Submit there"),
            Ok(Err(e)) => Toast::warn(format!("Not opened: {e}")),
            Err(_) => Toast::error("Could not open the browser"),
        };
        ui.write().toast = Some(t);
    });
}

pub(crate) fn screen_view(st: &UiState) -> Option<FeedbackView> {
    st.feedback.as_ref().map(FeedbackUi::view)
}

#[component]
pub(crate) fn FeedbackOverlay(v: FeedbackView) -> Element {
    let cls = |f: Field| {
        if v.focus == f {
            "setup-input fb-field hub-focus"
        } else {
            "setup-input fb-field"
        }
    };
    let text_cls = if v.focus == Field::Text {
        "setup-input fb-text hub-focus"
    } else {
        "setup-input fb-text"
    };
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card fb-card",
                div { class: "setup-head",
                    div { class: "setup-head-line",
                        span { class: "setup-kicker", "Feedback" }
                    }
                    div { class: "setup-title", "Send feedback to Neil" }
                    div { class: "setup-sub hub-counts",
                        "Opens a prefilled issue on GitHub. You review it and press Submit there; Neil sends nothing and uses no token."
                    }
                }
                div { class: "fb-body",
                    div { class: "fb-form",
                        div { class: "setup-label", "What is it?" }
                        div { class: if v.focus == Field::Kind { "fb-kinds fb-on" } else { "fb-kinds" },
                            for k in Kind::ALL {
                                span { class: if k == v.kind { "chip on" } else { "chip" }, key: "{k.label()}", "{k.label()}" }
                            }
                        }
                        div { class: "setup-label", "Title" }
                        div { class: cls(Field::Title),
                            span { class: "prompt-buf", "{v.title}" }
                            if v.focus == Field::Title { span { class: "caret" } }
                            if v.title.is_empty() { span { class: "setup-ph", "one line" } }
                        }
                        div { class: "setup-label", "Details" }
                        div { class: text_cls,
                            span { class: "prompt-buf fb-wrap", "{v.text}" }
                            if v.focus == Field::Text { span { class: "caret" } }
                            if v.text.is_empty() { span { class: "setup-ph", "what happened, or what would help" } }
                        }
                        div { class: if v.focus == Field::Env { "fb-check fb-on" } else { "fb-check" },
                            span { class: "fb-box", if v.include_env { "[x]" } else { "[ ]" } }
                            span { "Include environment (version, OS, claude version; nothing else)" }
                        }
                        div { class: if v.focus == Field::Send { "chip on fb-send" } else { "chip fb-send" },
                            if v.can_send { "Open on GitHub  (Ctrl+Enter)" } else { "Open on GitHub  (add a title and details first)" }
                        }
                    }
                    div { class: "fb-preview",
                        div { class: "setup-label", "Exactly what will be sent" }
                        div { class: "fb-pre",
                            for (i, l) in v.preview.iter().enumerate() {
                                div { class: "view-line", key: "{i}", "{l}" }
                            }
                        }
                        if !v.hidden.is_empty() { div { class: "setup-note fb-hidden", "{v.hidden}" } }
                        if v.truncated { div { class: "setup-note fb-hidden", "Text cut to fit the link." } }
                        div { class: "hub-hint", "link: {v.url_len} bytes" }
                    }
                }
                div { class: "setup-foot",
                    super::widgets::Hints { hints: v.hints.clone(), show: vec![true; v.hints.len()] }
                }
            }
        }
    }
}
