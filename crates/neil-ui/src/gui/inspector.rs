use super::widgets::Dot;
use crate::view::{InspBlock as B, InspPage};
use crate::{Action, Choice, PrCard, TimelineItem, WhyView};
use dioxus::prelude::*;

#[component]
pub fn InspectorPane(
    details: Vec<(String, String)>,
    attention: Vec<String>,
    actions: Vec<Choice>,
    why: Option<WhyView>,
    prs: Vec<PrCard>,
    /// Browser-check results (`narro::cards`), newest first.
    checks: Vec<crate::narro::NarroCard>,
    /// Workflow results of this session (`updates::session_cards`), newest first.
    results: Vec<crate::updates::ResultCard>,
    /// Artifacts of this session (`artifacts::session_rows`), newest first.
    artifacts: Vec<crate::artifacts::SessionRow>,
    /// Key that opens the first pull request in the browser.
    open_key: Option<String>,
    timeline: Vec<TimelineItem>,
    selected: bool,
    /// Which blocks fit (`view::inspector_page`); the rest is behind the "more" markers.
    page: InspPage,
    /// Keys that page the inspector (up, down).
    page_keys: (Option<String>, Option<String>),
    /// A cloud session that asks the user to run something locally (always on top).
    local: Option<crate::view::LocalCard>,
    /// Activity strip, context bar and tokens sparkline (first block).
    vitals: Option<crate::vitals::VitalsView>,
    theme: crate::chart::Theme,
    onaction: EventHandler<Action>,
) -> Element {
    if !selected {
        return rsx! {
            div { class: "section-label", "Inspector" }
            div { class: "muted", "Session details, pull requests and the event timeline appear here." }
        };
    }
    let p = page;
    let n_eval = why.as_ref().map_or(0, |w| w.considered.len());
    rsx! {
        if p.above > 0 {
            div { class: "more more-insp", onclick: move |_| onaction.call(Action::InspScroll(-crate::keymap::INSP_PAGE)),
                "↑ {p.above} more"
                if let Some(k) = page_keys.0.clone() { span { class: "kbd", "{k}" } }
            }
        }
        if let Some(c) = local {
            LocalRequestCard { c, onaction }
        }
        if let (true, Some(v)) = (p.has(B::Vitals), vitals) {
            VitalsCard { v, theme }
        }
        if p.has(B::Session) {
        div { class: "section-label", "Session" }
        div { class: "card",
            for (k, v) in details {
                div { class: "kv", key: "{k}",
                    span { class: "kv-k", "{k}" }
                    span { class: "kv-v", "{v}" }
                }
            }
            if !attention.is_empty() {
                div { class: "kv",
                    span { class: "kv-k", "Attention" }
                    div { class: "tags",
                        for a in attention { span { class: "tag tag-red", key: "{a}", "{a}" } }
                    }
                }
            }
            if !actions.is_empty() {
                div { class: "acts",
                    for c in actions {
                        span {
                            class: if c.primary { "act on" } else { "act" },
                            key: "{c.label}",
                            onclick: move |_| onaction.call(c.action.clone()),
                            if !c.keys.is_empty() { span { class: "kbd", "{c.keys}" } }
                            span { "{c.label}" }
                        }
                    }
                }
            }
        }
        }
        if let Some(w) = why {
            if p.has(B::WhyNone) || p.has(B::WhyTrace(0)) {
                div { class: "section-label", "Why this state" }
            }
            div { class: "card",
                if w.trace.is_empty() && p.has(B::WhyNone) { div { class: "muted", "No state change recorded yet." } }
                for (i, l) in w.trace.into_iter().enumerate().filter(|(i, _)| p.has(B::WhyTrace(*i))) {
                    div { class: "why", key: "t{i}",
                        div { class: "why-line",
                            span { class: "why-step", "{l.label}" }
                            span { class: "why-verdict", "{l.verdict}" }
                        }
                        span { class: "why-expr", "{l.expr}" }
                    }
                }
                if !w.considered.is_empty() {
                    if p.has(B::WhyEval(0)) { div { class: "why-head", "Rules checked on the last event" } }
                    for (i, l) in w.considered.into_iter().enumerate().filter(|(i, _)| p.has(B::WhyEval(*i))) {
                        div { class: "why why-eval", key: "c{i}",
                            div { class: "why-line",
                                span { class: "tl-dot tl-{l.tone.class()}" }
                                span { class: "why-step", "{l.label}" }
                                span { class: "why-verdict why-{l.tone.class()}", "{l.verdict}" }
                            }
                            span { class: "why-expr", "{l.expr}" }
                        }
                    }
                }
                if !w.queues.is_empty() && p.has(B::WhyEval(n_eval.saturating_sub(1))) {
                    div { class: "tags",
                        for q in w.queues { span { class: "tag", key: "{q}", "queue: {q}" } }
                    }
                }
            }
        }
        if p.has(B::PrNone) || p.has(B::Pr(0)) {
            div { class: "section-label", "Pull requests" }
        }
        if p.has(B::PrNone) {
            div { class: "muted", "No pull request tracked for this session yet." }
        }
        for (i, c) in prs.into_iter().enumerate().filter(|(i, _)| p.has(B::Pr(*i))) {
            div { class: "card", key: "{c.number}",
                div { class: "pr-head",
                    Dot { light: c.light }
                    span { class: "pr-num", "#{c.number}" }
                    span { class: "tag", "{c.stage}" }
                    span { class: "pr-age", "{c.updated} ago" }
                }
                if !c.steps.is_empty() {
                    div { class: "steps",
                        for s in c.steps.iter() {
                            div {
                                class: if s.current { "step cur" } else if s.done { "step done" } else { "step" },
                                key: "{s.name}",
                                span { class: "step-bar" }
                                span { class: "step-name", "{s.name}" }
                            }
                        }
                    }
                }
                if !c.problems.is_empty() || !c.indicators.is_empty() {
                    div { class: "tags",
                        for p in c.problems.iter() { span { class: "tag tag-red", key: "{p}", "{p}" } }
                        for n in c.indicators.iter().filter(|n| !c.problems.contains(&n.label)) {
                            span { class: "tag ind ind-{n.tone.class()}", key: "{n.label}",
                                span { class: "ind-dot" }
                                "{n.label}"
                            }
                        }
                    }
                }
                if !c.policy.is_empty() {
                    div { class: "tags",
                        for t in c.policy.iter() {
                            span { class: if t.allowed { "tag pol" } else { "tag pol pol-no" }, key: "{t.label}", "{t.label}" }
                        }
                    }
                }
                // Every card opens its own pull request (validated again in the reducer).
                div {
                    class: "pr-url link",
                    onclick: {
                        let (repo, number) = (c.repo.clone(), c.number);
                        move |_| onaction.call(Action::OpenPrNum(repo.clone(), number))
                    },
                    if i == 0 {
                        if let Some(k) = open_key.clone() { span { class: "kbd", "{k}" } }
                    }
                    span { class: "pr-url-text", "{c.url}" }
                }
            }
        }
        super::artifacts::ArtifactRows { rows: artifacts, page: p.clone(), onaction }
        if p.has(B::Narro(0)) {
            div { class: "section-label", "Browser checks" }
        }
        for (_, c) in checks.into_iter().enumerate().filter(|(i, _)| p.has(B::Narro(*i))) {
            div { class: "card narro", key: "{c.run}",
                div { class: "pr-head",
                    span { class: "tl-dot tl-{c.tone.class()}" }
                    span { class: "pr-num", "{c.kind}" }
                    span { class: "tag verdict verdict-{c.verdict}", "{c.verdict}" }
                    span { class: "pr-age", "{c.ago} ago" }
                }
                div { class: "narro-url", "{c.url}" }
                div { class: "narro-sum", "{c.summary}" }
                for (j, f) in c.findings.iter().enumerate() {
                    div { class: "why why-eval", key: "f{j}",
                        div { class: "why-line",
                            span { class: "tl-dot tl-{f.tone.class()}" }
                            span { class: "why-step", "{f.rule}" }
                        }
                        span { class: "why-expr", "{f.evidence}" }
                    }
                }
                if c.more > 0 { div { class: "muted narro-more", "+{c.more} more in the run's findings" } }
                if let Some(src) = c.thumb.clone() {
                    img { class: "thumb", src: "{src}", alt: "Screenshot of {c.url}" }
                }
            }
        }
        super::updates::ResultCards { cards: results, page: p.clone() }
        if p.has(B::TimelineNone) || p.has(B::Timeline(0)) {
            div { class: "section-label", "Timeline" }
        }
        if p.has(B::TimelineNone) {
            div { class: "muted", "No events recorded yet." }
        }
        div { class: "timeline",
            for (i, t) in timeline.into_iter().enumerate().filter(|(i, _)| p.has(B::Timeline(*i))) {
                div { class: "tl", key: "{i}",
                    span { class: "tl-dot tl-{t.tone.class()}" }
                    div { class: "tl-text",
                        span { class: "tl-label", "{t.label}" }
                        if !t.detail.is_empty() { span { class: "tl-detail", "{t.detail}" } }
                    }
                    span { class: "tl-ago", "{t.ago}" }
                }
            }
        }
        if p.below > 0 {
            div { class: "more more-insp", onclick: move |_| onaction.call(Action::InspScroll(crate::keymap::INSP_PAGE)),
                "↓ {p.below} more"
                if let Some(k) = page_keys.1.clone() { span { class: "kbd", "{k}" } }
            }
        }
    }
}

