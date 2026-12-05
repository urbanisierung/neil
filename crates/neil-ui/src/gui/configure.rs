//! "Configure with Claude": the "config changed" bar and the diff overlay.

use dioxus::prelude::*;

/// The strip shown while Claude's edit differs from the snapshot. Reachable in safe mode too.
#[component]
pub(crate) fn ConfigEditBar(
    text: String,
    ondiff: EventHandler<()>,
    onundo: EventHandler<()>,
    onkeep: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "banner-note banner-strip",
            span { class: "toast-dot" }
            span { class: "banner-text", "{text}" }
            span { class: "chip click", onclick: move |_| ondiff.call(()), "View diff" }
            span { class: "chip click", onclick: move |_| onundo.call(()), "Undo" }
            span { class: "chip click", onclick: move |_| onkeep.call(()), "Keep" }
        }
    }
}

/// The masked diff, read-only.
#[component]
pub(crate) fn DiffOverlay(
    diff: String,
    onundo: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let diff = if diff.is_empty() {
        "No difference.".to_string()
    } else {
        diff
    };
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette",
                div { class: "setup-head",
                    div { class: "setup-title", "Changes made by Claude" }
                    div { class: "setup-sub", "Secret values are hidden." }
                }
                pre { style: "margin: 0; padding: 12px 16px; max-height: 60vh; overflow: auto; white-space: pre; font-family: monospace;", "{diff}" }
                div { class: "setup-foot",
                    span { class: "chip click", onclick: move |_| onundo.call(()), "Undo" }
                    span { class: "chip click", onclick: move |_| onclose.call(()), "Close" }
                }
            }
        }
    }
}
