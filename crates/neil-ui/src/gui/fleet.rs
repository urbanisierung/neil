use super::widgets::{Dot, Empty};
use crate::{EmptyState, FleetRow};
use dioxus::prelude::*;
use neil_core::SessionId;

#[component]
pub fn Fleet(rows: Vec<FleetRow>, empty: EmptyState, onselect: EventHandler<SessionId>) -> Element {
    if rows.is_empty() {
        return rsx! { Empty { state: empty } };
    }
    rsx! {
        div { class: "fleet",
            for (i, r) in rows.into_iter().enumerate() {
                if let Some(id) = r.id.clone() {
                    div {
                        class: if r.selected { "row sel" } else { "row" },
                        key: "{id}",
                        onclick: move |_| onselect.call(id.clone()),
                        for d in 0..r.depth {
                            span { class: "guide", key: "{d}" }
                        }
                        Dot { light: r.light }
                        div { class: "row-text",
                            span { class: "row-title", "{r.title}" }
                            if !r.sub.is_empty() { span { class: "row-sub", "{r.sub}" } }
                        }
                        if r.pinned { span { class: "row-meta", "pinned" } }
                        if r.state == "needs_me" { span { class: "tag tag-red", "needs you" } }
                        if r.unread > 0 { span { class: "badge", "{r.unread}" } }
                    }
                } else {
                    div { class: "group", key: "g{i}",
                        Dot { light: r.light }
                        span { class: "group-title", "{r.title}" }
                        span { class: "group-count", "{r.count}" }
                    }
                }
            }
        }
    }
}
