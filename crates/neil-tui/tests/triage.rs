//! Triage (plan 1.2): the answer card, the answer-safety rules through the terminal's key
//! path and the pointer, the confirm bar, snapshots, and the cost of the view on fixture F.
#[path = "support/stage.rs"]
mod stage;

use neil_tui::rt::{Fx, MouseIn, Program, RtMsg};
use neil_tui::ui::{Node, col, text};
use neil_tui::views::layers::confirm;
use neil_tui::views::stage::triage;
use neil_tui::{App, Msg, rt::test::TestLoop};
use ratatui::crossterm::event::KeyEvent;
use stage::*;

/// The triage body in a frame, as the pane frame (1.4) will hold it: the head line, the
/// body, the confirm bar over the bottom. Everything else is the [`App`].
struct Pane(App);

impl Program for Pane {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        self.0.update(m, fx);
    }
    fn view(&self) -> Node<Msg> {
        let head = triage::head(&self.0, 0).unwrap_or_default();
        let mut kids = vec![
            Node::from(text(head).class("truncate text-fg")),
            triage::view(&self.0, 0),
        ];
        kids.extend(confirm::view(&self.0));
        col("", kids)
    }
    fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
        self.0.key(k, kitty)
    }
    fn intercept(&self, k: &KeyEvent, kitty: bool, focus: Option<&str>) -> Option<Msg> {
        self.0.intercept(k, kitty, focus)
    }
    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        self.0.text_key(k)
    }
    fn typing(&self) -> bool {
        self.0.typing()
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
    }
    fn focus(&self, g: bool) -> Option<Msg> {
        self.0.focus(g)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        Some(Msg::Rt(RtMsg::Resized(c, r)))
    }
}

fn pane(fx: Fixture, cols: u16, rows: u16) -> TestLoop<Pane> {
    let (t, _) = tui(fx, cols, rows);
    let app = t.core.app;
    let at = app.now_ms();
    let mut t = TestLoop::new(Pane(app), cols, rows);
    // The stage starts on its first event (a board read and its tick in the app).
    t.msg(Msg::Stage(neil_tui::views::stage::Msg::Tick(at)));
    t
}

fn app(t: &TestLoop<Pane>) -> &App {
    &t.core.app.0
}

fn sends(t: &TestLoop<Pane>) -> Vec<&neil_ui::Cmd> {
    (app(t).host.unrun.iter())
        .filter(|c| {
            matches!(
                c,
                neil_ui::Cmd::Answer { .. } | neil_ui::Cmd::SendLine { .. }
            )
        })
        .collect()
}

/// The cells of the first line that contains `s`.
fn find(t: &TestLoop<Pane>, s: &str) -> Option<(u16, u16)> {
    t.render().lines().enumerate().find_map(|(y, l)| {
        let i = l.find(s)?;
        let x = l[..i].chars().count();
        Some((x as u16, y as u16))
    })
}

#[test]
fn the_card_shows_question_options_and_head() {
    let t = pane(hosted_asks(), 120, 40);
    let s = t.render();
    let head = s.lines().next().unwrap();
    assert!(head.contains("here because"), "{head}");
    assert!(head.starts_with("1 of "), "{head}");
    assert!(s.contains("DECISION"), "{s}");
    assert!(s.contains("Nothing selected. Nothing is sent yet."), "{s}");
}

#[test]
fn answer_key_right_after_typing_is_ignored_and_esc_turns_keys_on() {
    let mut t = pane(hosted_asks(), 120, 40);
    t.press("x").press("y").press("enter");
    assert!(sends(&t).is_empty(), "{:?}", app(&t).host.unrun);
    assert!(t.render().contains("Keys are off"), "{}", t.render());
    t.press("esc");
    assert!(!t.render().contains("Keys are off"), "{}", t.render());
    t.press("y").press("enter");
    assert_eq!(
        answers(&t_app(&t)),
        [(fid(ASK_YES_NO), neil_runner::Answer::Yes.bytes().to_vec())]
    );
}

fn t_app(t: &TestLoop<Pane>) -> AppView<'_> {
    AppView(app(t))
}

/// `answers` of the support module reads a `TestLoop<App>`; this is the same on `Pane`.
struct AppView<'a>(&'a App);

