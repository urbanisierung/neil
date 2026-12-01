use crate::{EmptyState, Hint, Pill, light_class};
use dioxus::prelude::*;
use neil_core::Light;

#[component]
pub fn Dot(light: Light) -> Element {
    rsx! { span { class: "dot dot-{light_class(light)}" } }
}

#[component]
pub fn Hints(hints: Vec<Hint>) -> Element {
    rsx! {
        for h in hints {
            span { class: "hint", key: "{h.keys}{h.label}",
                span { class: "kbd", "{h.keys}" }
                span { class: "hint-label", "{h.label}" }
            }
        }
    }
}

#[component]
pub fn Empty(state: EmptyState) -> Element {
    rsx! {
        div { class: "empty",
            div { class: "empty-title", "{state.title}" }
            div { class: "empty-body", "{state.body}" }
            if !state.hints.is_empty() {
                div { class: "empty-hints",
                    for h in state.hints {
                        div { class: "empty-hint", key: "{h.keys}{h.label}",
                            span { class: "kbd", "{h.keys}" }
                            span { class: "hint-label", "{h.label}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn PillView(pill: Pill, chip: bool) -> Element {
    let kind = if chip { "chip" } else { "pill" };
    let on = if pill.active { " on" } else { "" };
    rsx! {
        span { class: "{kind}{on}",
            if let Some(l) = pill.light { Dot { light: l } }
            "{pill.label}"
        }
    }
}
