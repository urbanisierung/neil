use crate::Action;
use crate::info::{DASH, InfoField, SessionInfo};
use dioxus::prelude::*;

#[component]
fn Field(f: InfoField) -> Element {
    let unknown = f.value.is_none();
    rsx! {
        div { class: "kv",
            span { class: "kv-k", "{f.label}" }
            span { class: if unknown { "kv-v info-na" } else { "kv-v" },
                "{f.shown()}"
                if unknown && !f.why.is_empty() { span { class: "info-why", " · {f.why}" } }
            }
        }
    }
}

/// A list behind a `Name (n) ▸` toggle.
#[component]
fn Expand(label: String, items: Vec<String>) -> Element {
    let mut open = use_signal(|| false);
    let n = items.len();
    let arrow = if open() { "▾" } else { "▸" };
    rsx! {
        div { class: "info-exp link", onclick: move |_| open.toggle(), "{label} ({n}) {arrow}" }
        if open() {
            for (i, it) in items.into_iter().enumerate() {
                div { class: "info-item", key: "{i}", "{it}" }
            }
        }
    }
}

/// The session info panel (in place of the inspector while it is on).
#[component]
pub fn InfoPane(
    info: Option<SessionInfo>,
    close_key: Option<String>,
    onaction: EventHandler<Action>,
) -> Element {
    let head = rsx! {
        div { class: "section-label info-head",
            span { "Session info" }
            span { class: "info-close link", onclick: move |_| onaction.call(Action::ToggleInfo),
                if let Some(k) = close_key.clone() { span { class: "kbd", "{k}" } }
                "close"
            }
        }
    };
    let Some(i) = info else {
        return rsx! { {head} div { class: "muted", "Select a session to see its environment, context and pull request." } };
    };
    let c = i.context.clone();
    let pct = c.pct_used.map_or(DASH.to_string(), |p| {
        let t = if c.is_estimate { "~" } else { "" };
        format!("{t}{p}% used")
    });
    rsx! {
        {head}
        div { class: "section-label", "Environment" }
        div { class: "card",
            for f in i.environment.clone() { Field { key: "{f.label}", f } }
        }
        div { class: "section-label", "Context" }
        div { class: "card",
            div { class: "info-ctx-head",
                span { class: "info-pct", "{pct}" }
                if let Some(t) = c.totals.clone() { span { class: "muted", "{t}" } }
            }
            if !c.rows.is_empty() {
                div { class: "info-bar",
                    for r in c.rows.iter().filter(|r| r.width > 0.0) {
                        span { class: "info-seg sw-{r.key}", key: "{r.label}", style: "width: {r.width}%" }
                    }
                }
                for r in c.rows.clone() {
                    div { class: "info-row", key: "{r.label}",
                        span { class: "info-sw sw-{r.key}" }
                        span { class: "info-lbl", "{r.label}" }
                        span { class: "info-num", "{r.tokens}" }
                        span { class: "info-num info-p", "{r.pct}" }
                    }
                }
            } else if let Some(p) = c.pct_used {
                div { class: "info-bar", span { class: "info-seg sw-msg", style: "width: {p}%" } }
            }
            if !c.mcp_tools.is_empty() { Expand { label: "MCP tools", items: c.mcp_tools.clone() } }
            if !c.memory_files.is_empty() { Expand { label: "Memory files", items: c.memory_files.clone() } }
            div { class: "info-src", "{c.source}" }
        }
        div { class: "section-label", "Connectors" }
        div { class: "card", Field { f: i.connectors.clone() } }
        div { class: "section-label", "Changes" }
        if let Some(p) = i.pr.clone() {
            div { class: "card",
                div { class: "pr-head link",
                    onclick: {
                        let (repo, n) = (p.repo.clone(), p.number);
                        move |_| onaction.call(Action::OpenPrNum(repo.clone(), n))
                    },
                    span { class: "pr-num", "#{p.number}" }
                    span { class: "info-title", {p.title.clone().unwrap_or_else(|| DASH.into())} }
                }
                div { class: "info-diff",
                    span { class: "info-add", {p.additions.map_or(format!("+{DASH}"), |a| format!("+{a}"))} }
                    span { class: "info-del", {p.deletions.map_or(format!("−{DASH}"), |d| format!("−{d}"))} }
                    span { class: "tag ind ind-{p.ci_tone.class()}",
                        span { class: "ind-dot" }
                        {p.ci.clone().unwrap_or_else(|| format!("CI {DASH}"))}
                    }
                }
                if p.more > 0 { div { class: "muted", "+{p.more} more linked" } }
            }
        } else {
            div { class: "muted", "No pull request linked to this session yet." }
        }
    }
}
