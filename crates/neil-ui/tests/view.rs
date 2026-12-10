mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::Light;
use neil_ui::{view::*, *};

fn state(v: &[neil_board::SessionView]) -> UiState {
    UiState {
        board: board(&cfg(), v, BoardFilter::default()),
        all: board(&cfg(), v, BoardFilter::default()),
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
    assert_eq!(
        empty_fleet(&st.filter, "", &km, &c).title,
        "No sessions yet"
    );
    let f = BoardFilter {
        unread_only: true,
        show_archived: false,
    };
    assert_eq!(empty_fleet(&f, "", &km, &c).hints[0].keys, "u");
}

#[test]
fn prompt_view_tracks_wizard_and_filters_choices() {
    let c = cfg();
    let mut st = state(&[]);
    assert_eq!(wizard::prompt(&st, &c), None);
    st.mode = Mode::Wizard;
    st.wizard = Some(WizardRun::start(&c.wizard[0]));
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!((p.label.as_str(), p.step.as_deref()), ("repo", Some("1/3")));
    assert_eq!(p.choices, ["acme/api"]);
    st.input = "zzz".into();
    assert!(wizard::prompt(&st, &c).unwrap().choices.is_empty());
}

#[test]
fn details_and_labels() {
    let mut v = view("a", Light::Red, "needs_me", None);
    v.facts.unread = 2;
    let d = session_details(&v, true);
    assert_eq!(d[0], ("State".to_string(), "needs you".to_string()));
    assert!(d.contains(&("Unread".to_string(), "2".to_string())));
    assert!(d.contains(&("Context".to_string(), "40%".to_string())));
    assert!(d.contains(&("Terminal".to_string(), "live".to_string())));
    v.overlay.pinned = true;
    v.overlay.note = Some("ask Sam".into());
    let d = session_details(&v, false);
    assert!(d.contains(&("Terminal".to_string(), "not attached".to_string())));
    // pin / mute / snooze are toggle chips, not a text row
    assert!(!d.iter().any(|r| r.0 == "Flags"));
    assert!(d.contains(&("Note".to_string(), "ask Sam".to_string())));
    assert_eq!(state_label("address_comments"), "address comments");
}

fn ev(id: i64, ts: i64, kind: &str, data: serde_json::Value) -> neil_core::Event {
    neil_core::Event {
        id,
        session_id: sid("a"),
        ts: time::OffsetDateTime::from_unix_timestamp(ts).unwrap(),
        kind: kind.into(),
        data,
    }
}

#[test]
fn timeline_is_newest_first_humanised_and_redacted() {
    let events = vec![
        ev(1, 100, "session.spawned", serde_json::json!({"pid": 7})),
        ev(
            0,
            90,
            "vt.decision",
            serde_json::json!({"line": "Overwrite? (y/n)"}),
        ),
        ev(
            2,
            200,
            "vt.decision",
            serde_json::json!({"line": "│ ❯ 1. Yes │"}),
        ),
        ev(
            3,
            260,
            "user.answered",
            serde_json::json!({"via": "Remote", "answer": "Yes"}),
        ),
        ev(4, 300, "user.line", serde_json::json!({"len": 12})),
        ev(
            5,
            400,
            "session.failed",
            serde_json::json!({"error": "bad token ghp_abcdefghijklmnopqrstuvwxyz0123456789"}),
        ),
        ev(6, 460, "custom.thing_happened", serde_json::json!({})),
    ];
    let t = timeline(&events, 520, 10);
    // The two questions in a row are one row, with the newest one's detail.
    assert_eq!(t.len(), 6);
    assert_eq!(
        (t[0].label.as_str(), t[0].ago.as_str()),
        ("custom thing happened", "1m")
    );
    assert_eq!(t[1].tone, Tone::Attention);
    assert!(
        !t[1]
            .detail
            .contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "{}",
        t[1].detail
    );
    assert_eq!(
        (t[2].label.as_str(), t[2].detail.as_str()),
        ("You sent a line", "12 chars")
    );
    assert_eq!(
        (t[3].label.as_str(), t[3].detail.as_str(), t[3].tone),
        ("You answered yes", "via remote", Tone::You)
    );
    assert_eq!(
        (t[4].label.as_str(), t[4].detail.as_str()),
        ("Asked you ×2", "")
    );
    assert_eq!(t[5].label, "Started");
    assert_eq!(timeline(&events, 520, 2).len(), 2);
}

const MENU: &str = "● Edit src/auth/token.rs\n\n╭────────────────────╮\n│ Run `cargo test -p auth`?        │\n│                                  │\n│ ❯ 1. Yes                         │\n│   2. Yes, and don't ask again    │\n│   3. No, tell Claude what to do  │\n╰────────────────────╯\n";

#[test]
fn decision_is_lifted_out_of_the_terminal() {
    use neil_ui::decision::extract;
    let d = extract(MENU).unwrap();
    assert_eq!(d.question, "Run `cargo test -p auth`?");
    assert_eq!(d.options.len(), 3);
    assert_eq!(
        (d.options[0].label.as_str(), d.options[0].current),
        ("1. Yes", true)
    );
    assert!(!d.options[2].current);
    let d = extract("building...\nOverwrite config.toml? (y/n) ").unwrap();
    assert_eq!(
        (d.question.as_str(), d.options.len()),
        ("Overwrite config.toml? (y/n)", 0)
    );
    // the lowest prompt wins; prose and single list items are not prompts
    let d = extract("Proceed? [y/N]\nok\nDo you want to continue?\n> 1. Go\n  2. Stop").unwrap();
    assert_eq!(d.question, "Do you want to continue?");
    assert_eq!(extract("1. first do this\nthen compile"), None);
    assert_eq!(extract("cargo build\n   Finished"), None);
}

#[test]
fn decision_card_offers_answers_only_when_live() {
    let km = Keymap::defaults();
    let needs = view("b", Light::Red, "needs_me", None);
    let d = decision_view(&needs, Some(MENU), true, &km).unwrap();
    assert_eq!(d.question, "Run `cargo test -p auth`?");
    let keys: Vec<_> = d
        .choices
        .iter()
        .map(|c| (c.keys.as_str(), c.action.clone()))
        .collect();
    // a numbered menu is answered by its numbers; Enter confirms the cursor row
    assert_eq!(keys[0].1, Action::AnswerEnter);
    assert!(d.choices[0].label.contains("1. Yes") && d.choices[0].primary);
    assert!(keys.iter().all(|k| k.1 != Action::AnswerYes));
    let opts: Vec<_> = d
        .options
        .iter()
        .map(|o| (o.keys.as_deref(), o.action.clone()))
        .collect();
    assert_eq!(opts[1], (Some("2"), Some(Action::AnswerOption(2))));
    assert_eq!(d.note, None);
    // a yes / no prompt keeps y / n
    let d = decision_view(&needs, Some("Overwrite? (y/n) "), true, &km).unwrap();
    assert_eq!(d.choices[0].action, Action::AnswerYes);
    assert_eq!(d.choices[1].action, Action::AnswerNo);
    assert!(d.options.is_empty());
    // options are listed but not clickable when the terminal is elsewhere
    let d = decision_view(&needs, Some(MENU), false, &km).unwrap();
    assert!(d.options.iter().all(|o| o.action.is_none()) && d.choices.is_empty());
    // not hosted here: the question may show, but no answer affordance
    let d = decision_view(&needs, None, false, &km).unwrap();
    assert!(d.choices.is_empty() && d.note.is_some());
    assert!(d.question.contains("waiting for your answer"));
    // a session that does not need you never gets a card, whatever is on screen
    let working = view("a", Light::Green, "working", None);
    assert_eq!(decision_view(&working, Some(MENU), true, &km), None);
}

#[test]
fn term_grid_follows_the_pane() {
    let (rows, cols) = term_grid(1440.0, 900.0);
    assert_eq!((rows, cols), (43, 105));
    let (_, wide) = term_grid(1000.0, 700.0); // inspector hidden: more columns than 1440 - 300
    assert!(wide > 80);
    assert_eq!(term_grid(100.0, 50.0), (8, 20)); // clamped, never zero
    assert_eq!((fit(1440.0).inspector, fit(1440.0).compact), (true, false));
    assert_eq!((fit(1000.0).inspector, fit(1000.0).compact), (false, false));
    assert_eq!((fit(700.0).inspector, fit(700.0).compact), (false, true));
}

#[test]
fn command_feedback_confirms_or_explains() {
    let v = fleet();
    let st = state(&v);
    let guard = neil_runner::PtyGuard {
        session_id: sid("b"),
        pid: 1,
        state: "needs_me".into(),
        generation: 1,
        fingerprint: None,
        issued_at: std::time::Instant::now(),
    };
    let label = cmd_label(
        &Cmd::Answer {
            guard: guard.clone(),
            a: neil_runner::Answer::Yes,
        },
        &st.board,
    )
    .unwrap();
    assert_eq!(label, "Sent yes to “t-b<x>”");
    assert_eq!(cmd_label(&Cmd::Refresh, &st.board), None);
    let ok = cmd_feedback(&label, Ok(()));
    assert_eq!(
        (ok.kind, ok.text.as_str()),
        (ToastKind::Ok, "Sent yes to “t-b<x>” ✓")
    );
    let err = cmd_feedback(
        &label,
        Err("stale guard: decision changed sk-ant-REDACTME1234567890abcdef".into()),
    );
    assert_eq!(err.kind, ToastKind::Error);
    assert!(err.text.starts_with("Not sent — stale guard"));
    assert!(!err.text.contains("REDACTME"), "{}", err.text);
    assert!(err.ttl_ms > ok.ttl_ms);
}

// GUI → new session → cloud refused: the toast carries the whole reason and fix (the
// repository, what is missing, where to set it), not a clipped "failed".
/// A new session says whether it started or waits for a free slot (it said "queued" for
/// every start).
#[test]
fn spawn_toast_says_started_or_queued() {
    let l = "Session started for acme/api";
    assert_eq!(
        cmd_feedback_for(l, false, Ok(())).text,
        "Session started for acme/api ✓"
    );
    let q = neil_ui::view::queued_label(l);
    assert_eq!(
        q,
        "Session queued for acme/api: it starts when a running session ends"
    );
}

#[test]
fn spawn_refusal_toast_shows_the_whole_reason() {
    let slug: neil_core::RepoSlug = "acme/api".parse().unwrap();
    let why = neil_orchestrator::no_checkout_message(
        &slug,
        &[
            "/home/u/code".into(),
            "/home/u/src".into(),
            "/home/u".into(),
        ],
    );
    let t = cmd_feedback_for(
        "Session started for acme/api",
        false,
        Err(format!("invalid repo: {why}")),
    );
    assert_eq!(t.kind, ToastKind::Error);
    assert!(
        t.text
            .starts_with("Not done — invalid repo: no local clone of acme/api")
    );
    assert!(
        t.text
            .contains("searched /home/u/code, /home/u/src, /home/u")
            && t.text.ends_with("to the profile's work_dirs"),
        "{}",
        t.text
    );
    assert!(
        t.ttl_ms >= 20_000,
        "a long reason stays up long enough to read"
    );
}

#[test]
fn wizard_prompt_highlights_a_default_choice() {
    let c = cfg();
    let mut st = state(&[]);
    st.mode = Mode::Wizard;
    st.wizard = Some(WizardRun::start(&c.wizard[0]));
    let p = wizard::prompt(&st, &c).unwrap();
    assert_eq!(p.picked, Some(0)); // Enter takes the first match without typing
    st.choice = 9; // stale index is clamped, never out of range
    assert_eq!(wizard::prompt(&st, &c).unwrap().picked, Some(0));
    st.input = "zzz".into();
    assert_eq!(wizard::prompt(&st, &c).unwrap().picked, None);
    st.mode = Mode::Filter;
    st.query = "api".into();
    let p = prompt_view(&st, &c).unwrap();
    assert_eq!((p.label.as_str(), p.buf.as_str()), ("filter ›", "api"));
}

#[test]
fn the_session_details_name_the_where_and_the_directory() {
    let mut v = fleet();
    v[0].location = neil_core::Location::Local;
    v[0].work_dir = Some("/work/api".into());
    v[2].work_dir = Some("/never/shown".into()); // a cloud session's dir is ignored
    let d = session_details(&v[0], true);
    assert!(d.contains(&("Where".to_string(), "local".to_string())));
    assert!(d.contains(&("Directory".to_string(), "/work/api".to_string())));
    let d = session_details(&v[2], true);
    assert!(d.contains(&("Where".to_string(), "cloud".to_string())));
    assert!(!d.iter().any(|r| r.0 == "Directory"));
}

#[test]
fn the_palette_offers_both_spawn_wizards() {
    let c = cfg();
    let st = state(&fleet());
    let items = neil_ui::palette::snapshot(&st, &c, None, None, 0);
    let find = |l: &str| {
        items
            .iter()
            .find(|i| i.label == l)
            .map(|i| i.action.clone())
    };
    assert_eq!(
        find("Spawn session…"),
        Some(Action::OpenWizard("spawn".into()))
    );
    assert_eq!(
        find("Spawn local session (this machine)…"),
        Some(Action::OpenWizard("spawn-local".into()))
    );
    let km = Keymap::defaults().with_config(&c.bind, &c.wizard).unwrap();
    assert!(
        km.key_for(&Action::OpenWizard("spawn-local".into()))
            .is_some()
    );
}

#[test]
fn context_label_agrees_across_surfaces() {
    use neil_rules::ContextUsage;
    for (u, want) in [
        (
            ContextUsage {
                percent: 42,
                is_estimate: true,
            },
            "~42%",
        ),
        (
            ContextUsage {
                percent: 42,
                is_estimate: false,
            },
            "42%",
        ),
    ] {
        let mut v = view("a", Light::Red, "needs_me", None);
        v.facts.context = Some(u);
        let panel = session_details(&v, true)
            .into_iter()
            .find(|(k, _)| k == "Context")
            .unwrap()
            .1;
        let header = header(&v).context.unwrap().label();
        let api = serde_json::to_value(&v.facts).unwrap()["context"].clone();
        assert_eq!((panel.as_str(), header.as_str()), (want, want));
        assert_eq!(api["percent"], 42);
        assert_eq!(api["is_estimate"], u.is_estimate);
    }
}

#[test]
fn discovered_children_are_marked_inferred_and_keep_their_own_light() {
    let c = cfg();
    let root = "01890000-0000-7000-8000-000000000001";
    let kid = "01890000-0000-7000-8000-000000000002";
    let mut r = view(root, Light::Grey, "cloud_quiet", None);
    r.discovered = true;
    let mut k = view(kid, Light::Green, "cloud_active", Some(root));
    k.discovered = true;
    let b = board(&c, &[r, k], BoardFilter::default());
    let rows: Vec<_> = fleet_rows(&b, None)
        .into_iter()
        .filter(|r| r.id.is_some())
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].discovered && !rows[0].inferred && rows[0].depth == 0);
    assert!(rows[1].discovered && rows[1].inferred && rows[1].depth == 1);
    assert_eq!(rows[1].light, Light::Green);
}

