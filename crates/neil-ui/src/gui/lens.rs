//! The lens frame (docs/design/redesign/stage-spec.md §9.1, §9.3, §9.4, §9.7): head, the
//! page in columns, the peek, the action row, the lock bar, the archive confirm. Mapping
//! only: every word, row, key and fact comes from [`crate::stage::lens::LensVm`].
//!
//! One `LensPane` component for every lens (PLAN.md rule 4): rows, folds and heads are
//! branches of one row, the peek is one block with a hosted and a watched branch. It draws
//! the page the model made (`LensVm.columns`), never the list; nothing here runs per frame.
//! Node budget (§9.3, 1,400 at 4 × 40 lines and a peek): a session row is 6 nodes
//! (row, mark, title and its text, end cell and its text), 7 when marked.
//!
//! The pane frame (phase 7) renders it for an `ObjectRef::Lens` pane, sets the page of
//! the lens from the pane size on a resize ([`crate::stage::lens::set_page`]), builds the
//! [`LensVm`] after a key or a board read, and feeds a [`LensEvent`] back as a stage key
//! or a click.
use crate::rail::Mark;
use crate::stage::lens::{LensRowVm, LensVm, PeekFollow, PeekVm, RowId, RowKind, STATES, row_aria};
use dioxus::prelude::*;
use std::{cell::RefCell, rc::Rc, time::Instant};

/// What the person did in the pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LensEvent {
    /// A click on a row or a fold line.
    Row(RowId),
    /// A click on a chip of the action row: its first key, as the registry writes it.
    Key(String),
}

