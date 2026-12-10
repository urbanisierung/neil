//! The pull-request pane body (stage-spec §6.1, §6.3, §17 rows 16 and 17; PLAN task 14.3).
//! Mapping only: every word, count and page comes from `crate::stage::pr_pane::PrPaneVm`.
//!
//! One `PrBody` component for the whole body of the pane (PLAN §0 rule 4); the enums
//! inside decide the main column (a state, an evidence page, a diff page) and the cards.
//! The head, the notice, the confirm and the action row are the `Pane` component's.
use crate::stage::pr_pane::{
    CardTone, DiffKind, EvBlock, EvRow, PrMain, PrPaneVm, ReadyCard, RefusedCard,
};
use dioxus::prelude::*;

fn bucket_class(b: &str) -> &'static str {
    match b {
        "pass" => "stage-res ok",
        "fail" | "cancel" => "stage-res bad",
        "pending" => "stage-res run",
        _ => "stage-res",
    }
}

fn ev_row(r: &EvRow) -> Element {
    match r {
        EvRow::Text(t) => rsx! { div { class: "stage-line-t", "{t}" } },
        EvRow::File {
            path,
            add,
            del,
            opened,
        } => rsx! {
            div { class: "stage-tr",
                span { class: if *opened { "stage-prseen on" } else { "stage-prseen" }, if *opened { "●" } else { "○" } }
                span { class: "stage-path", "{path}" }
                span { class: "stage-add", "+{add}" }
                span { class: "stage-del", "−{del}" }
            }
        },
        EvRow::Check { name, bucket } => rsx! {
            div { class: "stage-tr",
                span { class: bucket_class(bucket), "{bucket}" }
                span { class: "stage-path", "{name}" }
            }
        },
        EvRow::Comment { author, text } => rsx! {
            div { class: "stage-tr tall",
                span { class: "stage-sha", "{author}" }
                span { class: "stage-path", "{text}" }
            }
        },
        EvRow::Commit {
            sha,
            headline,
            author,
        } => rsx! {
            div { class: "stage-tr",
                span { class: "stage-sha", "{sha}" }
                span { class: "stage-path", "{headline}" }
                span { class: "stage-dim", "{author}" }
            }
        },
        EvRow::More(t) => rsx! { div { class: "stage-tr", span { class: "stage-dim", "{t}" } } },
    }
}

fn ev_block(b: &EvBlock) -> Element {
    rsx! {
        div { class: "stage-blk", role: "group", aria_label: "{b.title}",
            div { class: "stage-cap", "{b.title}" }
            for (i , r) in b.rows.iter().enumerate() {
                div { key: "{i}", {ev_row(r)} }
            }
        }
    }
}

fn diff_class(k: DiffKind, hit: bool) -> &'static str {
    match (k, hit) {
        (DiffKind::Add, false) => "stage-dl add",
        (DiffKind::Add, true) => "stage-dl add hit",
        (DiffKind::Del, false) => "stage-dl del",
        (DiffKind::Del, true) => "stage-dl del hit",
        (DiffKind::Hunk, _) => "stage-dl hunk",
        (DiffKind::Meta, _) => "stage-dl meta",
        (DiffKind::Ctx, false) => "stage-dl",
        (DiffKind::Ctx, true) => "stage-dl hit",
    }
}

fn main_col(m: &PrMain) -> Element {
    match m {
        PrMain::State { text, warn } => rsx! {
            div { class: "stage-blk", role: "status",
                div { class: if *warn { "stage-warn" } else { "stage-dim" }, "{text}" }
            }
        },
        PrMain::Evidence { note, blocks, foot } => rsx! {
            if let Some(n) = note { div { class: "stage-warn", role: "status", "{n}" } }
            for (i , b) in blocks.iter().enumerate() {
                div { key: "{i}", {ev_block(b)} }
            }
            div { class: "stage-foot", role: "status", "{foot}" }
        },
        PrMain::Diff {
            head,
            path,
            add,
            del,
            lines,
            foot,
            find,
        } => rsx! {
            div { class: "stage-blk fill", role: "group", aria_label: "diff",
                div { class: "stage-bh",
                    span { class: "stage-cap", "{head}" }
                    span { class: "stage-path", "{path}" }
                    span { class: "stage-add", "+{add}" }
                    span { class: "stage-del", "−{del}" }
                }
                if let Some(q) = find {
                    div { class: "stage-fld", role: "search", aria_label: "search the diff", "/ {q}" }
                }
                div { class: "stage-diff", role: "log",
                    for (i , l) in lines.iter().enumerate() {
                        div { key: "{i}", class: diff_class(l.kind, l.hit), "{l.text}" }
                    }
                }
            }
            div { class: "stage-foot", role: "status", "{foot}" }
        },
    }
}

