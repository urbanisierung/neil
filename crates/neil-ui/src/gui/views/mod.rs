//! Bodies of the hub views other than Sessions (plan 3 §3.1): list | detail | inspector,
//! drawn from [`crate::views::Screen`].
//!
//! Every view renders through the one [`ViewScreen`] component. Do not add per-view wrapper
//! components with identical bodies: the release build (fat LTO) merges identical functions,
//! so dioxus sees one render function, fails to memoize the differently typed props and
//! re-renders the old view (switching 2 → 3 kept showing 2). A view with its own body must
//! render different code, and `every_view_switch_redraws_the_body` must pass in release.
//!
//! A stage lens that shows a hub view (stage-spec §9.5: pull requests, Feed, Ledger, Diary,
//! Settings) draws through the same [`body`] and the same [`ViewScreen`]: the app hands it
//! `views::screen` of the view the lens shows (`stage::hub_lens`), so a lens is no new
//! component and no wrapper with an equal body.

use super::widgets::{Empty, PromptBar, TextField};
use crate::Action;
use crate::views::{DetailLine, LineStyle, Screen};
use dioxus::prelude::*;

/// The body of view `screen.view` (never Sessions).
pub fn body(
    screen: Screen,
    inspector: bool,
    chart_w: f32,
    theme: crate::chart::Theme,
    onaction: EventHandler<Action>,
) -> Element {
    rsx! { ViewScreen { screen, inspector, chart_w, theme, onaction } }
}

