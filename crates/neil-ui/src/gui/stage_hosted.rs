//! The blocks of a stage pane (stage-spec §4.4, §6.1, §6.2): one `HostedBlock` component
//! matching on the `Block` enum. Mapping only: every word comes from `PaneVm`.
use super::{
    stage::chip_el,
    stage_watched::{WatchedBlock, head_row},
};
use crate::{
    KeyChord,
    brief::Load,
    stage::{
        AnswerKey,
        pane::{Block, LiveTerm},
    },
};
use dioxus::prelude::*;

fn option_chord(k: Option<AnswerKey>) -> Option<KeyChord> {
    Some(KeyChord::plain(&match k? {
        AnswerKey::Yes => "y".to_string(),
        AnswerKey::No => "n".to_string(),
        AnswerKey::Option(n) => n.to_string(),
    }))
}

/// A diff fact: `+612 −238 · 14 files`, the counts in the colours of Changed.
fn diff(v: &str) -> Element {
    rsx! {
        for (i , w) in v.split(' ').enumerate() {
            span {
                key: "{i}",
                class: if w.starts_with('+') { "stage-add" } else if w.starts_with('−') { "stage-del" } else { "" },
                "{w} "
            }
        }
    }
}

fn lines(v: &[String]) -> Element {
    rsx! { for (i , l) in v.iter().enumerate() { div { key: "{i}", class: "stage-line-t", "{l}" } } }
}

