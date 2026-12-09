//! "What can I do": model rows, filter, keys, palette entry, chord (discoverability §1).
mod common;
use common::*;
use neil_core::capabilities::{ALL, Ctx};
use neil_ui::{
    Action, CAPABILITIES_KEY, Cmd, KeyChord, Keymap, Mode, ReduceCtx, UiState, capabilities as cap,
    default_bindings, palette, reduce,
};

fn rows() -> Vec<cap::Row> {
    let c = cfg();
    let ctx = Ctx {
        cfg: &c,
        checklist: None,
        workflows: 0,
        tools: 0,
        plugins: 0,
    };
    cap::rows(&ctx, None)
}

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

fn key(ui: &mut cap::CapUi, s: &str) -> Vec<Action> {
    cap::reduce(ui, cap::CapEvent::Key(k(s)))
}

#[test]
fn every_registry_entry_has_a_row_with_status_and_origin() {
    let r = rows();
    assert_eq!(r.len(), ALL.len());
    for (row, c) in r.iter().zip(ALL) {
        assert_eq!(row.id, c.id);
        assert!(
            !row.status.is_empty() && !row.light.is_empty(),
            "{}",
            row.id
        );
        assert_eq!(row.origin, "default");
        assert!(!row.status_text().is_empty());
    }
}

#[test]
fn origin_comes_from_the_first_section() {
    use neil_core::config::{Layer, Origins};
    let first = ALL.iter().find(|c| !c.sections.is_empty()).unwrap();
    let mut o = Origins::default();
    let mut t = toml::Table::new();
    t.insert(
        first.sections[0].into(),
        toml::Value::Table(toml::Table::new()),
    );
    o.push(Layer::User, "/u/neil.toml".into(), t);
    let c = cfg();
    let ctx = Ctx {
        cfg: &c,
        checklist: None,
        workflows: 0,
        tools: 0,
        plugins: 0,
    };
    let r = cap::rows(&ctx, Some(&o));
    assert_eq!(r.iter().find(|r| r.id == first.id).unwrap().origin, "user");
}

#[test]
fn filter_is_case_insensitive_over_title_summary_and_id() {
    let r = rows();
    let one = &r[0];
    assert!(
        cap::filtered(&r, &one.id.to_uppercase())
            .iter()
            .any(|x| x.id == one.id)
    );
    assert!(
        cap::filtered(&r, &one.title.to_uppercase())
            .iter()
            .any(|x| x.id == one.id)
    );
    let word = one
        .summary
        .split_whitespace()
        .next()
        .unwrap()
        .to_uppercase();
    assert!(cap::filtered(&r, &word).iter().any(|x| x.id == one.id));
    assert!(cap::filtered(&r, "zzzz-no-such").is_empty());
    assert_eq!(cap::filtered(&r, "  ").len(), r.len());
}

#[test]
fn enter_runs_the_primary_action_and_closes() {
    let mut ui = cap::CapUi::new(rows());
    let want = ui.selected().unwrap().action.clone();
    assert_eq!(key(&mut ui, "enter"), vec![want]);
    assert!(ui.closed);
}

#[test]
fn typing_filters_only_after_slash_and_esc_steps_back() {
    let mut ui = cap::CapUi::new(rows());
    let all = ui.visible().len();
    cap::reduce(&mut ui, cap::CapEvent::Type("x".into()));
    assert_eq!(ui.visible().len(), all);
    key(&mut ui, "/");
    cap::reduce(&mut ui, cap::CapEvent::Type("zzzz-no-such".into()));
    assert!(ui.visible().is_empty());
    assert!(cap::view(&ui).empty.is_some());
    key(&mut ui, "esc");
    assert_eq!(ui.visible().len(), all);
    assert!(!ui.closed);
    key(&mut ui, "esc");
    assert!(ui.closed);
}

#[test]
fn configure_keys_name_the_row_or_everything() {
    let mut ui = cap::CapUi::new(rows());
    let id = ui.selected().unwrap().id;
    assert_eq!(
        key(&mut ui, "c"),
        vec![Action::ConfigureWithClaude(Some(id))]
    );
    assert_eq!(
        key(&mut ui, "shift+c"),
        vec![Action::ConfigureWithClaude(None)]
    );
    assert_eq!(
        cap::prompt_command(Some("a.b")),
        "neil config prompt --item a.b"
    );
}

