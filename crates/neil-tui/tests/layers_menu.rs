//! Plan 4.1: the menu is the reducer's panel (`Layer::Menu`), drawn from its view-model:
//! type narrows, Enter acts only on an arrow-chosen row. Also the profile list and the group
//! fields. Snapshots: `tests/snapshots/layers/{menu,profile,group}_*.snap`.

#[path = "support/stage.rs"]
mod stage;

use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_ui::stage::answer::Layer as L;
use neil_ui::stage::menu::menu;

fn shell(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(20)), cols, rows)
}

fn layer(t: &TestLoop<App>) -> Option<L> {
    t.core.app.host.st.stage_vm.layer
}

fn hits(t: &TestLoop<App>) -> usize {
    menu(&t.core.app.host.st).map_or(0, |m| m.hits.len())
}

fn row(t: &TestLoop<App>) -> Option<usize> {
    menu(&t.core.app.host.st).and_then(|m| m.row)
}

#[test]
fn opens_with_the_map_and_closes_with_esc() {
    let mut t = shell(120, 40);
    t.press(",");
    assert_eq!(layer(&t), Some(L::Menu));
    assert!(t.core.app.layers.is_empty());
    let s = t.render();
    assert!(s.contains("Menu") && s.contains("GO"), "{s}");
    assert_eq!(row(&t), None);
    t.press("esc");
    assert_eq!(layer(&t), None);
    t.press(",");
    assert_eq!(layer(&t), Some(L::Menu));
}

#[test]
fn typing_narrows_and_backspace_widens() {
    let mut t = shell(120, 40);
    t.press(",").type_text("pin");
    let narrowed = hits(&t);
    assert!(narrowed > 0);
    assert_eq!(menu(&t.core.app.host.st).unwrap().find.as_str(), "pin");
    let first = menu(&t.core.app.host.st)
        .unwrap()
        .rows()
        .next()
        .unwrap()
        .label
        .clone();
    assert!(t.render().contains(&first));
    t.type_text("jk");
    assert_eq!(t.core.app.selected, 0, "typed j/k belong to the field");
    t.press("backspace").press("backspace");
    assert_eq!(hits(&t), narrowed);
    t.press("backspace").press("backspace").press("backspace");
    assert!(menu(&t.core.app.host.st).unwrap().shows_map());
    t.paste("zzzzqqqq");
    assert_eq!(hits(&t), 0);
    assert!(t.render().contains("Nothing found"));
}

#[test]
fn enter_without_an_arrow_does_nothing() {
    let mut t = shell(120, 40);
    t.press(",").type_text("pin").press("enter");
    assert_eq!(layer(&t), Some(L::Menu));
}

#[test]
fn down_enter_acts_on_the_chosen_row_and_closes() {
    let mut t = shell(120, 40);
    t.press(",").type_text("pin").press("down");
    assert_eq!(row(&t), Some(0));
    t.press("enter");
    assert_ne!(layer(&t), Some(L::Menu), "the row acted");
    // typing again resets the arrow choice
    t.press(",").type_text("a").press("down").type_text("b");
    assert_eq!(row(&t), None);
}

#[test]
fn up_chooses_the_last_row() {
    let mut t = shell(120, 40);
    t.press(",").type_text("s").press("up");
    assert_eq!(row(&t), Some(hits(&t) - 1));
}

#[test]
fn a_click_on_a_row_chooses_and_acts_like_the_keys() {
    let mut t = shell(120, 40);
    t.press(",").type_text("setup");
    let s = t.render();
    let (y, x) = s
        .lines()
        .enumerate()
        .skip(5)
        .find_map(|(y, l)| l.find("etup").map(|x| (y, x)))
        .expect("a setup row");
    t.click(x as u16, y as u16);
    assert_eq!(layer(&t), None, "the row acted");
    assert_eq!(
        t.core.app.layers,
        vec![neil_tui::views::layers::Layer::Setup],
        "the menu row opened the setup layer"
    );
}

