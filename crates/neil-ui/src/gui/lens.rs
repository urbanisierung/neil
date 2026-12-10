//! The lens frame (docs/design/redesign/stage-spec.md §9.1, §9.3, §9.4, §9.7): head, the
//! page in columns, the peek or the foot, the action row, the lock bar, the archive
//! confirm. Mapping only: every word, row, key and fact comes from
//! [`crate::stage::lens::LensVm`]. The target is `mockups/lens-r1` (12, 26, 63, 64).
//!
//! One `LensPane` component for every lens (PLAN.md rule 4): the head, the column page,
//! the peek and the foot are branches of it; one `LensLine` is every kind of row (an enum
//! of [`RowKind`] inside), one `Peek` is every peek (hosted, watched, ended, table). It
//! draws the page the model made (`LensVm.columns`), never the list; nothing here runs per
//! frame. Parts of the head are dropped by [`LensHead::drops`] from the width the page
//! has (columns and peek), in the order of [`crate::stage::lens::HEAD_DROP`].
//!
//! Node budget (§9.3, 1,500 at 2 × 40 lines with a peek; the static render of the mockup
//! has 1,405): a session row is 6 nodes (row, mark, title and its text, end cell and its
//! text), a title row about 16, a needs-you row 11 for its two lines. The check box is
//! drawn on a fold line that `Space` can mark and on a marked row only (mockup 12), the
//! unread dot and the parts a row does not have are not drawn.
//!
//! The pane frame (phase 7) renders it for an `ObjectRef::Lens` pane, sets the page of
//! the lens from the pane size on a resize ([`crate::stage::lens::set_page`]), builds the
//! [`LensVm`] after a key or a board read, and feeds a [`LensEvent`] back as a stage key
//! or a click.
use crate::rail::Mark;
use crate::stage::lens::{
    HeadPart, LensHead, LensRowVm, LensVm, PeekFollow, PeekVm, Pointer, RowId, RowKind, row_aria,
    state_count_word,
};
use crate::stage::peek::{ChangedVm, ChecksVm, PeekActivity, PeekBlock, PeekKind, PeekTable};
use dioxus::prelude::*;
use std::{cell::RefCell, rc::Rc, time::Instant};

/// What the person did in the pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LensEvent {
    /// A click on a row or a fold line, with what the pointer did (§12.4). The model
    /// ([`crate::stage::Click::Lens`]) decides what it means.
    Row(RowId, Pointer),
    /// A click on a chip of the action row (or on the filter field: `/`): its first key,
    /// as the registry writes it.
    Key(String),
    /// A click on a state count of the head: its word goes into the filter or out of it
    /// ([`crate::stage::Click::FilterWord`]).
    Word(&'static str),
    /// A click on the "N hidden by profile scope" note of the head.
    Scope,
}

/// The class of a mark: one node, a different shape for each state (§15).
fn mark_class(m: Mark) -> &'static str {
    match m {
        Mark::Blocked => "lm m-blocked",
        Mark::Stuck => "lm m-stuck",
        Mark::Ready => "lm m-ready",
        Mark::Flowing => "lm m-flow",
        Mark::Rest => "lm m-rest",
    }
}

/// The peek follows the selection after 120 ms; the timer of one change of the selection
/// and the follow itself live in the pane, not in the model's state.
struct Follow {
    since: Instant,
    state: PeekFollow,
    armed: Option<Option<RowId>>,
}

