use super::widgets::{Dot, Empty};
use crate::{Action, EmptyState, FleetWindow};
use dioxus::prelude::*;

#[component]
pub fn Fleet(
    win: FleetWindow,
    empty: EmptyState,
    /// Narrow rail: the row keeps its title; tag and pin chip are left out.
    compact: bool,
    onaction: EventHandler<Action>,
) -> Element {
    if win.rows.is_empty() {
        return rsx! { Empty { state: empty } };
    }
    // Rows shown on one page; the markers move the selection onto the next / previous page.
    let page = win.rows.iter().filter(|r| r.id.is_some()).count().max(1) as i32;
    rsx! {
        div { class: "fleet",
            if win.above > 0 {
                div { class: "more", onclick: move |_| onaction.call(Action::SelectBy(-page)),
                    "↑ {win.above} more"
                }
            }
            for (i, r) in win.rows.into_iter().enumerate() {
                if let Some(id) = r.id.clone() {
                    div {
                        class: "row{sel(r.selected)}{quiet(&r.marks)}{moved(r.moved)}",
                        key: "{id}",
                        onclick: move |_| onaction.call(Action::Select(id.clone())),
                        for d in 0..r.depth {
                            span { class: "guide", key: "{d}" }
                        }
                        Dot { light: r.light }
                        div { class: "row-text",
                            span { class: "row-title", "{r.title}" }
                            if !r.sub.is_empty() { span { class: "row-sub", "{r.sub}" } }
                        }
                        if r.moved { span { class: "row-meta row-moved", "moved" } }
                        if r.pinned && !compact { span { class: "mark mark-pinned", "pin" } }
                        if r.state == "needs_me" && !compact { span { class: "tag tag-red", "needs you" } }
                        if r.unread > 0 { span { class: "badge", "{r.unread}" } }
                    }
                } else {
                    div {
                        class: if r.collapsed { "group click folded" } else { "group click" },
                        key: "g{i}",
                        onclick: {
                            let key = r.key.clone();
                            move |_| onaction.call(Action::ToggleGroup(key.clone()))
                        },
                        span { class: if r.collapsed { "chev chev-right" } else { "chev chev-down" } }
                        Dot { light: r.light }
                        span { class: "group-title", "{r.title}" }
                        if r.collapsed && r.needs > 0 {
                            span { class: "tag tag-red", "{r.needs} need you" }
                        }
                        span { class: "group-count", "{r.count}" }
                    }
                }
            }
            if win.below > 0 {
                div { class: "more", onclick: move |_| onaction.call(Action::SelectBy(page)),
                    "↓ {win.below} more"
                }
            }
        }
    }
}

fn sel(on: bool) -> &'static str {
    if on { " sel" } else { "" }
}

fn moved(on: bool) -> &'static str {
    if on { " moved" } else { "" }
}

/// Muted and snoozed sessions step back visually.
fn quiet(marks: &[&'static str]) -> &'static str {
    if marks.iter().any(|m| matches!(*m, "muted" | "snoozed")) {
        " quiet"
    } else {
        ""
    }
}
