//! The action registry (S2): complete, consistent, and the lists derived from it agree.
mod common;
use common::{cfg, view};
use neil_core::Light;
use neil_ui::registry::{KINDS, SPECS, Scope, kind, name_of, spec_of};
use neil_ui::{Action, KeyChord, UiState, palette};
use std::collections::{HashMap, HashSet};

#[test]
fn every_action_variant_has_a_spec_and_each_value_one() {
    let kinds: HashSet<_> = SPECS.iter().map(|s| kind(&(s.action)())).collect();
    for k in KINDS {
        assert!(kinds.contains(k), "no spec for Action::{k}");
    }
    let mut seen = Vec::new();
    for s in SPECS {
        let a = (s.action)();
        assert!(!seen.contains(&a), "two specs for {a:?}");
        seen.push(a);
    }
}

#[test]
fn parse_of_name_round_trips() {
    for s in SPECS.iter().filter(|s| !s.name.is_empty()) {
        let a = (s.action)();
        assert_eq!(Action::parse(s.name), Some(a.clone()), "{}", s.name);
        assert_eq!(name_of(&a), Some(s.name));
    }
    let names: Vec<_> = SPECS.iter().filter(|s| !s.name.is_empty()).collect();
    let uniq: HashSet<_> = names.iter().map(|s| s.name).collect();
    assert_eq!(names.len(), uniq.len(), "a config name is used twice");
}

#[test]
fn hidden_from_the_palette_only_with_a_reason() {
    for s in SPECS {
        assert_eq!(s.palette, s.why_hidden.is_none(), "{:?}", (s.action)());
    }
}

#[test]
fn chorded_specs_are_in_help() {
    // Chords named inside another entry's label ("zoom in (… out, … reset)").
    let in_label = [
        "OpenCapabilities",
        "ZoomOut",
        "ZoomReset",
        "InspScroll",
        "CopyMatch",
    ];
    for s in SPECS.iter().filter(|s| !s.default_chords.is_empty()) {
        let k = kind(&(s.action)());
        assert!(
            s.help_section.is_some() || s.legacy.is_some() || in_label.contains(&k),
            "{k} has a chord and no help"
        );
    }
}

fn chord(s: &str) -> KeyChord {
    s.parse().unwrap()
}

#[test]
fn no_duplicate_chord_in_a_scope_and_no_view_chord_shadows_a_global() {
    let mut by: HashMap<(KeyChord, Scope), &str> = HashMap::new();
    for s in SPECS {
        for c in s.default_chords {
            let key = (chord(c), s.scope);
            let k = kind(&(s.action)());
            // The same action may list a chord only once.
            assert!(by.insert(key, k).is_none(), "{c} twice in {:?}", s.scope);
        }
    }
    for ((c, scope), k) in &by {
        if matches!(scope, Scope::View(_)) {
            assert!(
                !by.contains_key(&(c.clone(), Scope::Global)),
                "{k} shadows a global chord {c:?}"
            );
        }
    }
}

#[test]
fn every_palette_spec_is_offered_somewhere() {
    use neil_ui::{PluginCommand, ScheduleLine, SubLine, ToolLine};
    let c = cfg();
    let running = view("a-1", Light::Green, "working", None);
    let mut ended = view("b-2", Light::Green, "done", None);
    ended.facts.status = "done".into();
    ended.location = neil_core::Location::Cloud;
    ended.overlay.snooze_until = Some(10);
    ended.cloud_session_id = Some("cloud-1".into());
    let mut st = UiState::default();
    st.marked.insert(running.facts.id.clone());
    st.plugin_commands = vec![PluginCommand {
        plugin: "p".into(),
        command: "c".into(),
        title: "t".into(),
    }];
    st.profiles = ["a", "b"]
        .map(|n| neil_ui::profiles::ProfileTag {
            name: n.into(),
            label: n.into(),
        })
        .to_vec();
    st.setup = Some(Default::default());
    st.integrations = Some(Default::default());
    st.resumable = vec![("r-1".parse().unwrap(), "t".into())];
    st.workflows = vec!["w".into()];
    st.schedules = vec![ScheduleLine {
        name: "s".into(),
        enabled: true,
        next: "x".into(),
    }];
    st.subs = vec![SubLine {
        id: "u".into(),
        paused: false,
        detail: "d".into(),
    }];
    st.tools = vec![ToolLine {
        name: "t".into(),
        detail: "d".into(),
    }];
    st.anu = vec![neil_ui::AnuLine {
        name: "n".into(),
        handle: None,
        active: false,
    }];
    st.query = "x".into();
    st.relevance = Some(neil_ui::rail::Relevance::default());
    let mut cfg_narro = c.clone();
    cfg_narro
        .integrations
        .narro
        .as_mut()
        .expect("example has narro")
        .enabled = true;
    let mut offered = HashSet::new();
    for sel in [&running, &ended] {
        for it in palette::snapshot(&st, &cfg_narro, Some(sel), None, 0) {
            offered.insert(kind(&it.action));
        }
    }
    let missing: Vec<_> = SPECS
        .iter()
        .filter(|s| s.palette)
        .map(|s| kind(&(s.action)()))
        .filter(|k| !offered.contains(k))
        .collect();
    // Need a board with sessions (not built here); the group commands need a user group;
    // closing a shell needs an open shell tab;
    // `SlashLine` is the free entry of a typed `/…` query, built in `palette::hits`.
    assert_eq!(
        missing,
        [
            "ToggleInbox",
            "ShellClose",
            "SlashLine",
            "Select",
            "GroupRename",
            "GroupDelete"
        ]
    );
    let _ = spec_of;
}

