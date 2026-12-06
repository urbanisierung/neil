//! The Updates drawer (docs/design/updates-panel.md): right edge, over the inspector column.
//! Rows are text nodes only; the read marks go to `ui_kv` off the UI thread.
use super::handle;
use crate::updates::{self as up, DrawerView, Outcome, ResultCard, Source};
use crate::{Action, KeyChord, UiState};
use dioxus::prelude::*;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Write the read marks on the runtime's blocking pool (never on the UI thread).
fn write_kv(kv: Vec<(String, String)>) {
    let Some(x) = super::hub() else { return };
    let set = x.set_kv.clone();
    handle().rt.spawn_blocking(move || {
        for (k, v) in kv {
            set(&k, &v);
        }
    });
}

/// A key while the drawer is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: &mut Signal<UiState>, c: &KeyChord, dispatch: &Callback<Action>) -> bool {
    if !ui.peek().updates.open {
        return false;
    }
    let out = up::key(&mut ui.write(), c, now());
    match out {
        Outcome::None => {}
        Outcome::Kv(kv) => write_kv(kv),
        Outcome::Go(a) => dispatch.call(a),
    }
    true
}

pub(crate) fn screen_view(st: &UiState) -> Option<DrawerView> {
    up::drawer(st, now())
}

fn tone_class(t: crate::view::Tone) -> &'static str {
    t.class()
}

#[component]
pub(crate) fn UpdatesDrawer(v: DrawerView, onaction: EventHandler<Action>) -> Element {
    let shown = v.rows.len();
    rsx! {
        div { class: "updates-drawer", role: "dialog", aria_label: "Updates",
            div { class: "updates-head",
                span { class: "modal-title", "Updates" }
                span { class: "tag", "{v.filter}" }
                span { class: "spacer" }
                span { class: "palette-count",
                    if v.unread > 0 { "{v.unread} unread" } else { "all read" }
                }
                span { class: "updates-close click", title: "close (Esc)",
                    onclick: move |_| onaction.call(Action::ToggleUpdates), "×" }
            }
            if !v.note.is_empty() {
                div { class: "upd-origin updates-note", "{v.note}" }
            }
            if v.rows.is_empty() {
                div { class: "palette-empty",
                    "Nothing here yet. Workflow results, what your subscriptions see and the runs of your cloud routines are listed here, newest first."
                }
            }
            div { class: "updates-list",
                for (i, r) in v.rows.into_iter().enumerate() {
                    div {
                        class: if i == v.picked { "upd on" } else { "upd" },
                        key: "{r.key}",
                        div { class: "upd-line",
                            span { class: "tl-dot tl-{tone_class(r.tone)}" }
                            if r.unread { span { class: "upd-unread", title: "unread" } }
                            span { class: if r.unread { "upd-title unread" } else { "upd-title" }, "{r.title}" }
                            span { class: "tag verdict verdict-{r.verdict}", "{r.verdict}" }
                            span { class: "palette-count", "{r.ago}" }
                        }
                        div { class: "upd-origin",
                            if r.source == Source::Subscription { "subscription · {r.origin}" } else { "{r.origin}" }
                        }
                        if !r.detail.is_empty() {
                            div { class: "upd-detail", "{r.detail}" }
                        }
                    }
                }
            }
            if v.total > v.start + shown {
                div { class: "palette-more", "{v.total - v.start - shown} older" }
            }
            div { class: "updates-keys",
                span { class: "kbd", "j/k" } " move "
                span { class: "kbd", "Enter" } " open "
                span { class: "kbd", "f" } " filter "
                span { class: "kbd", "o" } " claude.ai "
                span { class: "kbd", "r" } " mark all read "
                span { class: "kbd", "Esc" } " close"
            }
        }
    }
}

/// Inspector block: workflow results of the selected session.
#[component]
pub(crate) fn ResultCards(cards: Vec<ResultCard>, page: crate::view::InspPage) -> Element {
    use crate::view::InspBlock as B;
    rsx! {
        if page.has(B::Results(0)) {
            div { class: "section-label", "Workflow results" }
        }
        for (_, c) in cards.into_iter().enumerate().filter(|(i, _)| page.has(B::Results(*i))) {
            div { class: "card narro", key: "{c.run}",
                div { class: "pr-head",
                    span { class: "tl-dot tl-{c.tone.class()}" }
                    span { class: "pr-num", "{c.workflow}" }
                    span { class: "tag verdict verdict-{c.verdict}", "{c.verdict}" }
                    span { class: "pr-age", "{c.ago} ago" }
                }
                if !c.detail.is_empty() { div { class: "upd-detail", "{c.detail}" } }
            }
        }
    }
}
