//! Charts: the inline `ChartView` (SVG paths + HTML labels) and the keyboard-driven overlay.
use crate::chart::{self, Chart, ChartsKey, ChartsUi, Theme};
use crate::{KeyChord, UiState};
use dioxus::prelude::*;

pub(crate) fn theme(st: &UiState) -> Theme {
    if st.light_theme {
        Theme::Light
    } else {
        Theme::Dark
    }
}

/// Every data chart: PRs, Feed, Ledger.
pub(crate) fn all(st: &UiState) -> Vec<Chart> {
    let d = &st.hub.data;
    [&d.prs.charts, &d.feed.charts, &d.ledger.charts]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
}

const LIST_W: f32 = 220.0;
const BIG_H: f32 = 300.0;
fn big_w(win_w: f32) -> f32 {
    ((win_w - 120.0).min(1100.0) - LIST_W - 40.0).max(240.0)
}

pub(crate) fn open(st: &mut UiState) {
    st.charts = if all(st).is_empty() {
        st.toast = Some(crate::Toast::warn(
            "No charts yet: PRs, Feed and Ledger fill them as data arrives",
        ));
        None
    } else {
        Some(ChartsUi::default())
    };
}

/// A key while the overlay is open (modal). Returns whether the key was its own.
pub(crate) fn key(ui: &mut Signal<UiState>, c: &KeyChord) -> bool {
    if ui.read().charts.is_none() {
        return false;
    }
    let k = match c.key.as_str() {
        "j" | "down" => ChartsKey::Down,
        "k" | "up" => ChartsKey::Up,
        "h" | "left" => ChartsKey::Left,
        "l" | "right" => ChartsKey::Right,
        "home" => ChartsKey::Home,
        "end" => ChartsKey::End,
        "esc" => ChartsKey::Close,
        _ => return true,
    };
    let mut w = ui.write();
    let charts = all(&w);
    let th = theme(&w);
    let Some(mut u) = w.charts.take() else {
        return false;
    };
    let cols = charts.get(u.sel).map_or(0, |c| {
        chart::cached(c, big_w(w.win_w), BIG_H, th).hover.len()
    });
    if u.key(k, charts.len(), cols) {
        w.charts = Some(u);
    }
    true
}

const TITLE_H: f32 = 18.0;

