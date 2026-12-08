//! The blocks of a stage pane (stage-spec §4.4, §6.1, §6.2): one `HostedBlock` component
//! matching on the `Block` enum. Mapping only: every word comes from `PaneVm`.
use super::stage::chip_el;
use crate::{
    KeyChord,
    brief::Load,
    stage::{AnswerKey, pane::Block},
};
use dioxus::prelude::*;

fn option_chord(k: Option<AnswerKey>) -> Option<KeyChord> {
    Some(KeyChord::plain(&match k? {
        AnswerKey::Yes => "y".to_string(),
        AnswerKey::No => "n".to_string(),
        AnswerKey::Option(n) => n.to_string(),
    }))
}

fn lines(v: &[String]) -> Element {
    rsx! { for (i , l) in v.iter().enumerate() { div { key: "{i}", class: "stage-line-t", "{l}" } } }
}

/// A block of the pane body. `onchip` presses a key (an option, a reason card key); it is
/// an option press is the key it names.
#[component]
pub fn HostedBlock(b: Block, onchip: EventHandler<KeyChord>) -> Element {
    let press = move |c: Option<KeyChord>| {
        if let Some(c) = c {
            onchip.call(c);
        }
    };
    match b {
        Block::Decision(d) => rsx! {
            div { class: "stage-dec", role: "group", aria_label: "decision",
                div { class: "stage-cap", "{d.head} · asked {d.asked}" }
                for (i , q) in d.question.iter().enumerate() {
                    div { key: "{i}", class: "stage-qn", "{q}" }
                }
                if let Some(c) = d.question_cut.as_ref() { div { class: "stage-dim", "{c}" } }
                div { role: "listbox", aria_label: "options", class: "stage-opts",
                    for (i , o) in d.options.iter().enumerate() {
                        div {
                            key: "{i}",
                            class: if o.selected { "stage-opt sel click" } else { "stage-opt click" },
                            role: "option",
                            aria_selected: "{o.selected}",
                            onclick: {
                                let ch = option_chord(o.key);
                                move |_| press(ch.clone())
                            },
                            if !o.cap.is_empty() { b { "{o.cap}" } }
                            span { "{o.label}" }
                        }
                    }
                }
                if let Some(m) = d.more.as_ref() { div { class: "stage-dim", "{m}" } }
                div { class: "stage-will", role: "status", "{d.status_text}" }
            }
        },
        Block::Reason(r) => rsx! {
            div { class: "stage-dec warn", role: "group", aria_label: "why it is stuck",
                div { class: "stage-cap", "STUCK" }
                div { class: "stage-qn", "{r.reason}" }
                {lines(&r.evidence)}
                if !r.keys.is_empty() {
                    div { class: "stage-hints",
                        for c in r.keys.iter() { {chip_el(c, onchip)} }
                    }
                }
            }
        },
        Block::Handled(h) => rsx! {
            div { class: "stage-dec okc", role: "group", aria_label: "handled",
                div { class: "stage-cap", "{h.head} · {h.age}" }
                if let Some(s) = h.sent.as_ref() { div { "{s}" } }
            }
        },
        Block::Recap(v) => rsx! {
            div { class: "stage-blk", role: "group", aria_label: "what it did",
                div { class: "stage-cap", "what it did" }
                {lines(&v)}
            }
        },
        Block::Changed {
            rows,
            total,
            add,
            del,
            load,
            ..
        } => rsx! {
            div { class: "stage-blk", role: "group", aria_label: "changed files",
                div { class: "stage-cap", "changed · {total} files +{add} −{del}" }
                match load {
                    Load::Loading => rsx! { div { class: "stage-dim", "loading…" } },
                    Load::Failed(c) => rsx! { div { class: "stage-warn", "{c}" } },
                    Load::Idle => rsx! {
                        for r in rows.iter() {
                            div { key: "{r.0}", class: "stage-tr",
                                span { class: "stage-path", "{r.0}" }
                                span { class: "stage-add", "+{r.1}" }
                                span { class: "stage-del", "−{r.2}" }
                            }
                        }
                    },
                }
            }
        },
        Block::Terminal(v) => rsx! {
            div { class: "stage-term", role: "log", aria_label: "terminal",
                for (i , l) in v.iter().enumerate() { div { key: "{i}", class: "stage-tl", "{l}" } }
            }
        },
        Block::Facts { rows, page, pages } => rsx! {
            div { class: "stage-blk", role: "group", aria_label: "facts",
                for r in rows.iter() {
                    div { key: "{r.0}", class: "stage-kv",
                        span { class: "k", "{r.0}" }
                        span { "{r.1}" }
                    }
                }
                if pages > 1 { div { class: "stage-dim", "page {page + 1} of {pages}" } }
            }
        },
        Block::UpNext(rows) => rsx! {
            div { class: "stage-blk", role: "group", aria_label: "up next",
                div { class: "stage-cap", "up next" }
                for (i , r) in rows.iter().enumerate() {
                    div { key: "{i}", class: "stage-tr",
                        span { class: "stage-kind", "{r.tag}" }
                        span { class: "stage-path", "{r.title}" }
                        span { class: "stage-dim", "{r.wait}" }
                    }
                }
            }
        },
    }
}