fn ready_card(c: &ReadyCard) -> Element {
    rsx! {
        div {
            class: if c.tone == CardTone::Ready { "stage-dec okc stage-prcard" } else { "stage-dec warn stage-prcard" },
            role: "group",
            aria_label: "{c.head}",
            div { class: "stage-cap", "{c.head}" }
            for (i , l) in c.lines.iter().enumerate() { div { key: "{i}", class: "stage-line-t", "{l}" } }
            div { class: "stage-will", role: "status", "{c.opened}" }
        }
    }
}

fn refused_card(r: &RefusedCard) -> Element {
    rsx! {
        div { class: "stage-dec warn stage-prcard", role: "alert", aria_label: "{r.head}",
            div { class: "stage-cap warn", "{r.head}" }
            div { class: "stage-qn", "{r.reason}" }
            div { class: "stage-dim", "{r.note}" }
        }
    }
}

fn side(vm: &PrPaneVm) -> Element {
    rsx! {
        if let Some(r) = vm.refused.as_ref() { {refused_card(r)} }
        {ready_card(&vm.card)}
        div { class: "stage-blk w", role: "group", aria_label: "checks",
            div { class: "stage-cap", "{vm.checks_head}" }
            for (i , c) in vm.checks.iter().enumerate() {
                div { key: "{i}", class: "stage-tr",
                    span { class: bucket_class(&c.bucket), "{c.bucket}" }
                    span { class: "stage-path", "{c.name}" }
                }
            }
        }
        div { class: "stage-blk w", role: "group", aria_label: "review",
            div { class: "stage-cap", "{vm.review_head}" }
            if vm.reviewers.is_empty() { div { class: "stage-dim", "No review yet." } }
            for (i , r) in vm.reviewers.iter().enumerate() {
                div { key: "{i}", class: "stage-tr",
                    span { class: "stage-path", "{r.author}" }
                    span { class: "stage-dim", "{r.state}" }
                }
            }
        }
        div { class: "stage-blk w", role: "group", aria_label: "policy",
            div { class: "stage-cap", "Policy" }
            div { class: "stage-prtags",
                for (i, t) in vm.policy.iter().enumerate() { span { key: "{i}", class: "stage-prtag", "{t}" } }
            }
        }
    }
}

