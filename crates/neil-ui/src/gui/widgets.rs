use crate::{Action, DecisionView, EmptyState, Hint, Pill, light_class};
use dioxus::prelude::*;
use neil_core::Light;

#[component]
pub fn Dot(light: Light) -> Element {
    rsx! { span { class: "dot dot-{light_class(light)}" } }
}

#[component]
pub fn Hints(hints: Vec<Hint>, labels: bool) -> Element {
    rsx! {
        for h in hints {
            span { class: "hint", key: "{h.keys}{h.label}",
                span { class: "kbd", "{h.keys}" }
                if labels { span { class: "hint-label", "{h.label}" } }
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
pub fn PillView(pill: Pill, chip: bool, onaction: EventHandler<Action>) -> Element {
    let kind = if chip { "chip" } else { "pill" };
    let on = if pill.active { " on" } else { "" };
    let click = if pill.action.is_some() { " click" } else { "" };
    let action = pill.action.clone();
    rsx! {
        span {
            class: "{kind}{on}{click}",
            onclick: move |_| {
                if let Some(a) = action.clone() {
                    onaction.call(a);
                }
            },
            if let Some(l) = pill.light { Dot { light: l } }
            "{pill.label}"
        }
    }
}

#[component]
pub fn DecisionCard(d: DecisionView, onaction: EventHandler<Action>) -> Element {
    rsx! {
        div { class: "decision",
            div { class: "decision-head",
                span { class: "decision-kicker", "Needs you" }
                span { class: "decision-q", "{d.question}" }
            }
            if !d.options.is_empty() {
                div { class: "decision-opts",
                    for o in d.options.iter() {
                        div { class: if o.current { "opt cur" } else { "opt" }, key: "{o.label}",
                            span { class: "opt-mark", if o.current { "›" } else { "" } }
                            span { "{o.label}" }
                        }
                    }
                }
            }
            if let Some(n) = d.note.clone() { div { class: "decision-note", "{n}" } }
            if !d.choices.is_empty() {
                div { class: "decision-actions",
                    for c in d.choices.into_iter() {
                        span {
                            class: if c.primary { "btn primary" } else { "btn" },
                            key: "{c.keys}",
                            onclick: move |_| onaction.call(c.action.clone()),
                            span { class: "kbd", "{c.keys}" }
                            span { class: "btn-label", "{c.label}" }
                        }
                    }
                }
            }
        }
    }
}
