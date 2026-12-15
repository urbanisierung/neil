//! Plan 1.3: the Left column. Snapshots at 120x40, 160x50, 200x60 and the compact overlay
//! at 80x24 (`tests/snapshots/left/`), folding by key and by mouse, a click on a session
//! puts it on the stage. Demo data only.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::App;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::left;
use stage::*;

/// 14 sessions of F: asks (they need you), opened ones and quiet ones in three repos; two
/// of them pinned; two in an own group.
fn fixture() -> Fixture {
    let mut fx = part(&[0, 1, 2, 3, 40, 41, 50, 60, 70, 80, 500, 501, 502, 900]);
    for i in [2, 9] {
        fx.views[i].overlay.pinned = true;
    }
    let own = vec![fx.views[1].facts.id.clone(), fx.views[7].facts.id.clone()];
    with_own_groups(&mut fx, &[(7, "Release train", own)]);
    fx
}

fn at(cols: u16, rows: u16) -> TestLoop<App> {
    tui(fixture(), cols, rows).0
}

/// The row of the column (its first 30 cells) that has `needle`, with its text.
fn find(t: &TestLoop<App>, needle: &str) -> (u16, String) {
    let s = left_part(t);
    let (y, l) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(needle))
        .unwrap_or_else(|| panic!("no `{needle}` in the column:\n{s}"));
    (y as u16, l.to_string())
}

fn left_part(t: &TestLoop<App>) -> String {
    t.render()
        .lines()
        .map(|l| l.chars().take(30).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn column_at_three_sizes() {
    for (c, r) in [(120, 40), (160, 50), (200, 60)] {
        let t = at(c, r);
        let l = left_part(&t);
        assert!(l.contains("Groups"), "{c}x{r}:\n{l}");
        assert!(l.contains("Release train"), "{c}x{r}:\n{l}");
        for repo in ["acme/api", "acme/infra", "acme/web"] {
            assert!(l.contains(repo), "{repo} at {c}x{r}:\n{l}");
        }
        t.snapshot("left", &format!("left_{c}x{r}"));
    }
}

#[test]
fn groups_show_counts_needs_marks_pins_and_own_groups() {
    let t = at(120, 40);
    let (_, own) = find(&t, "Release train");
    assert!(own.contains("◆"), "own group is marked: {own}");
    assert!(own.contains('2'), "count: {own}");
    // asks need you: the group of one shows the red mark with its count
    let heads: Vec<String> = t
        .render()
        .lines()
        .filter(|l| l.contains('▾'))
        .map(|l| l.chars().take(30).collect())
        .collect();
    assert!(heads.len() >= 4, "{heads:?}");
    assert!(
        heads.iter().any(|h| h.contains("●1") || h.contains("●2")),
        "needs-me mark on a group: {heads:?}"
    );
    let pins = t.render().lines().filter(|l| l.contains('★')).count();
    assert_eq!(pins, 2, "two pinned sessions:\n{}", left_part(&t));
}

#[test]
fn mouse_folds_and_unfolds_a_group() {
    let mut t = at(120, 40);
    let (y, _) = find(&t, "acme/infra");
    let before = left_part(&t);
    let rows_before = left::visible_len(&t.core.app);
    t.click(6, y);
    let after = left_part(&t);
    assert!(
        after.contains("▸ acme/infra") || after.contains("▸"),
        "{after}"
    );
    assert!(
        left::visible_len(&t.core.app) < rows_before,
        "{before}\n{after}"
    );
    t.click(6, y);
    assert_eq!(left::visible_len(&t.core.app), rows_before);
    assert_eq!(left_part(&t), before);
}

#[test]
fn compact_overlay_opens_with_zero_folds_by_keys_and_closes_with_esc() {
    let mut t = at(80, 24);
    assert!(!t.render().contains("Groups"));
    t.press("0");
    assert!(t.core.app.left_open);
    let open = t.render();
    assert!(open.contains("Groups"), "{open}");
    t.snapshot("left", "overlay_80x24");
    let rows = left::visible_len(&t.core.app);
    // cursor starts on the stage's selected session; left steps to its group, left folds it
    t.press("left").press("left");
    assert!(left::visible_len(&t.core.app) < rows, "{}", t.render());
    t.snapshot("left", "overlay_folded_80x24");
    t.press("right");
    assert_eq!(left::visible_len(&t.core.app), rows, "{}", t.render());
    t.press("esc");
    assert!(!t.core.app.left_open);
    assert!(!t.render().contains("Groups"));
}

#[test]
fn keys_fold_in_the_overlay_with_enter_and_space() {
    let mut t = at(80, 24);
    t.press("0");
    let rows = left::visible_len(&t.core.app);
    t.press("g").press("enter");
    assert!(left::visible_len(&t.core.app) < rows, "{}", t.render());
    t.press("space");
    assert_eq!(left::visible_len(&t.core.app), rows, "{}", t.render());
}

#[test]
fn click_on_a_session_puts_it_on_the_stage() {
    let mut t = at(120, 40);
    let want = fid(60);
    let (y, l) = find(&t, "Task 60");
    assert!(l.contains("Task 60"), "{l}");
    assert_ne!(on_stage(&t), Some(want.clone()));
    t.click(8, y);
    assert_eq!(on_stage(&t), Some(want));
}

#[test]
fn enter_on_a_session_in_the_overlay_puts_it_on_the_stage() {
    let mut t = at(80, 24);
    t.press("0").press("j");
    t.press("enter");
    assert!(on_stage(&t).is_some());
}

#[test]
fn rows_follow_the_gui_rules_and_are_flattened_once_per_read() {
    let mut t = at(120, 40);
    let st = &t.core.app.host.st;
    let want = neil_ui::view::fleet_rows_with(&st.all, None, &st.collapsed, &st.folded).len();
    let b0 = left::model_builds();
    assert_eq!(left::visible_len(&t.core.app), want);
    for _ in 0..30 {
        t.render();
        t.press("j");
    }
    assert_eq!(left::model_builds(), b0, "frames must not rebuild the rows");
}

#[test]
fn two_thousand_sessions_scroll_by_wheel() {
    let fx = {
        let all: Vec<usize> = (0..2000).collect();
        part(&all)
    };
    let mut t = tui(fx, 120, 40).0;
    assert!(left::visible_len(&t.core.app) >= 2000);
    let first = left_part(&t);
    t.wheel(5, 10, 10);
    assert_ne!(left_part(&t), first);
}