#[test]
fn the_config_names_are_the_ones_users_already_have() {
    let mut got: Vec<_> = SPECS
        .iter()
        .map(|s| s.name)
        .filter(|n| !n.is_empty())
        .collect();
    got.sort();
    let mut want = vec![
        "next_needs_me",
        "toggle_unread",
        "answer_yes",
        "answer_no",
        "answer_enter",
        "line_input",
        "term_focus",
        "term_leave",
        "compact",
        "refresh_context",
        "toggle_archived",
        "cycle_group_by",
        "cycle_where",
        "select_up",
        "select_down",
        "cancel",
        "toggle_help",
        "filter",
        "clear_filter",
        "palette",
        "archive",
        "terminate",
        "toggle_pin",
        "toggle_mute",
        "snooze",
        "edit_note",
        "ui_test",
        "screenshot",
        "open_pr",
        "toggle_collapse",
        "toggle_stable_order",
        "explain",
        "session_info",
        "fold_tree",
        "unfold_tree",
        "toggle_mark",
        "snooze_custom",
        "slash_picker",
        "notifications",
        "updates",
        "artifacts",
        "toggle_theme",
        "inbox",
        "toggle_advance",
        "notify_mute",
        "perf_overlay",
        "follow_up",
        "mark_down",
        "mark_up",
        "undo",
        "term_page_up",
        "term_page_down",
        "term_live",
        "copy_agent_config_guide",
        "configure_with_agent",
        "copy_match",
        "profile_picker",
        "toggle_profile_filter",
        "open_claude",
        "open_claude_home",
        "open_setup",
        "open_integrations",
        "add_tool",
        "open_capabilities",
        "send_feedback",
        "open_cloud_guide",
        // the spawn wizard, by its parameterised name
        "open_wizard:spawn",
        // the view shell (plan 3 §3.1)
        "view.go:sessions",
        "view.go:prs",
        "view.go:feed",
        "view.go:ledger",
        "view.go:diary",
        "view.go:settings",
        "view.next",
        "view.prev",
        "view.back",
        "list_mode",
        "refresh",
        "prs_spawn",
        "prs_toggle_scope",
        "prs_fix_ci",
        "prs_address_review",
        "prs_toggle_watch_filter",
        "prs_approve",
        "prs_approve_all",
        "prs_auto_merge",
        "prs_toggle_mark",
        "prs_approve_selected",
        // the Ledger view (plan 3 §3.5)
        "ledger.prev",
        "ledger.next",
        "ledger.larger",
        "ledger.smaller",
        "ledger.usd",
        "ledger.learning_accept",
        "ledger.learning_reject",
        "ledger.learning_edit",
        "ledger.learning_copy",
        "ledger.learning_apply",
        "ledger.learning_add",
        // the Diary view and the session keys of plan 3 §3.6
        "assign_topic",
        "attach_cloud",
        "add_learning",
        "open_memory",
        "open_organize",
        "open_slack_thread",
        "open_charts",
        "diary.topic",
        "diary.learning",
        "diary.memory",
        "diary.accept",
        "diary.reject",
        "diary.summarise",
        "diary.note",
        // the Feed view (plan 3 §3.4)
        "feed.mark_read",
        "feed.mark_all_read",
        "feed.toggle_pause",
        "feed.start_session",
        "feed.add_subscription",
        // the Settings view (plan 3 §3.7, S5)
        "settings.add",
        "settings.delete",
        "settings.rename",
        "settings.make_default",
        "settings.reset",
        "settings.toggle",
        "settings.diff",
        "settings.save",
        "settings.undo",
        "settings.ask_claude",
        "settings.open_file",
        "settings.pause",
        "settings.test",
        "local_run",
        "local_skip",
        "local_result",
        // manual shells of a session (docs/design/session-terminals-eval.md)
        "shell_new",
        "shell_close",
        "shell_history",
        // user groups of the rail
        "group_new",
        "group_move_to",
        "group_rename",
        "group_delete",
        "move_up",
        "move_down",
        // Home pages (plan 6.8-6.10)
        "open_home",
        "new_project",
        "open_accounts",
        "open_prompts",
    ];
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn a_chord_resolves_in_its_view_first_then_global() {
    use neil_ui::registry::ViewId;
    use neil_ui::{Keymap, Mode};
    let km = Keymap::defaults();
    let n = Mode::Normal;
    // A Sessions chord means nothing in another view; a global one works everywhere.
    assert_eq!(
        km.resolve_for(&chord("p"), &n, ViewId::Sessions),
        Some(Action::TogglePin)
    );
    assert_eq!(km.resolve_for(&chord("p"), &n, ViewId::Prs), None);
    assert_eq!(
        km.resolve_for(&chord("ctrl+p"), &n, ViewId::Prs),
        Some(Action::Palette)
    );
    assert_eq!(
        km.resolve_for(&chord("?"), &n, ViewId::Settings),
        Some(Action::ToggleHelp)
    );
    // With only Sessions in play `resolve` is `resolve_for(Sessions)`.
    for s in SPECS.iter().flat_map(|s| s.default_chords) {
        assert_eq!(
            km.resolve(&chord(s), &n),
            km.resolve_for(&chord(s), &n, ViewId::Sessions)
        );
    }
}

#[test]
fn a_config_bind_replaces_the_default_of_its_chord_in_every_scope() {
    use neil_ui::registry::ViewId;
    use neil_ui::{Keymap, Mode};
    let mut c = cfg();
    c.bind = vec![toml::from_str("key = \"p\"\naction = \"palette\"").unwrap()];
    let km = Keymap::defaults().with_config(&c.bind, &[]).unwrap();
    assert_eq!(
        km.resolve_for(&chord("p"), &Mode::Normal, ViewId::Sessions),
        Some(Action::Palette)
    );
}