fn mark_class(m: Mark) -> &'static str {
    m.class()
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
    let filter_text = if vm.filter.open {
        format!("/ {}  {}", vm.filter.text, vm.filter.words.join(" · "))
    } else if vm.filter.text.is_empty() {
        String::new()
    } else {
        format!("/ {}", vm.filter.text)
    };
    let note = format!("{} · {}", vm.sort.word(), vm.layout.word());
    let marked_note = (vm.marked > 0).then(|| format!("{} marked", vm.marked));
    rsx! {
        div { class: "lens",
            div { class: "lens-head",
                span { class: "lens-title", "{h.title}" }
                span { class: "lens-sum", "{h.summary}" }
                for (m , n) in h.states.iter().copied() {
                    span { key: "{mark_class(m)}", class: "mk {mark_class(m)}" }
                    span { class: "lens-n", "{n}" }
                }
                if !filter_text.is_empty() { span { class: "lens-filter", "{filter_text}" } }
                if let Some(n) = marked_note { span { class: "lens-marked", "{n}" } }
                span { class: "spacer" }
                span { class: "lens-note", "{note}" }
                span { class: "lens-src", "{h.right}" }
            }
            div { class: "lens-body",
                div { class: "lens-cols",
                    for (c , col) in vm.columns.iter().enumerate() {
                        div { key: "{c}", class: "lens-col",
                            for r in col.iter() {
                                LensLine { key: "{r.key()}", row: r.clone(), onevent }
                            }
                        }
                    }
                }
                if peek_on {
                    div { class: "lens-peek",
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
            if let Some(l) = vm.lock.as_ref() {
                div { class: "lens-lock", role: "status",
                    span { "{l.text}" }
                    span { class: "spacer" }
                    for k in l.caps.iter() {
                        span { key: "{k}", class: "kbd", "{k}" }
                    }
                }
            } else if let Some(c) = vm.confirm.as_ref() {
                div { class: "lens-confirm", role: "alertdialog",
                    span { class: "lens-ask", "{c.text}" }
                    for t in c.rows.iter() {
                        div { class: "lens-crow", "{t}" }
                    }
                    if c.more > 0 { div { class: "lens-crow dim", "and {c.more} more" } }
                    div { class: "lens-acts",
                        for a in c.caps.iter() {
                            span { key: "{a.keys[0]}", class: "lact",
                                for k in a.keys.iter() { span { class: "kbd", "{k}" } }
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
                            onclick: {
                                let k = a.keys[0].clone();
                                move |_| onevent.call(LensEvent::Key(k.clone()))
                            },
                            for k in a.keys.iter() { span { class: "kbd", "{k}" } }
                            "{a.label}"
                        }
                    }
                }
            }
        }
    }
}

/// One line of the page: a group head, a fold or a row. Equal rows are skipped by the
/// window (`PartialEq` props).
#[component]
fn LensLine(row: LensRowVm, onevent: EventHandler<LensEvent>) -> Element {
    let label = row_aria(&row);
    let cls = format!(
        "lrow{}{}{}",
        match row.kind {
            RowKind::Head => " head",
            RowKind::Fold => " fold",
            _ => "",
        },
        if row.selected { " sel" } else { "" },
        if row.marked { " marked" } else { "" },
    );
    let pick = {
        let id = row.id.clone();
        move |_| {
            if let Some(id) = id.clone() {
                onevent.call(LensEvent::Row(id));
            }
        }
    };
    if row.kind == RowKind::Head {
        let counts = row.counts.unwrap_or_default();
        return rsx! {
            div { class: "{cls}", role: "group", aria_label: "{label}",
                span { class: "ltitle", "{row.title}" }
                for (i , (_ , m , _ , word)) in STATES.iter().enumerate() {
                    if counts[i] > 0 {
                        span { key: "m{i}", class: "mk {m.class()}", title: "{word}" }
                        span { class: "lcnt", "{counts[i]}" }
                    }
                }
            }
        };
    }
    let end = row.end();
    rsx! {
        div { class: "{cls}", role: "treeitem", aria_label: "{label}", onclick: pick,
            if row.marked { span { class: "check" } }
            if row.kind == RowKind::Fold {
                span { class: if row.open { "chev chev-down" } else { "chev chev-right" } }
            } else if let Some(m) = row.mark {
                span { class: "mk {m.class()}" }
            }
            span { class: "ltitle", "{row.title}" }
            if let Some(l) = row.last_line.as_ref() { span { class: "llast", "{l}" } }
            span { class: "lend", "{end}" }
        }
    }
}

/// The peek of the selected row: verdict, the terminal lines above the open question
/// (hosted) and the facts of the state block. Nothing else; never the question (I10).
#[component]
fn Peek(peek: PeekVm) -> Element {
    rsx! {
        div { class: "lpk-head",
            if let Some(m) = peek.mark { span { class: "mk {m.class()}" } }
            span { class: "lpk-title", "{peek.title}" }
        }
        if !peek.verdict.is_empty() { div { class: "lpk-verdict", "{peek.verdict}" } }
        if !peek.lines.is_empty() {
            div { class: "lpk-lines",
                for (i , l) in peek.lines.iter().enumerate() {
                    div { key: "{i}", class: "lpk-line", "{l}" }
                }
            }
        }
        div { class: "lpk-facts",
            for (k , v) in peek.facts.iter() {
                div { key: "{k}", class: "lpk-fact", "{k}  {v}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{
        ObjectRef,
        lens::{LensHead, LensRowVm, PeekVm},
    };
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use neil_core::SessionId;

    fn page(cols: usize, lines: usize) -> LensVm {
        let row = |n: usize| LensRowVm {
            kind: RowKind::Session,
            id: Some(RowId::Object(ObjectRef::Session(SessionId::new()))),
            mark: Some(Mark::Flowing),
            title: format!("Demo session {n} with a title"),
            place: "cl",
            age: "3h".into(),
            marked: n.is_multiple_of(9),
            selected: n == 5,
            ..LensRowVm::default()
        };
        LensVm {
            head: LensHead {
                title: "Sessions",
                summary: "2,000 · 1,760 cloud (cl)".into(),
                states: vec![(Mark::Blocked, 3), (Mark::Flowing, 40)],
                right: "cloud 12s ago · age = last event".into(),
            },
            columns: (0..cols)
                .map(|c| (0..lines).map(|l| row(c * lines + l)).collect())
                .collect(),
            peek: Some(PeekVm {
                id: None,
                title: "Demo session 5".into(),
                mark: Some(Mark::Blocked),
                verdict: "asks you · 3h".into(),
                lines: (0..14).map(|i| format!("Compiling demo {i}")).collect(),
                facts: vec![("where", "local".into()); 5],
                hosted: true,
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

    /// Node budget (§9.3): at most 1,400 nodes at 4 columns × 40 lines with a peek.
    #[test]
    fn four_columns_of_forty_lines_and_a_peek_stay_in_the_node_budget() {
        let (n, html) = nodes(page(4, 40));
        assert!(n <= 1_400, "{n} nodes");
        assert!(html.contains("lens-peek") && html.contains("treeitem"));
        // The page is the window: rows are drawn as the model made them, and a marked one
        // says so in its label (§16).
        assert!(html.contains("marked"));
    }
}
