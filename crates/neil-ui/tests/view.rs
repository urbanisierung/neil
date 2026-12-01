mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::Light;
use neil_ui::{view::*, *};

fn state(v: &[neil_board::SessionView]) -> UiState {
    UiState {
        board: board(&cfg(), v, BoardFilter::default()),
        ..Default::default()
    }
}

fn fleet() -> Vec<neil_board::SessionView> {
    let mut b = view("b", Light::Red, "needs_me", None);
    b.facts.unread = 3;
    b.attention = vec![neil_rules::AttentionHit {
        name: "decision".into(),
        priority: 100,
        notify: vec![],
    }];
    vec![
        view("a", Light::Green, "working", None),
        view("a1", Light::Yellow, "stalled", Some("a")),
        b,
    ]
}

#[test]
fn rows_flatten_groups_and_children() {
    let st = state(&fleet());
    let rows = fleet_rows(&st.board, Some(&sid("a1")));
    assert_eq!(rows[0].id, None);
    assert_eq!((rows[0].title.as_str(), rows[0].count), ("acme/api", 3));
    let a1 = rows.iter().find(|r| r.id == Some(sid("a1"))).unwrap();
    assert_eq!((a1.depth, a1.selected, a1.light), (1, true, Light::Yellow));
    let b = rows.iter().find(|r| r.id == Some(sid("b"))).unwrap();
    assert_eq!((b.depth, b.unread, b.selected), (0, 3, false));
    assert_eq!(flat_ids(&st.board).len(), 3);
}

#[test]
fn selection_defaults_to_needs_me_and_survives_refresh() {
    let mut st = state(&fleet());
    assert!(ensure_selection(&mut st));
    assert_eq!(st.selected, Some(sid("b")));
    assert!(!ensure_selection(&mut st));
    // selected session vanished -> falls back, never dangles
    st.board = board(&cfg(), &fleet()[..2], BoardFilter::default());
    assert!(ensure_selection(&mut st));
    assert_eq!(st.selected, Some(flat_ids(&st.board)[0].clone()));
    st.board = Default::default();
    assert!(ensure_selection(&mut st));
    assert_eq!(st.selected, None);
}

#[test]
fn top_bar_counts_and_filters() {
    let st = state(&fleet());
    let bar = top_bar(&st.board, &st.filter);
    let labels: Vec<_> = bar.pills.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(labels[0], "1 need you");
    assert!(bar.pills[0].active);
    assert_eq!(*labels.last().unwrap(), "3 sessions");
    assert!(bar.filters.iter().all(|f| !f.active));
    let f = BoardFilter {
        unread_only: true,
        show_archived: false,
    };
    assert!(top_bar(&st.board, &f).filters[0].active);
    assert!(top_bar(&Default::default(), &f).pills.is_empty());
}

#[test]
fn footer_hints_follow_context() {
    let (c, km) = (cfg(), Keymap::defaults());
    let keys = |st: &UiState, sel: Option<&neil_board::SessionView>| -> Vec<String> {
        footer_hints(st, &km, &c, sel)
            .into_iter()
            .map(|h| h.label)
            .collect()
    };
    let mut st = state(&[]);
    assert_eq!(keys(&st, None), ["new session", "help"]);
    st = state(&fleet());
    let v = fleet();
    let l = keys(&st, Some(&v[2]));
    assert_eq!(&l[..3], ["yes", "no", "confirm"]);
    assert!(l.contains(&"next needs-me".to_string()));
    assert!(!keys(&st, Some(&v[0])).contains(&"yes".to_string()));
    st.mode = Mode::Wizard;
    assert_eq!(keys(&st, None), ["next", "cancel"]);
    assert_eq!(mode_label(&st), "WIZARD");
    st.mode = Mode::Normal;
    st.help = true;
    assert_eq!(mode_label(&st), "HELP");
}

#[test]
fn help_lists_live_bindings() {
    let c = cfg();
    let km = Keymap::defaults().with_config(&c.bind, &c.wizard).unwrap();
    let help = help_sections(&km, &c);
    let all: Vec<_> = help.iter().flat_map(|s| &s.hints).collect();
    assert!(
        all.iter()
            .any(|h| h.keys == "g" && h.label.contains("needs you"))
    );
    assert!(
        all.iter()
            .any(|h| h.keys == "Ctrl+K" && h.label == "wizard: spawn")
    );
    assert!(all.iter().any(|h| h.keys == "?"));
    assert!(help.iter().all(|s| !s.hints.is_empty()));
}

#[test]
fn empty_states_explain_next_step() {
    let (c, km) = (cfg(), Keymap::defaults());
    let st = state(&[]);
    let e = empty_center(&st, &km, &c);
    assert_eq!(e.title, "Welcome to Neil");
    assert!(e.hints.iter().any(|h| h.keys == "Ctrl+K"));
    assert_eq!(
        empty_center(&state(&fleet()), &km, &c).title,
        "No session selected"
    );
    assert_eq!(empty_fleet(&st.filter, &km, &c).title, "No sessions yet");
    let f = BoardFilter {
        unread_only: true,
        show_archived: false,
    };
    assert_eq!(empty_fleet(&f, &km, &c).hints[0].keys, "u");
    let mut v = view("a", Light::Grey, "done", None);
    v.facts.status = "exited".into();
    assert_eq!(empty_terminal(&v).title, "Session ended");
    v.facts.status = "queued".into();
    assert_eq!(empty_terminal(&v).title, "Queued");
}

#[test]
fn prompt_view_tracks_wizard_and_filters_choices() {
    let c = cfg();
    let mut st = state(&[]);
    assert_eq!(prompt_view(&st, &c), None);
    st.mode = Mode::Wizard;
    st.wizard = Some(WizardRun::start(&c.wizard[0]));
    let p = prompt_view(&st, &c).unwrap();
    assert_eq!((p.label.as_str(), p.step.as_deref()), ("repo", Some("1/2")));
    assert_eq!(p.choices, ["acme/api"]);
    st.input = "zzz".into();
    assert!(prompt_view(&st, &c).unwrap().choices.is_empty());
}

#[test]
fn details_and_labels() {
    let mut v = view("a", Light::Red, "needs_me", None);
    v.facts.unread = 2;
    let d = session_details(&v);
    assert_eq!(d[0], ("State".to_string(), "needs you".to_string()));
    assert!(d.contains(&("Unread".to_string(), "2".to_string())));
    assert!(d.contains(&("Context".to_string(), "40%".to_string())));
    assert_eq!(state_label("address_comments"), "address comments");
}
