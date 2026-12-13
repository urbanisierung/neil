//! The stage fixtures F and F2 of neil-ui (`stage_fixture.rs`, demo data only) as a TUI
//! under the test driver. Include with
//! `#[path = "support/stage.rs"] mod stage;` (it includes the fixture itself).
#![allow(dead_code)]

#[path = "../../../neil-ui/tests/support/stage_fixture.rs"]
pub mod stage_fixture;

use neil_core::{LightRank, SessionId, config::Config};
use neil_runner::PtyGuard;
use neil_tui::App;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::stage::drive::{Src, fixed};
use neil_ui::UiState;
pub use stage_fixture::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

pub fn cfg() -> Config {
    static C: OnceLock<Config> = OnceLock::new();
    C.get_or_init(|| {
        neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap()
    })
    .clone()
}

pub struct Pool {
    pub views: Vec<neil_board::SessionView>,
    pub meta: Vec<SessionMeta>,
}

/// Fixture F (2,000 sessions) or F2, built once.
pub fn pool(f2: bool) -> &'static Pool {
    static F: OnceLock<Pool> = OnceLock::new();
    static F2: OnceLock<Pool> = OnceLock::new();
    let make = move || {
        let f = if f2 { fixture_f2() } else { fixture_f() };
        Pool {
            views: f.views,
            meta: f.meta,
        }
    };
    if f2 { &F2 } else { &F }.get_or_init(make)
}

// Positions in F and F2: asks 0..40 by age (0 and 1 are away asks, 2 is the hosted
// yes / no, 5 and 9 hosted numbered), opened 40..42.
pub const ASK_AWAY: usize = 0;
pub const ASK_YES_NO: usize = 2;
pub const ASK_NUMBERED: usize = 5;
pub const NUMBERED_2: usize = 9;

pub fn fid(i: usize) -> SessionId {
    pool(false).views[i].facts.id.clone()
}

/// The sessions `pick` of F with the state the fixtures build (an ask gets the attention
/// hit the rules give it, so the queue has its order).
pub fn part(pick: &[usize]) -> Fixture {
    let p = pool(false);
    let mut views: Vec<_> = pick.iter().map(|i| p.views[*i].clone()).collect();
    let meta: Vec<_> = pick.iter().map(|i| p.meta[*i].clone()).collect();
    for (v, m) in views.iter_mut().zip(&meta) {
        if matches!(m.kind, SessionKind::Ask | SessionKind::Opened) {
            v.attention = vec![neil_rules::AttentionHit {
                name: "needs_me".into(),
                priority: 100,
                notify: vec![],
            }];
        }
    }
    let mut state = UiState::default();
    let board = neil_board::build(&neil_board::BoardInput {
        cfg: &cfg(),
        user_groups: &[],
        rank: &LightRank::default_rank(),
        sessions: &views,
        now: NOW,
        filter: neil_board::BoardFilter::default(),
    });
    neil_ui::set_board(&mut state, board);
    for (v, m) in views.iter().zip(&meta) {
        if let Some(a) = &m.ask {
            state.inbox_waits.insert(v.facts.id.clone(), NOW - a.wait);
        }
    }
    state.rail = Arc::new(neil_ui::rail::facts(
        &views,
        &state.inbox_waits,
        &Default::default(),
        NOW,
    ));
    state.rail_now = NOW;
    state.stage_clock = NOW;
    fill_stage(&mut state, &views, &meta, vec![]);
    let mut fx = Fixture {
        views,
        meta,
        prs: vec![],
        runs: vec![],
        config: vec![],
        state,
        now: NOW,
        counts: F_COUNTS,
    };
    fx.counts = fx.counted();
    fx
}

/// The three oldest hosted asks (yes / no, numbered, numbered).
pub fn hosted_asks() -> Fixture {
    part(&[ASK_YES_NO, ASK_NUMBERED, NUMBERED_2])
}

/// What the reducer reads of `fx`: hosted sessions have a guard and a screen that shows
/// their demo ask.
pub fn src(fx: &Fixture) -> Src {
    let views = Arc::new(fx.views.clone());
    let meta = Arc::new(fx.meta.clone());
    let hosted = {
        let (v, m) = (views.clone(), meta.clone());
        move |id: &SessionId| {
            v.iter()
                .position(|x| &x.facts.id == id)
                .filter(|i| !m[*i].watched)
        }
    };
    let h2 = hosted.clone();
    let v2 = views.clone();
    let m2 = meta.clone();
    Src {
        cfg: Arc::new(cfg()),
        views: views.clone(),
        guard: Arc::new(move |id, _| {
            hosted(id).map(|i| PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: v2[i].facts.state.clone(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        }),
        screen: Arc::new(move |id| {
            h2(id).map(|i| match &m2[i].ask {
                Some(a) => match &a.options {
                    AskOptions::YesNo => format!("{} (y/n)\n", a.question),
                    AskOptions::Numbered(v) => {
                        let mut s = format!("{}\n", a.question);
                        for (i, o) in v.iter().enumerate() {
                            let cur = if i == 0 { "❯" } else { " " };
                            s.push_str(&format!("{cur} {}. {o}\n", i + 1));
                        }
                        s
                    }
                },
                None => "working\n".into(),
            })
        }),
    }
}

/// A TUI over `fx` at `cols` x `rows`, its clock standing at the fixture's `NOW` (the
/// returned cell moves it).
pub fn tui(fx: Fixture, cols: u16, rows: u16) -> (TestLoop<App>, Rc<Cell<i64>>) {
    let (clock, at) = fixed(fx.now * 1000);
    let s = src(&fx);
    let app = App::with_stage(fx.state, s, clock);
    (TestLoop::new(app, cols, rows), at)
}

/// The session in the pane that has the keys.
pub fn on_stage(t: &TestLoop<App>) -> Option<SessionId> {
    match t.core.app.host.st.stage_vm.pane().map(|p| &p.object) {
        Some(neil_ui::stage::ObjectRef::Session(id)) => Some(id.clone()),
        _ => None,
    }
}

/// The answers the stage sent, in order.
pub fn answers(t: &TestLoop<App>) -> Vec<(SessionId, Vec<u8>)> {
    (t.core.app.host.unrun.iter())
        .filter_map(|c| match c {
            neil_ui::Cmd::Answer { guard, a } => {
                Some((guard.session_id.clone(), a.bytes().to_vec()))
            }
            _ => None,
        })
        .collect()
}