/// "Asks you to run locally" (roadmap-next 4.2 step 3): the question, the command as text,
/// and what can be done. Nothing runs from here: the command goes to a terminal's prompt line.
#[component]
pub fn LocalRequestCard(c: crate::view::LocalCard, onaction: EventHandler<Action>) -> Element {
    let how = if c.explicit {
        "asked explicitly"
    } else {
        "looks like a request (a guess)"
    };
    rsx! {
        div { class: "section-label", "Asks you to run locally" }
        div { class: "card local-req",
            if !c.question.is_empty() { div { class: "local-q", "{c.question}" } }
            pre { class: "cmd", "{c.command}" }
            div { class: "tags",
                span { class: "tag", "{how}" }
                if c.needs_person { span { class: "tag tag-red", "only you can type this (login / password)" } }
                if c.open { span { class: "tag ind ind-green", span { class: "ind-dot" } "local terminal open" } }
            }
            div { class: "acts",
                for a in c.actions {
                    span {
                        class: if a.primary { "act on" } else { "act" },
                        key: "{a.label}",
                        onclick: move |_| onaction.call(a.action.clone()),
                        if !a.keys.is_empty() { span { class: "kbd", "{a.keys}" } }
                        span { "{a.label}" }
                    }
                }
            }
            div { class: "muted local-note", "Neil never runs it: the command is put on the prompt line and you press Enter." }
        }
    }
}