#[test]
fn view_is_paged_and_groups_have_titles() {
    let mut ui = cap::CapUi::new(rows());
    let v = cap::view(&ui);
    let shown: usize = v.groups.iter().map(|g| g.rows.len()).sum();
    assert_eq!(shown, cap::PAGE.min(ALL.len()));
    assert!(v.groups.iter().all(|g| !g.title.is_empty()));
    ui.cursor = ui.visible().len() - 1;
    assert!(cap::view(&ui).marker.is_some());
    assert!(
        cap::view(&ui)
            .groups
            .iter()
            .any(|g| g.rows.iter().any(|r| r.cursor))
    );
}

#[test]
fn palette_lists_what_can_i_do() {
    let c = cfg();
    let items = palette::snapshot(&UiState::default(), &c, None, None, 0);
    let it = items
        .iter()
        .find(|p| p.label == "What can I do")
        .expect("entry");
    assert_eq!(it.action, Action::OpenCapabilities);
}

#[test]
fn chord_resolves_without_conflict_and_the_action_opens_the_overlay() {
    let ch = k(CAPABILITIES_KEY);
    assert_eq!(
        Keymap::defaults().resolve(&ch, &Mode::Normal),
        Some(Action::OpenCapabilities)
    );
    assert_eq!(
        default_bindings()
            .iter()
            .filter(|(key, _)| k(key) == ch)
            .count(),
        1
    );
    assert_eq!(
        Action::parse("open_capabilities"),
        Some(Action::OpenCapabilities)
    );
    let c = cfg();
    let mut st = UiState::default();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let cmds = reduce(&mut st, Action::OpenCapabilities, &ctx);
    assert!(matches!(cmds.as_slice(), [Cmd::OpenCapabilities]));
    let cmds = reduce(&mut st, Action::ConfigureWithClaude(Some("x.y")), &ctx);
    assert!(matches!(
        cmds.as_slice(),
        [Cmd::ConfigureWithClaude(Some("x.y"))]
    ));
}

#[test]
fn help_footer_links_to_it() {
    let c = cfg();
    let v = neil_ui::help::view(&Keymap::defaults(), &c, "", 0, 900.0);
    assert!(v.hints.iter().any(|h| h.label == "what can I do"));
}

#[test]
fn help_overlay_has_both_tabs_and_the_capabilities_tab_lists_every_row() {
    use neil_ui::help::{self, HelpTab};
    let c = cfg();
    let km = Keymap::defaults();
    let v = help::view(&km, &c, "", 0, 900.0);
    let labels: Vec<_> = v.tabs.iter().map(|t| (t.label, t.active)).collect();
    assert_eq!(labels, [("Keys", true), ("What can I do", false)]);
    assert_eq!(v.tabs[1].action, Action::OpenCapabilities);
    assert_eq!(
        help::tabs(HelpTab::Capabilities)[0].action,
        Action::OpenHelp
    );
    // The Stage sheet has three tabs: the tasks first (F1), the keys, the overview.
    let three: Vec<_> = help::stage_tabs(HelpTab::Do)
        .iter()
        .map(|t| (t.label, t.active))
        .collect();
    assert_eq!(
        three,
        [
            ("How do I…", true),
            ("Keys", false),
            ("What can I do", false)
        ]
    );

    // The capabilities tab is the same view: every registry row, paged.
    let mut ui = cap::CapUi::new(rows());
    let cv = cap::view(&ui);
    assert_eq!(
        cv.tabs
            .iter()
            .map(|t| (t.label, t.active))
            .collect::<Vec<_>>(),
        [("Keys", false), ("What can I do", true)]
    );
    let mut ids = vec![];
    let pages = ALL.len().div_ceil(cap::PAGE);
    for p in 0..pages {
        ui.cursor = p * cap::PAGE;
        for g in cap::view(&ui).groups {
            ids.extend(g.rows.into_iter().map(|r| r.row.id));
        }
    }
    ids.sort_unstable();
    let mut all: Vec<_> = ALL.iter().map(|c| c.id).collect();
    all.sort_unstable();
    assert_eq!(ids, all);

    // Tab switches back from the capabilities tab.
    assert_eq!(key(&mut ui, "tab"), vec![Action::OpenHelp]);
}

#[test]
fn tab_in_the_help_overlay_opens_the_capabilities_tab_and_back() {
    let c = cfg();
    let mut st = UiState {
        help: true,
        ..UiState::default()
    };
    assert_eq!(
        Keymap::defaults().resolve_in(&k("tab"), &st, false),
        Some(Action::OpenCapabilities)
    );
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    st.capabilities = Some(cap::CapUi::new(rows()));
    reduce(&mut st, Action::OpenHelp, &ctx);
    assert!(st.help && st.capabilities.is_none());
}
