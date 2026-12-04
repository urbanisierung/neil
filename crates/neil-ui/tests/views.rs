//! The view shell (hub plan 3, S4): six views, switched by keyboard; every view keeps its
//! own list state; session keys stay in Sessions.
mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::{Light, config::Bind};
use neil_ui::registry::{SPECS, Scope, ViewId, spec_of};
use neil_ui::{Action, KeyChord, Keymap, Mode, ReduceCtx, UiState, hints, palette, reduce, view};

fn k(s: &str) -> KeyChord {
    s.parse().unwrap()
}

fn run(st: &mut UiState, a: Action) -> Vec<neil_ui::Cmd> {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    reduce(st, a, &ctx)
}

fn with_board() -> UiState {
    let c = cfg();
    let v = vec![
        view("a", Light::Red, "needs_input", None),
        view("b", Light::Green, "working", None),
    ];
    let mut b = board(&c, &v, BoardFilter::default());
    b.needs_me = vec![sid("a")];
    UiState {
        all: b.clone(),
        board: b,
        selected: Some(sid("a")),
        ..Default::default()
    }
}

#[test]
fn go_back_and_next_switch_views() {
    let mut st = UiState::default();
    assert_eq!(st.view, ViewId::Sessions);
    run(&mut st, Action::GoView(ViewId::Prs));
    assert_eq!((st.view, st.prev_view), (ViewId::Prs, ViewId::Sessions));
    run(&mut st, Action::ViewBack);
    assert_eq!((st.view, st.prev_view), (ViewId::Sessions, ViewId::Prs));
    run(&mut st, Action::ViewBack);
    assert_eq!(st.view, ViewId::Prs);
    st.view = ViewId::Settings;
    run(&mut st, Action::ViewNext);
    assert_eq!(st.view, ViewId::Sessions, "next cycles 6 -> 1");
    run(&mut st, Action::ViewPrev);
    assert_eq!(st.view, ViewId::Settings, "prev cycles 1 -> 6");
    run(&mut st, Action::ViewNext);
    run(&mut st, Action::ViewNext);
    assert_eq!(st.view, ViewId::Prs);
}

#[test]
fn default_chords_go_to_each_view() {
    let km = Keymap::defaults();
    for (i, v) in ViewId::ALL.iter().enumerate() {
        let c = k(&format!("ctrl+{}", i + 1));
        assert_eq!(km.resolve(&c, &Mode::Normal), Some(Action::GoView(*v)));
        assert_eq!(v.digit() as usize, i + 1);
    }
    assert_eq!(
        km.resolve(&k("ctrl+,"), &Mode::Normal),
        Some(Action::GoView(ViewId::Settings))
    );
    assert_eq!(km.resolve(&k("tab"), &Mode::Normal), Some(Action::ViewNext));
    assert_eq!(
        km.resolve(&k("shift+tab"), &Mode::Normal),
        Some(Action::ViewPrev)
    );
    assert_eq!(km.resolve(&k("`"), &Mode::Normal), Some(Action::ViewBack));
}

