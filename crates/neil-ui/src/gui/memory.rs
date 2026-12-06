//! The memory overlay over the window (plan 3 §3.6, D9): `CLAUDE.md` of the session's repo and
//! a read-only list of Claude's memory files. It reads folders when it opens and a file when
//! one is picked; it writes nothing.
use super::handle;
use crate::views::diary::memory::{MemEvent, MemoryUi};
use crate::{Action, KeyChord, UiState};
use dioxus::prelude::*;
use neil_core::SessionId;
use neil_core::diary::memory as mem;
use std::path::PathBuf;

/// Open the overlay for session `id` (`Cmd::OpenMemory`).
pub(crate) fn open(st: &mut UiState, id: &SessionId) {
    let h = handle();
    let Some(e) = st
        .hub
        .data
        .diary
        .entries
        .iter()
        .find(|e| e.id == id.as_str())
    else {
        st.toast = Some(crate::Toast::warn("This session is not in the diary yet"));
        return;
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = e.work_dir.as_deref();
    let mem_dir = dir.and_then(|d| {
        mem::profile_config_dir(&h.cfg, &e.profile, home.as_deref()).map(|c| mem::memory_dir(&c, d))
    });
    st.memory = Some(MemoryUi::new(
        e.repo.as_deref().unwrap_or(&e.title),
        dir.map(std::path::Path::new),
        mem_dir.as_deref(),
    ));
}

/// A key while the overlay is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: &mut Signal<UiState>, c: &KeyChord, dispatch: &Callback<Action>) -> bool {
    let _ = dispatch;
    let mut w = ui.write();
    let Some(m) = w.memory.as_mut() else {
        return false;
    };
    match m.key(c) {
        MemEvent::None => {}
        MemEvent::Close => w.memory = None,
        MemEvent::OpenClaudeMd(p) => {
            let r = super::setup::open_file_os(&p, None);
            w.toast = Some(match r {
                Ok(()) => crate::Toast::ok("Opened CLAUDE.md"),
                Err(e) => crate::Toast::warn(format!("Not opened — {e}")),
            });
        }
        MemEvent::View(f) => {
            if let Some(m) = w.memory.as_mut() {
                m.show(&f);
            }
        }
    }
    true
}

pub(crate) fn screen_view(st: &UiState) -> Option<MemoryUi> {
    st.memory.clone()
}

#[component]
pub(crate) fn MemoryOverlay(v: MemoryUi) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card cap-card",
                div { class: "setup-head",
                    div { class: "setup-head-line",
                        span { class: "setup-kicker", "Memory" }
                    }
                    div { class: "setup-title", "{v.repo}" }
                    div { class: "setup-sub hub-counts", "Read-only. Nothing here is written or sent to a session." }
                }
                if let Some((name, text)) = v.viewing.clone() {
                    div { class: "setup-label cap-group", "{name}" }
                    div { class: "hub-rows",
                        for (i, l) in text.lines().skip(v.scroll).take(400).enumerate() {
                            div { class: "view-line", key: "{i}", "{l}" }
                        }
                    }
                } else {
                    div { class: "hub-rows",
                        for (i, (t, d, cur)) in v.lines().into_iter().enumerate() {
                            div { class: if cur { "hub-row cur" } else { "hub-row" }, key: "{i}",
                                div { class: "hub-row-text",
                                    div { class: "hub-row-head",
                                        span { class: "hub-name", "{t}" }
                                        span { class: "hub-summary", "{d}" }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "setup-foot",
                    span { class: "setup-note", "j/k move · enter open · esc back" }
                }
            }
        }
    }
}
