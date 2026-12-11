//! Plan 3.1: the Queue and Sessions lenses over the reducer of `neil-ui`, on demo data.
//! Snapshots: `tests/snapshots/lens/`.

use neil_board::SessionView;
use neil_core::{Light, config::load_str};
use neil_rules::SessionFacts;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::lens::host::Host;
use neil_ui::Cmd;
use neil_ui::bulk::Batch;
use neil_ui::stage::LensId;
use std::sync::Arc;

const NOW: i64 = 1_700_000_000;

fn fleet(n: usize) -> Vec<SessionView> {
    let lights = [Light::Green, Light::Red, Light::Yellow, Light::Grey];
    let states = ["working", "needs_me", "stalled", "done"];
    (0..n)
        .map(|i| SessionView {
            facts: SessionFacts {
                id: format!("s{i:05}").parse().unwrap(),
                repo: Some(format!("acme/demo-{}", i % 3)),
                status: "running".into(),
                state: states[i % 4].into(),
                light: lights[i % 4],
                age_secs: (i as u64 * 37) % 4000 + 60,
                unread: 0,
                context: None,
                blocked_children: 0,
            },
            parent: None,
            title: format!("Demo task {i}: refactor module {}", i % 7),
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
            branch: Some(format!("demo/branch-{i}")),
            status_child: false,
            last_change: NOW - ((i as i64 * 37) % 4000 + 60),
            last_seen: None,
            work_dir: None,
            checkout: None,
            clone_plan: None,
        })
        .collect()
}

fn app(n: usize) -> App {
    let mut a = App::with_fleet(Fleet::demo(5));
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    a.host = Host::new(Arc::new(cfg));
    a.host.feed_views(fleet(n), NOW);
    a
}

fn lens(n: usize, cols: u16, rows: u16, key: &str) -> TestLoop<App> {
    let mut t = TestLoop::new(app(n), cols, rows);
    t.press(key);
    t
}

#[test]
fn sessions_and_queue_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = lens(30, c, r, "alt+s");
        assert_eq!(t.core.app.host.lens(), Some(LensId::Sessions));
        let s = t.render();
        assert!(s.contains("Sessions"), "{c}x{r}:\n{s}");
        assert!(s.contains("Demo task"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("sessions_{c}x{r}"));
        let t = lens(30, c, r, "alt+g");
        assert_eq!(t.core.app.host.lens(), Some(LensId::Queue));
        let s = t.render();
        assert!(s.contains("Queue"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("queue_{c}x{r}"));
    }
}

#[test]
fn empty_lens_says_so() {
    let t = lens(0, 80, 24, "alt+s");
    assert!(t.render().contains("empty"), "{}", t.render());
    t.snapshot("lens", "sessions_empty_80x24");
}

#[test]
fn bulk_archive_of_marked_rows_is_one_undo_entry() {
    let mut t = lens(30, 120, 40, "alt+s");
    let undo = t.core.app.host.st.stage_vm.undo.len();
    t.press("space")
        .press("j")
        .press("space")
        .press("j")
        .press("space");
    assert_eq!(t.core.app.host.vm.marked, 3, "{}", t.render());
    t.press("a");
    assert!(t.render().contains("Archive 3 sessions"), "{}", t.render());
    t.press("ctrl+enter");
    let host = &t.core.app.host;
    assert_eq!(host.st.stage_vm.undo.len(), undo + 1, "one entry for all");
    assert!(
        matches!(&host.unrun[..], [Cmd::Batch(Batch::Archive(ids))] if ids.len() == 3),
        "{:?}",
        host.unrun
    );
    t.snapshot("lens", "sessions_after_archive_120x40");
}

#[test]
fn a_click_selects_and_never_answers() {
    let mut t = lens(30, 120, 40, "alt+s");
    let before = t.core.app.host.selected();
    let undo = t.core.app.host.st.stage_vm.undo.len();
    // Border row 1, then the head (2 lines): rows start at y = 4 in the Stage frame.
    t.click(40, 9);
    let host = &t.core.app.host;
    assert_ne!(host.selected(), before);
    assert!(host.unrun.is_empty(), "{:?}", host.unrun);
    assert_eq!(host.st.stage_vm.undo.len(), undo);
    assert_eq!(host.vm.marked, 0);
}

#[test]
fn keys_work_without_the_kitty_protocol() {
    let mut t = lens(30, 120, 40, "alt+s");
    t.proto = Proto::Legacy;
    t.press("j").press("j").press("space");
    assert_eq!(t.core.app.host.vm.marked, 1);
    t.press("esc");
    assert_eq!(t.core.app.host.vm.marked, 0, "Esc clears the marks first");
    t.press("/").type_text("task 4");
    assert!(t.render().contains("task 4"));
    t.press("esc").press("esc");
    t.press("alt+g");
    assert_eq!(t.core.app.host.lens(), Some(LensId::Queue));
}
