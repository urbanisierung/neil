use super::widgets::{Dot, Empty};
use crate::{Action, DropTarget, EmptyState, FleetWindow};
use dioxus::html::input_data::MouseButton;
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
        div {
            class: "fleet",
            role: "tree",
            aria_label: "Sessions",
            // Release anywhere in the rail ends a drag; leaving the rail cancels it.
            onmouseup: move |_| onaction.call(Action::DragDrop),
            onmouseleave: move |_| onaction.call(Action::DragCancel),
            if win.above > 0 {
                div { class: "more", onclick: move |_| onaction.call(Action::SelectBy(-page)),
                    "↑ {win.above} more"
                }
            }
            for (i, r) in win.rows.into_iter().enumerate() {
                if let Some(leaf) = r.leaf.clone() {
                    div {
                        class: if leaf.running { "row leaf" } else { "row leaf quiet" },
                        key: "leaf-{i}-{leaf.id}",
                        role: "treeitem",
                        aria_label: "{crate::view::row_a11y(&r)}",
                        for d in 0..r.depth {
                            span { class: "guide", key: "{d}" }
                        }
                        Dot { light: r.light }
                        div { class: "row-text",
                            span { class: "row-title", "{r.title}" }
                        }
                        span { class: "mark mark-leaf", title: "subagent of the session above", if leaf.running { "running" } else { "done" } }
                    }
                } else if let Some(id) = r.id.clone() {
                    {
                    let title = crate::view::ellipsize(&r.title, crate::view::title_px(&r, compact), 13.0, r.selected);
                    // The second line shares the title's column: cut it in words, not mid-glyph.
                    let sub = crate::view::fit_sub(&r.sub, crate::view::title_px(&r, compact));
                    rsx! {
                    div {
                        class: "row{sel(r.selected)}{quiet(&r.marks, r.archived, &r.state)}{moved(r.moved)}{marked(r.marked)}{drag_cls(r.dragging, r.drop)}",
                        key: "{id}",
                        role: "treeitem",
                        aria_label: "{crate::view::row_a11y(&r)}",
                        onclick: {
                            let id = id.clone();
                            move |_| onaction.call(Action::Select(id.clone()))
                        },
                        onmousedown: {
                            let id = id.clone();
                            move |e: MouseEvent| {
                                if e.trigger_button() == Some(MouseButton::Primary) {
                                    onaction.call(Action::DragArm(id.clone()));
                                }
                            }
                        },
                        onmouseenter: {
                            let id = id.clone();
                            move |_| onaction.call(Action::DragOver(DropTarget::Before(id.clone())))
                        },
                        for d in 0..r.depth {
                            span {
                                class: "guide",
                                key: "{d}",
                                title: if d + 1 != r.depth { "" } else if r.inferred { "same branch (inferred)" } else if r.linked { "child (real link)" } else { "" },
                            }
                        }
                        if r.marked { span { class: "check" } }
                        if r.kids > 0 {
                            span {
                                class: "twist",
                                onclick: {
                                    let (id, folded) = (r.id.clone(), r.folded);
                                    move |e: MouseEvent| {
                                        // Select the row, then fold / unfold it.
                                        e.stop_propagation();
                                        if let Some(id) = id.clone() {
                                            onaction.call(Action::Select(id));
                                        }
                                        onaction.call(if folded { Action::UnfoldTree } else { Action::FoldTree });
                                    }
                                },
                                span { class: if r.folded { "chev chev-right" } else { "chev chev-down" } }
                            }
                        }
                        Dot { light: r.light }
                        div { class: "row-text",
                            span { class: "row-title", "{title}" }
                            if !sub.is_empty() { span { class: "row-sub", "{sub}" } }
                        }
                        if r.moved { span { class: "row-meta row-moved", "moved" } }
                        if r.folded { span { class: "mark", "+{r.kids}" } }
                        if r.folded && r.needs > 0 && !compact {
                            span { class: "tag tag-red", "{r.needs} below" }
                        }
                        if r.pinned && !compact { span { class: "mark mark-pinned", "pin" } }
                        if let Some(l) = r.location.filter(|_| !r.discovered) { span { class: "mark mark-where mark-{l}", title: "runs: {l}", "{l}" } }
                        if r.discovered { span { class: "mark mark-discovered", title: "cloud session found on GitHub; Neil did not start it", "discovered" } }
                        if let Some(a) = r.agent { span { class: "mark mark-agent", title: "agent: {a}", "{a}" } }
                        if r.state == "needs_me" && !compact { span { class: "tag tag-red", "needs you" } }
                        if r.unread > 0 { span { class: "badge", "{r.unread}" } }
                    }
                    }
                    }
                } else {
                    div {
                        class: "group click{fold(r.collapsed)}{sel(r.selected)}{drag_cls(r.dragging, r.drop)}",
                        title: "{stats_title(&r.stats)}",
                        key: "g{i}",
                        role: "group",
                        aria_label: "{crate::view::row_a11y(&r)}",
                        onclick: {
                            let key = r.key.clone();
                            move |_| onaction.call(Action::ToggleGroup(key.clone()))
                        },
                        onmousedown: {
                            let key = r.key.clone();
                            move |e: MouseEvent| {
                                if e.trigger_button() == Some(MouseButton::Primary) {
                                    onaction.call(Action::DragArmGroup(key.clone()));
                                }
                            }
                        },
                        onmouseenter: {
                            let key = r.key.clone();
                            move |_| onaction.call(Action::DragOver(DropTarget::Header(key.clone())))
                        },
                        span { class: if r.collapsed { "chev chev-right" } else { "chev chev-down" } }
                        if !r.archived { Dot { light: r.light } }
                        span { class: "group-title", "{r.title}" }
                        if r.collapsed && r.needs > 0 {
                            span { class: "tag tag-red", "{r.needs} need you" }
                        }
                        if r.stats.sessions > 0 {
                            span { class: "gbar",
                                span { class: "bar-red", style: "flex-grow: {r.stats.needs}" }
                                span { class: "bar-green", style: "flex-grow: {r.stats.working}" }
                                span { class: "bar-grey", style: "flex-grow: {r.stats.done}" }
                            }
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

fn fold(on: bool) -> &'static str {
    if on { " folded" } else { "" }
}

fn moved(on: bool) -> &'static str {
    if on { " moved" } else { "" }
}

/// Muted and snoozed sessions step back visually.
fn marked(on: bool) -> &'static str {
    if on { " marked" } else { "" }
}

fn quiet(marks: &[&'static str], archived: bool, state: &str) -> &'static str {
    if archived
        || matches!(state, "cloud_stale" | "cloud_done")
        || marks.iter().any(|m| matches!(*m, "muted" | "snoozed"))
    {
        " quiet"
    } else {
        ""
    }
}

/// Classes of a row in a drag: the dragged ones and the drop indicator.
fn drag_cls(dragging: bool, drop: &str) -> String {
    match (dragging, drop.is_empty()) {
        (false, true) => String::new(),
        (true, true) => " dragging".into(),
        (false, false) => format!(" {drop}"),
        (true, false) => format!(" dragging {drop}"),
    }
}

/// Hover text of a group header: "2 need you · 3 working · 5 done".
fn stats_title(s: &neil_board::GroupStats) -> String {
    format!(
        "{} need you · {} working · {} done",
        s.needs, s.working, s.done
    )
}