#[test]
fn true_children_and_subagent_leaves() {
    use neil_board::SubagentView;
    let c = cfg();
    let root = "01890000-0000-7000-8000-000000000001";
    let (kid, same) = (
        "01890000-0000-7000-8000-000000000002",
        "01890000-0000-7000-8000-000000000003",
    );
    let mut r = view(root, Light::Green, "cloud_busy", None);
    r.discovered = true;
    r.branch = Some("claude/x".into());
    r.subagents = vec![
        SubagentView {
            id: "a1".into(),
            kind: "Explore".into(),
            running: true,
        },
        SubagentView {
            id: "a2".into(),
            kind: "Plan".into(),
            running: false,
        },
    ];
    let mut k = view(kid, Light::Blue, "cloud_idle", Some(root));
    k.discovered = true;
    k.status_child = true;
    let mut s = view(same, Light::Blue, "cloud_quiet", Some(root));
    s.discovered = true;
    let b = board(&c, &[r.clone(), k, s], BoardFilter::default());
    let rows: Vec<_> = fleet_rows(&b, None)
        .into_iter()
        .filter(|r| r.id.is_some() || r.leaf.is_some())
        .collect();
    // root, its two leaves, then the two child sessions
    let shape: Vec<_> = rows
        .iter()
        .map(|r| (r.leaf.is_some(), r.depth, r.inferred, r.linked))
        .collect();
    assert_eq!(shape.len(), 5, "{shape:?}");
    assert_eq!(shape[0], (false, 0, false, false));
    assert_eq!(&shape[1..3], &[(true, 1, false, false); 2]);
    assert!(shape[3..].contains(&(false, 1, false, true)));
    assert!(shape[3..].contains(&(false, 1, true, false)));
    let leaves: Vec<_> = rows.iter().filter(|r| r.leaf.is_some()).collect();
    assert_eq!(
        (leaves[0].title.as_str(), leaves[0].light),
        ("Explore", Light::Green)
    );
    assert_eq!(
        (leaves[1].title.as_str(), leaves[1].light),
        ("Plan", Light::Grey)
    );
    assert!(leaves.iter().all(|l| l.id.is_none() && !l.selected));
    // inspector: short key, value whole
    assert!(session_details(&r, true).contains(&("Branch".to_string(), "claude/x".to_string())));
    // a folded parent hides its leaves
    let folded: std::collections::BTreeSet<_> = [root.parse().unwrap()].into();
    let n = fleet_rows_with(&b, None, &Default::default(), &folded)
        .iter()
        .filter(|r| r.leaf.is_some())
        .count();
    assert_eq!(n, 0);
}