#[component]
pub fn LensPane(vm: LensVm, onevent: EventHandler<LensEvent>) -> Element {
    // The follow: observed when the window draws a new model (a key, a board read), not
    // per frame. A wait of the follow is one one-shot timer that draws the pane again.
    let follow = use_hook(|| {
        Rc::new(RefCell::new(Follow {
            since: Instant::now(),
            state: PeekFollow::default(),
            armed: None,
        }))
    });
    let mut tick = use_signal(|| 0u32);
    let _ = tick();
    let (settled, wait) = {
        let mut f = follow.borrow_mut();
        let ms = i64::try_from(f.since.elapsed().as_millis()).unwrap_or(i64::MAX);
        let wait = f.state.observe(vm.selected.as_ref(), ms);
        let arm = wait.is_some() && f.armed.as_ref() != Some(&vm.selected);
        f.armed = wait.map(|_| vm.selected.clone());
        (f.state.settled().cloned(), wait.filter(|_| arm))
    };
    if let Some(ms) = wait {
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(ms.unsigned_abs() + 1)).await;
            tick += 1;
        });
    }
    let peek_on = vm.peek.is_some();
    let show = vm.peek.as_ref().filter(|p| p.id == settled);
    let h = &vm.head;
    // The room of the head: the columns and the peek. A list with no side peek is compact
    // (§9.3): the head keeps the field (160), the count, asks, stuck and the page.
    let compact = vm.peek_w == 0;
    let width = vm.columns.len() as u32 * vm.col_w + vm.peek_w;
    let drops = match vm.col_w {
        0 => 0,
        _ => h.drops(width as f32),
    };
    let keeps = |p: HeadPart| LensHead::keeps(p, drops) && !compact;
    let right = {
        let mut v: Vec<&str> = vec![];
        if keeps(HeadPart::Order) {
            v.push(&h.order);
        }
        if keeps(HeadPart::Rows) {
            v.push(&h.rows);
        }
        v.push(&h.page);
        v.retain(|s| !s.is_empty());
        v.join(" · ")
    };
    let ages = if keeps(HeadPart::Ages) {
        h.right.clone()
    } else {
        String::new()
    };
    let marked_note = (vm.marked > 0).then(|| format!("{} marked", vm.marked));
    let field_cls = format!(
        "lens-field{}{}",
        if h.field.accent || h.field.open {
            " acc"
        } else {
            ""
        },
        if compact { " compact" } else { "" }
    );
    rsx! {
        div { class: "lens",
            div { class: "lens-head",
                span { class: "lens-title", "{h.title}" }
                if h.field.key.is_empty() {
                    span { class: "lens-sum", "{h.summary}" }
                } else {
                    div {
                        class: "{field_cls}",
                        role: "textbox",
                        aria_label: "{h.field.label}",
                        onclick: move |_| onevent.call(LensEvent::Key("/".into())),
                        span { class: "kbd", "{h.field.key}" }
                        if h.field.value.is_empty() {
                            span { class: "lf-ph", {crate::stage::lens::placeholder_for(h.field.placeholder, compact)} }
                        } else {
                            span { class: "lf-val", "{h.field.value}" }
                        }
                        if h.field.open {
                            span { class: "lf-caret" }
                            span { class: "lf-words", {vm.filter.words.join(" · ")} }
                        }
                    }
                    span { class: "lens-count", "{h.count}" }
                    for b in h.buttons.iter().filter(|b| !(compact && b.word_drops)) {
                        span {
                            key: "{b.word}",
                            class: if b.active { "lsb click on" } else if b.count == 0 { "lsb click zero" } else { "lsb click" },
                            role: "button",
                            aria_label: "{b.label}",
                            onclick: {
                                let w = b.word;
                                move |_| onevent.call(LensEvent::Word(w))
                            },
                            span { class: mark_class(b.mark) }
                            b { "{b.text}" }
                            if !b.word_drops || LensHead::keeps(HeadPart::StateWords, drops) {
                                span { {if b.count == 1 && b.word == "asks" { "ask" } else { b.word }} }
                            }
                        }
                    }
                    if keeps(HeadPart::Places) {
                        span { class: "lens-places", "{h.places}" }
                    }
                }
                if !h.scope.is_empty() {
                    span {
                        class: "lens-note scope click",
                        role: "button",
                        title: "Show profile scope setting",
                        onclick: move |_| onevent.call(LensEvent::Scope),
                        "{h.scope}"
                    }
                }
                if let Some(n) = marked_note { span { class: "lens-marked", "{n}" } }
                span { class: "spacer" }
                if !right.is_empty() { span { class: "lens-note", "{right}" } }
                for n in h.stale.iter() { span { key: "{n}", class: "lens-note stale", "{n}" } }
                if !ages.is_empty() { span { class: "lens-note", "{ages}" } }
            }
            if !h.strip.is_empty() {
                div { class: "lens-strip", role: "status", title: "{h.strip}", "{h.strip}" }
            }
            div { class: "lens-body",
                div { class: "lens-cols", role: "listbox", aria_label: "{h.title}",
                    for (c , col) in vm.columns.iter().enumerate() {
                        div { key: "{c}", class: "lcol", style: "width: {vm.col_w}px",
                            if c == 0 && vm.queue_cols {
                                div { class: "lthead",
                                    for (i , name) in vm.table.iter().enumerate().filter(|(i, _)| vm.queue_keep[*i]) {
                                        span { key: "{i}", class: "lq lq{i}", "{name}" }
                                    }
                                }
                            } else if c == 0 && !vm.table.is_empty() {
                                div { class: "lthead",
                                    span { class: "lt-m" }
                                    for (i , name) in vm.table.iter().enumerate().skip(1).take(5) {
                                        span { key: "{i}", class: "lt lt{i}", "{name}" }
                                    }
                                    span { class: "lt-end",
                                        span { {vm.table.get(6).copied().unwrap_or("")} }
                                        span { {vm.table.get(7).copied().unwrap_or("")} }
                                    }
                                }
                            }
                            if let Some(Some(name)) = vm.continued.get(c) {
                                LensLine { key: "cont:{name}", row: LensRowVm::continued(name), keep: vm.queue_keep, onevent }
                            }
                            if c == 0 && !vm.needs_none.is_empty() {
                                div { class: "lens-empty", "{vm.needs_none}" }
                            }
                            if c == 0 && !vm.empty.is_empty() {
                                div { class: "lens-empty", role: "status", "{vm.empty}" }
                            }
                            for r in col.iter() {
                                LensLine { key: "{r.key()}", row: r.clone(), keep: vm.queue_keep, onevent }
                            }
                        }
                    }
                }
                if peek_on {
                    div {
                        class: "lens-peek",
                        role: "region",
                        aria_label: "Peek",
                        style: if vm.peek_w > 0 { "width: {vm.peek_w}px; flex: none" } else { "" },
                        if let Some(p) = show {
                            Peek { peek: p.clone() }
                        } else {
                            div { class: "lpk-skel" }
                            div { class: "lpk-skel" }
                            div { class: "lpk-skel short" }
                        }
                    }
                }
            }
            if let Some(f) = vm.foot.as_ref() {
                div { class: "lens-foot", role: "region", aria_label: "Selected row",
                    div { class: "lf1",
                        if let Some(m) = f.mark { span { class: mark_class(m) } }
                        span { class: "lf-t", "{f.title}" }
                        if !f.state.is_empty() { span { class: "lf-s", "{f.state}" } }
                    }
                    if !f.verdict.is_empty() { div { class: "lf2", "{f.verdict}" } }
                    if !f.facts.is_empty() { div { class: "lf3", "{f.facts}" } }
                    if !f.last.is_empty() { div { class: "lf4", "{f.last}" } }
                }
            }
            if let Some(l) = vm.lock.as_ref() {
                div { class: "lens-lock", role: "status",
                    span { "{l.text}" }
                    span { class: "spacer" }
                    for k in l.caps.iter() {
                        span { key: "{k}", class: "kbd", "{k}" }
                    }
                }
            } else if let Some(c) = vm.confirm.as_ref() {
                div { class: if c.offer { "lens-confirm offer" } else { "lens-confirm" }, role: "dialog", aria_label: "{c.text}",
                    span { class: "lens-ask", "{c.text}" }
                    for t in c.rows.iter() {
                        div { class: "lens-crow", "{t}" }
                    }
                    if c.more > 0 { div { class: "lens-crow dim", "and {c.more} more" } }
                    div { class: "lens-acts",
                        for a in c.caps.iter() {
                            span { key: "{a.keys[0]}", class: "lact",
                                for k in a.caps.iter() { span { class: "kbd", "{k}" } }
                                "{a.label}"
                            }
                        }
                    }
                }
            } else {
                div { class: "lens-acts",
                    for a in vm.actions.iter() {
                        span {
                            key: "{a.keys[0]}{a.label}",
                            class: "lact click",
                            role: "button",
                            onclick: {
                                let k = a.keys[0].clone();
                                move |_| onevent.call(LensEvent::Key(k.clone()))
                            },
                            for k in a.caps.iter() { span { class: "kbd", "{k}" } }
                            "{a.label}"
                        }
                    }
                }
            }
        }
    }
}

