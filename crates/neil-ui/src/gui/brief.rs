//! Brief v1 (round 3 §3.3): header, verdict or QUESTION card, action row, blocks. Draws
//! [`crate::brief::BriefView`] only; every button is an existing action.
use super::widgets::Dot;
use crate::{
    Action,
    brief::{Block, BriefView, Checks, Question},
    view::Choice,
};
use dioxus::prelude::*;

#[component]
pub fn BriefPane(
    b: BriefView,
    /// Under 1100 px: the inspector's facts in one line (D20).
    context: Option<String>,
    onaction: EventHandler<Action>,
) -> Element {
    let h = b.header.clone();
    rsx! {
        div { class: "header brief-head",
            Dot { light: h.light }
            span { class: "header-title", "{h.title}" }
            span { class: "tag {h.chip_tone}", "{h.chip}" }
            span { class: "spacer" }
            span { class: "meta brief-meta", "{h.meta}" }
        }
        if let Some(c) = context {
            div { class: "brief-context", "{c}" }
        }
        div { class: "brief",
            if let Some(v) = b.verdict.clone() {
                div { class: "brief-verdict", "{v}" }
            }
            if let Some(q) = b.question.clone() {
                QuestionCard { q, onaction }
            }
            if !b.actions.is_empty() {
                div { class: "decision-actions brief-actions",
                    for c in b.actions.clone().into_iter() {
                        ActionBtn { key: "{c.keys}{c.label}", c, onaction }
                    }
                }
            }
            for (i, group) in pair_lists(b.blocks.clone()).into_iter().enumerate() {
                if group.len() > 1 || matches!(group[0], Block::ListsLoading { .. }) {
                    div { class: "brief-pair", key: "{i}",
                        for (j, blk) in group.into_iter().enumerate() { BlockView { key: "{j}", blk } }
                    }
                } else {
                    for blk in group.into_iter() { BlockView { key: "{i}", blk } }
                }
            }
        }
    }
}

/// COMMITS and FILES next to each other form one pair: side by side in the wide class (D9).
fn pair_lists(blocks: Vec<Block>) -> Vec<Vec<Block>> {
    let list = |b: &Block| matches!(b, Block::Commits { .. } | Block::Files { .. });
    let mut out: Vec<Vec<Block>> = vec![];
    for b in blocks {
        match out.last_mut() {
            Some(g) if g.len() == 1 && list(&g[0]) && list(&b) => g.push(b),
            _ => out.push(vec![b]),
        }
    }
    out
}

#[component]
fn ActionBtn(c: Choice, onaction: EventHandler<Action>) -> Element {
    rsx! {
        span {
            class: if c.primary { "btn primary" } else { "btn" },
            onclick: move |_| onaction.call(c.action.clone()),
            if !c.keys.is_empty() { span { class: "kbd", "{c.keys}" } }
            span { class: "btn-label", "{c.label}" }
        }
    }
}

#[component]
fn QuestionCard(q: Question, onaction: EventHandler<Action>) -> Element {
    rsx! {
        div { class: "brief-card brief-question",
            div { class: "brief-kicker", "Question" }
            div { class: "brief-q", "{q.text}" }
            for o in q.options.clone().into_iter() {
                div {
                    class: if o.picked { "brief-opt picked" } else if q.channel { "brief-opt click" } else { "brief-opt" },
                    key: "{o.n}",
                    onclick: {
                        let (n, ch) = (o.n, q.channel);
                        move |_| if ch { onaction.call(Action::AnswerOption(n)) }
                    },
                    span { class: "kbd", "{o.n}" }
                    span { class: "brief-opt-label", "{o.label}" }
                    if o.picked { span { class: "brief-opt-note", "selected · not sent" } }
                }
            }
            if q.typed {
                div {
                    class: "brief-opt click",
                    onclick: move |_| onaction.call(Action::LineInput),
                    span { class: "kbd", "i" }
                    span { class: "brief-opt-label muted", "Type another answer…" }
                }
            }
            if !q.channel {
                div { class: "brief-note", "Neil cannot send an answer to this session." }
            }
        }
    }
}

