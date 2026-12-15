//! Plan 6.9: new project from a prompt. Nothing is created, started or written before
//! Create. Snapshots: `tests/snapshots/home/plan_*`.

#[path = "support/home_rig.rs"]
mod rig;

use neil_tui::views::home::Page;
use neil_tui::views::home::plan::{Phase, name_of};
use rig::{Fake, Rig, demo_plan, rig as mk};

const SIZES: [(u16, u16); 2] = [(80, 24), (120, 30)];

fn fake() -> Fake {
    Fake {
        plan: Some(demo_plan()),
        ..Default::default()
    }
}

fn planned(c: u16, r: u16) -> Rig {
    let mut g = mk(fake(), c, r);
    g.open(Page::Plan);
    g.type_text("Add invoices to acme/api");
    g.press("alt+enter");
    g
}

fn phase(g: &Rig) -> &Phase {
    &g.t.core.app.home.plan.phase
}

#[test]
fn nothing_is_created_before_create() {
    let mut g = planned(120, 30);
    assert!(matches!(phase(&g), Phase::Review(_)));
    // Only the planner ran. No apply, no create_project, no add_activity.
    assert_eq!(g.store.calls(), ["plan"]);
    // Going around the checklist does not create anything either.
    g.press("e");
    assert!(matches!(phase(&g), Phase::Edit));
    g.press("alt+enter");
    g.press("x");
    assert!(g.t.core.app.home.page.is_none());
    for c in g.store.calls() {
        assert_eq!(c, "plan", "{c}");
    }
    // Create runs the plan once.
    let mut g = planned(120, 30);
    g.press("enter");
    assert_eq!(g.store.calls(), ["plan", "apply"]);
    assert!(matches!(phase(&g), Phase::Done(l) if l.len() == 4));
    assert!(g.screen().contains("Done"), "{}", g.screen());
}

#[test]
fn escape_while_planning_drops_the_late_answer() {
    let mut g = mk(fake(), 80, 24);
    g.open(Page::Plan);
    g.type_text("hello");
    // The job runs at once; hold its answer by taking the page back before the pump.
    g.t.press("alt+enter");
    g.t.press("esc");
    g.pump();
    assert!(matches!(phase(&g), Phase::Edit), "{:?}", phase(&g));
    // Esc also tells the store to kill the planner child.
    assert_eq!(g.store.calls(), ["plan", "plan_cancel"]);
}

#[test]
fn create_empty_uses_no_ai() {
    let mut g = mk(fake(), 120, 30);
    g.open(Page::Plan);
    g.press("alt+e");
    assert!(g.screen().contains("Type a name"), "{}", g.screen());
    g.type_text("Side project");
    g.type_text(" notes");
    g.press("alt+e");
    assert_eq!(g.store.calls(), ["create_project:Side project notes"]);
    assert!(matches!(phase(&g), Phase::Done(_)));
    // From the checklist, `E` does the same with the prompt's first line.
    let mut g = planned(120, 30);
    g.press("shift+e");
    assert_eq!(
        g.store.calls(),
        ["plan", "create_project:Add invoices to acme/api"]
    );
    assert_eq!(name_of("\n  First line \nsecond"), "First line");
}

#[test]
fn an_empty_prompt_is_not_planned() {
    let mut g = mk(fake(), 80, 24);
    g.open(Page::Plan);
    g.press("alt+enter");
    assert!(g.store.calls().is_empty());
    assert!(g.screen().contains("Say what you want"), "{}", g.screen());
}

#[test]
fn a_planner_error_returns_to_the_prompt_with_its_text() {
    let mut g = mk(Fake::default(), 80, 24);
    g.open(Page::Plan);
    g.type_text("anything");
    g.press("alt+enter");
    assert!(matches!(phase(&g), Phase::Edit));
    let s = g.screen();
    assert!(s.contains("no plan") && s.contains("anything"), "{s}");
}

#[test]
fn paste_goes_into_the_field_and_never_plans() {
    let mut g = mk(fake(), 80, 24);
    g.open(Page::Plan);
    g.t.paste("line one\nline two");
    g.pump();
    assert!(g.screen().contains("line two"), "{}", g.screen());
    assert!(g.store.calls().is_empty());
}

#[test]
fn clicking_the_plan_button_plans() {
    let mut g = mk(fake(), 120, 30);
    g.open(Page::Plan);
    g.type_text("go");
    let (x, y) = find(&g.screen(), "Alt+Enter Plan");
    g.t.click(x, y);
    g.pump();
    assert_eq!(g.store.calls(), ["plan"]);
}

fn find(screen: &str, needle: &str) -> (u16, u16) {
    for (y, l) in screen.lines().enumerate() {
        if let Some(i) = l.find(needle) {
            return (l[..i].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle} not on screen:\n{screen}");
}

#[test]
fn snapshots() {
    for (c, r) in SIZES {
        let mut g = mk(fake(), c, r);
        g.open(Page::Plan);
        g.t.snapshot("home", &format!("plan_empty_{c}x{r}"));
        g.type_text("Add invoices to acme/api");
        // Planning: the job answered at once, so look at the screen before the pump.
        g.t.press("alt+enter");
        assert!(g.screen().contains("Planning…"), "{}", g.screen());
        g.t.snapshot("home", &format!("plan_planning_{c}x{r}"));
        g.pump();
        let s = g.screen();
        assert!(s.contains("Add repository acme/api"), "{s}");
        g.t.snapshot("home", &format!("plan_checklist_{c}x{r}"));
    }
}
