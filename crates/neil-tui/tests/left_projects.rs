//! Declared Claude Code projects (`[[project]]`, docs/PROJECTS.md) in the Left column: the
//! sessions of a project's repositories group under it, the project filter narrows the
//! column, and the palette rows open the page through a command (never on the loop). Demo
//! data only (acme repos, a made-up project link).
#[path = "support/stage.rs"]
mod stage;

use neil_core::config::{Config, ProjectEntry};
use neil_tui::App;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::left;
use stage::*;
use std::sync::Arc;

const URL: &str = "https://claude.ai/code/proj_acme_widgets";

fn config() -> Config {
    Config {
        project: vec![ProjectEntry {
            name: "Widgets".into(),
            url: URL.into(),
            repos: vec!["acme/api".into(), "acme/web".into()],
            dirs: vec![],
        }],
        ..cfg()
    }
}

fn at(cfg: Config) -> TestLoop<App> {
    let mut fx = part(&[0, 1, 2, 3, 40, 41, 50, 60, 70, 80, 500, 501, 502, 900]);
    let board = neil_board::build(&neil_board::BoardInput {
        cfg: &cfg,
        user_groups: &[],
        rank: &neil_core::LightRank::default_rank(),
        sessions: &fx.views,
        now: fx.now,
        filter: neil_board::BoardFilter::default(),
    });
    neil_ui::set_board(&mut fx.state, board);
    let (clock, _) = neil_tui::views::stage::drive::fixed(fx.now * 1000);
    let mut s = src(&fx);
    s.cfg = Arc::new(cfg);
    let app = App::with_stage(fx.state, s, clock);
    TestLoop::new(app, 120, 40)
}

fn redraw() -> neil_tui::Msg {
    neil_tui::Msg::Stage(neil_tui::views::stage::Msg::ScrollGroups(0))
}

fn left_part(t: &TestLoop<App>) -> String {
    t.render()
        .lines()
        .map(|l| l.chars().take(30).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn project_sessions_group_under_the_project_row() {
    let t = at(config());
    let l = left_part(&t);
    let at = |needle: &str| l.lines().position(|x| x.contains(needle));
    let p = at("Widgets").unwrap_or_else(|| panic!("no project row:\n{l}"));
    assert!(l.lines().nth(p).unwrap().contains('◈'), "{l}");
    // The project row comes before the plain groups, and the repos it covers no longer
    // have a group of their own; the other repo keeps its group.
    assert!(p < at("acme/infra").expect("infra group"), "{l}");
    assert_eq!(at("acme/api"), None, "{l}");
    assert_eq!(at("acme/web"), None, "{l}");
    t.snapshot("left_projects", "grouped_120x40");
}

#[test]
fn no_project_declared_changes_nothing() {
    let t = at(cfg());
    let l = left_part(&t);
    assert!(!l.contains('◈'), "{l}");
    assert!(l.contains("acme/api") || l.contains("All"), "{l}");
}

#[test]
fn the_filter_keeps_only_that_project_and_clears() {
    let mut t = at(config());
    let all = left::visible_len(&t.core.app);
    t.core.app.host.st.project_filter = Some("Widgets".into());
    t.msg(redraw());
    let l = left_part(&t);
    assert!(l.contains("Groups · Widgets"), "{l}");
    assert!(
        !l.contains("acme/infra"),
        "other repos are filtered out:\n{l}"
    );
    assert!(left::visible_len(&t.core.app) < all, "{l}");
    t.core.app.host.st.project_filter = None;
    t.msg(redraw());
    assert_eq!(left::visible_len(&t.core.app), all);
}

#[test]
fn a_project_row_folds_like_a_group() {
    let mut t = at(config());
    let l = left_part(&t);
    let y = l.lines().position(|x| x.contains("Widgets")).unwrap() as u16;
    let rows = left::visible_len(&t.core.app);
    t.click(6, y);
    assert!(left::visible_len(&t.core.app) < rows, "{}", left_part(&t));
    t.click(6, y);
    assert_eq!(left::visible_len(&t.core.app), rows);
}