/// One line of the page: a group head, a continued head, a fold, a needs-you row (two
/// lines) or a row. Equal rows are skipped by the window (`PartialEq` props).
#[component]
fn LensLine(row: LensRowVm, keep: [bool; 8], onevent: EventHandler<LensEvent>) -> Element {
    let label = row_aria(&row);
    let expanded = row.expanded.map(|e| e.to_string());
    // Mapping only: the modifier, the box and the second click go to the model.
    let send = move |id: Option<RowId>, p: Pointer| {
        if let Some(id) = id {
            onevent.call(LensEvent::Row(id, p));
        }
    };
    let pick = {
        let id = row.id.clone();
        move |e: MouseEvent| {
            let shift = e.modifiers().shift();
            send(
                id.clone(),
                Pointer {
                    shift,
                    ..Pointer::default()
                },
            );
        }
    };
    let open = {
        let id = row.id.clone();
        move |_| {
            send(
                id.clone(),
                Pointer {
                    double: true,
                    ..Pointer::default()
                },
            )
        }
    };
    let toggle = {
        let id = row.id.clone();
        move |e: MouseEvent| {
            e.stop_propagation();
            let shift = e.modifiers().shift();
            send(
                id.clone(),
                Pointer {
                    shift,
                    on_box: true,
                    double: false,
                },
            );
        }
    };
    let cls = |base: &str| {
        format!(
            "{base}{}{}{}{}",
            if row.selected { " sel" } else { "" },
            if row.marked { " marked" } else { "" },
            if row.dim { " dim" } else { "" },
            if row.indent > 0 { " in" } else { "" },
        )
    };
    // A group head and the continued head: one line, no row to select. A folded head
    // (§12.4 `c`) is a row: selected by the keys, a click on it unfolds it.
    match row.kind {
        RowKind::Head => {
            let needs = row.counts.is_none();
            let unfold = {
                let id = row.id.clone();
                move |_| {
                    send(
                        id.clone(),
                        Pointer {
                            double: true,
                            ..Pointer::default()
                        },
                    )
                }
            };
            return rsx! {
                div {
                    class: match (needs, row.selected) {
                        (true, _) => "lhd nh",
                        (false, true) => "lhd sel",
                        (false, false) => "lhd",
                    },
                    role: "option",
                    aria_label: "{label}",
                    aria_selected: row.id.is_some().then(|| row.selected.to_string()),
                    aria_expanded: expanded,
                    onclick: unfold,
                    if needs {
                        span { class: "lh-n", {head_words(&row)} }
                    } else {
                        span { class: if row.open { "chev chev-down" } else { "chev chev-right" } }
                        span { class: "lh-n", "{row.title}" }
                        span { class: "lh-c", "{row.count}" }
                        span { class: "spacer" }
                        for (m , n) in row.states.iter().copied() {
                            span { key: "{n}{m:?}", class: "lhs",
                                span { class: mark_class(m) }
                                "{n} {state_count_word(m, n)}"
                            }
                        }
                    }
                }
            };
        }
        RowKind::Continued => {
            return rsx! {
                div { class: "lhd cont", role: "option", aria_label: "{label}",
                    span { "{row.title}" }
                    span { class: "lh-x", "· {row.note}" }
                }
            };
        }
        _ => {}
    }
    let box_label = crate::stage::lens::box_label(&row);
    let boxed = row.marked || (row.can_mark && row.kind == RowKind::Fold);
    let check = rsx! {
        if boxed {
            span {
                class: if row.marked { "lcb on" } else { "lcb" },
                role: "checkbox",
                aria_checked: "{row.marked}",
                aria_label: "{box_label}",
                onclick: toggle,
                ondoubleclick: |e: MouseEvent| e.stop_propagation(),
            }
        }
    };
    // The Queue lens (§9.2): one line, the cells of `QUEUE_COLUMNS`. A mark is drawn in
    // the kind box with its word; a row that is no session has no check box.
    if row.kind == RowKind::Queued {
        let c_q = cls("lrow");
        return rsx! {
            div {
                class: "{c_q}",
                role: "option",
                aria_label: "{label}",
                aria_selected: "{row.selected}",
                onclick: pick,
                ondoubleclick: open,
                {check}
                span { class: "lq lq0", "{row.pos}" }
                span { class: "lq lq1",
                    if let Some(m) = row.mark { span { class: mark_class(m) } }
                    "{row.kind_word}"
                }
                span { class: "ltitle", "{row.title}" }
                if keep[3] { span { class: "lq lq3", "{row.repo}" } }
                if keep[4] { span { class: "lq lq4", "{row.reason}" } }
                if keep[5] { span { class: "lq lq5", "{row.profile}" } }
                if keep[6] { span { class: "lq lq6", "{row.age}" } }
                if keep[7] { span { class: "lq lq7", "{row.why}" } }
            }
        };
    }
    // Handled (§6.5 rule 5): the act, the kind, the title, the repository, the age and what
    // undoes it.
    if row.kind == RowKind::Handled {
        let c_h = cls("lrow");
        return rsx! {
            div {
                class: "{c_h}",
                role: "option",
                aria_label: "{label}",
                aria_selected: "{row.selected}",
                onclick: pick,
                ondoubleclick: open,
                span { class: "lq lh0", "{row.act}" }
                span { class: "lq lq1",
                    if let Some(m) = row.mark { span { class: mark_class(m) } }
                    "{row.kind_word}"
                }
                span { class: "ltitle", "{row.title}" }
                if keep[3] { span { class: "lq lq3", "{row.repo}" } }
                span { class: "lq lh1", "{row.age}" }
                span { class: "lq lh2", "{row.note}" }
            }
        };
    }
    // Enterprise C1: a linked session row has its link on line 2 (`stage::links::line`).
    let linked = matches!(row.kind, RowKind::Session | RowKind::Member)
        && row.lines == 2
        && !row.sub.is_empty();
    if row.kind == RowKind::Needs || linked {
        let c_needs = cls("lnr");
        return rsx! {
            div {
                class: "{c_needs}",
                role: "option",
                aria_label: "{label}",
                aria_selected: "{row.selected}",
                onclick: pick,
                ondoubleclick: open,
                div { class: "l1",
                    {check}
                    if let Some(m) = row.mark { span { class: mark_class(m) } }
                    span { class: "ltitle b", "{row.drawn_title()}" }
                    // Counts and marks are words (round 2): the dot says what it is.
                    if row.unread { span { class: "lud", title: "unread" } span { class: "ludw", "unread" } }
                    span { class: "lend", {row.end()} }
                }
                div { class: if row.mark == Some(Mark::Stuck) { "l2 yel" } else { "l2" },
                    span { class: "ltitle", "{row.sub}" }
                }
            }
        };
    }
    let folds = matches!(row.kind, RowKind::Fold | RowKind::More | RowKind::Title);
    let c_row = cls(if folds { "lrow fold" } else { "lrow" });
    let ends = !matches!(row.kind, RowKind::Fold | RowKind::More);
    let key_word = (row.kind == RowKind::More)
        .then(|| row.note.split_once(' '))
        .flatten();
    rsx! {
        div {
            class: "{c_row}",
            role: "option",
            aria_label: "{label}",
            aria_selected: "{row.selected}",
            aria_expanded: expanded,
            onclick: pick,
            ondoubleclick: open,
            if row.indent > 0 { span { class: if row.rule { "lind rule" } else { "lind" } } }
            {check}
            if folds {
                span { class: if row.open { "chev chev-down" } else { "chev chev-right" } }
            } else if let Some(m) = row.mark {
                span { class: mark_class(m) }
            }
            span { class: "ltitle", "{row.drawn_title()}" }
            if row.kind == RowKind::Title {
                if row.no_cells.short {
                    span { class: "lx s", title: "{row.times}", "{row.x}" }
                } else {
                    span { class: "lx", "{row.times}" }
                }
                for (slot , _) in [
                    (Mark::Ready, row.no_cells.review),
                    (Mark::Flowing, row.no_cells.moving),
                    (Mark::Rest, row.no_cells.quiet),
                ]
                    .into_iter()
                    .filter(|s| !s.1)
                {
                    span {
                        key: "{slot:?}",
                        class: "lsl",
                        for (m , n) in row.states.iter().copied().filter(|s| s.0 == slot) {
                            span { class: mark_class(m), title: "{n} {state_count_word(m, n)}" }
                            "{n} {state_count_word(m, n)}"
                        }
                    }
                }
                if !row.no_cells.above { span { class: "labove", "{row.above}" } }
            }
            if row.kind == RowKind::Parent {
                span { class: "lpar",
                    span { class: if row.open { "chev chev-down" } else { "chev chev-right" } }
                    "{row.children}"
                }
            }
            if !row.branch.is_empty() { span { class: "lbr", "{row.branch}" } }
            if !row.hint.is_empty() { span { class: "lbr", "{row.hint}" } }
            if let Some(c) = row.cells.as_ref() {
                span { class: "lc lc1", "{c.repository}" }
                span { class: "lc lc2", "{c.branch}" }
                span { class: "lc lc3", "{c.pr}" }
                span { class: "lc lc4", "{c.reason}" }
            }
            if let Some(l) = row.last_line.as_ref() { span { class: "llast", "{l}" } }
            if row.unread { span { class: "lud", title: "unread" } }
            if let Some((k , w)) = key_word {
                span { class: "lkl",
                    span { class: "kbd", "{k}" }
                    "{w}"
                }
            }
            if ends { span { class: "lend", {row.end()} } }
        }
    }
}