/// The body of a pull request pane: the main column and, with room, the right column
/// (`right_px` wide); compact, one column with the cards first.
#[component]
pub fn PrBody(vm: PrPaneVm, compact: bool, right_px: u32) -> Element {
    rsx! {
        div { class: "stage-pbody",
            if compact {
                div { class: "stage-main",
                    if let Some(r) = vm.refused.as_ref() { {refused_card(r)} }
                    {ready_card(&vm.card)}
                    {main_col(&vm.main)}
                }
            } else {
                div { class: "stage-main", {main_col(&vm.main)} }
                div {
                    class: "stage-side",
                    style: if right_px > 0 { format!("width: {right_px}px;") } else { String::new() },
                    {side(&vm)}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::UiState,
        stage::{ObjectRef, Pane, StageKind, pr_pane},
        views::prs::{Data, RepoPolicy, Watched},
    };
    use blitz_dom::Document as _;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    /// The view of the pane: (pull request, mode) set by the test between polls.
    static MODE: GlobalSignal<(u64, u8)> = Signal::global(|| (301, 0));

    fn vm(pr: u64, mode: u8) -> PrPaneVm {
        let mut st = UiState::default();
        st.hub.data.prs = Data {
            watched: [(301, false, true), (302, true, true), (303, false, false)]
                .iter()
                .map(|(n, mine, ready)| Watched {
                    repo: "acme/api".into(),
                    number: *n,
                    title: format!("pr {n}"),
                    author: "alice".into(),
                    mine: *mine,
                    ready: *ready,
                    reasons: if *ready {
                        vec![]
                    } else {
                        vec!["behind base".into()]
                    },
                    head_sha: format!("{:07x}{:033x}", n * 7919 + 4242, n),
                    url: String::new(),
                    label: "team".into(),
                })
                .collect(),
            policies: vec![RepoPolicy {
                repo: "acme/api".into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            }],
            now: 1,
            ..Default::default()
        };
        let id = format!("acme/api#{pr}");
        st.stage_vm.panes = vec![Pane::new(ObjectRef::Pr(id.clone()), StageKind::Triage)];
        st.stage_vm.focus = 0;
        if mode != 3 {
            st.stage_vm
                .pr
                .finish(&id, Ok(pr_pane::demo_detail("acme/api", pr)), 1);
        }
        let p = &mut st.stage_vm.panes[0];
        p.pr.diff = mode == 1;
        p.pr.page = usize::from(mode == 2);
        pr_pane::vm(&st).expect("the pane of a pull request")
    }

    #[component]
    fn Host() -> Element {
        let (pr, mode) = MODE();
        rsx! { div { id: "host", PrBody { vm: vm(pr, mode), compact: false, right_px: 400 } } }
    }

    fn html(doc: &DioxusDocument) -> String {
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("the host");
        d.get_node(id).unwrap().outer_html()
    }

    /// One component for every pull request and every state of the main column: the body
    /// redraws when the pull request or the mode changes (release builds merge identical
    /// components, PLAN §0 rule 4), and a small tree stays small.
    #[test]
    fn the_pull_request_body_redraws_for_each_pull_request_and_mode() {
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        for (pr, mode, word) in [
            (301, 0, "Evidence page 1 of "),
            (301, 1, "file 1 of 23"),
            (301, 2, "Evidence page 2 of "),
            (302, 0, "Yours, ready to merge"),
            (303, 0, "To review"),
            (301, 3, "Loading the pull request…"),
            (301, 0, "Ready to approve"),
        ] {
            doc.vdom.in_runtime(|| *MODE.write() = (pr, mode));
            doc.poll(None);
            let got = html(&doc);
            assert!(got.contains(word), "{pr} {mode}: {word} missing in {got}");
            assert!(got.contains("opened"), "{pr} {mode}");
            let nodes = got.matches("<div").count() + got.matches("<span").count();
            assert!(nodes <= 600, "{nodes} nodes");
        }
    }

    /// What the kind-change host puts on the stage: `Ok(n)` the hosted ask `n`, `Err(n)`
    /// the pull request `acme/api#n`.
    static ITEM: GlobalSignal<Result<usize, u64>> = Signal::global(|| Ok(0));
    const ASKS: [&str; 2] = [
        "Drop the legacy token table? (y/n)\n",
        "Rotate the signing key tonight? (y/n)\n",
    ];

    /// The stage `Pane` for the item on the stage (PLAN rule 4: one component for every kind).
    fn stage_vm_of(item: Result<usize, u64>) -> crate::stage::pane::PaneVm {
        use crate::stage::{pane, queue, reach::SourceAsOf};
        use neil_board::SessionView;
        use neil_core::{Light, config::Config};
        use neil_rules::SessionFacts;
        const NOW: i64 = 2_000_000_000;
        let cfg: Config =
            neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap();
        let views: Vec<SessionView> = ["a", "b"]
            .iter()
            .map(|id| SessionView {
                facts: SessionFacts {
                    id: id.parse().unwrap(),
                    repo: Some("acme/api".into()),
                    status: "running".into(),
                    state: "needs_me".into(),
                    light: Light::Red,
                    age_secs: 125,
                    unread: 0,
                    context: None,
                    blocked_children: 0,
                },
                parent: None,
                title: format!("title of {id}"),
                overlay: Default::default(),
                prs: vec![],
                archived: false,
                attention: vec![],
                profile: "default".into(),
                cloud_session_id: None,
                location: Default::default(),
                agent: Default::default(),
                discovered: false,
                subagents: vec![],
                branch: Some("fix/tokens".into()),
                status_child: false,
                last_change: NOW - 5000,
                last_seen: None,
                work_dir: None,
                checkout: None,
                clone_plan: None,
            })
            .collect();
        let mut st = UiState {
            source_as_of: SourceAsOf {
                cloud: Some(NOW),
                github: Some(NOW),
            },
            stage_clock: NOW,
            ..Default::default()
        };
        st.hub.data.prs = Data {
            watched: [301u64, 304]
                .iter()
                .map(|n| Watched {
                    repo: "acme/api".into(),
                    number: *n,
                    title: format!("pr {n}"),
                    author: "alice".into(),
                    mine: false,
                    ready: true,
                    reasons: vec![],
                    head_sha: format!("{:07x}{:033x}", n * 7919 + 4242, n),
                    url: String::new(),
                    label: "team".into(),
                })
                .collect(),
            policies: vec![RepoPolicy {
                repo: "acme/api".into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            }],
            now: 1,
            ..Default::default()
        };
        queue::refresh(&mut st, &views, NOW);
        let obj = match item {
            Ok(n) => ObjectRef::Session(views[n].facts.id.clone()),
            Err(n) => {
                let id = format!("acme/api#{n}");
                st.stage_vm
                    .pr
                    .finish(&id, Ok(pr_pane::demo_detail("acme/api", n)), 1);
                ObjectRef::Pr(id)
            }
        };
        st.stage_vm.panes = vec![Pane::new(obj, StageKind::Triage)];
        st.stage_vm.focus = 0;
        let screen = |id: &neil_core::SessionId| {
            let i = views.iter().position(|v| &v.facts.id == id)?;
            Some(ASKS[i].to_string())
        };
        let ctx = crate::ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| true,
            view: &|id| views.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &screen,
            now: NOW,
        };
        match pane::screen(&st, &ctx, 1200.0, NOW) {
            Some(pane::StageScreen::Pane(p)) => *p,
            other => panic!("no pane: {other:?}"),
        }
    }

    #[component]
    fn KindHost() -> Element {
        let vm = stage_vm_of(ITEM());
        rsx! {
            div { id: "host",
                crate::gui::stage::Pane { vm, notice: None, onchip: EventHandler::new(|_| {}) }
            }
        }
    }

    /// The item on the stage changes kind (session, pull request, session, other pull
    /// request, other session): the pane redraws to the new kind and keeps nothing of the
    /// old one (release LTO merges identical components; PLAN §0 rule 4, risk table).
    #[test]
    fn every_view_switch_redraws_the_body_kind_change_session_pr_session() {
        let mut doc = DioxusDocument::new(VirtualDom::new(KindHost), DocumentConfig::default());
        doc.initial_build();
        let q = |n: usize| ASKS[n].trim_end().trim_end_matches(" (y/n)").to_string();
        for item in [
            Ok(0usize),
            Err(301),
            Ok(0),
            Err(301),
            Err(304),
            Err(301),
            Ok(1),
            Err(304),
            Ok(1),
            Ok(0),
        ] {
            doc.vdom.in_runtime(|| *ITEM.write() = item);
            doc.poll(None);
            let got = html(&doc);
            match item {
                Ok(n) => {
                    assert!(got.contains(&q(n)), "ask {n} not drawn: {got}");
                    assert!(!got.contains(&q(1 - n)), "ask {n} shows the other");
                    assert!(!got.contains("PULL REQUEST"), "{item:?}: PR head kept");
                    assert!(
                        !got.contains("stage-foot"),
                        "{item:?}: PR evidence foot kept"
                    );
                    assert!(!got.contains("acme/api#30"), "{item:?}: PR number kept");
                }
                Err(n) => {
                    assert!(got.contains("PULL REQUEST"), "{item:?}: PR head missing");
                    assert!(
                        got.contains("stage-foot"),
                        "{item:?}: evidence foot missing"
                    );
                    assert!(got.contains(&format!("{n}")), "{item:?}: number missing");
                    let other = if n == 301 { "304" } else { "301" };
                    assert!(!got.contains(other), "{item:?}: shows PR {other}");
                    assert!(!got.contains("(y/n)"), "{item:?}: session question kept");
                    assert!(!got.contains("Drop the legacy"), "{item:?}: ask kept");
                    assert!(!got.contains("Rotate the signing"), "{item:?}: ask kept");
                }
            }
            let nodes = got.matches("<div").count() + got.matches("<span").count();
            assert!(nodes <= 600, "{nodes} nodes");
        }
    }
}
