//! "What can I do" over the window (discoverability design section 1). No logic lives here:
//! `crate::capabilities::reduce` decides, this module builds the rows from the live config,
//! routes keys and draws the view. Styled like the integrations hub.
use super::handle;
use crate::{
    Action, KeyChord, UiState,
    capabilities::{self as cap, CapEvent, CapUi, CapView},
};
use dioxus::prelude::*;
use neil_core::capabilities::Ctx;

/// Open the overlay (`Cmd::OpenCapabilities`, setup's summary). The counts come from what
/// the palette already knows; origins from the same layer files the loader reads (a few
/// small local files).
pub(crate) fn open(st: &mut UiState) {
    let h = handle();
    let mut plugins: Vec<&str> = h
        .plugins
        .commands
        .iter()
        .map(|c| c.plugin.as_str())
        .collect();
    plugins.sort_unstable();
    plugins.dedup();
    let origins = neil_core::config::load_outcome(&neil_core::config::default_paths(None))
        .ok()
        .map(|l| l.origins);
    let ctx = Ctx {
        cfg: &h.cfg,
        checklist: st.setup.as_ref().and_then(|s| s.checklist.as_ref()),
        workflows: st.workflows.len(),
        tools: st.tools.len(),
        plugins: plugins.len(),
    };
    let rows = cap::rows(&ctx, origins.as_ref());
    st.capabilities = Some(CapUi::new(rows));
}

/// A key while the overlay is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(
    ui: &mut Signal<UiState>,
    c: &KeyChord,
    text: Option<&str>,
    dispatch: &Callback<Action>,
    rt: &tokio::runtime::Handle,
) -> bool {
    let mut w = ui.write();
    let Some(cu) = w.capabilities.as_mut() else {
        return false;
    };
    // Ctrl+V / Shift+Insert into the filter: the clipboard is read off the UI thread.
    if cu.filtering
        && ((c.ctrl && !c.alt && c.key == "v") || (c.shift && !c.ctrl && c.key == "insert"))
    {
        drop(w);
        let task = rt.spawn_blocking(neil_core::task::blocking(|| {
            crate::clip::paste_max(4096).map(|t| t.to_string())
        }));
        let mut ui = *ui;
        spawn(async move {
            if let Ok(Ok(t)) = tokio::task::unconstrained(task).await
                && let Some(cu) = ui.write().capabilities.as_mut()
            {
                cu.filter.paste(&t);
                cu.cursor = 0;
            }
        });
        return true;
    }
    let ev = if cu.filtering && !c.ctrl && !c.alt && c.key == "backspace" {
        CapEvent::Backspace
    } else if let Some(t) = text
        .filter(|t| cu.filtering && !c.ctrl && !c.alt && !t.is_empty())
        .filter(|_| !matches!(c.key.as_str(), "esc" | "enter"))
    {
        CapEvent::Type(t.to_string())
    } else {
        CapEvent::Key(c.clone())
    };
    let acts = cap::reduce(cu, ev);
    if cu.closed {
        w.capabilities = None;
    }
    drop(w);
    for a in acts {
        dispatch.call(a);
    }
    true
}

pub(crate) fn screen_view(st: &UiState) -> Option<CapView> {
    st.capabilities.as_ref().map(cap::view)
}

#[component]
pub(crate) fn CapabilitiesOverlay(v: CapView, onaction: EventHandler<Action>) -> Element {
    let empty = v.empty.clone();
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card cap-card",
                div { class: "setup-head",
                    div { class: "setup-head-line",
                        span { class: "setup-kicker", "What can I do" }
                        super::widgets::HelpTabs { tabs: v.tabs.clone(), onaction }
                        if let Some(m) = v.marker.clone() { span { class: "setup-note", "{m}" } }
                    }
                    div { class: "setup-title", "Everything Neil can do" }
                    div { class: "setup-sub hub-counts", "{v.count}" }
                }
                div { class: "setup-input cap-filter",
                    span { class: "prompt-label", "filter ›" }
                    if v.filtering || !v.filter.is_empty() {
                        super::widgets::TextField { edit: v.filter.clone(), cols: 60 }
                    } else {
                        span { class: "setup-ph", "press / to filter" }
                    }
                }
                div { class: "hub-rows",
                    for g in v.groups.into_iter() {
                        div { class: "setup-label cap-group", key: "{g.title}", "{g.title}" }
                        for rv in g.rows.into_iter() {
                            {
                                let r = rv.row;
                                let (act, id) = (r.action.clone(), r.id);
                                rsx! {
                                    div { class: if rv.cursor { "hub-row cur" } else { "hub-row" }, key: "{r.id}",
                                        div { class: "hub-row-text",
                                            div { class: "hub-row-head",
                                                span { class: "hub-name", "{r.title}" }
                                                span { class: "hub-summary", "{r.summary}" }
                                            }
                                            div { class: "hub-purpose cap-meta", "settings from {r.origin}" }
                                        }
                                        span { class: "tag hub-tag cap-status setup-{r.tone.class()}",
                                            span { class: "cap-light", "{r.light}" }
                                            "{r.status_text()}"
                                        }
                                        span { class: "chip click", onclick: move |_| onaction.call(act.clone()), "{r.action_label}" }
                                        span { class: "chip click", onclick: move |_| onaction.call(Action::ConfigureWithClaude(Some(id))), "Configure with Claude" }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(e) = empty { div { class: "setup-note hub-empty", "{e}" } }
                }
                if !v.notes.is_empty() {
                    div { class: "cap-notes", role: "note", aria_label: "about the keys",
                        div { class: "setup-label cap-group", "About the keys" }
                        for (i, n) in v.notes.iter().enumerate() {
                            div { class: "help-note", key: "{i}", "{n}" }
                        }
                    }
                }
                div { class: "setup-foot",
                    super::widgets::Hints { hints: v.hints.clone(), show: vec![true; v.hints.len()] }
                }
            }
        }
    }
}
