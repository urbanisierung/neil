//! The table center kind (WP7, [`crate::table`]): verdict, action row, the rows that fit,
//! "N more", one help line. Read-only: no cursor.
use crate::Action;
use crate::table::Table;
use dioxus::prelude::*;

fn action_of(key: &str) -> Option<Action> {
    match key {
        "Enter" => Some(Action::AnswerEnter),
        "l" => Some(Action::UnfoldTree),
        "g" => Some(Action::NextNeedsMe),
        _ => None,
    }
}

#[component]
pub fn TableView(t: Table, onaction: EventHandler<Action>) -> Element {
    let boxes = t.rows.iter().any(|r| r.take.is_some());
    rsx! {
        div { class: "tbl",
            div { class: "tbl-verdict", "{t.verdict}" }
            if !t.actions.is_empty() {
                div { class: "tbl-actions",
                    for (i, (k, label)) in t.actions.iter().cloned().enumerate() {
                        span {
                            class: if i == 0 && k == "Enter" { "btn primary" } else { "btn" },
                            key: "{k}",
                            onclick: move |_| {
                                if let Some(a) = action_of(k) {
                                    onaction.call(a);
                                }
                            },
                            span { class: "kbd", "{k}" }
                            span { class: "btn-label", "{label}" }
                        }
                    }
                }
            }
            div { class: "tbl-list",
                div { class: "tbl-row tbl-head",
                    for (i, c) in t.cols.iter().enumerate() {
                        span { class: "tc tc{i}", key: "{i}", "{c}" }
                    }
                }
                for r in t.rows.iter().cloned() {
                    div { class: "tbl-row", key: "{r.id}",
                        span { class: "tc tc0",
                            if boxes {
                                span { class: if r.take == Some(true) { "box on" } else { "box" } }
                            } else {
                                span { class: "mk {r.mark.class()}" }
                            }
                        }
                        for (i, c) in r.cells.iter().enumerate() {
                            span { class: "tc tc{i + 1}", key: "{i}",
                                "{c}"
                                if i == 0 {
                                    if let Some(tag) = r.tag.clone() { span { class: "tag3", "{tag}" } }
                                }
                            }
                        }
                    }
                }
                if t.more > 0 {
                    div { class: "tbl-more", "{t.more} more" }
                }
            }
            div { class: "tbl-help", "{t.help}" }
        }
    }
}

/// The inspector of a table (§3.4): the selection's counts, then one note.
#[component]
pub fn TableInspector(rows: Vec<(String, String)>, note: String) -> Element {
    rsx! {
        div { class: "section-label", "Selection" }
        div { class: "card",
            for (k, v) in rows.into_iter() {
                div { class: "kv", key: "{k}",
                    span { class: "kv-k", "{k}" }
                    span { class: "kv-v", "{v}" }
                }
            }
        }
        if !note.is_empty() {
            div { class: "tbl-note", "{note}" }
        }
    }
}
