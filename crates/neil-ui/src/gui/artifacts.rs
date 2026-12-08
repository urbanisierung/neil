//! The Artifacts drawer (docs/design/artifacts.md): right edge, over the inspector column, and
//! the "Artifacts" inspector block. Rows and quick look are text nodes only; the rows are
//! loaded and a quick look file is read on the runtime's blocking pool, never on the UI thread.
use super::handle;
use crate::artifacts::{self as art, DrawerView, Outcome, SessionRow};
use crate::{Action, KeyChord, UiState};
use dioxus::prelude::*;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Load the active profile's artifacts off the UI thread (at start, on a Feed change, after a
/// profile switch). Without the hub hook nothing happens.
pub(crate) fn load(mut ui: Signal<UiState>) {
    let Some(f) = super::hub().and_then(|x| x.artifacts.clone()) else {
        return;
    };
    let profile = ui.peek().profile.clone();
    let task = handle().rt.spawn_blocking(move || f(&profile));
    spawn(async move {
        if let Ok(l) = tokio::task::unconstrained(task).await {
            art::on_load(&mut ui.write(), l);
        }
    });
}

/// Read a quick look file off the UI thread.
fn read(mut ui: Signal<UiState>, a: art::Artifact) {
    let id = a.id.clone();
    let task = handle().rt.spawn_blocking(move || art::read_quick_look(&a));
    spawn(async move {
        let r = match tokio::task::unconstrained(task).await {
            Ok(r) => r,
            Err(_) => Err("The source file could not be read".into()),
        };
        art::quick_loaded(&mut ui.write(), &id, r);
    });
}

/// The Artifacts lens asked for a quick look file (`Enter`): read it off the UI thread.
pub(crate) fn read_wanted(mut ui: Signal<UiState>) {
    let Some(a) = ui.write().hub.named.want_read.take() else {
        return;
    };
    read(ui, a);
}

/// A key while the drawer is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: &mut Signal<UiState>, c: &KeyChord, dispatch: &Callback<Action>) -> bool {
    if !ui.peek().artifacts.open {
        return false;
    }
    let out = art::key(&mut ui.write(), c);
    match out {
        Outcome::None => {}
        Outcome::Go(a) => dispatch.call(a),
        Outcome::Read(a) => read(*ui, a),
    }
    true
}

pub(crate) fn screen_view(st: &UiState) -> Option<DrawerView> {
    art::drawer(st, now())
}

#[component]
pub(crate) fn ArtifactsDrawer(v: DrawerView, onaction: EventHandler<Action>) -> Element {
    let shown = v.rows.len();
    let quick_class = if v.quick.is_some() {
        "updates-drawer art-drawer art-quick"
    } else {
        "updates-drawer art-drawer"
    };
    rsx! {
        div { class: "{quick_class}", role: "dialog", aria_label: "Artifacts",
            div { class: "updates-head",
                span { class: "modal-title", "Artifacts" }
                span { class: "tag", "{v.filter}" }
                span { class: "spacer" }
                span { class: "palette-count", "{v.as_of}" }
                span { class: "updates-close click", title: "close (Esc)",
                    onclick: move |_| onaction.call(Action::ToggleArtifacts), "×" }
            }
            if let Some(q) = v.quick.clone() {
                div { class: "art-quick-head",
                    span { class: "art-quick-title", "{q.title}" }
                    if q.total > 0 {
                        span { class: "palette-count", "lines {q.top + 1}–{q.top + q.lines.len()} of {q.total}" }
                    }
                }
                div { class: "art-quick-body",
                    if q.loading { div { class: "palette-empty", "Reading…" } }
                    if let Some(e) = q.error.clone() { div { class: "palette-empty", "{e}" } }
                    for (i, l) in q.lines.into_iter().enumerate() {
                        div { class: "art-quick-line", key: "{i}", "{l}" }
                    }
                }
                div { class: "updates-keys",
                    span { class: "kbd", "j/k" } " scroll "
                    span { class: "kbd", "Enter" } " open in browser "
                    span { class: "kbd", "Esc" } " back"
                }
            } else {
                if v.rows.is_empty() {
                    div { class: "palette-empty",
                        "No artifacts yet. The claude.ai pages your sessions publish or link are listed here, newest first."
                    }
                }
                div { class: "updates-list",
                    for (i, r) in v.rows.into_iter().enumerate() {
                        div {
                            class: if i == v.picked { "upd on" } else { "upd" },
                            key: "{r.id}",
                            div { class: "upd-line",
                                span { class: "upd-title unread", "{r.title}" }
                                span { class: if r.rel == "published" { "tag art-rel art-pub" } else { "tag art-rel" }, "{r.rel}" }
                                span { class: "palette-count", "{r.ago}" }
                            }
                            div { class: "upd-origin",
                                "{r.source}"
                                if !r.session.is_empty() { " · {r.session}" }
                                if r.quick { " · quick look" }
                            }
                        }
                    }
                }
                if v.total > v.start + shown {
                    div { class: "palette-more", "{v.total - v.start - shown} older" }
                }
                div { class: "art-note", "{v.note}" }
                div { class: "updates-keys",
                    span { class: "kbd", "j/k" } " move "
                    span { class: "kbd", "Enter" } " open "
                    span { class: "kbd", "Space" }
                    if v.quick_here { " quick look " } else { " open in browser " }
                    span { class: "kbd", "g" } " session "
                    span { class: "kbd", "f" } " filter "
                    span { class: "kbd", "Esc" } " close"
                }
            }
        }
    }
}

/// Inspector block: the artifacts of the selected session (not drawn when it has none).
#[component]
pub(crate) fn ArtifactRows(
    rows: Vec<SessionRow>,
    page: crate::view::InspPage,
    onaction: EventHandler<Action>,
) -> Element {
    use crate::view::InspBlock as B;
    if rows.is_empty() || !page.has(B::Artifacts) {
        return rsx! {};
    }
    rsx! {
        div { class: "section-label", "Artifacts" }
        div { class: "card art-card",
            for r in rows {
                div {
                    class: "art-row click",
                    key: "{r.id}",
                    title: "open in the browser",
                    onclick: {
                        let id = r.id.clone();
                        move |_| onaction.call(Action::OpenArtifact(id.clone()))
                    },
                    span { class: "art-row-title", "{r.title}" }
                    span { class: if r.rel == "published" { "tag art-rel art-pub" } else { "tag art-rel" }, "{r.rel}" }
                    span { class: "pr-age", "{r.ago} ago" }
                }
            }
        }
    }
}
