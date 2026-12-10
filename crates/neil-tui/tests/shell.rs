//! Plan 0.11: the shell frame at the four width classes, layers, keys and mouse, on demo
//! data. Snapshots: `tests/snapshots/shell/`.

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;

fn shell(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(60)), cols, rows)
}

#[test]
fn shell_at_four_width_classes() {
    for (c, r) in [(80, 24), (120, 40), (160, 50), (200, 60)] {
        let t = shell(c, r);
        let s = t.render();
        assert!(s.contains("Ctrl+Q quit"), "{c}x{r}:\n{s}");
        assert!(s.contains("demo session 00000"), "{c}x{r}:\n{s}");
        assert_eq!(s.contains("Groups"), c >= 100, "Left column at {c}");
        assert_eq!(s.contains("Facts"), c >= 140, "Facts column at {c}");
        t.snapshot("shell", &format!("shell_{c}x{r}"));
    }
}

#[test]
fn too_small_says_so() {
    let t = shell(60, 20);
    assert!(t.render().contains("at least 80x24"));
}

#[test]
fn stage_keys_reach_the_reducer_and_esc_closes_its_layer() {
    use neil_ui::stage::answer::Layer;
    let mut t = shell(120, 40);
    t.press("?");
    assert_eq!(t.core.app.ui.stage_vm.layer, Some(Layer::Help));
    t.press("esc");
    assert_eq!(t.core.app.ui.stage_vm.layer, None);
    t.press(",");
    assert_eq!(t.core.app.ui.stage_vm.layer, Some(Layer::Menu));
    t.press("esc");
    t.snapshot("shell", "after_layers_120x40");
    assert!(!t.core.quit);
}

#[test]
fn ctrl_q_quits_from_a_layer() {
    let mut t = shell(80, 24);
    t.press(",").press("ctrl+q");
    assert!(t.core.quit);
}

#[test]
fn click_selects_and_wheel_scrolls_without_moving_selection() {
    let mut t = TestLoop::new(App::with_fleet(Fleet::demo(1000)), 200, 60);
    // Stage list: Line row 0, border row 1, first row at y=2; Left column is 30 wide.
    t.click(80, 7);
    assert_eq!(t.core.app.selected, 5);
    assert_eq!(t.core.focus.current(), Some("stage"));
    t.wheel(80, 20, 4);
    assert_eq!(t.core.app.selected, 5);
    let s = t.render();
    assert!(
        s.lines().nth(2).unwrap().contains("demo session 00012"),
        "{s}"
    );
    // a click on the Left column focuses it and picks the group
    t.click(5, 4);
    assert_eq!(t.core.focus.current(), Some("left"));
    assert_eq!(t.core.app.group_sel, 1);
}

#[test]
fn compact_overlays_open_and_close() {
    let mut t = shell(80, 24);
    t.press("0");
    assert!(t.render().contains("Groups"));
    t.press("esc");
    assert!(!t.render().contains("Groups"));
    t.press("alt+b");
    assert!(t.render().contains("Facts"));
    t.snapshot("shell", "facts_overlay_80x24");
}

#[test]
fn tab_is_the_stage_s_next_pane_not_the_focus_ring() {
    let mut t = shell(200, 60);
    assert_eq!(t.core.focus.current(), Some("stage"));
    t.press("tab").press("shift+tab");
    assert_eq!(t.core.focus.current(), Some("stage"));
}

#[test]
fn legacy_terminal_keys_drive_the_shell() {
    let mut t = shell(120, 40);
    t.proto = neil_tui::rt::input::Proto::Legacy;
    t.press("?");
    assert!(t.core.app.ui.stage_vm.layer.is_some());
    t.press("esc").press("ctrl+q");
    assert!(t.core.quit);
}
