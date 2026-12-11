//! Plan 6.8 round 2: Home pages as registry actions (menu, dispatcher), the needs count of
//! projects and Enter on a session activity of the Project page. Demo data only.
#[path = "support/stage.rs"]
mod stage;

use neil_core::project::ActivityKind as K;
use neil_storage::ActivityRow;
use neil_tui::views::home::{self, Msg as H, Page, store::Snapshot};
use neil_tui::views::layers::Msg as LayerMsg;
use neil_tui::{App, Msg};
use neil_ui::keymap::Action as A;
use neil_ui::stage::menu::menu;
use stage::*;
use std::sync::Arc;

fn row(id: i64, kind: K, key: &str, project: Option<i64>) -> ActivityRow {
    ActivityRow {
        id,
        kind,
        key: key.into(),
        project_id: project,
        parent_id: None,
        title: format!("Work on {key}"),
        repo: None,
        account: None,
        ord: 0,
        created_at: 1,
        updated_at: 1,
    }
}

/// Sessions of the fixture: the first needs the person (a hosted ask), filed in project 1.
fn with_snapshot(t: &mut neil_tui::rt::test::TestLoop<App>) -> String {
    let nm = t.core.app.host.st.all.needs_me.clone();
    assert!(!nm.is_empty(), "the fixture has asks");
    let key = nm[0].as_str().to_string();
    let p = neil_storage::ProjectRow {
        id: 1,
        name: "Billing rewrite".into(),
        note: String::new(),
        account: None,
        parent_id: None,
        ord: 0,
        archived_at: None,
        created_at: 1,
        repos: vec![],
    };
    t.core.app.home.snap = Arc::new(Snapshot {
        projects: vec![p],
        acts: vec![
            row(1, K::Local, &key, Some(1)),
            row(2, K::Terminal, "t1", Some(1)),
        ],
        ..Default::default()
    });
    t.core.app.home.loaded = true;
    key
}

#[test]
fn the_menu_lists_the_home_pages_and_runs_them() {
    for (q, want) in [
        ("projects", Page::Projects),
        ("new project", Page::Plan),
        ("accounts", Page::Accounts),
        ("prompts", Page::Prompts),
    ] {
        let (mut t, _) = tui(hosted_asks(), 120, 40);
        t.press(",")
            .type_text(&format!("home {}", q.split(' ').next().unwrap()));
        let m = menu(&t.core.app.host.st).unwrap();
        let labels: Vec<_> = m.rows().map(|r| r.label.clone()).collect();
        assert!(
            labels.iter().any(|l| l.starts_with("home:")),
            "{q}: {labels:?}"
        );
        let at = labels
            .iter()
            .position(|l| l.starts_with("home:") && l.contains(q))
            .unwrap_or_else(|| panic!("{q}: {labels:?}"));
        for _ in 0..=at {
            t.press("down");
        }
        t.press("enter");
        assert_eq!(t.core.app.home.page, Some(want), "{q}");
    }
}

#[test]
fn the_actions_run_through_the_dispatcher() {
    for (a, want) in [
        (A::OpenHome, Page::Projects),
        (A::NewProject, Page::Plan),
        (A::OpenAccounts, Page::Accounts),
        (A::OpenPrompts, Page::Prompts),
    ] {
        let (mut t, _) = tui(hosted_asks(), 120, 40);
        t.msg(Msg::Layer(LayerMsg::Run(a.clone())));
        assert_eq!(t.core.app.home.page, Some(want), "{a:?}");
    }
}

#[test]
fn alt_h_no_longer_opens_home() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    t.press("alt+h");
    assert_eq!(t.core.app.home.page, None);
}

#[test]
fn project_rows_show_the_needs_count() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    with_snapshot(&mut t);
    t.msg(Msg::Home(H::Open(Page::Projects)));
    let s = t.render();
    assert!(s.contains("1 need you"), "{s}");
    // the Left column row of the project carries the red mark and the number
    t.msg(Msg::Home(H::Close));
    let s = t.render();
    assert!(s.contains("Billing") && s.contains("●1 2"), "{s}");
}

#[test]
fn enter_on_a_session_activity_puts_it_on_the_stage() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    let key = with_snapshot(&mut t);
    t.msg(Msg::Home(H::Open(Page::Project(1))));
    // as a snapshot read does: the cursor leaves the Local heading
    t.msg(Msg::Home(H::Project(home::project::Msg::Snapshot)));
    t.press("enter");
    assert_eq!(t.core.app.home.page, None, "Home closes");
    assert_eq!(on_stage(&t).map(|i| i.as_str().to_string()), Some(key));
    let _ = home::ID;
}

#[test]
fn enter_on_a_terminal_activity_does_nothing() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    with_snapshot(&mut t);
    t.msg(Msg::Home(H::Open(Page::Project(1))));
    t.msg(Msg::Home(H::Project(home::project::Msg::Snapshot)));
    t.press("j").press("j");
    t.press("enter");
    assert_eq!(t.core.app.home.page, Some(Page::Project(1)));
}

#[test]
fn a_fired_watch_is_a_one_line_toast() {
    let (mut t, _) = tui(hosted_asks(), 120, 40);
    t.msg(Msg::Home(H::Fired("cargo test -p billing".into())));
    let s = t.render();
    assert!(s.contains("watch fired: cargo test -p billing"), "{s}");
}

#[test]
fn only_watch_fired_bus_events_make_a_toast() {
    let ev = |kind: &str| neil_core::Event {
        id: 1,
        session_id: neil_core::SessionId::new(),
        ts: time::OffsetDateTime::UNIX_EPOCH,
        kind: kind.into(),
        data: serde_json::json!({"title": "w1"}),
    };
    assert_eq!(home::fired(&ev("watch.fired")).as_deref(), Some("w1"));
    assert_eq!(home::fired(&ev("gh.label_added")), None);
}
