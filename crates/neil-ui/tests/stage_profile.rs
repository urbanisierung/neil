//! Profile… and `Ctrl+Shift+P` (stage-spec §9.7, §12.1, §14.1; PLAN task 9.5), on the real
//! stage reducer over fixture F.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, ReduceCtx,
    profiles::ProfileTag,
    stage::{
        Click, Input, Layer,
        clear::{self, ClearState},
        event, profile, queue,
    },
};
use stage_fixture::*;
use std::time::Instant;

const ASK_YES_NO: usize = 2;

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    cmds: Vec<Cmd>,
}

/// One event in words: a chord as the registry writes it (`ctrl+p`, `enter`, `,`).
fn chord(s: &str) -> KeyChord {
    s.parse().unwrap_or_else(|_| panic!("bad chord {s:?}"))
}

impl H {
    fn new() -> H {
        let fx = fixture_f();
        H {
            cfg: load_str(include_str!("../../../examples/neil.toml")).unwrap(),
            now_ms: fx.now * 1000,
            cmds: vec![],
            fx,
        }
    }

    /// The hosted yes / no ask on the stage, two profiles configured, half the sessions
    /// of the second.
    fn on_ask() -> H {
        let mut h = H::new();
        h.fx.state.profiles = ["default", "work"]
            .map(|n| ProfileTag {
                name: n.into(),
                label: n.into(),
            })
            .to_vec();
        for v in h.fx.views.iter_mut().step_by(2) {
            v.profile = "work".into();
        }
        h.refresh();
        let id = h.id(ASK_YES_NO);
        h.event(Input::Click(&Click::Row(id)));
        h
    }

    fn refresh(&mut self) {
        queue::refresh(&mut self.fx.state, &self.fx.views, self.fx.now);
    }

    fn id(&self, i: usize) -> SessionId {
        self.fx.views[i].facts.id.clone()
    }

