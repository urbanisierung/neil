//! "Organize sessions" over the window. No logic lives here: `crate::organize::reduce`
//! decides; this module routes keys, runs the app's hooks off the UI thread and draws the
//! rows. Styled like the integrations hub.
use super::handle;
use crate::{
    KeyChord, Toast, UiState,
    organize::{self as org, OrgCmd, OrgEvent, OrgView, OrganizeUi},
};
use dioxus::prelude::*;

/// Open the overlay (`Cmd::OpenOrganize`) and load its list.
pub(crate) fn open(mut ui: Signal<UiState>) {
    if handle().organize.is_none() {
        ui.write().toast = Some(Toast::warn("Organize sessions is not available here"));
        return;
    }
    let (u, cmds) = OrganizeUi::open();
    ui.write().organize = Some(u);
    exec(ui, cmds);
}

/// A key while the overlay is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: Signal<UiState>, c: &KeyChord) -> bool {
    if ui.peek().organize.is_none() {
        return false;
    }
    let cmds = step(ui, OrgEvent::Key(c.clone()));
    exec(ui, cmds);
    true
}

fn step(mut ui: Signal<UiState>, ev: OrgEvent) -> Vec<OrgCmd> {
    let mut w = ui.write();
    let Some(u) = w.organize.as_mut() else {
        return vec![];
    };
    let cmds = org::reduce(u, ev);
    if u.closed {
        w.organize = None;
    }
    cmds
}

fn feed(ui: Signal<UiState>, ev: OrgEvent) {
    let cmds = step(ui, ev);
    exec(ui, cmds);
}

/// Run `f` on a blocking thread; its event comes back through [`feed`].
fn bg(ui: Signal<UiState>, f: impl FnOnce() -> OrgEvent + Send + 'static) {
    let task = handle().rt.spawn_blocking(f);
    spawn(async move {
        if let Ok(ev) = tokio::task::unconstrained(task).await {
            feed(ui, ev);
        }
    });
}

fn exec(ui: Signal<UiState>, cmds: Vec<OrgCmd>) {
    let Some(h) = handle().organize.as_ref() else {
        return;
    };
    for c in cmds {
        match c {
            OrgCmd::Load { refresh } => {
                let f = h.list.clone();
                bg(ui, move || OrgEvent::Loaded(f(refresh)));
            }
            OrgCmd::Apply(id) => {
                let f = h.apply.clone();
                bg(ui, move || OrgEvent::Done(f(id)));
            }
            OrgCmd::Dismiss(id) => {
                let f = h.dismiss.clone();
                bg(ui, move || OrgEvent::Done(f(id)));
            }
        }
    }
}

pub(crate) fn screen_view(st: &UiState) -> Option<OrgView> {
    st.organize.as_ref().map(org::view)
}

#[component]
pub(crate) fn OrganizeOverlay(v: OrgView) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card cap-card",
                div { class: "setup-head",
                    div { class: "setup-head-line", span { class: "setup-kicker", "Organize sessions" } }
                    div { class: "setup-title", "Suggested groups" }
                    div { class: "setup-sub hub-counts", "{v.count}" }
                }
                div { class: "hub-rows",
                    for r in v.rows.into_iter() {
                        div { class: if r.cursor { "hub-row cur" } else { "hub-row" }, key: "{r.item.id}",
                            div { class: "hub-row-text",
                                div { class: "hub-row-head",
                                    span { class: "hub-name", "{r.item.title}" }
                                    span { class: "hub-summary", "{r.item.reason}" }
                                }
                                div { class: "hub-purpose cap-meta", "{r.item.sessions}" }
                            }
                        }
                    }
                    if let Some(n) = v.note.clone() { div { class: "setup-note hub-empty", "{n}" } }
                }
                div { class: "setup-foot",
                    super::widgets::Hints { hints: v.hints.clone(), show: vec![true; v.hints.len()] }
                }
            }
        }
    }
}
