use crate::{Action, ConfirmView, DecisionView, EmptyState, Hint, PaletteView, Pill, light_class};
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
                    for o in d.options.into_iter() {
                        div {
                            class: "opt{cur(o.current)}{clickable(o.action.is_some())}",
                            key: "{o.label}",
                            onclick: move |_| {
                                if let Some(a) = o.action.clone() {
                                    onaction.call(a);
                                }
                            },
                            if let Some(k) = o.keys.clone() {
                                span { class: "kbd", "{k}" }
                            } else {
                                span { class: "opt-mark", if o.current { "›" } else { "" } }
                            }
                            span { class: "opt-label", "{strip_number(&o.label, o.keys.is_some())}" }
                            if o.current { span { class: "opt-cur", "selected" } }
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

fn cur(on: bool) -> &'static str {
    if on { " cur" } else { "" }
}

fn clickable(on: bool) -> &'static str {
    if on { " click" } else { "" }
}

/// `2. Always` → `Always` when the number is already shown as the key.
fn strip_number(label: &str, keyed: bool) -> &str {
    match label.split_once(". ") {
        Some((_, rest)) if keyed => rest,
        _ => label,
    }
}

#[component]
pub fn Palette(p: PaletteView, onaction: EventHandler<Action>) -> Element {
    let shown = p.items.len();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette",
                div { class: "palette-input",
                    span { class: "prompt-label", "›" }
                    if p.query.is_empty() {
                        span { class: "caret caret-first" }
                        span { class: "palette-ph", "Type a command or a session name" }
                    } else {
                        span { class: "prompt-buf", "{p.query}" }
                        span { class: "caret" }
                    }
                    span { class: "spacer" }
                    span { class: "palette-count", "{p.total} results" }
                }
                if p.items.is_empty() {
                    div { class: "palette-empty", "No command or session matches." }
                }
                div { class: "palette-list",
                    for (i, it) in p.items.into_iter().enumerate() {
                        div {
                            class: if i == p.picked { "pal on" } else { "pal" },
                            key: "{it.label}{it.detail}",
                            onclick: move |_| onaction.call(Action::PickHit(p.start + i)),
                            if let Some(l) = it.light { Dot { light: l } } else { span { class: "pal-cmd" } }
                            span { class: "pal-label", "{it.label}" }
                            span { class: "pal-detail", "{it.detail}" }
                            if let Some(k) = it.keys { span { class: "kbd", "{k}" } }
                        }
                    }
                }
                if p.total > shown {
                    div { class: "palette-more", "{p.total - shown} more — keep typing to narrow" }
                }
            }
        }
    }
}

#[component]
pub fn ConfirmDialog(c: ConfirmView, onaction: EventHandler<Action>) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "modal confirm",
                div { class: "modal-title", "{c.title}" }
                div { class: "confirm-body", "{c.body}" }
                div { class: "decision-actions",
                    span {
                        class: if c.danger { "btn danger" } else { "btn primary" },
                        onclick: move |_| onaction.call(Action::Submit),
                        span { class: "kbd", "y" }
                        span { class: "btn-label", "{c.yes}" }
                    }
                    span { class: "btn", onclick: move |_| onaction.call(Action::Cancel),
                        span { class: "kbd", "n" }
                        span { class: "btn-label", "keep it" }
                    }
                }
            }
        }
    }
}
