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