#[component]
fn ChecksView(c: Checks) -> Element {
    let passed = if c.passed.is_empty() {
        (c.passed_count > 0).then(|| format!("{} passed", c.passed_count))
    } else {
        Some(format!(
            "{} passed: {}",
            c.passed.len(),
            c.passed.join(", ")
        ))
    };
    rsx! {
        div { class: if c.failed.is_some() { "brief-card brief-warn" } else { "brief-card" },
            div { class: "brief-kicker", "Checks" }
            if let Some(f) = c.failed.clone() {
                div { class: "brief-row",
                    span { class: "mark-sq red" }
                    span { class: "brief-strong", "{f}" }
                    span { class: "spacer" }
                    span { class: "muted", "failed" }
                }
                if !c.lines.is_empty() {
                    div { class: "brief-log",
                        for (i, l) in c.lines.clone().into_iter().enumerate() {
                            div { key: "{i}", class: if i == 0 { "brief-log-err" } else { "" }, "{l}" }
                        }
                    }
                }
                for m in c.more_failed.clone().into_iter() {
                    div { class: "brief-row", key: "{m}",
                        span { class: "mark-sq red" }
                        span { "{m}" }
                    }
                }
            }
            if let Some(p) = passed {
                div { class: "brief-row",
                    span { class: "mark-sq green" }
                    span { class: "muted", "{p}" }
                }
            }
        }
    }
}

#[component]
fn BlockView(blk: Block) -> Element {
    match blk {
        Block::Recap(lines) => rsx! {
            div { class: "brief-card",
                div { class: "brief-kicker", "Recap" }
                for (i, l) in lines.into_iter().enumerate() { div { key: "{i}", class: "brief-line", "{l}" } }
            }
        },
        Block::Commits { rows, total } => {
            let more = (total as usize).saturating_sub(rows.len());
            rsx! {
                div { class: "brief-card",
                    div { class: "brief-kicker", "Commits · {total}" }
                    for (i, (age, subject, sha)) in rows.into_iter().enumerate() {
                        div { class: "brief-row", key: "{i}",
                            span { class: "brief-age", "{age}" }
                            span { class: "brief-text", "{subject}" }
                            span { class: "brief-sha", "{sha}" }
                        }
                    }
                    if more > 0 { div { class: "brief-row muted", "{more} more" } }
                }
            }
        }
        Block::Files {
            rows,
            total,
            add,
            del,
        } => {
            let more = (total as usize).saturating_sub(rows.len());
            rsx! {
                div { class: "brief-card",
                    div { class: "brief-kicker", "Files · {total} changed" }
                    for (path, a, d) in rows.into_iter() {
                        div { class: "brief-row", key: "{path}",
                            span { class: "brief-text brief-path", "{path}" }
                            span { class: "brief-add", "+{a}" }
                            span { class: "brief-del", "−{d}" }
                        }
                    }
                    if more > 0 { div { class: "brief-row muted", "{more} more" } }
                    div { class: "brief-row muted",
                        span { class: "brief-text", "total" }
                        span { class: "brief-add", "+{add}" }
                        span { class: "brief-del", "−{del}" }
                    }
                }
            }
        }
        Block::Checks(c) => rsx! { ChecksView { c } },
        Block::ListsLoading { commits, files } => rsx! {
            if commits > 0 {
                div { class: "brief-card",
                    div { class: "brief-kicker", "Commits" }
                    for i in 0..commits { div { class: "brief-row", key: "{i}", span { class: "skel" } } }
                }
            }
            if files > 0 {
                div { class: "brief-card",
                    div { class: "brief-kicker", "Files" }
                    for i in 0..files { div { class: "brief-row", key: "{i}", span { class: "skel" } } }
                }
            }
        },
        Block::ListsFailed(cause) => rsx! {
            div { class: "brief-card brief-warn",
                div { class: "brief-kicker", "Commits and files" }
                div { class: "brief-row",
                    span { class: "mark-sq yellow" }
                    span { class: "brief-text", "Could not load: {cause}" }
                }
                div { class: "brief-row muted", "Neil tries again in 30 s, or when the branch moves." }
            }
        },
        Block::FixCiSends(t) => rsx! {
            div { class: "brief-card",
                div { class: "brief-kicker", "Fix CI sends" }
                div { class: "brief-line", "{t}" }
            }
        },
        Block::BeforeItAsked(items) => rsx! {
            div { class: "brief-card",
                div { class: "brief-kicker", "Before it asked" }
                for (i, t) in items.into_iter().enumerate() {
                    div { class: "brief-row", key: "{i}",
                        span { class: "brief-age", "{t.ago}" }
                        span { class: "brief-text", "{t.label}" }
                    }
                }
            }
        },
        Block::Scrollback(lines) => rsx! {
            div { class: "brief-card",
                div { class: "brief-kicker", "Scrollback" }
                div { class: "brief-log",
                    for (i, l) in lines.into_iter().enumerate() { div { key: "{i}", "{l}" } }
                }
            }
        },
    }
}
