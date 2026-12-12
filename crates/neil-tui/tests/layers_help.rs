//! Plan 4.2: help (`?`, F1) is the reducer's sheet, drawn from its view-model; the
//! capabilities tab stays a layer of the shell.
//! Snapshots: `tests/snapshots/layers/help_*`, `tests/snapshots/dialogs/capabilities_*`.

use neil_core::config::Config;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::RtMsg;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::layers::Layer;
use neil_ui::stage::answer::Layer as L;
use neil_ui::stage::layers::DO_PAGE;

fn shell(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(20)), cols, rows)
}

fn caps(cols: u16, rows: u16) -> TestLoop<App> {
    let mut t = shell(cols, rows);
    t.msg(neil_tui::Msg::Rt(RtMsg::OpenLayer(Layer::Capabilities)));
    t
}

fn layer(t: &TestLoop<App>) -> Option<L> {
    t.core.app.host.st.stage_vm.layer
}

#[test]
fn question_mark_opens_and_esc_closes() {
    let mut t = shell(120, 40);
    t.press("?");
    assert_eq!(layer(&t), Some(L::Help));
    assert!(t.core.app.layers.is_empty(), "the reducer owns it");
    let s = t.render();
    assert!(s.contains("Help") && s.contains("Esc close"), "{s}");
    assert_eq!(t.core.app.host.st.help_page, 0);
    t.press("esc");
    assert_eq!(layer(&t), None);
    // `?` again closes
    t.press("?").press("?");
    assert_eq!(layer(&t), None);
}

#[test]
fn f1_opens_how_do_i_and_tab_cycles_to_capabilities() {
    let mut t = shell(120, 40);
    t.press("f1");
    assert_eq!(layer(&t), Some(L::Help));
    assert_eq!(t.core.app.host.st.help_page, DO_PAGE);
    assert!(t.render().contains("[How do I…]"));
    // How do I → Keys → What can I do (the shell's own layer) → How do I
    t.press("tab");
    assert_eq!(t.core.app.host.st.help_page, 0);
    assert!(t.render().contains("[Keys]") || t.render().contains("Keys"));
    t.press("tab");
    assert_eq!(layer(&t), None);
    assert_eq!(t.core.app.layers, vec![Layer::Capabilities]);
    t.press("tab");
    assert!(t.core.app.layers.is_empty());
    assert_eq!(layer(&t), Some(L::Help));
    assert_eq!(t.core.app.host.st.help_page, DO_PAGE);
}

#[test]
fn pgdn_pages_and_pgup_returns() {
    let mut t = shell(80, 24);
    t.press("?");
    let first = t.render();
    assert!(first.contains("page 1/"), "{first}");
    t.press("pagedown");
    let second = t.render();
    assert!(second.contains("page 2/"), "{second}");
    assert_ne!(first, second);
    t.press("pageup");
    assert_eq!(t.render(), first);
}

/// Every section and line of the reducer's help is on some page.
#[test]
fn every_line_comes_from_the_registry() {
    let mut t = shell(200, 60);
    t.press("?");
    let ctx_sections = neil_ui::stage::layers::help_sections;
    let sections = neil_tui::views::stage::drive::with_ctx(&t.core.app.src, 0, |ctx| {
        ctx_sections(&t.core.app.host.st, ctx)
    });
    assert!(sections.iter().map(|s| s.hints.len()).sum::<usize>() > 10);
    let mut all = String::new();
    for _ in 0..12 {
        all.push_str(&t.render());
        t.press("pagedown");
    }
    for s in &sections {
        assert!(all.contains(&s.title), "section {}", s.title);
        for h in &s.hints {
            let label: String = h.label.chars().take(14).collect();
            assert!(all.contains(&label), "{} / {}", h.keys, h.label);
        }
    }
}

#[test]
fn capabilities_rows_come_from_the_registry_and_run_goes_to_pending() {
    let mut t = caps(120, 40);
    let s = t.render();
    assert!(s.contains("Capabilities") && s.contains("Filter:"), "{s}");
    let rows = neil_ui::capabilities::rows(
        &neil_core::capabilities::Ctx {
            cfg: &Config::default(),
            checklist: None,
            workflows: 0,
            tools: 0,
            plugins: 0,
        },
        None,
    );
    assert!(s.contains(&rows[0].title[..10]) || s.contains("Sessions"));
    t.press("down").press("enter");
    assert!(t.core.app.layers.is_empty(), "Run closes the dialog");
    // The action went to the dispatcher: queued, or (the actions of lane 4.5-4.8: dialogs,
    // settings, perf) already opened by `dialogs::open_action`.
    let app = &t.core.app;
    let taken = usize::from(app.dialogs.open.is_some() || app.settings.open || app.row.perf);
    assert_eq!(app.lu.pending.len() + taken, 1);
}