/// The session's terminal in the pane (§8, §8.1): the classic terminal component with the
/// session's one grid. `live`: the pane in focus, drawn from the snapshot the window's
/// loop read last (`StageHandlers::term`, the same one classic draws); a click asks for
/// the keyboard (`Click::Terminal`) and the tab row presses the tab's chord. Not `live`:
/// a pane out of the focus, drawn from the snapshot the loop keeps for its session
/// (`StageHandlers::snaps`, at most one read a second); read-only, a click does nothing
/// here (I11). Only this component reads the snapshots.
#[component]
fn StageTerm(t: LiveTerm, live: bool, onchip: EventHandler<KeyChord>) -> Element {
    crate::perf::count(2);
    let h = try_use_context::<super::app::StageHandlers>();
    // (snapshot, search marks): the search marks its matches on it (B53), as classic
    // marked the match row.
    let view = h.and_then(|h| {
        if live {
            let snap = h.term.read();
            crate::model::snap_for(snap.as_ref(), Some(&t.id)).map(|s| {
                let marks = t.hits.as_ref().map(|hits| {
                    let m =
                        crate::search::marks(&hits.query, &hits.matches, hits.hit, s.back, &s.text);
                    super::term_paint::RowMarks {
                        current: m.current,
                        others: m.others,
                        query: hits.query.clone(),
                    }
                });
                (s.clone(), marks)
            })
        } else {
            h.snaps.read().term(&t.id).map(|s| (s.clone(), None))
        }
    });
    let click = move || {
        if let Some(h) = h.filter(|_| live) {
            h.click.call(crate::stage::Click::Terminal);
        }
    };
    rsx! {
        div {
            class: if live { "stage-live" } else { "stage-live snap" },
            role: "group",
            aria_label: if live { "terminal" } else { "terminal snapshot" },
            div { class: "stage-tabs", role: "tablist",
                for tab in t.tabs.iter() {
                    span {
                        key: "{tab.label}",
                        class: if tab.shown { "stage-tab on" } else if tab.chord.is_some() { "stage-tab click" } else { "stage-tab" },
                        role: "tab",
                        aria_selected: "{tab.shown}",
                        onclick: {
                            let ch = tab.chord.clone();
                            move |_| if let Some(c) = ch.clone() { onchip.call(c) }
                        },
                        "{tab.label}"
                    }
                }
            }
            if let Some(e) = t.ended.as_ref() { div { class: "stage-ended", role: "status", "{e}" } }
            if let Some(w) = t.scrolled.as_ref() { div { class: "stage-dim", role: "status", "{w}" } }
            if let Some(f) = t.find.as_ref() { div { class: "stage-fld", role: "search", aria_label: "find in the terminal history", "{f}" } }
            if let Some(rows) = t.history.as_ref() {
                div { class: "stage-term flat", role: "log", aria_label: "history",
                    if rows.is_empty() { div { class: "stage-dim", "No commands yet." } }
                    for (i , l) in rows.iter().enumerate() { div { key: "{i}", class: "stage-tl", "{l}" } }
                }
            } else if let Some((snap, marks)) = view {
                super::terminal::Terminal { snap, marks, focused: live && t.focused, onfocus: move |_| click() }
            } else {
                div { class: "stage-term flat", role: "log", onclick: move |_| click(),
                    for (i , l) in t.lines.iter().enumerate() { div { key: "{i}", class: "stage-tl", "{l}" } }
                }
            }
        }
    }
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
                if d.asked.is_empty() {
                    div { class: "stage-cap", "{d.head}" }
                } else {
                    div { class: "stage-cap", "{d.head} · {d.asked}" }
                }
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
                div { class: if d.status.red() { "stage-will red" } else { "stage-will" }, role: "status", "{d.status_text}" }
                if !d.status_keys.is_empty() {
                    div { class: "stage-hints",
                        for c in d.status_keys.iter() { {chip_el(c, onchip)} }
                    }
                }
            }
        },
        Block::Reason(r) => rsx! {
            div {
                class: if r.ask { "stage-dec" } else { "stage-dec warn" },
                role: "group",
                aria_label: if r.ask { "it waits for you" } else { "why it is stuck" },
                div { class: "stage-cap", if r.ask { "WAITS FOR YOU" } else { "STUCK" } }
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
            head,
            row_px,
            fills,
            ..
        } => rsx! {
            div { class: if head.is_empty() { "stage-blk" } else if fills { "stage-blk w fill" } else { "stage-blk w" }, role: "group", aria_label: "changed files",
                if head.is_empty() {
                    div { class: "stage-cap", "changed · {total} files +{add} −{del}" }
                } else {
                    {head_row("Changed", &head)}
                }
                match load {
                    Load::Loading => rsx! { div { class: "stage-dim", "loading…" } },
                    Load::Failed(c) => rsx! { div { class: "stage-warn", "{c}" } },
                    Load::Idle => rsx! {
                        for r in rows.iter() {
                            div {
                                key: "{r.0}",
                                class: "stage-tr",
                                style: if row_px > 0 { format!("height: {row_px}px;") } else { String::new() },
                                span { class: "stage-path", "{r.0}" }
                                span { class: "stage-add", "+{r.1}" }
                                if r.2 > 0 { span { class: "stage-del", "−{r.2}" } }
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
        Block::Live(t) => rsx! { StageTerm { t, live: true, onchip } },
        Block::Snapshot(t) => rsx! { StageTerm { t, live: false, onchip } },
        Block::Facts {
            rows,
            page,
            pages,
            head,
            note,
            ..
        } => rsx! {
            div { class: if head.is_empty() { "stage-blk" } else { "stage-blk w" }, role: "group", aria_label: "facts",
                if !head.is_empty() { {head_row("Facts", &head)} }
                for (i , r) in rows.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 && !head.is_empty() { "stage-kv first" } else { "stage-kv" },
                        span { class: "k", "{r.0}" }
                        if r.0 == "Diff" {
                            span { {diff(&r.1)} }
                        } else if r.1.contains('\n') {
                            // The watch pane wraps a value itself (it knows the room).
                            span { class: "stage-path lines",
                                for (n , l) in r.1.split('\n').enumerate() {
                                    div { key: "{n}", "{l}" }
                                }
                            }
                        } else {
                            span { class: "stage-path", "{r.1}" }
                        }
                    }
                }
                if let Some(n) = note { div { class: "stage-dim wrap pad", "{n}" } }
                if pages > 1 { div { class: "stage-dim", "page {page + 1} of {pages}" } }
            }
        },
        Block::UpNext(rows) => rsx! {
            div { class: if rows.iter().any(|r| !r.detail.is_empty()) { "stage-blk w" } else { "stage-blk" }, role: "group", aria_label: "up next",
                if rows.iter().any(|r| !r.detail.is_empty()) {
                    {head_row("Up next", crate::stage::cloud_pane::UP_NEXT_NOTE)}
                } else {
                    div { class: "stage-cap", "up next" }
                }
                for (i , r) in rows.iter().enumerate() {
                    if r.detail.is_empty() {
                        div { key: "{i}", class: "stage-tr",
                            span { class: "stage-kind", "{r.tag}" }
                            span { class: "stage-path", "{r.title}" }
                            span { class: "stage-dim", "{r.wait}" }
                        }
                    } else {
                        div { key: "{i}", class: if i == 0 { "stage-un first" } else { "stage-un" },
                            span { class: "stage-kind",
                                if let Some(m) = r.mark { span { class: super::stage::mark_class(m) } }
                                "{r.tag}"
                            }
                            span { class: "stage-unt",
                                span { class: "stage-path", "{r.title}" }
                                span { class: "stage-dim", "{r.detail}" }
                            }
                        }
                    }
                }
            }
        },
        // Blocks of a watched pane (§7.2): `WatchedBlock` draws them.
        Block::Activity(_)
        | Block::Checks(_)
        | Block::Commits(_)
        | Block::Said(_)
        | Block::Away(_)
        | Block::Aside(_)
        | Block::NoLink(_)
        | Block::Stuck(_)
        | Block::NoPr(_)
        | Block::StateToday(_)
        | Block::TypeInto(_) => rsx! { WatchedBlock { b, onchip } },
    }
}