/// The shared three panes: the list (with its filter line and error line), the detail, and
/// the inspector when the window is wide enough.
#[component]
pub fn ViewScreen(
    screen: Screen,
    inspector: bool,
    chart_w: f32,
    theme: crate::chart::Theme,
    onaction: EventHandler<Action>,
) -> Element {
    // Rows are keyboard-driven (j/k, enter); only the prompt's choices take a click.
    let label = screen.label;
    rsx! {
        div { class: "body view-{screen.name}",
            div { class: "left",
                div { class: "section-label", "{label}" }
                if let Some(e) = screen.error.clone() {
                    div { class: "view-error", "{e}" }
                }
                if let Some(f) = screen.filter.clone() {
                    div { class: if screen.editing { "view-filter on" } else { "view-filter" },
                        span { class: "view-filter-label", "/" }
                        if screen.editing {
                            TextField { edit: f, cols: 40 }
                        } else {
                            span { "{f.text}" }
                        }
                    }
                }
                if let Some(e) = screen.empty.clone() {
                    Empty { state: e }
                } else {
                    div { class: "fleet", role: "list", aria_label: "{label}",
                        for r in screen.rows.iter().cloned() {
                            div {
                                class: if r.selected { "row sel" } else { "row" },
                                key: "{r.row.key}",
                                role: "listitem",
                                if r.row.header {
                                    // B34/B37: the box and the triangle are two elements; one element with
                                    // both classes drew the triangle's border as a 26 px grey bar.
                                    span { class: "twist",
                                        span { class: if r.folded { "chev chev-right" } else { "chev chev-down" } }
                                    }
                                } else if r.row.group.is_some() {
                                    span { class: "guide" }
                                }
                                div { class: "row-text",
                                    span { class: "row-title", "{r.row.text}" }
                                    if !r.row.detail.is_empty() {
                                        span { class: "row-sub", "{r.row.detail}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "center",
                div { class: "header",
                    span { class: "header-title", "{screen.title}" }
                }
                if !screen.charts.is_empty() {
                    {strip(&screen.charts, chart_w, theme)}
                }
                div { class: "view-detail",
                    for (i, l) in screen.lines.iter().enumerate() {
                        if l.style == LineStyle::Field {
                            div { class: "view-field", key: "{i}",
                                span { class: "view-field-k", "{l.label}" }
                                span { class: "view-field-v", "{l.text}" }
                            }
                        } else {
                            div { class: "{line_class(l)}", key: "{i}", "{l.text}" }
                        }
                    }
                }
                if let Some(p) = screen.prompt.clone() {
                    PromptBar { p, onaction }
                }
            }
            if inspector && !screen.inspector.is_empty() {
                div { class: "right",
                    div { class: "section-label", "Details" }
                    // Keyed by position: a label repeats (a watched PR has one `reason`
                    // row per reason; B39).
                    for (i, (k, v)) in screen.inspector.iter().cloned().enumerate() {
                        div { class: "kv", key: "{i}",
                            span { class: "kv-k", "{k}" }
                            span { class: "kv-v", "{v}" }
                        }
                    }
                }
            }
        }
    }
}

/// CSS classes of a detail line: its style and indent level.
fn line_class(l: &DetailLine) -> String {
    let style = match l.style {
        LineStyle::Plain | LineStyle::Field => "",
        LineStyle::Title => " view-title",
        LineStyle::Meta => " view-meta",
        LineStyle::Quote => " view-quote",
        LineStyle::Note => " view-note",
    };
    format!("view-line{style} ind{}", l.indent.min(3))
}

/// Up to three charts side by side above the detail.
fn strip(charts: &[crate::chart::Chart], chart_w: f32, theme: crate::chart::Theme) -> Element {
    let n = charts.len().min(3);
    let w = ((chart_w - 16.0 * (n as f32 - 1.0)) / n as f32)
        .floor()
        .max(80.0);
    rsx! {
        div { class: "chart-strip",
            for c in charts.iter().take(3).cloned() {
                super::chart::ChartView {
                    key: "{c.key}",
                    h: if c.kind == crate::chart::Kind::Spark { 48.0 } else { 132.0 },
                    chart: c,
                    w,
                    theme,
                    cursor: None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Keymap;
    use crate::model::UiState;
    use crate::registry::ViewId;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    /// The view shown by [`Host`]; set from the test between polls.
    static VIEW: GlobalSignal<ViewId> = Signal::global(|| ViewId::Sessions);

    /// The shape of the app's main body: Sessions draws its own panes, every other view
    /// goes through [`body`].
    #[component]
    fn Host() -> Element {
        let v = VIEW();
        let screen = (v != ViewId::Sessions)
            .then(|| crate::views::screen(&UiState::default(), v, &Keymap::defaults()));
        rsx! {
            div { id: "host",
                if v == ViewId::Settings {
                    div { class: "banner", "changed" }
                }
                if let Some(scr) = screen {
                    {{
                        let cw = 600.0;
                        body(scr, false, cw, crate::chart::Theme::Dark, EventHandler::new(|_| {}))
                    }}
                } else {
                    div { class: "body",
                        div { class: "left", div { class: "section-label", "Sessions" } }
                    }
                }
            }
        }
    }

    fn html(doc: &DioxusDocument) -> String {
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("the host");
        d.get_node(id).unwrap().outer_html()
    }

    /// The body as a fresh document draws view `v`.
    fn fresh(v: ViewId) -> String {
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.vdom.in_runtime(|| *VIEW.write() = v);
        doc.initial_build();
        html(&doc)
    }

    /// Regression: switching between two non-Sessions views (2 → 3 → 4 …) must replace the
    /// body each time, not only on the first switch.
    #[test]
    fn every_view_switch_redraws_the_body() {
        use ViewId::*;
        use blitz_dom::Document as _;
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        for v in [
            Prs, Feed, Ledger, Diary, Settings, Prs, Diary, Sessions, Feed, Settings, Ledger,
        ] {
            doc.vdom.in_runtime(|| *VIEW.write() = v);
            doc.poll(None);
            let got = html(&doc);
            let want = doc.vdom.in_runtime(|| fresh(v));
            assert_eq!(got, want, "after switching to {v:?}");
        }
    }

    /// The inspector the B39 host draws: 0 has one `reason`, 1 has two.
    static INSP: GlobalSignal<usize> = Signal::global(|| 0);

    #[component]
    fn InspHost() -> Element {
        let mut scr = crate::views::screen(&UiState::default(), ViewId::Prs, &Keymap::defaults());
        scr.inspector = vec![
            ("whose".into(), "mine".into()),
            ("ready".into(), "no".into()),
        ];
        for n in 0..=INSP() {
            scr.inspector.push(("reason".into(), format!("reason {n}")));
        }
        rsx! { div { id: "host", {body(scr, true, 600.0, crate::chart::Theme::Dark, EventHandler::new(|_| {}))} } }
    }

    /// B39: a watched PR with two reasons has two `reason` rows in Details. Moving onto
    /// it (`j` in the PR lens) must not panic with "keyed siblings must each have a
    /// unique key".
    #[test]
    fn details_rows_with_a_repeated_label_draw_and_redraw() {
        use blitz_dom::Document as _;
        let mut doc = DioxusDocument::new(VirtualDom::new(InspHost), DocumentConfig::default());
        doc.initial_build();
        for n in [1, 0, 1] {
            doc.vdom.in_runtime(|| *INSP.write() = n);
            doc.poll(None);
            let page = html(&doc);
            assert_eq!(page.matches("reason ").count(), n + 1, "{page}");
        }
    }

    /// Which hosted ask [`AskHost`] shows: 0 is A, 1 is B (both yes/no, the same kind).
    static ASK: GlobalSignal<usize> = Signal::global(|| 0);
    const ASKS: [&str; 2] = [
        "Drop the legacy token table? (y/n)\n",
        "Rotate the signing key tonight? (y/n)\n",
    ];

    const NOW: i64 = 2_000_000_000;

    /// Two hosted asks, as the reducer has them.
    fn world() -> (
        neil_core::config::Config,
        Vec<neil_board::SessionView>,
        UiState,
    ) {
        use crate::stage::{queue, reach::SourceAsOf};
        use neil_board::SessionView;
        use neil_core::{Light, config::Config};
        use neil_rules::SessionFacts;
        let cfg: Config =
            neil_core::config::load_str(include_str!("../../../../../examples/neil.toml")).unwrap();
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
        queue::refresh(&mut st, &views, NOW);
        (cfg, views, st)
    }

    /// The stage `Pane` for hosted ask `n` (PLAN rule 4: one component for every object).
    fn ask_vm(n: usize) -> crate::stage::pane::PaneVm {
        use crate::stage::{ObjectRef, Pane, StageKind, pane};
        let (cfg, views, mut st) = world();
        st.stage_vm.panes = vec![Pane::new(
            ObjectRef::Session(views[n].facts.id.clone()),
            StageKind::Triage,
        )];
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

    /// The order of the two panes of [`PanesHost`]: 0 is A then B, 1 is B then A; the pane
    /// in focus is the first.
    static ORDER: GlobalSignal<usize> = Signal::global(|| 0);

    /// The two panes of a Focus stage at 1600 px, as the window draws them: the same kind
    /// of object twice, each keyed by its object.
    fn two_panes(order: usize) -> Vec<crate::stage::pane::PaneScreen> {
        let ids = |views: &[neil_board::SessionView]| {
            vec![
                views[order].facts.id.clone(),
                views[1 - order].facts.id.clone(),
            ]
        };
        panes_of(ids, 1600.0)
    }

    /// The panes of a Focus stage of `width` px over the sessions `pick` names.
    fn panes_of(
        pick: impl Fn(&[neil_board::SessionView]) -> Vec<neil_core::SessionId>,
        width: f32,
    ) -> Vec<crate::stage::pane::PaneScreen> {
        use crate::stage::{ObjectRef, Pane, StageKind, pane};
        let (cfg, views, mut st) = world();
        let ids = pick(&views);
        st.win_w = width;
        st.stage_vm.kind = StageKind::Focus;
        st.stage_vm.panes = ids
            .iter()
            .map(|id| Pane::new(ObjectRef::Session(id.clone()), StageKind::Focus))
            .collect();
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
        // The pane out of the focus draws the snapshot the window keeps for it (§8).
        let mut snaps = crate::stage::snapshots::Snaps::default();
        for id in crate::stage::snapshots::background_sessions(&st) {
            let term = screen(&id).map(|text| crate::TermSnap {
                html: format!("<pre>{text}</pre>"),
                text,
                ..Default::default()
            });
            snaps.put(&id, term, crate::stage::snapshots::Gen::Known(1), 0);
        }
        let src = pane::PaneSrc {
            snaps: Some(&snaps),
            ..Default::default()
        };
        pane::screens_with(&st, &ctx, &src, st.win_w, NOW)
    }

    #[component]
    fn PanesHost() -> Element {
        let panes = two_panes(ORDER());
        rsx! {
            div { id: "host",
                div { class: "stage-panes",
                    for (i, p) in panes.into_iter().enumerate() {
                        div {
                            key: "{p.key}",
                            class: if i > 0 { "stage-cell sep" } else { "stage-cell" },
                            div {
                                class: if p.focused { "stage-slot focus" } else { "stage-slot" },
                                if let crate::stage::pane::StageScreen::Pane(vm) = p.screen {
                                    crate::gui::stage::Pane { vm: *vm, notice: None, onchip: EventHandler::new(|_| {}) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Three panes at 1920 px (PLAN phase 13 bench: at most 1,000 nodes). The sessions of
    /// `world()` are two, so the third pane shows the first again.
    #[component]
    fn ThreePanesHost() -> Element {
        let panes = panes_of(
            |v| {
                vec![
                    v[0].facts.id.clone(),
                    v[1].facts.id.clone(),
                    v[0].facts.id.clone(),
                ]
            },
            1920.0,
        );
        rsx! {
            div { id: "host",
                div { class: "stage-panes",
                    for (i, p) in panes.into_iter().enumerate() {
                        div {
                            key: "{i}",
                            class: if i > 0 { "stage-cell sep" } else { "stage-cell" },
                            div {
                                class: if p.focused { "stage-slot focus" } else { "stage-slot" },
                                if let crate::stage::pane::StageScreen::Pane(vm) = p.screen {
                                    crate::gui::stage::Pane { vm: *vm, notice: None, onchip: EventHandler::new(|_| {}) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn three_panes_stay_under_the_node_budget() {
        let mut doc =
            DioxusDocument::new(VirtualDom::new(ThreePanesHost), DocumentConfig::default());
        doc.initial_build();
        let got = html(&doc);
        assert_eq!(got.matches("stage-acts").count(), 3, "{got}");
        let nodes = got.matches("<div").count() + got.matches("<span").count();
        eprintln!("three panes at 1920: {nodes} nodes");
        assert!(nodes <= 1_000, "{nodes} nodes in three panes");
    }

    #[component]
    fn AskHost() -> Element {
        let vm = ask_vm(ASK());
        rsx! {
            div { id: "host",
                crate::gui::stage::Pane { vm, notice: None, onchip: EventHandler::new(|_| {}) }
            }
        }
    }

    /// Item A then item B of the same kind (two hosted yes/no asks): the pane must redraw
    /// to B, not keep A (release LTO merges identical components; PLAN §0 rule 4).
    #[test]
    fn every_view_switch_redraws_the_body_hosted_ask_a_to_b() {
        use blitz_dom::Document as _;
        let mut doc = DioxusDocument::new(VirtualDom::new(AskHost), DocumentConfig::default());
        doc.initial_build();
        let q = |n: usize| ASKS[n].trim_end().trim_end_matches(" (y/n)").to_string();
        for n in [0usize, 1, 0, 1, 1, 0] {
            doc.vdom.in_runtime(|| *ASK.write() = n);
            doc.poll(None);
            let got = html(&doc);
            assert!(got.contains(&q(n)), "ask {n} not drawn: {got}");
            assert!(!got.contains(&q(1 - n)), "ask {n} still shows the other");
            // PLAN 7.6: a Triage pane stays a small tree (<= 600 elements).
            let nodes = got.matches("<div").count() + got.matches("<span").count();
            assert!(nodes <= 600, "{nodes} nodes in the Triage pane");
            let want = {
                let mut d =
                    DioxusDocument::new(VirtualDom::new(AskHost), DocumentConfig::default());
                d.vdom.in_runtime(|| *ASK.write() = n);
                d.initial_build();
                html(&d)
            };
            // Node ids of listeners differ between an update and a fresh build.
            let strip = |s: &str| {
                let mut o = String::new();
                let mut rest = s;
                while let Some(i) = rest.find(" data-dioxus-id=\"") {
                    o.push_str(&rest[..i]);
                    let j = rest[i + 17..].find('"').unwrap();
                    rest = &rest[i + 17 + j + 1..];
                }
                o + rest
            };
            assert_eq!(strip(&got), strip(&want), "after switching to ask {n}");
        }
    }

    /// Two panes of the same kind side by side (PLAN Phase 13): each draws its own object
    /// after the order changed, and only the pane in focus has the border and the keys.
    #[test]
    fn every_view_switch_redraws_the_body_two_panes_of_one_kind() {
        use blitz_dom::Document as _;
        let mut doc = DioxusDocument::new(VirtualDom::new(PanesHost), DocumentConfig::default());
        doc.initial_build();
        let q = |n: usize| ASKS[n].trim_end().trim_end_matches(" (y/n)").to_string();
        for o in [0usize, 1, 0, 0, 1] {
            doc.vdom.in_runtime(|| *ORDER.write() = o);
            doc.poll(None);
            let got = html(&doc);
            let (first, second) = (got.find(&q(o)), got.find(&q(1 - o)));
            assert!(
                first.is_some() && second.is_some(),
                "both asks drawn: {got}"
            );
            assert!(first < second, "order {o}: the focused pane is on the left");
            assert_eq!(got.matches("stage-slot focus").count(), 1);
            assert_eq!(got.matches("stage-cell sep").count(), 1);
            // Every pane has its action row (the keys are the focused pane's chips).
            assert_eq!(got.matches("stage-acts").count(), 2, "{got}");
            // PLAN Phase 13: a pane of the stage stays a small tree.
            let nodes = got.matches("<div").count() + got.matches("<span").count();
            assert!(nodes <= 1_000, "{nodes} nodes in two panes");
            let want = {
                let mut d =
                    DioxusDocument::new(VirtualDom::new(PanesHost), DocumentConfig::default());
                d.vdom.in_runtime(|| *ORDER.write() = o);
                d.initial_build();
                html(&d)
            };
            let strip = |s: &str| {
                let mut o = String::new();
                let mut rest = s;
                while let Some(i) = rest.find(" data-dioxus-id=\"") {
                    o.push_str(&rest[..i]);
                    let j = rest[i + 17..].find('"').unwrap();
                    rest = &rest[i + 17 + j + 1..];
                }
                o + rest
            };
            assert_eq!(strip(&got), strip(&want), "after switching to order {o}");
        }
    }

    /// Focus pane 0 of `world()` at `width` px, as `pane::screen` gives it; `visit`: a
    /// short pane over it (the pane under keeps the session), `renamed`: its R6 note.
    fn focus_vm(width: f32, visit: bool, renamed: bool) -> crate::stage::pane::PaneVm {
        use crate::stage::{ObjectRef, Pane, StageKind, pane};
        let (cfg, views, mut st) = world();
        st.win_w = width;
        st.stage_vm.kind = StageKind::Focus;
        let obj = ObjectRef::Session(views[0].facts.id.clone());
        st.stage_vm.panes = vec![Pane::new(obj.clone(), StageKind::Focus)];
        st.stage_vm.focus = 0;
        if visit {
            let mut v = Pane::new(obj, StageKind::Focus);
            v.visit = true;
            v.term = false;
            v.facts = false;
            v.input.renamed = renamed;
            st.stage_vm.inset = Some(v);
        }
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
        match pane::screen(&st, &ctx, width, NOW) {
            Some(pane::StageScreen::Pane(p)) => *p,
            other => panic!("no pane: {other:?}"),
        }
    }

    #[component]
    fn FocusHost(args: (f32, bool, bool)) -> Element {
        let vm = focus_vm(args.0, args.1, args.2);
        rsx! {
            div { id: "host",
                crate::gui::stage::Pane { vm, notice: None, onchip: EventHandler::new(|_| {}) }
            }
        }
    }

    fn focus_html(args: (f32, bool, bool)) -> String {
        use blitz_dom::Document as _;
        let mut doc = DioxusDocument::new(
            VirtualDom::new_with_props(FocusHost, FocusHostProps { args }),
            DocumentConfig::default(),
        );
        doc.initial_build();
        doc.poll(None);
        html(&doc)
    }

    /// What is under the head of the pane: from the body to the end of the pane body.
    fn body_of(h: &str) -> &str {
        let a = h.find("stage-pbody").expect("a body");
        let b = h[a..].find("stage-acts").map_or(h.len(), |i| a + i);
        &h[a..b]
    }

    /// §8.2: a hosted pane in Focus draws the strip, `role=status`, labelled by its state.
    #[test]
    fn a_hosted_focus_pane_draws_the_strip_with_its_label() {
        let got = focus_html((1600.0, false, false));
        assert_eq!(got.matches("class=\"stage-strip").count(), 1, "{got}");
        assert!(got.contains("role=\"status\""), "{got}");
        let vm = focus_vm(1600.0, false, false);
        let label = vm.strip.expect("a strip").label();
        assert!(
            got.contains(&format!("aria-label=\"{label}\"")),
            "{label}: {got}"
        );
        // One strip, small: the three-pane tree stays under the budget (PLAN phase 13).
        let nodes = got.matches("<div").count() + got.matches("<span").count();
        assert!(nodes <= 1_000 / 3, "{nodes} nodes in a pane");
    }

    #[component]
    fn WatchHost(vm: crate::stage::pane::PaneVm) -> Element {
        rsx! {
            div { id: "host",
                crate::gui::stage::Pane { vm, notice: None, onchip: EventHandler::new(|_| {}) }
            }
        }
    }

    /// §8.2: the watch pane draws the same strip component: `role=status`, the label of
    /// its state (the ages), and the one key that acts now (`r check now`), no terminal.
    #[test]
    fn a_watch_pane_draws_the_strip_with_its_label() {
        use crate::stage::cloud_pane::fixture::World;
        use blitz_dom::Document as _;
        let mut w = World::ask();
        w.views[0].facts.state = "cloud_busy".into();
        w.focus();
        let vm = w.vm_at(1440.0, 900.0);
        let strip = vm.strip.clone().expect("a strip");
        assert_eq!(
            strip.text,
            "cloud 12s ago · github 41s ago · checks every 60s"
        );
        let mut doc = DioxusDocument::new(
            VirtualDom::new_with_props(WatchHost, WatchHostProps { vm }),
            DocumentConfig::default(),
        );
        doc.initial_build();
        doc.poll(None);
        let got = html(&doc);
        assert_eq!(got.matches("class=\"stage-strip").count(), 1, "{got}");
        assert!(got.contains("role=\"status\""), "{got}");
        let label = strip.label();
        assert!(
            got.contains(&format!("aria-label=\"{label}\"")),
            "{label}: {got}"
        );
        assert!(got.contains("check now"), "{got}");
        assert!(!got.contains("stage-term"), "a watch pane has no terminal");
    }

    /// §8.3: the short pane is drawn over the pane under it, which keeps its terminal and
    /// its layout (I14); the pane under says `open below` and has no short pane of its own.
    #[test]
    fn a_short_pane_draws_over_the_pane_under_it() {
        let plain = focus_html((1600.0, false, false));
        let got = focus_html((1600.0, true, false));
        assert_eq!(got.matches("stage-short").count(), 1, "{got}");
        assert!(!plain.contains("stage-short"));
        let at = got.find("stage-short").unwrap();
        let (under, over) = got.split_at(at);
        // The pane under: same body, same terminal as without the visit.
        assert_eq!(
            body_of(under).matches("stage-term").count(),
            body_of(&plain).matches("stage-term").count()
        );
        // (listener node ids differ between two builds)
        let ids = |s: &str| {
            let mut o = String::new();
            let mut rest = s;
            while let Some(i) = rest.find(" data-dioxus-id=\"") {
                o.push_str(&rest[..i]);
                let j = rest[i + 17..].find('"').unwrap();
                rest = &rest[i + 17 + j + 1..];
            }
            o + rest
        };
        assert_eq!(
            ids(body_of(under)),
            ids(body_of(&plain)),
            "the pane under moved"
        );
        assert!(over.contains("stage-term"), "the short pane has its lines");
        assert!(over.contains("height: 320px"), "{over}");
        assert!(!over.contains("stacked"), "{over}");
        // One strip, the pane under's; the short pane has none.
        assert_eq!(got.matches("class=\"stage-strip").count(), 1);
        assert!(got.contains("aria-label=\"visit\""));
        assert!(!plain.contains("aria-label=\"visit\""));
    }

    /// §4.4: under 560 px the short pane is stacked, about 340 high.
    #[test]
    fn a_short_pane_under_560_px_is_stacked() {
        let got = focus_html((500.0, true, false));
        assert!(got.contains("stage-short stacked"), "{got}");
        assert!(got.contains("height: 340px"), "{got}");
        let wide = focus_html((1600.0, true, false));
        assert!(!wide.contains("stage-short stacked"));
        // The note of a visit on a renamed item is drawn, once.
        assert!(!got.contains(crate::stage::visit::RENAMED_NOTE));
        let n = focus_html((1600.0, true, true));
        assert_eq!(
            n.matches(crate::stage::visit::RENAMED_NOTE).count(),
            1,
            "{n}"
        );
    }
}
