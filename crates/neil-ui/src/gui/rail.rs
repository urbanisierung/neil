//! One line of the round-3 rail ([`crate::rail`]): session rows (24 px, attention rows
//! 40 px), section heads, more / ready / fold lines, group heads, the last line. Marks are
//! CSS shapes; no location or discovery badge (WP1).
use crate::Action;
use crate::DropTarget;
use crate::rail::Stop;
use crate::view::{FleetRow, RowKind};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

/// Room for the title: rail width minus padding, mark, age, dot, check, indent.
fn title_px(r: &FleetRow, compact: bool) -> f32 {
    let rail = if compact {
        200.0
    } else {
        crate::Layout::rail() as f32
    };
    rail - 24.0
        - 16.0
        - 40.0
        - if r.dot { 12.0 } else { 0.0 }
        - if r.check.is_some() { 16.0 } else { 0.0 }
        - f32::from(r.depth) * 10.0
        // the repo tag of a status-group row
        - if !r.att && !r.sub.is_empty() {
            r.sub.chars().count() as f32 * 6.5 + 8.0
        } else {
            0.0
        }
}

fn stop_line(cls: &str, sel: bool) -> String {
    format!("{cls}{}", if sel { " sel" } else { "" })
}

#[component]
pub fn RailLine(row: FleetRow, compact: bool, onaction: EventHandler<Action>) -> Element {
    let r = row;
    let pick = {
        let stop = r.stop.clone();
        move |_| {
            if let Some(s) = stop.clone() {
                onaction.call(Action::RailStop(s));
            }
        }
    };
    match r.kind {
        RowKind::Session => {
            let Some(id) = r.id.clone() else {
                return rsx! {};
            };
            let title =
                crate::view::ellipsize(&r.title, title_px(&r, compact), 13.0, r.att || r.selected);
            let sub = crate::view::fit_sub(&r.sub, title_px(&r, compact));
            let cls = format!(
                "r3row{}{}{}{}",
                if r.att { " att" } else { "" },
                if r.selected { " sel" } else { "" },
                if r.marked { " marked" } else { "" },
                if r.mark == crate::rail::Mark::Rest {
                    " rest"
                } else {
                    ""
                },
            );
            rsx! {
                div {
                    class: "{cls}",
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
                        span { class: "r3guide", key: "{d}" }
                    }
                    if r.marked { span { class: "check" } }
                    span { class: "mk {r.mark.class()}" }
                    div { class: "r3text",
                        span { class: "r3title", "{title}" }
                        if r.att && !sub.is_empty() { span { class: "r3sub", "{sub}" } }
                    }
                    if !r.att && !r.sub.is_empty() { span { class: "r3repo", "{r.sub}" } }
                    if r.dot { span { class: "udot", title: "changed since you looked" } }
                    if let Some(c) = r.check { span { class: "ck {c.class()}" } }
                    span { class: "r3age", "{r.age}" }
                }
            }
        }
        RowKind::Group => {
            let key = r.key.clone();
            rsx! {
                div {
                    class: "{stop_line(\"r3group\", r.selected)}",
                    role: "group",
                    aria_label: "{r.title}: {r.sub}",
                    onclick: pick,
                    onmouseenter: {
                        let key = key.clone();
                        move |_| {
                            if !key.starts_with("status:") {
                                onaction.call(Action::DragOver(DropTarget::Header(key.clone())))
                            }
                        }
                    },
                    span {
                        class: "r3caret",
                        onclick: {
                            let key = key.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                onaction.call(Action::ToggleGroup(key.clone()));
                            }
                        },
                        span { class: if r.collapsed { "chev chev-right" } else { "chev chev-down" } }
                    }
                    span { class: "r3gtitle", "{r.title}" }
                    span { class: "r3gsub", "{r.sub}" }
                }
            }
        }
        RowKind::Head => rsx! {
            div { class: "{stop_line(\"r3head\", r.selected)}", onclick: pick,
                span { class: "r3htitle", "{r.title}" }
                span { class: "r3hcount", "{r.count}" }
                if !r.sub.is_empty() { span { class: "r3hsub", "{r.sub}" } }
            }
        },
        RowKind::More | RowKind::Ready | RowKind::Fold => rsx! {
            div { class: "{stop_line(\"r3line\", r.selected)}", onclick: pick,
                span { class: "chev chev-right" }
                if matches!(r.stop, Some(Stop::Ready)) { span { class: "mk m-ready" } }
                span { class: "r3ltext", "{r.title}" }
            }
        },
        RowKind::Last => rsx! {
            div { class: "r3spacer" }
            div { class: "r3last", "{r.title}" }
        },
        RowKind::Leaf => rsx! {},
    }
}