#[test]
fn unattached_cloud_sessions_show_their_cloud_signal_not_exited() {
    let mut v = view("a", Light::Green, "cloud_busy", None);
    v.facts.status = "exited".into();
    v.discovered = true;
    v.branch = Some("fix-retry".into());
    v.title = "Retry with jitter".into();
    assert_eq!(
        session_details(&v, false)[1],
        ("Status".into(), "busy".into())
    );
}

#[test]
fn neil_started_cloud_sessions_read_live_not_exited() {
    let mut v = view("a", Light::Green, "in_cloud", None);
    v.facts.status = "exited".into();
    v.location = neil_core::Location::Cloud;
    assert_eq!(cloud_live(&v), Some("in the cloud"));
    for (st, w) in [("cloud_busy", "busy"), ("cloud_stale", "stale")] {
        v.facts.state = st.into();
        assert_eq!(cloud_live(&v), Some(w));
    }
    v.discovered = false;
    for st in ["cloud_done", "cloud_pr", "needs_me"] {
        v.facts.state = st.into();
        assert_eq!(cloud_live(&v), None, "{st}");
    }
    v.facts.state = "cloud_idle".into();
    v.archived = true;
    assert_eq!(cloud_live(&v), None);
    v.archived = false;
    v.location = neil_core::Location::Local;
    assert_eq!(cloud_live(&v), None);
}