#[test]
fn the_capabilities_row_opens_the_capabilities_layer() {
    let mut t = shell(120, 40);
    t.press(",")
        .type_text("what can i do")
        .press("down")
        .press("enter");
    assert_eq!(layer(&t), None);
    assert_eq!(
        t.core.app.layers,
        vec![neil_tui::views::layers::Layer::Capabilities]
    );
    assert!(t.render().contains("Capabilities"));
}

#[test]
fn profile_list_is_drawn_and_chosen_by_keys() {
    let mut t = shell(120, 40);
    t.press("shift+p");
    assert_eq!(layer(&t), Some(L::Profile));
    let s = t.render();
    assert!(s.contains("Profile") && s.contains("Esc close"), "{s}");
    t.press("down");
    assert!(t.core.app.host.st.stage_vm.dot_row.is_some());
    t.snapshot("layers", "profile_120x40");
    t.press("esc");
    assert_eq!(layer(&t), None);
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = shell(c, r);
        t.press(",");
        t.snapshot("layers", &format!("menu_map_{c}x{r}"));
        t.type_text("s").press("down");
        let s = t.render();
        assert!(s.contains("Menu"), "{c}x{r}:\n{s}");
        t.snapshot("layers", &format!("menu_{c}x{r}"));
    }
}

/// The Sessions lens over a few sessions: `Shift+G` is the group picker, `Ctrl+N` the title
/// field of a new group.
fn lens() -> TestLoop<App> {
    use neil_board::SessionView;
    use neil_core::{Light, config::load_str};
    use neil_rules::SessionFacts;
    use neil_tui::views::lens::host::Host;
    const NOW: i64 = 1_700_000_000;
    let views: Vec<SessionView> = (0..4)
        .map(|i| SessionView {
            facts: SessionFacts {
                id: format!("s{i:05}").parse().unwrap(),
                repo: Some(format!("acme/demo-{}", i % 3)),
                status: "running".into(),
                state: "working".into(),
                light: Light::Green,
                age_secs: 60 + i as u64,
                unread: 0,
                context: None,
                blocked_children: 0,
            },
            parent: None,
            title: format!("Demo task {i}"),
            overlay: Default::default(),
            prs: vec![],
            archived: false,
            attention: vec![],
            profile: "default".into(),
            cloud_session_id: None,
            location: Default::default(),
            agent: Default::default(),
            discovered: false,
            subagents: vec![],
            branch: None,
            status_child: false,
            last_change: NOW - 60,
            last_seen: None,
            work_dir: None,
            checkout: None,
            clone_plan: None,
        })
        .collect();
    let mut a = App::with_fleet(Fleet::demo(5));
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    a.host = Host::new(std::sync::Arc::new(cfg));
    a.host.feed_views(views, NOW);
    let mut t = TestLoop::new(a, 120, 40);
    t.press("alt+s");
    t
}

#[test]
fn group_picker_and_name_field_are_drawn_and_keyed_by_the_reducer() {
    let mut t = lens();
    t.press("shift+g");
    assert_eq!(layer(&t), Some(L::GroupPick));
    let s = t.render();
    assert!(
        s.contains("Move 1 session to") && s.contains("new group…"),
        "{s}"
    );
    t.snapshot("layers", "group_pick_120x40");
    // a click on the row is the keys: choose "new group…" and act -> the title field
    let (y, x) = s
        .lines()
        .enumerate()
        .find_map(|(y, l)| l.find("new group…").map(|x| (y, x)))
        .expect("row");
    t.click(x as u16, y as u16);
    assert_eq!(layer(&t), Some(L::GroupName));
    t.type_text("Epic");
    let s = t.render();
    assert!(s.contains("New group") && s.contains("Epic"), "{s}");
    t.snapshot("layers", "group_name_120x40");
    t.paste("!");
    assert!(t.render().contains("Epic!"));
    t.press("esc");
    assert_eq!(layer(&t), None);
}