/// The words of the head of Needs you: `Needs you · 312 · oldest ≥ 2d`.
fn head_words(r: &LensRowVm) -> String {
    [r.title.as_str(), r.count.as_str(), r.note.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The peek of the selected row (§9.1, §9.3), blocks top down. A block without data is not
/// drawn; one that loads is static skeleton rows; one that failed is a warn line. With two
/// inner columns the title, the verdict and the terminal lines are on the left, Changed,
/// Checks and Facts on the right. Never the question, an option or the last message (I10).
#[component]
fn Peek(peek: PeekVm) -> Element {
    let watched = peek.cloud || peek.kind == PeekKind::Watched;
    let tone = match (watched, peek.mark) {
        (true, Some(Mark::Blocked)) => " ask",
        (true, Some(Mark::Stuck)) => " stuck",
        _ => "",
    };
    let (cap, lines_where) = match peek.lines_head.split_once(' ') {
        Some((c, w)) => (c.to_string(), w.to_string()),
        None => (peek.lines_head.clone(), String::new()),
    };
    let left = rsx! {
        div { class: "lpk-head",
            if let Some(m) = peek.mark { span { class: mark_class(m) } }
            span { class: "lpk-title", "{peek.title}" }
            if !peek.state.is_empty() && peek.state_block.is_none() {
                span { class: "lpk-state", "{peek.state}" }
            }
            if peek.cloud { span { class: "lpk-cloud", "CLOUD" } }
        }
        if let Some(b) = peek.state_block.as_ref() {
            div { class: "lpk-stb", {super::stage::state_el(b)} }
        } else if !peek.sub.is_empty() {
            div { class: "lpk-sub", "{peek.sub}" }
        }
        if !peek.verdict.is_empty() { div { class: "lpk-blk{tone}", "{peek.verdict}" } }
        if !peek.reason.is_empty() { div { class: "lpk-reason", "{peek.reason}" } }
        if !peek.reason_words.is_empty() { div { class: "lpk-sub", "{peek.reason_words}" } }
        if !peek.next_steps.is_empty() {
            div { class: "lpk-sec",
                for (k , w) in peek.next_steps.iter() {
                    div { key: "{k}", class: "lpk-r",
                        span { class: "kbd", "{k}" }
                        span { class: "lpk-g", "{w}" }
                    }
                }
            }
        }
        if !peek.counts.is_empty() {
            div { class: "lpk-counts",
                for (m , n , w) in peek.counts.iter().copied() {
                    span { key: "{w}", class: "lpk-cn",
                        span { class: mark_class(m) }
                        b { "{n}" }
                        span { "{w}" }
                    }
                }
            }
        }
        if let Some(t) = peek.table.as_ref() { {table_el(t)} }
        if !peek.note.is_empty() { div { class: "lpk-sub", "{peek.note}" } }
        if let Some(a) = peek.activity.as_ref() { {activity_el(a)} }
        if !peek.lines.is_empty() {
            div { class: "lpk-term",
                div { class: "lpk-th",
                    span { class: "lpk-cap", "{cap}" }
                    span { class: "lpk-faint", "{lines_where}" }
                }
                div { class: "lpk-tb",
                    for (i , l) in peek.lines.iter().enumerate() {
                        div { key: "{i}", class: "lpk-line", "{l}" }
                    }
                }
            }
        }
    };
    let right = rsx! {
        {block_el("Changed", peek.changed.as_ref(), changed_el)}
        {block_el("Checks", peek.checks.as_ref(), checks_el)}
        if !peek.facts.is_empty() {
            div { class: "lpk-sec",
                div { class: "lpk-sh",
                    span { class: "lpk-cap", "Facts" }
                    span { class: "spacer" }
                    span { class: "lpk-faint", "{peek.facts_head}" }
                }
                for (i , (k , v)) in peek.facts.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "lpk-kv first" } else { "lpk-kv" },
                        span { class: "k", "{k}" }
                        span { class: if *k == "Branch" { "v mono" } else { "v" }, "{v}" }
                    }
                }
                if !peek.not_reported.is_empty() {
                    div { class: "lpk-kv", span { class: "lpk-faint", "{peek.not_reported}" } }
                }
            }
        }
    };
    rsx! {
        if peek.two_columns {
            div { class: "lpk-cols",
                div { class: "lpk-l", {left} }
                div { class: "lpk-rc", {right} }
            }
        } else {
            div { class: "lpk-one", {left} {right} }
        }
    }
}

/// Activity of a watched peek: the rows newest first, each with its age and `× n`; the
/// head has the source ages. With no change since Neil first saw the session, its text.
fn activity_el(a: &PeekActivity) -> Element {
    rsx! {
        div { class: "lpk-sec",
            div { class: "lpk-sh",
                span { class: "lpk-cap", "Activity" }
                span { class: "spacer" }
                span { class: "lpk-faint", "{a.head}" }
            }
            if !a.empty.is_empty() { div { class: "lpk-sub", "{a.empty}" } }
            for (i , r) in a.rows.iter().enumerate() {
                div { key: "{i}", class: if i == 0 { "lpk-r first" } else { "lpk-r" },
                    span { class: "lpk-g",
                        "{r.text}"
                        if let Some(t) = r.times.as_ref() { span { class: "lpk-faint", " {t}" } }
                    }
                    span { class: "lpk-faint", "{r.age}" }
                }
            }
            if !a.foot.is_empty() { div { class: "lpk-r", span { class: "lpk-faint", "{a.foot}" } } }
        }
    }
}

/// A loaded block: skeleton rows while it loads, one warn line when it failed.
fn block_el<T>(cap: &str, b: Option<&PeekBlock<T>>, ready: fn(&T) -> Element) -> Element {
    match b {
        None => rsx! {},
        Some(PeekBlock::Ready(t)) => ready(t),
        Some(PeekBlock::Loading) => rsx! {
            div { class: "lpk-sec",
                div { class: "lpk-sh", span { class: "lpk-cap", "{cap}" } }
                div { class: "lpk-skel" }
                div { class: "lpk-skel" }
                div { class: "lpk-skel short" }
            }
        },
        Some(PeekBlock::Failed(why)) => rsx! { div { class: "lpk-warn", role: "alert", "{why}" } },
    }
}

/// `4 files · +299 −292` with the two totals in their colours.
fn diff_words(s: &str) -> Element {
    rsx! {
        for (i , w) in s.split(' ').enumerate() {
            span {
                key: "{i}",
                class: if w.starts_with('+') { "stage-add" } else if w.starts_with('−') { "stage-del" } else { "" },
                "{w} "
            }
        }
    }
}

fn changed_el(c: &ChangedVm) -> Element {
    rsx! {
        div { class: "lpk-sec",
            div { class: "lpk-sh",
                span { class: "lpk-cap", "Changed" }
                span { class: "spacer" }
                if !c.age.is_empty() { span { class: "lpk-faint", "{c.age} · " } }
                span { class: "lpk-faint", {diff_words(&c.head)} }
            }
            for (i , (sha , subject)) in c.commits.iter().enumerate() {
                div { key: "{sha}", class: if i == 0 { "lpk-r first" } else { "lpk-r" },
                    span { class: "lpk-sha", "{sha}" }
                    span { class: "lpk-g", "{subject}" }
                }
            }
            for (path , a , d) in c.files.iter() {
                div { key: "{path}", class: "lpk-r",
                    span { class: "lpk-g lpk-path", "{path}" }
                    span { class: "lpk-pm stage-add", "{a}" }
                    span { class: "lpk-pm stage-del", "{d}" }
                }
            }
            if !c.foot.is_empty() { div { class: "lpk-r", span { class: "lpk-faint", "{c.foot}" } } }
        }
    }
}

