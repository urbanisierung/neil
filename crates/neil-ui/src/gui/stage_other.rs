//! The body of the pane of a workflow run, a config change and a Neil item (stage-spec
//! §6.1, §17 rows 8, 9 and 17; PLAN task 14.8). Mapping only: every word, count and row
//! comes from `crate::stage::other_pane::OtherPaneVm`.
//!
//! One `OtherBody` component for the three kinds (PLAN §0 rule 4); the enums inside decide
//! the blocks. The head, the notice, the confirm and the action row are the `Pane`
//! component's. No signal is made here: the view-model is a prop.
use crate::stage::{
    other_pane::{DiffBlock, ListBlock, OtherBlock, OtherCard, OtherPaneVm, OtherRow},
    pr_pane::{CardTone, DiffKind},
};
use dioxus::prelude::*;

fn step_class(status: &str) -> &'static str {
    match status {
        "ok" => "stage-res ok",
        "failed" => "stage-res bad",
        "running" => "stage-res run",
        _ => "stage-res",
    }
}

fn row(r: &OtherRow) -> Element {
    match r {
        OtherRow::Text(t) => rsx! { div { class: "stage-line-t", "{t}" } },
        OtherRow::Dim(t) => rsx! { div { class: "stage-dim", "{t}" } },
        OtherRow::Warn(t) => rsx! { div { class: "stage-warn", "{t}" } },
        OtherRow::Fact(k, v) => rsx! {
            div { class: "stage-kv",
                span { class: "k", "{k}" }
                span { class: "stage-path", "{v}" }
            }
        },
        OtherRow::Step { name, status } => rsx! {
            div { class: "stage-tr",
                span { class: step_class(status), "{status}" }
                span { class: "stage-path", "{name}" }
            }
        },
        OtherRow::Item { tag, title, wait } => rsx! {
            div { class: "stage-tr",
                span { class: "stage-kind", "{tag}" }
                span { class: "stage-path", "{title}" }
                span { class: "stage-dim", "{wait}" }
            }
        },
        OtherRow::Fleet { class, word, n } => rsx! {
            div { class: "stage-tr",
                span { class: "stage-mark {class}" }
                span { class: "stage-path", "{word}" }
                b { "{n}" }
            }
        },
    }
}

fn list(b: &ListBlock) -> Element {
    rsx! {
        div { class: "stage-blk", role: "group", aria_label: "{b.title}",
            if !b.title.is_empty() {
                div { class: "stage-bh",
                    span { class: "stage-cap", "{b.title}" }
                    if !b.note.is_empty() { span { class: "stage-dim", "{b.note}" } }
                }
            }
            for (i , r) in b.rows.iter().enumerate() {
                div { key: "{i}", {row(r)} }
            }
        }
    }
}

fn diff_class(k: DiffKind) -> &'static str {
    match k {
        DiffKind::Add => "stage-dl add",
        DiffKind::Del => "stage-dl del",
        DiffKind::Hunk => "stage-dl hunk",
        DiffKind::Meta => "stage-dl meta",
        DiffKind::Ctx => "stage-dl",
    }
}

fn diff(d: &DiffBlock) -> Element {
    rsx! {
        div { class: "stage-blk fill", role: "group", aria_label: "diff",
            div { class: "stage-bh",
                span { class: "stage-cap", "{d.head}" }
                span { class: "stage-path", "{d.path}" }
                span { class: "stage-add", "+{d.add}" }
                span { class: "stage-del", "−{d.del}" }
            }
            div { class: "stage-diff", role: "log",
                for (i , l) in d.lines.iter().enumerate() {
                    div { key: "{i}", class: diff_class(l.kind), "{l.text}" }
                }
            }
        }
        div { class: "stage-foot", role: "status", "{d.foot}" }
    }
}

fn card(c: &OtherCard) -> Element {
    rsx! {
        div {
            class: if c.tone == CardTone::Ready { "stage-dec okc stage-prcard" } else { "stage-dec warn stage-prcard" },
            role: "group",
            aria_label: "{c.head}",
            div { class: "stage-bh",
                span { class: "stage-cap", "{c.head}" }
                span { class: "stage-dim", "{c.age}" }
            }
            for (i , l) in c.lines.iter().enumerate() {
                div { key: "{i}", class: if i == 0 { "stage-qn" } else { "stage-line-t" }, "{l}" }
            }
        }
    }
}

