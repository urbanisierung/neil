//! Triage components: the inbox overlay and the "session ended" next steps. Thin: everything
//! shown comes from `inbox::inbox_view` / `next_steps::next_steps`; clicks dispatch the same
//! actions as the keys.
use super::widgets::{DecisionCard, Dot};
use crate::{Action, EmptyState, inbox::InboxView, next_steps::NextSteps};
use dioxus::prelude::*;

#[component]
pub fn InboxOverlay(v: InboxView, onaction: EventHandler<Action>) -> Element {
    let (above, below, total) = (v.above, v.below, v.total);
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette inbox", role: "dialog", aria_label: "Inbox",
                div { class: "palette-input",
                    span { class: "modal-title", "Inbox" }
                    span { class: "inbox-sub", "what needs you · longest waiting first" }
                    span { class: "spacer" }
                    span { class: "palette-count", "{total} waiting" }
                }
                if v.rows.is_empty() && v.also.is_empty() {
                    div { class: "palette-empty", "Nothing needs you — all clear." }
                }
                if above > 0 { div { class: "palette-more", "↑ {above} more" } }
                for r in v.rows.into_iter() {
                    div {
                        class: if r.selected { "inbox-row on" } else { "inbox-row click" },
                        key: "{r.id}",
                        role: "option",
                        aria_label: "{r.label}",
                        onclick: {
                            // The selected row's own buttons bubble here: do nothing.
                            let (id, sel) = (r.id.clone(), r.selected);
                            move |_| if !sel { onaction.call(Action::Select(id.clone())) }
                        },
                        div { class: "inbox-head",
                            span { class: "inbox-pos", "{r.pos}." }
                            Dot { light: r.light }
                            span { class: "inbox-title", "{r.title}" }
                            if let Some(repo) = r.repo.clone() { span { class: "tag", "{repo}" } }
                            span { class: "spacer" }
                            span { class: r.wait_tone.class(),
                                if let Some(w) = r.wait.clone() { "waiting {w}" } else { "waiting" }
                            }
                        }
                        if let Some(card) = r.card.clone() {
                            DecisionCard { d: card, onaction: move |a| onaction.call(a) }
                            if !r.context.is_empty() {
                                div { class: "inbox-ctx", aria_label: "Terminal above the prompt",
                                    for (i, l) in r.context.iter().enumerate() {
                                        div { class: "inbox-ctx-line", key: "{i}", "{l}" }
                                    }
                                }
                            }
                        } else if let Some(c) = r.local.clone() {
                            super::inspector::LocalRequestCard { c, onaction: move |a| onaction.call(a) }
                        } else {
                            div { class: "inbox-q", "{r.question}" }
                            if !r.options.is_empty() {
                                div { class: "inbox-opts",
                                    for (i, o) in r.options.iter().enumerate() {
                                        span { class: "inbox-opt", key: "{i}", "{o}" }
                                    }
                                }
                            }
                        }
                    }
                }
                if below > 0 { div { class: "palette-more", "↓ {below} more" } }
                if !v.also.is_empty() {
                    div { class: "inbox-also", "also waiting for you" }
                }
                for r in v.also.into_iter() {
                    div {
                        class: if r.selected { "inbox-row on" } else { "inbox-row click" },
                        key: "{r.extra.key}",
                        role: "option",
                        aria_label: "{r.label}",
                        onclick: {
                            let (x, sel) = (r.extra.clone(), r.selected);
                            move |_| match (&x.session, &x.action) {
                                (Some(id), None) if !sel => onaction.call(Action::Select(id.clone())),
                                (_, Some(a)) => onaction.call(a.clone()),
                                _ => {}
                            }
                        },
                        div { class: "inbox-head",
                            span { class: "tag inbox-kind", "{r.extra.kind.tag()}" }
                            span { class: "inbox-title", "{r.extra.title}" }
                            if let Some(repo) = r.extra.repo.clone() { span { class: "tag", "{repo}" } }
                            span { class: "spacer" }
                            span { class: r.wait_tone.class(),
                                if let Some(w) = r.extra.wait.clone() { "waiting {w}" } else { "waiting" }
                            }
                        }
                        if let Some(c) = r.card.clone() {
                            super::inspector::LocalRequestCard { c, onaction: move |a| onaction.call(a) }
                        } else {
                            div { class: "inbox-q muted", "{r.extra.verb}" }
                        }
                    }
                }
                if let Some(n) = v.next {
                    div { class: "inbox-foot",
                        span { class: "muted", "after your answer, on to  " }
                        span { class: "inbox-next", "{n}" }
                    }
                }
            }
        }
    }
}

/// Center pane of a session that has ended: what happened and what to do next.
#[component]
pub fn EndedPane(state: EmptyState, steps: NextSteps, onaction: EventHandler<Action>) -> Element {
    rsx! {
        div { class: "empty ended",
            div { class: "empty-title", "{state.title}" }
            div { class: "empty-body", "{state.body}" }
            if let Some(p) = steps.pr.clone() {
                div { class: "ended-pr",
                    span { class: "tag", "{p.label}" }
                    span { class: "muted", "pull request #{p.number}" }
                }
            }
            div { class: "section-label ended-label", "Next steps" }
            div { class: "decision-actions",
                for c in steps.buttons.into_iter() {
                    span {
                        class: if c.primary { "btn primary" } else { "btn" },
                        key: "{c.keys}{c.label}",
                        onclick: move |_| onaction.call(c.action.clone()),
                        span { class: "kbd", "{c.keys}" }
                        span { class: "btn-label", "{c.label}" }
                    }
                }
            }
        }
    }
}