fn checks_el(c: &ChecksVm) -> Element {
    rsx! {
        div { class: "lpk-sec",
            div { class: "lpk-sh",
                span { class: "lpk-cap", "Checks" }
                span { class: "spacer" }
                span { class: "lpk-faint", if c.age.is_empty() { "{c.head}" } else { "{c.age}" } }
            }
            for (i , (name , word)) in c.rows.iter().enumerate() {
                div { key: "{name}", class: if i == 0 { "lpk-r first" } else { "lpk-r" },
                    span { class: "lpk-g", "{name}" }
                    span { class: "lpk-res {word}", "{word}" }
                }
            }
        }
    }
}

/// The width class of a column of a table in the peek by its name; the first named column
/// takes the room that is left.
fn cell_class(name: &str, first: bool) -> &'static str {
    match (first, name) {
        (true, _) => "lpk-g",
        (_, "Age") => "lpk-tc age",
        (_, "Where") => "lpk-tc where",
        (_, "PR") => "lpk-tc pr",
        _ => "lpk-tc wide",
    }
}

fn table_el(t: &PeekTable) -> Element {
    rsx! {
        div { class: "lpk-sec",
            div { class: "lpk-r first",
                span { class: "lpk-tm" }
                for (i , name) in t.columns.iter().enumerate().skip(1) {
                    span { key: "{i}", class: "lpk-cap {cell_class(name, i == 1)}", "{name}" }
                }
            }
            for (n , r) in t.rows.iter().enumerate() {
                div { key: "{n}", class: "lpk-r",
                    span { class: "lpk-tm",
                        if let Some(m) = r.mark { span { class: mark_class(m) } }
                    }
                    for (i , c) in r.cells.iter().enumerate() {
                        span {
                            key: "{i}",
                            class: cell_class(t.columns.get(i + 1).copied().unwrap_or(""), i == 0),
                            "{c}"
                        }
                    }
                }
            }
            if !t.more.is_empty() { div { class: "lpk-r", span { class: "lpk-faint", "{t.more}" } } }
        }
    }
}

#[cfg(test)]
pub(in crate::gui) mod tests {
    use super::*;
    use crate::stage::{
        ObjectRef,
        lens::{CountButton, HeadField, LensHead, LensRowVm, PeekVm, STATES},
        peek::{ChangedVm, ChecksVm, PeekBlock},
    };
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use neil_core::SessionId;

    /// The worst page of mockup 26: column 1 is Needs you (two-line rows, the more line, the
    /// stale fold), the next columns are a group of title rows with three state counts, a
    /// line above, an unread dot, a marked row, an open title row with its members. 40
    /// lines a column; the peek has two inner columns, 32 terminal lines, every block.
    pub(in crate::gui) fn page(cols: usize, lines: usize) -> LensVm {
        let id = || Some(RowId::Object(ObjectRef::Session(SessionId::new())));
        let needs = |n: usize| LensRowVm {
            kind: RowKind::Needs,
            id: id(),
            mark: Some(if n % 5 == 4 {
                Mark::Stuck
            } else {
                Mark::Blocked
            }),
            title: format!("Rotate the auth tokens {n}"),
            sub: "asks a question · on claude.ai · acme/api · Work".into(),
            place: "cl",
            age: "≥ 2d".into(),
            unread: n % 4 == 1,
            lines: 2,
            ..LensRowVm::default()
        };
        let title = |n: usize| LensRowVm {
            kind: RowKind::Title,
            id: id(),
            title: format!("Add the CSV import {n}"),
            times: "12 sessions".into(),
            states: vec![(Mark::Ready, 2), (Mark::Flowing, 3), (Mark::Rest, 7)],
            above: "+2 in Needs you".into(),
            place: "mix",
            age: "57s".into(),
            expanded: Some(false),
            selected: n == 5,
            marked: n == 9,
            can_mark: true,
            lines: 1,
            ..LensRowVm::default()
        };
        let member = |n: usize| LensRowVm {
            kind: RowKind::Member,
            id: id(),
            mark: Some(Mark::Flowing),
            title: format!("Document the audit log ({n})"),
            branch: "claude/document-the-audit-log".into(),
            unread: n == 2,
            place: "cl",
            age: "14m".into(),
            indent: 16,
            rule: true,
            lines: 1,
            ..LensRowVm::default()
        };
        let head = |name: &str| LensRowVm {
            kind: RowKind::Head,
            title: name.into(),
            count: "951".into(),
            counts: Some([112, 28, 71, 120, 620]),
            states: vec![
                (Mark::Blocked, 112),
                (Mark::Stuck, 28),
                (Mark::Ready, 71),
                (Mark::Flowing, 120),
                (Mark::Rest, 620),
            ],
            expanded: Some(true),
            lines: 1,
            ..LensRowVm::default()
        };
        let column = |c: usize| -> Vec<LensRowVm> {
            let mut v = vec![];
            if c == 0 {
                v.push(LensRowVm {
                    kind: RowKind::Head,
                    title: "Needs you".into(),
                    count: "312".into(),
                    note: "oldest ≥ 2d".into(),
                    lines: 1,
                    ..LensRowVm::default()
                });
                v.extend((0..(lines - 3) / 2).map(needs));
                v.push(LensRowVm {
                    kind: RowKind::More,
                    id: id(),
                    title: "+294 more need you · oldest 3h".into(),
                    note: "l unfold".into(),
                    expanded: Some(false),
                    lines: 1,
                    ..LensRowVm::default()
                });
                v.push(LensRowVm {
                    kind: RowKind::Fold,
                    id: id(),
                    title: "412 stale · no event for 14d or more".into(),
                    can_mark: true,
                    expanded: Some(false),
                    lines: 1,
                    ..LensRowVm::default()
                });
            } else {
                v.push(head("acme/api"));
                let mut n = 0;
                while v.len() < lines {
                    if n == 6 {
                        v.push(LensRowVm {
                            open: true,
                            expanded: Some(true),
                            ..title(n)
                        });
                        v.extend((0..4).map(member));
                    } else {
                        v.push(title(n));
                    }
                    n += 1;
                }
                v.truncate(lines);
            }
            v
        };
        LensVm {
            head: LensHead {
                title: "Sessions",
                summary: "2,015 · 1,614 cloud (cl)".into(),
                states: vec![(Mark::Blocked, 3), (Mark::Flowing, 40)],
                right: "cloud 12s ago · age = last event".into(),
                stale: vec![],
                strip: String::new(),
                scope: String::new(),
                order: "by repository · name".into(),
                rows: "rows 1–61 of 388".into(),
                page: "page 1 of 7".into(),
                count: "2,015".into(),
                places: "1,614 cloud (cl) · 401 local (lo)".into(),
                field: HeadField {
                    key: "/",
                    placeholder: "filter: title, repo, branch, state",
                    label: "Filter sessions".into(),
                    ..HeadField::default()
                },
                buttons: STATES
                    .iter()
                    .map(|s| CountButton {
                        word: s.3,
                        mark: s.1,
                        count: 247,
                        text: "247".into(),
                        active: false,
                        word_drops: !matches!(
                            s.0,
                            crate::rail::Bucket::Needs | crate::rail::Bucket::Stuck
                        ),
                        label: format!("247 {}, filter", s.3),
                    })
                    .collect(),
            },
            columns: (0..cols).map(column).collect(),
            continued: vec![None; cols],
            col_w: 640,
            peek_w: 640,
            peek: Some(PeekVm {
                id: None,
                title: "Add the CSV import".into(),
                mark: Some(Mark::Flowing),
                state: "moving · 55s ago".into(),
                sub: "acme/api · lo · split-router-module · Work".into(),
                verdict: "Working. 4 commits in the last hour.".into(),
                lines_head: "Terminal lo · last 32 lines".into(),
                lines: (0..32).map(|i| format!("Compiling demo {i}")).collect(),
                changed: Some(PeekBlock::Ready(ChangedVm {
                    age: String::new(),
                    head: "4 files · +299 −292".into(),
                    commits: vec![
                        (
                            "a41f9c2".into(),
                            "Move read routes into router/read.rs".into(),
                        ),
                        (
                            "7be03d1".into(),
                            "Move write routes into router/write.rs".into(),
                        ),
                        (
                            "c90e5a8".into(),
                            "Mount nested routers under the prefix".into(),
                        ),
                    ],
                    files: vec![
                        ("src/router/read.rs".into(), "+148".into(), "−0".into()),
                        ("src/router/write.rs".into(), "+131".into(), "−0".into()),
                        ("src/router/mod.rs".into(), "+14".into(), "−286".into()),
                    ],
                    foot: "+1 more file · 4 commits ahead of main".into(),
                })),
                checks: Some(PeekBlock::Ready(ChecksVm {
                    age: String::new(),
                    head: "#489 · 3 of 5 passed".into(),
                    rows: [
                        "lint",
                        "build",
                        "unit tests",
                        "integration tests",
                        "docs check",
                    ]
                    .iter()
                    .map(|n| (n.to_string(), "passed"))
                    .collect(),
                })),
                facts: vec![("Repository", "acme/api".into()); 8],
                hosted: true,
                two_columns: true,
                ..PeekVm::default()
            }),
            ..LensVm::default()
        }
    }

