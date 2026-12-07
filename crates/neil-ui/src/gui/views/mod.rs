//! Bodies of the hub views other than Sessions (plan 3 §3.1): list | detail | inspector,
//! drawn from [`crate::views::Screen`].
//!
//! Every view renders through the one [`ViewScreen`] component. Do not add per-view wrapper
//! components with identical bodies: the release build (fat LTO) merges identical functions,
//! so dioxus sees one render function, fails to memoize the differently typed props and
//! re-renders the old view (switching 2 → 3 kept showing 2). A view with its own body must
//! render different code, and `every_view_switch_redraws_the_body` must pass in release.

use super::widgets::{Empty, PromptBar, TextField};
use crate::Action;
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
    rsx! { ViewScreen { screen, inspector, chart_w, theme, onaction } }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Keymap;
    use crate::model::UiState;
    use crate::registry::ViewId;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    /// The view shown by [`Host`]; set from the test between polls.
    static VIEW: GlobalSignal<ViewId> = Signal::global(|| ViewId::Sessions);

    /// The shape of the app's main body: Sessions draws its own panes, every other view
    /// goes through [`body`].
    #[component]
    fn Host() -> Element {
        let v = VIEW();
        let screen = (v != ViewId::Sessions)
            .then(|| crate::views::screen(&UiState::default(), v, &Keymap::defaults()));
        rsx! {
            div { id: "host",
                if v == ViewId::Settings {
                    div { class: "banner", "changed" }
                }
                if let Some(scr) = screen {
                    {{
                        let cw = 600.0;
                        body(scr, false, cw, crate::chart::Theme::Dark, EventHandler::new(|_| {}))
                    }}
                } else {
                    div { class: "body",
                        div { class: "left", div { class: "section-label", "Sessions" } }
                    }
                }
            }
        }
    }

    fn html(doc: &DioxusDocument) -> String {
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("the host");
        d.get_node(id).unwrap().outer_html()
    }

    /// The body as a fresh document draws view `v`.
    fn fresh(v: ViewId) -> String {
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.vdom.in_runtime(|| *VIEW.write() = v);
        doc.initial_build();
        html(&doc)
    }

    /// Regression: switching between two non-Sessions views (2 → 3 → 4 …) must replace the
    /// body each time, not only on the first switch.
    #[test]
    fn every_view_switch_redraws_the_body() {
        use ViewId::*;
        use blitz_dom::Document as _;
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        for v in [
            Prs, Feed, Ledger, Diary, Settings, Prs, Diary, Sessions, Feed, Settings, Ledger,
        ] {
            doc.vdom.in_runtime(|| *VIEW.write() = v);
            doc.poll(None);
            let got = html(&doc);
            let want = doc.vdom.in_runtime(|| fresh(v));
            assert_eq!(got, want, "after switching to {v:?}");
        }
    }
}