#[component]
pub(crate) fn ChartView(
    chart: Chart,
    w: f32,
    h: f32,
    theme: Theme,
    cursor: Option<usize>,
) -> Element {
    let mut hover = use_signal(|| None::<usize>);
    let ph = (h - TITLE_H).max(8.0);
    let l = chart::cached(&chart, w, ph, theme);
    let active = cursor.or(hover()).filter(|&i| i < l.hover.len());
    let readout = if l.empty {
        "No data yet".to_string()
    } else {
        l.hover
            .get(active.unwrap_or(l.hover.len().saturating_sub(1)))
            .map(|c| {
                // With a legend the names are already in the head: the readout gives the
                // values in legend order (282: "12-08 · opene" was cut).
                let named = l.legend.len() <= 1;
                let mut s = c.label.clone();
                for (n, v, _) in &c.values {
                    s.push_str(&if named {
                        format!(" · {n} {v}")
                    } else {
                        format!(" · {v}")
                    });
                }
                s
            })
            .unwrap_or_default()
    };
    let vb = format!("0 0 {w} {ph}");
    let px0 = l.plot.0;
    rsx! {
        div { class: "chart", style: "width: {w}px; height: {h}px;", onmouseleave: move |_| hover.set(None),
            div { class: "chart-title",
                span { class: "chart-name", "{chart.title}" }
                if l.legend.len() > 1 {
                    for (n, c) in l.legend.iter().cloned() {
                        span { class: "chart-legend", key: "{n}",
                            span { class: "chart-swatch", style: "background: {c};" }
                            "{n}"
                        }
                    }
                }
                span { class: "chart-readout", "{readout}" }
            }
            div { class: "chart-plot", style: "width: {w}px; height: {ph}px;",
                if !l.empty {
                    svg { width: "{w}", height: "{ph}", view_box: "{vb}",
                        for (i, p) in l.paths.iter().enumerate() {
                            path { key: "{i}", d: "{p.d}", stroke: "{p.stroke}", fill: "{p.fill}", stroke_width: "{p.width}", opacity: "{p.opacity}" }
                        }
                    }
                    for (i, t) in l.y_ticks.iter().enumerate() {
                        span { class: "chart-tick", key: "y{i}", style: "left: 0px; top: {t.px - 7.0}px; width: {px0 - 4.0}px; text-align: right;", "{t.label}" }
                    }
                    for (i, t) in l.x_ticks.iter().enumerate() {
                        // The last label ends at the plot edge instead of being cut by it.
                        if i + 1 == l.x_ticks.len() && i > 0 {
                            span { class: "chart-tick", key: "x{i}", style: "left: {(t.px - 80.0).min(w - 84.0)}px; top: {ph - 13.0}px; width: 80px; text-align: right;", "{t.label}" }
                        } else {
                            span { class: "chart-tick", key: "x{i}", style: "left: {t.px - 40.0}px; top: {ph - 13.0}px; width: 80px; text-align: center;", "{t.label}" }
                        }
                    }
                    if let Some(c) = active.and_then(|i| l.hover.get(i)) {
                        div { class: "chart-cursor", style: "left: {c.cx}px; top: 0px; height: {ph}px;" }
                    }
                    for (i, c) in l.hover.iter().enumerate() {
                        div {
                            class: "chart-hover-col",
                            key: "{i}",
                            style: "left: {c.x0}px; width: {(c.x1 - c.x0).max(1.0)}px; height: {ph}px;",
                            onmouseenter: move |_| hover.set(Some(i)),
                            onmousemove: move |_| hover.set(Some(i)),
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn ChartsOverlay(ui: ChartsUi, charts: Vec<Chart>, w: f32, theme: Theme) -> Element {
    let sel = ui.sel.min(charts.len().saturating_sub(1));
    let bw = big_w(w);
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card cap-card", style: "width: {(w - 120.0).min(1100.0)}px;",
                div { class: "setup-head",
                    div { class: "setup-head-line", span { class: "setup-kicker", "Charts" } }
                }
                div { class: "charts-body",
                    div { class: "charts-list", style: "width: {LIST_W}px;",
                        for (i, c) in charts.iter().enumerate() {
                            div { class: if i == sel { "hub-row cur" } else { "hub-row" }, key: "{c.key}",
                                span { class: "hub-name", "{c.title}" }
                            }
                        }
                    }
                    if let Some(c) = charts.get(sel).cloned() {
                        ChartView { key: "{c.key}", chart: c, w: bw, h: BIG_H, theme, cursor: ui.cursor }
                    }
                }
                div { class: "setup-foot",
                    span { class: "setup-note", "j/k chart · h/l or ←/→ value · Home/End · Esc close" }
                }
            }
        }
    }
}

/// A chart without title, axes or hover: the shape only (`Kind::Spark`).
#[component]
pub(crate) fn Spark(chart: Chart, w: f32, h: f32, theme: Theme) -> Element {
    let l = chart::cached(&chart, w, h, theme);
    let vb = format!("0 0 {w} {h}");
    rsx! {
        div { class: "vt-spark", style: "width: {w}px; height: {h}px;",
            if !l.empty {
                svg { width: "{w}", height: "{h}", view_box: "{vb}",
                    for (i, p) in l.paths.iter().enumerate() {
                        path { key: "{i}", d: "{p.d}", stroke: "{p.stroke}", fill: "{p.fill}", stroke_width: "{p.width}", opacity: "{p.opacity}" }
                    }
                }
            }
        }
    }
}
