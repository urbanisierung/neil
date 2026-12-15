//! Plan 1.5: the Facts column and overlay, drawn from the reducer's facts block.
//! Snapshots: `tests/snapshots/facts/`.

#[path = "support/stage.rs"]
mod stage;

use stage::*;

use neil_tui::{App, rt::test::TestLoop};
use neil_ui::stage::{ObjectRef, Pane, StageKind};

/// A TUI with a Focus pane on the hosted yes / no ask (its facts off).
fn focused(cols: u16, rows: u16) -> TestLoop<App> {
    let (mut t, _) = tui(hosted_asks(), cols, rows);
    let vm = &mut t.core.app.host.st.stage_vm;
    vm.kind = StageKind::Focus;
    vm.panes = vec![Pane::new(
        ObjectRef::Session(fid(ASK_YES_NO)),
        StageKind::Focus,
    )];
    vm.focus = 0;
    t
}

fn shown(t: &TestLoop<App>) -> String {
    t.render()
}

#[test]
fn column_snapshots_at_wide_classes() {
    for (c, r) in [(160, 50), (200, 60)] {
        let mut t = focused(c, r);
        t.press("alt+b");
        let s = shown(&t);
        assert!(s.contains("Facts"), "{c}x{r}:\n{s}");
        t.snapshot("facts", &format!("column_asks_{c}x{r}"));
    }
}

#[test]
fn overlay_snapshots_at_narrow_classes_and_esc_closes() {
    for (c, r) in [(80, 24), (120, 40)] {
        let mut t = focused(c, r);
        t.press("alt+b");
        assert!(t.core.app.facts_open);
        let s = shown(&t);
        assert!(s.contains("Facts"), "{c}x{r}:\n{s}");
        t.snapshot("facts", &format!("overlay_asks_{c}x{r}"));
        // Esc closes the overlay; where a column fits there is none and Alt+B is the pane's flag.
        t.press("esc");
        assert!(!t.core.app.facts_open, "{c}x{r}");
    }
}

#[test]
fn alt_b_toggles_and_brackets_reach_the_reducer() {
    let mut t = focused(200, 60);
    let before = t.core.app.host.st.stage_vm.pane().unwrap().facts;
    t.press("alt+b");
    assert_eq!(t.core.app.host.st.stage_vm.pane().unwrap().facts, !before);
    t.press("alt+b");
    assert_eq!(t.core.app.host.st.stage_vm.pane().unwrap().facts, before);
    let p0 = t.core.app.host.st.stage_vm.pane().unwrap().facts_page;
    t.press("]");
    t.press("[");
    assert_eq!(t.core.app.host.st.stage_vm.pane().unwrap().facts_page, p0);
}

#[test]
fn facts_do_not_leak_the_question() {
    let mut t = focused(200, 60);
    t.press("alt+b");
    let s = shown(&t);
    let q = t.core.app.host.st.stage_vm.pane().map(|p| p.facts_page);
    assert!(q.is_some());
    // The column never prints a pending question's body.
    assert!(!s.contains("Which option"), "{s}");
}

#[test]
fn paging_by_keys_and_by_clicking_the_labels() {
    let mut t = focused(200, 60);
    t.press("alt+b");
    let page = |t: &TestLoop<App>| t.core.app.host.st.stage_vm.pane().unwrap().facts_page;
    let s = shown(&t);
    assert!(s.contains("page 1 of 2"), "{s}");
    t.press("]");
    assert_eq!(page(&t), 1);
    assert!(shown(&t).contains("page 2 of 2"));
    t.press("[");
    assert_eq!(page(&t), 0);
    // click on the "next ]" label
    let (x, y) = locate(&shown(&t), "next ]").expect("next label");
    t.click(x, y);
    assert_eq!(page(&t), 1);
    let (x, y) = locate(&shown(&t), "[ prev").expect("prev label");
    t.click(x, y);
    assert_eq!(page(&t), 0);
}

fn locate(s: &str, needle: &str) -> Option<(u16, u16)> {
    s.lines().enumerate().find_map(|(y, l)| {
        let x = l.find(needle)?;
        Some((l[..x].chars().count() as u16, y as u16))
    })
}