    thread_local! {
        static VM: std::cell::RefCell<LensVm> = std::cell::RefCell::new(LensVm::default());
    }

    #[component]
    fn Host() -> Element {
        let vm = VM.with_borrow(Clone::clone);
        rsx! { LensPane { vm, onevent: |_| {} } }
    }

    fn nodes(vm: LensVm) -> (usize, String) {
        VM.set(vm);
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        let d = doc.inner.borrow();
        let root = d.query_selector(".lens").unwrap().expect("the lens");
        let html = d.get_node(root).unwrap().outer_html();
        let mut n = 0;
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            n += 1;
            todo.extend(d.get_node(id).unwrap().children.iter().copied());
        }
        (n, html)
    }

    /// Node budget (§9.3, 10b.11): at most 1,500 nodes at 2 columns × 40 lines with a peek
    /// of two inner columns (the static render of mockup 26 has 1,405).
    #[test]
    fn two_columns_of_forty_lines_and_a_peek_stay_in_the_node_budget() {
        let (n, html) = nodes(page(2, 40));
        eprintln!("lens nodes at 2 x 40 lines with a peek: {n}");
        assert!(n <= 1_500, "{n} nodes");
        assert!(html.contains("lens-peek") && html.contains("lpk-cols") && html.contains("option"));
        // The page is the window: rows are drawn as the model made them, and a marked one
        // says so in its label (§16).
        assert!(html.contains("marked"));
    }

    /// A watched peek (§9.3, PLAN 11.5) has the state block and 32 rows of Activity in
    /// place of the terminal lines: the same budget, and nothing of a terminal on it (I19).
    #[test]
    fn a_watched_peek_with_activity_stays_in_the_node_budget() {
        use crate::stage::{
            peek::{PeekActivity, PeekActivityRow},
            watch_pane::{StateBlockVm, StateTone},
        };
        let mut vm = page(2, 40);
        let p = vm.peek.as_mut().unwrap();
        p.lines.clear();
        p.lines_head.clear();
        p.hosted = false;
        p.cloud = true;
        p.kind = PeekKind::Watched;
        p.state_block = Some(StateBlockVm {
            mark: Some(Mark::Flowing),
            word: "Working",
            tone: StateTone::Moving,
            info: "running for 41m · since Thu 15:39 · last event 38s ago".into(),
        });
        p.activity = Some(PeekActivity {
            head: "cloud 12s ago · github 2m ago".into(),
            rows: (0..32)
                .map(|i| PeekActivityRow {
                    age: format!("{i}m"),
                    text: format!("Edited src/auth/file{i}.rs"),
                    times: (i % 3 == 0).then(|| "× 3".to_string()),
                })
                .collect(),
            foot: "Start of what Neil has seen.".into(),
            empty: String::new(),
        });
        p.facts_head = "cloud 12s ago · github 2m ago".into();
        p.not_reported = "Not reported by claude.ai: model, tokens, context, cost".into();
        let (n, html) = nodes(vm);
        eprintln!("lens nodes at 2 x 40 lines with a watched peek: {n}");
        assert!(n <= 1_500, "{n} nodes");
        assert!(html.contains("CLOUD") && html.contains("× 3") && html.contains("Not reported"));
        assert!(html.contains("stage-stblock"));
        let low = html.to_lowercase();
        assert!(!low.contains("terminal") && !low.contains("last message"));
    }

    /// The Queue lens (§9.2, PLAN 11.1): 39 rows of one line in one wide column and the
    /// rows of Handled, with a peek of two inner columns, stay in the node budget; the
    /// column names are the head line.
    #[test]
    fn the_queue_lens_stays_in_the_node_budget() {
        let queued = |i: usize| LensRowVm {
            kind: RowKind::Queued,
            id: Some(RowId::Object(crate::stage::ObjectRef::Pr(format!(
                "acme/api#{i}"
            )))),
            mark: i.is_multiple_of(2).then_some(Mark::Blocked),
            kind_word: if i.is_multiple_of(2) { "ask" } else { "PR" },
            pos: (i + 1).to_string(),
            title: format!("Rotate auth tokens {i}"),
            repo: "api".into(),
            reason: "asks a question".into(),
            profile: "Work".into(),
            age: "19h".into(),
            why: "ask, waited 19h, weight 4×".into(),
            marked: i == 1,
            lines: 1,
            ..LensRowVm::default()
        };
        let handled = |i: usize| LensRowVm {
            kind: RowKind::Handled,
            id: Some(RowId::Object(crate::stage::ObjectRef::Pr(format!("h{i}")))),
            act: "snoozed".into(),
            kind_word: "ask",
            mark: Some(Mark::Blocked),
            title: "Fix login form".into(),
            repo: "web".into(),
            age: "2m ago".into(),
            note: "wakes by itself · Ctrl+Z restores it".into(),
            lines: 1,
            ..LensRowVm::default()
        };
        let mut vm = page(1, 40);
        vm.queue_cols = true;
        vm.queue_keep = [true; 8];
        vm.table = crate::stage::lens::QUEUE_COLUMNS.to_vec();
        vm.col_w = 1040;
        let mut col: Vec<LensRowVm> = (0..34).map(queued).collect();
        col.push(LensRowVm {
            kind: RowKind::Head,
            title: "Handled".into(),
            count: "5".into(),
            note: "last 20 · not in the count · kept over a restart".into(),
            lines: 1,
            ..LensRowVm::default()
        });
        col.extend((0..4).map(handled));
        vm.columns = vec![col];
        vm.continued = vec![None];
        let (n, html) = nodes(vm);
        eprintln!("queue lens nodes at 39 lines with a peek: {n}");
        assert!(n <= 1_500, "{n} nodes");
        assert!(html.contains("lthead") && html.contains("why here") && html.contains("Handled"));
        assert!(html.contains("wakes by itself") && html.contains("marked"));
    }

    // ---- Release-ui: lens -> object -> Esc redraws (PLAN 10.5) ----

    static LIVE: GlobalSignal<LensVm> = Signal::global(LensVm::default);

    #[component]
    fn LiveHost() -> Element {
        rsx! { div { id: "host", LensPane { vm: LIVE(), onevent: |_| {} } } }
    }

    fn host_html(doc: &DioxusDocument) -> String {
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("the host");
        // The node ids of the live document differ from a fresh one; the markup must not.
        let mut out = String::new();
        let mut rest = d.get_node(id).unwrap().outer_html();
        while let Some(i) = rest.find(" data-dioxus-id=\"") {
            out.push_str(&rest[..i]);
            let tail = &rest[i + 18..];
            rest = tail[tail.find('"').unwrap() + 1..].to_string();
        }
        out + &rest
    }

    fn fresh(vm: &LensVm) -> String {
        let mut doc = DioxusDocument::new(VirtualDom::new(LiveHost), DocumentConfig::default());
        doc.vdom.in_runtime(|| *LIVE.write() = vm.clone());
        doc.initial_build();
        host_html(&doc)
    }

    /// A small fleet: hosted asks, flowing and quiet sessions across three repositories.
    fn fleet(n: usize) -> Vec<neil_board::SessionView> {
        use neil_core::Light;
        let lights = [Light::Green, Light::Red, Light::Yellow, Light::Grey];
        let states = ["working", "needs_me", "stalled", "done"];
        (0..n)
            .map(|i| neil_board::SessionView {
                facts: neil_rules::SessionFacts {
                    id: format!("s{i:05}").parse().unwrap(),
                    repo: Some(format!("acme/repo{}", i % 3)),
                    status: "running".into(),
                    state: states[i % 4].into(),
                    light: lights[i % 4],
                    age_secs: (i as u64 * 37) % 4000,
                    unread: 0,
                    context: None,
                    blocked_children: 0,
                },
                parent: None,
                title: format!("Task {i} unique-title-{i}"),
                overlay: Default::default(),
                prs: vec![],
                archived: false,
                profile: "default".into(),
                cloud_session_id: None,
                location: Default::default(),
                agent: Default::default(),
                discovered: false,
                subagents: vec![],
                branch: None,
                status_child: false,
                last_change: 0,
                last_seen: None,
                work_dir: None,
                checkout: None,
                clone_plan: None,
                attention: vec![],
            })
            .collect()
    }

    /// Release builds merge identical components (gui/views/mod.rs): the lens pane must
    /// redraw after every change of its model, not only the first one. Drives the real
    /// reducer: Sessions lens, a moved selection (the object under the peek), another lens,
    /// `Enter` on a row and `Esc` back to it, each drawn by one live document and compared
    /// with a fresh draw of the same model.
    #[test]
    fn every_view_switch_redraws_the_body_lens_object_esc() {
        use crate::stage::{Input, LensId, event, lens};
        use blitz_dom::Document as _;
        // The peek follow arms a one-shot timer: it needs a runtime, never run here.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _rt = rt.enter();
        let cfg =
            neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap();
        let views = fleet(30);
        let rank = neil_core::LightRank::default_rank();
        let b = neil_board::build(&neil_board::BoardInput {
            cfg: &cfg,
            user_groups: &[],
            rank: &rank,
            sessions: &views,
            now: 0,
            filter: neil_board::BoardFilter::default(),
        });
        let mut st = crate::UiState::default();
        crate::set_board(&mut st, b);
        st.rail = std::sync::Arc::new(crate::rail::facts(
            &views,
            &Default::default(),
            &Default::default(),
            1_000_000,
        ));
        let view = |id: &neil_core::SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
        let screen = |_: &neil_core::SessionId| Some("Compiling demo\nworking\n".to_string());
        let ctx = crate::ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &screen,
            now: 0,
        };
        let press = |st: &mut crate::UiState, keys: &str| {
            for k in keys.split_whitespace() {
                let c: crate::KeyChord = k.parse().unwrap();
                let typed = (c.key.chars().count() == 1 && !c.alt).then(|| c.key.clone());
                event(
                    st,
                    Input::Key {
                        chord: &c,
                        typed: typed.as_deref(),
                        repeat: false,
                    },
                    &ctx,
                    0,
                );
            }
        };
        // The window sets the page from the pane size; wide is 2 columns, as drawn.
        let draw = |st: &mut crate::UiState, id: LensId| {
            lens::set_page(st, id, 40 * crate::view::LENS_LINE_PX, 2);
            lens::refresh(st);
            lens::lens_vm(st, id, &ctx, 0, false)
        };

        let mut doc = DioxusDocument::new(VirtualDom::new(LiveHost), DocumentConfig::default());
        doc.initial_build();
        let mut last = host_html(&doc);
        let mut check = |what: &str, vm: LensVm, doc: &mut DioxusDocument| {
            doc.vdom.in_runtime(|| *LIVE.write() = vm.clone());
            doc.poll(None);
            // The peek follows the selection after 120 ms: let the timer run and draw.
            rt.block_on(tokio::time::sleep(std::time::Duration::from_millis(150)));
            doc.poll(None);
            let got = host_html(doc);
            assert!(got == fresh(&vm), "stale pane after {what}");
            assert!(got != last, "the pane did not redraw after {what}");
            last = got;
        };

        press(&mut st, "alt+s");
        let first = draw(&mut st, LensId::Sessions);
        assert!(first.peek.is_some());
        check("opening the lens", first.clone(), &mut doc);
        press(&mut st, "j j j");
        let moved = draw(&mut st, LensId::Sessions);
        assert_ne!(moved.selected, first.selected);
        check(
            "moving the selection (peek changes)",
            moved.clone(),
            &mut doc,
        );
        press(&mut st, "alt+g");
        check("another lens", draw(&mut st, LensId::Queue), &mut doc);
        // `Alt+S` starts at the first row (§9.1); the same row as before is three down.
        press(&mut st, "alt+s");
        press(&mut st, "j j j");
        press(&mut st, "enter");
        press(&mut st, "esc");
        let back = draw(&mut st, LensId::Sessions);
        assert_eq!(back.selected, moved.selected, "Esc keeps the row it opened");
        check("Esc back to the lens", back.clone(), &mut doc);
        press(&mut st, "j");
        check(
            "a move after Esc",
            draw(&mut st, LensId::Sessions),
            &mut doc,
        );
    }

    /// What the centre of the stage draws, as `gui/app.rs` picks it: a hub lens goes through
    /// the one `ViewScreen` (`views::body`), every other lens through `LensPane`.
    #[derive(Clone)]
    #[allow(clippy::large_enum_variant)]
    enum Scene {
        Lens(Box<LensVm>),
        Hub(crate::views::Screen),
    }

    static SCENE: GlobalSignal<Option<Scene>> = Signal::global(|| None);

    #[component]
    fn SceneHost() -> Element {
        match SCENE() {
            Some(Scene::Hub(scr)) => rsx! {
                div { id: "host",
                    {crate::gui::views::body(
                        scr,
                        false,
                        600.0,
                        crate::chart::Theme::Dark,
                        EventHandler::new(|_| {}),
                    )}
                }
            },
            Some(Scene::Lens(vm)) => rsx! {
                div { id: "host",
                    div { class: "body", LensPane { vm: *vm, onevent: |_| {} } }
                }
            },
            None => rsx! { div { id: "host" } },
        }
    }

    /// Release builds merge identical components: switching between any two lenses of the
    /// stage layout (Queue, Sessions and the hub lenses, which share `ViewScreen`) must
    /// draw the new lens and nothing of the old one (PLAN 11.3, Risks row 1).
    #[test]
    fn every_view_switch_redraws_the_body_stage_lens_pairs() {
        use crate::stage::{Input, LensId, event, lens};
        use blitz_dom::Document as _;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _rt = rt.enter();
        let cfg =
            neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap();
        let views = fleet(12);
        let rank = neil_core::LightRank::default_rank();
        let b = neil_board::build(&neil_board::BoardInput {
            cfg: &cfg,
            user_groups: &[],
            rank: &rank,
            sessions: &views,
            now: 0,
            filter: neil_board::BoardFilter::default(),
        });
        let mut st = crate::UiState {
            ..Default::default()
        };
        crate::set_board(&mut st, b);
        st.rail = std::sync::Arc::new(crate::rail::facts(
            &views,
            &Default::default(),
            &Default::default(),
            1_000_000,
        ));
        let view = |id: &neil_core::SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
        let screen = |_: &neil_core::SessionId| Some("Compiling demo\nworking\n".to_string());
        let ctx = crate::ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &screen,
            now: 0,
        };
        let km = crate::keymap::Keymap::defaults();
        let press = |st: &mut crate::UiState, k: &str| {
            let c: crate::KeyChord = k.parse().unwrap();
            let typed = (c.key.chars().count() == 1 && !c.alt && !c.ctrl).then(|| c.key.clone());
            event(
                st,
                Input::Key {
                    chord: &c,
                    typed: typed.as_deref(),
                    repeat: false,
                },
                &ctx,
                0,
            );
        };
        let steps: [(&str, LensId); 18] = [
            ("alt+g", LensId::Queue),
            ("alt+s", LensId::Sessions),
            ("alt+g", LensId::Queue),
            ("alt+s", LensId::Sessions),
            ("alt+r", LensId::PullRequests),
            ("alt+f", LensId::Feed),
            ("alt+l", LensId::Ledger),
            ("alt+d", LensId::Diary),
            ("ctrl+,", LensId::Settings),
            ("alt+s", LensId::Sessions),
            ("alt+r", LensId::PullRequests),
            ("alt+d", LensId::Diary),
            ("alt+f", LensId::Feed),
            ("alt+r", LensId::PullRequests),
            ("alt+l", LensId::Ledger),
            ("alt+g", LensId::Queue),
            ("ctrl+,", LensId::Settings),
            ("alt+s", LensId::Sessions),
        ];
        let scene = |st: &mut crate::UiState, id: LensId| match id.view() {
            Some(v) => Scene::Hub(crate::views::screen(st, v, &km)),
            None => {
                lens::set_page(st, id, 40 * crate::view::LENS_LINE_PX, 2);
                lens::refresh(st);
                Scene::Lens(Box::new(lens::lens_vm(st, id, &ctx, 0, false)))
            }
        };
        let hub_class = |id: LensId| id.view().map(|v| format!("body view-{}\"", v.name()));
        let fresh = |sc: &Scene| {
            let mut d = DioxusDocument::new(VirtualDom::new(SceneHost), DocumentConfig::default());
            d.vdom.in_runtime(|| *SCENE.write() = Some(sc.clone()));
            d.initial_build();
            host_html(&d)
        };
        let mut doc = DioxusDocument::new(VirtualDom::new(SceneHost), DocumentConfig::default());
        doc.initial_build();
        let all = [
            LensId::Queue,
            LensId::Sessions,
            LensId::PullRequests,
            LensId::Feed,
            LensId::Ledger,
            LensId::Diary,
            LensId::Settings,
        ];
        let mut prev: Option<LensId> = None;
        for (i, (key, id)) in steps.into_iter().enumerate() {
            press(&mut st, key);
            assert_eq!(
                lens::lens_in_focus(&st),
                Some(id),
                "step {i}: {key} did not focus {id:?}"
            );
            let sc = scene(&mut st, id);
            let title = match &sc {
                Scene::Lens(vm) => vm.head.title.to_string(),
                Scene::Hub(_) => String::new(),
            };
            doc.vdom.in_runtime(|| *SCENE.write() = Some(sc.clone()));
            doc.poll(None);
            rt.block_on(tokio::time::sleep(std::time::Duration::from_millis(150)));
            doc.poll(None);
            let got = host_html(&doc);
            let from = prev.map_or("start".to_string(), |p| format!("{p:?}"));
            eprintln!("{from} -> {id:?}: title {title:?}");
            assert!(
                got == fresh(&sc),
                "stale body after {from} -> {id:?}: {got}"
            );
            match hub_class(id) {
                Some(c) => assert!(got.contains(&c), "{from} -> {id:?}: no {c}: {got}"),
                None => assert!(
                    got.contains("lens-head") && !got.contains("view-") && !title.is_empty(),
                    "{from} -> {id:?}: not a lens body: {got}"
                ),
            }
            for t in ["Queue", "Sessions"] {
                let drawn = got.contains(&format!("lens-title\">{t}<"));
                assert_eq!(
                    drawn,
                    title == t,
                    "{from} -> {id:?}: title {t} drawn={drawn}"
                );
            }
            if let Some(v) = id.view() {
                let l = format!("section-label\">{}<", v.label());
                assert!(got.contains(&l), "{from} -> {id:?}: no label {l}: {got}");
            }
            for other in all.into_iter().filter(|o| *o != id) {
                if let Some(c) = hub_class(other) {
                    assert!(!got.contains(&c), "{from} -> {id:?} still draws {other:?}");
                }
            }
            prev = Some(id);
        }
    }

    /// Renderer probe (§9.3, PLAN 10.5): the cost of the pane's DOM at 1 and 2 columns of 40
    /// lines with a peek, headless: the first build and a redraw after the selection moved
    /// (the model of a key). Layout and paint are the toolkit's and are not in it. The
    /// two columns at most lives in `fit::lens_page`.
    #[test]
    fn renderer_probe_one_and_two_columns() {
        use blitz_dom::Document as _;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _rt = rt.enter();
        for cols in [1, 2] {
            let mut doc = DioxusDocument::new(VirtualDom::new(LiveHost), DocumentConfig::default());
            let a = page(cols, 40);
            doc.vdom.in_runtime(|| *LIVE.write() = a.clone());
            let t = Instant::now();
            doc.initial_build();
            let build = t.elapsed();
            let mut moved = a;
            moved.columns[0][5].selected = false;
            moved.columns[0][6].selected = true;
            doc.vdom.in_runtime(|| *LIVE.write() = moved);
            let t = Instant::now();
            doc.poll(None);
            let redraw = t.elapsed();
            eprintln!("probe {cols} columns: build {build:?}, redraw {redraw:?}");
            assert!(build.as_millis() < 500 && redraw.as_millis() < 500);
        }
    }
}