#[test]
fn capabilities_filter_and_esc() {
    let mut t = caps(120, 40);
    t.press("/").type_text("rules");
    let s = t.render();
    assert!(s.contains("rules▏") && !s.contains("/ to filter"), "{s}");
    t.press("esc");
    assert_eq!(t.core.app.layers, vec![Layer::Capabilities]);
    t.press("esc");
    assert!(t.core.app.layers.is_empty());
}

#[test]
fn snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = shell(c, r);
        t.press("?");
        t.snapshot("layers", &format!("help_{c}x{r}"));
        let t = caps(c, r);
        t.snapshot("dialogs", &format!("capabilities_{c}x{r}"));
    }
    let mut t = shell(120, 40);
    t.press("f1");
    t.snapshot("layers", "help_do_120x40");
}

/// A shell with the lanes as the screen (no store: the lanes' keys do not need one).
fn lanes_shell(cols: u16, rows: u16) -> TestLoop<App> {
    let mut app = App::with_fleet(Fleet::demo(1));
    app.lanes.on = true;
    TestLoop::new(app, cols, rows)
}

/// V2 (tui8): `?` over the lanes lists the focused lane's keys first, from the same
/// `keys::lanes` tables the footer reads, then the lanes' global keys and the Esc rule.
#[test]
fn help_in_each_lane_lists_that_lanes_keys() {
    use neil_tui::views::lanes::{Lane, Msg as LM};
    use neil_ui::stage::keys::lanes as k;
    for (lane, title, table) in [
        (Lane::Projects, "PROJECTS LANE", k::PROJECTS),
        (Lane::Activities, "ACTIVITIES LANE", k::ACTIVITIES),
        (Lane::Details, "DETAILS LANE", k::DETAILS),
    ] {
        let mut t = lanes_shell(200, 60);
        t.msg(neil_tui::Msg::Lanes(LM::Focus(lane)));
        t.press("?");
        assert_eq!(layer(&t), Some(L::Help), "{title}");
        let s = t.render();
        assert!(s.contains(title), "{title}:\n{s}");
        for (key, label) in table {
            let label: String = label.chars().take(14).collect();
            assert!(s.contains(&label), "{title}: {key} {label}\n{s}");
        }
        // The other lanes' titles are not on it.
        for other in ["PROJECTS LANE", "ACTIVITIES LANE", "DETAILS LANE"] {
            assert!(other == title || !s.contains(other), "{title}: {other}");
        }
        assert!(
            s.contains("LANES") && s.contains("clears typed text,"),
            "{s}"
        );
        assert!(s.contains("it never quits"), "V8: the Esc rule\n{s}");
        t.press("esc");
        assert_eq!(layer(&t), None);
    }
}

/// V3 (tui8): `F1` in a modal of the lanes opens help on its keys; `Esc` closes help and
/// the modal stays.
#[test]
fn f1_in_a_lanes_modal_opens_help_on_its_keys() {
    use neil_tui::views::lanes::Msg as LM;
    let mut t = lanes_shell(200, 60);
    t.msg(neil_tui::Msg::Lanes(LM::Profiles(
        neil_tui::views::lanes::profiles::Msg::Open,
    )));
    assert!(t.core.app.lanes.profiles.is_some());
    t.press("f1");
    assert_eq!(layer(&t), Some(L::Help));
    let s = t.render();
    assert!(s.contains("SESSION PROFILES"), "{s}");
    assert!(s.contains("start quick session"), "{s}");
    t.press("esc");
    assert_eq!(layer(&t), None);
    assert!(t.core.app.lanes.profiles.is_some(), "the modal stays");
}

#[test]
fn lanes_help_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let mut t = lanes_shell(c, r);
        t.press("?");
        t.snapshot("layers", &format!("help_lanes_{c}x{r}"));
    }
}
