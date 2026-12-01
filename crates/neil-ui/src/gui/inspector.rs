use super::widgets::Dot;
use crate::PrCard;
use dioxus::prelude::*;

#[component]
pub fn InspectorPane(details: Vec<(String, String)>, prs: Vec<PrCard>, selected: bool) -> Element {
    if !selected {
        return rsx! {
            div { class: "section-label", "Inspector" }
            div { class: "muted", "Session details and pull requests appear here." }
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
        }
        div { class: "section-label", "Pull requests" }
        if prs.is_empty() {
            div { class: "muted", "No pull request tracked for this session yet." }
        }
        for c in prs {
            div { class: "card", key: "{c.number}",
                div { class: "pr-head",
                    Dot { light: c.light }
                    span { class: "pr-num", "#{c.number}" }
                    span { class: "tag", "{c.stage}" }
                }
                div { class: "pr-url", "{c.url}" }
            }
        }
    }
}