#[test]
fn the_go_to_chord_works_in_the_terminal_and_leaves_it_but_tab_goes_to_the_pty() {
    let km = Keymap::defaults();
    let mut st = with_board();
    st.mode = Mode::Terminal { id: sid("a") };
    assert_eq!(
        km.resolve(&k("ctrl+2"), &st.mode),
        Some(Action::GoView(ViewId::Prs))
    );
    assert_eq!(
        km.resolve(&k("ctrl+,"), &st.mode),
        Some(Action::GoView(ViewId::Settings))
    );
    assert_eq!(
        km.resolve(&k("tab"), &st.mode),
        None,
        "tab is the terminal's"
    );
    assert_eq!(km.resolve(&k("shift+tab"), &st.mode), None);
    assert_eq!(km.resolve(&k("`"), &st.mode), None);
    run(&mut st, Action::GoView(ViewId::Prs));
    assert_eq!(st.view, ViewId::Prs);
    assert!(
        matches!(st.mode, Mode::Normal),
        "the switch leaves the terminal"
    );
    // Back in Sessions the terminal is not re-entered (`t` does that).
    run(&mut st, Action::GoView(ViewId::Sessions));
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn the_go_to_chord_works_in_text_modes_and_behind_help() {
    let km = Keymap::defaults();
    for m in [
        Mode::Filter,
        Mode::Palette,
        Mode::Wizard,
        Mode::ViewEdit,
        Mode::Inbox,
    ] {
        assert_eq!(
            km.resolve(&k("ctrl+3"), &m),
            Some(Action::GoView(ViewId::Feed)),
            "{m:?}"
        );
    }
    let st = UiState {
        help: true,
        ..Default::default()
    };
    assert_eq!(
        km.resolve_in(&k("ctrl+4"), &st, false),
        Some(Action::GoView(ViewId::Ledger))
    );
}

#[test]
fn tab_does_not_switch_with_an_overlay_open_or_a_field_in_edit() {
    let km = Keymap::defaults();
    // Help overlay: Tab is its own tab switch.
    let mut st = UiState {
        help: true,
        ..Default::default()
    };
    assert_ne!(km.resolve_in(&k("tab"), &st, false), Some(Action::ViewNext));
    run(&mut st, Action::ViewNext);
    assert_eq!(st.view, ViewId::Sessions);
    // A list overlay: Tab moves its highlight.
    assert_eq!(
        km.resolve(&k("tab"), &Mode::Palette),
        Some(Action::ChoiceNext)
    );
    let mut st = UiState {
        mode: Mode::Palette,
        ..Default::default()
    };
    run(&mut st, Action::ViewNext);
    assert_eq!(st.view, ViewId::Sessions);
    // A LineEdit in edit: Tab is not a view key.
    let mut st = UiState::default();
    run(&mut st, Action::GoView(ViewId::Settings));
    run(&mut st, Action::Filter);
    assert!(matches!(st.mode, Mode::ViewEdit));
    assert_eq!(km.resolve(&k("tab"), &st.mode), None);
    run(&mut st, Action::ViewNext);
    assert_eq!(st.view, ViewId::Settings);
    // Other overlays of the model.
    for f in [
        |s: &mut UiState| s.wf_log_open = true,
        |s: &mut UiState| s.capabilities = Some(Default::default()),
    ] {
        let mut st = UiState::default();
        f(&mut st);
        run(&mut st, Action::ViewNext);
        assert_eq!(st.view, ViewId::Sessions);
    }
}

#[test]
fn selection_and_filter_of_a_view_survive_a_round_trip() {
    let mut st = UiState::default();
    run(&mut st, Action::GoView(ViewId::Settings));
    run(&mut st, Action::SelectDown);
    assert_eq!(st.hub.settings.list.sel, 1);
    run(&mut st, Action::Filter);
    neil_ui::views::edit_key(&mut st, &k("i"), Some("i"));
    neil_ui::views::edit_key(&mut st, &k("n"), Some("n"));
    assert_eq!(st.hub.settings.list.filter_text(), "in");
    neil_ui::views::edit_key(&mut st, &k("enter"), None);
    assert!(matches!(st.mode, Mode::Normal));
    let before = st.hub.settings.list.clone();
    run(&mut st, Action::GoView(ViewId::Prs));
    run(&mut st, Action::SelectDown);
    run(&mut st, Action::GoView(ViewId::Settings));
    assert_eq!(st.hub.settings.list, before);
    assert_eq!(st.hub.settings.list.filter_text(), "in");
    // Esc peels the filter; at the bottom it does nothing.
    run(&mut st, Action::Cancel);
    assert_eq!(st.hub.settings.list.filter_text(), "");
    run(&mut st, Action::Cancel);
    assert_eq!(st.view, ViewId::Settings);
}

#[test]
fn moving_in_a_view_leaves_the_session_selection_alone() {
    let mut st = with_board();
    run(&mut st, Action::GoView(ViewId::Settings));
    run(&mut st, Action::SelectDown);
    run(&mut st, Action::SelectDown);
    assert_eq!(st.selected, Some(sid("a")));
}

#[test]
fn a_session_key_does_nothing_in_another_view() {
    let km = Keymap::defaults();
    let mut st = with_board();
    run(&mut st, Action::GoView(ViewId::Prs));
    // `a` is the PRs view's own key now ("address review"), never the session archive.
    assert_eq!(
        km.resolve_for(&k("a"), &Mode::Normal, ViewId::Prs),
        Some(Action::Prs(neil_ui::views::prs::Act::AddressReview))
    );
    assert_eq!(
        km.resolve_for(&k("a"), &Mode::Normal, ViewId::Sessions),
        Some(Action::Archive)
    );
    // Even when it arrives (a pointer, a stale binding), it does not act.
    let cmds = run(&mut st, Action::Archive);
    assert!(cmds.is_empty());
    assert!(matches!(st.mode, Mode::Normal), "no confirm was asked");
    let cmds = run(&mut st, Action::AnswerYes);
    assert!(cmds.is_empty());
}

#[test]
fn g_goes_to_sessions_first() {
    let mut st = with_board();
    st.selected = Some(sid("b"));
    run(&mut st, Action::GoView(ViewId::Ledger));
    run(&mut st, Action::NextNeedsMe);
    assert_eq!(st.view, ViewId::Sessions);
    assert_eq!(st.prev_view, ViewId::Ledger);
    assert_eq!(st.selected, Some(sid("a")));
}

#[test]
fn every_view_has_a_go_to_action_a_palette_entry_and_a_help_section() {
    let c = cfg();
    let km = Keymap::defaults();
    let items = palette::snapshot(&UiState::default(), &c, None, Some(&km), 0);
    for v in ViewId::ALL {
        let a = Action::GoView(v);
        let s = spec_of(&a).expect("spec");
        assert_eq!((s.action)(), a);
        assert_eq!(s.scope, Scope::Global);
        assert!(s.palette, "{v:?}");
        assert!(s.help_section.is_some(), "{v:?}");
        assert!(
            items
                .iter()
                .any(|i| i.action == a && i.label == format!("Go to {}", v.label())),
            "palette lacks Go to {v:?}"
        );
        assert_eq!(Action::parse(&format!("view.go:{}", v.name())), Some(a));
    }
    // Each view's own actions are in the registry with the view's scope.
    for s in SPECS {
        if let Some(v) = neil_ui::views::owner(&(s.action)()) {
            assert_eq!(s.scope, Scope::View(v), "{}", s.name);
        }
    }
    // The help of a view lists that view's keys first.
    let st = UiState {
        view: ViewId::Prs,
        ..Default::default()
    };
    let secs = neil_ui::help::sections_for(&km, &c, &st);
    assert_eq!(secs[0].title, "PRs");
    let st = UiState::default();
    assert_eq!(
        neil_ui::help::sections_for(&km, &c, &st),
        neil_ui::help::sections(&km, &c)
    );
}

fn bind(key: &str, action: &str, view: Option<&str>) -> Bind {
    Bind {
        key: key.into(),
        action: action.into(),
        view: view.map(Into::into),
    }
}

#[test]
fn a_bind_with_a_view_resolves_only_in_that_view() {
    let km = Keymap::defaults()
        .with_config(&[bind("q", "refresh", Some("prs"))], &[])
        .unwrap();
    assert_eq!(
        km.resolve_for(&k("q"), &Mode::Normal, ViewId::Prs),
        Some(Action::Refresh)
    );
    for v in ViewId::ALL.into_iter().filter(|v| *v != ViewId::Prs) {
        assert_eq!(km.resolve_for(&k("q"), &Mode::Normal, v), None, "{v:?}");
    }
    // The built-in `r` still refreshes everywhere.
    assert_eq!(
        km.resolve_for(&k("r"), &Mode::Normal, ViewId::Feed),
        Some(Action::Refresh)
    );
    // A view bind on a Sessions key leaves Sessions alone.
    let km = Keymap::defaults()
        .with_config(&[bind("a", "refresh", Some("ledger"))], &[])
        .unwrap();
    assert_eq!(
        km.resolve_for(&k("a"), &Mode::Normal, ViewId::Sessions),
        Some(Action::Archive)
    );
    assert_eq!(
        km.resolve_for(&k("a"), &Mode::Normal, ViewId::Ledger),
        Some(Action::Refresh)
    );
}

#[test]
fn a_view_bind_that_shadows_a_global_chord_is_a_conflict() {
    let err = Keymap::defaults()
        .with_config(&[bind("ctrl+p", "refresh", Some("prs"))], &[])
        .unwrap_err();
    assert!(err.to_string().contains("global"), "{err}");
    let err = Keymap::defaults()
        .with_config(&[bind("q", "refresh", Some("nowhere"))], &[])
        .unwrap_err();
    assert!(err.to_string().contains("view"), "{err}");
}

fn tabs(w: f32) -> String {
    let mut st = with_board();
    st.view = ViewId::Prs;
    let bar = hints::fit_top_bar(view::top_bar_for(&st), w);
    bar.tabs
        .iter()
        .map(|t| {
            let mut s = t.view.digit().to_string();
            if !t.label.is_empty() {
                s.push(' ');
                s.push_str(&t.label);
            }
            if let Some(b) = &t.badge {
                s.push(' ');
                s.push_str(b);
            }
            if t.active {
                s = format!("[{s}]");
            }
            s
        })
        .collect::<Vec<_>>()
        .join("  ")
}

#[test]
fn top_bar_tabs_fit_the_width() {
    assert_eq!(
        tabs(1400.0),
        "1 Sessions 1  [2 PRs]  3 Feed  4 Ledger  5 Diary  6 Settings"
    );
    assert_eq!(
        tabs(1000.0),
        "1 Ses 1  [2 PRs]  3 Feed  4 Led  5 Dia  6 Set"
    );
    assert_eq!(tabs(700.0), "1 1  [2]  3  4  5  6");
}

#[test]
fn the_settings_badge_replaces_the_setup_and_integrations_chips() {
    let mut st = with_board();
    st.safe_mode = None;
    let bar = view::top_bar_for(&st);
    assert!(bar.filters.iter().all(|p| !matches!(
        p.action,
        Some(Action::OpenSetup(_) | Action::OpenIntegrations(_))
    )));
    let settings = |st: &UiState| {
        view::top_bar_for(st)
            .tabs
            .into_iter()
            .find(|t| t.view == ViewId::Settings)
            .unwrap()
            .badge
    };
    assert_eq!(settings(&st), None);
    st.integrations = Some(neil_ui::integrations::HubInfo {
        need_you: 1,
        ..Default::default()
    });
    assert_eq!(settings(&st).as_deref(), Some("!"));
}

#[test]
fn each_placeholder_view_shows_its_empty_state() {
    let st = UiState::default();
    let km = Keymap::defaults();
    let want = [
        (
            ViewId::Prs,
            "No open pull requests. Sessions that open a PR appear here.",
        ),
        (ViewId::Feed, "No subscriptions. `a` adds one."),
        (
            ViewId::Ledger,
            "No usage recorded yet. Usage is read from local Claude transcripts after a session's first turn.",
        ),
        (ViewId::Diary, "No sessions yet."),
    ];
    for (v, text) in want {
        let s = neil_ui::views::screen(&st, v, &km);
        let e = s.empty.unwrap_or_else(|| panic!("{v:?} has rows"));
        assert_eq!(e.body, text, "{v:?}");
        assert!(!s.footer.is_empty(), "{v:?} footer");
    }
    // Settings lists the overlays it reaches until its forms land.
    let s = neil_ui::views::screen(&st, ViewId::Settings, &km);
    assert!(s.empty.is_none());
    assert!(s.rows.iter().any(|r| r.row.text == "Integrations"));
    // The footer's badge is the view's name.
    let st = UiState {
        view: ViewId::Ledger,
        ..Default::default()
    };
    assert_eq!(view::mode_label(&st), "LEDGER");
}

#[test]
fn enter_on_a_settings_row_opens_its_overlay() {
    let mut st = UiState::default();
    run(&mut st, Action::GoView(ViewId::Settings));
    let cmds = run(&mut st, Action::AnswerEnter);
    assert!(
        matches!(cmds.as_slice(), [neil_ui::Cmd::OpenSetup(None)]),
        "{cmds:?}"
    );
}

#[test]
fn refresh_asks_the_shell_to_reload_the_view() {
    let mut st = UiState::default();
    run(&mut st, Action::GoView(ViewId::Ledger));
    let cmds = run(&mut st, Action::Refresh);
    assert!(
        matches!(cmds.as_slice(), [neil_ui::Cmd::ReloadView(ViewId::Ledger)]),
        "{cmds:?}"
    );
}

#[test]
fn last_view_round_trips_and_first_run_opens_settings() {
    use neil_ui::views::start_view;
    for v in ViewId::ALL {
        assert_eq!(ViewId::parse(v.name()), Some(v));
    }
    assert_eq!(start_view(Some("ledger"), false, false), ViewId::Ledger);
    assert_eq!(start_view(Some("bogus"), false, false), ViewId::Sessions);
    assert_eq!(start_view(None, false, false), ViewId::Sessions);
    assert_eq!(start_view(Some("ledger"), true, false), ViewId::Settings);
    assert_eq!(start_view(Some("ledger"), false, true), ViewId::Settings);
}
