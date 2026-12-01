use super::widgets::Dot;
use crate::{Action, Choice, PrCard, TimelineItem, WhyView};
use dioxus::prelude::*;

#[component]
pub fn InspectorPane(
    details: Vec<(String, String)>,
    attention: Vec<String>,
    actions: Vec<Choice>,
    why: Option<WhyView>,
    prs: Vec<PrCard>,
    /// Key that opens the first pull request in the browser.
    open_key: Option<String>,
    timeline: Vec<TimelineItem>,
    selected: bool,
    onaction: EventHandler<Action>,
) -> Element {
    if !selected {
        return rsx! {
            div { class: "section-label", "Inspector" }
            div { class: "muted", "Session details, pull requests and the event timeline appear here." }
        };
    }
    rsx! {
        div { class: "section-label", "Session" }
        div { class: "card",
            for (k, v) in details {
                div { class: "kv", key: "{k}",
                    span { class: "kv-k", "{k}" }
                    span { class: "kv-v", "{v}" }
                }
            }
            if !attention.is_empty() {
                div { class: "kv",
                    span { class: "kv-k", "Attention" }
                    div { class: "tags",
                        for a in attention { span { class: "tag tag-red", key: "{a}", "{a}" } }
                    }
                }
            }
            if !actions.is_empty() {
                div { class: "acts",
                    for c in actions {
                        span {
                            class: if c.primary { "act on" } else { "act" },
                            key: "{c.keys}",
                            onclick: move |_| onaction.call(c.action.clone()),
                            span { class: "kbd", "{c.keys}" }
                            span { "{c.label}" }
                        }
                    }
                }
            }
        }
        if let Some(w) = why {
            div { class: "section-label", "Why this state" }
            div { class: "card",
                if w.trace.is_empty() { div { class: "muted", "No state change recorded yet." } }
                for (i, l) in w.trace.into_iter().enumerate() {
                    div { class: "why", key: "t{i}",
                        div { class: "why-line",
                            span { class: "why-step", "{l.label}" }
                            span { class: "why-verdict", "{l.verdict}" }
                        }
                        span { class: "why-expr", "{l.expr}" }
                    }
                }
                if !w.considered.is_empty() {
                    div { class: "why-head", "Rules checked on the last event" }
                    for (i, l) in w.considered.into_iter().enumerate() {
                        div { class: "why why-eval", key: "c{i}",
                            div { class: "why-line",
                                span { class: "tl-dot tl-{l.tone.class()}" }
                                span { class: "why-step", "{l.label}" }
                                span { class: "why-verdict why-{l.tone.class()}", "{l.verdict}" }
                            }
                            span { class: "why-expr", "{l.expr}" }
                        }
                    }
                }
                if !w.queues.is_empty() {
                    div { class: "tags",
                        for q in w.queues { span { class: "tag", key: "{q}", "queue: {q}" } }
                    }
                }
            }
        }
        div { class: "section-label", "Pull requests" }
        if prs.is_empty() {
            div { class: "muted", "No pull request tracked for this session yet." }
        }
        for (i, c) in prs.into_iter().enumerate() {
            div { class: "card", key: "{c.number}",
                div { class: "pr-head",
                    Dot { light: c.light }
                    span { class: "pr-num", "#{c.number}" }
                    span { class: "tag", "{c.stage}" }
                    span { class: "pr-age", "{c.updated} ago" }
                }
                if !c.steps.is_empty() {
                    div { class: "steps",
                        for s in c.steps.iter() {
                            div {
                                class: if s.current { "step cur" } else if s.done { "step done" } else { "step" },
                                key: "{s.name}",
                                span { class: "step-bar" }
                                span { class: "step-name", "{s.name}" }
                            }
                        }
                    }
                }
                if !c.problems.is_empty() || !c.indicators.is_empty() {
                    div { class: "tags",
                        for p in c.problems.iter() { span { class: "tag tag-red", key: "{p}", "{p}" } }
                        for n in c.indicators.iter().filter(|n| !c.problems.contains(&n.label)) {
                            span { class: "tag ind ind-{n.tone.class()}", key: "{n.label}",
                                span { class: "ind-dot" }
                                "{n.label}"
                            }
                        }
                    }
                }
                if i == 0 {
                    div { class: "pr-url link", onclick: move |_| onaction.call(Action::OpenPr),
                        if let Some(k) = open_key.clone() { span { class: "kbd", "{k}" } }
                        span { class: "pr-url-text", "{c.url}" }
                    }
                } else {
                    div { class: "pr-url", "{c.url}" }
                }
            }
        }
        div { class: "section-label", "Timeline" }
        if timeline.is_empty() {
            div { class: "muted", "No events recorded yet." }
        }
        div { class: "timeline",
            for (i, t) in timeline.into_iter().enumerate() {
                div { class: "tl", key: "{i}",
                    span { class: "tl-dot tl-{t.tone.class()}" }
                    div { class: "tl-text",
                        span { class: "tl-label", "{t.label}" }
                        if !t.detail.is_empty() { span { class: "tl-detail", "{t.detail}" } }
                    }
                    span { class: "tl-ago", "{t.ago}" }
                }
            }
        }
    }
}
