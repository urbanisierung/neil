//! Declared Claude Code projects (`[[project]]`, docs/PROJECTS.md) in the Stage menu:
//! "Open project in browser" hands the page to the app as one command (the app opens it on a
//! blocking thread, never on the loop), and "Filter sessions: project …" narrows the list.
//! Every test drives the real reducer on fixture F. Demo data only.
#[path = "support/stage_driver.rs"]
mod stage_driver;
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::config::ProjectEntry;
use neil_ui::Cmd;
use stage_driver::*;

const URL: &str = "https://claude.ai/code/proj_acme_widgets";

fn with_project(url: &str) -> H {
    let mut h = H::new();
    h.cfg.project = vec![ProjectEntry {
        name: "Widgets".into(),
        url: url.into(),
        repos: vec!["acme/api".into()],
        dirs: vec![],
    }];
    h
}

fn opened(cmds: &[Cmd]) -> Vec<String> {
    (cmds.iter())
        .filter_map(|c| match c {
            Cmd::OpenClaude { link, .. } => Some(link.url()),
            _ => None,
        })
        .collect()
}

#[test]
fn open_project_by_name_hands_the_link_to_the_app() {
    let mut h = with_project(URL);
    h.by_name("Open project in browser: Widgets");
    assert_eq!(opened(&h.take()), [URL]);
    assert_eq!(h.layer(), None);
}

#[test]
fn a_link_that_fails_the_check_opens_nothing() {
    // The config check refuses such a file; a hand-built config gets no row for it.
    let mut h = with_project("https://evil.example/code/x");
    h.by_name("Open project in browser");
    assert!(opened(&h.take()).is_empty());
}

#[test]
fn no_project_no_rows() {
    let mut h = H::new();
    h.by_name("Open project in browser");
    assert!(opened(&h.take()).is_empty());
}

#[test]
fn the_filter_is_set_and_cleared_from_the_menu() {
    let mut h = with_project(URL);
    assert_eq!(h.fx.state.project_filter, None);
    h.by_name("Filter sessions: project Widgets");
    assert_eq!(h.fx.state.project_filter.as_deref(), Some("Widgets"));
    assert!(h.take().iter().any(|c| matches!(c, Cmd::Refresh)));
    h.by_name("Filter sessions: all projects");
    assert_eq!(h.fx.state.project_filter, None);
}

const LINK: &str = "https://claude.ai/code/session_01AbCdEfGhIjKl?from=cli&m=0";

fn field_open(h: &H) -> bool {
    h.layer() == Some(neil_ui::stage::Layer::Text)
}

#[test]
fn a_pasted_session_link_is_followed_the_way_the_person_chose() {
    use neil_orchestrator::ThreadHow;
    for (row, how) in [
        (
            "Follow claude.ai session link as a cloud row",
            ThreadHow::Cloud,
        ),
        (
            "Teleport claude.ai session link to this machine",
            ThreadHow::Teleport,
        ),
    ] {
        let mut h = with_project(URL);
        h.by_name(row);
        // `Enter` on the row only opens the field (I7): nothing runs yet
        assert!(h.take().is_empty());
        assert!(field_open(&h));
        h.text(&format!("see {LINK} please"));
        h.press("enter");
        let cmds = h.take();
        match &cmds[..] {
            [
                Cmd::FollowThread {
                    csid,
                    how: got,
                    hint,
                },
            ] => {
                assert_eq!(csid, "session_01AbCdEfGhIjKl");
                assert_eq!(*got, how);
                assert_eq!(hint.project, None);
            }
            c => panic!("{c:?}"),
        }
        assert!(!field_open(&h));
    }
}

#[test]
fn the_filter_names_the_project_of_a_pasted_link() {
    let mut h = with_project(URL);
    h.by_name("Filter sessions: project Widgets");
    h.take();
    h.by_name("Follow claude.ai session link as a cloud row");
    h.text(LINK).press("enter");
    let cmds = h.take();
    assert!(
        matches!(&cmds[..], [Cmd::FollowThread { hint, .. }] if hint.project.as_deref() == Some("Widgets")),
        "{cmds:?}"
    );
}

#[test]
fn a_project_link_or_text_without_a_session_is_refused_and_the_field_stays() {
    for bad in [
        "https://claude.ai/code/proj_acme_widgets",
        "claude.ai/code/session_01AbCdEfGhIjKl",
        "nothing here",
        "https://claude.ai/code/session_01AbCdEfGhIjKl https://claude.ai/code/session_01ZyXwVuTsRqPo",
    ] {
        let mut h = with_project(URL);
        h.by_name("Follow claude.ai session link as a cloud row");
        h.text(bad).press("enter");
        assert!(h.take().is_empty(), "{bad}");
        assert!(field_open(&h), "{bad}");
    }
}