fn block(b: &OtherBlock) -> Element {
    match b {
        OtherBlock::List(l) => list(l),
        OtherBlock::Diff(d) => diff(d),
        OtherBlock::Card(c) => card(c),
    }
}

/// The body of a run, config change or Neil item pane: the main column and, with room, the
/// right column (`right_px` wide); compact, one column with the cards first.
#[component]
pub fn OtherBody(vm: OtherPaneVm, compact: bool, right_px: u32) -> Element {
    rsx! {
        div { class: "stage-pbody",
            if compact {
                div { class: "stage-main",
                    for (i , b) in vm.side.iter().enumerate() { div { key: "s{i}", {block(b)} } }
                    for (i , b) in vm.main.iter().enumerate() { div { key: "m{i}", {block(b)} } }
                }
            } else {
                div { class: "stage-main",
                    for (i , b) in vm.main.iter().enumerate() { div { key: "m{i}", {block(b)} } }
                }
                if !vm.side.is_empty() {
                    div {
                        class: "stage-side",
                        style: if right_px > 0 { format!("width: {right_px}px;") } else { String::new() },
                        for (i , b) in vm.side.iter().enumerate() { div { key: "s{i}", {block(b)} } }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::pr_pane::DiffLine;
    use blitz_dom::Document as _;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    /// Which of the three bodies the host draws (set by the test between polls).
    static KIND: GlobalSignal<u8> = Signal::global(|| 0);

    fn vm(kind: u8) -> OtherPaneVm {
        let list = |title: &str, rows: Vec<OtherRow>| {
            OtherBlock::List(ListBlock {
                title: title.into(),
                note: String::new(),
                rows,
            })
        };
        let card = |head: &str| {
            OtherBlock::Card(OtherCard {
                tone: CardTone::Warn,
                head: head.into(),
                age: "since 3m ago".into(),
                lines: vec!["one".into(), "two".into()],
            })
        };
        let (main, side) = match kind {
            0 => (
                vec![
                    list(
                        "Steps · 1",
                        vec![OtherRow::Step {
                            name: "publish".into(),
                            status: "failed".into(),
                        }],
                    ),
                    list("Output", vec![OtherRow::Warn("exit 1".into())]),
                ],
                vec![
                    card("Failed"),
                    list(
                        "Run facts",
                        vec![OtherRow::Fact("Trigger".into(), "event".into())],
                    ),
                ],
            ),
            1 => (
                vec![OtherBlock::Diff(DiffBlock {
                    head: "Config".into(),
                    path: "neil.toml".into(),
                    add: 1,
                    del: 1,
                    lines: vec![
                        DiffLine {
                            kind: DiffKind::Del,
                            text: "-a = 1".into(),
                            hit: false,
                        },
                        DiffLine {
                            kind: DiffKind::Add,
                            text: "+a = 2".into(),
                            hit: false,
                        },
                    ],
                    foot: "That is the whole change.".into(),
                })],
                vec![card("Keep or discard")],
            ),
            _ => (
                vec![list(
                    "What is wrong",
                    vec![OtherRow::Text("Restart needed".into())],
                )],
                vec![card("Neil needs a fix")],
            ),
        };
        OtherPaneVm {
            id: "x".into(),
            main,
            side,
        }
    }

    #[component]
    fn Host() -> Element {
        rsx! { div { id: "host", OtherBody { vm: vm(KIND()), compact: false, right_px: 400 } } }
    }

    /// One component for a run, a config change and a Neil item: the body redraws for each
    /// kind and keeps nothing of the one before (release builds merge identical components,
    /// PLAN §0 rule 4), and a small tree stays small.
    #[test]
    fn the_other_body_redraws_for_each_kind() {
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        for (kind, word, gone) in [
            (0u8, "Steps · 1", "neil.toml"),
            (1, "+a = 2", "Steps · 1"),
            (2, "Restart needed", "+a = 2"),
            (0, "Run facts", "Restart needed"),
        ] {
            doc.vdom.in_runtime(|| *KIND.write() = kind);
            doc.poll(None);
            let got = {
                let d = doc.inner.borrow();
                let id = d.query_selector("#host").unwrap().expect("the host");
                d.get_node(id).unwrap().outer_html()
            };
            assert!(got.contains(word), "{kind}: {word} missing in {got}");
            assert!(!got.contains(gone), "{kind}: {gone} kept in {got}");
            let nodes = got.matches("<div").count() + got.matches("<span").count();
            assert!(nodes <= 200, "{nodes} nodes");
        }
    }
}