/// Activity strip, context bar and tokens sparkline in one card. Plain flex segments with
/// percentage widths (cheap in Blitz); the sparkline is the chart primitive without axes.
#[component]
fn VitalsCard(v: crate::vitals::VitalsView, theme: crate::chart::Theme) -> Element {
    rsx! {
        div { class: "section-label", "Vitals" }
        div { class: "card vt-card",
            if let Some(a) = v.activity {
                div { class: "vt-head",
                    span { class: "vt-cap", "{a.caption}" }
                    span { class: "vt-sub", "{a.span}" }
                }
                div { class: "vt-strip",
                    for (i, s) in a.segs.iter().enumerate() {
                        div { class: "{s.kind.class()}", key: "{i}", style: "width: {s.pct}%;" }
                    }
                }
                div { class: "vt-legend",
                    for (k, l) in [(crate::vitals::Run::Working, "working"), (crate::vitals::Run::Waiting, "waiting for you"), (crate::vitals::Run::Idle, "idle")] {
                        span { class: "vt-key", key: "{l}",
                            span { class: "vt-swatch {k.class()}" }
                            "{l}"
                        }
                    }
                }
            }
            if let Some(c) = v.context {
                div { class: "vt-head",
                    span { class: "vt-cap", "Context" }
                    span { class: "vt-sub", "{c.label}" }
                }
                div { class: "vt-bar",
                    div { class: "vt-fill {c.level.class()}", style: "width: {c.percent}%;" }
                }
            }
            if let Some(t) = v.tokens {
                div { class: "vt-head",
                    span { class: "vt-cap", "Tokens, 24 h" }
                    span { class: "vt-sub", "{t.total} (excl. cache reads)" }
                }
                super::chart::Spark { chart: t.chart, w: 260.0, h: 28.0, theme }
            }
        }
    }
}
