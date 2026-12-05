//! Bodies of the hub views other than Sessions (plan 3 §3.1): list | detail | inspector,
//! drawn from [`crate::views::Screen`]. Each view has its own file; a view stream replaces
//! its `Body` without touching this one.
mod diary;
mod feed;
mod ledger;
mod prs;
mod settings;

use super::widgets::{Empty, PromptBar, TextField};
use crate::Action;
use crate::registry::ViewId;
use crate::views::{DetailLine, LineStyle, Screen};
use dioxus::prelude::*;

/// The body of view `screen.view` (never Sessions).
pub fn body(
    screen: Screen,
    inspector: bool,
    chart_w: f32,
    theme: crate::chart::Theme,
    onaction: EventHandler<Action>,
) -> Element {
    match screen.view {
        ViewId::Prs => rsx! { prs::Body { screen, inspector, chart_w, theme, onaction } },
        ViewId::Feed => rsx! { feed::Body { screen, inspector, chart_w, theme, onaction } },
        ViewId::Ledger => rsx! { ledger::Body { screen, inspector, chart_w, theme, onaction } },
        ViewId::Diary => rsx! { diary::Body { screen, inspector, chart_w, theme, onaction } },
        ViewId::Settings | ViewId::Sessions => {
            rsx! { settings::Body { screen, inspector, chart_w, theme, onaction } }
        }
    }
}

/// The shared three panes: the list (with its filter line and error line), the detail, and
/// the inspector when the window is wide enough.
#[component]
pub fn ViewScreen(
    screen: Screen,
    inspector: bool,
    chart_w: f32,
    theme: crate::chart::Theme,
    onaction: EventHandler<Action>,
) -> Element {
    // Rows are keyboard-driven (j/k, enter); only the prompt's choices take a click.
    let label = screen.view.label();
    rsx! {
        div { class: "body view-{screen.view.name()}",
            div { class: "left",
                div { class: "section-label", "{label}" }
                if let Some(e) = screen.error.clone() {
                    div { class: "view-error", "{e}" }
                }
                if let Some(f) = screen.filter.clone() {
                    div { class: if screen.editing { "view-filter on" } else { "view-filter" },
                        span { class: "view-filter-label", "/" }
                        if screen.editing {
                            TextField { edit: f, cols: 40 }
                        } else {
                            span { "{f.text}" }
                        }
                    }
                }
                if let Some(e) = screen.empty.clone() {
                    Empty { state: e }
                } else {
                    div { class: "fleet", role: "list", aria_label: "{label}",
                        for r in screen.rows.iter().cloned() {
                            div {
                                class: if r.selected { "row sel" } else { "row" },
                                key: "{r.row.key}",
                                role: "listitem",
                                if r.row.header {
                                    span { class: if r.folded { "twist chev chev-right" } else { "twist chev chev-down" } }
                                } else if r.row.group.is_some() {
                                    span { class: "guide" }
                                }
                                div { class: "row-text",
                                    span { class: "row-title", "{r.row.text}" }
                                    if !r.row.detail.is_empty() {
                                        span { class: "row-sub", "{r.row.detail}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "center",
                div { class: "header",
                    span { class: "header-title", "{screen.title}" }
                }
                if !screen.charts.is_empty() {
                    {strip(&screen.charts, chart_w, theme)}
                }
                div { class: "view-detail",
                    for (i, l) in screen.lines.iter().enumerate() {
                        if l.style == LineStyle::Field {
                            div { class: "view-field", key: "{i}",
                                span { class: "view-field-k", "{l.label}" }
                                span { class: "view-field-v", "{l.text}" }
                            }
                        } else {
                            div { class: "{line_class(l)}", key: "{i}", "{l.text}" }
                        }
                    }
                }
                if let Some(p) = screen.prompt.clone() {
                    PromptBar { p, onaction }
                }
            }
            if inspector {
                div { class: "right",
                    div { class: "section-label", "Details" }
                    for (k, v) in screen.inspector.iter().cloned() {
                        div { class: "kv", key: "{k}",
                            span { class: "kv-k", "{k}" }
                            span { class: "kv-v", "{v}" }
                        }
                    }
                }
            }
        }
    }
}

/// CSS classes of a detail line: its style and indent level.
fn line_class(l: &DetailLine) -> String {
    let style = match l.style {
        LineStyle::Plain | LineStyle::Field => "",
        LineStyle::Title => " view-title",
        LineStyle::Meta => " view-meta",
        LineStyle::Quote => " view-quote",
        LineStyle::Note => " view-note",
    };
    format!("view-line{style} ind{}", l.indent.min(3))
}

/// Up to three charts side by side above the detail.
fn strip(charts: &[crate::chart::Chart], chart_w: f32, theme: crate::chart::Theme) -> Element {
    let n = charts.len().min(3);
    let w = ((chart_w - 16.0 * (n as f32 - 1.0)) / n as f32)
        .floor()
        .max(80.0);
    rsx! {
        div { class: "chart-strip",
            for c in charts.iter().take(3).cloned() {
                super::chart::ChartView {
                    key: "{c.key}",
                    h: if c.kind == crate::chart::Kind::Spark { 48.0 } else { 132.0 },
                    chart: c,
                    w,
                    theme,
                    cursor: None,
                }
            }
        }
    }
}