fn waiting_api_row() -> neil_board::SessionView {
    let mut v = view("a", Light::Red, "cloud_waiting", None);
    v.facts.status = "exited".into();
    v.location = neil_core::Location::Cloud;
    v.discovered = false; // listed by the claude login, not guessed from GitHub
    v.cloud_session_id = Some("session_01AbCdEfGhIjKl".into());
    v
}

#[test]
fn attach_has_a_default_key_and_a_waiting_session_needs_you() {
    let km = Keymap::defaults();
    assert!(km.key_for(&Action::CloudAttach).is_some());
    let (c, mut v) = (cfg(), waiting_api_row());
    // what the default `needs_me` attention rule yields (see neil-rules tests)
    v.attention = vec![neil_rules::AttentionHit {
        name: "needs_me".into(),
        priority: 100,
        notify: vec![],
    }];
    let b = board(&c, std::slice::from_ref(&v), BoardFilter::default());
    assert_eq!(b.needs_me, [sid("a")], "g finds it");
}

#[test]
fn cloud_status_timeline_says_what_changed() {
    let st = |id, ts, s: &str| {
        ev(
            id,
            ts,
            "session.cloud_status",
            serde_json::json!({"state": s}),
        )
    };
    let evs = vec![
        st(1, 100, "cloud_idle"),
        st(2, 200, "cloud_busy"),
        st(3, 300, "cloud_waiting"),
    ];
    let t = timeline(&evs, 400, 10);
    assert_eq!(t[0].label, "busy → waiting for you");
    assert_eq!(t[1].label, "idle → busy");
    assert_eq!(t[2].label, "Now idle");
    assert!(t.iter().all(|i| !i.label.contains("cloud status")));
}