    fn event(&mut self, ev: Input) {
        let Fixture {
            views, meta, state, ..
        } = &mut self.fx;
        let at = |id: &SessionId| views.iter().position(|v| &v.facts.id == id);
        let hosted = |id: &SessionId| at(id).filter(|i| !meta[*i].watched);
        let guard = |id: &SessionId| {
            hosted(id).map(|i| PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: views[i].facts.state.clone(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        };
        let has_decision =
            |id: &SessionId| at(id).is_some_and(|i| views[i].facts.state == "needs_me");
        let view = |id: &SessionId| at(id).map(|i| views[i].clone());
        let screen = |id: &SessionId| {
            hosted(id).map(|i| match &meta[i].ask {
                Some(a) => format!("{} (y/n)\n", a.question),
                None => "working\n".into(),
            })
        };
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: self.now_ms / 1000,
        };
        self.cmds.extend(event(state, ev, &ctx, self.now_ms));
    }

    /// Chords, separated by blanks.
    fn press(&mut self, s: &str) -> &mut H {
        for c in s.split_whitespace() {
            let chord = chord(c);
            let typed = (chord.key.chars().count() == 1 && !chord.ctrl && !chord.alt)
                .then(|| chord.key.clone());
            self.event(Input::Key {
                chord: &chord,
                typed: typed.as_deref(),
                repeat: false,
            });
        }
        self
    }

    /// Text, one key a character.
    fn text(&mut self, s: &str) -> &mut H {
        for c in s.chars() {
            let name = if c == ' ' {
                "Space".to_string()
            } else {
                c.to_string()
            };
            let chord = KeyChord::from_key_name(&name, false, c.is_uppercase(), false);
            let typed = c.to_string();
            self.event(Input::Key {
                chord: &chord,
                typed: Some(&typed),
                repeat: false,
            });
        }
        self
    }
}

fn layer(h: &H) -> Option<Layer> {
    h.fx.state.stage_vm.layer
}

fn filter(h: &H) -> Option<String> {
    h.fx.state.stage.profile.clone()
}

#[test]
fn shift_p_opens_the_list_with_no_row_chosen() {
    let mut h = H::on_ask();
    h.press("shift+p");
    assert_eq!(layer(&h), Some(Layer::Profile));
    assert_eq!(h.fx.state.stage_vm.dot_row, None);
    let labels: Vec<_> = profile::rows(&h.fx.state)
        .into_iter()
        .map(|r| r.label)
        .collect();
    assert_eq!(labels, ["All profiles", "default", "work"]);
    h.press("esc");
    assert_eq!(layer(&h), None);
    assert_eq!(filter(&h), None);
    assert!(h.cmds.is_empty());
}

#[test]
fn the_menu_row_opens_the_same_list() {
    let mut h = H::on_ask();
    h.press(",");
    h.text("profile");
    h.press("down enter");
    assert_eq!(layer(&h), Some(Layer::Profile));
}

#[test]
fn enter_without_a_chosen_row_does_nothing() {
    let mut h = H::on_ask();
    h.press("shift+p enter");
    assert_eq!(layer(&h), Some(Layer::Profile));
    assert_eq!(filter(&h), None);
    assert!(h.cmds.is_empty());
    // A chosen row is not enough when something else came between.
    h.press("down");
    h.event(Input::Tick);
    h.press("enter");
    assert_eq!(filter(&h), None);
}

#[test]
fn down_enter_applies_the_filter_and_emits_nothing_outside() {
    let mut h = H::on_ask();
    // All profiles, default, work.
    h.press("shift+p down down down enter");
    assert_eq!(layer(&h), None);
    assert_eq!(filter(&h).as_deref(), Some("work"));
    // A view change only: the board is ranked again, nothing leaves Neil.
    assert_eq!(h.cmds.len(), 1);
    assert!(matches!(h.cmds[0], Cmd::Refresh), "{:?}", h.cmds);
    h.refresh();
    let q = &h.fx.state.stage.queue;
    assert!(q.items.iter().all(|i| i.profile == "work"));
    assert!(q.hidden_profile > 0);
    // `Up` chooses the last row, `Up` again the one before; "All profiles" clears.
    h.cmds.clear();
    h.press("shift+p down enter");
    assert_eq!(filter(&h), None);
    assert!(h.cmds.iter().all(|c| matches!(c, Cmd::Refresh)));
}

#[test]
fn ctrl_shift_p_puts_every_filter_off_also_in_a_field_and_a_list() {
    let mut h = H::on_ask();
    for before in ["", "shift+p", "i"] {
        h.fx.state.stage.profile = Some("work".into());
        h.fx.state.stage.here_only = true;
        h.press(before);
        h.press("ctrl+shift+p");
        assert_eq!(filter(&h), None, "{before:?}");
        assert!(!h.fx.state.stage.here_only, "{before:?}");
        assert!(h.cmds.iter().all(|c| matches!(c, Cmd::Refresh)));
        h.press("esc esc");
        h.cmds.clear();
    }
    // With no filter on it asks for nothing.
    h.press("ctrl+shift+p");
    assert!(h.cmds.is_empty());
}

#[test]
fn a_profile_filter_that_hides_everything_is_no_all_clear() {
    let mut h = H::on_ask();
    // A configured profile with nothing in the queue.
    h.fx.state.profiles.push(ProfileTag {
        name: "empty".into(),
        label: "empty".into(),
    });
    h.press("shift+p down down down down enter");
    assert_eq!(filter(&h).as_deref(), Some("empty"));
    h.refresh();
    assert!(h.fx.state.stage.queue.items.is_empty());
    h.fx.state.source_as_of.cloud = Some(h.fx.now - 10);
    h.fx.state.source_as_of.github = Some(h.fx.now - 10);
    let vm = clear::clear_vm(&h.fx.state, h.fx.now).expect("no item");
    assert_eq!(vm.state, ClearState::Filtered);
    assert!(matches!(vm.why, clear::ClearWhy::ProfileFilter { .. }));
    // Every filter off: the queue is back and there is no stage without an item.
    h.press("ctrl+shift+p");
    h.refresh();
    assert!(clear::clear_vm(&h.fx.state, h.fx.now).is_none());
}

#[test]
fn stuck_limit_comes_from_the_config() {
    let mut h = H::new();
    assert_eq!(h.fx.state.stage.stuck_after_secs(), 2 * 3600);
    assert_eq!(h.fx.state.stage.stale_days(), 14);
    let cfg = load_str("[ui]\nstuck_after_h = 5\nstale_days = 30\n").unwrap();
    h.fx.state.stage.set_limits(&cfg.ui);
    assert_eq!(h.fx.state.stage.stuck_after_secs(), 5 * 3600);
    assert_eq!(h.fx.state.stage.stale_days(), 30);
}
