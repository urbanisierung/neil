//! A driver of the real stage reducer (`neil_ui::stage::event`) on fixture F, for the
//! tests of B53 (`stage_term.rs`, `stage_fields.rs`): keys, typed text, clicks, the
//! commands the reducer returned and the words the person was told. The fixture is
//! `stage_fixture.rs`; this file adds nothing to it.
#![allow(dead_code)]

use super::stage_fixture::*;
use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, ReduceCtx, UiState,
    stage::{Click, Input, Layer, ObjectRef, event},
};
use std::time::Instant;

/// A stuck hosted session of F: no ask, a terminal here (`stage_safety.rs`).
pub const STUCK: usize = 42;
/// A hosted yes / no ask of F.
pub const ASK_YES_NO: usize = 2;

pub struct H {
    pub fx: Fixture,
    pub cfg: Config,
    pub now_ms: i64,
    pub cmds: Vec<Cmd>,
}

pub fn chord(s: &str) -> KeyChord {
    s.parse().unwrap_or_else(|_| panic!("bad chord {s:?}"))
}

impl H {
    pub fn new() -> H {
        let fx = fixture_f();
        H {
            cfg: load_str(include_str!("../../../../examples/neil.toml")).unwrap(),
            now_ms: fx.now * 1000,
            cmds: vec![],
            fx,
        }
    }

    /// Fixture F with the session at `i` on the stage (a click on its row).
    pub fn on(i: usize) -> H {
        let mut h = H::new();
        let id = h.id(i);
        h.event(Input::Click(&Click::Row(id.clone())));
        assert_eq!(h.object(), Some(ObjectRef::Session(id)));
        h.cmds.clear();
        h
    }

    pub fn id(&self, i: usize) -> SessionId {
        self.fx.views[i].facts.id.clone()
    }

    pub fn with<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx) -> R) -> R {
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
                None => "working\n".to_string(),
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
        f(state, &ctx)
    }

    pub fn event(&mut self, ev: Input) {
        let now = self.now_ms;
        let out = self.with(|st, ctx| event(st, ev, ctx, now));
        self.cmds.extend(out);
    }

    /// Chords, separated by blanks, one key-down each. The clock moves a second between
    /// keys, so no hold of the window is open.
    pub fn press(&mut self, s: &str) -> &mut H {
        for c in s.split_whitespace() {
            self.now_ms += 1000;
            let chord = chord(c);
            let typed = match chord.key.as_str() {
                "space" => Some(" ".to_string()),
                k if k.chars().count() == 1 && !chord.ctrl && !chord.alt => Some(if chord.shift {
                    k.to_uppercase()
                } else {
                    k.to_string()
                }),
                _ => None,
            };
            self.event(Input::Key {
                chord: &chord,
                typed: typed.as_deref(),
                repeat: false,
            });
        }
        self
    }

    /// Text, one key a character.
    pub fn text(&mut self, s: &str) -> &mut H {
        for c in s.chars() {
            self.now_ms += 1000;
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

    /// The menu, a name typed, `Down` `Enter` (§9.6).
    pub fn by_name(&mut self, name: &str) -> &mut H {
        self.press("ctrl+shift+space");
        self.text(name);
        self.press("down enter")
    }

    pub fn take(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.cmds)
    }

    pub fn layer(&self) -> Option<Layer> {
        self.fx.state.stage_vm.layer
    }

    pub fn object(&self) -> Option<ObjectRef> {
        self.fx.state.stage_vm.pane().map(|p| p.object.clone())
    }

    pub fn locked(&self) -> bool {
        (self.fx.state.stage_vm.pane()).is_some_and(|p| p.input.locked.is_some())
    }

    pub fn toast(&self) -> String {
        (self.fx.state.toast.as_ref()).map_or_else(String::new, |t| t.text.clone())
    }
}