#[test]
fn timeline_collapses_repeats_before_cutting() {
    let mut events = vec![ev(1, 100, "session.spawned", serde_json::json!({}))];
    for i in 0..6 {
        events.push(ev(
            2 + i,
            200 + i * 10,
            "vt.activity",
            serde_json::json!({}),
        ));
    }
    events.push(ev(9, 400, "vt.stall", serde_json::json!({"secs": 900})));
    for i in 0..3 {
        events.push(ev(
            10 + i,
            500 + i * 10,
            "vt.activity",
            serde_json::json!({}),
        ));
    }
    let t = timeline(&events, 600, 10);
    let labels: Vec<&str> = t.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["Working ×3", labels[1], "Working ×6", "Started"]);
    assert_eq!(t[0].ago, "1m"); // the newest repeat's age
    // Cut after collapsing: 2 rows reach back past the 6 repeats.
    let t = timeline(&events, 600, 3);
    assert_eq!(t.len(), 3);
    assert_eq!(t[2].label, "Working ×6");
}

#[test]
fn long_directory_keeps_its_end() {
    let p = "/home/someone/projects/acme/very-long-folder-name/api";
    let c = neil_ui::view::clip_left(p, neil_ui::view::DIR_CHARS);
    assert_eq!(c.chars().count(), neil_ui::view::DIR_CHARS);
    assert!(c.starts_with('…') && c.ends_with("folder-name/api"));
    assert_eq!(neil_ui::view::clip_left("/work/api", 28), "/work/api");
}