fn answers(v: &AppView<'_>) -> Vec<(neil_core::SessionId, Vec<u8>)> {
    (v.0.host.unrun.iter())
        .filter_map(|c| match c {
            neil_ui::Cmd::Answer { guard, a } => {
                Some((guard.session_id.clone(), a.bytes().to_vec()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_click_on_an_option_selects_and_never_sends() {
    let mut t = pane(hosted_asks(), 120, 40);
    // the option row: the selection mark column, then the cap
    let (x, y) = find(&t, "  y  Yes")
        .map(|(x, y)| (x + 2, y))
        .expect("an option row");
    t.click(x, y);
    assert!(t.render().contains("Will send"), "{}", t.render());
    for _ in 0..3 {
        t.click(x, y);
        t.click(x + 3, y);
    }
    assert!(sends(&t).is_empty(), "{:?}", app(&t).host.unrun);
}

#[test]
fn clicks_anywhere_on_the_card_never_answer() {
    for fx in [hosted_asks(), part(&[ASK_NUMBERED])] {
        let mut t = pane(fx, 120, 40);
        // select first, so an `Enter` cap would send if one were clickable
        let k = if t.render().contains("  y  Yes") {
            "y"
        } else {
            "1"
        };
        t.press(k);
        for y in 0..40 {
            for x in (0..120).step_by(2) {
                t.click(x, y);
            }
        }
        assert!(sends(&t).is_empty(), "{:?}", app(&t).host.unrun);
    }
}

#[test]
fn a_send_key_is_never_click_safe() {
    use neil_ui::stage::keys::Scope;
    let enter: neil_ui::KeyChord = "enter".parse().unwrap();
    let ctrl_enter: neil_ui::KeyChord = "ctrl+enter".parse().unwrap();
    for s in [Scope::Normal, Scope::Confirm] {
        for c in [&enter, &ctrl_enter] {
            let sends = s.resolve(c).is_some_and(|a| {
                a.verb == neil_ui::stage::keys::Verb::Send || a.name.contains("accept")
            });
            assert!(!(sends && triage::click_safe(s, c)), "{s:?} {c:?}");
        }
    }
    let t = pane(hosted_asks(), 120, 40);
    let scope = neil_tui::views::stage::drive::scope(app(&t), app(&t).now_ms());
    assert!(triage::click_safe(scope, &"y".parse().unwrap()));
    assert!(!triage::click_safe(scope, &enter));
}

#[test]
fn the_confirm_bar_shows_the_reducers_words_and_ctrl_enter_accepts() {
    let mut t = pane(hosted_asks(), 120, 40);
    t.press("shift+x");
    let words = confirm::text(app(&t)).expect("a confirm");
    let s = t.render();
    assert!(s.contains("CONFIRM"), "{s}");
    assert!(s.contains(&words[..20]), "{s}");
    // a click on the bar never accepts
    for x in 0..120 {
        t.click(x, 39);
    }
    assert!(app(&t).host.unrun.is_empty(), "{:?}", app(&t).host.unrun);
    assert!(
        confirm::text(app(&t)).is_some(),
        "a click on the bar does nothing"
    );
    t.press("ctrl+enter");
    assert!(
        app(&t)
            .host
            .unrun
            .iter()
            .any(|c| matches!(c, neil_ui::Cmd::Terminate(_))),
        "{:?}",
        app(&t).host.unrun
    );
    assert!(confirm::text(app(&t)).is_none());
}

#[test]
fn any_other_key_closes_the_confirm() {
    let mut t = pane(hosted_asks(), 120, 40);
    t.press("shift+x").press("j");
    assert!(confirm::text(app(&t)).is_none());
    assert!(app(&t).host.unrun.is_empty(), "{:?}", app(&t).host.unrun);
}

#[test]
fn snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = pane(hosted_asks(), c, r);
        t.snapshot("triage", &format!("hosted_{c}x{r}"));
    }
    let mut t = pane(part(&[ASK_NUMBERED]), 120, 40);
    t.snapshot("triage", "numbered_120x40");
    t.press("2");
    t.snapshot("triage", "numbered_selected_120x40");
    let mut t = pane(hosted_asks(), 120, 40);
    t.press("shift+x");
    t.snapshot("triage", "confirm_120x40");
    let mut t = pane(hosted_asks(), 80, 24);
    t.press("x");
    t.snapshot("triage", "locked_80x24");
}

#[test]
fn the_question_is_drawn_once() {
    // I10: the question and its options live on the card only; the head never has them.
    let fx = part(&[ASK_NUMBERED]);
    let q = fx.meta[0].ask.as_ref().unwrap().question.clone();
    let t = pane(fx, 120, 40);
    let head = t.render().lines().next().unwrap().to_string();
    assert!(!head.contains(&q), "{head}");
}

#[test]
fn view_build_is_cheap_on_fixture_f() {
    let f = fixture_f();
    let (mut t, clock) = tui(f, 200, 60);
    t.msg(Msg::Stage(neil_tui::views::stage::Msg::Tick(clock.get())));
    let a = &t.core.app;
    assert!(
        triage::pane_vm(a, 0).is_some(),
        "the head of F is on the stage"
    );
    let _ = a.view();
    let _ = triage::view(a, 0);
    let n = 50;
    let start = std::time::Instant::now();
    for _ in 0..n {
        std::hint::black_box(a.view());
        std::hint::black_box(triage::view(a, 0));
    }
    let per = start.elapsed() / n;
    eprintln!("App::view + triage::view on fixture F: {per:?}");
    // Debug build, shared CI machines: a loose bound that still catches a copy of the
    // 2000 sessions per frame. The release budget (200 us) is the bench's.
    assert!(per < std::time::Duration::from_millis(40), "{per:?}");
}
