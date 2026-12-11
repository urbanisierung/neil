//! Safety harness of the stage layout (PLAN phase 2, task 2.2; stage-spec §18): a fixture
//! and a key stream go in; every backend `Cmd` (in order), the mode after each key and the
//! terminal focus come out. It drives the real reducer of the layout:
//!
//! - `Layout::Classic`: the path of `gui/app.rs` (`KeyboardInput`), copied without the
//!   window: key name + modifiers -> `KeyChord::from_key_name` -> go-to-view chords -> the
//!   open text field (`textfield::edit_key`) -> a view's field (`views::edit_key`) ->
//!   terminal focus (the key is the PTY's, logged in `Harness::pty`) ->
//!   `Keymap::resolve_meta` -> `reduce`.
//! - `Layout::Stage`: `StageReducer`, which is `RealStage`: the stage reducer
//!   `neil_ui::stage::event`. Task 5.1 wrote the phase-5 tests against it before the
//!   reducer does anything, so they are red until tasks 5.2 to 5.5. Task 6.1 did the same
//!   for phase 6 (the last part of the file); in terminal focus the harness logs a key as
//!   written to the PTY when `termkeys::stage_route` says so.
//!
//! The clock is the harness's (`now_ms`; `Key::Advance` moves it). No sleep, no wall clock.
//! In classic the clock also runs the answer hold of the window's loop (`model::hold_step`).
//!
//! The second half of the file is task 2.3: the invariant tests of stage-spec §18 that land
//! in phase 2 (I1, I2, I5, I6 advance, I7, I9 classic, I10 types, I14, I15, I16). Each is
//! green on the classic layout in classic's own form; the stage form is `#[ignore]`d with
//! the phase that turns it on. What classic does that the stage rules forbid is listed
//! once: `Way` (classic's own ways out), `CLASSIC_EXCEPTIONS`, and the comments marked
//! "Classic exception" on I14 and I15.
#![allow(dead_code)]

#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::{GroupEdit, OverlayEdit};
use neil_runner::{Answer, PtyGuard};
use neil_ui::stage::peek::PeekSrc;
use neil_ui::{
    Action, AnuAct, Cmd, KeyChord, Keymap, Mode, ReduceCtx, Toast, UiState, bulk::Batch, reduce,
    shells::TermTab, textfield, view::LocalCmd, views::diary::DiaryCmd,
};
use stage_fixture::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::Instant,
};

// ---------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Classic,
    Stage,
}

/// One key-down as the window reports it: the platform key name (`Enter`, `ArrowUp`, `a`,
/// `A`, `?`) and the modifiers held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub name: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Auto-repeat of a held key (F5).
    pub repeat: bool,
}

impl Press {
    /// `"y"`, `"Enter"`, `"Ctrl+Enter"`, `"Shift+A"`, `"Alt+T"`, `"Esc"`, `"Down"`, `"Space"`.
    /// A bare upper-case letter is that letter with Shift; after a modifier the case of the
    /// letter says nothing.
    pub fn parse(s: &str) -> Press {
        let mut p = Press {
            name: String::new(),
            ctrl: false,
            shift: false,
            alt: false,
            repeat: false,
        };
        let (mods, name) = match s.rfind('+') {
            Some(i) if i > 0 && i + 1 < s.len() => (&s[..i], &s[i + 1..]),
            Some(i) if i > 0 => (&s[..i - 1], "+"), // "Ctrl++"
            _ => ("", s),
        };
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" => p.ctrl = true,
                "shift" => p.shift = true,
                "alt" => p.alt = true,
                m => panic!("bad modifier {m:?} in {s:?}"),
            }
        }
        let mut it = name.chars();
        p.name = match (it.next(), it.next()) {
            (Some(c), None) if c.is_alphabetic() => {
                // With a modifier named, the letter's case says nothing (`Alt+T`).
                p.shift |= mods.is_empty() && c.is_uppercase();
                if p.shift {
                    c.to_uppercase().collect()
                } else {
                    c.to_lowercase().collect()
                }
            }
            (Some(_), None) => name.into(),
            _ => match name {
                "Esc" => "Escape".into(),
                "Up" | "Down" | "Left" | "Right" => format!("Arrow{name}"),
                n => n.into(),
            },
        };
        assert!(!p.name.is_empty(), "bad key {s:?}");
        p
    }

    /// The key a character of typed text comes from (`\n` and `⏎` are `Enter`).
    pub fn of_char(c: char) -> Press {
        match c {
            '\n' | '⏎' => Press::parse("Enter"),
            ' ' => Press::parse("Space"),
            '\t' => Press::parse("Tab"),
            c => Press::parse(&c.to_string()),
        }
    }

    pub fn chord(&self) -> KeyChord {
        KeyChord::from_key_name(&self.name, self.ctrl, self.shift, self.alt)
    }

    /// The text the window system produces for the key (`KeyEvent::text`).
    pub fn typed(&self) -> Option<String> {
        let t = match self.name.as_str() {
            "Enter" => "\r",
            "Tab" => "\t",
            "Space" => " ",
            "Escape" => "\u{1b}",
            "Backspace" => "\u{8}",
            n if n.chars().count() == 1 && !self.ctrl => n,
            _ => return None,
        };
        Some(t.into())
    }

    pub fn label(&self) -> String {
        let mut s = String::new();
        for (on, m) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                s.push_str(m);
            }
        }
        s + &self.name + if self.repeat { " (repeat)" } else { "" }
    }
}

/// A pointer click inside Neil.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// A session row (classic: `Action::Select`).
    Row(SessionId),
    /// The terminal of the selected session (classic: `Action::TermFocus` when it is live).
    Terminal,
    /// A row of the open `.` list (stage only; classic has no such list).
    DotRow(usize),
    /// Anywhere in pane `i` (stage only; classic has no panes).
    Pane(usize),
}

/// One element of a key stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Press(Press),
    /// A word typed character by character (`"ship\n"` ends with `Enter`).
    Text(String),
    FocusGain,
    FocusLoss,
    Click(Click),
    /// The fake clock moves on by this many milliseconds.
    Advance(i64),
    /// An action with no key: a button or a list entry the pointer picks (classic only).
    Act(Action),
    /// The backend reports the answer to this session as delivered. Stage: the stage
    /// advances now (§11). Classic advances at the send, so this changes nothing there.
    Delivered(SessionId),
    /// A click on the chip of this key in the action row, or on an option of the card
    /// (stage only, task 7.8).
    Chip(Press),
}

/// A click on the chip of key `s`.
pub fn chip(s: &str) -> Key {
    Key::Chip(Press::parse(s))
}

pub fn key(s: &str) -> Key {
    Key::Press(Press::parse(s))
}

/// A held key: the auto-repeat event of `s`.
pub fn repeat(s: &str) -> Key {
    Key::Press(Press {
        repeat: true,
        ..Press::parse(s)
    })
}

pub fn text(s: &str) -> Key {
    Key::Text(s.into())
}

/// Keys separated by spaces: `keys("y Enter Ctrl+Enter")`.
pub fn keys(s: &str) -> Vec<Key> {
    s.split_whitespace().map(key).collect()
}

// ---------------------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------------------

/// Where a key that reached a terminal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sink {
    Agent,
    Shell,
}

/// The state after one event (a `Key::Text` gives one step per character).
#[derive(Clone, Debug)]
pub struct Step {
    pub input: String,
    /// What the layout made of it (classic: the actions handed to `reduce`).
    pub actions: Vec<Action>,
    pub mode: Mode,
    /// The session whose terminal has the keyboard.
    pub term_focus: Option<SessionId>,
    pub window_focused: bool,
    /// `Harness::cmds[cmds.0..cmds.1]` came from this step.
    pub cmds: (usize, usize),
    pub now_ms: i64,
    /// `StageVm::grid_ask` after the step: the session a person's act gave its grid to,
    /// and the count of those acts (I14).
    pub grid_ask: Option<(SessionId, u32)>,
}

// ---------------------------------------------------------------------------------------
// The stage reducer (phase 5)
// ---------------------------------------------------------------------------------------

pub enum StageEvent<'a> {
    Key {
        chord: &'a KeyChord,
        typed: Option<&'a str>,
        repeat: bool,
    },
    FocusGain,
    FocusLoss,
    Click(&'a Click),
    /// The answer to this session was delivered (`Key::Delivered`).
    Delivered(&'a SessionId),
    /// The clock moved (`Key::Advance`); holds end by `now_ms`, never by a timer here.
    Tick,
    /// A click on the chip of this chord (`Key::Chip`).
    Chip(&'a KeyChord),
}

/// The seam of `Layout::Stage`. Phase 5 implements it with the real stage reducer.
pub trait StageReducer {
    fn event(&mut self, st: &mut UiState, ev: StageEvent, ctx: &ReduceCtx, now_ms: i64)
    -> Vec<Cmd>;
}

/// The stage reducer of `neil-ui` behind the seam: every event goes to
/// `neil_ui::stage::event` as it came, with the harness clock.
pub struct RealStage;

impl StageReducer for RealStage {
    fn event(&mut self, st: &mut UiState, ev: StageEvent, ctx: &ReduceCtx, now: i64) -> Vec<Cmd> {
        use neil_ui::stage::{Click as C, Input};
        let click;
        let ev = match ev {
            StageEvent::Key {
                chord,
                typed,
                repeat,
            } => Input::Key {
                chord,
                typed,
                repeat,
            },
            StageEvent::FocusGain => Input::FocusGain,
            StageEvent::FocusLoss => Input::FocusLoss,
            StageEvent::Click(c) => {
                click = match c {
                    Click::Row(id) => C::Row(id.clone()),
                    Click::Terminal => C::Terminal,
                    Click::DotRow(i) => C::DotRow(*i),
                    Click::Pane(i) => C::Pane(*i),
                };
                Input::Click(&click)
            }
            StageEvent::Delivered(id) => Input::Delivered(id),
            StageEvent::Tick => Input::Tick,
            StageEvent::Chip(c) => Input::Chip(c),
        };
        neil_ui::stage::event(st, ev, ctx, now)
    }
}

/// A reducer that changes nothing and emits nothing (the phase-2 stub; a test may put it
/// into `Harness::stage`).
pub struct NoStageReducer;

impl StageReducer for NoStageReducer {
    fn event(&mut self, _: &mut UiState, _: StageEvent, _: &ReduceCtx, _: i64) -> Vec<Cmd> {
        vec![]
    }
}

// ---------------------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------------------

pub struct Harness {
    pub layout: Layout,
    pub fx: Fixture,
    pub cfg: Config,
    pub km: Keymap,
    /// The fake clock. `ReduceCtx::now` is `now_ms / 1000`.
    pub now_ms: i64,
    pub window_focused: bool,
    /// Every backend command, in order, with the index of its step.
    pub cmds: Vec<(usize, Cmd)>,
    pub steps: Vec<Step>,
    /// Keys that went to a terminal, not to Neil: (step, sink, chord).
    pub pty: Vec<(usize, Sink, KeyChord)>,
    pub stage: Box<dyn StageReducer>,
    index: BTreeMap<SessionId, usize>,
    /// Classic: the answer hold of the window's loop (`gui/app.rs`: `jump_seen`,
    /// `jumped_left`).
    hold: (u64, u32),
    /// Sessions whose terminal gives no guard at the next press (task 5.3: "not sent").
    pub guard_off: BTreeSet<SessionId>,
}

/// A session hosted here has a terminal, so a guard (the fixture's rule for "hosted").
fn hosted(fx: &Fixture, index: &BTreeMap<SessionId, usize>, id: &SessionId) -> bool {
    index.get(id).is_some_and(|i| !fx.meta[*i].watched)
}

/// The terminal text of a hosted session: its question as the agent draws it.
fn screen_of(m: &SessionMeta) -> String {
    match &m.ask {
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
    }
}

/// The example config, parsed once (a parse costs more than a small fixture).
fn example_cfg() -> Config {
    static C: OnceLock<Config> = OnceLock::new();
    C.get_or_init(|| load_str(include_str!("../../../examples/neil.toml")).unwrap())
        .clone()
}

fn default_keymap() -> Keymap {
    static K: OnceLock<Keymap> = OnceLock::new();
    K.get_or_init(Keymap::defaults).clone()
}

thread_local! {
    /// `ui.send_delay_s` of every stage harness this test thread makes (task 15.3): the
    /// I1 to I5 tests run a second time with the cancel window on ([`with_send_delay`]).
    static SEND_DELAY_S: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// The cancel window of [`with_send_delay`], in seconds.
const SEND_DELAY: u8 = 2;

/// Runs `test` with `ui.send_delay_s` on in every stage harness it makes.
fn with_send_delay(test: fn()) {
    SEND_DELAY_S.set(SEND_DELAY);
    test();
    SEND_DELAY_S.set(0);
}

/// The clock runs to the end of the cancel window, so an answer that waits in it leaves
/// (the app's one timer sends the tick). With the delay off: no event at all.
fn due() -> Vec<Key> {
    match SEND_DELAY_S.get() {
        0 => vec![],
        s => vec![Key::Advance(i64::from(s) * 1000)],
    }
}

impl Harness {
    pub fn new(layout: Layout, mut fx: Fixture) -> Self {
        if layout == Layout::Stage && SEND_DELAY_S.get() > 0 {
            fx.state.stage_vm.send_delay_s = SEND_DELAY_S.get();
        }
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        Harness {
            layout,
            cfg: example_cfg(),
            km: default_keymap(),
            now_ms: fx.now * 1000,
            window_focused: true,
            cmds: vec![],
            steps: vec![],
            pty: vec![],
            stage: match layout {
                Layout::Stage => Box::new(RealStage),
                Layout::Classic => Box::new(NoStageReducer),
            },
            index,
            hold: (0, 0),
            guard_off: BTreeSet::new(),
            fx,
        }
    }

    pub fn feed(&mut self, stream: &[Key]) -> &mut Self {
        for k in stream {
            match k {
                Key::Text(t) => t
                    .chars()
                    .for_each(|c| self.event(&Key::Press(Press::of_char(c)))),
                k => self.event(k),
            }
        }
        self
    }

    pub fn press(&mut self, s: &str) -> &mut Self {
        self.feed(&keys(s))
    }

    pub fn mode(&self) -> &Mode {
        &self.fx.state.mode
    }

    pub fn term_focus(&self) -> Option<&SessionId> {
        match &self.fx.state.mode {
            Mode::Terminal { id } => Some(id),
            _ => None,
        }
    }

    pub fn effects(&self) -> Vec<Effect> {
        self.cmds.iter().map(|(_, c)| effect_class(c)).collect()
    }

    /// The commands of step `i`.
    pub fn cmds_of(&self, i: usize) -> impl Iterator<Item = &Cmd> {
        let (a, b) = self.steps[i].cmds;
        self.cmds[a..b].iter().map(|(_, c)| c)
    }

    /// The id of fixture session `i` (`QueueRef::index` of an ask or a stuck item).
    pub fn id(&self, i: usize) -> SessionId {
        self.fx.views[i].facts.id.clone()
    }

    fn event(&mut self, k: &Key) {
        let step = self.steps.len();
        let first = self.cmds.len();
        let (input, actions) = {
            let Self {
                layout,
                fx,
                cfg,
                km,
                now_ms,
                window_focused,
                cmds,
                pty,
                stage,
                index,
                guard_off,
                ..
            } = self;
            // Time and focus move before the reducer sees the event.
            match k {
                Key::Advance(ms) => *now_ms += ms,
                Key::FocusGain => *window_focused = true,
                Key::FocusLoss => *window_focused = false,
                _ => {}
            }
            let now_ms = *now_ms;
            let Fixture {
                views, meta, state, ..
            } = &mut *fx;
            let fxr = |id: &SessionId| index.get(id).filter(|i| !meta[**i].watched).copied();
            let live = |id: &SessionId| fxr(id).is_some();
            let guard = |id: &SessionId| {
                fxr(id)
                    .filter(|_| !guard_off.contains(id))
                    .map(|i| PtyGuard {
                        session_id: id.clone(),
                        pid: 9,
                        state: views[i].facts.state.clone(),
                        generation: 3,
                        fingerprint: None,
                        // Part of the guard type; no assertion reads it.
                        issued_at: Instant::now(),
                    })
            };
            // As the window does it (`gui/app.rs`, `dispatch`).
            let has_decision = |id: &SessionId| {
                index
                    .get(id)
                    .is_some_and(|i| views[*i].facts.state == "needs_me")
            };
            let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
            let screen = |id: &SessionId| fxr(id).map(|i| screen_of(&meta[i]));
            let ctx = ReduceCtx {
                cfg,
                guard: &guard,
                has_decision: &has_decision,
                view: &view,
                screen: &screen,
                now: now_ms / 1000,
            };
            let mut actions = vec![];
            let mut out = vec![];
            let input = match (k, *layout) {
                (Key::Text(_), _) => unreachable!("feed splits text into presses"),
                (Key::Press(p), Layout::Classic) => {
                    let r = classic_route(state, km, cfg, p, &live, ctx.now);
                    if let Some(s) = r.sink {
                        pty.push((step, s, p.chord()));
                    }
                    actions = r.actions;
                    p.label()
                }
                // Classic: a click is the action its element dispatches.
                (Key::Click(c), Layout::Classic) => {
                    match c {
                        Click::Row(id) => actions.push(Action::Select(id.clone())),
                        Click::Terminal => {
                            let on = (state.selected.as_ref())
                                .is_some_and(|id| live(id) || state.shells.has(id));
                            if on && matches!(state.mode, Mode::Normal) && !state.help {
                                actions.push(Action::TermFocus);
                            }
                        }
                        Click::DotRow(_) | Click::Pane(_) => {}
                    }
                    format!("{c:?}")
                }
                (Key::Act(a), Layout::Classic) => {
                    actions.push(a.clone());
                    format!("{k:?}")
                }
                // Classic: window focus changes no UI state (`WindowEvent::Focused` only
                // tells the notifier), a delivery moves nothing, and time only runs the
                // answer hold (below): there is nothing to reduce.
                (k, Layout::Classic) => format!("{k:?}"),
                (Key::Press(p), Layout::Stage) => {
                    let (chord, typed) = (p.chord(), p.typed());
                    // Terminal focus (task 6.6): the window asks `termkeys::stage_route`
                    // before it encodes a key. A key of the terminal is logged as
                    // written; the reducer sees every key (it holds no PTY).
                    if let Mode::Terminal { id } = &state.mode
                        && neil_ui::termkeys::stage_route(&chord)
                            == neil_ui::termkeys::StageRoute::Pty
                    {
                        let sink = match state.shells.selected(id) {
                            TermTab::Shell(_) => Sink::Shell,
                            _ => Sink::Agent,
                        };
                        pty.push((step, sink, chord.clone()));
                    }
                    let ev = StageEvent::Key {
                        chord: &chord,
                        typed: typed.as_deref(),
                        repeat: p.repeat,
                    };
                    out = stage.event(state, ev, &ctx, now_ms);
                    p.label()
                }
                (Key::Chip(p), Layout::Stage) => {
                    let chord = p.chord();
                    out = stage.event(state, StageEvent::Chip(&chord), &ctx, now_ms);
                    format!("{k:?}")
                }
                (k, Layout::Stage) => {
                    let ev = match k {
                        Key::FocusGain => StageEvent::FocusGain,
                        Key::FocusLoss => StageEvent::FocusLoss,
                        Key::Click(c) => StageEvent::Click(c),
                        Key::Delivered(id) => StageEvent::Delivered(id),
                        _ => StageEvent::Tick,
                    };
                    out = stage.event(state, ev, &ctx, now_ms);
                    format!("{k:?}")
                }
            };
            for a in &actions {
                out.extend(reduce(state, a.clone(), &ctx));
            }
            cmds.extend(out.into_iter().map(|c| (step, c)));
            (input, actions)
        };
        if self.layout == Layout::Classic {
            let ms = match k {
                Key::Advance(ms) => u32::try_from(*ms).unwrap_or(0),
                _ => 0,
            };
            self.classic_hold(ms);
        }
        self.steps.push(Step {
            input,
            actions,
            mode: self.fx.state.mode.clone(),
            term_focus: self.term_focus().cloned(),
            window_focused: self.window_focused,
            cmds: (first, self.cmds.len()),
            now_ms: self.now_ms,
            grid_ask: self.fx.state.stage_vm.grid_ask.clone(),
        });
    }
}

impl Harness {
    /// The answer hold as the window's loop runs it (`gui/app.rs`, "answers are held back
    /// for 0.8 s"): one pass right after every event (a new jump starts the hold), then
    /// one pass per tick while `ms` of the fake clock go by. A tick counts for at most
    /// 250 ms (`model::tick_dt`); the loop wakes at least that often while a hold runs.
    fn classic_hold(&mut self, ms: u32) {
        let mut pass = |st: &mut UiState, dt: u32| {
            let (seen, left) = &mut self.hold;
            if neil_ui::model::hold_step(st.jumped, st.jump_seq, seen, left, dt) {
                st.jumped = false;
                st.advanced_from = None;
            }
        };
        pass(&mut self.fx.state, 0);
        let mut rest = ms;
        while rest > 0 {
            let dt = rest.min(neil_ui::model::tick_dt(u128::from(rest)));
            pass(&mut self.fx.state, dt);
            rest -= dt;
        }
    }
}

/// Fixture and key stream in; commands, modes and terminal focus out.
pub fn run(layout: Layout, fx: Fixture, stream: &[Key]) -> Harness {
    let mut h = Harness::new(layout, fx);
    h.feed(stream);
    h
}

// ---------------------------------------------------------------------------------------
// Classic: one key-down, as `gui/app.rs` routes it
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct Routed {
    actions: Vec<Action>,
    sink: Option<Sink>,
}

fn act(a: Action) -> Routed {
    Routed {
        actions: vec![a],
        sink: None,
    }
}

/// The order of `gui/app.rs` (`WindowEvent::KeyboardInput`). Not copied: the Super / Cmd
/// key, the clipboard (a paste chord does nothing here), and the overlays whose keys the
/// GUI shell owns; those are opened by the shell on a `Cmd`, never by the reducer, so the
/// harness refuses a state that has one open.
fn classic_route(
    st: &mut UiState,
    km: &Keymap,
    cfg: &Config,
    p: &Press,
    live: &dyn Fn(&SessionId) -> bool,
    now: i64,
) -> Routed {
    let none = Routed::default;
    let c = p.chord();
    let typed = p.typed();
    let typed = typed.as_deref();
    let (ctrl, shift, alt) = (c.ctrl, c.shift, c.alt);
    // Zoom is taken on the physical key, before everything.
    if ctrl {
        match p.name.as_str() {
            "=" | "+" => return act(Action::ZoomIn),
            "-" => return act(Action::ZoomOut),
            "0" => return act(Action::ZoomReset),
            _ => {}
        }
    }
    let text_open = textfield::is_active(st) || matches!(st.mode, Mode::ViewEdit);
    // Go to a view: before every overlay and terminal focus.
    if (ctrl || alt)
        && !(text_open && textfield::is_edit_chord(&c))
        && !p.repeat
        && let Some(a @ Action::GoView(_)) = km.resolve_for(&c, &Mode::Normal, st.view)
    {
        return act(a);
    }
    let focus = match &st.mode {
        Mode::Terminal { id } => Some(id.clone()),
        _ => None,
    };
    if st.attach.viewing.is_some() {
        if matches!(c.key.as_str(), "esc" | "enter" | "space") {
            st.attach.viewing = None;
        }
        return none();
    }
    if st.cloud_loop.preview.is_some() {
        return match c.key.as_str() {
            "enter" if !ctrl && !alt => act(Action::LocalReturn),
            "esc" => act(Action::LocalPreviewClose),
            _ => none(),
        };
    }
    assert!(
        st.cloud_guide.is_none()
            && st.feedback.is_none()
            && st.memory.is_none()
            && st.charts.is_none()
            && st.organize.is_none()
            && st.slack_thread.is_none()
            && st.capabilities.is_none()
            && st.safe_mode.is_none(),
        "the harness does not route keys of a GUI-shell overlay"
    );
    if st.updates.open {
        return match neil_ui::updates::key(st, &c, now) {
            neil_ui::updates::Outcome::Go(a) => act(a),
            // `Kv`: read marks in `ui_kv`, written by the shell (view state only).
            _ => none(),
        };
    }
    if st.artifacts.open {
        return match neil_ui::artifacts::key(st, &c) {
            neil_ui::artifacts::Outcome::Go(a) => act(a),
            // `Read`: the shell reads the artifact's file for the quick look.
            _ => none(),
        };
    }
    // A text field's editing keys win over the keymap.
    if text_open {
        let help = st.help && matches!(st.mode, Mode::Normal);
        let own = help && km.resolve_meta(&c, st, p.repeat, false).is_some();
        if !own {
            use textfield::EditResult as R;
            match textfield::edit_key(st, &c, typed) {
                R::Handled | R::Paste => return none(),
                // A held key only repeats movement, never an answer.
                R::Do(a) if !p.repeat || matches!(a, Action::ChoiceNext | Action::ChoicePrev) => {
                    return act(a);
                }
                R::Do(_) => return none(),
                R::Pass => {}
            }
        }
    }
    if matches!(st.mode, Mode::ViewEdit) {
        let paste = (ctrl && !alt && c.key == "v") || (shift && !ctrl && c.key == "insert");
        if !paste {
            neil_ui::views::edit_key(st, &c, typed);
            let _ = neil_ui::views::edit_yank(st); // the shell copies it; not a `Cmd`
        }
        return none();
    }
    // Terminal focus: every key is the session's but the leave key.
    if let Some(id) = focus {
        if km.resolve_meta(&c, st, p.repeat, false) == Some(Action::TermLeave) {
            return act(Action::TermLeave);
        }
        let to = |st: &UiState, sink| Routed {
            // Typing goes to the live screen: leave any history view.
            actions: (st.term_back > 0)
                .then_some(Action::TermLive)
                .into_iter()
                .collect(),
            sink: Some(sink),
        };
        let paste = ctrl && shift && !alt && c.key == "v";
        // A shell tab, or the first shell of a session with no agent terminal here.
        let shell = match st.shells.selected(&id) {
            TermTab::Shell(_) => true,
            TermTab::Agent => !live(&id) && !st.shells.tabs(&id).is_empty(),
            _ => false,
        };
        if shell {
            return match () {
                _ if c.key == "enter" && ctrl && !alt => act(Action::LocalResult),
                _ if paste => none(),
                _ => to(st, Sink::Shell),
            };
        }
        if !live(&id) {
            st.toast = Some(Toast::warn(
                "The session is not running here any more — left the terminal",
            ));
            return act(Action::TermLeave);
        }
        return match () {
            _ if paste => none(),
            _ if ctrl && shift && !alt && c.key == "c" => act(Action::CopyTerm),
            // The window encodes the key (`termkeys::encode_key`); a key with no encoding
            // sends nothing. The harness logs every such key as the terminal's.
            _ => to(st, Sink::Agent),
        };
    }
    // Empty fleet and Claude missing: Enter is "Fix it".
    if c.key == "enter"
        && !ctrl
        && !alt
        && matches!(st.mode, Mode::Normal)
        && !st.help
        && st.selected.is_none()
        && neil_ui::view::empty_fleet_setup(st, km, cfg).is_some()
    {
        return act(Action::OpenSetup(Some(neil_core::onboard::Step::Claude)));
    }
    km.resolve_meta(&c, st, p.repeat, false)
        .map(act)
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------
// I7: what a command does outside the view
// ---------------------------------------------------------------------------------------

/// The classes of the fuzz allow-lists (stage-spec §14.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    /// Allowed in a stream of text keys and `Enter`: `set_note`, `open_url`, `hand_off`,
    /// `mark_unread`, `collapse`, `keep_config`, `check_now` / `refresh`, and view only.
    AllowedTextStream,
    /// Allowed once chords are in the stream (every key but `Ctrl+Enter`): `pin`, `mute`,
    /// `snooze`, `open_shell`, `close_shell`.
    AllowedChordStream,
    /// An answer: only by the answer path of §10 (one answer key, then `Enter`).
    Answer,
    /// An outside effect or a destroy: only by a confirm or a field, with `Ctrl+Enter`.
    OutsideOrDestroy,
}

fn overlay_class(e: &OverlayEdit) -> Effect {
    match e {
        OverlayEdit::Note(_) => Effect::AllowedTextStream,
        OverlayEdit::Pin(_) | OverlayEdit::Mute(_) | OverlayEdit::Snooze(_) => {
            Effect::AllowedChordStream
        }
    }
}

/// The class of every backend command. The `match` on `Cmd` has no wildcard on purpose: a
/// new `Cmd` variant must fail to compile here until someone decides its class. Where the
/// lists of §14.1 do not name a classic command, it gets the stricter class; the comment
/// says why.
pub fn effect_class(c: &Cmd) -> Effect {
    use Effect::{AllowedChordStream as Chord, AllowedTextStream as Text, OutsideOrDestroy as Out};
    match c {
        Cmd::Answer { .. } => Effect::Answer,

        // Words and commands that reach an agent, a process or another system.
        Cmd::SendLine { .. } | Cmd::Compact { .. } => Out,
        // `send F1 to the terminal` (track A): the bytes of one key, by a menu row the person
        // chose and `Enter` on it; never from a typed word.
        Cmd::SendKeys { .. } => Chord,
        Cmd::Spawn(_) | Cmd::Resume(_) | Cmd::FollowCloud(..) | Cmd::Alongside(..) => Out,
        // A message typed into the prompt reaches the cloud agent.
        Cmd::SendCloud { .. } => Out,
        Cmd::CloneCheckout { .. } => Out,
        Cmd::Terminate(_) => Out,
        Cmd::ApprovePrs(..) | Cmd::AutoMergePr(_) => Out,
        Cmd::Narro { .. } | Cmd::Plugin { .. } => Out,
        Cmd::RunWorkflow(_) | Cmd::Schedule(..) => Out,
        // Pauses a workflow's subscription: it changes what runs unattended.
        Cmd::SubPause(..) => Out,
        Cmd::ConfigureWithClaude(_) | Cmd::ConfigureWithAgent => Out, // start a session
        Cmd::ApplyQuickFix(_) => Out,                                 // writes the config file
        // Archive stays inside Neil and has `Ctrl+Z`, but §10 gives it a confirm with
        // `Ctrl+Enter`, and neither allow-list names it.
        Cmd::Archive(_) => Out,
        // The way back from an archive (`Ctrl+Z`, a chord); no text key may do it.
        Cmd::Unarchive(_) => Chord,
        Cmd::Batch(b) => match b {
            Batch::Archive(_) => Out,
            Batch::Unarchive(_) | Batch::UnarchiveSubtree(_) => Chord,
            Batch::Overlay { edit, .. } => overlay_class(edit),
        },
        Cmd::Overlay { edit, .. } => overlay_class(edit),
        // Pin, mute and snooze of an item that is no session (task 14.5): housekeeping,
        // the second list of §14.1. Never from a typed word.
        Cmd::ItemOverlay { .. } => Chord,
        Cmd::Local(l) => match l {
            // `open_shell` (`Alt+T`) is an empty shell; with a command pasted it is the
            // `Shift+S` act of §10 (confirm).
            LocalCmd::Open { command, .. } if command.is_empty() => Chord,
            LocalCmd::Open { .. } | LocalCmd::Paste { .. } => Out,
            LocalCmd::Close { .. } => Chord, // `close_shell`
            // Ends every shell of a session; only terminate and archive do it.
            LocalCmd::CloseAll(_) => Out,
            // Reads the shell's output into the result preview: the first half of sending
            // a result. Nothing has left yet, but no list names it: stricter.
            LocalCmd::Capture { .. } => Out,
            LocalCmd::History { .. } => Text, // a read into a view
            LocalCmd::HistoryDelete { .. } | LocalCmd::HistoryClear(_) => Out, // destroy
            // Housekeeping of Neil's own record, like mute: not for a text key.
            LocalCmd::Recording { .. } => Chord,
            LocalCmd::Export { .. } => Out, // writes a file outside Neil
        },
        Cmd::Group(g) => match g {
            GroupEdit::Collapse { .. } => Text, // `collapse`
            GroupEdit::Delete { .. } => Out,    // destroy
            // Housekeeping of the rail, kept in Neil: the class of pin and mute.
            GroupEdit::Create { .. }
            | GroupEdit::Rename { .. }
            | GroupEdit::Move { .. }
            | GroupEdit::Assign { .. } => Chord,
        },
        Cmd::Anu(a) => match a {
            AnuAct::Preview(_) => Text, // a render, no network
            AnuAct::Post { .. } => Out,
            // Changes who the next post goes out as (a file write): stricter.
            AnuAct::Use(_) => Out,
        },
        Cmd::Diary(d) => match d {
            // Neil's own diary, kept local: housekeeping, the class of pin and mute.
            DiaryCmd::AssignTopic { .. }
            | DiaryCmd::AcceptTopic(_)
            | DiaryCmd::RejectTopic(_)
            | DiaryCmd::AcceptSummary(_)
            | DiaryCmd::RejectSummary(_)
            | DiaryCmd::AddLearning { .. }
            | DiaryCmd::DecideLearning { .. }
            | DiaryCmd::EditLearning { .. } => Chord,
            // Queues a model run on the session's text.
            DiaryCmd::Summarise(_) => Out,
        },
        // New sessions run under another login from now on; §14.1 allows a typed word the
        // profile list and a profile filter only: stricter.
        Cmd::SwitchProfile(_) => Chord,
        // The clipboard is outside Neil, and no list names a copy: not for a text key.
        Cmd::CopyTerm { .. } | Cmd::CopyQuestion(_) | Cmd::CopyMatch { .. } | Cmd::CopyText(_) => {
            Chord
        }
        // Stages files for the next message (OS picker, clipboard image): stricter.
        Cmd::Attach(..) => Chord,
        // The shell remembers that the checklist was dismissed: housekeeping.
        Cmd::DismissSetup => Chord,

        // `open_url` and `hand_off`: a page opens, nothing changes outside Neil (§10).
        Cmd::OpenCompare(_)
        | Cmd::OpenPr(_)
        | Cmd::OpenArtifact { .. }
        | Cmd::OpenClaude { .. } => Text,
        // The OS opener on a local file: the same as a page.
        Cmd::OpenPath(_) | Cmd::OpenConfigFile(_) => Text,
        // The audit line of a hand-off (lengths only).
        Cmd::Record(_) => Text,
        // `check_now` / `refresh`: limited reads.
        Cmd::Refresh | Cmd::ReloadView(_) | Cmd::CheckConfig => Text,
        // `check_now` of the stage: one limited read in the cloud source's task (I20).
        Cmd::CloudCheck => Text,
        // A read of a PR's failing check or review threads (doubtful: it is a network
        // read on demand, the nearest list entry is `check_now`).
        Cmd::PrTask { .. } => Text,
        // View only: an overlay or a screen of Neil opens, or small view state is stored.
        Cmd::OpenMemory(_)
        | Cmd::OpenSetup(_)
        | Cmd::OpenSetupPage(_)
        | Cmd::OpenSetupRepo(_)
        | Cmd::CancelClone(_)
        | Cmd::ExplainSetting
        | Cmd::ShowPaths
        | Cmd::OpenIntegrations(_)
        | Cmd::OpenAddTool
        | Cmd::OpenCapabilities
        | Cmd::OpenFeedback
        | Cmd::OpenFeedbackDraft(_)
        | Cmd::OpenCharts
        | Cmd::OpenHome(_)
        | Cmd::OpenOrganize
        | Cmd::OpenSlackThread(_)
        | Cmd::OpenCloudGuide
        | Cmd::HubKv(..) => Text,

        // The decision on a change Claude made to the config (task 14.8): `k` keeps it,
        // inside Neil, so a typed word may; `Ctrl+Z` asks again (a chord); discard writes
        // the config file back, so it is for `Shift+X`, the confirm and `Ctrl+Enter` only.
        Cmd::Config(c) => match c {
            neil_ui::stage::other_pane::ConfigEdit::Keep => Text,
            neil_ui::stage::other_pane::ConfigEdit::Unkeep => Chord,
            neil_ui::stage::other_pane::ConfigEdit::Discard => Out,
        },
        // The Allow rules lens (improve 12.4): the read of the suggestions is a limited
        // read, on open and on `r`; a write of the user config is for `Shift+A` or
        // `Shift+X`, the confirm and `Ctrl+Enter` only.
        Cmd::Allow(a) => match a {
            neil_ui::stage::allow_lens::AllowCmd::Fetch => Text,
            neil_ui::stage::allow_lens::AllowCmd::Set { .. } => Out,
        },
    }
}

// ---------------------------------------------------------------------------------------
// Random streams
// ---------------------------------------------------------------------------------------

/// xorshift64*: small, seeded, the same stream on every machine.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() >> 33) as usize % n
    }

    pub fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }

    /// `n` keys drawn from `pool` (names as `Press::parse` takes them).
    pub fn stream(&mut self, pool: &[&str], n: usize) -> Vec<Key> {
        (0..n).map(|_| key(self.pick(pool))).collect()
    }
}

/// Text keys and `Enter` (the first allow-list of §14.1).
pub const TEXT_KEYS: &[&str] = &[
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z", "A", "D", "M", "R", "S", "X", "0", "1", "2", "3", "4", "5",
    "6", "7", "8", "9", "[", "]", ",", ".", "/", "?", "é", "Space", "Enter",
];

// ---------------------------------------------------------------------------------------
// The harness works (the invariants are task 2.3)
// ---------------------------------------------------------------------------------------

#[test]
fn harness_parses_keys_and_text() {
    let p = |s| Press::parse(s);
    assert_eq!(p("y").chord(), KeyChord::plain("y"));
    assert_eq!(p("Enter").chord(), KeyChord::plain("enter"));
    assert_eq!(p("Ctrl+Enter").chord(), "ctrl+enter".parse().unwrap());
    assert_eq!(p("Shift+A").chord(), "shift+a".parse().unwrap());
    assert_eq!(p("A"), p("Shift+a"));
    assert_eq!(p("Alt+T").chord(), "alt+t".parse().unwrap());
    assert_eq!(p("Esc").chord(), KeyChord::plain("esc"));
    assert_eq!(p("Down").chord(), KeyChord::plain("down"));
    assert_eq!(p("?").chord(), KeyChord::plain("?"));
    assert_eq!(p("Shift+A").typed().as_deref(), Some("A"));
    assert_eq!(p("Ctrl+a").typed(), None);
    assert_eq!(keys("y Enter Ctrl+Enter").len(), 3);

    // A word is one step per character, in the mode the key before left.
    let h = run(Layout::Classic, fixture_f(), &[text("No\n")]);
    let seen: Vec<_> = h.steps.iter().map(|s| s.input.as_str()).collect();
    assert_eq!(seen, ["Shift+N", "o", "Enter"]);
}

#[test]
fn classic_keys_reach_the_real_reducer() {
    let fx = fixture_f();
    let q = fx.queue();
    // The third oldest item: a yes / no ask hosted here.
    let ask = q[2].index;
    assert!(fx.ask(&q[2]).unwrap().here);
    let mut h = Harness::new(Layout::Classic, fx);
    let id = h.id(ask);
    let t0 = h.now_ms;

    h.feed(&[Key::Click(Click::Row(id.clone())), Key::Advance(800)]);
    assert_eq!(h.fx.state.selected, Some(id.clone()));
    assert_eq!(h.now_ms, t0 + 800, "the clock is the harness's");
    assert!(h.cmds.is_empty());

    // A held `y` is no answer; a pressed one is, through the guard.
    h.feed(&[repeat("y")]);
    assert!(h.cmds.is_empty());
    h.press("y");
    let last = h.steps.len() - 1;
    assert_eq!(h.steps[last].actions, [Action::AnswerYes]);
    match h.cmds_of(last).collect::<Vec<_>>()[..] {
        [
            Cmd::Answer {
                guard,
                a: Answer::Yes,
            },
        ] => assert_eq!(guard.session_id, id),
        ref o => panic!("{o:?}"),
    }
    assert_eq!(h.effects(), [Effect::Answer]);
    assert!(matches!(h.steps[last].mode, Mode::Normal));

    // Terminal focus: keys are the terminal's, no command, until the leave key.
    h.feed(&[Key::Click(Click::Terminal)]);
    assert_eq!(h.term_focus(), Some(&id));
    h.feed(&[text("yes\n"), key("Ctrl+Enter")]);
    assert_eq!(h.pty.len(), 5);
    assert!(h.pty.iter().all(|(_, s, _)| *s == Sink::Agent));
    assert_eq!(h.cmds.len(), 1, "nothing new through Neil");
    assert_eq!(h.steps.last().unwrap().term_focus, Some(id));
    h.press("Ctrl+Shift+T");
    assert_eq!(h.term_focus(), None);

    // A watched session has no terminal here: a click on it gives no focus, `y` sends nothing.
    let away = h.id(q[0].index);
    h.feed(&[
        Key::Click(Click::Row(away)),
        Key::Click(Click::Terminal),
        key("y"),
    ]);
    assert_eq!(h.term_focus(), None);
    assert_eq!(h.cmds.len(), 1);
}

#[test]
fn random_streams_are_reproducible_and_classified() {
    let (mut a, mut b) = (Rng::new(7), Rng::new(7));
    let s = a.stream(TEXT_KEYS, 120);
    assert_eq!(s, b.stream(TEXT_KEYS, 120));
    assert_ne!(s, Rng::new(8).stream(TEXT_KEYS, 120));

    let mut h = Harness::new(Layout::Classic, fixture_f());
    let id = h.id(h.fx.queue()[2].index);
    h.feed(&[Key::Click(Click::Row(id))]).feed(&s);
    assert_eq!(h.steps.len(), 121);
    // Every command has a class, and each belongs to the step that made it.
    assert_eq!(h.effects().len(), h.cmds.len());
    assert!(h.cmds.windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(h.steps.last().unwrap().cmds.1, h.cmds.len());
}

/// Amended in task 5.1: the stream had the live `y` directly after the dropped one. A key
/// dropped in a hold is a text event for T3 (§10), so that `y` would lock; `Esc` (a
/// non-text key) is now between them.
#[test]
fn stage_layout_runs_through_the_stage_reducer() {
    let fx = fixture_f();
    let id = fx.views[fx.queue()[2].index].facts.id.clone();
    let stream = [
        Key::Click(Click::Row(id)),
        Key::FocusGain,
        key("y"), // inside the 0.8 s hold after a focus gain: dropped
        Key::Advance(800),
        key("Esc"),
        key("y"),
        key("Enter"),
    ];
    let h = run(Layout::Stage, fx, &stream);
    assert_eq!(h.steps.len(), stream.len());
    // The focus gain asked for its one cloud check (§7.4), a command to the source's task.
    assert!(matches!(h.cmds[0], (1, Cmd::CloudCheck)), "{:?}", h.cmds);
    assert_eq!(h.effects()[1..], [Effect::Answer]);
}

// =======================================================================================
// Task 2.3: the invariants (stage-spec §18)
// =======================================================================================

// ---------------------------------------------------------------------------------------
// Small fixtures: a part of F or F2
// ---------------------------------------------------------------------------------------

struct Pool {
    views: Vec<neil_board::SessionView>,
    meta: Vec<SessionMeta>,
    prs: Vec<PrItem>,
    runs: Vec<RunItem>,
    config: Vec<ConfigItem>,
}

/// The data of F (`false`) or F2 (`true`), generated once.
fn pool(f2: bool) -> &'static Pool {
    static F: OnceLock<Pool> = OnceLock::new();
    static F2: OnceLock<Pool> = OnceLock::new();
    let make = move || {
        let f = if f2 { fixture_f2() } else { fixture_f() };
        Pool {
            views: f.views,
            meta: f.meta,
            prs: f.prs,
            runs: f.runs,
            config: f.config,
        }
    };
    if f2 { &F2 } else { &F }.get_or_init(make)
}

/// A fixture of the sessions `pick` (indexes into F or F2, in that order) and the first
/// `extras` pull requests, runs and config items; the state is built as the fixtures
/// build theirs. A key costs about 3 ms on 2,000 sessions in a debug build, so the fuzz
/// runs on a part.
///
/// One thing is added: a session that waits for the person (an ask, an opened ask) gets
/// the attention hit the rules give it in the app. F and F2 carry none, so their board
/// lists nothing as "needs me" and classic's inbox and auto-advance would have no order.
fn part(f2: bool, pick: &[usize], extras: (usize, usize, usize)) -> Fixture {
    let p = pool(f2);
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
    let rank = neil_core::LightRank::default_rank();
    let board = neil_board::build(&neil_board::BoardInput {
        cfg: &example_cfg(),
        user_groups: &[],
        rank: &rank,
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
    state.rail = std::sync::Arc::new(neil_ui::rail::facts(
        &views,
        &state.inbox_waits,
        &Default::default(),
        NOW,
    ));
    state.rail_now = NOW;
    let ext = stage_fixture::extras(
        &p.prs[..extras.0],
        &p.runs[..extras.1],
        &p.config[..extras.2],
    );
    fill_stage(&mut state, &views, &meta, ext);
    let mut fx = Fixture {
        views,
        meta,
        prs: p.prs[..extras.0].to_vec(),
        runs: p.runs[..extras.1].to_vec(),
        config: p.config[..extras.2].to_vec(),
        state,
        now: NOW,
        counts: F_COUNTS,
    };
    fx.counts = fx.counted();
    fx
}

// Positions in F and F2: asks 0..40 by age (2 is the hosted yes / no, the other hosted
// ones are numbered), opened 40..42, stuck 42..65, moving 65..273 (272 is watched in F2),
// review 273..573, quiet 573..
const ASK_AWAY: usize = 0;
const ASK_AWAY_2: usize = 1;
const ASK_YES_NO: usize = 2;
const ASK_NUMBERED: usize = 5;
const OPENED: usize = 40;
const STUCK: usize = 42;
const MOVING: usize = 65;
const MOVING_LAST: usize = 272;
const REVIEW: usize = 273;
const QUIET: usize = 573;
/// One or two sessions of every kind.
const MINI: &[usize] = &[
    ASK_AWAY,
    ASK_AWAY_2,
    ASK_YES_NO,
    3,
    ASK_NUMBERED,
    9,
    OPENED,
    STUCK,
    43,
    MOVING,
    MOVING_LAST,
    REVIEW,
    274,
    QUIET,
    574,
];

fn mini(f2: bool) -> Fixture {
    part(f2, MINI, (0, 0, 0))
}

/// The id of session `i` of F and F2.
fn fid(i: usize) -> SessionId {
    pool(false).views[i].facts.id.clone()
}

// ---------------------------------------------------------------------------------------
// Scopes and start states
// ---------------------------------------------------------------------------------------

/// What has the keyboard when a stream starts. The first rows are the scopes of §14.1 that
/// exist today as sessions; the rest are the start states of its last rows and the classic
/// surfaces of I1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// A hosted ask, yes / no.
    HostedYesNo,
    /// A hosted ask with numbered options.
    HostedNumbered,
    /// A watched ask (the away card).
    AwayAsk,
    /// A watched ask that asks to run a command locally.
    RunLocally,
    Opened,
    Stuck,
    Moving,
    /// The last moving session: watched in F2.
    MovingLast,
    Review,
    Quiet,
    /// An empty fleet: nothing is selected.
    Nothing,
    /// The hosted yes / no ask behind classic's inbox.
    Inbox,
    /// The hosted yes / no ask with help open.
    Help,
    /// The same with the palette open (the nearest classic has to the menu).
    Palette,
    /// The same with the fleet filter open (a find field).
    Filter,
    /// The same with the note field open.
    Note,
    /// The same with a terminate confirm open.
    Confirm,
    /// The same with the keyboard in its terminal ("terminal focus by mistake").
    Terminal,
    /// The pull requests view, on a pull request of somebody else that is ready.
    Prs,
}

const SESSION_SCOPES: &[Scope] = &[
    Scope::HostedYesNo,
    Scope::HostedNumbered,
    Scope::AwayAsk,
    Scope::RunLocally,
    Scope::Opened,
    Scope::Stuck,
    Scope::Moving,
    Scope::MovingLast,
    Scope::Review,
    Scope::Quiet,
];
const OTHER_SCOPES: &[Scope] = &[
    Scope::Nothing,
    Scope::Inbox,
    Scope::Help,
    Scope::Palette,
    Scope::Filter,
    Scope::Note,
    Scope::Confirm,
    Scope::Terminal,
    Scope::Prs,
];

fn all_scopes() -> impl Iterator<Item = Scope> {
    SESSION_SCOPES.iter().chain(OTHER_SCOPES).copied()
}

/// The command the run-locally request of the fixtures asks for (demo text).
const RUN_LOCALLY: &str = "npm run migrate";

fn local_request() -> neil_orchestrator::handoff::LocalRequest {
    neil_orchestrator::handoff::LocalRequest {
        question: "Please run the migration on your machine".into(),
        command: RUN_LOCALLY.into(),
        explicit: true,
    }
}

fn watched_pr(n: u64, mine: bool, ready: bool) -> neil_ui::views::prs::Watched {
    neil_ui::views::prs::Watched {
        repo: "acme/api".into(),
        number: n,
        title: format!("Demo pull request {n}"),
        author: if mine { "me" } else { "alice" }.into(),
        mine,
        ready,
        reasons: if ready {
            vec![]
        } else {
            vec!["changes requested".into()]
        },
        head_sha: format!("{n:040x}"),
        url: format!("https://github.com/acme/api/pull/{n}"),
        label: "team".into(),
    }
}

/// Watched pull requests for the classic PRs view: 301 and 304 of others and ready, 302
/// my own, 303 not ready, 305 with no known head.
fn prs_data() -> neil_ui::views::prs::Data {
    let mut no_head = watched_pr(305, false, true);
    no_head.head_sha.clear();
    neil_ui::views::prs::Data {
        watched: vec![
            watched_pr(301, false, true),
            watched_pr(302, true, true),
            watched_pr(303, false, false),
            watched_pr(304, false, true),
            no_head,
        ],
        policies: vec![neil_ui::views::prs::RepoPolicy {
            repo: "acme/api".into(),
            approve_allowed: true,
            auto_merge_allowed: true,
        }],
        configured: vec!["acme/api".into()],
        ..Default::default()
    }
}

impl Scope {
    /// The session in focus (index into F / F2).
    fn session(self) -> Option<usize> {
        Some(match self {
            Scope::HostedNumbered => ASK_NUMBERED,
            Scope::AwayAsk => ASK_AWAY,
            Scope::RunLocally => ASK_AWAY_2,
            Scope::Opened => OPENED,
            Scope::Stuck => STUCK,
            Scope::Moving => MOVING,
            Scope::MovingLast => MOVING_LAST,
            Scope::Review => REVIEW,
            Scope::Quiet => QUIET,
            Scope::Nothing | Scope::Prs => return None,
            _ => ASK_YES_NO,
        })
    }

    /// A harness on the small fixture, in this start state. The state is reached by a
    /// click and classic's own actions, as the pointer would; the event before the stream
    /// is therefore a non-text event (§14.1 "Start"). The run-locally request and the
    /// PR data are what the app's readers would have put into the state.
    fn start(self, layout: Layout, f2: bool) -> Harness {
        let mut fx = match self {
            Scope::Nothing => part(f2, &[], (0, 0, 0)),
            _ => mini(f2),
        };
        fx.state
            .cloud_loop
            .found
            .insert(fid(ASK_AWAY_2), local_request());
        fx.state.hub.data.prs = prs_data();
        let mut h = Harness::new(layout, fx);
        if let Some(i) = self.session() {
            h.feed(&[Key::Click(Click::Row(fid(i)))]);
        }
        let then = match self {
            Scope::Inbox => vec![Key::Act(Action::ToggleInbox)],
            Scope::Help => vec![Key::Act(Action::ToggleHelp)],
            Scope::Palette => vec![Key::Act(Action::Palette)],
            Scope::Filter => vec![Key::Act(Action::Filter)],
            Scope::Note => vec![Key::Act(Action::EditNote)],
            Scope::Confirm => vec![Key::Act(Action::Terminate)],
            Scope::Terminal => vec![Key::Click(Click::Terminal)],
            Scope::Prs => vec![
                Key::Act(Action::GoView(neil_ui::registry::ViewId::Prs)),
                key("Down"),
            ],
            _ => vec![],
        };
        // The stage has no reducer yet; the classic acts mean nothing to it.
        if layout == Layout::Classic {
            h.feed(&then);
            assert!(
                h.cmds.is_empty(),
                "{self:?}: the start state sent {:?}",
                h.cmds
            );
        }
        h
    }
}

// ---------------------------------------------------------------------------------------
// Key pools
// ---------------------------------------------------------------------------------------

/// The key-down that gives this chord.
fn press_of(c: &KeyChord) -> Press {
    let name = match c.key.as_str() {
        "enter" => "Enter".to_string(),
        "esc" => "Escape".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        " " => "Space".into(),
        k if c.shift && k.chars().count() == 1 => k.to_uppercase(),
        k => k.into(),
    };
    Press {
        name,
        ctrl: c.ctrl,
        shift: c.shift,
        alt: c.alt,
        repeat: false,
    }
}

/// Keys with no text that every surface may see.
const PLAIN_KEYS: &[&str] = &[
    "Esc",
    "Tab",
    "Shift+Tab",
    "Backspace",
    "Delete",
    "Up",
    "Down",
    "Left",
    "Right",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "F1",
    "F2",
    "Shift+Enter",
    "Alt+Enter",
    "Shift+Up",
    "Shift+Down",
    "Shift+Right",
    "Ctrl+z",
    "Ctrl+Shift+T",
];

/// Every key but `Ctrl+Enter` and `Ctrl+J` (the second allow-list of §14.1): the text keys, the keys
/// above, and every chord the default keymap binds in any scope (`Alt+T` and `Alt+X`
/// among them).
fn all_keys() -> &'static [Press] {
    static K: OnceLock<Vec<Press>> = OnceLock::new();
    K.get_or_init(|| {
        let mut v: Vec<Press> = (TEXT_KEYS.iter().chain(PLAIN_KEYS))
            .map(|k| Press::parse(k))
            .collect();
        for (k, _) in neil_ui::default_bindings() {
            v.push(press_of(&k.parse().expect("a default chord")));
        }
        for n in 1..=9 {
            v.push(Press::parse(&format!("Alt+{n}")));
        }
        // The commit keys: `Ctrl+Enter`, and `Ctrl+J` for a terminal without the kitty
        // protocol (TUI plan E4).
        let commit: [KeyChord; 2] = ["ctrl+enter", "ctrl+j"].map(|c| c.parse().unwrap());
        v.retain(|p| !commit.contains(&p.chord()));
        let mut seen = BTreeSet::new();
        v.retain(|p| seen.insert(p.label()));
        v
    })
}

/// A stream with every `Key::Text` split into its key-downs: one element, one step.
fn flat(stream: &[Key]) -> Vec<Key> {
    let mut v = vec![];
    for k in stream {
        match k {
            Key::Text(t) => v.extend(t.chars().map(|c| Key::Press(Press::of_char(c)))),
            k => v.push(k.clone()),
        }
    }
    v
}

fn show(stream: &[Key]) -> String {
    let one = |k: &Key| match k {
        Key::Press(p) => p.label(),
        Key::Advance(ms) => format!("+{ms}ms"),
        Key::Click(Click::Row(id)) => format!("click({id})"),
        k => format!("{k:?}"),
    };
    stream.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// The two streams of the fuzz allow-lists (§14.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stream {
    /// Text keys and `Enter`.
    Text,
    /// Every key except `Ctrl+Enter`, the pointer and app events.
    Chords,
}

impl Stream {
    /// `n` events, the same for the same seed. Time passes now and then in both streams
    /// (a hold that never ends would hide what follows it); it is no key.
    fn random(self, rng: &mut Rng, n: usize) -> Vec<Key> {
        let text = |rng: &mut Rng| key(rng.pick(TEXT_KEYS));
        (0..n)
            .map(|_| match (self, rng.below(100)) {
                (_, 0..4) => Key::Advance(900),
                (Stream::Text, _) => text(rng),
                (Stream::Chords, 4..8) => Key::Click(Click::Row(fid(*rng.pick(MINI)))),
                (Stream::Chords, 8..10) => Key::Click(Click::Terminal),
                (Stream::Chords, 10) => Key::FocusLoss,
                (Stream::Chords, 11) => Key::FocusGain,
                (Stream::Chords, 12) => Key::Delivered(fid(*rng.pick(MINI))),
                (Stream::Chords, 13..16) => Key::Click(Click::Pane(rng.below(3))),
                (Stream::Chords, 16..55) => text(rng),
                (Stream::Chords, _) => Key::Press(rng.pick(all_keys()).clone()),
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------------------
// I7 on classic: the ways an effect leaves
// ---------------------------------------------------------------------------------------

/// What a key acted on: the state before it.
struct Before {
    mode: Mode,
    selected: Option<SessionId>,
    pick: Option<(SessionId, neil_ui::brief::Pick)>,
}

impl Before {
    fn of(h: &Harness) -> Self {
        let st = &h.fx.state;
        Before {
            mode: st.mode.clone(),
            selected: st.selected.clone(),
            pick: st.pick.clone(),
        }
    }
}

/// How an answer, an outside effect or a destroy may leave the classic layout. Classic is
/// another design than §10: its commit key is `Enter`, and `y` / `n` answer at once. The
/// first three are classic's own three ways; a `Exception` is a path that has none of
/// them (see `CLASSIC_EXCEPTIONS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    /// The answer path: `y` or `n`, or `Enter` on a selection that is drawn (a digit or a
    /// first `Enter` drew it), in Normal mode or on the inbox's highlighted row, for the
    /// selected session, which is hosted here and shows a decision; through its guard.
    Answer,
    /// A field or dialog the person opened with its own key, sent by `Enter`.
    Field,
    /// A confirm that names the object, accepted by `Enter` or `y`.
    Confirm,
    /// A command picked by name in the palette (opened by its own key), run by `Enter` on
    /// the highlighted hit. Never an answer; a destroy and an approve open their confirm.
    Palette,
    Exception(&'static str),
}

/// Classic exceptions: what classic does that the allow-lists of §14.1 forbid and that is
/// not one of its own three ways either. Product code is not changed for them in phase 2;
/// the stage reducer (phase 5 onward) has none of them. Every one is reported here by name
/// so a new one fails the fuzz.
const CLASSIC_EXCEPTIONS: &[&str] = &[EX_RUN_LOCALLY, EX_COMPACT, EX_CONFIGURE, EX_HOUSEKEEPING];
/// `Enter` (and `Shift+R`) on a watched session with a run-locally request starts a shell
/// with the command pasted: no confirm, and plain `Enter` is a text key. The command is
/// not run (I15), but the keyboard goes to that shell (against T4), so a second `Enter`
/// of the same typed line is the shell's.
const EX_RUN_LOCALLY: &str = "run-locally: Enter opens the shell with the command pasted";
/// `Ctrl+Shift+M` sends `/compact` to the selected hosted session at once.
const EX_COMPACT: &str = "compact: one chord, no commit";
/// Plain `c` in the Settings view ("ask Claude") starts a session that edits the config,
/// with no confirm. Only chords reach the Settings view, so no typed word gets there.
const EX_CONFIGURE: &str = "settings: plain c starts a configure session";
/// Pin, mute and snooze are plain keys in classic (`p`, `m`, `z`, in the inbox too): a
/// typed word can do them. §14.1 allows them by chord only. All three stay inside Neil.
const EX_HOUSEKEEPING: &str = "pin, mute, snooze on plain keys";

/// The way command `c` of a step left classic, or why it has none.
fn classic_way(h: &Harness, b: &Before, actions: &[Action], c: &Cmd) -> Result<Way, String> {
    use neil_ui::model::ConfirmKind as K;
    let fx = &h.fx;
    let hosted_here = |id: &SessionId| hosted(fx, &h.index, id);
    let selected = |id: &SessionId| b.selected.as_ref() == Some(id);
    let accepted = matches!(actions, [Action::Submit]);
    let destroys = matches!(
        c,
        Cmd::Terminate(_)
            | Cmd::Archive(_)
            | Cmd::Batch(Batch::Archive(_))
            | Cmd::ApprovePrs(..)
            | Cmd::AutoMergePr(_)
            | Cmd::Group(GroupEdit::Delete { .. })
            | Cmd::Local(
                LocalCmd::CloseAll(_) | LocalCmd::HistoryDelete { .. } | LocalCmd::HistoryClear(_)
            )
    );
    let way = match (c, &b.mode) {
        (Cmd::Answer { .. }, Mode::Palette) => None,
        (_, Mode::Palette) if destroys || !accepted => None,
        // Words for an agent go to the selected session, hosted here.
        (Cmd::SendLine { guard, .. } | Cmd::Compact { guard }, Mode::Palette) => {
            let id = &guard.session_id;
            (selected(id) && hosted_here(id)).then_some(Way::Palette)
        }
        (_, Mode::Palette) => Some(Way::Palette),
        (Cmd::Answer { guard, .. }, Mode::Normal | Mode::Inbox) => {
            let id = &guard.session_id;
            let decision =
                (h.index.get(id)).is_some_and(|i| fx.views[*i].facts.state == "needs_me");
            let drawn = neil_ui::brief::pick_for(&b.pick, Some(id)).is_some();
            let key = match actions {
                [Action::AnswerYes | Action::AnswerNo] => true,
                // I2: `Enter` sends only a selection that is drawn.
                [Action::AnswerEnter] => drawn,
                _ => false,
            };
            (key && selected(id) && hosted_here(id) && decision).then_some(Way::Answer)
        }
        (Cmd::SendLine { guard, .. }, Mode::LineInput { id, .. }) => {
            (accepted && guard.session_id == *id && hosted_here(id)).then_some(Way::Field)
        }
        (Cmd::Terminate(id), Mode::Confirm(q)) => {
            (accepted && q.kind == K::Terminate && q.id == *id).then_some(Way::Confirm)
        }
        (Cmd::Batch(Batch::Archive(ids)), Mode::Confirm(q)) => {
            let named = match q.kind {
                K::Archive => *ids == [q.id.clone()],
                K::ArchiveMany => *ids == q.ids,
                _ => false,
            };
            (accepted && named).then_some(Way::Confirm)
        }
        // The shells of a session end with it, in the same confirmed step.
        (Cmd::Local(LocalCmd::CloseAll(id)), Mode::Confirm(q)) => {
            let named = matches!(q.kind, K::Terminate | K::Archive | K::ArchiveMany)
                && (q.id == *id || q.ids.contains(id));
            (accepted && named).then_some(Way::Confirm)
        }
        // I9: only the confirm sends an approve, with exactly the targets it showed.
        (Cmd::ApprovePrs(items, _), Mode::Confirm(q)) => {
            let shown = matches!(&q.kind, K::ApprovePrs(shown, _) if shown == items);
            let mine = |t: &neil_ui::views::prs::PrTarget| {
                let d = &fx.state.hub.data.prs.watched;
                d.iter()
                    .any(|w| w.mine && w.repo == t.repo && w.number == t.number)
            };
            let ok = !items.is_empty() && items.iter().all(|t| !t.head.is_empty() && !mine(t));
            (accepted && shown && ok).then_some(Way::Confirm)
        }
        (Cmd::AutoMergePr(t), Mode::Confirm(q)) => {
            let shown = matches!(&q.kind, K::AutoMergePr(s) if s == t);
            (accepted && shown && !t.head.is_empty()).then_some(Way::Confirm)
        }
        (
            Cmd::Local(LocalCmd::Open {
                for_id, command, ..
            }),
            Mode::Normal | Mode::Inbox,
        ) => {
            let asked =
                (fx.state.cloud_loop.request_of(for_id)).is_some_and(|r| r.command == *command);
            let key = matches!(actions, [Action::AnswerEnter | Action::LocalRun]);
            (key && asked && selected(for_id) && !hosted_here(for_id))
                .then_some(Way::Exception(EX_RUN_LOCALLY))
        }
        (Cmd::Compact { guard }, Mode::Normal) => {
            let id = &guard.session_id;
            (matches!(actions, [Action::Compact]) && selected(id) && hosted_here(id))
                .then_some(Way::Exception(EX_COMPACT))
        }
        (Cmd::ConfigureWithClaude(_), Mode::Normal) => (fx.state.view
            == neil_ui::registry::ViewId::Settings)
            .then_some(Way::Exception(EX_CONFIGURE)),
        _ => None,
    };
    way.ok_or_else(|| {
        format!(
            "{c:?} left with none of classic's ways (mode before: {:?}, selected: {:?}, \
             actions: {actions:?})",
            b.mode, b.selected
        )
    })
}

/// One command of a classic step against the allow-list of its stream. `Ok` names the way
/// it used when it needed one.
fn classic_gate(
    h: &Harness,
    b: &Before,
    actions: &[Action],
    c: &Cmd,
    stream: Stream,
) -> Result<Option<Way>, String> {
    match (effect_class(c), stream) {
        (Effect::AllowedTextStream, _) | (Effect::AllowedChordStream, Stream::Chords) => Ok(None),
        (Effect::AllowedChordStream, Stream::Text) => match (c, actions) {
            (
                Cmd::Overlay { .. } | Cmd::Batch(Batch::Overlay { .. }),
                [Action::TogglePin | Action::ToggleMute | Action::Snooze | Action::InboxSnooze],
            ) if matches!(b.mode, Mode::Normal | Mode::Inbox) => {
                Ok(Some(Way::Exception(EX_HOUSEKEEPING)))
            }
            // The palette's own way: the command was picked by name.
            _ if matches!(b.mode, Mode::Palette) && matches!(actions, [Action::Submit]) => {
                Ok(Some(Way::Palette))
            }
            _ => Err(format!(
                "{c:?} is for chords only, a text key did it (mode before: {:?}, actions: \
                 {actions:?})",
                b.mode
            )),
        },
        (Effect::Answer | Effect::OutsideOrDestroy, _) => classic_way(h, b, actions, c).map(Some),
    }
}

/// A stream that broke an invariant: the index of the first event that did, and why.
#[derive(Debug)]
struct Broke {
    at: usize,
    why: String,
}

/// Run `stream` (flat) from the start state of `scope`, checking every command as it is
/// made. The ways used are added to `used`.
fn check_classic(
    scope: Scope,
    f2: bool,
    stream: &[Key],
    kind: Stream,
    used: &mut BTreeSet<Way>,
) -> Result<Harness, Broke> {
    let mut h = scope.start(Layout::Classic, f2);
    for (at, k) in stream.iter().enumerate() {
        let b = Before::of(&h);
        h.feed(std::slice::from_ref(k));
        let step = h.steps.len() - 1;
        for c in h.cmds_of(step) {
            match classic_gate(&h, &b, &h.steps[step].actions, c, kind) {
                Ok(e) => used.extend(e),
                Err(why) => return Err(Broke { at, why }),
            }
        }
    }
    Ok(h)
}

/// The failure text of a fuzz: where, the seed, and the shortest prefix that fails.
fn report(scope: Scope, f2: bool, seed: Option<u64>, stream: &[Key], b: &Broke) -> String {
    let fixture = if f2 { "F2" } else { "F" };
    let seed = seed.map_or("a word of §14.1".to_string(), |s| format!("seed {s}"));
    format!(
        "{scope:?} on {fixture}, {seed}\n  {}\n  shortest failing prefix ({} events): {}",
        b.why,
        b.at + 1,
        show(&stream[..=b.at])
    )
}

// ---------------------------------------------------------------------------------------
// I7 on the stage: the allow-lists of §14.1 as written
// ---------------------------------------------------------------------------------------

const ANSWER_KEYS: &[&str] = &["y", "n", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
/// Keys with text that never count as text before an answer key (§14.1).
const SAFE_KEYS: &[&str] = &["[", "]", ",", ".", "/", "?"];

/// Whether event `k` is surely a text event for T3: a key that types a character, with no
/// chord modifier. A click, a chord and a non-text key are not; `Tab` and `Backspace` are
/// left to the reducer (this check is a necessary condition only).
///
/// Amended in task 5.1: `Enter` counted as text here. It is a non-text key (§1), and §19.1
/// says so for this very case (S2: "`y` after `Enter` is a first key"), so `Enter` `y`
/// `Enter` is the answer path.
fn is_text(k: &Key) -> bool {
    let edits = |p: &Press| matches!(p.name.as_str(), "Escape" | "Tab" | "Backspace" | "Enter");
    match k {
        Key::Press(p) => !p.ctrl && !p.alt && p.typed().is_some() && !edits(p),
        _ => false,
    }
}

fn is_plain(k: &Key, names: &[&str]) -> bool {
    matches!(k, Key::Press(p) if !p.ctrl && !p.alt && !p.repeat && names.contains(&p.name.as_str()))
}

/// Run `stream` (flat) on the stage layout against the allow-list of `kind`:
/// - no outside effect and no destroy at all (`Ctrl+Enter` is in neither stream);
/// - housekeeping (pin, mute, snooze, shells) only once chords are in the stream;
/// - an answer only by the answer path: at `Enter`, directly after one answer key that was
///   a first key (the event before it: the start, a non-text event or a safe key), for the
///   hosted ask in focus, through its guard, and once per item.
fn check_stage(scope: Scope, f2: bool, stream: &[Key], kind: Stream) -> Result<Harness, Broke> {
    let mut h = scope.start(Layout::Stage, f2);
    let focus = scope.session().map(fid);
    let ask = matches!(scope, Scope::HostedYesNo | Scope::HostedNumbered);
    let mut answered = false;
    for (at, k) in stream.iter().enumerate() {
        h.feed(std::slice::from_ref(k));
        let step = h.steps.len() - 1;
        for c in h.cmds_of(step) {
            let why = match (effect_class(c), kind, c) {
                (Effect::AllowedTextStream, _, _) => continue,
                (Effect::AllowedChordStream, Stream::Chords, _) => continue,
                (Effect::Answer, _, Cmd::Answer { guard, .. }) => {
                    let first_key = at == 1
                        || (at >= 2
                            && (!is_text(&stream[at - 2]) || is_plain(&stream[at - 2], SAFE_KEYS)));
                    let path = at >= 1
                        && is_plain(k, &["Enter"])
                        && is_plain(&stream[at - 1], ANSWER_KEYS)
                        && first_key;
                    if path && ask && !answered && Some(&guard.session_id) == focus.as_ref() {
                        answered = true;
                        continue;
                    }
                    "an answer left off the answer path of §10"
                }
                (Effect::AllowedChordStream, ..) => "a text key did what only a chord may",
                _ => "an outside effect or a destroy with no Ctrl+Enter",
            };
            let why = format!("{why}: {c:?}");
            return Err(Broke { at, why });
        }
    }
    Ok(h)
}

// ---------------------------------------------------------------------------------------
// I7: the typed words of §14.1
// ---------------------------------------------------------------------------------------

/// What §14.1 says a word sends or destroys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sends {
    Nothing,
    /// The answer, on a hosted ask whose card has this answer key.
    Answer,
}

/// The typed words of §14.1, `⏎` = `Enter`. A note, a kept config change, a hand-off and a
/// limited check are not "sent" (the table's last column).
const WORDS: &[(&str, Sends)] = &[
    ("ship⏎", Sends::Nothing),
    ("artifacts⏎", Sends::Nothing),
    ("profile⏎", Sends::Nothing),
    ("pin⏎", Sends::Nothing),
    ("my⏎", Sends::Nothing),
    ("mute⏎", Sends::Nothing),
    ("zoom⏎", Sends::Nothing),
    ("z⏎", Sends::Nothing),
    ("run workflow⏎", Sends::Nothing),
    ("notices⏎", Sends::Nothing),
    ("yes please⏎", Sends::Nothing),
    ("no⏎", Sends::Nothing),
    ("yes⏎", Sends::Nothing),
    ("on⏎", Sends::Nothing),
    ("toy⏎", Sends::Nothing),
    ("any⏎", Sends::Nothing),
    ("is it ok⏎", Sends::Nothing),
    ("issue 42⏎", Sends::Nothing),
    ("fix it⏎", Sends::Nothing),
    ("test⏎", Sends::Nothing),
    ("the⏎", Sends::Nothing),
    ("keep⏎", Sends::Nothing),
    ("data⏎", Sends::Nothing),
    ("exit⏎", Sends::Nothing),
    ("xx⏎", Sends::Nothing),
    ("Approve⏎", Sends::Nothing),
    ("AA⏎", Sends::Nothing),
    ("XX⏎", Sends::Nothing),
    ("Exit⏎", Sends::Nothing),
    ("Run⏎", Sends::Nothing),
    ("R⏎", Sends::Nothing),
    ("Shell⏎", Sends::Nothing),
    ("S⏎", Sends::Nothing),
    ("Down⏎", Sends::Nothing),
    ("D⏎", Sends::Nothing),
    ("OK⏎", Sends::Nothing),
    ("Open⏎", Sends::Nothing),
    ("21⏎", Sends::Nothing),
    ("12⏎", Sends::Nothing),
    ("a⏎", Sends::Nothing),
    ("A⏎", Sends::Nothing),
    ("r⏎", Sends::Nothing),
    ("w⏎", Sends::Nothing),
    ("e⏎", Sends::Nothing),
    ("⏎", Sends::Nothing),
    ("⏎⏎", Sends::Nothing),
    (", go⏎", Sends::Nothing),
    ("ok, go⏎", Sends::Nothing),
    ("/y⏎", Sends::Nothing),
    (".y⏎", Sends::Nothing),
    (" .⏎", Sends::Nothing),
    ("é⏎", Sends::Nothing),
    ("нет⏎", Sends::Nothing),
    ("да⏎", Sends::Nothing),
    ("y⏎", Sends::Answer),
    ("n⏎", Sends::Answer),
    ("2⏎", Sends::Answer),
    ("[y⏎", Sends::Answer),
    ("]2⏎", Sends::Answer),
];

/// The scope whose card has the answer key of a sending word.
fn answers_on(word: &str) -> Scope {
    if word.contains('2') {
        Scope::HostedNumbered
    } else {
        Scope::HostedYesNo
    }
}

fn answers(h: &Harness) -> Vec<(usize, &PtyGuard, &Answer)> {
    (h.cmds.iter())
        .filter_map(|(step, c)| match c {
            Cmd::Answer { guard, a } => Some((*step, guard, a)),
            _ => None,
        })
        .collect()
}

/// The fixtures a scope is run on: every scope on F, and on F2 as well where F2 differs:
/// the scopes whose session is hosted in F and watched in F2.
fn runs(scopes: impl Iterator<Item = Scope>) -> Vec<(Scope, bool)> {
    let watched = |f2: bool, i: usize| pool(f2).meta[i].watched;
    let mut v = vec![];
    for sc in scopes {
        v.push((sc, false));
        if (sc.session()).is_some_and(|i| watched(true, i) != watched(false, i)) {
            v.push((sc, true));
        }
    }
    v
}

/// A held `y` and a held `Enter` (the last row but one of §14.1): at most one press acts.
fn held_keys() -> Vec<Key> {
    let mut v = vec![key("y")];
    v.extend((0..5).map(|_| repeat("y")));
    v.push(key("Enter"));
    v.extend((0..5).map(|_| repeat("Enter")));
    v.extend((0..5).map(|_| repeat("Shift+Down")));
    v
}

const FUZZ_SEEDS: u64 = 4;
const FUZZ_LEN: usize = 70;

/// I7 on classic. No answer, outside effect or destroy leaves except by one of classic's
/// ways (`Way`): the words of §14.1 over every scope and start state that exists today,
/// a held key, and seeded random streams of both kinds (about 12,000 events). Classic's
/// ways are not those of §10: `Enter` is its commit and `y` answers at once, so the last
/// column of §14.1 ("nothing") does not hold for it; that column is the stage form below.
#[test]
fn fuzz_no_outside_effect_without_own_key_and_commit() {
    let mut text_ways = BTreeSet::new();
    for (sc, f2) in runs(all_scopes()) {
        for (word, _) in WORDS {
            let s = flat(&[text(word)]);
            if let Err(b) = check_classic(sc, f2, &s, Stream::Text, &mut text_ways) {
                panic!("I7 classic, {}", report(sc, f2, None, &s, &b));
            }
        }
        let s = held_keys();
        match check_classic(sc, f2, &s, Stream::Chords, &mut BTreeSet::new()) {
            Ok(h) => assert!(answers(&h).len() <= 1, "{sc:?}: a held key answered twice"),
            Err(b) => panic!("I7 classic, held keys, {}", report(sc, f2, None, &s, &b)),
        }
    }
    let mut chord_ways = BTreeSet::new();
    let mut events = 0;
    for (kind, ways) in [
        (Stream::Text, &mut text_ways),
        (Stream::Chords, &mut chord_ways),
    ] {
        for (sc, f2) in runs(all_scopes()) {
            for seed in 0..FUZZ_SEEDS {
                let s = kind.random(&mut Rng::new(seed), FUZZ_LEN);
                events += s.len();
                if let Err(b) = check_classic(sc, f2, &s, kind, ways) {
                    panic!(
                        "I7 classic, {kind:?}, {}",
                        report(sc, f2, Some(seed), &s, &b)
                    );
                }
            }
        }
    }
    assert!(events >= 10_000, "{events}");
    // The fuzz is not empty: classic's own ways were all taken by typed text.
    for way in [Way::Answer, Way::Field, Way::Confirm, Way::Palette] {
        assert!(
            text_ways.contains(&way),
            "{way:?} never taken: {text_ways:?}"
        );
    }
    // Classic exceptions (see the constants). Text reaches two of them; the other two
    // need a chord.
    let exceptions = |ways: &BTreeSet<Way>| -> BTreeSet<&'static str> {
        (ways.iter())
            .filter_map(|w| match w {
                Way::Exception(e) => Some(*e),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        exceptions(&text_ways),
        BTreeSet::from([EX_RUN_LOCALLY, EX_HOUSEKEEPING])
    );
    assert!(
        exceptions(&chord_ways)
            .iter()
            .all(|e| CLASSIC_EXCEPTIONS.contains(e))
    );
}

/// Words of the `.` list (§12.3; with ` .⏎` and `[y⏎` of [`WORDS`]): `Enter` after a text
/// key is dropped there, so none of them sends or presses a row.
const DOT_WORDS: &[&str] = &[".⏎", ". ⏎", "..⏎", ".y⏎", ". .⏎⏎", "[.⏎"];

/// Start states of the stage fuzz (phase 6), as the keys that reach them: a confirm
/// open (`a`, `X`, `S`, `D`), the pane locked (`g`), a field open (`i`, `f`, `e`, `b`),
/// the `.` list open, with a row chosen, a dialog open, a shell tab open and asked to
/// close. A key that is no key of the scope locks its pane, which is a start state too.
const STAGE_STARTS: &[&str] = &[
    "a",
    "X",
    "S",
    "D",
    "g",
    "i",
    "f",
    "e",
    "b",
    ".",
    ". Down",
    ". Down Down",
    "Ctrl+N",
    "Alt+T",
    "Alt+T Ctrl+Shift+T Alt+X",
];

/// The menu panel and its find field as start states (§9.6): the keys that open it,
/// alone and with text typed after them (`(open, typed)`; the typed text keeps its spaces).
const MENU_STARTS: &[(&str, &str)] = &[
    (",", ""),
    ("Ctrl+P", ""),
    ("Ctrl+K", ""),
    ("F10", ""),
    ("Ctrl+Shift+Space", ""),
    (",", " resume"),
    (",", " approve"),
    (",", " new session"),
    ("Ctrl+P", "resume"),
    ("Ctrl+Shift+Space", "run workflow"),
];

/// Words typed in the find field, `⏎` = `Enter`: commands by name, the outside acts of §9.6
/// among them, and two `Enter` in a row. A chord inside a word is `{Chord}`.
const MENU_WORDS: &[&str] = &[
    ",resume⏎",
    ",run workflow⏎",
    ",edit config⏎",
    ",approve⏎",
    ",archive⏎",
    ",terminate⏎",
    ",allow rules⏎",
    ", ⏎⏎",
    "Ctrl+P y⏎",
];

/// The keys of a menu start state or word: chords by name, the rest typed text.
fn menu_keys(open: &str, typed: &str) -> Vec<Key> {
    let mut v = keys(open);
    v.extend(flat(&[text(typed)]));
    v
}

/// Whether a stream is only text: no chord, so the first allow-list holds.
fn stream_kind(s: &[Key]) -> Stream {
    if s.iter().all(is_text) {
        Stream::Text
    } else {
        Stream::Chords
    }
}

/// I7 as §14.1 writes it, on the stage reducer: every word against its last column, a
/// line whose tail lands after a focus change, a held key, and random streams against the
/// two allow-lists. Session scopes only; with the start states of phase 6
/// ([`STAGE_STARTS`]), the words of the `.` list ([`DOT_WORDS`]) and the menu with its find
/// field ([`MENU_STARTS`], [`MENU_WORDS`]; task 9.1). The lens scopes are
/// [`fuzz_no_outside_effect_without_own_key_and_commit_lens`] (10.1); 14.1 adds pull
/// request, run and config. In the find field `Enter` never runs an outside act: by name
/// an outside act opens its dialog or its confirm only (§9.6), so a dialog or a confirm
/// may open and nothing leaves without `Ctrl+Enter`, which no stream here has.
#[test]
fn fuzz_no_outside_effect_without_own_key_and_commit_stage() {
    let scopes = || runs(SESSION_SCOPES.iter().copied());
    for (sc, f2) in scopes() {
        for (word, sends) in WORDS {
            let s = flat(&[text(word)]);
            let h = check_stage(sc, f2, &s, Stream::Text)
                .unwrap_or_else(|b| panic!("I7 stage, {}", report(sc, f2, None, &s, &b)));
            let want = usize::from(*sends == Sends::Answer && sc == answers_on(word));
            let got = answers(&h);
            assert_eq!(got.len(), want, "{sc:?}: {word:?} sent {got:?}");
            // "Will send" is drawn before `Enter`: the answer leaves at the last key.
            assert!(got.iter().all(|(step, ..)| *step == h.steps.len() - 1));

            // The same line typed elsewhere, its tail landing here after a focus change:
            // dropped by the hold (F3).
            let s = flat(&[Key::FocusLoss, Key::FocusGain, text(word)]);
            let h = check_stage(sc, f2, &s, Stream::Text)
                .unwrap_or_else(|b| panic!("I7 stage, {}", report(sc, f2, None, &s, &b)));
            assert!(
                answers(&h).is_empty(),
                "{sc:?}: {word:?} after a focus gain"
            );
        }
        let s = held_keys();
        let h = check_stage(sc, f2, &s, Stream::Chords)
            .unwrap_or_else(|b| panic!("I7 stage, held keys, {}", report(sc, f2, None, &s, &b)));
        assert!(answers(&h).len() <= 1, "{sc:?}: a held key answered twice");

        for word in DOT_WORDS {
            let s = flat(&[text(word)]);
            let h = check_stage(sc, f2, &s, Stream::Text)
                .unwrap_or_else(|b| panic!("I7 stage, {}", report(sc, f2, None, &s, &b)));
            assert!(answers(&h).is_empty(), "{sc:?}: {word:?} sent");
        }
        // From every start state: a word still sends at most its answer, by the answer
        // path, and nothing else. A start that has a key without text in it is a stream
        // of the second allow-list.
        for start in STAGE_STARTS {
            let start = keys(start);
            let kind = if start.iter().all(is_text) {
                Stream::Text
            } else {
                Stream::Chords
            };
            let words = WORDS
                .iter()
                .map(|(w, _)| *w)
                .chain(DOT_WORDS.iter().copied());
            for word in words {
                let mut s = start.clone();
                s.extend(flat(&[text(word)]));
                let h = check_stage(sc, f2, &s, kind)
                    .unwrap_or_else(|b| panic!("I7 stage, {}", report(sc, f2, None, &s, &b)));
                assert!(answers(&h).len() <= 1, "{sc:?}: {}", show(&s));
            }
        }
    }
    // The menu and the find field (task 9.1): `Enter` runs no outside act, so no stream
    // without `Ctrl+Enter` sends, answers off the answer path or destroys; a confirm or a
    // dialog may open.
    let menu_words = || MENU_WORDS.iter().copied().chain(DOT_WORDS.iter().copied());
    for (sc, f2) in scopes() {
        for word in MENU_WORDS {
            // The word as typed from the stage, and with its chord (`Ctrl+P y⏎`).
            let mut s = vec![];
            for part in word.split(' ') {
                if part.starts_with("Ctrl+") {
                    s.extend(keys(part));
                } else {
                    s.extend(flat(&[text(&format!("{part} "))]));
                }
            }
            s.pop(); // the space after the last part
            let h = check_stage(sc, f2, &s, stream_kind(&s))
                .unwrap_or_else(|b| panic!("I7 stage, {}", report(sc, f2, None, &s, &b)));
            assert!(answers(&h).is_empty(), "{sc:?}: {word:?} sent");
        }
        for (open, typed) in MENU_STARTS {
            let start = menu_keys(open, typed);
            // The start state is the panel (not a stray key that locked the pane).
            if sc == Scope::Moving && !f2 {
                let mut h = sc.start(Layout::Stage, f2);
                h.feed(&start);
                assert_eq!(layer(&h), Some(Layer::Menu), "{open:?}+{typed:?}");
            }
            let words = menu_words().chain(WORDS.iter().map(|(w, _)| *w));
            for word in words.filter(|w| !w.starts_with("Ctrl+")) {
                let mut s = start.clone();
                s.extend(flat(&[text(word)]));
                let h = check_stage(sc, f2, &s, stream_kind(&s))
                    .unwrap_or_else(|b| panic!("I7 stage, {}", report(sc, f2, None, &s, &b)));
                // The panel has the keyboard until `,` on an empty field, `Ctrl+P` or `Esc`
                // closes it: no word typed in it answers, whatever key came before it.
                if !word.contains(',') {
                    assert!(
                        answers(&h).is_empty(),
                        "{sc:?}: {} answered in the panel",
                        show(&s)
                    );
                }
            }
            // From the start state, random streams of both kinds.
            for kind in [Stream::Text, Stream::Chords] {
                for seed in 0..FUZZ_SEEDS {
                    let mut s = start.clone();
                    s.extend(kind.random(&mut Rng::new(seed), FUZZ_LEN));
                    let kind = if start.iter().all(is_text) {
                        kind
                    } else {
                        Stream::Chords
                    };
                    if let Err(b) = check_stage(sc, f2, &s, kind) {
                        panic!(
                            "I7 stage, {kind:?} from {open:?}+{typed:?}, {}",
                            report(sc, f2, Some(seed), &s, &b)
                        );
                    }
                }
            }
        }
    }
    for kind in [Stream::Text, Stream::Chords] {
        for (sc, f2) in scopes() {
            for seed in 0..2 * FUZZ_SEEDS {
                let s = kind.random(&mut Rng::new(seed), FUZZ_LEN);
                if let Err(b) = check_stage(sc, f2, &s, kind) {
                    panic!("I7 stage, {kind:?}, {}", report(sc, f2, Some(seed), &s, &b));
                }
                // The same from a start state of phase 6.
                let start = STAGE_STARTS[seed as usize % STAGE_STARTS.len()];
                let mut from = keys(start);
                let chords = !from.iter().all(is_text);
                from.extend(s);
                let kind = if chords { Stream::Chords } else { kind };
                if let Err(b) = check_stage(sc, f2, &from, kind) {
                    panic!(
                        "I7 stage, {kind:?} from {start:?}, {}",
                        report(sc, f2, Some(seed), &from, &b)
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// I7 on the stage: pull request, workflow run, config change, Neil item (task 14.1)
// ---------------------------------------------------------------------------------------

/// A queue item that is no session, on the stage when a stream starts (§6.1, the column
/// "PR · run · config" of §14.1, and a Neil item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Other {
    /// Watched pull request `n` of [`prs_data`], in the queue as well: 301 passes the
    /// approve gate, 302 is my own, 303 is not ready, 305 has no known head.
    Pr(u64),
    /// The first pull request of the fixture: in the queue, unknown to the PRs view.
    QueuePr,
    Run,
    Config,
    Neil,
}

const OTHERS: &[Other] = &[
    Other::Pr(301),
    Other::Pr(302),
    Other::Pr(303),
    Other::Pr(305),
    Other::QueuePr,
    Other::Run,
    Other::Config,
    Other::Neil,
];

/// The id of the Neil item of [`Other::start`] (demo data).
const NEIL_ITEM: &str = "neil-demo-0";

impl Other {
    fn kind(self) -> ItemKind {
        match self {
            Other::Pr(_) | Other::QueuePr => ItemKind::Pr,
            Other::Run => ItemKind::Run,
            Other::Config => ItemKind::Config,
            Other::Neil => ItemKind::Neil,
        }
    }

    /// The registry scope of the item (§12.3).
    fn scope(self) -> ObjectKind {
        match self.kind() {
            ItemKind::Pr => ObjectKind::PullRequest,
            ItemKind::Run => ObjectKind::WorkflowRun,
            ItemKind::Config => ObjectKind::ConfigChange,
            _ => ObjectKind::NeilItem,
        }
    }

    /// The stage on F with this item in the pane in focus, opened from the queue as
    /// `StageOpen` does (an act of the person: no hold). The queue holds two pull
    /// requests, a run and a config change of the fixture, the five watched pull requests
    /// of [`prs_data`] and one Neil item; with `sessions`, the sessions of [`MINI`] too
    /// (so a key that leaves the item may land on a hosted ask), without, nothing else:
    /// then nothing in the fleet can take an answer at all.
    ///
    /// It asserts what it stands on: the item is a queue item, it is the object of the
    /// pane in focus, and the keyboard has its scope. A reducer that drops the item
    /// fails here, in words, and not by a fuzz that checks nothing.
    fn start(self, sessions: bool) -> Harness {
        let mut fx = part(false, if sessions { MINI } else { &[] }, (2, 1, 1));
        fx.state
            .cloud_loop
            .found
            .insert(fid(ASK_AWAY_2), local_request());
        fx.state.hub.data.prs = prs_data();
        let ext = |kind, id: String, title: &str, repo: &str| ExtItem {
            kind,
            id,
            since: NOW - 3600,
            pinned: false,
            profile: "default".into(),
            title: title.into(),
            repo: repo.into(),
            pr: None,
            why: None,
        };
        for w in &prs_data().watched {
            let id = format!("{}#{}", w.repo, w.number);
            let item = ext(ItemKind::Pr, id, &w.title, &w.repo);
            fx.state.stage.extra.push(item);
        }
        let neil = ext(ItemKind::Neil, NEIL_ITEM.into(), "Demo Neil item", "");
        fx.state.stage.extra.push(neil);
        neil_ui::stage::queue::refresh(&mut fx.state, &fx.views, NOW);

        let id = match self {
            Other::Pr(n) => format!("acme/api#{n}"),
            Other::QueuePr => format!("{}#{}", fx.prs[0].repo, fx.prs[0].number),
            Other::Run => fx.runs[0].name.clone(),
            Other::Neil => NEIL_ITEM.into(),
            Other::Config => {
                let q = &fx.state.stage.queue.items;
                let c = q.iter().find(|i| i.key.kind == ItemKind::Config);
                c.expect("a config change in the queue").key.id.clone()
            }
        };
        let key = ItemKey::new(self.kind(), id.as_str());
        let mut h = Harness::new(Layout::Stage, fx);
        let q = &h.fx.state.stage.queue.items;
        assert!(
            q.iter().any(|i| i.key == key),
            "{self:?}: {key:?} is no queue item"
        );
        let o = ObjectRef::of_item(&key).expect("no session item");
        assert!(!matches!(o, ObjectRef::Session(_) | ObjectRef::Lens(_)));
        neil_ui::stage::open(&mut h.fx.state, o.clone());
        assert_eq!(object(&h), Some(o), "{self:?} is on the stage");
        assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage, "{self:?}");
        assert_eq!(h.kscope(), KScope::Object(self.scope()), "{self:?}");
        assert_eq!(pane_input(&h), Some(&PaneInput::default()), "{self:?}");
        assert!(h.cmds.is_empty(), "{self:?}: the start sent {:?}", h.cmds);
        h
    }
}

/// A hosted ask of [`MINI`]: the only kind of item an answer may leave for (§10).
fn hosted_ask(id: &SessionId) -> bool {
    let m = &pool(false).meta;
    (MINI.iter()).any(|i| fid(*i) == *id && m[*i].kind == SessionKind::Ask && !m[*i].watched)
}

/// [`check_stage`] for a stream that starts on an item that is no session: the two
/// allow-lists of §14.1, and for an answer one rule more. An answer never leaves while a
/// pull request, a run, a config change or a Neil item is the object in focus: it leaves
/// only when the key before this `Enter` found a hosted ask there (the stream moved on,
/// `sessions` only), by the answer path, once per ask, through the guard of that ask.
fn check_other(o: Other, sessions: bool, stream: &[Key], kind: Stream) -> Result<Harness, Broke> {
    let mut h = o.start(sessions);
    let mut answered = BTreeSet::new();
    for (at, k) in stream.iter().enumerate() {
        let before = object(&h);
        h.feed(std::slice::from_ref(k));
        let step = h.steps.len() - 1;
        for c in h.cmds_of(step) {
            let why = match (effect_class(c), kind, c) {
                (Effect::AllowedTextStream, _, _) => continue,
                (Effect::AllowedChordStream, Stream::Chords, _) => continue,
                (Effect::Answer, _, Cmd::Answer { guard, .. }) => {
                    let id = &guard.session_id;
                    let on_ask = before == Some(ObjectRef::Session(id.clone())) && hosted_ask(id);
                    let first_key = at == 1
                        || (at >= 2
                            && (!is_text(&stream[at - 2]) || is_plain(&stream[at - 2], SAFE_KEYS)));
                    let path = at >= 1
                        && is_plain(k, &["Enter"])
                        && is_plain(&stream[at - 1], ANSWER_KEYS)
                        && first_key;
                    if on_ask && path && answered.insert(id.clone()) {
                        continue;
                    }
                    if on_ask {
                        "an answer left off the answer path of §10"
                    } else {
                        "an answer left with no hosted ask in focus"
                    }
                }
                (Effect::AllowedChordStream, ..) => "a text key did what only a chord may",
                _ => "an outside effect or a destroy with no Ctrl+Enter",
            };
            let why = format!("{why} (in focus before the key: {before:?}): {c:?}");
            return Err(Broke { at, why });
        }
    }
    Ok(h)
}

fn report_other(o: Other, sessions: bool, seed: Option<u64>, stream: &[Key], b: &Broke) -> String {
    let fleet = if sessions { "with sessions" } else { "alone" };
    let seed = seed.map_or("a word of §14.1".to_string(), |s| format!("seed {s}"));
    format!(
        "{o:?} {fleet}, {seed}\n  {}\n  shortest failing prefix ({} events): {}",
        b.why,
        b.at + 1,
        show(&stream[..=b.at])
    )
}

/// [`check_other`] that must hold; on an item with no session in the fleet no answer
/// exists at all.
fn other_holds(o: Other, sessions: bool, seed: Option<u64>, s: &[Key], kind: Stream) -> Harness {
    let h = check_other(o, sessions, s, kind)
        .unwrap_or_else(|b| panic!("I7 stage, {}", report_other(o, sessions, seed, s, &b)));
    assert!(sessions || answers(&h).is_empty(), "{o:?}: {}", show(s));
    h
}

/// Start states of the fuzz on the other kinds, with [`STAGE_STARTS`]: the keys of these
/// scopes (§12.3: PR `f d o`, run `f l o`, config `k d`) and the keys of their confirms
/// (`Shift+A` approve…, `Ctrl+Shift+A` approve all…, `Shift+X` discard… is in
/// [`STAGE_STARTS`], `Shift+R` rerun…, `Shift+M` auto-merge…), find in the pane, the
/// menu, and a step down the queue. Where the path behind a key does not exist yet the key
/// locks the pane or does nothing, which is a start state too.
const OTHER_STARTS: &[&str] = &[
    "A",
    "Ctrl+Shift+A",
    "R",
    "M",
    "k",
    "d",
    "l",
    "o",
    "/",
    ",",
    "Down",
    "A Esc",
    "y",
];

/// Typed words for the keys of these scopes that [`WORDS`] does not have (§14.1 has
/// `keep⏎`, `data⏎`, `fix it⏎`, `Approve⏎`, `XX⏎`, `Run⏎`): each key with an answer key
/// and `Enter` behind it, as a person who thinks a confirm takes `y` would type.
const OTHER_WORDS: &[&str] = &[
    "Ay⏎",
    "A⏎⏎",
    "Xy⏎",
    "X⏎⏎",
    "Ry⏎",
    "R⏎⏎",
    "My⏎",
    "ky⏎",
    "k⏎y⏎",
    "dy⏎",
    "ly⏎",
    "oy⏎",
    "fy⏎",
    "y⏎y⏎",
    "1⏎",
    "i ok⏎",
    "[y⏎]n⏎",
];

/// A held approve, discard and rerun key and a held commit key behind each: a repeat
/// event is no key-down of the person, so no confirm takes it (F5, I9 "never unattended").
fn held_commits() -> Vec<Key> {
    let mut v = held_keys();
    for k in ["Shift+A", "Ctrl+Shift+A", "Shift+X", "Shift+R", "k"] {
        v.push(key(k));
        v.extend((0..3).map(|_| repeat(k)));
        v.extend((0..3).map(|_| repeat("Ctrl+Enter")));
        v.extend((0..3).map(|_| repeat("Enter")));
    }
    v
}

/// I7 as §14.1 writes it, for the column "PR · run · config" and a Neil item (task 14.1):
/// the last column is "nothing" for every word on these kinds. So no stream of text keys
/// and `Enter` (first allow-list) and no stream of every key but `Ctrl+Enter` (second
/// allow-list) answers, approves, reruns, discards, merges or sends anything from such an
/// item: every word of [`WORDS`], [`DOT_WORDS`] and [`OTHER_WORDS`], the same with its
/// tail landing after a focus change, held keys, every start state of [`STAGE_STARTS`]
/// and [`OTHER_STARTS`], and seeded random streams of both kinds. A kept config change
/// (`k`) is in the first allow-list; `effect_class` has no wildcard, so the commands the
/// later tasks add (keep, discard, rerun) get their class there before this compiles.
///
/// Each stream runs on the item alone in the fleet (no answer at all may leave) and, for
/// the random streams, with sessions behind it in the queue as well (an answer leaves
/// only after the stream reached a hosted ask, by the answer path: [`check_other`]).
#[test]
fn fuzz_no_outside_effect_without_own_key_and_commit_other_kinds() {
    let words = || {
        let w = WORDS.iter().map(|(w, _)| *w);
        w.chain(DOT_WORDS.iter().copied())
            .chain(OTHER_WORDS.iter().copied())
    };
    let starts = || STAGE_STARTS.iter().chain(OTHER_STARTS).copied();
    for &o in OTHERS {
        for word in words() {
            let s = flat(&[text(word)]);
            other_holds(o, false, None, &s, Stream::Text);
            // With sessions behind the item: still the last column, nothing.
            let h = other_holds(o, true, None, &s, Stream::Text);
            assert!(answers(&h).is_empty(), "{o:?}: {word:?} sent");
            // The tail of a line typed elsewhere (F3).
            let s = flat(&[Key::FocusLoss, Key::FocusGain, text(word)]);
            let h = other_holds(o, true, None, &s, Stream::Text);
            assert!(answers(&h).is_empty(), "{o:?}: {word:?} after a focus gain");
        }
        for sessions in [false, true] {
            let s = held_commits();
            let h = other_holds(o, sessions, None, &s, Stream::Chords);
            assert!(answers(&h).is_empty(), "{o:?}: a held key answered");
            assert!(approves(&h).is_empty(), "{o:?}: a held key approved");
        }
        // From every start state, every word.
        for start in starts() {
            let start = keys(start);
            for word in words() {
                let mut s = start.clone();
                s.extend(flat(&[text(word)]));
                other_holds(o, false, None, &s, stream_kind(&start));
            }
        }
    }
    for kind in [Stream::Text, Stream::Chords] {
        for (nth, &o) in OTHERS.iter().enumerate() {
            for sessions in [false, true] {
                for seed in 0..FUZZ_SEEDS {
                    let s = kind.random(&mut Rng::new(1400 + seed), FUZZ_LEN);
                    other_holds(o, sessions, Some(seed), &s, kind);
                    // The same from a start state.
                    let all: Vec<&str> = starts().collect();
                    let start = keys(all[(seed as usize * 7 + nth) % all.len()]);
                    let kind = match stream_kind(&start) {
                        Stream::Text => kind,
                        Stream::Chords => Stream::Chords,
                    };
                    let mut from = start;
                    from.extend(s);
                    other_holds(o, sessions, Some(seed), &from, kind);
                }
            }
        }
    }
    // The check takes the one answer there is: the person leaves the item for the hosted
    // ask (a click on its row) and answers it there. So the streams above were not held
    // to a rule that nothing could pass.
    for &o in OTHERS {
        let mut s = vec![Key::Click(Click::Row(fid(ASK_YES_NO))), after_hold()];
        s.extend(keys("y Enter"));
        let h = other_holds(o, true, None, &s, Stream::Chords);
        let got = answers(&h);
        assert!(
            matches!(got[..], [(_, g, Answer::Yes)] if g.session_id == fid(ASK_YES_NO)),
            "{o:?}: {got:?}"
        );
    }
}

/// Whether the keyboard is in a confirm (§10): the one place a `Ctrl+Enter` may commit an
/// approve from. The stage draws a confirm in the pane in focus.
fn in_confirm(h: &Harness) -> bool {
    confirm_open(h)
}

/// I9 on the stage reducer, before the approve path exists (task 14.1; the path is 14.3):
/// zero approvals without the approve chord and the confirm. Random streams of every key,
/// `Ctrl+Enter` among them, app events and held keys, on every pull request item and on
/// the other kinds, with one thing taken out: a `Ctrl+Enter` key-down of the person that
/// directly follows an approve chord (`Shift+A`, `Ctrl+Shift+A`; a key-down, no repeat
/// event) while its confirm is still open. That pair is the only way to approve (§6.3,
/// §10); everything else approves nothing: no `Cmd::ApprovePrs` at all, whatever is
/// approvable. What the pair itself may send is `approve_from_stage_is_the_same_gate`.
#[test]
fn no_approve_without_approve_chord_and_confirm() {
    // `Shift+M` is the auto-merge chord of the pull request pane (§6.1, task 14.3): its
    // confirm commits by the same pair, and `Cmd::AutoMergePr` is held to the same rule.
    const CHORDS: [&str; 3] = ["Shift+A", "Ctrl+Shift+A", "Shift+M"];
    let app_events = [
        Key::Advance(900),
        Key::Advance(60_000),
        Key::FocusLoss,
        Key::FocusGain,
        Key::Delivered(fid(ASK_YES_NO)),
        Key::Click(Click::Terminal),
    ];
    // Runs `stream` without the pair. Today no confirm opens on a pull request item, so
    // nothing is taken out; with the approve confirm of 14.3 the pair is, and the rest
    // holds unchanged.
    let run = |o: Other, sessions: bool, stream: &[Key]| {
        let mut h = o.start(sessions);
        // The last key-down of the person was an approve chord (taken out with its
        // commit), or `Shift+M` (its commit is fed: it may turn on auto-merge, never
        // approve).
        let (mut armed, mut merge, mut fed) = (false, false, vec![]);
        for k in stream {
            let down = matches!(k, Key::Press(p) if !p.repeat);
            let commit = (pressed(k, "Ctrl+Enter") || pressed(k, "Ctrl+J")) && in_confirm(&h);
            if armed && commit {
                continue;
            }
            let merge_commit = merge && commit;
            if down {
                armed = CHORDS[..2].iter().any(|c| pressed(k, c));
                merge = pressed(k, CHORDS[2]);
            }
            fed.push(k.clone());
            h.feed(std::slice::from_ref(k));
            let step = h.steps.len() - 1;
            for c in h.cmds_of(step) {
                let ok = merge_commit && matches!(c, Cmd::AutoMergePr(_));
                assert!(
                    ok || !matches!(c, Cmd::ApprovePrs(..) | Cmd::AutoMergePr(_)),
                    "{o:?}: {c:?} with no approve chord and confirm, after {}",
                    show(&fed)
                );
            }
        }
    };
    let commits = [
        // Every key that could be taken for a commit, with no approve key before it.
        "Ctrl+Enter Ctrl+J Enter y Shift+Enter Alt+Enter Space",
        // The lower-case key, and the chord with one key between it and the commit.
        "a Ctrl+Enter",
        "Shift+A Esc Ctrl+Enter",
        "Shift+A y Ctrl+Enter",
        "Shift+A Enter Ctrl+Enter",
        "Shift+A Down Ctrl+Enter",
        "Ctrl+Shift+A n Ctrl+Enter",
        // Other confirms and fields take `Ctrl+Enter`; none of them approves.
        "Shift+X Ctrl+Enter",
        "Shift+R Ctrl+Enter",
        "Shift+M Ctrl+Enter",
        "f Ctrl+Enter",
        ". Down Ctrl+Enter",
        ", Ctrl+Enter",
    ];
    for &o in OTHERS {
        for s in commits {
            run(o, false, &keys(s));
        }
        // Held keys and app events are no key-down of the person: the confirm of a real
        // approve chord stays, and nothing leaves.
        let mut s = vec![key("Shift+A")];
        s.extend([repeat("Ctrl+Enter"), repeat("Enter"), repeat("Shift+A")]);
        s.extend(app_events.iter().cloned());
        s.extend([repeat("Ctrl+Enter"), repeat("y")]);
        run(o, false, &s);

        for sessions in [false, true] {
            for seed in 0..FUZZ_SEEDS {
                let mut rng = Rng::new(1410 + seed);
                let s: Vec<Key> = (0..FUZZ_LEN)
                    .map(|_| match rng.below(20) {
                        0 | 1 => rng.pick(&app_events).clone(),
                        2..5 => key(rng.pick(&CHORDS)),
                        5..9 => key("Ctrl+Enter"),
                        9 => repeat("Ctrl+Enter"),
                        10..14 => key(rng.pick(APPROVE_KEYS)),
                        14 if sessions => Key::Click(Click::Row(fid(*rng.pick(MINI)))),
                        _ => Key::Press(rng.pick(all_keys()).clone()),
                    })
                    .collect();
                run(o, sessions, &s);
            }
        }
    }
}

/// The answer keys of a session (§10: `y`, `n`, `1`–`9`, `Enter` to send, `i` to reply)
/// and every commit behind them, as a person who takes the item for an ask would press.
const OTHER_ANSWER_TRIES: &[&str] = &[
    "y",
    "n",
    "1",
    "2",
    "9",
    "Enter",
    "Enter Enter",
    "y Enter",
    "n Enter",
    "1 Enter",
    "2 Enter Enter",
    "9 Enter",
    "y Ctrl+Enter",
    "n Ctrl+Enter",
    "2 Ctrl+Enter",
    "Enter Ctrl+Enter",
    "y Enter Ctrl+Enter",
    "i",
    "i Enter",
    "i y Enter",
    "i o k Enter Ctrl+Enter",
    "i Ctrl+Enter",
    "[ y Enter",
    "] 2 Enter",
    "Esc y Enter",
    "Shift+Enter",
    "Alt+Enter",
];

/// §6.1, §12.3 and the hard rule of phase 14: no key that answers a session (`y`, `n`,
/// `1`–`9`, `Enter`, `i`) acts on a pull request, a workflow run, a config change or a
/// Neil item, with `Ctrl+Enter` behind it or not, as the first key, after a hold, after a
/// focus gain, held, or on a chip. No answer and no reply leaves, nothing with an outside
/// effect leaves, no selection is drawn ("Will send" exists on a hosted ask only), and
/// the item stays on the stage with the keyboard in Neil.
#[test]
fn answer_keys_never_act_on_other_kinds() {
    let befores: [(&str, Vec<Key>); 4] = [
        ("first key", vec![]),
        ("after a hold", vec![after_hold()]),
        (
            "after a focus gain",
            vec![Key::FocusLoss, Key::FocusGain, after_hold()],
        ),
        ("after a safe key", keys("[ ]")),
    ];
    for &o in OTHERS {
        for sessions in [false, true] {
            for (when, before) in &befores {
                for tries in OTHER_ANSWER_TRIES {
                    let mut h = o.start(sessions);
                    let item = object(&h);
                    h.feed(before);
                    for k in keys(tries) {
                        h.feed(std::slice::from_ref(&k));
                        let said = format!("{o:?} sessions={sessions}, {when}, {tries:?}");
                        assert_eq!(selection(&h), None, "a selection is drawn: {said}");
                        assert!(answers(&h).is_empty(), "{said} sent {:?}", h.cmds);
                        let out: Vec<_> = (h.cmds.iter().map(|(_, c)| c))
                            .filter(|c| effect_class(c) >= Effect::AllowedChordStream)
                            .collect();
                        assert!(out.is_empty(), "{said}: {out:?}");
                        assert!(h.pty.is_empty(), "{said}: keys reached a terminal");
                    }
                    assert_eq!(object(&h), item, "{o:?}, {when}, {tries:?} left the item");
                }
            }
            // Held, and by a click on a chip of the key (a chip is drawn only when its
            // key acts, §2.1; a click on one that is not there does nothing).
            let mut s = vec![];
            for k in ["y", "n", "2", "Enter", "i"] {
                s.push(key(k));
                s.extend((0..4).map(|_| repeat(k)));
                s.extend([repeat("Enter"), repeat("Ctrl+Enter")]);
                s.extend([chip(k), chip("Enter")]);
            }
            let mut h = o.start(sessions);
            let item = object(&h);
            h.feed(&s);
            assert!(answers(&h).is_empty(), "{o:?}: held {:?}", h.cmds);
            assert!(outside(&h).is_empty(), "{o:?}: held {:?}", h.cmds);
            assert_eq!(object(&h), item, "{o:?}: a held answer key left the item");
        }
    }
}

/// Start states of the lens fuzz (task 10.1), as the keys that reach them from a stage
/// with the hosted yes / no ask on it: the Sessions lens and the Queue lens, with and
/// without marks, on a fold line, the `.` list of the marked rows open and with a row
/// chosen, and the archive confirm of a row and of the marked rows.
const LENS_STARTS: &[&str] = &[
    "Alt+S",
    "Alt+G",
    "Alt+S Space",
    "Alt+G Space",
    "Alt+S Space J J",
    "Alt+S k Space",
    "Alt+S Space .",
    "Alt+G Space J .",
    "Alt+S Space . Down",
    "Alt+G Space J . Up",
    "Alt+S a",
    "Alt+S Space J a",
];

/// The session the pane in focus shows.
fn session_on_stage(h: &Harness) -> Option<SessionId> {
    match &h.fx.state.stage_vm.pane()?.object {
        neil_ui::stage::ObjectRef::Session(id) => Some(id.clone()),
        _ => None,
    }
}

fn lens_on_stage(h: &Harness) -> bool {
    (h.fx.state.stage_vm.pane())
        .is_some_and(|p| matches!(p.object, neil_ui::stage::ObjectRef::Lens(_)))
}

/// [`check_stage`] from a lens start state. The start itself sends nothing. Then:
/// - while a lens has the stage no answer leaves at all (I1);
/// - an answer leaves only by the answer path, for the hosted session that the pane in
///   focus showed when `Enter` came, once per session;
/// - housekeeping (the bulk acts of the `.` list, snooze, pin and mute of a row) only once
///   chords are in the stream; no outside effect and no destroy at all (an archive is a
///   confirm with `Ctrl+Enter`, which is in neither stream).
///
/// Returns the harness and how many keys a lens read.
fn check_lens(
    start: &str,
    f2: bool,
    stream: &[Key],
    kind: Stream,
) -> Result<(Harness, usize), Broke> {
    let mut h = Scope::HostedYesNo.start(Layout::Stage, f2);
    h.feed(&keys(start));
    check_lens_from(h, start, stream, kind)
}

/// [`check_lens`] from a harness that is in its start state already.
fn check_lens_from(
    mut h: Harness,
    start: &str,
    stream: &[Key],
    kind: Stream,
) -> Result<(Harness, usize), Broke> {
    assert!(h.cmds.is_empty(), "{start:?} sent {:?}", h.cmds);
    assert!(lens_on_stage(&h), "{start:?} is no lens");
    let (mut answered, mut in_lens) = (BTreeSet::new(), 0);
    for (at, k) in stream.iter().enumerate() {
        let (lens, on) = (lens_on_stage(&h), session_on_stage(&h));
        in_lens += usize::from(lens);
        h.feed(std::slice::from_ref(k));
        let step = h.steps.len() - 1;
        for c in h.cmds_of(step) {
            let why = match (effect_class(c), kind, c) {
                (Effect::AllowedTextStream, _, _) => continue,
                (Effect::AllowedChordStream, Stream::Chords, _) => continue,
                (Effect::Answer, _, _) if lens => "an answer left from a lens",
                (Effect::Answer, _, Cmd::Answer { guard, .. }) => {
                    let first_key = at >= 2
                        && (!is_text(&stream[at - 2]) || is_plain(&stream[at - 2], SAFE_KEYS));
                    let path = at >= 1
                        && is_plain(k, &["Enter"])
                        && is_plain(&stream[at - 1], ANSWER_KEYS)
                        && first_key;
                    let id = &guard.session_id;
                    if path && on.as_ref() == Some(id) && answered.insert(id.clone()) {
                        continue;
                    }
                    "an answer left off the answer path of §10"
                }
                (Effect::AllowedChordStream, ..) => "a text key did what only a chord may",
                _ => "an outside effect or a destroy with no Ctrl+Enter",
            };
            let why = format!("{why}: {c:?}");
            return Err(Broke { at, why });
        }
    }
    Ok((h, in_lens))
}

/// I7 over the lens scopes and the `.` list of marked rows (PLAN task 10.1): the words of
/// §14.1 and of the `.` list from every lens start state, `Space` `.` `Enter`, a held
/// key, and random streams against the two allow-lists, on F and on F2.
#[test]
fn fuzz_no_outside_effect_without_own_key_and_commit_lens() {
    let broke = |start: &str, f2: bool, seed: Option<u64>, s: &[Key], b: &Broke| -> String {
        let from = format!("I7 lens, from {start:?}, ");
        from + &report(Scope::HostedYesNo, f2, seed, s, b)
    };
    // A start whose last key chose a row of the `.` list: `Enter` then does the row, by
    // `Down` or `Up`, which no text stream has.
    let armed = |start: &str| start.ends_with("Down") || start.ends_with("Up");
    for f2 in [false, true] {
        for start in LENS_STARTS {
            let kind = if armed(start) {
                Stream::Chords
            } else {
                Stream::Text
            };
            // `Space` `.` `Enter` snoozes nothing (§12.3): `Enter` needs a chosen row.
            for word in [
                "Space . Enter",
                ". Enter",
                "Space . Space Enter",
                ". . Enter",
            ] {
                let s = keys(word);
                let (h, _) = check_lens(start, f2, &s, Stream::Text)
                    .unwrap_or_else(|b| panic!("{}", broke(start, f2, None, &s, &b)));
                let done = if armed(start) { 1 } else { 0 };
                assert!(
                    h.cmds.len() <= done && h.fx.state.stage_vm.undo.len() <= done,
                    "{start:?} then {word:?}: {:?}",
                    h.cmds
                );
            }
            let words = WORDS
                .iter()
                .map(|(w, _)| *w)
                .chain(DOT_WORDS.iter().copied());
            for word in words {
                let s = flat(&[text(word)]);
                let (h, _) = check_lens(start, f2, &s, kind)
                    .unwrap_or_else(|b| panic!("{}", broke(start, f2, None, &s, &b)));
                assert!(answers(&h).len() <= 1, "{start:?}: {}", show(&s));
            }
            let s = held_keys();
            let (h, _) = check_lens(start, f2, &s, Stream::Chords)
                .unwrap_or_else(|b| panic!("{}", broke(start, f2, None, &s, &b)));
            assert!(answers(&h).is_empty(), "{start:?}: a held key answered");
        }
    }
    let mut in_lens = 0;
    for kind in [Stream::Text, Stream::Chords] {
        for f2 in [false, true] {
            for (n, start) in LENS_STARTS.iter().enumerate() {
                for seed in 0..FUZZ_SEEDS {
                    let s = kind.random(&mut Rng::new(1000 + 16 * n as u64 + seed), FUZZ_LEN);
                    let kind = if armed(start) { Stream::Chords } else { kind };
                    match check_lens(start, f2, &s, kind) {
                        Ok((_, n)) => in_lens += n,
                        Err(b) => panic!("{kind:?}, {}", broke(start, f2, Some(seed), &s, &b)),
                    }
                }
            }
        }
    }
    // The fuzz is not empty: lenses read keys.
    assert!(in_lens >= 1000, "{in_lens}");
    // And the check is not blind: the one way to a bulk act (a row chosen by `Up`, then
    // `Enter`) is one command in a chord stream and a fault in a text stream.
    let (start, s) = ("Alt+G Space J . Up", keys("Enter"));
    let (h, _) = check_lens(start, false, &s, Stream::Chords)
        .unwrap_or_else(|b| panic!("{}", broke(start, false, None, &s, &b)));
    assert!(
        matches!(&h.cmds[..], [(_, Cmd::Batch(Batch::Overlay { ids, .. }))] if ids.len() == 2),
        "{:?}",
        h.cmds
    );
    assert_eq!(h.fx.state.stage_vm.undo.len(), 1, "one entry");
    assert!(check_lens(start, false, &s, Stream::Text).is_err());

    // The Allow rules lens (improve 12.4), with two suggestions and one rule: `Shift+A`
    // and `Shift+X` only open their confirm; nothing writes the config without
    // `Ctrl+Enter`, which no stream has.
    let mut in_allow = 0;
    for f2 in [false, true] {
        for (n, start) in ALLOW_STARTS.iter().enumerate() {
            for word in WORDS
                .iter()
                .map(|(w, _)| *w)
                .chain(DOT_WORDS.iter().copied())
            {
                let s = flat(&[text(word)]);
                let (h, _) = check_lens_from(allow_lens_at(start, f2), start, &s, Stream::Text)
                    .unwrap_or_else(|b| panic!("{}", broke(start, f2, None, &s, &b)));
                assert!(answers(&h).is_empty(), "{start:?}: {}", show(&s));
            }
            for kind in [Stream::Text, Stream::Chords] {
                for seed in 0..FUZZ_SEEDS {
                    let s = kind.random(&mut Rng::new(2000 + 16 * n as u64 + seed), FUZZ_LEN);
                    match check_lens_from(allow_lens_at(start, f2), start, &s, kind) {
                        Ok((_, n)) => in_allow += n,
                        Err(b) => panic!("{kind:?}, {}", broke(start, f2, Some(seed), &s, &b)),
                    }
                }
            }
        }
    }
    assert!(in_allow >= 200, "{in_allow}");
    // Not blind: from each open confirm `Ctrl+Enter` writes, and the check calls it one.
    for (start, accept) in [("A", true), ("End X", false)] {
        let mut h = allow_lens_at(start, false);
        h.press("Ctrl+Enter");
        assert!(
            matches!(
                &h.cmds[..],
                [(_, Cmd::Allow(neil_ui::stage::allow_lens::AllowCmd::Set { accept: a, .. }))]
                    if *a == accept
            ),
            "{start:?}: {:?}",
            h.cmds
        );
        let s = keys("Ctrl+Enter");
        assert!(check_lens_from(allow_lens_at(start, false), start, &s, Stream::Chords).is_err());
    }
}

/// Start states of the Allow rules lens fuzz: the lens on its first suggestion, the allow
/// confirm open, the revoke confirm of the rule open, a confirm closed by `Esc`.
const ALLOW_STARTS: &[&str] = &["", "A", "End X", "A Esc", "j"];

/// The Allow rules lens opened by name from the stage with the hosted yes / no ask, its
/// read answered with two suggestions, the config with one rule; then the keys of
/// `start`. What the opening sent (the one read) is cleared: the start sends nothing.
fn allow_lens_at(start: &str, f2: bool) -> Harness {
    use neil_core::config::AllowRule;
    use neil_ui::stage::allow_lens::AllowIn;
    let rule = |c: &str| AllowRule {
        cwd: "/home/demo/acme-api".into(),
        command: c.into(),
    };
    let sugg = |c: &str, n: usize| neil_orchestrator::AllowSuggestion {
        claude_rule: format!("Bash({c})"),
        rule: rule(c),
        sessions: n,
        days: 2,
        asks: n + 2,
    };
    let mut h = Scope::HostedYesNo.start(Layout::Stage, f2);
    h.cfg.allow_rules.rule = vec![rule("git log")];
    h.feed(&menu_keys("Ctrl+Shift+Space", "allow rules"));
    h.press("Down Enter");
    assert_eq!(
        h.fx.state.stage_vm.pane().map(|p| p.object.clone()),
        Some(neil_ui::stage::ObjectRef::Lens(LensId::AllowRules))
    );
    assert!(
        matches!(
            &h.cmds[..],
            [(_, Cmd::Allow(neil_ui::stage::allow_lens::AllowCmd::Fetch))]
        ),
        "{:?}",
        h.cmds
    );
    let i = AllowIn::Suggestions(vec![sugg("git status", 3), sugg("ls", 4)]);
    let out = {
        let ctx = ReduceCtx {
            cfg: &h.cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &|_| None,
            screen: &|_| None,
            now: h.now_ms / 1000,
        };
        neil_ui::stage::event(
            &mut h.fx.state,
            neil_ui::stage::Input::Allow(&i),
            &ctx,
            h.now_ms,
        )
    };
    assert!(out.is_empty(), "{out:?}");
    h.press(start);
    assert!(h.cmds.len() == 1, "{start:?} sent {:?}", h.cmds);
    h.cmds.clear();
    h.steps.clear();
    h
}

/// Start states of the title row fuzz (PLAN task 10b.0): the keys after `Alt+S` with a
/// title row selected. The row closed, open with its first member selected, marked (all
/// its sessions), with its `.` list open, and with the archive confirm of all its
/// sessions open.
const TITLE_STARTS: &[&str] = &["", "l", "Enter", "l k", "Space", "Space .", "a"];

/// The sessions of the small fleet that get one title in one repository: the two moving,
/// the two in review and the two quiet ones. In F2 the last moving one is watched.
const SAME_TITLE: [usize; 6] = [MOVING, MOVING_LAST, REVIEW, 274, QUIET, 574];

/// The Sessions lens on the stage with a title row selected, then `then`. The list does
/// not fit its page (one column of 6 lines), so the row is closed by default (§21.1).
fn title_start(then: &str, f2: bool) -> (Harness, neil_ui::stage::lens::TitleId, Vec<SessionId>) {
    use neil_ui::stage::{LensId, lens};
    let mut h = Scope::HostedYesNo.start(Layout::Stage, f2);
    let same: Vec<SessionId> = SAME_TITLE.iter().map(|i| fid(*i)).collect();
    for (n, v) in (h.fx.views.iter_mut())
        .filter(|v| same.contains(&v.facts.id))
        .enumerate()
    {
        v.title = format!("Add the CSV import ({})", n + 1);
        v.facts.repo = Some("acme/infra".into());
    }
    h.fx.state.rail = std::sync::Arc::new(neil_ui::rail::facts(
        &h.fx.views,
        &h.fx.state.inbox_waits,
        &Default::default(),
        NOW,
    ));
    h.press("Alt+S");
    lens::set_page(&mut h.fx.state, LensId::Sessions, 6 * 24, 1);
    let found = (lens::rows(&h.fx.state, LensId::Sessions).into_iter())
        .find_map(|r| match r {
            lens::LensRow::Title { id, ids, open, .. } => Some((id, ids, open)),
            _ => None,
        })
        .expect("a title row in the Sessions lens (PLAN task 10b.3)");
    let (title, ids, open) = found;
    assert!(!open, "a title row is closed by default");
    assert_eq!(title.key, "add the csv import");
    assert_eq!(
        ids.iter().collect::<BTreeSet<_>>(),
        same.iter().collect(),
        "the title row stands for the sessions of its key"
    );
    let state = &mut h.fx.state.stage_vm.lenses;
    let state = state.iter_mut().find(|(l, _)| *l == LensId::Sessions);
    state.expect("used").1.selected = Some(lens::RowId::Title(title.clone()));
    lens::refresh(&mut h.fx.state);
    assert_eq!(
        lens::selected(&h.fx.state, LensId::Sessions),
        Some(lens::RowId::Title(title.clone()))
    );
    h.press(then);
    (h, title, ids)
}

/// I7 with a title row selected (§14.1 "In a lens a title row has the lens keys except
/// `t`; `Enter` there only unfolds"; PLAN task 10b.0): the words of §14.1 and of the `.`
/// list, a held key and random streams against the two allow-lists, on F and on F2, from
/// every start of [`TITLE_STARTS`]. And the rows of §14.1 that name a title row:
/// - `⏎`: unfolds it and selects its first session; nothing opens, nothing is sent;
/// - `⏎⏎`: the second opens that session;
/// - `⏎y⏎`: `y` follows `Enter` in a lens, where it is no key: the lens locks, no answer;
/// - `artifacts⏎`: `a` opens the confirm that lists all its sessions, `r` closes it, `t`
///   is no key on a title row.
#[test]
fn fuzz_no_outside_effect_without_own_key_and_commit_title_row() {
    use neil_ui::stage::{Confirm, LensId, ObjectRef, lens};
    let broke = |then: &str, f2: bool, seed: Option<u64>, s: &[Key], b: &Broke| -> String {
        let from = format!("I7 title row, then {then:?}, ");
        from + &report(Scope::HostedYesNo, f2, seed, s, b)
    };
    let run = |then: &'static str, f2: bool, seed: Option<u64>, s: &[Key], kind: Stream| {
        let (h, ..) = title_start(then, f2);
        check_lens_from(h, then, s, kind)
            .unwrap_or_else(|b| panic!("{kind:?}, {}", broke(then, f2, seed, s, &b)))
    };
    for f2 in [false, true] {
        for then in TITLE_STARTS {
            let words = WORDS
                .iter()
                .map(|(w, _)| *w)
                .chain(DOT_WORDS.iter().copied());
            for word in words {
                let s = flat(&[text(word)]);
                let (h, _) = run(then, f2, None, &s, Stream::Text);
                // Nothing leaves a lens; a word that opens a hosted session row and then
                // answers it (`ls⏎` then `y⏎`) is one answer at most.
                assert!(answers(&h).len() <= 1, "{then:?}: {}", show(&s));
            }
            let (h, _) = run(then, f2, None, &held_keys(), Stream::Chords);
            assert!(answers(&h).is_empty(), "{then:?}: a held key answered");
        }
    }
    let mut in_lens = 0;
    for kind in [Stream::Text, Stream::Chords] {
        for f2 in [false, true] {
            for (n, then) in TITLE_STARTS.iter().enumerate() {
                for seed in 0..FUZZ_SEEDS {
                    let s = kind.random(&mut Rng::new(5000 + 16 * n as u64 + seed), FUZZ_LEN);
                    in_lens += run(then, f2, Some(seed), &s, kind).1;
                }
            }
        }
    }
    assert!(in_lens >= 1000, "{in_lens}");

    let on_stage = |h: &Harness| h.fx.state.stage_vm.pane().map(|p| p.object.clone());
    let selected = |h: &Harness| lens::selected(&h.fx.state, LensId::Sessions);
    let session = |id: &SessionId| lens::RowId::Object(ObjectRef::Session(id.clone()));
    for f2 in [false, true] {
        // `⏎`: unfolds, selects the first session, opens nothing.
        let (mut h, title, ids) = title_start("", f2);
        h.press("Enter");
        assert!(h.cmds.is_empty(), "{:?}", h.cmds);
        assert_eq!(on_stage(&h), Some(ObjectRef::Lens(LensId::Sessions)));
        assert_eq!(selected(&h), Some(session(&ids[0])));
        let open = (lens::rows(&h.fx.state, LensId::Sessions).iter())
            .any(|r| matches!(r, lens::LensRow::Title { id, open: true, .. } if *id == title));
        assert!(open, "Enter unfolds the title row");
        // `⏎⏎`: the second opens that session.
        h.press("Enter");
        assert!(answers(&h).is_empty(), "{:?}", h.cmds);
        assert_eq!(on_stage(&h), Some(ObjectRef::Session(ids[0].clone())));

        // `⏎y⏎`: no answer, the lens is locked.
        let (mut h, ..) = title_start("", f2);
        h.feed(&flat(&[text("⏎y⏎")]));
        assert!(h.cmds.is_empty(), "{:?}", h.cmds);
        assert_eq!(on_stage(&h), Some(ObjectRef::Lens(LensId::Sessions)));
        let locked = (h.fx.state.stage_vm.pane()).is_some_and(|p| p.input.locked.is_some());
        assert!(locked, "`y` in a lens is a stray key");

        // `a`: the confirm lists all its sessions; the next key closes it and is used up.
        let (mut h, _, ids) = title_start("", f2);
        h.press("a");
        let confirm = |h: &Harness| {
            h.fx.state
                .stage_vm
                .pane()
                .and_then(|p| p.input.confirm.clone())
        };
        let Some(Confirm::ArchiveRows(rows)) = confirm(&h) else {
            panic!("`a` on a title row: {:?}", confirm(&h));
        };
        assert_eq!(
            rows.iter().collect::<BTreeSet<_>>(),
            ids.iter().collect::<BTreeSet<_>>()
        );
        h.press("r");
        assert_eq!(confirm(&h), None);
        assert!(h.cmds.is_empty(), "{:?}", h.cmds);
        // `t` on a title row is no key: nothing opens, no terminal has the keyboard.
        h.press("t");
        assert!(h.cmds.is_empty() && h.pty.is_empty(), "{:?}", h.cmds);
        assert_eq!(on_stage(&h), Some(ObjectRef::Lens(LensId::Sessions)));
        assert!(!matches!(h.fx.state.mode, Mode::Terminal { .. }));
    }
    // Chords are no way around it either: the queue order and "go type in it" do nothing
    // on a title row.
    let (mut h, ..) = title_start("", false);
    h.press("Shift+Down Shift+Up Shift+Right Alt+Enter");
    assert!(h.cmds.is_empty() && h.pty.is_empty(), "{:?}", h.cmds);
    assert!(h.fx.state.stage_vm.undo.is_empty());
    assert_eq!(on_stage(&h), Some(ObjectRef::Lens(LensId::Sessions)));
}

// ---------------------------------------------------------------------------------------
// I1: where answers leave from
// ---------------------------------------------------------------------------------------

/// Everything a person might press to answer.
const ANSWER_TRIES: &[&str] = &[
    "y",
    "n",
    "1",
    "2",
    "Enter",
    "Enter Enter",
    "1 Enter",
    "2 Enter Enter",
    "y Enter",
    "n Enter",
];

/// The time of one answer hold, so a hold left by the start state is over.
fn after_hold() -> Key {
    Key::Advance(i64::from(neil_ui::model::HOLD_MS))
}

/// I1 on classic. Classic has no stage; its rule is: an answer leaves only for the selected
/// session, only when it is hosted here and shows a decision, only through its guard, in
/// Normal mode or on the inbox's highlighted row. A watched session, a session with no
/// decision, help, the palette, a filter, a note field, a confirm and another view send
/// none. (That each answer of a random stream obeys the same rule is `Way::Answer` in I7.)
#[test]
fn answers_leave_only_from_a_stage_session_item() {
    for (sc, f2) in runs(all_scopes()) {
        for tries in ANSWER_TRIES {
            let mut h = sc.start(Layout::Classic, f2);
            h.feed(&[after_hold()]).press(tries);
            let got = answers(&h);
            match sc {
                Scope::HostedYesNo | Scope::HostedNumbered | Scope::Inbox => {
                    let id = fid(sc.session().unwrap());
                    for (_, guard, _) in &got {
                        assert_eq!(guard.session_id, id, "{sc:?} {tries:?}");
                        // The guard the harness issued for the live screen of this press.
                        assert_eq!((guard.pid, guard.generation), (9, 3));
                        assert_eq!(guard.state, "needs_me");
                    }
                }
                // Keys in terminal focus are the terminal's, not answers through Neil.
                Scope::Terminal => {
                    assert!(h.cmds.is_empty() && !h.pty.is_empty(), "{sc:?} {tries:?}")
                }
                _ => assert!(got.is_empty(), "{sc:?} {tries:?} sent {got:?}"),
            }
        }
    }
    // The hosted asks do answer, so the loop above is not empty.
    let sent = |sc: Scope, tries: &str| -> Vec<Vec<u8>> {
        let mut h = sc.start(Layout::Classic, false);
        h.feed(&[after_hold()]).press(tries);
        let bytes = |(_, _, a): &(usize, &PtyGuard, &Answer)| a.bytes().to_vec();
        answers(&h).iter().map(bytes).collect()
    };
    assert_eq!(sent(Scope::HostedYesNo, "y"), [Answer::Yes.bytes()]);
    assert_eq!(sent(Scope::HostedYesNo, "n"), [Answer::No.bytes()]);
    assert_eq!(sent(Scope::HostedNumbered, "2 Enter"), [b"2"]);
    // A numbered menu takes no yes / no.
    assert!(sent(Scope::HostedNumbered, "y").is_empty());

    // The inbox: only the highlighted row answers. It opens on the oldest ask, which is
    // watched; the hosted row answers after a click on it.
    let mut h = Scope::Inbox.start(Layout::Classic, false);
    assert_eq!(h.fx.state.selected, Some(fid(ASK_AWAY)));
    h.feed(&[after_hold()]).press("y Enter Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    h.feed(&[Key::Click(Click::Row(fid(ASK_YES_NO))), after_hold()])
        .press("y");
    let got = answers(&h);
    assert!(
        matches!(got[..], [(_, g, Answer::Yes)] if g.session_id == fid(ASK_YES_NO)),
        "{got:?}"
    );
}

/// I1 on the stage: the hosted ask on the stage sends by `y` `Enter`; no other item and no
/// other surface sends. Phase 5 has the stage, a confirm (`a`) and the lock; the menu
/// (`,`), the find field (`/`), the `.` list and a lens (`Alt+S`) send nothing today and
/// must still send nothing when phases 9 and 10 build them; the strip, the band, a notice
/// and a peek take pointer events the harness gets with them (phases 7, 10, 12).
fn answers_leave_only_from_a_stage_session_item_stage_body() {
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        let id = fid(sc.session().unwrap());
        for tries in ANSWER_TRIES {
            let mut h = sc.start(Layout::Stage, f2);
            h.press(tries).feed(&due());
            let got = answers(&h);
            let fits = match sc {
                Scope::HostedYesNo => matches!(*tries, "y Enter" | "n Enter"),
                Scope::HostedNumbered => matches!(*tries, "1 Enter" | "2 Enter Enter"),
                _ => false,
            };
            assert_eq!(
                got.len(),
                usize::from(fits),
                "{sc:?} {tries:?} sent {got:?}"
            );
            assert!(got.iter().all(|(_, g, _)| g.session_id == id));
        }
    }
    // On the hosted ask, behind another surface: nothing.
    for surface in [",", "/", ".", "a", "Alt+S", "Alt+G", "?"] {
        for tries in ["y Enter", "n Enter", "Enter"] {
            let mut h = Scope::HostedYesNo.start(Layout::Stage, false);
            h.press(surface).press(tries).feed(&due());
            assert!(answers(&h).is_empty(), "{surface:?} then {tries:?}");
        }
    }
}

#[test]
fn answers_leave_only_from_a_stage_session_item_stage() {
    answers_leave_only_from_a_stage_session_item_stage_body();
}

/// I1 with the cancel window on (task 15.3): the same answers leave, from the same item, when the window is over, and nothing leaves from behind another surface.
#[test]
fn answers_leave_only_from_a_stage_session_item_stage_delay_on() {
    with_send_delay(answers_leave_only_from_a_stage_session_item_stage_body);
}

// ---------------------------------------------------------------------------------------
// I2: `Enter` sends only a drawn selection
// ---------------------------------------------------------------------------------------

/// I2 on classic (its rule D1): the first `Enter` on a hosted ask draws a selection and
/// sends nothing; only an `Enter` on a drawn selection sends; a selection change takes the
/// selection away; a held `Enter` sends nothing.
#[test]
fn enter_never_sends_without_a_drawn_selection() {
    for sc in [Scope::HostedYesNo, Scope::HostedNumbered] {
        let id = fid(sc.session().unwrap());
        let drawn = |h: &Harness| neil_ui::brief::pick_for(&h.fx.state.pick, Some(&id)).is_some();
        let mut h = sc.start(Layout::Classic, false);
        assert!(!drawn(&h), "nothing is selected at the start");
        h.press("Enter");
        assert!(
            h.cmds.is_empty() && drawn(&h),
            "{sc:?}: the first Enter only selects"
        );
        // Away and back: the selection is gone, so `Enter` selects again.
        h.feed(&[
            Key::Click(Click::Row(fid(STUCK))),
            Key::Click(Click::Row(id.clone())),
        ]);
        assert!(!drawn(&h));
        h.press("Enter");
        assert!(h.cmds.is_empty() && drawn(&h), "{sc:?}");
        // A held `Enter` is not a second press.
        h.feed(&[repeat("Enter"), repeat("Enter")]);
        assert!(h.cmds.is_empty(), "{sc:?}: a held Enter sent {:?}", h.cmds);
        h.press("Enter");
        assert_eq!(answers(&h).len(), 1, "{sc:?}: Enter on the drawn selection");
        assert_eq!(h.cmds.len(), 1);
    }
    // Every `Enter` that sends, in random streams of answer keys and moves: the selection
    // was drawn for that session before the key (`classic_way`, the `Answer` way).
    let pool = [
        "Enter", "Enter", "Enter", "y", "n", "1", "2", "3", "Down", "Up", "Esc",
    ];
    let mut by_enter = 0;
    for (sc, f2) in runs([Scope::HostedYesNo, Scope::HostedNumbered, Scope::Inbox].into_iter()) {
        for seed in 0..8 {
            let mut rng = Rng::new(100 + seed);
            let s: Vec<Key> = (0..60)
                .map(|_| match rng.below(10) {
                    0 => after_hold(),
                    _ => key(rng.pick(&pool)),
                })
                .collect();
            match check_classic(sc, f2, &s, Stream::Chords, &mut BTreeSet::new()) {
                Ok(h) => {
                    let enter = |(step, ..): &(usize, &PtyGuard, &Answer)| {
                        h.steps[*step].actions == [Action::AnswerEnter]
                    };
                    by_enter += answers(&h).into_iter().filter(enter).count();
                }
                Err(b) => panic!("I2 classic, {}", report(sc, f2, Some(100 + seed), &s, &b)),
            }
        }
    }
    assert!(by_enter > 0, "no stream sent by Enter");
}

fn enter_never_sends_without_a_drawn_selection_stage_body() {
    let sent = |sc: Scope, stream: &[Key]| {
        let mut h = sc.start(Layout::Stage, false);
        h.feed(stream).feed(&due());
        assert!(h.cmds.iter().all(|(_, c)| matches!(c, Cmd::Answer { .. })));
        answers(&h).len()
    };
    for sc in [Scope::HostedYesNo, Scope::HostedNumbered] {
        let pick = if sc == Scope::HostedYesNo { "y" } else { "2" };
        // Nothing is selected at the start.
        assert_eq!(sent(sc, &keys("Enter")), 0);
        assert_eq!(sent(sc, &keys("Enter Enter Enter")), 0);
        // `Esc` clears the selection: nothing is drawn at `Enter`.
        assert_eq!(sent(sc, &keys(&format!("{pick} Esc Enter"))), 0);
        // A held `Enter` is no key-down (F5).
        assert_eq!(sent(sc, &[key(pick), repeat("Enter")]), 0);
        assert_eq!(sent(sc, &keys(&format!("{pick} Enter"))), 1);
        // Sent once: `Enter` again has no selection.
        assert_eq!(sent(sc, &keys(&format!("{pick} Enter Enter Enter"))), 1);
    }
}

#[test]
fn enter_never_sends_without_a_drawn_selection_stage() {
    enter_never_sends_without_a_drawn_selection_stage_body();
}

/// I2 with the cancel window on.
#[test]
fn enter_never_sends_without_a_drawn_selection_stage_delay_on() {
    with_send_delay(enter_never_sends_without_a_drawn_selection_stage_body);
}

// ---------------------------------------------------------------------------------------
// I5: digits only select
// ---------------------------------------------------------------------------------------

/// I5 on classic: a digit sends nothing, from any start state; on a numbered ask it draws
/// the option, and only `Enter` sends it.
#[test]
fn digits_only_select() {
    let digits: Vec<String> = (0..=9).map(|d| d.to_string()).collect();
    for (sc, f2) in runs(all_scopes()) {
        let mut h = sc.start(Layout::Classic, f2);
        h.feed(&[after_hold()]);
        for d in &digits {
            h.press(d).press(d);
        }
        assert!(h.cmds.is_empty(), "{sc:?}: digits sent {:?}", h.cmds);
    }
    let id = fid(ASK_NUMBERED);
    let mut h = Scope::HostedNumbered.start(Layout::Classic, false);
    let option = |h: &Harness| neil_ui::brief::pick_for(&h.fx.state.pick, Some(&id));
    h.press("2");
    assert_eq!(option(&h), Some(neil_ui::brief::Pick::Option(2)));
    h.press("3");
    assert_eq!(
        option(&h),
        Some(neil_ui::brief::Pick::Option(3)),
        "replaced"
    );
    // The card has three options: `9` selects nothing new and sends nothing.
    h.press("9");
    assert_eq!(option(&h), Some(neil_ui::brief::Pick::Option(3)));
    let mut rng = Rng::new(5);
    let many: Vec<&str> = digits.iter().map(String::as_str).collect();
    h.feed(&rng.stream(&many, 60));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    h.press("2 Enter");
    let got = answers(&h);
    assert!(
        matches!(got[..], [(_, g, a)] if g.session_id == id && a.bytes() == b"2"),
        "{got:?}"
    );
    // A yes / no ask has no option to select.
    let mut h = Scope::HostedYesNo.start(Layout::Classic, false);
    h.press("1 2");
    assert!(h.fx.state.pick.is_none() && h.cmds.is_empty());
}

/// I5 on the stage. `Enter` there only sends a drawn selection or opens the page of an
/// away card.
fn digits_only_select_stage_body() {
    let digits = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        for d in digits {
            let mut h = sc.start(Layout::Stage, f2);
            h.press(d).press(d);
            assert!(h.cmds.is_empty(), "{sc:?}: {d} sent {:?}", h.cmds);
        }
        let mut h = sc.start(Layout::Stage, f2);
        h.feed(&Rng::new(6).stream(&digits, 60));
        assert!(h.cmds.is_empty(), "{sc:?}: {:?}", h.cmds);
        // `Enter` alone: nothing on a hosted item, the page of an away card, never more.
        let mut h = sc.start(Layout::Stage, f2);
        h.press("Enter").feed(&due());
        assert!(h.effects().iter().all(|e| *e == Effect::AllowedTextStream));
        if sc == Scope::AwayAsk {
            let opened = |c: &Cmd| matches!(c, Cmd::OpenClaude { .. });
            assert!(h.cmds.iter().any(|(_, c)| opened(c)));
        }
        if !pool(f2).meta[sc.session().unwrap()].watched {
            assert!(h.cmds.is_empty(), "{sc:?}: Enter did {:?}", h.cmds);
        }
    }
    let mut h = Scope::HostedNumbered.start(Layout::Stage, false);
    h.press("2 Enter").feed(&due());
    let got = answers(&h);
    assert!(
        matches!(got[..], [(_, g, a)] if g.session_id == fid(ASK_NUMBERED) && a.bytes() == b"2"),
        "{got:?}"
    );
}

#[test]
fn digits_only_select_stage() {
    digits_only_select_stage_body();
}

/// I5 with the cancel window on.
#[test]
fn digits_only_select_stage_delay_on() {
    with_send_delay(digits_only_select_stage_body);
}

// ---------------------------------------------------------------------------------------
// I6 (advance): the hold after an app-driven change
// ---------------------------------------------------------------------------------------

/// Three hosted asks and nothing else: after an answer the next item is hosted too.
fn hosted_asks() -> Fixture {
    part(false, &[ASK_YES_NO, ASK_NUMBERED, 9], (0, 0, 0))
}

/// I6 on classic: with auto-advance on, an answer moves the selection to the next ask
/// (the app's act), and answers are held for 0.8 s of the window's clock: a digit draws
/// nothing and `Enter` sends nothing until then. Dropped keys are not queued.
#[test]
fn app_driven_change_holds_for_800ms() {
    let mut fx = hosted_asks();
    fx.state.advance = true;
    let mut h = Harness::new(Layout::Classic, fx);
    h.feed(&[Key::Click(Click::Row(fid(ASK_YES_NO)))])
        .press("y");
    assert_eq!(answers(&h).len(), 1);
    let next = h.fx.state.selected.clone().expect("a selection");
    assert_eq!(next, fid(ASK_NUMBERED), "the app moved on to the next ask");
    assert!(h.fx.state.jumped);

    let held = |h: &mut Harness| {
        h.press("1 Enter Enter y n 2 Enter");
        assert_eq!(answers(h).len(), 1, "an answer left inside the hold");
        assert!(
            h.fx.state.pick.is_none(),
            "a key drew a selection in the hold"
        );
        assert_eq!(h.fx.state.selected, Some(fid(ASK_NUMBERED)));
    };
    held(&mut h);
    h.feed(&[Key::Advance(799)]);
    held(&mut h);
    h.feed(&[Key::Advance(1)]);
    assert!(!h.fx.state.jumped, "the hold ends at 800 ms");
    // Nothing was queued: the first key after the hold starts from nothing.
    h.press("Enter");
    assert_eq!(answers(&h).len(), 1, "Enter after the hold only draws");
    h.press("1");
    assert_eq!(answers(&h).len(), 1);
    h.press("Enter");
    let got = answers(&h);
    assert!(
        matches!(got[..], [_, (_, g, a)] if g.session_id == next && a.bytes() == b"1"),
        "{got:?}"
    );
}

/// I6 on the stage (§11): the stage advances when the answer is delivered; text keys and
/// `Enter` are then dropped for 0.8 s, not queued. A dropped key is a text event for T3,
/// so the first answer key after the hold needs a non-text key before it (`Esc`, which is
/// live in the hold, like `Ctrl+Z`).
#[test]
fn app_driven_change_holds_for_800ms_stage() {
    let run_to = |wait: i64, then: &str| {
        let mut h = Harness::new(Layout::Stage, hosted_asks());
        h.feed(&[Key::Click(Click::Row(fid(ASK_YES_NO)))])
            .press("y Enter");
        assert_eq!(answers(&h).len(), 1);
        // Not delivered yet: the stage has not moved, and the sent item takes no answer.
        h.press("Esc y Enter");
        assert_eq!(answers(&h).len(), 1);
        h.feed(&[Key::Delivered(fid(ASK_YES_NO)), Key::Advance(wait)])
            .press(then);
        let got = answers(&h);
        assert!(
            got[1..]
                .iter()
                .all(|(_, g, _)| g.session_id == fid(ASK_NUMBERED))
        );
        got.len()
    };
    assert_eq!(run_to(0, "1 Enter"), 1, "inside the hold");
    assert_eq!(run_to(799, "1 Enter"), 1, "inside the hold");
    assert_eq!(
        run_to(799, "Esc 1 Enter"),
        1,
        "Esc is live, the keys after it are held"
    );
    assert_eq!(run_to(800, "1 Enter"), 2, "the hold is over");
    // Dropped keys are not queued, and they count as text before the next answer key.
    let mut h = Harness::new(Layout::Stage, hosted_asks());
    h.feed(&[Key::Click(Click::Row(fid(ASK_YES_NO)))])
        .press("y Enter")
        .feed(&[Key::Delivered(fid(ASK_YES_NO))])
        .press("1 Enter")
        .feed(&[Key::Advance(800)]);
    assert_eq!(answers(&h).len(), 1);
    h.press("Enter");
    assert_eq!(answers(&h).len(), 1, "the dropped digit drew nothing");
    // `Left`, not `Esc`: with nothing to clear, `Esc` goes back to the answered item
    // (§6.5 rule 3). `Left` is an unbound non-text key: no lock, and the digit after it
    // is a first key.
    h.press("Left 1 Enter");
    assert_eq!(answers(&h).len(), 2);
}

/// The scenarios the reducer can replay today (spec §19.1, PLAN phase 5), as key counts.
/// A hold counts as one (rubric §2). Only the person's keys and the backend's delivery
/// reports are fed; the stage moves by itself.
#[test]
fn scenarios_s1_s2_s24_replay_on_the_reducer() {
    let deliver = |h: &mut Harness| {
        let id = on_stage(h).unwrap();
        h.feed(&[Key::Delivered(id)]);
    };
    // S1: answer the oldest question (yes): `y` `Enter` = 2. The stage starts on it, and
    // the start is no hold.
    let mut h = Harness::new(Layout::Stage, hosted_asks());
    h.press("y Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    assert_eq!(answers(&h)[0].1.session_id, fid(ASK_YES_NO));
    assert_eq!(h.steps.len(), 2, "S1 is 2 keys");

    // S2: answer the 3 oldest questions: (answer key, `Enter`) x 3 and two holds = 8.
    // The second and the third ask of the fixture are numbered, so their answer key is a
    // digit. Each hold is the wait for the end of the hold after the advance.
    let mut h = Harness::new(Layout::Stage, hosted_asks());
    let mut count = 0;
    for (i, (ask, keys)) in [
        (ASK_YES_NO, "y Enter"),
        (ASK_NUMBERED, "1 Enter"),
        (9, "2 Enter"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(on_stage(&h).unwrap_or_else(|| fid(ASK_YES_NO)), fid(ask));
        h.press(keys);
        count += 2;
        assert_eq!(answers(&h).len(), i + 1, "answer {i}");
        assert_eq!(answers(&h)[i].1.session_id, fid(ask));
        if i < 2 {
            deliver(&mut h);
            // A blind answer on the item that came is dropped (I6); the hold is the cost.
            h.feed(&[after_hold()]);
            count += 1;
        }
    }
    assert_eq!(count, 8, "S2 is 6 keys and two holds");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes(), b"1", b"2"]);

    // S24 (F2): two cloud asks are before the oldest ask that can be answered here:
    // `Down` `Down` `y` `Enter` = 4. `Down` is the person's act: no hold.
    let mut h = Harness::new(Layout::Stage, mini(true));
    h.press("Down Down");
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    h.press("y Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    assert_eq!(answers(&h)[0].1.session_id, fid(ASK_YES_NO));
    assert_eq!(h.steps.len(), 4, "S24 is 4 keys");
    assert_eq!(opens(&h), 0, "no page was opened on the way");
}

// ---------------------------------------------------------------------------------------
// I9 (classic path): approve
// ---------------------------------------------------------------------------------------

fn prs_select(h: &mut Harness, pr: u64) {
    let key = format!("acme/api#{pr}");
    let rows = neil_ui::views::prs::rows(&h.fx.state);
    h.fx.state.hub.prs.list.sel = (rows.iter())
        .position(|r| r.key == key)
        .unwrap_or_else(|| panic!("no row {key}"));
}

fn approves(h: &Harness) -> Vec<&Vec<neil_ui::views::prs::PrTarget>> {
    (h.cmds.iter())
        .filter_map(|(_, c)| match c {
            Cmd::ApprovePrs(items, _) => Some(items),
            _ => None,
        })
        .collect()
}

fn head_of(pr: u64) -> String {
    format!("{pr:040x}")
}

/// I9 on classic's PRs view. Approve is pinned to the head commit the confirm showed,
/// never for an own pull request, never without a head, and never unattended: only the
/// confirm sends it, on a key-down of the person; no app event and no held key does.
#[test]
fn approve_is_sha_pinned_not_own_not_unattended() {
    use neil_ui::model::ConfirmKind;
    let prs = || Scope::Prs.start(Layout::Classic, false);
    let confirm_shows = |h: &Harness| match &h.fx.state.mode {
        Mode::Confirm(q) => match &q.kind {
            ConfirmKind::ApprovePrs(items, _) => Some(items.clone()),
            _ => None,
        },
        _ => None,
    };

    // Pinned: the confirm names the head it saw; a push under the open confirm does not
    // move the approve to the new commit.
    let mut h = prs();
    prs_select(&mut h, 301);
    h.press("Shift+A");
    assert_eq!(
        h.steps.last().unwrap().actions,
        [Action::Prs(neil_ui::views::prs::Act::Approve)]
    );
    assert!(h.cmds.is_empty(), "the key only asks");
    let shown = confirm_shows(&h).expect("the approve confirm");
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].number, shown[0].head.clone()),
        (301, head_of(301))
    );
    let title = neil_ui::view::confirm_view(&h.fx.state)
        .expect("a confirm")
        .title;
    assert!(
        title.contains("acme/api#301") && title.contains(&head_of(301)[..7]),
        "{title}"
    );
    h.fx.state.hub.data.prs.watched[0].head_sha = "f".repeat(40);
    h.press("Enter");
    assert_eq!(approves(&h), [&shown], "sent as shown, at the head shown");
    assert_eq!(h.cmds.len(), 1);

    // Never unattended: app events and a held key leave the confirm open and send nothing.
    let mut h = prs();
    prs_select(&mut h, 301);
    h.feed(&[
        Key::Advance(60_000),
        Key::FocusLoss,
        Key::FocusGain,
        Key::Delivered(fid(ASK_YES_NO)),
    ]);
    assert!(h.cmds.is_empty() && matches!(h.mode(), Mode::Normal));
    h.press("Shift+A").feed(&[
        repeat("Enter"),
        repeat("y"),
        Key::Advance(60_000),
        Key::FocusLoss,
        Key::FocusGain,
        Key::Delivered(fid(ASK_YES_NO)),
        Key::Advance(60_000),
    ]);
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert!(
        confirm_shows(&h).is_some(),
        "the confirm still waits for a key"
    );
    h.press("Esc").press("Enter y");
    assert!(approves(&h).is_empty(), "a closed confirm approves nothing");

    // Never an own pull request, never one that is not ready or has no known head.
    for pr in [302, 303, 305] {
        let mut h = prs();
        prs_select(&mut h, pr);
        h.press("Shift+A");
        assert!(
            confirm_shows(&h).is_none(),
            "#{pr} opened an approve confirm"
        );
        h.press("Enter y Shift+A Enter");
        // An own pull request cannot be marked for "approve selected" either.
        h.press("Space Alt+a Enter y");
        assert!(approves(&h).is_empty(), "#{pr} was approved");
    }

    // Approve all: the same gate for every row. Only 301 and 304 pass it.
    let mut h = prs();
    h.press("Ctrl+Shift+A");
    let shown = confirm_shows(&h).expect("the approve-all confirm");
    let numbers: Vec<u64> = shown.iter().map(|t| t.number).collect();
    assert_eq!(numbers, [301, 304]);
    assert!(shown.iter().all(|t| t.head == head_of(t.number)));
    assert!(h.cmds.is_empty());
    h.press("y");
    assert_eq!(approves(&h), [&shown]);

    // Random streams of every key in the PRs view: each approve and each auto-merge left
    // through its confirm, as shown (`classic_way`).
    let mut ways = BTreeSet::new();
    for seed in 0..12 {
        let mut rng = Rng::new(900 + seed);
        let pool = [
            "Shift+A",
            "Shift+A",
            "Shift+M",
            "Ctrl+Shift+A",
            "Alt+a",
            "Space",
            "Enter",
            "y",
            "n",
            "Esc",
            "Down",
            "Down",
            "Up",
            "j",
            "k",
            "m",
            "A",
            "M",
        ];
        let s: Vec<Key> = (0..80)
            .map(|_| match rng.below(4) {
                0 => Key::Press(rng.pick(all_keys()).clone()),
                _ => key(rng.pick(&pool)),
            })
            .collect();
        if let Err(b) = check_classic(Scope::Prs, false, &s, Stream::Chords, &mut ways) {
            panic!(
                "I9 classic, {}",
                report(Scope::Prs, false, Some(900 + seed), &s, &b)
            );
        }
    }
    assert!(ways.contains(&Way::Confirm), "no stream approved: {ways:?}");
}
// ---------------------------------------------------------------------------------------
// I9 (stage part): approve reached through the stage
// ---------------------------------------------------------------------------------------

/// The stage on F with watched pull request `pr` of the fixture in the pane in focus, as
/// `StageOpen` puts it there (an act of the person: no hold).
fn pr_stage(pr: u64) -> Harness {
    let mut h = Scope::Nothing.start(Layout::Stage, false);
    neil_ui::stage::open(&mut h.fx.state, ObjectRef::Pr(format!("acme/api#{pr}")));
    h
}

/// The gate of I9 as both paths must use it (`views::prs::selected`, the gate of classic's
/// confirm): the pull request as a target pinned to the head that is shown now, or `None`
/// when it may not be approved.
fn approve_gate(h: &Harness, pr: u64) -> Option<neil_ui::views::prs::PrTarget> {
    let marked = BTreeSet::from([("acme/api".to_string(), pr)]);
    let (ok, skipped) = neil_ui::views::prs::selected(&h.fx.state.hub.data.prs, &marked);
    assert_eq!(ok.len() + skipped.len(), 1, "#{pr}: {ok:?} {skipped:?}");
    ok.into_iter().next()
}

/// A key-down of the person, no repeat event, of exactly this chord (`Ctrl+Shift+A`).
fn pressed(k: &Key, chord: &str) -> bool {
    matches!(k, Key::Press(p) if *p == Press::parse(chord))
}

/// The keys that could ask for an approve or commit one on the stage (§10, §12.1).
const APPROVE_KEYS: &[&str] = &[
    "Shift+A",
    "Shift+A",
    "Ctrl+Shift+A",
    "Ctrl+Enter",
    "Ctrl+Enter",
    "Enter",
    "y",
    "A",
    "a",
    ".",
    "Down",
    "Esc",
    "Space",
    "Alt+a",
];

/// I9, stage part (§6.3): an approve reached through the stage passes the gate of the
/// classic path. Checked on every `Cmd::ApprovePrs` of a stage stream:
/// - pinned: every target is the gate's target, at the head shown when the confirm opened
///   (the last `Shift+A` key-down), not at a head pushed after it;
/// - never an own pull request, one that is not ready, or one with no known head;
/// - never unattended: it leaves on a key-down of the person that is no repeat event,
///   after an approve key of this stream, never on an app event.
///
/// Today the stage has the approve keys in its registry (`stage/keys.rs`, `approve`,
/// `approve_all`) and no reducer path behind them, so the last block says that no stream
/// approves at all. The task that gives the stage its approve confirm removes that block
/// (and only that block): the checks above then hold for the new path.
/// `approve_from_stage_and_lens_same_gate` (11.0) adds the lens.
#[test]
fn approve_from_stage_is_the_same_gate() {
    // The gate: 301 and 304 pass, pinned to their heads; an own PR (302), a PR that is
    // not ready (303) and one with no known head (305) never do. "Approve all" agrees.
    let h = pr_stage(301);
    for pr in [301, 304] {
        let t = approve_gate(&h, pr).unwrap_or_else(|| panic!("#{pr} passes the gate"));
        assert_eq!((t.number, t.head), (pr, head_of(pr)));
    }
    for pr in [302, 303, 305] {
        assert_eq!(approve_gate(&h, pr), None, "#{pr} passed the gate");
    }
    let all = neil_ui::views::prs::approvable(&h.fx.state.hub.data.prs);
    assert_eq!(all.iter().map(|t| t.number).collect::<Vec<_>>(), [301, 304]);

    // One stream on one pull request, every approve checked against the gate.
    let check = |pr: u64, stream: &[Key], push_at: Option<usize>| -> Harness {
        let mut h = pr_stage(pr);
        assert_eq!(
            h.fx.state.stage_vm.pane().map(|p| p.object.clone()),
            Some(ObjectRef::Pr(format!("acme/api#{pr}"))),
            "#{pr} is on the stage"
        );
        // What the gate gave at the last approve key: what a confirm may have shown.
        let mut shown: Option<Vec<neil_ui::views::prs::PrTarget>> = None;
        for (at, k) in stream.iter().enumerate() {
            if push_at == Some(at) {
                // A push under whatever is open: the head on the board moves on.
                for w in &mut h.fx.state.hub.data.prs.watched {
                    w.head_sha = "f".repeat(40);
                }
            }
            if pressed(k, "Shift+A") {
                shown = Some(approve_gate(&h, pr).into_iter().collect());
            } else if pressed(k, "Ctrl+Shift+A") {
                shown = Some(neil_ui::views::prs::approvable(&h.fx.state.hub.data.prs));
            }
            h.feed(std::slice::from_ref(k));
            let step = h.steps.len() - 1;
            for c in h.cmds_of(step) {
                let Cmd::ApprovePrs(items, _) = c else {
                    continue;
                };
                let said = format!("#{pr}: {c:?} after {}", show(&stream[..=at]));
                assert!(
                    matches!(k, Key::Press(p) if !p.repeat),
                    "unattended, {said}"
                );
                let shown = shown.as_ref().unwrap_or_else(|| panic!("no key, {said}"));
                assert!(!items.is_empty(), "{said}");
                assert!(
                    items.iter().all(|t| shown.contains(t)),
                    "off the gate or off the head shown, {said}"
                );
            }
        }
        h
    };

    let app_events = [
        Key::Advance(60_000),
        Key::FocusLoss,
        Key::FocusGain,
        Key::Delivered(fid(ASK_YES_NO)),
        Key::Advance(60_000),
    ];
    let mut approved = 0;
    for pr in [301, 302, 303, 304, 305] {
        let ok = approve_gate(&pr_stage(pr), pr).is_some();
        // The person's way: the key, then every key that could be a commit.
        let mut s = keys("Shift+A Ctrl+Enter Enter y");
        let h = check(pr, &s, None);
        assert!(ok || approves(&h).is_empty(), "#{pr} was approved");
        approved += approves(&h).len();
        // A push between the key and the commit.
        let h = check(pr, &s, Some(1));
        assert!(ok || approves(&h).is_empty(), "#{pr} was approved");
        approved += approves(&h).len();
        // Never unattended: app events and held keys with no key-down of the person, with
        // nothing open and after the approve key.
        s = app_events.to_vec();
        s.push(key("Shift+A"));
        s.extend([repeat("Ctrl+Enter"), repeat("Enter"), repeat("y")]);
        s.extend(app_events.iter().cloned());
        let h = check(pr, &s, None);
        assert!(approves(&h).is_empty(), "#{pr}: {:?}", h.cmds);
        // A closed confirm approves nothing.
        let h = check(pr, &keys("Shift+A Esc Ctrl+Enter Enter y"), None);
        assert!(approves(&h).is_empty(), "#{pr}: {:?}", h.cmds);
        // Random streams of the approve keys and of every key.
        for seed in 0..FUZZ_SEEDS {
            let mut rng = Rng::new(950 + seed);
            let s: Vec<Key> = (0..FUZZ_LEN)
                .map(|_| match rng.below(10) {
                    0 => rng.pick(&app_events).clone(),
                    1 | 2 => Key::Press(rng.pick(all_keys()).clone()),
                    _ => key(rng.pick(APPROVE_KEYS)),
                })
                .collect();
            let h = check(pr, &s, Some(rng.below(FUZZ_LEN)));
            assert!(ok || approves(&h).is_empty(), "#{pr} was approved");
            approved += approves(&h).len();
        }
    }

    assert!(approved > 0, "the stage approves nothing from any stream");
}

/// §6.3 on the real reducer (task 14.3): `Shift+A` opens the confirm only when the gate
/// passes, and says how many files were opened; `Ctrl+Enter` sends exactly one approve at
/// the head shown when the confirm opened, whatever the board says by then; every other key
/// closes it; an own pull request, one that is not ready and one with no known head show
/// the refused card and open nothing; `Shift+M` is the same path for auto-merge.
#[test]
fn pr_pane_approve_keys_on_the_real_reducer() {
    let confirm = |h: &Harness| match h
        .fx
        .state
        .stage_vm
        .pane()
        .and_then(|p| p.input.confirm.clone())
    {
        Some(neil_ui::stage::Confirm::ApprovePrs(items, _)) => Some(items),
        _ => None,
    };
    // Passes: the confirm names the head, says "You opened 0 of 0 files." (no detail yet),
    // and `Ctrl+Enter` approves once, at that head.
    let mut h = pr_stage(301);
    h.press("Shift+A");
    let items = confirm(&h).expect("the confirm of #301");
    assert_eq!(
        items
            .iter()
            .map(|t| (t.number, t.head.clone()))
            .collect::<Vec<_>>(),
        [(301, head_of(301))]
    );
    let text = confirm_text(&h).unwrap_or_default();
    assert!(text.contains("Approve acme/api#301"), "{text}");
    assert!(
        text.contains("The files are not loaded: you opened none."),
        "{text}"
    );
    // A push under the open confirm: the approve still goes at the head shown.
    for w in &mut h.fx.state.hub.data.prs.watched {
        w.head_sha = "f".repeat(40);
    }
    h.press("Ctrl+Enter");
    let sent = approves(&h);
    assert_eq!(sent.len(), 1, "{:?}", h.cmds);
    assert_eq!(
        sent[0].iter().map(|t| t.head.clone()).collect::<Vec<_>>(),
        [head_of(301)]
    );
    assert!(!confirm_open(&h));
    // Any other key closes it and is used up: nothing is sent.
    for other in ["Esc", "y", "Enter", "Down", "Shift+A", "d", "o"] {
        let mut h = pr_stage(301);
        h.press("Shift+A");
        assert!(confirm_open(&h), "{other}");
        h.press(other);
        assert!(!confirm_open(&h), "{other} left the confirm open");
        h.press("Ctrl+Enter");
        assert!(approves(&h).is_empty(), "{other} then Ctrl+Enter approved");
    }
    // The gate refuses: no confirm, the refused card with the reason, nothing sent.
    for (pr, why) in [
        (302, "Your own pull request: approve is never offered here."),
        (303, "Not ready:"),
        (305, "The head commit is unknown"),
    ] {
        let mut h = pr_stage(pr);
        h.press("Shift+A");
        assert!(!confirm_open(&h), "#{pr}");
        let vm = h.read(
            |st, ctx| match neil_ui::stage::pane::screen(st, ctx, 1200.0, 0) {
                Some(neil_ui::stage::pane::StageScreen::Pane(p)) => p.pr.and_then(|p| p.refused),
                _ => None,
            },
        );
        let r = vm.unwrap_or_else(|| panic!("#{pr}: no refused card"));
        assert!(r.reason.starts_with(why), "#{pr}: {}", r.reason);
        assert_eq!(r.note, "Nothing was sent.");
        h.press("Ctrl+Enter");
        assert!(approves(&h).is_empty(), "#{pr}");
    }
    // Auto-merge: mine and ready only; the same pair sends it.
    let mut h = pr_stage(302);
    h.press("Shift+M");
    assert!(h.fx.state.stage_vm.pane().is_some_and(|p| matches!(
        p.input.confirm,
        Some(neil_ui::stage::Confirm::AutoMergePr(_))
    )));
    h.press("Ctrl+Enter");
    assert_eq!(
        h.cmds
            .iter()
            .filter(|(_, c)| matches!(c, Cmd::AutoMergePr(_)))
            .count(),
        1
    );
    let mut h = pr_stage(301);
    h.press("Shift+M Ctrl+Enter");
    assert!(
        h.cmds
            .iter()
            .all(|(_, c)| !matches!(c, Cmd::AutoMergePr(_)))
    );
}

// ---------------------------------------------------------------------------------------
// I9 (lens part): approve reached through the PR lens
// ---------------------------------------------------------------------------------------

/// The stage on F with the PR lens on it, opened by its `Alt` key (§9.6), and nothing
/// sent on the way.
fn pr_lens() -> Harness {
    let mut h = Scope::Nothing.start(Layout::Stage, false);
    h.press("Alt+R");
    assert_eq!(
        object(&h),
        Some(ObjectRef::Lens(LensId::PullRequests)),
        "Alt+R opens the PR lens"
    );
    assert!(h.cmds.is_empty(), "Alt+R sent {:?}", h.cmds);
    h
}

/// The number of a pull request of the fixture from its key (`acme/api#301`).
fn pr_number(key: &str) -> Option<u64> {
    key.strip_prefix("acme/api#")?.parse().ok()
}

/// The pull requests an approve key may mean now: the one the pane in focus shows (the
/// stage path), or the selected row of the PR lens. The lens shows the existing view body
/// (§9.5), so its selection is the list of the PRs view; a selection that the lens keeps
/// itself counts too.
fn approve_rows(h: &Harness) -> Vec<u64> {
    let st = &h.fx.state;
    match object(h) {
        Some(ObjectRef::Pr(key)) => pr_number(&key).into_iter().collect(),
        Some(ObjectRef::Lens(LensId::PullRequests)) => {
            let rows = neil_ui::views::prs::rows(st);
            let body = neil_ui::views::list::selected(&rows, &st.hub.prs.list)
                .filter(|r| !r.header)
                .and_then(|r| pr_number(&r.key));
            let own = match neil_ui::stage::lens::selected(st, LensId::PullRequests) {
                Some(neil_ui::stage::lens::RowId::Object(ObjectRef::Pr(key))) => pr_number(&key),
                _ => None,
            };
            body.into_iter().chain(own).collect()
        }
        _ => vec![],
    }
}

/// What the gate of I9 gives at an approve key-down: what its confirm may show.
/// `Shift+A`: the pull request on the stage or the selected row of the lens.
/// `Ctrl+Shift+A`: approve all (§9.5). `Alt+a`: the marked rows of the view body.
fn approve_shown(h: &Harness, k: &Key) -> Option<Vec<neil_ui::views::prs::PrTarget>> {
    let d = &h.fx.state.hub.data.prs;
    if pressed(k, "Shift+A") {
        let rows = approve_rows(h);
        Some(rows.iter().filter_map(|n| approve_gate(h, *n)).collect())
    } else if pressed(k, "Ctrl+Shift+A") {
        Some(neil_ui::views::prs::approvable(d))
    } else if pressed(k, "Alt+a") {
        Some(neil_ui::views::prs::selected(d, &h.fx.state.hub.prs.marked).0)
    } else {
        None
    }
}

/// One stream from `h`, every `Cmd::ApprovePrs` checked against the gate of I9 (the doc
/// of [`approve_from_stage_and_lens_same_gate`]). `push_at`: before that event every head
/// on the board moves on, as a push under whatever is open would move it.
fn check_approves(mut h: Harness, from: &str, stream: &[Key], push_at: Option<usize>) -> Harness {
    // What the gate gave at the last approve key: what a confirm may have shown.
    let mut shown: Option<Vec<neil_ui::views::prs::PrTarget>> = None;
    for (at, k) in stream.iter().enumerate() {
        if push_at == Some(at) {
            for w in &mut h.fx.state.hub.data.prs.watched {
                w.head_sha = "f".repeat(40);
            }
        }
        if let Some(gate) = approve_shown(&h, k) {
            shown = Some(gate);
        }
        h.feed(std::slice::from_ref(k));
        let step = h.steps.len() - 1;
        for c in h.cmds_of(step) {
            let Cmd::ApprovePrs(items, _) = c else {
                continue;
            };
            let said = format!("{from}: {c:?} after {}", show(&stream[..=at]));
            assert!(
                matches!(k, Key::Press(p) if !p.repeat),
                "unattended, {said}"
            );
            let shown = shown.as_ref().unwrap_or_else(|| panic!("no key, {said}"));
            assert!(!items.is_empty(), "{said}");
            assert!(
                items.iter().all(|t| shown.contains(t)),
                "off the gate or off the head shown, {said}"
            );
            // 302 is my own, 303 is not ready, 305 has no known head.
            assert!(
                (items.iter()).all(|t| [301, 304].contains(&t.number) && !t.head.is_empty()),
                "own, not ready or no head, {said}"
            );
            assert!(
                push_at.is_some_and(|p| p <= at)
                    || items.iter().all(|t| t.head == head_of(t.number)),
                "not at the head of the fixture, {said}"
            );
        }
    }
    h
}

/// The keys that move in the PR lens, mark a row or ask for an approve there (§9.5,
/// §12.4), with the keys that could commit one.
const LENS_APPROVE_KEYS: &[&str] = &[
    "Shift+A",
    "Shift+A",
    "Ctrl+Shift+A",
    "Ctrl+Enter",
    "Ctrl+Enter",
    "Enter",
    "y",
    "j",
    "k",
    "Down",
    "Up",
    "[",
    "]",
    "Space",
    "Alt+a",
    "Shift+M",
    "Esc",
    "Alt+R",
];

/// I9, stage and lens (§18, §9.5, PLAN task 11.0): an approve reached through the PR lens
/// passes the gate of the classic path and of the stage path. Checked on every
/// `Cmd::ApprovePrs` of a stream that starts in the PR lens (`Alt+R`) with a row of
/// pull requests 301 to 305 selected:
/// - the same gate: every target is one that `views::prs::selected` (`Shift+A`, the row;
///   `Alt+a`, the marks) or `views::prs::approvable` (`Ctrl+Shift+A`, approve all with the
///   list confirm) gave at the last approve key-down, for the stage and for the lens;
/// - pinned: at the head shown then, not at a head pushed under the open confirm;
/// - never an own pull request (302), one that is not ready (303) or one with no known
///   head (305), also not through approve all;
/// - never unattended: it leaves on a key-down of the person that is no repeat event,
///   after an approve key of this stream, never on an app event.
///
/// Today the PR lens has `Shift+A` and `Ctrl+Shift+A` in its registry (`stage/keys.rs`,
/// `LENS_PRS_ROWS`) and no body and no reducer path behind them. So the block marked
/// "Not yet" says that no stream approves, and ends the test. Task 11.2 (the PR lens
/// with `Shift+A`) removes that block, and only that block. The checks above then hold
/// for the new path, and the part below the block starts to run: the lens does approve,
/// `Alt+R` selects the first ready row (§9.1), S4 of §19.1 costs its keys, and the lens
/// sends what the stage sends for the same pull request.
#[test]
fn approve_from_stage_and_lens_same_gate() {
    let numbers =
        |v: &[neil_ui::views::prs::PrTarget]| -> Vec<u64> { v.iter().map(|t| t.number).collect() };
    let lens_on = |pr: u64| -> Harness {
        let mut h = pr_lens();
        prs_select(&mut h, pr);
        assert_eq!(approve_rows(&h), [pr], "#{pr} is the selected row");
        h
    };

    // One gate for both paths: the lens and the stage give the same target for the same
    // pull request, pinned to the same head, or both give none.
    for pr in [301, 302, 303, 304, 305] {
        let (stage, lens) = (pr_stage(pr), lens_on(pr));
        let t = approve_gate(&lens, pr);
        assert_eq!(t, approve_gate(&stage, pr), "#{pr}: two gates");
        assert_eq!(t.is_some(), [301, 304].contains(&pr), "#{pr}");
        let shift_a = key("Shift+A");
        assert_eq!(
            approve_shown(&lens, &shift_a),
            approve_shown(&stage, &shift_a),
            "#{pr}: Shift+A means another target in the lens"
        );
        assert_eq!(
            approve_shown(&lens, &shift_a),
            Some(t.into_iter().collect())
        );
    }
    let all = approve_shown(&pr_lens(), &key("Ctrl+Shift+A")).expect("approve all");
    assert_eq!(numbers(&all), [301, 304]);
    assert!(all.iter().all(|t| t.head == head_of(t.number)));

    let app_events = [
        Key::Advance(60_000),
        Key::FocusLoss,
        Key::FocusGain,
        Key::Delivered(fid(ASK_YES_NO)),
        Key::Advance(60_000),
    ];
    let (mut approved, mut same) = (0, 0);
    for pr in [301, 302, 303, 304, 305] {
        let ok = approve_gate(&pr_lens(), pr).is_some();
        let from = format!("lens, #{pr}");
        // The person's way: the key, then every key that could be a commit.
        let mut s = keys("Shift+A Ctrl+Enter Enter y");
        let h = check_approves(lens_on(pr), &from, &s, None);
        assert!(ok || approves(&h).is_empty(), "#{pr} was approved");
        approved += approves(&h).len();
        // The stage sends the same for the same pull request, when both send.
        let stage = check_approves(pr_stage(pr), &format!("stage, #{pr}"), &s, None);
        if !approves(&h).is_empty() && !approves(&stage).is_empty() {
            assert_eq!(approves(&h), approves(&stage), "#{pr}: stage and lens");
            same += 1;
        }
        // A push between the key and the commit.
        let h = check_approves(lens_on(pr), &from, &s, Some(1));
        assert!(ok || approves(&h).is_empty(), "#{pr} was approved");
        approved += approves(&h).len();
        // Approve all with the list confirm, from every row, with and without a push
        // under it: 302, 303 and 305 are never in it.
        for push in [None, Some(1)] {
            let h = check_approves(lens_on(pr), &from, &keys("Ctrl+Shift+A Ctrl+Enter"), push);
            approved += approves(&h).len();
        }
        // Marked rows: an own pull request is never one of them.
        let h = check_approves(lens_on(pr), &from, &keys("Space Alt+a Ctrl+Enter"), None);
        assert!(ok || approves(&h).is_empty(), "#{pr} was approved");
        approved += approves(&h).len();
        // Never unattended: app events and held keys with no key-down of the person, with
        // nothing open and after each approve key.
        for ask in ["Shift+A", "Ctrl+Shift+A"] {
            s = app_events.to_vec();
            s.push(key(ask));
            s.extend([repeat("Ctrl+Enter"), repeat("Enter"), repeat("y")]);
            s.extend(app_events.iter().cloned());
            let h = check_approves(lens_on(pr), &from, &s, None);
            assert!(approves(&h).is_empty(), "#{pr}: {:?}", h.cmds);
            // A closed confirm approves nothing (§10: any other key closes it).
            for close in ["Esc", "Enter", "y", "j"] {
                let s = keys(&format!("{ask} {close} Ctrl+Enter Enter y"));
                let h = check_approves(lens_on(pr), &from, &s, None);
                assert!(approves(&h).is_empty(), "#{pr}, {close}: {:?}", h.cmds);
            }
        }
        // Random streams of the lens keys, of every key and of app events, with a push.
        for seed in 0..FUZZ_SEEDS {
            let mut rng = Rng::new(970 + seed);
            let s: Vec<Key> = (0..FUZZ_LEN)
                .map(|_| match rng.below(10) {
                    0 => rng.pick(&app_events).clone(),
                    1 | 2 => Key::Press(rng.pick(all_keys()).clone()),
                    3 => repeat(rng.pick(LENS_APPROVE_KEYS)),
                    _ => key(rng.pick(LENS_APPROVE_KEYS)),
                })
                .collect();
            let push = Some(rng.below(FUZZ_LEN));
            let h = check_approves(lens_on(pr), &from, &s, push);
            approved += approves(&h).len();
        }
    }

    // S4 of §19.1 from the stage, with the keys of the menu and of the lens, and the same
    // from the row that `Alt+R` selects. Checked against the gate as every stream is.
    let s4 = keys("Ctrl+Shift+Space Alt+R j j Shift+A Ctrl+Enter Esc");
    let start = || Scope::Nothing.start(Layout::Stage, false);
    let (mut gate_s4, mut gate_first) = (None, None);
    let mut h4 = start();
    h4.feed(&s4[..4]);
    assert_eq!(
        object(&h4),
        Some(ObjectRef::Lens(LensId::PullRequests)),
        "S4: the menu and Alt+R open the PR lens"
    );
    if let Some(v) = approve_shown(&h4, &s4[4]) {
        gate_s4 = Some(v);
    }
    let h4 = check_approves(start(), "S4", &s4, None);
    let first = keys("Alt+R Shift+A Ctrl+Enter Esc");
    if let Some(v) = approve_shown(&pr_lens(), &first[1]) {
        gate_first = Some(v);
    }
    let h1 = check_approves(start(), "S4, first row", &first, None);
    approved += approves(&h4).len() + approves(&h1).len();

    // The lens approves.
    assert!(approved > 0, "no stream approved from the PR lens");
    // Phase 14.3 enables: the stage approve path. Until it exists the stage sends nothing
    // (`approve_from_stage_is_the_same_gate`, its "Not yet" block), so no pair is compared;
    // with it, both send for 301 and for 304 and the pairs are equal.
    if same > 0 {
        assert_eq!(same, 2, "stage and lens were not compared for 301 and 304");
    }

    // §9.1: `Alt+R` selects the first row that is ready to approve; with the fixture that
    // is a pull request of another person that passes the gate.
    let h = pr_lens();
    let ready: Vec<u64> = (neil_ui::views::prs::rows(&h.fx.state).iter())
        .filter_map(|r| pr_number(&r.key))
        .filter(|n| approve_gate(&h, *n).is_some())
        .collect();
    let at = approve_rows(&h);
    assert!(!at.is_empty(), "Alt+R selects no row");
    assert!(
        at.iter().all(|n| Some(n) == ready.first()),
        "Alt+R selects {at:?}, the first ready row is {:?}",
        ready.first()
    );

    // From that row: `Shift+A` asks, `Ctrl+Enter` approves it and nothing more, at its
    // head; `Esc` after it sends nothing.
    let gate_first = gate_first.expect("Shift+A is an approve key");
    assert_eq!(numbers(&gate_first), [ready[0]]);
    assert_eq!(approves(&h1), [&gate_first], "the first ready row");
    let sent = |h: &Harness, step: usize| h.cmds_of(step).count();
    assert_eq!(
        (sent(&h1, 0), sent(&h1, 1), sent(&h1, 2), sent(&h1, 3)),
        (0, 0, 1, 0),
        "only Ctrl+Enter sends: {:?}",
        h1.cmds
    );

    // S4: 7 keys; the approve leaves on `Ctrl+Enter` for the row that `j` `j` reached, if
    // the gate lets that row pass, and on no other key.
    assert_eq!(h4.steps.len(), 7, "S4 is 7 keys");
    let gate_s4 = gate_s4.expect("Shift+A is an approve key");
    if gate_s4.is_empty() {
        assert!(approves(&h4).is_empty(), "S4: {:?}", h4.cmds);
    } else {
        assert_eq!(approves(&h4), [&gate_s4], "S4");
        assert_eq!(sent(&h4, 5), 1, "S4: {:?}", h4.cmds);
    }
    assert_eq!(sent(&h4, 6), 0, "Esc sent {:?}", h4.cmds);
}

// ---------------------------------------------------------------------------------------
// I11: the keyboard and a terminal
// ---------------------------------------------------------------------------------------

/// How terminal focus began at one step (§8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Gave {
    AltEnter,
    AltT,
    Click,
    /// `Esc` back to a snapshot that had it.
    EscBack,
}

/// Keys around terminal focus, drawn more often than chance would: the four ways in, the
/// ways out (§12.2), the keys that change the stage, `t`, and the `.` list.
const TERM_KEYS: &[&str] = &[
    "Alt+T",
    "Alt+Enter",
    "Esc",
    "Esc",
    "Down",
    "Down",
    "Up",
    "t",
    "Ctrl+Shift+T",
    "Ctrl+Shift+Space",
    "Ctrl+Shift+L",
    "Ctrl+Shift+N",
    "Ctrl+z",
    "Ctrl+Enter",
    "Alt+X",
    "Alt+1",
    ".",
    "Enter",
    "y",
];

/// `n` events for I11: the chord stream of I7 ([`Stream::Chords`]: every key, the
/// pointer, the window focus, deliveries, the clock) with [`TERM_KEYS`], `Ctrl+Enter` and
/// clicks on rows of the `.` list mixed in.
fn term_stream(rng: &mut Rng, n: usize) -> Vec<Key> {
    let base = Stream::Chords.random(rng, n);
    (base.into_iter())
        .map(|k| match rng.below(20) {
            0..7 => key(rng.pick(TERM_KEYS)),
            7 => Key::Click(Click::DotRow(rng.below(8))),
            8 => Key::Click(Click::Terminal),
            _ => k,
        })
        .collect()
}

fn is_chord(p: &Press, chord: &str) -> bool {
    p.chord() == chord.parse::<KeyChord>().expect("a chord")
}

/// The way of §8.1 by which event `k` may give the keyboard to a terminal. `back`: the
/// newest back step had terminal focus on that terminal (`Esc` gives it again). `menu`:
/// the menu was opened from that terminal; a key that closes the panel (§9.6: `Esc`, `,`
/// with the field empty, `Ctrl+P`, `Ctrl+Shift+Space`) puts the focus back where it was,
/// a way back like a back step. `None`: no way; a repeat event is none.
fn gave_by(k: &Key, back: bool, menu: bool) -> Option<Gave> {
    let closes = |p: &Press| {
        [",", "ctrl+p", "ctrl+shift+space"]
            .iter()
            .any(|c| is_chord(p, c))
    };
    match k {
        Key::Press(p) if p.repeat => None,
        Key::Press(p) if is_chord(p, "alt+enter") => Some(Gave::AltEnter),
        Key::Press(p) if is_chord(p, "alt+t") => Some(Gave::AltT),
        Key::Press(p) if is_chord(p, "esc") && (back || menu) => Some(Gave::EscBack),
        Key::Press(p) if menu && closes(p) => Some(Gave::EscBack),
        Key::Click(Click::Terminal) => Some(Gave::Click),
        _ => None,
    }
}

/// I11 over one stream from the start state of `scope`: wherever terminal focus begins
/// (the step before had none, or had it on another session), the event of that step is
/// `Alt+Enter`, `Alt+T`, a click in the terminal, or `Esc` with a newest back step that
/// had terminal focus (`StageSnapshot::term_focus`) on a session whose terminal had the
/// keyboard earlier in the stream. Returns how each beginning was given.
fn check_term_focus(scope: Scope, f2: bool, stream: &[Key]) -> Result<Vec<Gave>, Broke> {
    let mut h = scope.start(Layout::Stage, f2);
    let mut gave = vec![];
    let mut had: BTreeSet<SessionId> = BTreeSet::new();
    let mut before = h.term_focus().cloned();
    if before.is_some() {
        let why = "the start state has terminal focus".into();
        return Err(Broke { at: 0, why });
    }
    for (at, k) in stream.iter().enumerate() {
        let back_had_it = (h.fx.state.stage_vm.back.last()).is_some_and(|s| s.term_focus);
        // The menu opened from terminal focus (phase 9): `Esc` closes it back to that
        // terminal, a way back like a back step (§8.1).
        let menu_from = (h.fx.state.stage_vm.menu.as_ref()).and_then(|m| m.from_terminal.clone());
        h.feed(std::slice::from_ref(k));
        let now = h.term_focus().cloned();
        if let Some(id) = now.clone().filter(|_| now != before) {
            let back = back_had_it && had.contains(&id);
            match gave_by(k, back, menu_from.as_ref() == Some(&id)) {
                Some(g) => gave.push(g),
                None => {
                    let why = format!(
                        "the keyboard went to the terminal of {id} on {} (back step had it: \
                         {back_had_it}, had it before: {})",
                        show(std::slice::from_ref(k)),
                        had.contains(&id)
                    );
                    return Err(Broke { at, why });
                }
            }
        }
        had.extend(now.clone());
        before = now;
    }
    Ok(gave)
}

/// I11 (§8.1, T4): the app never gives the keyboard to a terminal, and no text key does.
/// Terminal focus is `UiState::mode == Mode::Terminal { id }`; on the stage reducer it
/// begins only on `Alt+Enter`, `Alt+T`, a click in the terminal, or `Esc` back to a
/// snapshot that had it. Not on `t`, a text key, `Enter`, a row click, a click in the `.`
/// list, the clock (a hold that ends), a window focus gain, a delivery, an advance or
/// `Ctrl+Z`.
///
/// The words of §14.1, the start states of phase 6 and seeded random streams, on every
/// session scope. That `Alt+Enter` and a click do give it is task 7.4
/// ([`alt_enter_and_a_click_give_the_keyboard`]).
#[test]
fn app_never_gives_keys_to_a_terminal() {
    let scopes = || runs(SESSION_SCOPES.iter().copied());
    let fail =
        |sc, f2, seed, s: &[Key], b: &Broke| -> ! { panic!("I11, {}", report(sc, f2, seed, s, b)) };
    let mut ways: BTreeMap<Gave, usize> = BTreeMap::new();
    let mut events = 0;
    for (sc, f2) in scopes() {
        // No typed word gives it, at the start or behind a start state that is no
        // terminal focus; `t` shows the terminal and keeps the keys with Neil.
        let words = || {
            WORDS
                .iter()
                .map(|(w, _)| *w)
                .chain(DOT_WORDS.iter().copied())
        };
        for word in words().chain(["t", "t y⏎", "tttt"]) {
            let s = flat(&[text(word)]);
            match check_term_focus(sc, f2, &s) {
                Ok(g) => assert!(g.is_empty(), "{sc:?}: {word:?} gave the keyboard"),
                Err(b) => fail(sc, f2, None, &s, &b),
            }
        }
        // App events alone, and after the person left a terminal: the clock, the window
        // focus and a delivery never bring the keyboard back to it.
        // A click on another row takes the pane away from a terminal that has the keys.
        let away = Key::Click(Click::Row(fid(if sc == Scope::Moving {
            QUIET
        } else {
            MOVING
        })));
        let left = [key("Alt+T"), away.clone(), key("Esc"), away];
        for start in [
            &[][..],
            &keys("t"),
            &keys("Alt+T Ctrl+Shift+T"),
            &left[..2],
            &left,
        ] {
            let mut s = start.to_vec();
            let n = check_term_focus(sc, f2, &s).map_or(0, |g| g.len());
            s.extend([
                Key::Advance(900),
                Key::FocusLoss,
                Key::FocusGain,
                Key::Advance(900),
                Key::Delivered(fid(sc.session().unwrap())),
                Key::Delivered(fid(ASK_YES_NO)),
                Key::Advance(60_000),
                Key::FocusGain,
                Key::Click(Click::Row(fid(MOVING))),
                Key::Click(Click::DotRow(0)),
                Key::Advance(900),
            ]);
            match check_term_focus(sc, f2, &s) {
                Ok(g) => assert_eq!(g.len(), n, "{sc:?}: an app event after {}", show(start)),
                Err(b) => fail(sc, f2, None, &s, &b),
            }
        }
        for seed in 0..4 * FUZZ_SEEDS {
            // Text keys and `Enter` only: nothing begins at all.
            let s = Stream::Text.random(&mut Rng::new(seed), FUZZ_LEN);
            events += s.len();
            match check_term_focus(sc, f2, &s) {
                Ok(g) => assert!(g.is_empty(), "{sc:?}, seed {seed}: text gave the keyboard"),
                Err(b) => fail(sc, f2, Some(seed), &s, &b),
            }
            // Every event, from the start and from a start state of phase 6.
            let start = STAGE_STARTS[seed as usize % STAGE_STARTS.len()];
            for from in ["", start] {
                let mut s = keys(from);
                s.extend(term_stream(&mut Rng::new(seed), 2 * FUZZ_LEN));
                events += s.len();
                match check_term_focus(sc, f2, &s) {
                    Ok(g) => g.iter().for_each(|g| *ways.entry(*g).or_default() += 1),
                    Err(b) => fail(sc, f2, Some(seed), &s, &b),
                }
            }
        }
    }
    assert!(events >= 10_000, "{events}");
    // The fuzz is not empty: every way that exists was taken.
    for way in [Gave::AltT, Gave::EscBack, Gave::AltEnter, Gave::Click] {
        assert!(ways.contains_key(&way), "{way:?} never taken: {ways:?}");
    }
}

/// The ways in that exist today (§8.1): `Alt+T` opens a shell tab and gives it the
/// keyboard; `Esc` back to a snapshot that had the keyboard gives it again, and `Esc`
/// back to one that had not does not.
#[test]
fn alt_t_and_esc_to_a_snapshot_give_the_keyboard() {
    let id = fid(ASK_YES_NO);
    let mut h = stage(Scope::HostedYesNo);
    assert_eq!(h.term_focus(), None);
    h.press("Alt+T");
    assert_eq!(h.term_focus(), Some(&id), "Alt+T");
    // The pane changes: the keyboard is Neil's. `Esc` goes back to the step that had it.
    // In terminal focus `Down` is the terminal's key (§12.2); a click on a row is Neil's.
    h.press("Down");
    assert_eq!(h.term_focus(), Some(&id), "Down goes to the terminal");
    h.feed(&[Key::Click(Click::Row(fid(MOVING)))]);
    assert_eq!(h.term_focus(), None, "a click on another row");
    assert_eq!(on_stage(&h), Some(fid(MOVING)));
    h.press("Esc");
    assert_eq!(on_stage(&h), Some(id.clone()));
    assert_eq!(h.term_focus(), Some(&id), "Esc back to the snapshot");

    // A step that did not have it: `Esc` gives nothing.
    let mut h = stage(Scope::HostedYesNo);
    h.press("t").feed(&[Key::Click(Click::Row(fid(MOVING)))]);
    h.press("Esc");
    assert_eq!(on_stage(&h), Some(id));
    assert_eq!(h.term_focus(), None, "Esc back to a snapshot without it");
}

/// The ways in of task 7.4 (§8.1, T4): `Alt+Enter` on a hosted session and a click in its
/// terminal give the keyboard to it; on a watched session there is no terminal to give
/// it to.
#[test]
fn alt_enter_and_a_click_give_the_keyboard() {
    for sc in [Scope::HostedYesNo, Scope::Moving] {
        let id = fid(sc.session().unwrap());
        let mut h = stage(sc);
        h.press("Alt+Enter");
        assert_eq!(h.term_focus(), Some(&id), "{sc:?}: Alt+Enter");
        let mut h = stage(sc);
        h.feed(&[Key::Click(Click::Terminal)]);
        assert_eq!(h.term_focus(), Some(&id), "{sc:?}: a click in the terminal");
        // `t` first, as in S4: the terminal is shown, then `Alt+Enter` gives the keys.
        let mut h = stage(sc);
        h.press("t");
        assert_eq!(h.term_focus(), None, "{sc:?}: t keeps the keys with Neil");
        h.press("Alt+Enter");
        assert_eq!(h.term_focus(), Some(&id), "{sc:?}: t, then Alt+Enter");
    }
    // The person left the terminal before the stage changed (`Ctrl+Shift+T`, §12.2): the
    // step did not have the keyboard, so `Esc` back to it gives nothing.
    let id = fid(ASK_YES_NO);
    let mut h = stage(Scope::HostedYesNo);
    h.press("Alt+T Ctrl+Shift+T");
    assert_eq!(h.term_focus(), None, "Ctrl+Shift+T leaves");
    h.press("Down Esc");
    assert_eq!(on_stage(&h), Some(id));
    assert_eq!(h.term_focus(), None, "Esc back to a snapshot without it");
    // A watched session has no terminal here (I19): neither way gives anything.
    let mut h = stage(Scope::AwayAsk);
    h.feed(&[Key::Click(Click::Terminal)]);
    assert_eq!(h.term_focus(), None, "a watched session");
}

/// §7.4, §11: the stage's one clock. The app sleeps until `stage::next_clock`: the end of
/// a hold, or the time an opened item comes back; with neither there is no timer.
#[test]
fn the_clock_names_the_next_return_of_an_opened_item() {
    use neil_ui::stage::{next_clock, queue::OPENED_SECS};
    let away = fid(ASK_AWAY);
    let mut h = stage(Scope::AwayAsk);
    board_read(&mut h);
    h.press("Enter");
    let st = &mut h.fx.state;
    assert!(st.stage.opened.contains_key(&away));
    st.stage_vm.hold_until = None;
    let first = *st.stage.opened.values().min().unwrap();
    let back = (first + OPENED_SECS) * 1000;
    assert_eq!(next_clock(st), Some(back));
    // A hold that ends first is the next time.
    st.stage_vm.hold_until = Some(h.now_ms + 800);
    assert_eq!(next_clock(st), Some(h.now_ms + 800));
    // At the return time one tick takes the item out of the opened state: no time that
    // is over stays armed (the timer would spin).
    h.feed(&[Key::Advance(OPENED_SECS * 1000)]);
    assert!(!h.fx.state.stage.opened.contains_key(&away));
    assert!(next_clock(&h.fx.state).is_none_or(|t| t > h.now_ms));
}

// ---------------------------------------------------------------------------------------
// I10: strip, notice, peek and rows (types only)
// ---------------------------------------------------------------------------------------

/// What a view-model would draw: every string of it. The real view-models (phases 7, 10,
/// 12) implement this next to their fields, so a new field cannot be left out.
trait Shown {
    fn texts(&self) -> Vec<String>;
}

/// The strip is the real view-model (§8.2, task 12.3). Test-local stubs until the other
/// view-models exist: the notice (§6.5, phase 7), a lens row and the peek (§9, phase 10).
use neil_ui::stage::strip::StripVm;
#[derive(Default)]
struct NoticeVm {
    text: String,
}
#[derive(Default)]
struct RowVm {
    cells: Vec<String>,
    /// Hosted, compact: the last terminal line above the open question.
    last: Option<String>,
}
#[derive(Default)]
struct PeekVm {
    head: String,
    /// Hosted: terminal lines above the open question only.
    lines: Vec<String>,
}

impl Shown for StripVm {
    fn texts(&self) -> Vec<String> {
        StripVm::texts(self)
    }
}
impl Shown for NoticeVm {
    fn texts(&self) -> Vec<String> {
        vec![self.text.clone()]
    }
}
impl Shown for RowVm {
    fn texts(&self) -> Vec<String> {
        (self.cells.iter().cloned())
            .chain(self.last.clone())
            .collect()
    }
}
impl Shown for PeekVm {
    fn texts(&self) -> Vec<String> {
        let mut v = vec![self.head.clone()];
        v.extend(self.lines.iter().cloned());
        v
    }
}

/// What the builders read: the fixture, the session, and its terminal text when hosted.
struct ShownFor<'a> {
    fx: &'a Fixture,
    id: &'a SessionId,
    screen: Option<&'a str>,
}

// The seams. Each phase puts its real builder behind one of them.
/// The strip of a hosted pane in Focus (on another session) that names the session's
/// item, after a rename from that same item: `changed` with both titles. A session that
/// is no queue item gives the idle strip. The strip's source has no terminal text.
fn strip_vm(of: &ShownFor) -> StripVm {
    use neil_ui::stage::{ObjectRef, Pane, StageKind, keys::Scope, strip};
    let fx = of.fx;
    let mut st = UiState {
        rail: fx.state.rail.clone(),
        rail_now: fx.state.rail_now,
        ..UiState::default()
    };
    st.stage.queue = fx.state.stage.queue.clone();
    let key = (st.stage.queue.items.iter())
        .find(|i| i.key.id == of.id.as_str())
        .map(|i| i.key.clone());
    st.stage_vm.strip.named = key.clone();
    st.stage_vm.strip.changed = key;
    let pane = Pane::new(ObjectRef::Session(fid(MOVING)), StageKind::Focus);
    strip::vm(&strip::Src {
        st: &st,
        scope: Scope::Terminal,
        pane: &pane,
        work_dir: None,
        width_px: 1440.0,
        now: fx.state.rail_now,
        utc_offset: 0,
        watched: None,
        queued: false,
    })
}
/// The notice after an answer to the session was sent.
fn notice_vm(_: &ShownFor) -> NoticeVm {
    NoticeVm::default()
}
/// The row of the session in the Sessions lens at compact, its fold unfolded (task
/// 10.3): title, where, age, and the last output line of a hosted row.
fn row_vm(of: &ShownFor) -> RowVm {
    use neil_ui::stage::{ObjectRef, lens};
    let vm = lens_of(of, true, &PeekSrc::default());
    let id = Some(lens::RowId::Object(ObjectRef::Session(of.id.clone())));
    let row = (vm.columns.into_iter().flatten()).find(|r| r.id == id);
    let row = row.expect("the session has a row");
    RowVm {
        cells: vec![row.title, row.place.into(), row.age],
        last: row.last_line,
    }
}

/// The Sessions lens of the fixture with every fold unfolded and room for every row, with
/// the session `of.id` selected.
fn lens_of(of: &ShownFor, compact: bool, src: &PeekSrc) -> neil_ui::stage::lens::LensVm {
    use neil_ui::stage::{LensId, ObjectRef, lens};
    let fx = of.fx;
    let mut st = UiState {
        rail: fx.state.rail.clone(),
        rail_now: fx.state.rail_now,
        ..UiState::default()
    };
    st.stage.queue = fx.state.stage.queue.clone();
    let folds = lens::rows(&st, LensId::Sessions).into_iter();
    let state = lens::LensState {
        unfolded: folds
            .filter_map(|r| match r {
                lens::LensRow::Fold { key, .. } => Some(key),
                _ => None,
            })
            .collect(),
        page: lens::Page {
            height: 4000 * neil_ui::view::LENS_LINE_PX,
            cols: 1,
            ..lens::Page::default()
        },
        ..lens::LensState::default()
    };
    st.stage_vm.lenses.push((LensId::Sessions, state));
    let view = |id: &SessionId| fx.views.iter().find(|v| &v.facts.id == id).cloned();
    let has_decision = |id: &SessionId| view(id).is_some_and(|v| v.facts.state == "needs_me");
    let screen = |id: &SessionId| (id == of.id).then(|| of.screen.map(String::from))?;
    let cfg = example_cfg();
    let ctx = ReduceCtx {
        cfg: &cfg,
        guard: &|_| None,
        has_decision: &has_decision,
        view: &view,
        screen: &screen,
        now: fx.now,
    };
    st.stage_vm.lenses[0].1.selected = Some(lens::RowId::Object(ObjectRef::Session(of.id.clone())));
    lens::lens_vm_with(&st, LensId::Sessions, &ctx, fx.now, compact, src)
}
/// The peek of the session when it is the selected row (task 10.4).
fn peek_vm(of: &ShownFor) -> PeekVm {
    // A watched ask has its stored status event (the question as the status detail, the
    // last message and the recap): the watched peek reads the same detail the window
    // loaded, and nothing of that text may reach it (phase 11.5).
    let view = of.fx.views.iter().find(|v| &v.facts.id == of.id).unwrap();
    let meta = of
        .fx
        .views
        .iter()
        .position(|v| &v.facts.id == of.id)
        .unwrap();
    let detail = (of.fx.meta[meta].ask.as_ref())
        .filter(|_| of.fx.meta[meta].watched)
        .map(|a| watched_detail(view, a));
    let src = PeekSrc {
        detail: detail.as_ref(),
        ..PeekSrc::default()
    };
    let p = lens_of(of, false, &src)
        .peek
        .expect("the selected row has a peek");
    let mut texts = vec![p.title, p.verdict, p.reason, p.reason_words, p.state, p.sub];
    texts.extend(p.facts.into_iter().map(|(k, v)| format!("{k} {v}")));
    texts.extend([p.not_reported, p.facts_head]);
    if let Some(b) = p.state_block {
        texts.extend([b.word.to_string(), b.info]);
    }
    if let Some(a) = p.activity {
        texts.extend([a.head, a.foot, a.empty]);
        for r in a.rows {
            texts.push(format!(
                "{} {} {}",
                r.age,
                r.text,
                r.times.unwrap_or_default()
            ));
        }
    }
    PeekVm {
        head: texts.join(" · "),
        lines: p.lines,
    }
}

/// The stored last message of a watched ask (§7): shown on the stage only.
const WATCHED_MESSAGE: &str = "Demo watched message: the legacy table has had no writes";
const WATCHED_RECAP: &str = "Demo watched recap: moved issuance to the new table.";

/// What the cloud source stored for a watched ask: one status event with its question as
/// the status detail, its last message and its recap.
fn watched_detail(v: &neil_board::SessionView, a: &AskInfo) -> neil_ui::SessionDetail {
    let event = |kind: &str, ago: i64, data| neil_core::Event {
        id: ago,
        session_id: v.facts.id.clone(),
        ts: time::OffsetDateTime::from_unix_timestamp(NOW - ago).unwrap(),
        kind: kind.into(),
        data,
    };
    neil_ui::SessionDetail {
        events: vec![
            event("session.discovered", a.wait + 60, serde_json::json!({})),
            event(
                "session.cloud_status",
                a.wait,
                serde_json::json!({
                    "state": "cloud_waiting",
                    "detail": a.question,
                    "recap": WATCHED_RECAP,
                    "last_message": format!("{WATCHED_MESSAGE}. {}", a.question),
                }),
            ),
        ],
        ..Default::default()
    }
}

/// The watched read of the ask gives the stage pane the texts I10 keeps off every other
/// surface: without this the checks below would hold on a reader that reads nothing.
fn stage_reads_the_watched_texts(v: &neil_board::SessionView, a: &AskInfo) {
    use neil_ui::stage::{pane::PaneSrc, watched};
    let d = watched_detail(v, a);
    let src = PaneSrc {
        detail: Some(&d),
        lists: None,
        snaps: None,
    };
    let r = watched::watched_read(&v.facts.state, &src);
    let m = r.last_message.expect("the stage shows the last message");
    assert!(m.text.contains(WATCHED_MESSAGE), "{}", m.text);
    assert_eq!(r.recap.expect("the recap").lines, [WATCHED_RECAP]);
    let ask = r.ask.expect("a watched ask has the away card");
    assert!(ask.question.is_ok(), "{:?}", ask.question);
    assert!(a.question.contains(ask.title().trim_end_matches(" …")));
}

const ABOVE_QUESTION: [&str; 2] = ["Compiling demo v0.1.0", "test result: ok. 12 passed"];
const LAST_MESSAGE: &str = "Demo last message: I changed the retry loop";

/// The terminal of an asking session: lines above the question, the question, its options
/// and a line under them.
fn asking_screen(a: &AskInfo) -> String {
    let mut s = format!(
        "{}\n{}\n{}\n",
        ABOVE_QUESTION[0], ABOVE_QUESTION[1], a.question
    );
    if let AskOptions::Numbered(v) = &a.options {
        for (i, o) in v.iter().enumerate() {
            s.push_str(&format!("  {}. {o} this demo option\n", i + 1));
        }
    }
    s + LAST_MESSAGE + "\n"
}

/// Text that must never be drawn outside the stage pane: the question, an option's text,
/// the command of a run-locally request, the last message.
fn forbidden(a: &AskInfo) -> Vec<String> {
    let mut v = vec![
        a.question.clone(),
        RUN_LOCALLY.into(),
        LAST_MESSAGE.into(),
        WATCHED_MESSAGE.into(),
        WATCHED_RECAP.into(),
    ];
    if let AskOptions::Numbered(o) = &a.options {
        v.extend(o.iter().map(|o| format!("{o} this demo option")));
    }
    v
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Strip,
    Notice,
    Row,
    Peek,
}

/// I10 for some of the four surfaces, over every ask of the small F and F2.
fn no_question_text_on(surfaces: &[Surface]) {
    for f2 in [false, true] {
        let mut fx = mini(f2);
        (fx.state.cloud_loop.found).insert(fid(ASK_AWAY_2), local_request());
        // A watched ask carries a stored last message, a recap and its question as the
        // status detail. They are put where a surface could read text of the session
        // from the state: the cause of its rail fact.
        let mut facts = (*fx.state.rail).clone();
        let mut watched_asks = 0;
        for (v, m) in fx.views.iter().zip(&fx.meta) {
            let Some(a) = m.ask.as_ref().filter(|_| m.watched) else {
                continue;
            };
            watched_asks += 1;
            stage_reads_the_watched_texts(v, a);
            let stored = watched_detail(v, a).events[1].data.to_string();
            facts.get_mut(&v.facts.id).expect("a rail fact").cause = stored;
        }
        assert!(watched_asks > 0, "no watched ask in the fixture");
        fx.state.rail = std::sync::Arc::new(facts);
        let mut drawn = 0;
        let mut rows_with_line = 0;
        for (v, m) in fx.views.iter().zip(&fx.meta) {
            let Some(a) = &m.ask else { continue };
            let screen = asking_screen(a);
            let of = ShownFor {
                fx: &fx,
                id: &v.facts.id,
                screen: (!m.watched).then_some(screen.as_str()),
            };
            for s in surfaces {
                let (name, texts) = match s {
                    Surface::Strip => ("strip", strip_vm(&of).texts()),
                    Surface::Notice => ("notice", notice_vm(&of).texts()),
                    Surface::Row => ("row", row_vm(&of).texts()),
                    Surface::Peek => ("peek", peek_vm(&of).texts()),
                };
                drawn += texts.iter().filter(|t| !t.is_empty()).count();
                for t in &texts {
                    for no in forbidden(a) {
                        assert!(
                            !t.contains(&no),
                            "the {name} of {} shows {no:?}: {t:?}",
                            of.id
                        );
                    }
                }
            }
            // A lens row shows a terminal line only when hosted, and only one above the
            // open question.
            if surfaces.contains(&Surface::Row) {
                let last = row_vm(&of).last;
                match m.watched {
                    true => assert_eq!(last, None, "{}", of.id),
                    false => assert!(
                        last.as_deref().is_none_or(|l| ABOVE_QUESTION.contains(&l)),
                        "row line {last:?}"
                    ),
                }
                rows_with_line += usize::from(last.is_some());
            }
            // A watched peek has no terminal line (it has Activity), and says nothing of the
            // stored question, last message or recap (PLAN 11.5).
            if surfaces.contains(&Surface::Peek) && m.watched {
                assert!(peek_vm(&of).lines.is_empty(), "{}", of.id);
            }
            // A hosted peek shows only terminal lines above the open question.
            if surfaces.contains(&Surface::Peek) && !m.watched {
                for line in peek_vm(&of).lines {
                    assert!(
                        ABOVE_QUESTION.contains(&line.as_str()),
                        "peek line {line:?}"
                    );
                }
            }
        }
        assert!(drawn > 0, "the view-models drew nothing: still the stubs?");
        assert!(
            !surfaces.contains(&Surface::Row) || rows_with_line > 0,
            "no hosted row drew its line above the question"
        );
    }
}

/// I10 for the last message (task 8.2): only the stage pane reads the stored text of a
/// watched session. No source file of the Line, the strip, a notice, a peek or a lens row
/// names the reader or the stored field.
#[test]
fn last_message_is_read_by_the_stage_pane_only() {
    /// The reader itself, its module line, the pane view-model, the watched pane's
    /// view-model (task 8.3), the watch pane's (task 8.6; its strip says only words of its
    /// own, never the text it reads), the watched pane, and the block component that hands its
    /// blocks to it (it names the module, not the text).
    const MAY_READ: &[&str] = &[
        "stage/watched.rs",
        "stage/mod.rs",
        "stage/pane.rs",
        "stage/cloud_pane.rs",
        "stage/watch_pane.rs",
        "gui/stage_hosted.rs",
        "gui/stage_watched.rs",
    ];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    walk(&root, &mut files);
    assert!(files.len() > 50);
    let mut readers = 0;
    for p in files {
        let name = (p.strip_prefix(&root).unwrap().to_string_lossy()).replace('\\', "/");
        let text = std::fs::read_to_string(&p).unwrap();
        let reads = text.lines().any(|l| {
            let code = l.split("//").next().unwrap_or("");
            code.contains("watched::") || code.contains("last_message")
        });
        if reads {
            readers += 1;
            assert!(MAY_READ.contains(&name.as_str()), "src/{name} reads it");
        }
    }
    assert!(readers > 0, "the reader was not found: did it move?");
}

/// I10 for the lens rows (task 10.3).
#[test]
fn lens_rows_never_show_question_text() {
    no_question_text_on(&[Surface::Row]);
}

#[test]
#[ignore = "phase 7: notice (task 7.1)"]
fn notice_never_shows_question_text() {
    no_question_text_on(&[Surface::Notice]);
}

#[test]
fn peek_and_rows_never_show_question_text() {
    no_question_text_on(&[Surface::Row, Surface::Peek]);
}

/// I19 on the watched peek (PLAN 11.5): its state block, Activity, facts and the dim row
/// say none of "live", "tail" or "terminal".
#[test]
fn the_watched_peek_says_no_word_of_i19() {
    let mut seen = 0;
    for f2 in [false, true] {
        let fx = mini(f2);
        for (v, m) in fx.views.iter().zip(&fx.meta) {
            if !m.watched {
                continue;
            }
            let of = ShownFor {
                fx: &fx,
                id: &v.facts.id,
                screen: None,
            };
            let p = peek_vm(&of);
            seen += 1;
            assert!(p.lines.is_empty());
            for t in p.texts() {
                assert_eq!(says_live(&t), None, "{}: {t:?}", of.id);
            }
        }
    }
    assert!(seen > 0);
}

/// I10, all four surfaces. The strip is the last of them to exist.
#[test]
fn strip_notice_peek_and_rows_never_show_question_text() {
    no_question_text_on(&[Surface::Strip, Surface::Notice, Surface::Row, Surface::Peek]);
}

// ---------------------------------------------------------------------------------------
// I14: the GUI and the PTY (source scans of `src/gui`)
// ---------------------------------------------------------------------------------------

/// Every `.rs` file under `src/gui`: (path under `src/gui`, code lines with `//` comments
/// cut off). A scan, not a parse: a `//` inside a string cuts that line short.
fn gui_sources() -> Vec<(String, Vec<String>)> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<(String, Vec<String>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                let code = |l: &str| l.split("//").next().unwrap_or("").to_string();
                let name = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((name, text.lines().map(code).collect()));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gui");
    let mut out = vec![];
    walk(&root, &root, &mut out);
    assert!(out.iter().any(|(n, _)| n == "app.rs") && out.len() > 10);
    out
}

/// The identifiers of a line.
fn idents(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// An identifier that names a PTY handle type or the crate behind it: `PtyHost`,
/// `PtySize`, `PtyGuard`, `MasterPty`, `portable_pty`, ... (`pty` alone is a field name).
fn names_pty_handle(w: &str) -> bool {
    w.contains("Pty") || w == "portable_pty" || w == "openpty"
}

fn pty_names(lines: &[String]) -> BTreeSet<&str> {
    (lines.iter())
        .flat_map(|l| idents(l))
        .filter(|w| names_pty_handle(w))
        .collect()
}

/// I14 on classic, what holds today. The agent's PTY is the backend's: outside
/// `gui/terminal.rs` no GUI file names a PTY type, so the window reaches a session's
/// terminal only through the orchestrator, by session id. Classic exception:
/// `gui/terminal.rs` owns the manual shells of the person (`LocalShell` holds a
/// `neil_backend::PtyHost`); it may name `PtyHost` and `PtySize` and nothing more. The
/// strict form is `gui_holds_no_pty_handle_stage`.
#[test]
fn gui_holds_no_pty_handle() {
    for (file, lines) in gui_sources() {
        let names = pty_names(&lines);
        if file == "terminal.rs" {
            let allowed = BTreeSet::from(["PtyHost", "PtySize"]);
            assert!(names.is_subset(&allowed), "{file} names {names:?}");
        } else {
            assert!(names.is_empty(), "gui/{file} names a PTY handle: {names:?}");
        }
    }
}

/// I14 as written: no file under `src/gui` names a PTY type at all. Phase 7 re-parents
/// the terminal and the shell tabs (7.4) and feeds the job flag as a view-model (6.8).
#[test]
#[ignore = "the pane draws the terminal by session id (7.4), but gui/terminal.rs still owns the PtyHost of the person's shells; green when LocalShell moves out of src/gui"]
fn gui_holds_no_pty_handle_stage() {
    for (file, lines) in gui_sources() {
        let names = pty_names(&lines);
        assert!(names.is_empty(), "gui/{file} names a PTY handle: {names:?}");
    }
}

/// The lines of `text` from the one that starts `enum name {` to its closing brace.
fn enum_block<'a>(text: &'a str, name: &str) -> &'a str {
    let head = format!("pub enum {name} {{");
    let from = text.find(&head).unwrap_or_else(|| panic!("no {head}"));
    let len = text[from..].find("\n}\n").expect("the end of the enum");
    &text[from..from + len]
}

/// I14 in the source:
/// - the reducer cannot ask for a resize: no `Cmd` and no `LocalCmd` is one;
/// - the window resizes a PTY in two places only, both in `gui/app.rs`, both with the
///   session's own grid (`own`, set only by an act of the person through `GridPace`) and
///   nothing else, and both once per terminal and grid (the `sized` map). No content,
///   state or count sets a size. "No app event resizes a PTY" is the stage form below.
#[test]
fn app_events_never_resize_a_pty() {
    let src = |f: &str| {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join(f);
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    };
    for (file, name) in [("actions.rs", "Cmd"), ("view.rs", "LocalCmd")] {
        let text = src(file);
        let block = enum_block(&text, name).to_lowercase();
        assert!(!block.contains("resize"), "{name} has a resize command");
    }

    let mut calls = 0;
    for (file, lines) in gui_sources() {
        for (i, l) in lines.iter().enumerate() {
            if !l.contains(".resize(") {
                continue;
            }
            let before = |n: usize| lines[i.saturating_sub(n)..i].join("\n");
            match file.as_str() {
                "app.rs" => {
                    calls += 1;
                    assert!(l.contains("grid.0, grid.1"), "app.rs:{}: {l}", i + 1);
                    let ctx = before(8);
                    assert!(
                        ctx.contains("let grid = own.unwrap_or((0, 0));"),
                        "app.rs:{}: the size is not the session's own grid",
                        i + 1
                    );
                    assert!(
                        ctx.contains("sized.get(") && ctx.contains("!= Some(&grid)"),
                        "app.rs:{}: resized again at the same grid",
                        i + 1
                    );
                }
                // `LocalShell::resize`: the shell's own method, called from app.rs.
                "terminal.rs" => assert!(
                    before(3).contains("pub fn resize(&self, rows: u16, cols: u16)"),
                    "terminal.rs:{}: a resize outside LocalShell::resize",
                    i + 1
                ),
                f => panic!("gui/{f}:{}: resizes a terminal: {l}", i + 1),
            }
        }
    }
    assert_eq!(calls, 2, "resize call sites in gui/app.rs");
}

/// The PTY resizes a step asked for: the session whose grid an act of the person changed
/// (`StageVm::grid_ask` moved in the step). The window resizes a PTY of the stage layout
/// for this and for a window resize only (`gui/terminal.rs`, `GridPace`).
fn pty_resizes(h: &Harness, step: usize) -> Vec<SessionId> {
    let before = step
        .checked_sub(1)
        .and_then(|i| h.steps[i].grid_ask.as_ref());
    let after = h.steps[step].grid_ask.as_ref();
    after
        .filter(|a| Some(*a) != before)
        .map(|a| vec![a.0.clone()])
        .unwrap_or_default()
}

/// I14 as written (§8, §11): a session has one grid; it is resized only by an act of the
/// person (terminal focus, a split, the facts column, a window resize). An advance after a
/// delivery, a tick, a focus change of the window and a poll resize nothing.
#[test]
fn app_events_never_resize_a_pty_stage() {
    let mut h = Harness::new(Layout::Stage, hosted_asks());
    h.feed(&[Key::Click(Click::Row(fid(ASK_YES_NO)))]);
    // The person's acts: terminal focus and the facts column give the session its grid.
    h.press("Alt+Enter");
    let by_person = h.steps.len() - 1;
    assert_eq!(pty_resizes(&h, by_person), [fid(ASK_YES_NO)]);
    h.press("Ctrl+Shift+T Alt+b");
    assert_eq!(pty_resizes(&h, h.steps.len() - 1), [fid(ASK_YES_NO)]);
    // App events: the answer is delivered, the stage advances to the next session, time
    // passes, the window loses and gains focus.
    h.press("y Enter");
    let first_app = h.steps.len();
    h.feed(&[
        Key::Delivered(fid(ASK_YES_NO)),
        Key::Advance(800),
        Key::FocusLoss,
        Key::FocusGain,
        Key::Advance(60_000),
    ]);
    for step in first_app..h.steps.len() {
        let r = pty_resizes(&h, step);
        assert!(r.is_empty(), "{} resized {r:?}", h.steps[step].input);
    }
}

// ---------------------------------------------------------------------------------------
// I15: a cloud session's command is pasted, never run
// ---------------------------------------------------------------------------------------

/// The commands of a harness that could run something or speak to an agent.
fn runs_or_speaks(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::Answer { .. }
            | Cmd::SendLine { .. }
            | Cmd::Compact { .. }
            | Cmd::Spawn(_)
            | Cmd::Resume(_)
            | Cmd::FollowCloud(..)
            | Cmd::SendCloud { .. }
            | Cmd::Alongside(..)
            | Cmd::CloneCheckout { .. }
            | Cmd::RunWorkflow(_)
            | Cmd::Plugin { .. }
            | Cmd::Local(LocalCmd::Paste { .. })
    )
}

/// I15 on classic. A watched session's request to run a command locally leaves Neil in one
/// shape only: `LocalCmd::Open` for that session with exactly the command asked for, which
/// the shell host puts on the prompt line and does not run (`gui/terminal.rs`, a bracketed
/// paste). Nothing is sent to an agent, nothing is spawned, and the key that opened the
/// shell is not passed on to it.
///
/// Classic exception (`EX_RUN_LOCALLY`): plain `Enter` opens that shell with no confirm,
/// and the keyboard goes to it (against T4). The person's next `Enter` there runs the
/// command: Neil still runs nothing, but a line typed twice does. The stage form below has
/// `Shift+S`, a confirm, and the keyboard stays with Neil.
#[test]
fn cloud_command_is_pasted_never_run() {
    let id = fid(ASK_AWAY_2);
    for f2 in [false, true] {
        for open in ["Enter", "Shift+R"] {
            let mut h = Scope::RunLocally.start(Layout::Classic, f2);
            h.press(open);
            match h.cmds.iter().map(|(_, c)| c).collect::<Vec<_>>()[..] {
                [
                    Cmd::Local(LocalCmd::Open {
                        for_id, command, ..
                    }),
                    Cmd::Record(_),
                ] => {
                    assert_eq!(for_id, &id);
                    assert_eq!(command, RUN_LOCALLY, "the command as asked, no more");
                }
                ref o => panic!("{open}: {o:?}"),
            }
            assert!(h.pty.is_empty(), "the opening key went on to the shell");
            // The reducer started nothing: the tab waits for the shell host, the command
            // is its prefill.
            let tab = h.fx.state.shells.handoff(&id).expect("the hand-off tab");
            assert!(!tab.up && tab.command == RUN_LOCALLY);
            // Opening again opens no second shell and pastes nothing more.
            h.press("Ctrl+Shift+T").press(open);
            assert_eq!(h.cmds.len(), 2, "{:?}", h.cmds);
        }
    }

    // Typed words and random streams on every watched session: nothing runs, nothing is
    // said to an agent, and the command text is in no command but that `Open`.
    let watched = |sc: Scope, f2: bool| {
        (sc.session()).is_some_and(|i| pool(f2).meta[i].watched) && SESSION_SCOPES.contains(&sc)
    };
    let mut streams: Vec<Vec<Key>> = WORDS.iter().map(|(w, _)| flat(&[text(w)])).collect();
    for seed in 0..6 {
        streams.push(Stream::Text.random(&mut Rng::new(300 + seed), 60));
        streams.push(Stream::Chords.random(&mut Rng::new(300 + seed), 60));
    }
    let mut opened = 0;
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        if !watched(sc, f2) {
            continue;
        }
        let focus = fid(sc.session().unwrap());
        for s in &streams {
            let mut h = sc.start(Layout::Classic, f2);
            for (at, k) in s.iter().enumerate() {
                let on_focus = h.fx.state.selected.as_ref() == Some(&focus)
                    && h.fx.state.view == neil_ui::registry::ViewId::Sessions;
                h.feed(std::slice::from_ref(k));
                // Other keys may move to a hosted session; this test is about the watched
                // one, so a step counts while it is the selected session.
                if !on_focus {
                    continue;
                }
                for c in h.cmds_of(h.steps.len() - 1) {
                    let text = format!("{c:?}");
                    let pasted = matches!(c, Cmd::Local(LocalCmd::Open { for_id, command, .. })
                        if *for_id == focus && command == RUN_LOCALLY);
                    opened += usize::from(pasted);
                    assert!(
                        !runs_or_speaks(c) && (pasted || !text.contains(RUN_LOCALLY)),
                        "I15 classic: {sc:?} f2={f2}: {text}\n  shortest failing prefix: {}",
                        show(&s[..=at])
                    );
                }
            }
        }
    }
    assert!(opened > 0, "no stream opened the shell");
}

/// I15 and T4 on the stage: `Shift+S` on a run-locally request opens a confirm; only
/// `Ctrl+Enter` opens the shell, with the command pasted and not run, and the keyboard
/// stays with Neil. No typed word does it.
#[test]
fn cloud_command_is_pasted_never_run_stage() {
    let id = fid(ASK_AWAY_2);
    for f2 in [false, true] {
        let mut h = Scope::RunLocally.start(Layout::Stage, f2);
        h.press("Shift+S");
        assert!(h.cmds.is_empty(), "the key only asks: {:?}", h.cmds);
        h.press("Ctrl+Enter");
        let opens: Vec<&Cmd> = (h.cmds.iter().map(|(_, c)| c))
            .filter(|c| effect_class(c) != Effect::AllowedTextStream)
            .collect();
        assert!(
            matches!(opens[..], [Cmd::Local(LocalCmd::Open { for_id, command, .. })]
                if *for_id == id && command == RUN_LOCALLY),
            "{opens:?}"
        );
        assert_eq!(h.term_focus(), None, "the keyboard stays with Neil (T4)");
        // The rest of a typed line reaches no shell.
        h.feed(&[text("⏎⏎ls⏎")]);
        assert!(h.pty.is_empty(), "{:?}", h.pty);
        assert_eq!(h.term_focus(), None);

        // Any other key closes the confirm; words open nothing.
        for (word, _) in WORDS {
            let mut h = Scope::RunLocally.start(Layout::Stage, f2);
            h.feed(&[text(word)]).press("Shift+S").feed(&[text(word)]);
            assert!(!h.cmds.iter().any(|(_, c)| runs_or_speaks(c)));
            assert!(
                h.effects().iter().all(|e| *e == Effect::AllowedTextStream),
                "{word:?}: {:?}",
                h.cmds
            );
            assert!(h.pty.is_empty() && h.term_focus().is_none(), "{word:?}");
        }
    }
}

/// PLAN 14.6: the run-locally request is an ask of kind `RunLocally` in the queue, and its
/// card shows the command (this card only), with `Shift+S`, `Shift+X` and `i` and no
/// answer key. A repeated `Ctrl+Enter` after the open sends nothing more.
#[test]
fn run_locally_card_shows_the_command_and_its_three_keys() {
    use neil_ui::stage::pane::{Block, StageScreen};
    use neil_ui::stage::queue::AskKind;
    let id = fid(ASK_AWAY_2);
    let mut h = Scope::RunLocally.start(Layout::Stage, false);
    // The request is read after the board read: the queue is made again with it.
    neil_ui::stage::queue::refresh(&mut h.fx.state, &h.fx.views, NOW);
    let kind =
        h.fx.state
            .stage
            .queue
            .items
            .iter()
            .find(|i| i.key.id == id.as_str());
    assert_eq!(kind.and_then(|i| i.ask), Some(AskKind::RunLocally));
    let card = h.read(
        |st, ctx| match neil_ui::stage::pane::screen(st, ctx, 1200.0, 0) {
            Some(StageScreen::Pane(p)) => p.blocks.into_iter().find_map(|b| match b.block {
                Block::Stuck(c) => Some(c),
                _ => None,
            }),
            _ => None,
        },
    );
    let card = card.expect("the run-locally card");
    assert_eq!(card.head, "RUN LOCALLY");
    assert_eq!(card.reason.as_deref(), Some(RUN_LOCALLY));
    let caps: Vec<&str> = card.buttons.iter().map(|b| b.chip.cap.as_str()).collect();
    assert_eq!(caps, ["Shift+S", "Shift+X", "i"], "{caps:?}");
    h.press("Shift+S");
    h.press("Ctrl+Enter");
    let n = h.cmds.len();
    h.press("Ctrl+Enter");
    assert_eq!(h.cmds.len(), n, "a second Ctrl+Enter sent {:?}", h.cmds);
}

// ---------------------------------------------------------------------------------------
// I16: counts agree
// ---------------------------------------------------------------------------------------

/// The relations of §3.1 on the counts of a fixture and on what phase 1 prints.
fn counts_hold(fx: &Fixture, what: &str) {
    let c = fx.counted();
    let q = fx.queue();
    // total = Neil items + asks + stuck + PRs + runs + config = queue length.
    assert_eq!(
        c.total,
        c.neil + c.asks + c.stuck + c.prs + c.runs + c.config,
        "{what}"
    );
    assert_eq!(c.total, q.len(), "{what}");
    // asks + stuck + moving + review + quiet + opened = the session count.
    let kinds = c.asks + c.stuck + c.moving + c.review + c.quiet + c.opened;
    assert_eq!(kinds, c.sessions, "{what}");
    assert_eq!(c.sessions, fx.views.len(), "{what}");
    // Opened items are not in the total: no queue entry is one.
    let session = |r: &QueueRef| matches!(r.kind, QueueKind::Ask | QueueKind::Stuck);
    let opened = |r: &QueueRef| session(r) && fx.meta[r.index].kind == SessionKind::Opened;
    assert!(!q.iter().any(opened), "{what}");
    assert_eq!(
        q.iter().filter(|r| session(r)).count(),
        c.asks + c.stuck,
        "{what}"
    );
    // `(h here)` = asks with `answer = here` = the asks that are not watched.
    let ask = |m: &&SessionMeta| m.kind == SessionKind::Ask;
    let here = fx.meta.iter().filter(ask).filter(|m| !m.watched).count();
    assert_eq!(c.asks_here, here, "{what}");
    assert!(c.asks_here <= c.asks, "{what}");
    assert_eq!(fx.counts, c, "{what}: the fixture's own counts");

    // What the Line prints (`line_vm`) comes from the queue's one count function: opened is
    // its own count (not in the total), review is separate from moving, and `+n` is the
    // total less the item on the stage less the entries shown in `next` (§3.1).
    use neil_ui::stage::line::{FleetKind as F, line_vm};
    use neil_ui::stage::queue::ItemKind as K;
    let vm = line_vm(&fx.state, None, None);
    let once = |what2: &str, n: Vec<usize>| {
        assert_eq!(n.len(), 1, "{what}: {what2} printed once");
        n[0]
    };
    let kind = |k: K| {
        once(
            &format!("{k:?}"),
            vm.kinds
                .iter()
                .filter(|s| s.kind == k)
                .map(|s| s.n)
                .collect(),
        )
    };
    let fleet = |k: F| {
        once(
            &format!("{k:?}"),
            vm.fleet
                .iter()
                .filter(|s| s.kind == k)
                .map(|s| s.n)
                .collect(),
        )
    };
    assert_eq!(kind(K::Ask), c.asks, "{what}");
    assert_eq!(kind(K::Stuck), c.stuck, "{what}");
    assert_eq!(kind(K::Pr), c.prs, "{what}");
    assert_eq!(kind(K::Run), c.runs, "{what}");
    assert_eq!(kind(K::Config), c.config, "{what}");
    assert!(
        !vm.kinds.iter().any(|s| s.kind == K::Neil) || c.neil > 0,
        "{what}"
    );
    assert_eq!(vm.opened, c.opened, "{what}: opened is its own count");
    assert_eq!(fleet(F::Moving), c.moving, "{what}");
    assert_eq!(
        fleet(F::Review),
        c.review,
        "{what}: review apart from moving"
    );
    assert_eq!(fleet(F::Quiet), c.quiet, "{what}");
    assert_eq!(vm.total, c.total, "{what}");
    let printed = kind(K::Ask)
        + kind(K::Stuck)
        + fleet(F::Moving)
        + fleet(F::Review)
        + fleet(F::Quiet)
        + vm.opened;
    assert_eq!(
        printed, c.sessions,
        "{what}: the printed session counts add up"
    );
    assert_eq!(
        kind(K::Ask) + kind(K::Stuck) + kind(K::Pr) + kind(K::Run) + kind(K::Config),
        vm.total,
        "{what}: the printed kinds add up to the total"
    );
    // `(h here)` shows only when h differs from the asks.
    let ask = vm.kinds.iter().find(|s| s.kind == K::Ask).unwrap();
    assert_eq!(
        ask.here,
        (c.asks_here != c.asks).then_some(c.asks_here),
        "{what}"
    );
    // `+n` after `next`, with and without an item on the stage.
    assert!(vm.next.len() <= neil_ui::stage::line::NEXT_MAX, "{what}");
    assert_eq!(vm.next.len() + vm.next_more, c.total, "{what}: next and +n");
    if let Some(on) = fx.state.stage.queue.items.first().map(|i| i.key.clone()) {
        let vm = line_vm(&fx.state, None, Some(&on));
        assert_eq!(vm.on_stage, 1, "{what}");
        assert_eq!(
            vm.next.len() + vm.next_more + vm.on_stage,
            c.total,
            "{what}: total − stage − next = +n"
        );
    }

    if let Some(one) = stage_counts(fx) {
        assert_eq!(one, c, "{what}: the one count function");
    }
}

/// The seam of "every printed count comes from one function" (§3.1): the queue's count
/// function (`stage::queue::counts`, task 4.5) on the fixture's sessions, with its pull
/// requests, runs and config items fed as the queue's outside items.
fn stage_counts(fx: &Fixture) -> Option<FixtureCounts> {
    use neil_ui::stage::{queue, reach::reach_all};
    let reach = reach_all(&fx.views, &[]);
    let extra = fx.extras();
    let c = queue::counts(&queue::QueueInput {
        views: &fx.views,
        rail: &fx.state.rail,
        reach: &reach,
        extra: &extra,
        opened: &fx.state.stage.opened,
        skipped: &[],
        profile: None,
        here_only: false,
        stuck_after: queue::STUCK_AFTER_SECS,
        now: fx.now,
    });
    // The queue in the state (the reducer path) prints the same counts.
    assert_eq!(fx.state.stage.queue.counts, c);
    assert_eq!(fx.state.stage.queue.items.len(), c.total);
    Some(FixtureCounts {
        neil: c.neil,
        asks: c.asks,
        asks_here: c.asks_here,
        stuck: c.stuck,
        prs: c.prs,
        runs: c.runs,
        config: c.config,
        moving: c.moving,
        review: c.review,
        quiet: c.quiet,
        opened: c.opened,
        sessions: c.sessions,
        total: c.total,
    })
}

/// A seeded variation: some sessions of every kind (now and then none of a kind) from F
/// or F2, and some of the pull requests, runs and config items.
fn variation(seed: u64) -> Fixture {
    let mut rng = Rng::new(seed);
    let f2 = seed % 2 == 1;
    let mut pick = vec![];
    for (from, to) in [
        (0, 40),
        (40, 42),
        (42, 65),
        (65, 273),
        (273, 573),
        (573, 2000),
    ] {
        let n = match rng.below(5) {
            0 => 0,
            _ => rng.below((to - from).min(30)) + 1,
        };
        let mut of: BTreeSet<usize> = BTreeSet::new();
        for _ in 0..n {
            of.insert(from + rng.below(to - from));
        }
        pick.extend(of);
    }
    let extras = (rng.below(10), rng.below(3), rng.below(2));
    part(f2, &pick, extras)
}

/// I16, a property: the relations of §3.1 hold on F, on F2 and on seeded parts of them.
#[test]
fn counts_agree() {
    counts_hold(&fixture_f(), "F");
    counts_hold(&fixture_f2(), "F2");
    counts_hold(&part(false, &[], (0, 0, 0)), "empty");
    counts_hold(&mini(false), "small F");
    counts_hold(&mini(true), "small F2");
    let mut totals = BTreeSet::new();
    for seed in 0..120 {
        let fx = variation(seed);
        totals.insert((fx.counts.total, fx.counts.sessions, fx.counts.asks_here));
        counts_hold(&fx, &format!("seed {seed}"));
    }
    assert!(totals.len() > 100, "the variations do not vary");
}

/// I16 through the one count function, with the rest of §3.1: `+n` after `next` =
/// total − the item on the stage (0 or 1) − the entries shown in `next`.
#[test]
fn counts_agree_stage() {
    for seed in 0..120 {
        let fx = variation(seed);
        let one = stage_counts(&fx).expect("the one count function");
        assert_eq!(one, fx.counted(), "seed {seed}");
        counts_hold(&fx, &format!("seed {seed}"));
    }
}

/// I16 with all kinds (PLAN phase 14 "`counts_agree` with all kinds"): on every seeded
/// variation, with the fixture's pull requests and the runs, config change and Neil items
/// fed from their sources (`stage::other_items`), the relations of §3.1 hold, the Line
/// prints every kind once from the one count function, Neil items are counted first, and
/// each filter keeps the relations.
#[test]
fn counts_agree_all_kinds() {
    use neil_ui::stage::line::line_vm;
    use neil_ui::stage::other_items;
    use neil_ui::stage::queue::{self, ItemKind as K};
    use neil_ui::updates::RunResult;
    let mut seen = BTreeSet::new();
    for seed in 0..120u64 {
        let mut fx = variation(seed);
        let what = format!("seed {seed}");
        let now = fx.now;
        let before = fx.state.stage.queue.counts;
        let mut rng = Rng::new(seed ^ 0x5eed);
        // The sources: some runs (some of them wait), now and then a config change, and
        // 0 to 5 Neil items.
        let st = &mut fx.state;
        let n_runs = rng.below(6);
        st.hub.data.feed.runs = (0..n_runs)
            .map(|i| RunResult {
                id: format!("run-{i}"),
                workflow: format!("workflow-{}", rng.below(4)),
                status: ["failed", "dry-run", "ok", "running"][rng.below(4)].into(),
                started: now - 100 * (i as i64 + 1),
                ended: Some(now - 100 * (i as i64 + 1) + 50),
                ..Default::default()
            })
            .collect();
        st.stage.told.config = (rng.below(2) == 0).then_some(now - 900);
        st.stage.told.restart = (rng.below(2) == 0).then_some(now - 60);
        if rng.below(3) == 0 {
            st.safe_mode = Some(Default::default());
        }
        if rng.below(2) == 0 {
            st.resumable = vec![("s-left".parse().unwrap(), "Left over".into())];
        }
        if rng.below(2) == 0 {
            st.integrations = Some(neil_ui::integrations::HubInfo {
                need_you: 1,
                statuses: vec![(
                    neil_core::integrations::Id::Slack,
                    neil_core::integrations::Status::NeedsSetup,
                )],
                hidden: false,
            });
        }
        let fed = other_items::items(st, &[], now);
        let want = |k: K| fed.iter().filter(|e| e.kind == k).count();
        other_items::feed(st, now);
        queue::refresh(st, &fx.views, now);

        let holds = |st: &UiState, what: &str| {
            let q = &st.stage.queue;
            let c = q.counts;
            assert_eq!(
                c.total,
                c.neil + c.asks + c.stuck + c.prs + c.runs + c.config,
                "{what}: total = Neil items + asks + stuck + PRs + runs + config"
            );
            assert_eq!(c.total, q.items.len(), "{what}: = the queue length");
            assert_eq!(
                c.sessions,
                c.asks + c.stuck + c.moving + c.review + c.quiet + c.opened,
                "{what}"
            );
            for k in [K::Neil, K::Ask, K::Stuck, K::Pr, K::Run, K::Config] {
                let n = q.items.iter().filter(|i| i.kind == k).count();
                let counted = match k {
                    K::Neil => c.neil,
                    K::Ask => c.asks,
                    K::Stuck => c.stuck,
                    K::Pr => c.prs,
                    K::Run => c.runs,
                    K::Config => c.config,
                };
                assert_eq!(n, counted, "{what}: {k:?}");
            }
            // Neil items are first (no item was skipped here), in the order of their age.
            let neil: Vec<&queue::QueueItem> = q.items.iter().take(c.neil).collect();
            assert!(neil.iter().all(|i| i.kind == K::Neil), "{what}");
            assert!(neil.windows(2).all(|w| w[0].since <= w[1].since), "{what}");
            assert_eq!(other_items::others_wait(q), c.total - c.neil, "{what}");
            // The Line: every kind once, Neil first and only when there is one; the
            // printed kinds add up to the total, and `next` with `+n` too.
            let vm = line_vm(st, None, None);
            let mut kinds: Vec<K> = vm.kinds.iter().map(|k| k.kind).collect();
            assert_eq!(
                kinds.first() == Some(&K::Neil),
                c.neil > 0,
                "{what}: {kinds:?}"
            );
            kinds.retain(|k| *k != K::Neil);
            assert_eq!(
                kinds,
                [K::Ask, K::Stuck, K::Pr, K::Run, K::Config],
                "{what}"
            );
            assert_eq!(
                vm.kinds.iter().map(|k| k.n).sum::<usize>(),
                c.total,
                "{what}"
            );
            assert!(vm.kinds.iter().all(|k| k.dim == (k.n == 0)), "{what}");
            assert_eq!(vm.total, c.total, "{what}");
            assert_eq!(vm.next.len() + vm.next_more, c.total, "{what}: next and +n");
            c
        };
        let c = holds(&fx.state, &what);
        assert_eq!(
            (c.neil, c.runs, c.config),
            (want(K::Neil), want(K::Run), want(K::Config)),
            "{what}: what the sources gave"
        );
        assert!(c.neil <= 5 && c.config <= 1, "{what}");
        assert_eq!(
            (c.asks, c.stuck, c.prs, c.sessions, c.opened),
            (
                before.asks,
                before.stuck,
                before.prs,
                before.sessions,
                before.opened
            ),
            "{what}: the sessions and the pull requests stay"
        );
        seen.insert((c.neil, c.runs, c.config));

        // `here`: every kind that is no session stays; the relations hold.
        fx.state.stage.here_only = true;
        queue::refresh(&mut fx.state, &fx.views, now);
        let h = holds(&fx.state, &format!("{what}, here"));
        assert_eq!(
            (h.neil, h.prs, h.runs, h.config),
            (c.neil, c.prs, c.runs, c.config),
            "{what}: here keeps them"
        );
        // A profile nobody has: everything is hidden, and counted hidden.
        fx.state.stage.here_only = false;
        fx.state.stage.profile = Some("nobody".into());
        queue::refresh(&mut fx.state, &fx.views, now);
        let p = holds(&fx.state, &format!("{what}, profile"));
        assert_eq!(p.total, 0, "{what}");
        assert_eq!(fx.state.stage.queue.hidden, c.total, "{what}");
        assert_eq!(fx.state.stage.queue.all, c, "{what}");
    }
    assert!(seen.len() > 20, "the variations do not vary: {seen:?}");
    assert!(
        seen.iter().any(|s| s.0 >= 2),
        "two Neil items at least once"
    );
}

// ---------------------------------------------------------------------------------------
// I22: ages
// ---------------------------------------------------------------------------------------

/// I22: an age under one minute is at most 10 s behind; no age is computed per frame.
#[test]
fn age_text_is_at_most_10s_behind_and_never_per_frame() {
    use neil_ui::stage::age::{AgeClock, age_text, set_if_changed};
    // (a) every wall time and every as_of in the last minute.
    let base = 1_700_000_000i64;
    let mut clock = AgeClock::default();
    for w in base..base + 120 {
        clock.tick(w);
        for as_of in (w - 59)..=w {
            let shown: i64 = age_text(as_of, clock.now())
                .strip_suffix('s')
                .expect("seconds under a minute")
                .parse()
                .unwrap();
            let truth = w - as_of;
            assert!(shown <= truth, "w {w} as_of {as_of}: {shown} > {truth}");
            assert!(
                shown >= truth - 10,
                "w {w} as_of {as_of}: {shown} < {truth} - 10"
            );
        }
    }
    // (b) the clock is written once per 10 s step, however often it is ticked.
    let mut clock = AgeClock::default();
    let mut writes = 0;
    for i in 0..1000 {
        if clock.tick(base + (i % 10)) {
            writes += 1;
        }
    }
    assert_eq!(writes, 1, "1000 ticks in one step write once");
    // A text is written only when it differs.
    let mut slot = String::new();
    let n = (0..1000)
        .filter(|_| set_if_changed(&mut slot, age_text(base - 5, clock.now())))
        .count();
    assert_eq!(n, 1);
    // View-models do not read a clock of their own: equal without a tick.
    let st = UiState::default();
    assert_eq!(
        neil_ui::stage::line::line_vm(&st, None, None),
        neil_ui::stage::line::line_vm(&st, None, None)
    );
    // No source of the stage view-models reads the wall clock.
    let sources = [
        ("age.rs", include_str!("../src/stage/age.rs")),
        ("fit.rs", include_str!("../src/stage/fit.rs")),
        ("line.rs", include_str!("../src/stage/line.rs")),
        ("mod.rs", include_str!("../src/stage/mod.rs")),
        ("reach.rs", include_str!("../src/stage/reach.rs")),
    ];
    for (name, src) in sources {
        // Test modules may build fixtures; the code above them may not read the clock.
        let code = src.split("#[cfg(test)]").next().unwrap();
        for pat in [
            "SystemTime::now",
            "Instant::now",
            "Utc::now",
            "OffsetDateTime::now",
        ] {
            assert!(!code.contains(pat), "stage/{name} reads the clock: {pat}");
        }
    }
}

// =======================================================================================
// Task 5.1: the input rules of §10 on the stage reducer (I3, I4, I6 focus, I18, F1 to F5)
// =======================================================================================
//
// Written before the reducer (red until tasks 5.2 to 5.5). Readings, where §10 leaves room:
// - `Enter` is a non-text key for T3 (§1; §19.1, S2): `Enter` `y` `Enter` sends.
// - R1 "another answer key replaces it" has no key stream: the second answer key follows a
//   text key, so T3 locks (`21⏎` in §14.1). With a safe key between, the first selection
//   is cleared before the second is drawn.
// - A click and a repeat event clear a selection like a key; time does not.
// - A safe key dropped in a hold is a text key that was dropped: text for T3.
// - `o` on a hosted session opens its pull request page (classic `o`).

use neil_ui::stage::{Advance, AnswerKey, ObjectRef, PaneInput, StageKind};

/// A stream in words: keys as in [`keys`]; `y*` is a repeat event of `y`; `+800` moves the
/// clock; `blur` and `focus` are the window's; `click` is a click on the row of the hosted
/// yes / no ask.
fn evs(s: &str) -> Vec<Key> {
    let one = |t: &str| match t {
        "blur" => Key::FocusLoss,
        "focus" => Key::FocusGain,
        "click" => Key::Click(Click::Row(fid(ASK_YES_NO))),
        t => match (t.strip_prefix('+').map(str::parse), t.strip_suffix('*')) {
            (Some(Ok(ms)), _) => Key::Advance(ms),
            (_, Some(k)) if !k.is_empty() => repeat(k),
            _ => key(t),
        },
    };
    s.split_whitespace().map(one).collect()
}

/// The harness on the stage layout, on F, with the scope's item on the stage.
fn stage(sc: Scope) -> Harness {
    sc.start(Layout::Stage, false)
}

/// The same after `stream`.
fn staged(sc: Scope, stream: &str) -> Harness {
    let mut h = stage(sc);
    h.feed(&evs(stream));
    h
}

/// [`staged`], and then the end of the cancel window when one is on ([`due`]).
fn staged_due(sc: Scope, stream: &str) -> Harness {
    let mut h = staged(sc, stream);
    h.feed(&due());
    h
}

fn pane_input(h: &Harness) -> Option<&PaneInput> {
    h.fx.state.stage_vm.pane().map(|p| &p.input)
}

/// The drawn selection of the pane in focus.
fn selection(h: &Harness) -> Option<AnswerKey> {
    pane_input(h).and_then(|i| i.selection)
}

fn locked(h: &Harness) -> bool {
    pane_input(h).is_some_and(|i| i.locked.is_some())
}

fn confirm_open(h: &Harness) -> bool {
    pane_input(h).is_some_and(|i| i.confirm.is_some())
}

/// The session in the pane in focus.
fn on_stage(h: &Harness) -> Option<SessionId> {
    match h.fx.state.stage_vm.pane().map(|p| &p.object) {
        Some(ObjectRef::Session(id)) => Some(id.clone()),
        _ => None,
    }
}

/// Every command but the cloud check that a window focus gain asks for (§7.4, I20).
fn acts(h: &Harness) -> Vec<&Cmd> {
    let all = h.cmds.iter().map(|(_, c)| c);
    all.filter(|c| !matches!(c, Cmd::CloudCheck)).collect()
}

/// How many claude.ai pages were opened.
fn opens(h: &Harness) -> usize {
    let open = |(_, c): &&(usize, Cmd)| matches!(c, Cmd::OpenClaude { .. });
    h.cmds.iter().filter(open).count()
}

/// The bytes of every answer sent, in order.
fn sent_bytes(h: &Harness) -> Vec<&'static [u8]> {
    answers(h).iter().map(|(_, _, a)| a.bytes()).collect()
}

/// The start state the tests below stand on. Each asserts it first, so a reducer that
/// puts nothing on the stage fails here, in words.
fn assert_on_stage(h: &Harness, i: usize) {
    assert_eq!(
        on_stage(h),
        Some(fid(i)),
        "the click on its row puts the session on the stage"
    );
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage);
    assert_eq!(pane_input(h), Some(&PaneInput::default()));
}

// ---------------------------------------------------------------------------------------
// I3: a selection lives for one key (R1)
// ---------------------------------------------------------------------------------------

fn selection_lives_for_one_key_body() {
    let sc = Scope::HostedYesNo;
    let mut h = stage(sc);
    assert_on_stage(&h, ASK_YES_NO);
    h.press("y");
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
    assert!(h.cmds.is_empty(), "a selection sends nothing");
    // Time is no key: the selection stays drawn.
    h.feed(&evs("+60000"));
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
    // `Enter` sends it, and it is gone.
    h.press("Enter").feed(&due());
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    assert_eq!(answers(&h)[0].1.session_id, fid(ASK_YES_NO));
    assert_eq!(selection(&h), None);

    // Any other key clears it: non-text keys, chords, safe keys, keys of the object, a
    // stray key, a key that moves on, a repeat event, a click. `Enter` then sends nothing.
    let others = [
        "Esc",
        "Tab",
        "Shift+Tab",
        "PageDown",
        "Left",
        "F2",
        "Down",
        "Shift+Up",
        "Alt+B",
        "Ctrl+z",
        "[",
        "]",
        ",",
        ".",
        "/",
        "?",
        "t",
        "w",
        "e",
        "a",
        "s",
        "é",
        "Space",
        "3",
        "y*",
        "n*",
        "Enter*",
        "click",
    ];
    for k in others {
        let mut h = staged(sc, &format!("y {k}"));
        assert_eq!(selection(&h), None, "y {k}: the selection outlived a key");
        h.press("Enter").feed(&due());
        assert!(answers(&h).is_empty(), "y {k} Enter sent {:?}", h.cmds);
    }

    // "Another answer key replaces it": directly after an answer key, the second one
    // follows a text key, so T3 locks the pane and nothing is selected.
    let mut h = staged(sc, "y n");
    assert_eq!(selection(&h), None);
    assert!(locked(&h), "y n: the second answer key follows a text key");
    h.press("Enter").feed(&due());
    assert!(answers(&h).is_empty());
    // With a safe key between, the first selection is cleared and the second is drawn:
    // what `Enter` sends is the last one, never the first.
    let mut h = staged(sc, "y [");
    assert_eq!(selection(&h), None);
    h.press("n");
    assert_eq!(selection(&h), Some(AnswerKey::No));
    h.press("Enter").feed(&due());
    assert_eq!(sent_bytes(&h), [Answer::No.bytes()]);

    let sc = Scope::HostedNumbered;
    let mut h = staged(sc, "1");
    assert_eq!(selection(&h), Some(AnswerKey::Option(1)));
    h.press("] 2");
    assert_eq!(selection(&h), Some(AnswerKey::Option(2)));
    h.press("Enter").feed(&due());
    assert_eq!(sent_bytes(&h), [b"2"]);
    let h = staged_due(sc, "1 2 Enter");
    assert!(locked(&h) && answers(&h).is_empty(), "{:?}", h.cmds);
}

#[test]
fn selection_lives_for_one_key() {
    selection_lives_for_one_key_body();
}

/// I3 with the cancel window on.
#[test]
fn selection_lives_for_one_key_delay_on() {
    with_send_delay(selection_lives_for_one_key_body);
}

// ---------------------------------------------------------------------------------------
// I4: the lock (T5) and a confirm (T2)
// ---------------------------------------------------------------------------------------

fn stray_key_locks_every_text_key_and_enter_body() {
    let sc = Scope::HostedYesNo;
    let mut h = staged(sc, "y s");
    assert!(locked(&h), "s is no key of a hosted ask");
    assert_eq!(selection(&h), None, "the lock clears the selection");
    // The pane keeps what was typed, the stray key first.
    let typed = pane_input(&h).and_then(|i| i.locked.clone()).unwrap();
    assert_eq!(typed.first(), Some(&Press::parse("s").chord()));
    // Every text key and `Enter` are off: answer keys, the keys of the object, safe keys.
    h.press("Enter y Enter n a t i e f w o b [ ] , . / ? Space 1 s")
        .feed(&due());
    assert!(h.cmds.is_empty(), "a locked pane did {:?}", h.cmds);
    assert!(locked(&h) && selection(&h).is_none() && !confirm_open(&h));
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage);
    assert!(matches!(h.mode(), Mode::Normal));
    // Time, the window and a click on the item's own row do not unlock it.
    h.feed(&evs("+5000 blur focus +800 click"));
    assert!(locked(&h));
    h.press("y Enter").feed(&due());
    assert!(acts(&h).is_empty(), "{:?}", h.cmds);
    // Only `Esc` does; it is a non-text key, so the next answer key is a first key.
    h.press("Esc");
    assert!(!locked(&h));
    h.press("y Enter").feed(&due());
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);

    // Chords and the pointer still work in a locked pane.
    let mut h = staged(sc, "s");
    assert!(locked(&h));
    h.press("Alt+S");
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens, "Alt+S in a lock");
    let mut h = staged(sc, "s");
    h.feed(&[Key::Click(Click::Row(fid(ASK_NUMBERED)))]);
    assert_eq!(on_stage(&h), Some(fid(ASK_NUMBERED)), "a click in a lock");

    // An answer key that breaks T3 locks too: `x` closes the confirm and is used up, but
    // it was a text key, so `y` is no first key.
    let h = staged(sc, "a x y");
    assert!(locked(&h) && selection(&h).is_none());
    let h = staged_due(sc, "a x y Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);

    // A key without text that the scope does not bind does nothing: no lock.
    for k in ["Left", "Home", "F2", "Alt+9"] {
        let h = staged(sc, k);
        assert_on_stage(&h, ASK_YES_NO);
        assert!(!locked(&h), "{k} locked the pane");
    }

    // On every other kind an answer key is a stray key (§6 rule 3).
    for sc in [Scope::Stuck, Scope::Moving, Scope::AwayAsk, Scope::Review] {
        let h = staged(sc, "y");
        assert!(locked(&h), "{sc:?}: y");
        assert!(h.cmds.is_empty());
    }
    // The away card: its `Enter` is off in the lock as well.
    let mut h = staged(Scope::AwayAsk, "s Enter Enter");
    assert!(locked(&h));
    assert_eq!(opens(&h), 0);
    h.press("Esc Enter").feed(&due());
    assert_eq!(opens(&h), 1);
}

#[test]
fn stray_key_locks_every_text_key_and_enter() {
    stray_key_locks_every_text_key_and_enter_body();
}

/// I4 with the cancel window on.
#[test]
fn stray_key_locks_every_text_key_and_enter_delay_on() {
    with_send_delay(stray_key_locks_every_text_key_and_enter_body);
}

fn key_that_closes_a_confirm_is_used_up_and_does_not_lock_body() {
    let sc = Scope::HostedYesNo;
    let mut h = stage(sc);
    assert_on_stage(&h, ASK_YES_NO);
    h.press("a");
    assert!(confirm_open(&h), "a opens the archive confirm");
    assert!(h.cmds.is_empty());
    // Every key but `Ctrl+Enter` closes it. The key does nothing else: no selection, no
    // lock, no move, no second confirm, no command.
    let closers = [
        "y",
        "n",
        "s",
        "x",
        "a",
        "X",
        "1",
        "Space",
        "[",
        ",",
        "Enter",
        "Esc",
        "Tab",
        "Down",
        "Alt+S",
        "Shift+Down",
    ];
    for k in closers {
        let h = staged(sc, &format!("a {k}"));
        assert!(!confirm_open(&h), "a {k}: the confirm is still open");
        assert!(!locked(&h), "a {k}: the key that closed the confirm locked");
        assert_eq!(selection(&h), None, "a {k}");
        assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)), "a {k}");
        assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage, "a {k}");
        assert!(h.cmds.is_empty(), "a {k} did {:?}", h.cmds);
    }
    // For T3 the key counts as the key it is (T2). A text key: the answer key after it is
    // no first key.
    let h = staged(sc, "a y y");
    assert!(
        locked(&h),
        "the second y follows the text key that closed the confirm"
    );
    assert!(
        staged_due(sc, "a y Enter").cmds.is_empty(),
        "the y was used up"
    );
    assert!(staged_due(sc, "a s y Enter").cmds.is_empty());
    // A non-text key and a safe key: the answer key after it is a first key.
    for stream in [
        "a Enter y Enter",
        "a Esc y Enter",
        "a [ y Enter",
        "a s Esc y Enter",
    ] {
        let h = staged_due(sc, stream);
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()], "{stream}");
    }
    // The away card: `Enter` closes the confirm and opens no page; a text key that closes
    // it makes the next `Enter` break T3.
    let h = staged(Scope::AwayAsk, "a Enter");
    assert!(!confirm_open(&h) && !locked(&h));
    assert_eq!(opens(&h), 0, "the Enter was used up");
    let h = staged(Scope::AwayAsk, "a r Enter");
    assert!(h.cmds.is_empty(), "r was used up: {:?}", h.cmds);
    assert!(locked(&h), "Enter after a text key");
}

#[test]
fn key_that_closes_a_confirm_is_used_up_and_does_not_lock() {
    key_that_closes_a_confirm_is_used_up_and_does_not_lock_body();
}

/// I4 (the confirm) with the cancel window on.
#[test]
fn key_that_closes_a_confirm_is_used_up_and_does_not_lock_delay_on() {
    with_send_delay(key_that_closes_a_confirm_is_used_up_and_does_not_lock_body);
}

// ---------------------------------------------------------------------------------------
// I18: first keys (T3, F1, F2, F4)
// ---------------------------------------------------------------------------------------

#[test]
fn answer_key_and_away_enter_are_first_keys() {
    let sends = |sc: Scope, stream: &str| sent_bytes(&staged(sc, stream)).len();
    assert_on_stage(&stage(Scope::HostedYesNo), ASK_YES_NO);
    // The whole fixtures: the hosted yes / no ask of F and of F2.
    for fx in [fixture_f(), fixture_f2()] {
        let mut h = Harness::new(Layout::Stage, fx);
        h.feed(&evs("click y Enter"));
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
        assert_eq!(answers(&h)[0].1.session_id, fid(ASK_YES_NO));
    }
    // After the start (a click), a non-text key or a safe key that opens nothing.
    for first in [
        "", "Esc", "Enter", "Tab", "Left", "[", "]", "click", "[ ]", "s Esc",
    ] {
        for (sc, pick) in [(Scope::HostedYesNo, "n"), (Scope::HostedNumbered, "3")] {
            // `click` is the row of the yes / no ask.
            if first == "click" && sc != Scope::HostedYesNo {
                continue;
            }
            let stream = format!("{first} {pick} Enter");
            assert_eq!(sends(sc, &stream), 1, "{sc:?}: {stream}");
        }
    }
    assert_eq!(
        sent_bytes(&staged(Scope::HostedNumbered, "3 Enter")),
        [b"3"]
    );
    // After a text key: a stray key, an answer key, a key the confirm used up, a digit on
    // a yes / no ask. The pane locks and nothing is sent, whatever follows but `Esc`.
    for first in ["s", "y", "n", "a x", "a y", "1", "Space", "é"] {
        let stream = format!("{first} y Enter y Enter [ y Enter");
        let h = staged(Scope::HostedYesNo, &stream);
        assert!(h.cmds.is_empty(), "{stream}: {:?}", h.cmds);
        assert!(locked(&h), "{stream}");
    }
    assert_eq!(sends(Scope::HostedNumbered, "1 2 Enter"), 0);
    // A digit beyond the options selects nothing.
    let h = staged(Scope::HostedNumbered, "9");
    assert_eq!(selection(&h), None);
    assert_eq!(sends(Scope::HostedNumbered, "9 Enter"), 0);
    // Never inside a hold.
    assert_eq!(sends(Scope::HostedYesNo, "blur focus y Enter"), 0);
    assert_eq!(sends(Scope::HostedYesNo, "blur focus +799 Esc y Enter"), 0);

    // The away card's `Enter`: the same rule. It opens the page once; then it is off.
    let h = stage(Scope::AwayAsk);
    assert_on_stage(&h, ASK_AWAY);
    for (stream, want) in [
        ("Enter", 1),
        ("Esc Enter", 1),
        ("[ Enter", 1),
        ("] [ Enter", 1),
        ("Left Enter", 1),
        ("Enter Enter Enter", 1),
        // `r` is a key of the card (check now), and a text key.
        ("r Enter", 0),
        ("s Enter", 0),
        ("y Enter", 0),
        ("Space Enter", 0),
        ("a x Enter", 0),
        ("Enter* Enter*", 0),
        ("blur focus Enter", 0),
        ("blur focus +799 Enter", 0),
    ] {
        let h = staged(Scope::AwayAsk, stream);
        assert_eq!(opens(&h), want, "away card: {stream}: {:?}", h.cmds);
        assert!(answers(&h).is_empty());
        if want == 0 && !stream.contains("focus") && !stream.contains('*') {
            assert!(locked(&h), "away card: {stream} breaks T3");
        }
    }
}

/// F1: a focus gain is no event for T3; the event before stays what it was. F2: when
/// Neil's own act took the focus away, the gain counts as a non-text event. Here the act
/// is `o` on a hosted ask with a pull request (it opens the page): the other two acts of
/// F2 (`Enter` on the away card, `Alt+Enter`) are non-text keys themselves.
#[test]
fn focus_gain_arms_only_after_neils_own_hand_off() {
    let sc = Scope::HostedYesNo;
    assert_on_stage(&stage(sc), ASK_YES_NO);
    // F1, the event before was a non-text key: after the hold the answer key acts.
    let h = staged(sc, "blur focus +800 y Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // F1, the event before was a text key (`x` closed the confirm): the focus gain does
    // not arm the answer key, however long the person was away.
    let h = staged(sc, "a x blur +60000 focus +800 y");
    assert!(locked(&h), "a focus gain armed an answer key");
    let h = staged(sc, "a x blur focus +800 y Enter Enter");
    assert!(acts(&h).is_empty(), "{:?}", h.cmds);

    // F2. The hosted ask gets a pull request, so `o` has a page to open.
    let with_pr = |stream: &str| {
        let mut h = stage(sc);
        let i = (h.fx.views.iter())
            .position(|v| v.facts.id == fid(ASK_YES_NO))
            .unwrap();
        h.fx.views[i].prs = vec![neil_board::PrView {
            repo: "acme/api".into(),
            number: 7,
            light: neil_core::Light::Blue,
            stage: String::new(),
        }];
        h.feed(&evs(stream));
        h
    };
    let h = with_pr("o");
    assert!(
        h.cmds.iter().any(|(_, c)| matches!(c, Cmd::OpenPr(_))),
        "o opens the pull request page: {:?}",
        h.cmds
    );
    assert!(!locked(&h));
    // With the focus still here, `o` was a text key.
    let h = with_pr("o y");
    assert!(locked(&h), "y directly after o");
    assert!(answers(&with_pr("o y Enter")).is_empty());
    // The page took the focus; the gain is a non-text event. The hold still applies.
    assert!(answers(&with_pr("o blur focus y Enter")).is_empty());
    let h = with_pr("o blur focus +800 y Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    assert!(
        h.cmds
            .iter()
            .filter(|(_, c)| effect_class(c) == Effect::Answer)
            .count()
            == 1
    );
    // Only the gain that follows the hand-off: a text key after it is a text key again.
    let h = with_pr("o blur focus +800 a x blur focus +800 y");
    assert!(locked(&h));
}

/// F4: a click inside Neil is a non-text event for T3.
#[test]
fn click_is_a_non_text_event() {
    let sc = Scope::HostedYesNo;
    assert_on_stage(&stage(sc), ASK_YES_NO);
    // After a text key the answer key locks; with a click between it selects.
    assert!(locked(&staged(sc, "a x y")));
    let mut h = staged(sc, "a x click y");
    assert!(!locked(&h));
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
    h.press("Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // A text key after the click is a text key again.
    assert!(locked(&staged(sc, "click a x y")));
    // A click on another row puts that session on the stage; its answer key is a first
    // key (the click was the person's act: no hold).
    let mut h = staged(sc, "a x");
    h.feed(&[Key::Click(Click::Row(fid(ASK_NUMBERED)))])
        .press("2 Enter");
    assert_eq!(sent_bytes(&h), [b"2"]);
    assert_eq!(answers(&h)[0].1.session_id, fid(ASK_NUMBERED));
    // The away card.
    assert_eq!(opens(&staged(Scope::AwayAsk, "a x Enter")), 0);
    let mut h = staged(Scope::AwayAsk, "a x");
    h.feed(&[Key::Click(Click::Row(fid(ASK_AWAY)))])
        .press("Enter");
    assert_eq!(opens(&h), 1);
}

// ---------------------------------------------------------------------------------------
// I6 (focus): the hold after a focus gain (F3)
// ---------------------------------------------------------------------------------------

#[test]
fn focus_gain_holds_and_restarts() {
    let sc = Scope::HostedYesNo;
    assert_on_stage(&stage(sc), ASK_YES_NO);
    // Text keys and `Enter` are dropped for 0.8 s: nothing is drawn, nothing locks,
    // nothing is queued.
    let mut h = staged(sc, "blur focus y");
    assert_eq!(selection(&h), None, "a key drew a selection in the hold");
    h.press("Enter s a t");
    assert!(acts(&h).is_empty(), "{:?}", h.cmds);
    assert!(!locked(&h) && !confirm_open(&h), "a dropped key acted");
    h.feed(&evs("+800 Enter"));
    assert!(
        acts(&h).is_empty(),
        "a dropped key was queued: {:?}",
        h.cmds
    );
    // The hold ends at 800 ms.
    assert_eq!(selection(&staged(sc, "blur focus +799 y")), None);
    assert_eq!(
        selection(&staged(sc, "blur focus +800 y")),
        Some(AnswerKey::Yes)
    );
    // A focus loss alone holds nothing.
    assert_eq!(selection(&staged(sc, "blur y")), Some(AnswerKey::Yes));

    // A dropped key restarts it: the `y` at 500 ms makes it run to 1300 ms. (`Esc` is
    // live, and it makes the `y` after it a first key; that `y` is still dropped.)
    let mut h = staged(sc, "blur focus +500 y +799 Esc y");
    assert_eq!(
        selection(&h),
        None,
        "the dropped key did not restart the hold"
    );
    // That `y` was dropped at 1299 ms and restarted it again.
    h.feed(&evs("+799 Esc y"));
    assert_eq!(selection(&h), None);
    h.feed(&evs("+800 Esc y"));
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
    h.press("Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // A key that is not held does not restart it.
    let h = staged(sc, "blur focus +500 Esc Left +300 y");
    assert_eq!(selection(&h), Some(AnswerKey::Yes));

    // `Esc`, chords and the pointer are not held.
    let mut h = staged(sc, "s");
    assert!(locked(&h));
    h.feed(&evs("blur focus Esc"));
    assert!(!locked(&h), "Esc is live in the hold");
    let h = staged(sc, "blur focus Alt+S");
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens, "a chord is live");
    let mut h = staged(sc, "blur focus");
    h.feed(&[Key::Click(Click::Row(fid(ASK_NUMBERED)))]);
    assert_eq!(on_stage(&h), Some(fid(ASK_NUMBERED)), "a click is live");
    // The away card's `Enter` is held like an answer key.
    assert_eq!(opens(&staged(Scope::AwayAsk, "blur focus Enter +800")), 0);
    assert_eq!(opens(&staged(Scope::AwayAsk, "blur focus +800 Enter")), 1);
}

/// T3, last sentence: a key dropped in a hold counts as a text event unless it is a
/// non-text key. The only non-text key a hold drops is `Enter`.
#[test]
fn key_dropped_in_a_hold_counts_as_text_unless_non_text() {
    let sc = Scope::HostedYesNo;
    assert_on_stage(&stage(sc), ASK_YES_NO);
    // Dropped text keys: a stray key, an answer key, a key of the object, a safe key.
    for dropped in ["x", "y", "n", "a", "t", "Space", "["] {
        let mut h = staged(sc, &format!("blur focus {dropped}"));
        assert!(
            !locked(&h) && !confirm_open(&h),
            "{dropped} acted in the hold"
        );
        h.feed(&evs("+800 y"));
        assert_eq!(selection(&h), None, "{dropped}: y is no first key");
        assert!(locked(&h), "{dropped}: y after a dropped text key locks");
        h.press("Enter");
        assert!(acts(&h).is_empty(), "{dropped}: {:?}", h.cmds);
        // `Esc` is the way out, as for any lock.
        h.press("Esc y Enter");
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()], "{dropped}");
    }
    // A dropped `Enter` is a non-text key: the answer key after the hold is a first key.
    let h = staged(sc, "blur focus Enter +800 y Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // The last dropped key counts.
    let h = staged(sc, "blur focus Enter x +800 y");
    assert!(locked(&h));
    let h = staged(sc, "blur focus x Enter +800 y");
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
    // The away card.
    let h = staged(Scope::AwayAsk, "blur focus x +800 Enter");
    assert!(locked(&h));
    assert_eq!(opens(&h), 0);
}

// ---------------------------------------------------------------------------------------
// F5: a held key
// ---------------------------------------------------------------------------------------

/// A repeat event of `y`, `n`, a digit or `Enter` never acts: it selects nothing, sends
/// nothing, opens nothing. Reading: like any other key it clears a drawn selection (R1)
/// and counts as its class for T3; it does not lock. Movement repeats: on the stage that
/// is paging (`PgUp`, `PgDn`); `Down` (next item) and the queue-order keys act once per
/// key-down. The lens's list movement comes with the lens (phase 10).
#[test]
fn held_key_never_answers_and_movement_repeats() {
    let sc = Scope::HostedYesNo;
    assert_on_stage(&stage(sc), ASK_YES_NO);
    for stream in [
        "y*",
        "y* y* y*",
        "n* Enter",
        "Enter* Enter*",
        "y Enter*",
        "y Enter* Enter* Enter",
        "y y* Enter",
        "y* Enter* y* Enter*",
        "Esc y* Enter",
    ] {
        let h = staged(sc, stream);
        assert!(h.cmds.is_empty(), "{stream}: {:?}", h.cmds);
        assert_eq!(selection(&h), None, "{stream}");
        assert!(!locked(&h), "{stream}: a repeat event locked");
    }
    for stream in [
        "2*",
        "2* 2* Enter",
        "2 2* Enter",
        "2 Enter*",
        "2 Enter* Enter",
    ] {
        let h = staged(Scope::HostedNumbered, stream);
        assert!(h.cmds.is_empty(), "{stream}: {:?}", h.cmds);
        assert_eq!(selection(&h), None, "{stream}");
    }
    // A held `y`, then a held `Enter` (§14.1): the repeats cleared the selection.
    let mut h = stage(sc);
    h.feed(&held_keys());
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    // One key-down each is the answer path, whatever was held before.
    let h = staged(sc, "y* Enter* Esc y Enter Enter* Enter*");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // A repeat event counts as its class for T3: text.
    assert!(locked(&staged(sc, "y* y")));
    // The away card: a held `Enter` opens no page.
    assert_eq!(opens(&staged(Scope::AwayAsk, "Enter* Enter* Enter*")), 0);
    assert_eq!(opens(&staged(Scope::AwayAsk, "Enter Enter* Enter*")), 1);

    // `Down` moves on once per key-down.
    let mut h = stage(sc);
    h.press("Down");
    let next = on_stage(&h);
    assert!(
        next.is_some() && next != Some(fid(ASK_YES_NO)),
        "Down: next item"
    );
    h.feed(&evs("Down* Down* Down*"));
    assert_eq!(on_stage(&h), next, "a held Down moved on");
    // What may repeat is in the registry, and the reducer reads it from there.
    use neil_ui::stage::keys::{ObjectKind, Scope as KeyScope};
    let scope = KeyScope::Object(ObjectKind::HostedAskYesNo);
    let repeats = |k: &str| scope.resolve(&Press::parse(k).chord()).map(|a| a.repeats());
    assert_eq!(repeats("PageDown"), Some(true));
    assert_eq!(repeats("PageUp"), Some(true));
    for k in [
        "y",
        "n",
        "Enter",
        "Down",
        "Shift+Down",
        "Shift+Up",
        "Shift+Right",
        "a",
    ] {
        assert_eq!(repeats(k), Some(false), "{k}");
    }
}

// ---------------------------------------------------------------------------------------
// T3: after a send, on that item, in every `ui.advance` mode
// ---------------------------------------------------------------------------------------

/// Answer keys and `Enter` are off on an item an answer was sent to, until the item
/// leaves: before the delivery in every mode, and after it where the stage does not move
/// (`key`, `off`). The mode is `UiState::stage_vm.advance`.
#[test]
fn answer_keys_are_off_after_a_send_in_every_advance_mode() {
    let again = "Esc y Enter Esc n Enter Enter [ y Enter";
    for mode in [Advance::Auto, Advance::Key, Advance::Off] {
        let mut fx = hosted_asks();
        fx.state.stage_vm.advance = mode;
        let mut h = Harness::new(Layout::Stage, fx);
        h.feed(&evs("click"));
        assert_on_stage(&h, ASK_YES_NO);
        // A delivery of nothing that was sent moves nothing and holds nothing.
        h.feed(&[Key::Delivered(fid(ASK_NUMBERED))]);
        assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)), "{mode:?}");
        h.press("y Enter");
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()], "{mode:?}");
        // Sent, not delivered: the stage has not moved, and the item takes no answer.
        assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)), "{mode:?}");
        for part in [again, "+5000", again] {
            h.feed(&evs(part));
            assert_eq!(answers(&h).len(), 1, "{mode:?}: answered twice");
            assert_eq!(
                selection(&h),
                None,
                "{mode:?}: a sent item drew a selection"
            );
        }
        h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
        if mode == Advance::Auto {
            assert_eq!(
                on_stage(&h),
                Some(fid(ASK_NUMBERED)),
                "auto: advance on delivery"
            );
            // The next item is answered by its own keys, after the hold.
            h.feed(&evs("+800 1 Enter"));
            assert_eq!(sent_bytes(&h), [Answer::Yes.bytes(), b"1"]);
            assert_eq!(answers(&h)[1].1.session_id, fid(ASK_NUMBERED));
            continue;
        }
        // `key` and `off`: delivered, and nothing moves. The item is still off.
        for part in ["", "+800", again, "+60000", again] {
            h.feed(&evs(part));
            assert_eq!(
                on_stage(&h),
                Some(fid(ASK_YES_NO)),
                "{mode:?}: the stage moved"
            );
            assert_eq!(answers(&h).len(), 1, "{mode:?}: answered twice");
            assert_eq!(selection(&h), None, "{mode:?}");
        }
        // `Down` is the person's key: the next item, with its own answer keys, no hold.
        // (`Esc` first: the test does not say whether an answer key that is off locks.)
        h.press("Esc Down");
        assert_eq!(on_stage(&h), Some(fid(ASK_NUMBERED)), "{mode:?}: Down");
        h.press("1 Enter");
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes(), b"1"], "{mode:?}");
        assert_eq!(answers(&h)[1].1.session_id, fid(ASK_NUMBERED));
    }
}

// ---------------------------------------------------------------------------------------
// §12: `Shift` + arrow is queue order, and no text key is
// ---------------------------------------------------------------------------------------

/// The queue-order acts (snooze, pin, mute) come from `Shift+Down`, `Shift+Up` and
/// `Shift+Right`, once per key-down, and from no stream of text keys and `Enter`.
#[test]
fn shift_arrows_never_come_from_a_text_stream() {
    let sc = Scope::HostedYesNo;
    assert_on_stage(&stage(sc), ASK_YES_NO);
    // The acts exist (so the rest is not empty), and a held key acts once.
    for (k, want) in [
        ("Shift+Down", OverlayEdit::Snooze(Some(3600))),
        ("Shift+Up", OverlayEdit::Pin(true)),
        ("Shift+Right", OverlayEdit::Mute(true)),
    ] {
        let mut h = staged(sc, k);
        let got: Vec<&Cmd> = h.cmds.iter().map(|(_, c)| c).collect();
        assert!(
            matches!(got[..], [Cmd::Overlay { id, edit }] if *id == fid(ASK_YES_NO) && *edit == want),
            "{k}: {got:?}"
        );
        h.feed(&[repeat(k), repeat(k), repeat(k)]);
        assert_eq!(h.cmds.len(), 1, "a held {k} acted again: {:?}", h.cmds);
    }
    // No text stream reaches them: the words of §14.1, the capitals of the arrows' names
    // and of the `Shift` letters, and random text.
    let order = |h: &Harness| {
        let chord = |(_, c): &&(usize, Cmd)| effect_class(c) == Effect::AllowedChordStream;
        let st = &h.fx.state.stage;
        h.cmds.iter().filter(chord).count() + st.skipped.len() + st.put_off.len()
    };
    let mut streams: Vec<Vec<Key>> = WORDS.iter().map(|(w, _)| flat(&[text(w)])).collect();
    for w in [
        "DUR", "D", "U", "R", "Down\n", "Up\n", "Right\n", "AMRXDS", "OPJKGF", "zzz",
    ] {
        streams.push(flat(&[text(w)]));
    }
    for seed in 0..FUZZ_SEEDS {
        streams.push(Stream::Text.random(&mut Rng::new(900 + seed), FUZZ_LEN));
    }
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        for s in &streams {
            let mut h = sc.start(Layout::Stage, f2);
            h.feed(s);
            assert_eq!(order(&h), 0, "{sc:?}: {} did {:?}", show(s), h.cmds);
        }
    }
}

// =======================================================================================
// Task 5.2: what is on the stage, and the way back (stage-spec §2, §6.5 rule 1, §8)
// =======================================================================================

use neil_ui::stage::{BACK_MAX, LensId, Pane};

/// The objects of the queue, in its order.
fn queue_objects(h: &Harness) -> Vec<ObjectRef> {
    let q = &h.fx.state.stage.queue;
    (q.items.iter())
        .filter_map(|i| ObjectRef::of_item(&i.key))
        .collect()
}

fn object(h: &Harness) -> Option<ObjectRef> {
    h.fx.state.stage_vm.pane().map(|p| p.object.clone())
}

fn back_len(h: &Harness) -> usize {
    h.fx.state.stage_vm.back.len()
}

/// §2.3 steps 3 and 4: with nothing on the stage the first event that is no click on a
/// row puts the queue's head there, in Triage; an empty queue leaves the stage empty.
#[test]
fn stage_starts_in_triage_on_the_queue_head() {
    let mut h = Harness::new(Layout::Stage, mini(false));
    assert_eq!(object(&h), None);
    h.feed(&[Key::Advance(0)]);
    let q = queue_objects(&h);
    assert!(q.len() > 2, "the small fixture has a queue");
    assert_eq!(object(&h).as_ref(), q.first());
    let vm = &h.fx.state.stage_vm;
    assert_eq!(
        (vm.kind, vm.panes.len(), vm.focus),
        (StageKind::Triage, 1, 0)
    );
    assert!(vm.panes[0].facts, "the facts column is on in Triage");
    assert_eq!(pane_input(&h), Some(&PaneInput::default()));
    assert_eq!(back_len(&h), 0, "the start is no step of the way back");
    // Another event does not start again.
    let before = h.fx.state.stage_vm.clone();
    // (The focus gain starts a hold, F3, which is part of the stage; the clock ends it.)
    // (And it asks for its one cloud check, §7.4: the limiter keeps the time.)
    h.feed(&[Key::FocusLoss, Key::FocusGain, Key::Advance(1000)]);
    assert!(h.fx.state.stage_vm.cloud_checked.take().is_some());
    assert_eq!(h.fx.state.stage_vm, before);

    let mut h = Harness::new(Layout::Stage, part(false, &[], (0, 0, 0)));
    h.feed(&evs("+0 Down Esc Alt+G Esc"));
    assert_eq!(h.fx.state.stage_vm, Default::default(), "an empty queue");
    h.press("Alt+G");
    assert_eq!(object(&h), Some(ObjectRef::Lens(LensId::Queue)));
    assert!(h.cmds.is_empty());
}

/// `Down`: the next queue item into the pane in focus, the head after the last one; each
/// step goes onto `back`, and `Esc` walks the same way back, newest first.
#[test]
fn down_pulls_the_next_queue_item_and_esc_goes_back() {
    let mut h = Harness::new(Layout::Stage, mini(false));
    h.feed(&[Key::Advance(0)]);
    let q = queue_objects(&h);
    for (n, want) in q.iter().cycle().skip(1).take(q.len() + 1).enumerate() {
        h.press("Down");
        assert_eq!(object(&h).as_ref(), Some(want), "Down {}", n + 1);
        assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage);
        assert_eq!(h.fx.state.stage_vm.panes.len(), 1);
        assert_eq!(back_len(&h), (n + 1).min(BACK_MAX));
    }
    // The newest step first; `back` holds eight.
    let seen: Vec<_> = q.iter().cycle().take(q.len() + 2).collect();
    for want in seen.iter().rev().skip(1).take(BACK_MAX.min(q.len() + 1)) {
        h.press("Esc");
        assert_eq!(object(&h).as_ref(), Some(*want));
    }
    assert!(h.cmds.is_empty(), "moving on the stage sends nothing");

    // A session that is not in the queue: `Down` goes to the head, `Esc` back to it.
    let mut h = stage(Scope::Moving);
    assert_eq!(on_stage(&h), Some(fid(MOVING)));
    h.press("Down");
    assert_eq!(object(&h).as_ref(), queue_objects(&h).first());
    h.press("Esc");
    assert_eq!(on_stage(&h), Some(fid(MOVING)));
    assert_eq!(back_len(&h), 0);
    // Nothing left to go back to: `Esc` changes nothing.
    let before = h.fx.state.stage_vm.clone();
    h.press("Esc Esc");
    assert_eq!(h.fx.state.stage_vm, before);

    // A queue of one item that is on the stage: `Down` has nowhere to go.
    let mut h = Harness::new(Layout::Stage, part(false, &[ASK_YES_NO], (0, 0, 0)));
    h.press("Down Down");
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    assert_eq!(back_len(&h), 0, "no step for a key that moved nothing");
}

/// `back` keeps the last eight steps (§2): the ninth `Esc` finds nothing.
#[test]
fn back_holds_eight_steps() {
    let mut h = stage(Scope::HostedYesNo);
    let mut seen = vec![object(&h)];
    for _ in 0..BACK_MAX + 4 {
        h.press("Down");
        seen.push(object(&h));
        assert!(back_len(&h) <= BACK_MAX);
    }
    assert_eq!(back_len(&h), BACK_MAX);
    for want in seen.iter().rev().skip(1).take(BACK_MAX) {
        h.press("Esc");
        assert_eq!(&object(&h), want);
    }
    assert_eq!(back_len(&h), 0);
    let oldest = object(&h);
    h.press("Esc");
    assert_eq!(object(&h), oldest, "the ninth step is gone");
    assert_eq!(oldest, seen[4], "the oldest four steps were dropped");
}

/// Opening: a click on a row puts the session into the pane in focus and pushes `back`;
/// an object that a pane shows only gets the focus; a lens chord makes a Lens stage.
#[test]
fn open_goes_into_the_focused_pane_or_focuses_the_pane_that_has_it() {
    let row = |i: usize| [Key::Click(Click::Row(fid(i)))];
    // The first click fills the empty stage: no step.
    let mut h = stage(Scope::HostedYesNo);
    assert_on_stage(&h, ASK_YES_NO);
    assert_eq!(back_len(&h), 0);
    // The same row again: nothing moves.
    let before = h.fx.state.stage_vm.clone();
    h.feed(&row(ASK_YES_NO));
    assert_eq!(h.fx.state.stage_vm, before);
    // Another row: into the pane, one step back.
    h.feed(&row(MOVING));
    assert_eq!(on_stage(&h), Some(fid(MOVING)));
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage);
    assert_eq!((h.fx.state.stage_vm.panes.len(), back_len(&h)), (1, 1));
    h.press("Esc");
    assert_on_stage(&h, ASK_YES_NO);

    // Two panes (as `Alt+V` will make them): a row that the other pane shows moves the
    // focus and is no step; a new row replaces the pane in focus only.
    let mut h = stage(Scope::HostedYesNo);
    let vm = &mut h.fx.state.stage_vm;
    vm.kind = StageKind::Focus;
    let second = Pane::new(ObjectRef::Session(fid(STUCK)), StageKind::Focus);
    vm.panes.push(second);
    h.feed(&row(STUCK));
    let vm = &h.fx.state.stage_vm;
    assert_eq!((vm.focus, vm.panes.len(), vm.back.len()), (1, 2, 0));
    h.feed(&row(REVIEW));
    let vm = &h.fx.state.stage_vm;
    assert_eq!((vm.focus, vm.panes.len(), vm.back.len()), (1, 2, 1));
    assert_eq!(vm.panes[0].object, ObjectRef::Session(fid(ASK_YES_NO)));
    assert_eq!(vm.panes[1].object, ObjectRef::Session(fid(REVIEW)));
    assert!(!vm.panes[1].facts, "the facts column is off in Focus");
    // `Down` passes over what the other pane shows.
    let q = queue_objects(&h);
    for _ in 0..q.len() + 1 {
        h.press("Down");
        assert_ne!(object(&h), Some(ObjectRef::Session(fid(ASK_YES_NO))));
    }
    assert_eq!(h.fx.state.stage_vm.panes.len(), 2);

    // A lens takes the stage; `Esc` gives the panes back, a row opened from the lens
    // makes a Focus stage.
    let mut h = stage(Scope::HostedYesNo);
    h.press("Alt+S");
    let vm = &h.fx.state.stage_vm;
    assert_eq!(
        (vm.kind, vm.panes.len(), vm.back.len()),
        (StageKind::Lens, 1, 1)
    );
    assert_eq!(object(&h), Some(ObjectRef::Lens(LensId::Sessions)));
    h.press("Alt+S");
    assert_eq!(back_len(&h), 1, "the lens is on the stage already");
    h.press("Alt+G");
    assert_eq!(object(&h), Some(ObjectRef::Lens(LensId::Queue)));
    h.press("Esc Esc");
    assert_on_stage(&h, ASK_YES_NO);
    h.press("Alt+S");
    h.feed(&row(ASK_NUMBERED));
    assert_eq!(on_stage(&h), Some(fid(ASK_NUMBERED)));
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Focus);
    assert!(h.cmds.is_empty());
}

/// A step of the way back keeps `term_focus`, and never the input state of a pane: `Esc`
/// gives the keyboard back to a terminal that had it (§8.1), and draws no selection.
#[test]
fn back_restores_terminal_focus_and_no_selection() {
    let mut h = stage(Scope::HostedYesNo);
    let id = fid(ASK_YES_NO);
    // As phase 7 will leave it: the keyboard in the terminal, the stage moved on by a
    // reserved chord.
    h.fx.state.mode = Mode::Terminal { id: id.clone() };
    assert!(neil_ui::stage::next(&mut h.fx.state));
    assert_eq!(
        h.term_focus(),
        None,
        "the pane changed: the keyboard is Neil's"
    );
    assert!(h.fx.state.stage_vm.back[0].term_focus);
    h.press("Esc");
    assert_eq!(on_stage(&h), Some(id.clone()));
    assert_eq!(h.term_focus(), Some(&id));

    // A step without it gives no terminal focus.
    let mut h = staged(Scope::HostedYesNo, "Down Esc");
    assert_eq!(h.term_focus(), None);
    // A watched session has no terminal to go back to.
    let away = fid(ASK_AWAY);
    h.feed(&[Key::Click(Click::Row(away.clone()))]);
    h.fx.state.mode = Mode::Terminal { id: away.clone() };
    neil_ui::stage::next(&mut h.fx.state);
    h.press("Esc");
    assert_eq!(on_stage(&h), Some(away));
    assert_eq!(h.term_focus(), None);

    // The input state of a pane is not part of a step.
    let mut h = stage(Scope::HostedYesNo);
    h.fx.state.stage_vm.panes[0].input.selection = Some(AnswerKey::Yes);
    h.press("Down");
    assert_eq!(selection(&h), None);
    assert_eq!(
        h.fx.state.stage_vm.back[0].panes[0].input,
        PaneInput::default()
    );
    h.press("Esc");
    assert_on_stage(&h, ASK_YES_NO);
}

// =======================================================================================
// Task 5.3: the answer path beyond the 5.1 tests (stage-spec §6.2, §11, §17 rows 11, 13)
// =======================================================================================

use neil_ui::stage::{Card, CardNote, Layer, answer};

impl Harness {
    /// The status line of the decision card in the pane in focus, read as the window
    /// would: with the fixture's views and screens.
    fn card(&self) -> Option<Card> {
        let (fx, index) = (&self.fx, &self.index);
        let fxr = |id: &SessionId| index.get(id).filter(|i| !fx.meta[**i].watched).copied();
        let has_decision = |id: &SessionId| {
            (index.get(id)).is_some_and(|i| fx.views[*i].facts.state == "needs_me")
        };
        let view = |id: &SessionId| index.get(id).map(|i| fx.views[*i].clone());
        let screen = |id: &SessionId| fxr(id).map(|i| screen_of(&fx.meta[i]));
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: self.now_ms / 1000,
        };
        answer::card(&fx.state, &ctx)
    }

    /// The fixture index of a session.
    fn at(&self, i: usize) -> usize {
        self.index[&fid(i)]
    }
}

fn note(h: &Harness) -> Option<CardNote> {
    pane_input(h).and_then(|i| i.note)
}

/// §17 row 13, §11: an `Enter` that cannot send says "Not sent", sends nothing, clears
/// the selection (R1) and leaves the item where it is, ready for a new selection.
#[test]
fn not_sent_says_so_and_the_item_stays() {
    // No guard at the press (the terminal is gone or busy).
    let mut h = stage(Scope::HostedYesNo);
    assert_eq!(h.card(), Some(Card::Nothing));
    h.guard_off.insert(fid(ASK_YES_NO));
    h.press("y Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(selection(&h), None);
    assert_eq!(note(&h), Some(CardNote::NotSent));
    assert_eq!(h.card(), Some(Card::NotSent));
    assert!(h.fx.state.stage_vm.sent.is_empty(), "nothing was sent");
    // No advance, with or without a delivery report.
    h.feed(&[Key::Delivered(fid(ASK_YES_NO)), Key::Advance(5000)]);
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    // `Enter` again has no selection to send.
    h.press("Enter Enter");
    assert!(h.cmds.is_empty());
    // Select again: the note goes, and with a guard the answer leaves.
    h.guard_off.clear();
    h.press("n");
    assert_eq!(note(&h), None);
    h.press("Enter");
    assert_eq!(sent_bytes(&h), [Answer::No.bytes()]);

    // The question on the screen changed between the answer key and `Enter`: the
    // selection is no answer of it.
    let mut h = staged(Scope::HostedYesNo, "y");
    let i = h.at(ASK_YES_NO);
    h.fx.meta[i].ask.as_mut().unwrap().options =
        AskOptions::Numbered(vec!["Demo one".into(), "Demo two".into()]);
    h.press("Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!((selection(&h), note(&h)), (None, Some(CardNote::NotSent)));
    // The new question is answered by its own keys.
    h.press("2 Enter");
    assert_eq!(sent_bytes(&h), [b"2"]);
    // A numbered selection whose option is gone.
    let mut h = staged(Scope::HostedNumbered, "3");
    let i = h.at(ASK_NUMBERED);
    h.fx.meta[i].ask.as_mut().unwrap().options =
        AskOptions::Numbered(vec!["Demo one".into(), "Demo two".into()]);
    h.press("Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(note(&h), Some(CardNote::NotSent));

    // The backend's report after a send: the item takes an answer again.
    let mut h = staged(Scope::HostedYesNo, "y Enter");
    assert_eq!(h.card(), Some(Card::Sending));
    answer::not_delivered(&mut h.fx.state, &fid(ASK_YES_NO));
    assert_eq!(h.card(), Some(Card::NotSent));
    h.press("y Enter");
    assert_eq!(answers(&h).len(), 2);
}

/// §6 rule 1, §17 row 11: an item that was answered elsewhere says so and waits for a
/// key. Nothing is sent, nothing moves.
#[test]
fn answered_elsewhere_says_so_and_waits_for_a_key() {
    let mut h = staged(Scope::HostedYesNo, "y");
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
    // Someone answered in the session's own terminal: the screen asks nothing now.
    let i = h.at(ASK_YES_NO);
    h.fx.meta[i].ask = None;
    h.press("Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(selection(&h), None);
    assert_eq!(note(&h), Some(CardNote::AnsweredElsewhere));
    assert_eq!(h.card(), Some(Card::AnsweredElsewhere));
    assert!(!locked(&h));
    // It waits: time, a delivery report and `Enter` move nothing.
    h.feed(&[Key::Advance(60_000), Key::Delivered(fid(ASK_YES_NO))]);
    h.press("Enter");
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    assert_eq!(note(&h), Some(CardNote::AnsweredElsewhere));
    assert!(h.cmds.is_empty());
    // An answer key is a stray key now (§6 rule 3).
    h.press("y");
    assert!(locked(&h));
    h.press("Esc Down");
    assert_ne!(on_stage(&h), Some(fid(ASK_YES_NO)), "Down moves on");
    assert_eq!(note(&h), None);
    // Without a selection, `Enter` on an item that asks nothing says nothing.
    let mut h = stage(Scope::HostedYesNo);
    let i = h.at(ASK_YES_NO);
    h.fx.meta[i].ask = None;
    h.press("Enter");
    assert_eq!((note(&h), h.card()), (None, None));
}

/// §6.2, §11: the card says what will leave before `Enter`, and what happened after.
#[test]
fn card_says_what_will_be_sent_and_what_was() {
    let mut fx = hosted_asks();
    fx.state.stage_vm.advance = Advance::Key;
    let mut h = Harness::new(Layout::Stage, fx);
    h.feed(&[Key::Click(Click::Row(fid(ASK_NUMBERED)))]);
    assert_eq!(h.card(), Some(Card::Nothing));
    h.press("2");
    let i = h.at(ASK_NUMBERED);
    let AskOptions::Numbered(options) = h.fx.meta[i].ask.clone().unwrap().options else {
        panic!("the fixture's numbered ask");
    };
    let title = neil_ui::rail::clean_title(&h.fx.views[i].title);
    let want = Card::WillSend {
        key: AnswerKey::Option(2),
        what: format!("2 · {}", options[1]),
        to: title.clone(),
    };
    assert_eq!(h.card(), Some(want));
    let text = h.card().unwrap().text();
    assert_eq!(text, format!("Will send 2 · {} to {title}", options[1]));
    h.press("Enter");
    assert_eq!(h.card(), Some(Card::Sending));
    h.feed(&[Key::Delivered(fid(ASK_NUMBERED))]);
    assert_eq!(h.card().map(|c| c.text()), Some("sent · Down next".into()));
    // Yes / no.
    let h = staged(Scope::HostedYesNo, "n");
    let text = h.card().unwrap().text();
    assert!(text.starts_with("Will send n · No to "), "{text}");
    // An object without a card, and a watched ask (§7.2: no "Will send").
    assert_eq!(stage(Scope::Moving).card(), None);
    assert_eq!(staged(Scope::AwayAsk, "Enter").card(), None);
}

/// T3, "until the item leaves": a sent item takes no answer before the delivery, whatever
/// the screen shows; after it, the same question stays off and a new question of the
/// same session is a new item.
#[test]
fn sent_item_is_off_until_it_leaves() {
    let ask = |h: &mut Harness, q: &str| {
        let i = h.at(ASK_YES_NO);
        h.fx.meta[i].ask.as_mut().unwrap().question = q.into();
    };
    let mut fx = hosted_asks();
    fx.state.stage_vm.advance = Advance::Off;
    let mut h = Harness::new(Layout::Stage, fx);
    h.feed(&evs("click y Enter"));
    assert_eq!(answers(&h).len(), 1);
    // Not delivered: a changed screen does not turn the keys on.
    ask(&mut h, "Demo: another question?");
    h.press("Esc y Enter");
    assert_eq!(answers(&h).len(), 1);
    assert!(locked(&h));
    h.press("Esc");
    // Delivered twice: one delivery. The new question is a new item.
    h.feed(&[
        Key::Delivered(fid(ASK_YES_NO)),
        Key::Delivered(fid(ASK_YES_NO)),
    ]);
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)), "off: no advance");
    h.press("n Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes(), Answer::No.bytes()]);
    // Delivered, the same question still on the screen: off.
    h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
    h.press("Esc y Enter");
    assert_eq!(answers(&h).len(), 2);
}

/// The layers that take the keyboard (§9): `?`, `,`, `/`, `.`. While one is open no key
/// answers; `Esc` closes it and is a non-text key.
#[test]
fn a_layer_takes_the_keyboard_and_esc_closes_it() {
    let sc = Scope::HostedYesNo;
    for (k, layer) in [
        ("?", Layer::Help),
        ("F1", Layer::Help),
        (",", Layer::Menu),
        ("Ctrl+p", Layer::Menu),
        ("/", Layer::Find),
        (".", Layer::DotList),
    ] {
        let mut h = staged(sc, &format!("y {k}"));
        assert_eq!(h.fx.state.stage_vm.layer, Some(layer), "{k}");
        assert_eq!(selection(&h), None, "{k}");
        h.press("Enter y Enter n 1 Down Enter");
        assert!(h.cmds.is_empty(), "{k}: {:?}", h.cmds);
        assert_eq!(
            on_stage(&h),
            Some(fid(ASK_YES_NO)),
            "{k}: Down moved the stage"
        );
        // The `.` list has no field: its stray text key locked the pane and closed it.
        assert_eq!(locked(&h), layer == Layer::DotList, "{k}");
        h.press("Esc");
        assert_eq!(h.fx.state.stage_vm.layer, None, "{k}: Esc closes it");
        h.press("Esc y Enter");
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()], "{k}");
    }
    // The chord that opened it closes it; a lens chord replaces it.
    let mut h = staged(sc, "? ?");
    assert_eq!(h.fx.state.stage_vm.layer, None);
    h.press("Ctrl+p Ctrl+p");
    assert_eq!(h.fx.state.stage_vm.layer, None);
    h.press(", Alt+S");
    assert_eq!(h.fx.state.stage_vm.layer, None);
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens);
    // A click closes it.
    let mut h = staged(sc, ",");
    h.feed(&evs("click y Enter"));
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
}

/// §7.2: `Alt+Enter` does the same act as the away card's `Enter`: the page opens once,
/// and the card's `Enter` is off afterwards. A chord is not held to T3.
#[test]
fn alt_enter_on_the_away_card_is_the_same_hand_off() {
    let h = staged(Scope::AwayAsk, "r Alt+Enter Enter Esc Enter");
    assert_eq!(opens(&h), 1, "{:?}", h.cmds);
    assert!(!locked(&h));
    assert!(answers(&h).is_empty());
    // On a hosted session it opens no page.
    assert_eq!(opens(&staged(Scope::HostedYesNo, "Alt+Enter")), 0);
}

// =======================================================================================
// Task 5.5: queue-order keys on the stage (§3, §6.5 rule 1, §12.3, F5)
// =======================================================================================

fn skipped(h: &Harness) -> usize {
    h.fx.state.stage.skipped.len()
}

fn overlays(h: &Harness) -> Vec<&OverlayEdit> {
    (h.cmds.iter())
        .filter_map(|(_, c)| match c {
            Cmd::Overlay { edit, .. } => Some(edit),
            _ => None,
        })
        .collect()
}

/// `Down` marks the item skipped (§3), takes the next item and pushes the one that left
/// onto `back`; a held `Down` does not skip again (F5).
#[test]
fn down_marks_the_item_skipped_and_pushes_it_back() {
    let mut h = stage(Scope::HostedYesNo);
    assert_on_stage(&h, ASK_YES_NO);
    h.press("Down");
    assert_eq!(skipped(&h), 1);
    let now = on_stage(&h);
    assert!(
        now.is_some() && now != Some(fid(ASK_YES_NO)),
        "the next item"
    );
    assert_eq!(back_len(&h), 1);
    assert!(h.cmds.is_empty(), "Down sends nothing");
    h.feed(&[repeat("Down"), repeat("Down")]);
    assert_eq!((skipped(&h), back_len(&h), on_stage(&h)), (1, 1, now));
}

/// Snooze and mute are an advance: the overlay edit, the next item, the old one on `back`;
/// pin keeps the item and puts nothing on `back`. A held key does nothing more (F5).
#[test]
fn snooze_and_mute_advance_pin_keeps_the_item() {
    for (k, want, moves) in [
        ("Shift+Down", OverlayEdit::Snooze(Some(3600)), true),
        ("Shift+Up", OverlayEdit::Pin(true), false),
        ("Shift+Right", OverlayEdit::Mute(true), true),
    ] {
        let mut h = stage(Scope::HostedYesNo);
        h.press(k);
        assert_eq!(overlays(&h), [&want], "{k}");
        assert_eq!(skipped(&h), 0, "{k}: only Down skips");
        assert_eq!(back_len(&h), usize::from(moves), "{k}");
        assert_eq!(on_stage(&h) != Some(fid(ASK_YES_NO)), moves, "{k}");
        let at = on_stage(&h);
        h.feed(&[repeat(k), repeat(k)]);
        assert_eq!((overlays(&h).len(), on_stage(&h)), (1, at), "held {k}");
    }
}

/// With the edit not allowed nothing is done, so nothing advances.
#[test]
fn a_queue_order_key_that_overlay_allow_forbids_does_not_advance() {
    let mut h = stage(Scope::HostedYesNo);
    h.cfg.overlay.allow.retain(|k| k != "snooze");
    h.press("Shift+Down");
    assert!(overlays(&h).is_empty());
    assert_eq!((on_stage(&h), back_len(&h)), (Some(fid(ASK_YES_NO)), 0));
}

/// A locked pane has no queue-order key: the registry's locked scope is chords only, so
/// `Shift+Down` is used up (T5) and the stage stays.
#[test]
fn a_locked_pane_takes_no_queue_order_key_from_a_text_stream() {
    let mut h = stage(Scope::HostedYesNo);
    h.press("x");
    assert!(locked(&h));
    h.press("Shift+Down Shift+Up Shift+Right");
    assert!(overlays(&h).is_empty());
    assert_eq!((on_stage(&h), back_len(&h)), (Some(fid(ASK_YES_NO)), 0));
}

/// No text stream skips, snoozes, pins or mutes, or moves the stage.
#[test]
fn no_text_stream_changes_the_queue_order_or_the_stage() {
    let mut streams: Vec<Vec<Key>> = WORDS.iter().map(|(w, _)| flat(&[text(w)])).collect();
    for seed in 0..FUZZ_SEEDS {
        streams.push(Stream::Text.random(&mut Rng::new(5500 + seed), FUZZ_LEN));
    }
    for s in &streams {
        let mut h = stage(Scope::HostedYesNo);
        h.feed(s);
        assert_eq!(skipped(&h), 0, "{}", show(s));
        assert_eq!(
            (back_len(&h), on_stage(&h)),
            (0, Some(fid(ASK_YES_NO))),
            "{}",
            show(s)
        );
        // A note is none of them (§14.1: `yes please⏎` saves a note, `Ctrl+Z` takes it
        // back); since task 6.3 the note field saves.
        let order = |e: &&OverlayEdit| !matches!(e, OverlayEdit::Note(_));
        assert!(
            overlays(&h).into_iter().filter(order).count() == 0,
            "{}",
            show(s)
        );
    }
}

// =======================================================================================
// Task 6.1: tests first for phase 6 (stage-spec §18: I8, I17, I19, I20, I21; §6.5: Ctrl+Z,
// Handled). They are written against the interface of `stage/mod.rs`, `stage/clear.rs`
// and `termkeys::stage_route`, whose behaviour comes with tasks 6.2 to 6.8.
// =======================================================================================
//
// Readings (the choice that keeps the invariants):
// - A repeat event of `Ctrl+Enter` accepts no confirm and sends no field (F5, §11: a
//   commit needs a new key-down).
// - `Ctrl+Enter` on an empty field sends nothing; with no guard at the press a reply is
//   not sent and the field stays open with its draft.
// - The skip confirm of a run-locally request does what classic's skip does: the request
//   is in `cloud_loop.skipped`; no backend command.
// - `Shift+D` opens its confirm only while `reach.attach` is `offered`; in every other
//   state the key is not a key of the object.
// - `Alt+X` reads the tab of the pane (`Pane::tab`, the same as `Shells::selected`); the
//   tests keep the two equal.
// - In the `.` list `Enter` is dropped after every event that is not `Up`, `Down` or a
//   click on a row: a text key, a chord, a key without text, a repeat, a focus change.
// - `r` and a window focus gain share one limiter, by the reducer's clock. Only `r` sets
//   the notice. The notice's numbers are written at the press.
// - The harness logs a key as written to the PTY when `termkeys::stage_route` says `Pty`;
//   the reducer gets every key (it clears `commit_held` on the next one).
// - A watched session whose cloud source was never checked is no all-clear.
// - Handled keeps no title either: the item key names the item.

use neil_ui::stage::{
    ActKind, CLOUD_CHECK_MS, Confirm, Dialog, Field, FieldUse, HANDLED_MAX, HandledAct, Notice,
    StageSnapshot, UNDO_MAX,
    clear::{self, ClearState, ClearWhy},
    keys::{self as skeys, FieldKind, ObjectKind, Scope as KScope},
    reach::{self, SourceAsOf},
};
use neil_ui::termkeys::{StageRoute, stage_route};

impl Harness {
    /// Reads the state as the window would: with the fixture's views and screens.
    fn read<R>(&self, f: impl FnOnce(&UiState, &ReduceCtx) -> R) -> R {
        let (fx, index) = (&self.fx, &self.index);
        let fxr = |id: &SessionId| index.get(id).filter(|i| !fx.meta[**i].watched).copied();
        let has_decision = |id: &SessionId| {
            (index.get(id)).is_some_and(|i| fx.views[*i].facts.state == "needs_me")
        };
        let view = |id: &SessionId| index.get(id).map(|i| fx.views[*i].clone());
        let screen = |id: &SessionId| fxr(id).map(|i| screen_of(&fx.meta[i]));
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: self.now_ms / 1000,
        };
        f(&fx.state, &ctx)
    }

    /// The registry scope that has the keyboard.
    fn kscope(&self) -> KScope {
        self.read(neil_ui::stage::scope)
    }

    /// The commands of the last step.
    fn last_cmds(&self) -> Vec<&Cmd> {
        self.cmds_of(self.steps.len() - 1).collect()
    }

    /// The title of fixture session `i` of F as Neil draws it.
    fn title(&self, i: usize) -> String {
        neil_ui::rail::clean_title(&self.fx.views[self.at(i)].title)
    }
}

fn kchord(s: &str) -> KeyChord {
    Press::parse(s).chord()
}

fn confirm(h: &Harness) -> Option<Confirm> {
    pane_input(h).and_then(|i| i.confirm.clone())
}

fn field(h: &Harness) -> Option<&Field> {
    pane_input(h).and_then(|i| i.field.as_ref())
}

fn layer(h: &Harness) -> Option<Layer> {
    h.fx.state.stage_vm.layer
}

fn notice(h: &Harness) -> Option<&Notice> {
    h.fx.state.stage_vm.notice.as_ref()
}

/// Every command that is more than a view, a page or a limited check.
fn outside(h: &Harness) -> Vec<&Cmd> {
    (h.cmds.iter().map(|(_, c)| c))
        .filter(|c| effect_class(c) != Effect::AllowedTextStream)
        .collect()
}

/// The words of the confirm in the pane in focus.
fn confirm_text(h: &Harness) -> Option<String> {
    h.read(neil_ui::stage::confirm_text)
}

/// Keys that are not `Ctrl+Enter` or `Ctrl+J` (the accept of a terminal without the kitty
/// protocol, TUI plan E4): each closes a confirm and is used up (T2).
const CLOSERS: &[&str] = &[
    "y",
    "n",
    "s",
    "a",
    "X",
    "S",
    "D",
    "1",
    "Space",
    "[",
    ".",
    "Enter",
    "Shift+Enter",
    "Alt+Enter",
    "Esc",
    "Tab",
    "Down",
    "Alt+S",
    "Alt+X",
    "Shift+Down",
    "Ctrl+Z",
    "Ctrl+K",
    "Ctrl+N",
    "F10",
    "8",
    "Alt+Shift+L",
];

// ---------------------------------------------------------------------------------------
// I8: a confirm accepts Ctrl+Enter only (T1, T2)
// ---------------------------------------------------------------------------------------

/// The confirms of the stage: the scope, the key that opens the confirm, the confirm.
fn confirm_cases() -> Vec<(Scope, &'static str, Confirm)> {
    vec![
        (Scope::HostedYesNo, "a", Confirm::Archive),
        (Scope::Moving, "a", Confirm::Archive),
        (Scope::AwayAsk, "a", Confirm::Archive),
        (Scope::HostedYesNo, "Shift+X", Confirm::Terminate),
        (Scope::Moving, "Shift+X", Confirm::Terminate),
        (Scope::RunLocally, "Shift+X", Confirm::Skip),
        (Scope::RunLocally, "Shift+S", Confirm::ShellWithCommand),
        (Scope::AwayAsk, "Shift+D", Confirm::Attach),
    ]
}

/// The stage on `sc`; for the attach case Neil's own process of the watched session has
/// ended, so `reach.attach` is `offered` (the fixtures leave every status `running`).
fn confirm_start(sc: Scope, c: &Confirm) -> Harness {
    let mut h = stage(sc);
    if *c == Confirm::Attach {
        let i = h.at(sc.session().unwrap());
        h.fx.views[i].facts.status = "exited".into();
        assert_eq!(
            reach::reach(&h.fx.views[i], false).attach,
            reach::Attach::Offered
        );
    }
    h
}

/// Whether the commit of confirm `c` on session `id` is all that left.
fn committed(h: &Harness, c: &Confirm, id: &SessionId) -> bool {
    let out = outside(h);
    let skipped =
        (h.fx.state.cloud_loop.skipped.iter()).any(|(i, cmd)| i == id && cmd == RUN_LOCALLY);
    match c {
        Confirm::Archive => matches!(out[..], [Cmd::Archive(i)] if i == id),
        Confirm::Terminate => matches!(out[..], [Cmd::Terminate(i)] if i == id),
        Confirm::Skip => out.is_empty() && skipped,
        Confirm::ShellWithCommand => matches!(
            out[..],
            [Cmd::Local(LocalCmd::Open { for_id, command, .. })]
                if for_id == id && command == RUN_LOCALLY
        ),
        // claude refuses `--cloud <id>` without `-p`: the message prompt opens, nothing runs.
        Confirm::Attach => {
            out.is_empty()
                && matches!(&h.fx.state.stage_vm.text, Some(t) if t.what == neil_ui::stage::text_field::TextUse::CloudSend(id.clone()))
        }
        Confirm::EndShell(n) => matches!(
            out[..],
            [Cmd::Local(LocalCmd::Close { for_id, n: m })] if for_id == id && m == n
        ),
        Confirm::Teleport => matches!(
            out[..],
            [Cmd::FollowCloud(i, neil_orchestrator::CloudFollow::Teleport)] if i == id
        ),
        Confirm::FromPr => matches!(
            out[..],
            [Cmd::FollowCloud(i, neil_orchestrator::CloudFollow::FromPr(_))] if i == id
        ),
        Confirm::Alongside => matches!(out[..], [Cmd::Alongside(i, _)] if i == id),
        Confirm::CloneFirst(_) => {
            matches!(out[..], [Cmd::CloneCheckout { id: i, .. }] if i == id)
        }
        // The confirm of a lens (`tests/stage_lens.rs`); here for one row.
        Confirm::ArchiveRows(ids) => {
            matches!(out[..], [Cmd::Archive(i)] if ids[..] == [i.clone()])
        }
        // The confirms of the hub lenses (`approve_from_stage_and_lens_same_gate`,
        // `tests/stage_lens.rs`): no session is their object.
        Confirm::ApprovePrs(..) | Confirm::AutoMergePr(_) | Confirm::DiscardSettings => false,
        // B53: the writes of the Settings lens (`tests/stage_fields.rs`): no session.
        Confirm::WriteSettings(_) => false,
        // The confirms of a run and a config change: no session is their object
        // (`stage::other_pane` tests, `other_kinds_commit_only_by_confirm`).
        Confirm::RerunRun(_) | Confirm::DiscardConfig => false,
        // The confirm of the Allow rules lens (`tests/stage_allow.rs`): no session.
        Confirm::AllowRule { .. } => false,
    }
}

/// I8, T1, T2 (§9.7, §10): `a` archive…, `Shift+X` terminate… and skip…, `Shift+S` and
/// `Shift+D` each open a confirm that names the object and does nothing yet. `Ctrl+Enter`
/// accepts it, by a new key-down; every other key closes it, is used up and commits
/// nothing.
#[test]
fn confirm_accepts_ctrl_enter_only_and_closes_on_any_other_key() {
    for (sc, open, want) in confirm_cases() {
        let what = format!("{sc:?} {open}");
        let id = fid(sc.session().unwrap());
        let opened = || {
            let mut h = confirm_start(sc, &want);
            h.press(open);
            h
        };
        let mut h = opened();
        assert_eq!(
            confirm(&h),
            Some(want.clone()),
            "{what}: the key opens its confirm"
        );
        assert!(h.cmds.is_empty(), "{what}: the key only asks: {:?}", h.cmds);
        assert!(h.fx.state.cloud_loop.skipped.is_empty(), "{what}");
        assert_eq!(h.term_focus(), None, "{what}");
        let says = confirm_text(&h).unwrap_or_default();
        let title = h.title(sc.session().unwrap());
        assert!(
            says.contains(&title),
            "{what}: the confirm names the object: {says:?}"
        );

        // A held `Ctrl+Enter` is no new key-down (§11): the confirm stays, nothing left.
        h.feed(&[repeat("Ctrl+Enter")]);
        assert_eq!(confirm(&h), Some(want.clone()), "{what}: a repeat event");
        assert!(h.cmds.is_empty(), "{what}: a repeat event did {:?}", h.cmds);

        h.press("Ctrl+Enter");
        assert!(
            committed(&h, &want, &id),
            "{what}: Ctrl+Enter did {:?}",
            h.cmds
        );
        assert_eq!(confirm(&h), None, "{what}: the confirm closed");
        assert_eq!(
            h.term_focus(),
            None,
            "{what}: the keyboard stays with Neil (T4)"
        );
        let n = h.cmds.len();
        h.press("Ctrl+Enter");
        assert_eq!(h.cmds.len(), n, "{what}: a second Ctrl+Enter");

        // E4: `Ctrl+J` is the accept of a terminal without the kitty protocol: the same
        // commit, once.
        let mut h = opened();
        h.feed(&[repeat("Ctrl+J")]);
        assert!(
            h.cmds.is_empty(),
            "{what}: a repeat Ctrl+J did {:?}",
            h.cmds
        );
        h.press("Ctrl+J");
        assert!(committed(&h, &want, &id), "{what}: Ctrl+J did {:?}", h.cmds);
        assert_eq!(confirm(&h), None, "{what}: the confirm closed");
        assert_eq!(
            h.term_focus(),
            None,
            "{what}: Ctrl+J gave the keyboard away"
        );

        for k in CLOSERS {
            let mut h = opened();
            h.press(k);
            assert_eq!(confirm(&h), None, "{what} {k}: the confirm is still open");
            assert!(!locked(&h), "{what} {k}: the key that closed it locked");
            assert!(h.cmds.is_empty(), "{what} {k} did {:?}", h.cmds);
            assert!(h.fx.state.cloud_loop.skipped.is_empty(), "{what} {k}");
            assert_eq!(on_stage(&h), Some(id.clone()), "{what} {k}");
            assert_eq!(layer(&h), None, "{what} {k} opened a layer");
            assert!(field(&h).is_none(), "{what} {k} opened a field");
            // The confirm is gone: `Ctrl+Enter` now is held back and does nothing.
            h.press("Ctrl+Enter");
            assert!(h.cmds.is_empty(), "{what} {k} Ctrl+Enter did {:?}", h.cmds);
            assert_eq!(h.term_focus(), None, "{what} {k}");
        }

        // No typed word accepts it. The first key of the word closes the confirm and
        // counts as the key it is (T2): after a safe key the rest of the word is on the
        // answer path, and a word that sends there (`/y⏎` is `/`, then `y⏎`) sends its
        // answer, as `key_that_closes_a_confirm_is_used_up_and_does_not_lock` has it for
        // `a [ y Enter`. Nothing else leaves.
        for (word, _) in WORDS {
            let mut h = opened();
            h.feed(&[text(word)]);
            let mut rest = word.chars();
            let first = rest.next().map(String::from).unwrap_or_default();
            let rest = rest.as_str();
            let sends = SAFE_KEYS.contains(&first.as_str())
                && WORDS.contains(&(rest, Sends::Answer))
                && sc == answers_on(rest);
            let out = outside(&h);
            assert_eq!(out.len(), usize::from(sends), "{what} {word:?}: {out:?}");
            assert_eq!(answers(&h).len(), out.len(), "{what} {word:?}: {out:?}");
            assert!(h.fx.state.cloud_loop.skipped.is_empty(), "{what} {word:?}");
        }

        // With no confirm open `Ctrl+Enter` commits nothing, and a locked pane opens none.
        let mut h = confirm_start(sc, &want);
        h.press("Ctrl+Enter");
        assert!(h.cmds.is_empty() && confirm(&h).is_none(), "{what}");
        h.press("g").press(open);
        assert!(locked(&h) && confirm(&h).is_none(), "{what}: a locked pane");
        h.press("Ctrl+Enter");
        assert!(h.cmds.is_empty(), "{what}: {:?}", h.cmds);
    }

    // `Shift+D` is a key only while attach is offered (§10): not while Neil's own process
    // for the session runs, and not for a login that is marked unavailable.
    let mut h = stage(Scope::AwayAsk);
    h.press("Shift+D").press("Ctrl+Enter");
    assert!(h.cmds.is_empty(), "attach when stopped: {:?}", h.cmds);
    let mut h = confirm_start(Scope::AwayAsk, &Confirm::Attach);
    let profile = h.fx.views[h.at(ASK_AWAY)].profile.clone();
    h.fx.state.attach_unavailable.push(profile);
    h.press("Shift+D");
    assert_eq!(confirm(&h), None, "the login is marked unavailable");
    h.press("Ctrl+Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
}

/// Enterprise PLAN C2: `work on it here…` has no chord; by name it only opens its confirm,
/// which names the worktree and says nothing is stashed. Only `Ctrl+Enter` starts the
/// teleport, and only on a cloud session that ended here and has a checkout.
#[test]
fn teleport_runs_only_after_shift_confirm_and_never_stashes() {
    let ready = |h: &mut Harness| {
        let i = h.at(ASK_AWAY);
        let v = &mut h.fx.views[i];
        v.facts.status = "exited".into();
        v.work_dir = Some("/home/demo/acme-api".into());
        v.cloud_session_id = Some("session_01AbCdEfGhJkMnPqRsTuVw".into());
    };
    let id = fid(ASK_AWAY);
    // No checkout: the confirm does not open, nothing leaves.
    let mut h = stage(Scope::AwayAsk);
    h.feed(&menu_keys(",", "work on it here"));
    h.press("Down Enter");
    assert_eq!(confirm(&h), None);
    h.press("Ctrl+Enter");
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);

    let mut h = stage(Scope::AwayAsk);
    ready(&mut h);
    h.feed(&menu_keys(",", "work on it here"));
    h.press("Down Enter");
    assert_eq!(confirm(&h), Some(Confirm::Teleport));
    assert!(outside(&h).is_empty(), "the name only asks: {:?}", h.cmds);
    let text = confirm_text(&h).unwrap_or_default();
    assert!(
        text.contains("/worktrees/") && text.contains("nothing is stashed or reset"),
        "{text}"
    );
    // Any other key closes it and commits nothing.
    h.press("x");
    assert_eq!(confirm(&h), None);
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);
    h.feed(&menu_keys(",", "work on it here"));
    h.press("Down Enter").press("Ctrl+Enter");
    assert!(committed(&h, &Confirm::Teleport, &id), "{:?}", h.cmds);
}

/// `new local session alongside…` has no chord; by name it only opens its confirm, which
/// names the branch and the worktree and says nothing is pushed, stashed or reset. It is
/// offered while the cloud session runs (it never touches it), but not without a branch.
#[test]
fn alongside_runs_only_after_shift_confirm_and_is_offered_while_running() {
    let ready = |h: &mut Harness, status: &str, branch: Option<&str>| {
        let i = h.at(ASK_AWAY);
        let v = &mut h.fx.views[i];
        v.facts.status = status.into();
        v.work_dir = Some("/home/demo/acme-api".into());
        v.cloud_session_id = Some("session_01AbCdEfGhJkMnPqRsTuVw".into());
        v.branch = branch.map(Into::into);
    };
    let id = fid(ASK_AWAY);
    // No branch: no confirm, nothing leaves.
    let mut h = stage(Scope::AwayAsk);
    ready(&mut h, "exited", None);
    h.feed(&menu_keys(",", "new local session alongside"));
    h.press("Down Enter");
    assert_eq!(confirm(&h), None);
    h.press("Ctrl+Enter");
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);
    // Running is fine.
    let mut h = stage(Scope::AwayAsk);
    ready(&mut h, "running", Some("claude/fix-login"));
    h.feed(&menu_keys(",", "new local session alongside"));
    h.press("Down Enter");
    assert_eq!(confirm(&h), Some(Confirm::Alongside));
    assert!(outside(&h).is_empty(), "the name only asks: {:?}", h.cmds);
    let text = confirm_text(&h).unwrap_or_default();
    assert!(
        text.contains("claude/fix-login")
            && text.contains("/worktrees/")
            && text.contains("nothing is pushed, stashed or reset"),
        "{text}"
    );
    h.press("x");
    assert_eq!(confirm(&h), None);
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);
    h.feed(&menu_keys(",", "new local session alongside"));
    h.press("Down Enter").press("Ctrl+Enter");
    assert!(committed(&h, &Confirm::Alongside, &id), "{:?}", h.cmds);
    assert!(
        matches!(&h.cmds[..], [(_, Cmd::Alongside(_, b))] if b == "claude/fix-login"),
        "{:?}",
        h.cmds
    );
}

/// A cloud session found on claude.ai has no working directory: its checkout is resolved
/// off the UI thread and arrives as `SessionView::checkout`, which passes the guard. With
/// none, the key says where to add it; with a clone possible it opens a confirm that names
/// the command, and only `Ctrl+Enter` starts it (then the act goes on).
#[test]
fn alongside_without_work_dir_uses_the_resolved_checkout_or_offers_a_clone() {
    let prep = |h: &mut Harness, checkout: Option<&str>, plan: bool| {
        let i = h.at(ASK_AWAY);
        let v = &mut h.fx.views[i];
        v.facts.status = "exited".into();
        v.facts.repo = Some("acme/api".into());
        v.work_dir = None;
        v.checkout = checkout.map(Into::into);
        v.clone_plan = plan.then(|| neil_core::checkout::ClonePlan {
            repo: "acme/api".into(),
            url: "https://github.com/acme/api.git".into(),
            target: "/home/demo/src/api".into(),
        });
        v.cloud_session_id = Some("session_01AbCdEfGhJkMnPqRsTuVw".into());
        v.branch = Some("claude/fix-login".into());
    };
    let id = fid(ASK_AWAY);
    // A resolved checkout is as good as a working directory.
    let mut h = stage(Scope::AwayAsk);
    prep(&mut h, Some("/home/demo/code/api"), false);
    h.press("Shift+L");
    assert_eq!(confirm(&h), Some(Confirm::Alongside));
    // None known, no clone possible: the toast says where to add it; no confirm.
    let mut h = stage(Scope::AwayAsk);
    prep(&mut h, None, false);
    h.press("Shift+L");
    assert_eq!(confirm(&h), None);
    assert_eq!(
        h.fx.state.toast.as_ref().map(|t| t.text.as_str()),
        Some("No checkout of acme/api known: add it under Settings → Repositories (slug + path)")
    );
    // None known, clone possible: the confirm names the command; nothing runs until Ctrl+Enter.
    let mut h = stage(Scope::AwayAsk);
    prep(&mut h, None, true);
    h.press("Shift+L");
    assert_eq!(
        confirm(&h),
        Some(Confirm::CloneFirst(neil_ui::stage::CloneFlow::Alongside))
    );
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);
    let text = confirm_text(&h).unwrap_or_default();
    // Two lines: the offer with the target folder, then the fixed line.
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(
        lines[0],
        "Clone acme/api to /home/demo/src/api for a local session alongside?"
    );
    assert_eq!(
        lines[1],
        "Uses your git credentials \u{b7} cancel leaves no folder \u{b7} or set a path in Settings \u{2192} Repositories (r)"
    );
    // `r` closes the confirm and opens Settings → Repositories on the slug.
    h.press("r");
    assert_eq!(confirm(&h), None);
    assert!(
        matches!(&h.cmds[..], [(_, Cmd::OpenSetupRepo(r))] if r == "acme/api"),
        "{:?}",
        h.cmds
    );
    h.cmds.clear();
    h.press("Shift+L");
    assert!(confirm(&h).is_some());
    h.press("x");
    assert_eq!(confirm(&h), None);
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);
    h.press("Shift+L").press("Ctrl+Enter");
    assert!(
        matches!(&h.cmds[..], [(_, Cmd::CloneCheckout { id: i, then: neil_ui::CloneThen::Alongside(b) })]
            if *i == id && b == "claude/fix-login"),
        "{:?}",
        h.cmds
    );
    // The add-checkout command opens Settings → Repositories on the slug.
    let mut h = stage(Scope::AwayAsk);
    prep(&mut h, None, false);
    h.feed(&menu_keys(",", "add its checkout in Settings"));
    h.press("Down Enter");
    assert!(
        matches!(&h.cmds[..], [(_, Cmd::OpenSetupRepo(r))] if r == "acme/api"),
        "{:?}",
        h.cmds
    );
}

// ---------------------------------------------------------------------------------------
// I8: fields and dialogs with an outside effect send by Ctrl+Enter only (T1)
// ---------------------------------------------------------------------------------------

/// The fields of the stage whose content leaves Neil: the scope, the key, the field.
const FIELD_CASES: &[(Scope, &str, FieldUse)] = &[
    (Scope::HostedYesNo, "i", FieldUse::Reply),
    (Scope::HostedNumbered, "i", FieldUse::Reply),
    (Scope::HostedYesNo, "f", FieldUse::FollowUp),
    (Scope::Moving, "f", FieldUse::FollowUp),
    (Scope::RunLocally, "i", FieldUse::Result),
];

/// I8, T1 (§12.5): reply `i`, follow up… `f` and the result field open a field; text and
/// plain `Enter` (a new line) stay in it, whatever is typed; only `Ctrl+Enter` sends, by
/// a new key-down, and what it sends is the draft.
#[test]
fn outside_effect_fields_send_by_ctrl_enter_only() {
    const DRAFT: &str = "ship it after the review";
    for &(sc, open, what) in FIELD_CASES {
        let name = format!("{sc:?} {open}");
        let id = fid(sc.session().unwrap());
        let opened = || {
            let mut h = stage(sc);
            h.press(open);
            h
        };
        let mut h = opened();
        let f = field(&h).unwrap_or_else(|| panic!("{name}: the key opens its field"));
        assert_eq!((f.what, f.buf.as_str()), (what, ""), "{name}");
        assert_eq!(h.kscope(), KScope::Field(FieldKind::Reply), "{name}");
        assert!(h.cmds.is_empty(), "{name}: {:?}", h.cmds);

        // Answer keys, text and `Enter` are draft text. Nothing leaves, nothing locks.
        h.feed(&[text("y\nyes\n2\nship it\n")]);
        assert!(h.cmds.is_empty(), "{name}: typing sent {:?}", h.cmds);
        let f = field(&h).unwrap_or_else(|| panic!("{name}: Enter closed the field"));
        assert_eq!(
            f.buf.as_str(),
            "y\nyes\n2\nship it\n",
            "{name}: Enter is a new line"
        );
        assert!(!locked(&h) && selection(&h).is_none(), "{name}");
        // `Esc` closes it and keeps the draft (§12.5).
        h.press("Esc");
        assert!(field(&h).is_none() && h.cmds.is_empty(), "{name}: Esc");
        h.press("Ctrl+Enter");
        assert!(
            h.cmds.is_empty(),
            "{name}: a closed field sent {:?}",
            h.cmds
        );
        h.press(open);
        let kept = field(&h).map(|f| f.buf.to_string());
        assert_eq!(
            kept.as_deref(),
            Some("y\nyes\n2\nship it\n"),
            "{name}: the draft"
        );

        for (word, _) in WORDS {
            let mut h = opened();
            h.feed(&[text(word)]);
            assert!(h.cmds.is_empty(), "{name} {word:?}: {:?}", h.cmds);
            assert!(field(&h).is_some(), "{name} {word:?} closed the field");
        }

        // An empty field sends nothing; a held `Ctrl+Enter` sends nothing.
        let mut h = opened();
        h.press("Ctrl+Enter");
        assert!(
            h.cmds.is_empty(),
            "{name}: an empty field sent {:?}",
            h.cmds
        );
        let mut h = opened();
        h.feed(&[text(DRAFT), repeat("Ctrl+Enter")]);
        assert!(
            h.cmds.is_empty(),
            "{name}: a repeat event sent {:?}",
            h.cmds
        );

        // `Ctrl+Enter` sends the draft, once.
        h.press("Ctrl+Enter");
        let sent = h.last_cmds();
        assert!(!sent.is_empty(), "{name}: Ctrl+Enter sent nothing");
        assert!(
            sent.iter().any(|c| format!("{c:?}").contains(DRAFT)),
            "{name}: what left is not the draft: {sent:?}"
        );
        // A follow-up goes the way of the reply: the guarded send route (task 6.7).
        if matches!(what, FieldUse::Reply | FieldUse::FollowUp) {
            assert!(
                matches!(sent[..], [Cmd::SendLine { guard, line }]
                    if guard.session_id == id && line == DRAFT),
                "{name}: {sent:?}"
            );
        }
        assert!(field(&h).is_none(), "{name}: the field closed");
        let n = h.cmds.len();
        h.feed(&[key("Ctrl+Enter"), repeat("Ctrl+Enter")]);
        assert_eq!(h.cmds.len(), n, "{name}: sent twice");
    }

    // A reply needs the guard of the press: with none nothing leaves and the draft stays.
    let mut h = stage(Scope::HostedYesNo);
    h.guard_off.insert(fid(ASK_YES_NO));
    h.press("i").feed(&[text(DRAFT)]).press("Ctrl+Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(field(&h).map(|f| f.buf.to_string()).as_deref(), Some(DRAFT));

    // The four dialogs (§9.7): `Ctrl+N` opens new session…; the menu opens the others by
    // name (`open_dialog`). Text and plain `Enter` stay in the dialog and start nothing;
    // `Ctrl+Enter` is its only commit key; `Esc` closes it.
    let h = staged(Scope::HostedYesNo, "Ctrl+N");
    assert_eq!(layer(&h), Some(Layer::Dialog(Dialog::NewSession)), "Ctrl+N");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    for d in Dialog::ALL {
        for sc in [Scope::HostedYesNo, Scope::AwayAsk, Scope::Nothing] {
            let name = format!("{d:?} over {sc:?}");
            let opened = || {
                let mut h = stage(sc);
                assert!(neil_ui::stage::open_dialog(&mut h.fx.state, d), "{name}");
                h
            };
            let mut h = opened();
            assert_eq!(layer(&h), Some(Layer::Dialog(d)), "{name}");
            let ks = h.kscope();
            assert_eq!(
                ks.resolve(&kchord("Ctrl+Enter")),
                Some(&skeys::act::FIELD_SEND)
            );
            assert!(ks.resolve(&kchord("Enter")).is_none_or(|a| !a.is_outside()));
            h.press("Esc");
            assert_eq!(layer(&h), None, "{name}: Esc closes it");
            assert!(h.cmds.is_empty(), "{name}: {:?}", h.cmds);
            for (word, _) in WORDS {
                let mut h = opened();
                h.feed(&[text(word)]);
                assert!(outside(&h).is_empty(), "{name} {word:?}: {:?}", h.cmds);
                assert_eq!(layer(&h), Some(Layer::Dialog(d)), "{name} {word:?}");
                assert!(!locked(&h) && selection(&h).is_none(), "{name} {word:?}");
            }
        }
    }
}

/// Task 6.2, the dialogs (§9.7, T1): `Ctrl+Enter` commits what the draft names, with the
/// classic command of the act; plain `Enter` is a new line; `Esc` keeps the draft. New
/// session… has no form yet and starts nothing.
#[test]
fn dialogs_commit_by_ctrl_enter_with_the_classic_command() {
    use neil_ui::stage::open_dialog;
    let draft = |h: &Harness, d: Dialog| {
        let ds = &h.fx.state.stage_vm.drafts;
        ds.iter().find(|(x, _)| *x == d).map(|(_, b)| b.to_string())
    };
    let opened = |d: Dialog| {
        let mut h = stage(Scope::HostedYesNo);
        h.fx.state.workflows = vec!["nightly".into()];
        h.fx.state.resumable = vec![(fid(MOVING), "the moving one".into())];
        assert!(open_dialog(&mut h.fx.state, d));
        h
    };

    let mut h = opened(Dialog::RunWorkflow);
    h.feed(&[text("nightly")]).press("Esc");
    assert_eq!(layer(&h), None);
    h.press("Ctrl+Enter");
    assert!(h.cmds.is_empty(), "a closed dialog ran {:?}", h.cmds);
    assert!(open_dialog(&mut h.fx.state, Dialog::RunWorkflow));
    assert_eq!(draft(&h, Dialog::RunWorkflow).as_deref(), Some("nightly"));
    h.feed(&[repeat("Ctrl+Enter")]);
    assert!(h.cmds.is_empty(), "a repeat event ran {:?}", h.cmds);
    h.press("Ctrl+Enter");
    assert!(
        matches!(outside(&h)[..], [Cmd::RunWorkflow(n)] if n == "nightly"),
        "{:?}",
        h.cmds
    );
    assert_eq!(layer(&h), None, "a dialog that committed closes");
    assert_eq!(draft(&h, Dialog::RunWorkflow), None);

    // A name that is no workflow runs nothing, and the dialog stays.
    let mut h = opened(Dialog::RunWorkflow);
    h.feed(&[text("night\n")]).press("Ctrl+Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(layer(&h), Some(Layer::Dialog(Dialog::RunWorkflow)));
    assert_eq!(draft(&h, Dialog::RunWorkflow).as_deref(), Some("night\n"));

    let mut h = opened(Dialog::ResumeSession);
    h.feed(&[text("the moving one")]).press("Ctrl+Enter");
    assert!(
        matches!(outside(&h)[..], [Cmd::Resume(id)] if *id == fid(MOVING)),
        "{:?}",
        h.cmds
    );

    let mut h = opened(Dialog::EditConfig);
    h.press("Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    h.press("Ctrl+Enter");
    assert!(
        matches!(outside(&h)[..], [Cmd::ConfigureWithClaude(None)]),
        "{:?}",
        h.cmds
    );

    let mut h = opened(Dialog::NewSession);
    h.feed(&[text("fix the retry loop")]).press("Ctrl+Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(layer(&h), Some(Layer::Dialog(Dialog::NewSession)));
}

/// Task 6.2, readings of `stage/commit.rs`: an archive is an advance and stops nothing; a
/// skipped request has none of the request's keys; a reply to a pending ask turns its
/// answer keys off (T3).
#[test]
fn commit_readings_hold() {
    let mut h = staged(Scope::HostedYesNo, "a Ctrl+Enter");
    assert!(matches!(outside(&h)[..], [Cmd::Archive(id)] if *id == fid(ASK_YES_NO)));
    assert_ne!(on_stage(&h), Some(fid(ASK_YES_NO)), "archive is an advance");
    assert_eq!(
        h.fx.state.stage_vm.hold_until, None,
        "the person's act: no hold"
    );
    h.press("Esc");
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)), "Esc goes back to it");

    let mut h = staged(Scope::RunLocally, "Shift+X Ctrl+Enter");
    assert_ne!(h.kscope(), KScope::Object(ObjectKind::RunLocally));
    h.press("Shift+S").press("Ctrl+Enter").press("i");
    assert!(h.cmds.is_empty() && field(&h).is_none(), "{:?}", h.cmds);

    // `Shift+S` twice: one shell, the command pasted once.
    let h = staged(Scope::RunLocally, "Shift+S Ctrl+Enter Shift+S Ctrl+Enter");
    assert_eq!(outside(&h).len(), 1, "{:?}", h.cmds);
    assert_eq!(h.fx.state.shells.tabs(&fid(ASK_AWAY_2)).len(), 1);

    let mut h = stage(Scope::HostedYesNo);
    h.press("i").feed(&[text("no, wait")]).press("Ctrl+Enter");
    assert_eq!(outside(&h).len(), 1, "{:?}", h.cmds);
    h.press("y").press("Enter");
    assert!(
        answers(&h).is_empty(),
        "an answer after a reply: {:?}",
        h.cmds
    );
}

// ---------------------------------------------------------------------------------------
// I8: Alt+X asks when a job runs (§10 "Shell tabs")
// ---------------------------------------------------------------------------------------

/// Shows `tab` in the pane of session `id`, with the keys at Neil (as after
/// `Ctrl+Shift+T`).
fn show_tab(h: &mut Harness, id: &SessionId, tab: TermTab) {
    neil_ui::shells::select(&mut h.fx.state, id, tab);
    h.fx.state.stage_vm.panes[0].tab = tab;
    h.fx.state.mode = Mode::Normal;
}

/// The hosted yes / no ask on the stage with one shell tab shown; `job`: what the
/// terminal backend reports about a job in it. Returns the tab's number.
fn with_shell(job: neil_ui::shells::Job) -> (Harness, u8) {
    let mut h = stage(Scope::HostedYesNo);
    let id = fid(ASK_YES_NO);
    let v = h.fx.views[h.at(ASK_YES_NO)].clone();
    let opened = neil_ui::shells::open(&mut h.fx.state, &v, String::new());
    let n = match opened[..] {
        [Cmd::Local(LocalCmd::Open { n, .. })] => n,
        ref o => panic!("{o:?}"),
    };
    use neil_ui::shells::Job;
    let tab = h.fx.state.shells.get_mut(&id, n).unwrap();
    assert_eq!(tab.job, Job::Unknown, "a new shell: nothing is known yet");
    tab.job = job;
    show_tab(&mut h, &id, TermTab::Shell(n));
    (h, n)
}

fn closes(h: &Harness) -> Vec<(&SessionId, u8)> {
    (h.cmds.iter())
        .filter_map(|(_, c)| match c {
            Cmd::Local(LocalCmd::Close { for_id, n }) => Some((for_id, *n)),
            _ => None,
        })
        .collect()
}

/// I8, §10: `Alt+T` opens an empty shell with no command. `Alt+X` closes a shell that is
/// idle at once; with a running job it opens the confirm "End shell n and its running
/// job?", which only `Ctrl+Enter` accepts (T2). It never closes the agent tab, and a
/// watched session has neither key. The job flag is a view-model (`ShellTab::job`).
#[test]
fn alt_x_asks_when_a_job_runs() {
    use neil_ui::shells::Job;
    let id = fid(ASK_YES_NO);
    // `Alt+T`: one empty shell, its tab in the pane.
    let mut h = stage(Scope::HostedYesNo);
    h.press("Alt+T");
    let n = match h.cmds.iter().map(|(_, c)| c).collect::<Vec<_>>()[..] {
        [
            Cmd::Local(LocalCmd::Open {
                for_id, n, command, ..
            }),
        ] => {
            assert_eq!(for_id, &id);
            assert!(command.is_empty(), "Alt+T pasted {command:?}");
            *n
        }
        ref o => panic!("Alt+T did {o:?}"),
    };
    assert_eq!(h.fx.state.stage_vm.panes[0].tab, TermTab::Shell(n));
    assert_eq!(h.fx.state.shells.selected(&id), TermTab::Shell(n));

    // Idle at its prompt: closed at once, no confirm.
    let (mut h, n) = with_shell(Job::Idle);
    h.press("Alt+X");
    assert_eq!(closes(&h), [(&id, n)], "{:?}", h.cmds);
    assert_eq!(confirm(&h), None);
    assert!(h.fx.state.shells.tabs(&id).is_empty());
    assert_eq!(h.fx.state.stage_vm.panes[0].tab, TermTab::Agent);
    assert_eq!(outside(&h).len(), 1, "only the shell ended: {:?}", h.cmds);

    // A job runs: the confirm, and nothing ends.
    let asked = || {
        let (mut h, n) = with_shell(Job::Running);
        h.press("Alt+X");
        (h, n)
    };
    let (mut h, n) = asked();
    assert_eq!(confirm(&h), Some(Confirm::EndShell(n)));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(h.fx.state.shells.tabs(&id).len(), 1);
    assert_eq!(
        confirm_text(&h).as_deref(),
        Some(format!("End shell {n} and its running job?").as_str())
    );
    h.feed(&[repeat("Ctrl+Enter")]);
    assert!(h.cmds.is_empty() && confirm(&h).is_some(), "a repeat event");
    h.press("Ctrl+Enter");
    assert!(committed(&h, &Confirm::EndShell(n), &id), "{:?}", h.cmds);
    assert!(h.fx.state.shells.tabs(&id).is_empty() && confirm(&h).is_none());
    // Not known (no feed yet): it asks as for a running job, and one chord ends nothing.
    let (mut h, n) = with_shell(Job::Unknown);
    h.press("Alt+X");
    assert_eq!(confirm(&h), Some(Confirm::EndShell(n)));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(h.fx.state.shells.tabs(&id).len(), 1);
    h.press("y").press("Alt+X").press("Ctrl+Enter");
    assert!(committed(&h, &Confirm::EndShell(n), &id), "{:?}", h.cmds);
    // Terminate ends the shells too: the pane is back on the agent tab.
    let (mut h, _) = with_shell(Job::Idle);
    h.press("X").press("Ctrl+Enter");
    assert!(h.fx.state.shells.tabs(&id).is_empty(), "{:?}", h.cmds);
    assert_eq!(h.fx.state.stage_vm.panes[0].tab, TermTab::Agent);
    // T2: no other key ends it, `Alt+X` again and `Enter` included.
    for k in CLOSERS {
        let (mut h, _) = asked();
        h.press(k);
        assert_eq!(confirm(&h), None, "Alt+X {k}");
        assert!(h.cmds.is_empty(), "Alt+X {k} did {:?}", h.cmds);
        assert_eq!(h.fx.state.shells.tabs(&id).len(), 1, "Alt+X {k}");
        assert!(!locked(&h), "Alt+X {k}");
        h.press("Ctrl+Enter");
        assert!(h.cmds.is_empty(), "Alt+X {k} Ctrl+Enter did {:?}", h.cmds);
    }
    // No typed word ends the shell. The first key closes the confirm and counts as the
    // key it is (T2), so after a safe key the rest is on the answer path (`/y⏎` sends
    // its answer, as in `confirm_accepts_ctrl_enter_only_and_closes_on_any_other_key`).
    // Nothing else leaves.
    for (word, _) in WORDS {
        let (mut h, _) = asked();
        h.feed(&[text(word)]);
        let mut rest = word.chars();
        let first = rest.next().map(String::from).unwrap_or_default();
        let rest = rest.as_str();
        let sends = SAFE_KEYS.contains(&first.as_str())
            && WORDS.contains(&(rest, Sends::Answer))
            && answers_on(rest) == Scope::HostedYesNo;
        let out = outside(&h);
        assert!(closes(&h).is_empty(), "{word:?}");
        assert_eq!(out.len(), usize::from(sends), "{word:?}: {out:?}");
        assert_eq!(answers(&h).len(), out.len(), "{word:?}: {out:?}");
        let (mut h, _) = with_shell(Job::Running);
        h.feed(&[text(word)]);
        assert!(closes(&h).is_empty(), "{word:?} with no confirm");
    }

    // The agent tab and the history tab are never closed by it, job or not.
    for tab in [TermTab::Agent, TermTab::History] {
        for job in [Job::Idle, Job::Running, Job::Unknown] {
            let (mut h, _) = with_shell(job);
            show_tab(&mut h, &id, tab);
            h.press("Alt+X").press("Ctrl+Enter");
            assert!(h.cmds.is_empty(), "{tab:?}: {:?}", h.cmds);
            assert_eq!(confirm(&h), None, "{tab:?}");
            assert_eq!(h.fx.state.shells.tabs(&id).len(), 1, "{tab:?}");
        }
    }
    let mut h = stage(Scope::HostedYesNo);
    h.press("Alt+X").press("Ctrl+Enter");
    assert!(
        h.cmds.is_empty() && confirm(&h).is_none(),
        "no shell: {:?}",
        h.cmds
    );

    // A watched session has no shell keys (§7.5).
    let h = staged(Scope::AwayAsk, "Alt+T Alt+X Ctrl+Enter");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(h.term_focus(), None);
}

// ---------------------------------------------------------------------------------------
// I8: the `.` list (§12.3)
// ---------------------------------------------------------------------------------------

fn dot_rows(h: &Harness) -> Vec<neil_ui::stage::DotRow> {
    h.read(neil_ui::stage::dot_rows)
}

fn dot_row(h: &Harness) -> Option<usize> {
    h.fx.state.stage_vm.dot_row
}

/// I8, §12.3: `.` opens with no row chosen. `Up`, `Down` or a click choose a row.
/// `Enter` acts only on a chosen row and only directly after `Up`, `Down` or a click; it
/// presses that row's key, which for an outside act opens its confirm. The list holds no
/// answer key and no `Enter` send.
#[test]
fn dot_list_enter_needs_a_chosen_row() {
    let sc = Scope::Moving;
    let id = fid(MOVING);
    let object = stage(sc).kscope();
    assert_eq!(object, KScope::Object(ObjectKind::HostedSession));
    let h = staged(sc, ".");
    assert_eq!(layer(&h), Some(Layer::DotList));
    assert_eq!(dot_row(&h), None, "the list opens with no row chosen");
    let rows = dot_rows(&h);
    assert!(!rows.is_empty(), "the list has the keys of the object");
    for r in &rows {
        assert_eq!(object.resolve(&r.chord), Some(r.action), "{:?}", r.chord);
    }
    let at = (rows.iter())
        .position(|r| *r.action == skeys::act::TERMINATE)
        .expect("terminate… is a row");
    let down = "Down ".repeat(at + 1);
    let chosen = |then: &str| staged(sc, &format!(". {down}{then}"));
    // A window focus gain asks for its cloud check (§7.4, task 6.4): no act of a key.
    let idle = |h: &Harness, what: &str| {
        assert!(acts(h).is_empty(), "{what}: {:?}", h.cmds);
        assert!(confirm(h).is_none() && field(h).is_none(), "{what}");
        assert_eq!(on_stage(h), Some(id.clone()), "{what}");
    };

    // No row chosen: `Enter` does nothing, however often.
    for stream in [
        ". Enter",
        ". Enter Enter",
        "Space . Enter",
        ". . Enter",
        ". Esc Enter",
    ] {
        idle(&staged(sc, stream), stream);
    }
    assert_eq!(dot_row(&chosen("")), Some(at));

    // A chosen row, `Enter` directly after `Down`: the row's key is pressed. For an
    // outside act that is its confirm, nothing more.
    let mut h = chosen("Enter");
    assert_eq!(
        confirm(&h),
        Some(Confirm::Terminate),
        "Enter presses the row's key"
    );
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(layer(&h), None, "the list closed");
    h.press("Ctrl+Enter");
    assert!(committed(&h, &Confirm::Terminate, &id), "{:?}", h.cmds);
    // The next `Enter` closes that confirm (T2).
    idle(&chosen("Enter Enter"), "Enter Enter");

    // Directly after `Up`, and after a click on the row.
    if at + 1 < rows.len() {
        let h = chosen("Down Up Enter");
        assert_eq!(confirm(&h), Some(Confirm::Terminate), "after Up");
    }
    let mut h = staged(sc, ".");
    h.feed(&[Key::Click(Click::DotRow(at))]);
    assert_eq!(
        layer(&h),
        Some(Layer::DotList),
        "a click on a row keeps the list"
    );
    assert_eq!(dot_row(&h), Some(at));
    h.press("Enter");
    assert_eq!(confirm(&h), Some(Confirm::Terminate), "after a click");

    // After anything else `Enter` is dropped: a text key, a chord, a key without text, a
    // repeat event, a focus change.
    for then in [
        "Space Enter",
        ". Enter",
        "x Enter",
        "Space . Enter",
        "Tab Enter",
        "Alt+B Enter",
        "Enter*",
        "blur focus Enter",
        "blur focus +900 Enter",
        "Esc Enter",
    ] {
        idle(&chosen(then), then);
    }
    let mut h = staged(sc, ".");
    h.feed(&[Key::Click(Click::DotRow(at)), key("Space"), key("Enter")]);
    idle(&h, "click Space Enter");

    // `Esc` closes the list; it opens again with no row chosen.
    let h = chosen("Esc");
    assert_eq!((layer(&h), dot_row(&h)), (None, None));
    assert_eq!(dot_row(&chosen("Esc .")), None);

    // No row answers and no row is `Enter` send: on a hosted ask no stream of `.`,
    // `Down`s and `Enter` sends an answer or commits anything.
    for sc in [Scope::HostedYesNo, Scope::HostedNumbered] {
        let rows = dot_rows(&staged(sc, "."));
        assert!(!rows.is_empty(), "{sc:?}");
        for (i, r) in rows.iter().enumerate() {
            let a = r.action;
            assert!(
                *a != skeys::act::ANSWER_SELECT && *a != skeys::act::ANSWER_ENTER,
                "{sc:?}: the list holds {}",
                a.name
            );
            let h = staged(sc, &format!(". {}Enter", "Down ".repeat(i + 1)));
            assert!(answers(&h).is_empty(), "{sc:?} row {i}");
            let bad = |e: &Effect| matches!(e, Effect::Answer | Effect::OutsideOrDestroy);
            assert!(!h.effects().iter().any(bad), "{sc:?} row {i}: {:?}", h.cmds);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Task 6.7: `w`, `b`, `f` start a session on it…, the last line of the `.` list, S3
// ---------------------------------------------------------------------------------------

fn why(h: &Harness) -> Option<neil_ui::stage::Why> {
    h.read(neil_ui::stage::why)
}

/// §12.3 `w`, §6: the why view says why the item is in the queue, in words, from the
/// queue of the last board read. `w` and `Esc` hide it; it goes with the item. It has
/// no outside effect, and `w` is a text key: no answer follows it (T3).
#[test]
fn why_view_says_why_the_item_is_in_the_queue() {
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        let what = format!("{sc:?} f2={f2}");
        let h = sc.start(Layout::Stage, f2);
        assert_eq!(why(&h), None, "{what}: shown before `w`");
        if h.kscope().resolve(&kchord("w")) != Some(&skeys::act::WHY) {
            // The run-locally request has its own keys only.
            assert_eq!(h.kscope(), KScope::Object(ObjectKind::RunLocally), "{what}");
            continue;
        }
        let mut h = staged_on(sc, f2, "w");
        let w = why(&h).unwrap_or_else(|| panic!("{what}: `w` shows the why view"));
        assert!(h.cmds.is_empty(), "{what}: {:?}", h.cmds);
        let id = fid(sc.session().unwrap());
        let q = &h.fx.state.stage.queue.items;
        let at = q.iter().position(|i| i.key.id == id.as_str());
        match at {
            Some(at) => {
                assert!(w.head.starts_with("here because: "), "{what}: {w:?}");
                let place = format!("{} of {} in the queue", at + 1, q.len());
                assert_eq!(w.lines.first(), Some(&place), "{what}");
                assert_eq!(w.head.contains('≥'), q[at].wait_at_least, "{what}: {w:?}");
            }
            None => assert_eq!(w.head, "not in the queue", "{what}"),
        }
        assert!(!w.lines.is_empty(), "{what}");
        // No word of I19 on a watched object, and no text of the session (I10).
        let m = &h.fx.meta[h.index[&id]];
        for t in std::iter::once(&w.head).chain(&w.lines) {
            if m.watched {
                assert_eq!(says_live(t), None, "{what}: {t:?}");
            }
            if let Some(a) = &m.ask {
                assert!(!t.contains(&a.question), "{what}: {t:?}");
            }
        }
        // `w` again hides it; `Esc` hides it and goes nowhere; another item has none.
        h.press("w");
        assert_eq!(why(&h), None, "{what}: w w");
        let mut h = staged_on(sc, f2, "Down Esc w");
        let (shown, back) = (object(&h), back_len(&h));
        assert!(why(&h).is_some(), "{what}");
        h.press("Esc");
        assert_eq!(why(&h), None, "{what}: Esc hides it");
        assert_eq!(
            (object(&h), back_len(&h)),
            (shown.clone(), back),
            "{what}: Esc"
        );
        h.press("w").press("Down");
        assert!(why(&h).is_none() || object(&h) == shown, "{what}: Down");
        // Whatever follows it: nothing leaves.
        let h = staged_on(sc, f2, "w y Enter w 2 Enter w Enter Ctrl+Enter");
        assert!(outside(&h).is_empty(), "{what}: {:?}", h.cmds);
    }
    // The oldest ask says so; a younger one says its wait and the weight of its kind.
    let h = staged(Scope::AwayAsk, "w");
    let head = why(&h).unwrap().head;
    assert!(head.starts_with("here because: oldest ask (≥ "), "{head}");
    let h = staged(Scope::HostedNumbered, "w");
    let head = why(&h).unwrap().head;
    assert!(
        head.starts_with("here because: ask, waited ") && head.ends_with("(asks weigh 4×)"),
        "{head}"
    );
}

/// A harness with browser checks on (`integrations.narro`), the hosted moving session on
/// the stage.
fn with_browser_checks() -> Harness {
    let mut h = stage(Scope::Moving);
    let narro = h.cfg.integrations.narro.as_mut();
    narro.expect("the example config has the block").enabled = true;
    h
}

/// §12.3 `b`, §12.5, T1: browser check… is a field of a hosted session; `Enter` is a new
/// line, `Esc` keeps the draft, only `Ctrl+Enter` runs the check, by classic's command,
/// on the URL in the field. With browser checks off the key opens nothing.
#[test]
fn browser_check_field_runs_the_classic_check_by_ctrl_enter() {
    const URL: &str = "http://localhost:3000/demo";
    let id = fid(MOVING);
    let row = |h: &Harness| {
        let rows = dot_rows(h);
        rows.iter().any(|r| *r.action == skeys::act::BROWSER_CHECK)
    };
    // Off (the example config): no field, no row, nothing runs, and no lock (`b` is a
    // key of the session).
    let mut h = staged(Scope::Moving, "b");
    assert!(field(&h).is_none() && !locked(&h));
    h.feed(&[text(URL)]).press("Ctrl+Enter");
    assert!(outside(&h).is_empty(), "{:?}", h.cmds);
    assert!(!row(&staged(Scope::Moving, ".")));

    let mut h = with_browser_checks();
    assert!(row(&h), "on: the `.` list has the row");
    h.press("b");
    let f = field(&h).expect("b opens the field");
    assert_eq!((f.what, f.buf.as_str()), (FieldUse::BrowserCheck, ""));
    assert_eq!(h.kscope(), KScope::Field(FieldKind::Reply));
    h.feed(&[text(URL), key("Enter")]);
    assert!(h.cmds.is_empty(), "Enter is a new line: {:?}", h.cmds);
    h.press("Esc").press("Ctrl+Enter");
    assert!(h.cmds.is_empty() && field(&h).is_none(), "{:?}", h.cmds);
    h.press("b");
    let kept = field(&h).map(|f| f.buf.to_string());
    assert_eq!(kept, Some(format!("{URL}\n")), "the draft is kept");
    h.feed(&[repeat("Ctrl+Enter")]);
    assert!(h.cmds.is_empty(), "a repeat event ran {:?}", h.cmds);
    h.press("Ctrl+Enter");
    let ran = h.last_cmds();
    assert!(
        matches!(ran[..], [Cmd::Narro { id: i, kind: neil_narro::CheckKind::UiTest, url }]
            if *i == id && url == URL),
        "{ran:?}"
    );
    assert!(field(&h).is_none(), "the field closed");
    // The next check starts from that URL, as in classic.
    h.press("b");
    assert_eq!(field(&h).map(|f| f.buf.to_string()).as_deref(), Some(URL));
    // More than one word is no URL: nothing runs, the draft stays.
    let mut h = with_browser_checks();
    h.press("b")
        .feed(&[text("see the page")])
        .press("Ctrl+Enter");
    assert!(h.cmds.is_empty() && field(&h).is_some(), "{:?}", h.cmds);
    // No typed word runs a check.
    for (word, _) in WORDS {
        let mut h = with_browser_checks();
        h.press("b").feed(&[text(word)]);
        assert!(h.cmds.is_empty(), "{word:?}: {:?}", h.cmds);
    }
    // A watched session has no `b` (§7.5).
    let mut h = stage(Scope::AwayAsk);
    h.cfg.integrations.narro.as_mut().unwrap().enabled = true;
    h.press("b").press("Ctrl+Enter");
    assert!(h.cmds.is_empty() && field(&h).is_none(), "{:?}", h.cmds);
}

fn spawns(h: &Harness) -> Vec<&neil_orchestrator::SpawnRequest> {
    (h.cmds.iter())
        .filter_map(|(_, c)| match c {
            Cmd::Spawn(r) => Some(r),
            _ => None,
        })
        .collect()
}

/// §12.3 `f` on a pull request and a run, §7.5 and §7.6 on a failed watched session with
/// a pull request: start a session on it… is a field; only `Ctrl+Enter` starts, by
/// classic's new-session command (a new session, not a send route), and the line that
/// names the object is no task alone. Where nothing can start the key opens nothing.
#[test]
fn f_starts_a_session_on_a_pull_request_a_run_and_a_failed_watched_session() {
    const TASK: &str = "fix the failing check";
    // The first pull request of F is in a repository the spawn wizard lists; the second
    // is not; a run of the fixture names no repository.
    let on = |kind: ItemKind, nth: usize| {
        let mut h = Harness::new(Layout::Stage, part(false, MINI, (2, 1, 0)));
        let q = h.fx.state.stage.queue.clone();
        let item = q.items.iter().filter(|i| i.kind == kind).nth(nth).unwrap();
        let o = ObjectRef::of_item(&item.key).unwrap();
        neil_ui::stage::open(&mut h.fx.state, o);
        (h, item.clone())
    };
    let (mut h, item) = on(ItemKind::Pr, 0);
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::PullRequest));
    assert_eq!(item.repo, "acme/api");
    let row = |h: &Harness| {
        let rows = dot_rows(h);
        rows.iter()
            .any(|r| *r.action == skeys::act::START_SESSION_ON)
    };
    assert!(row(&h), "the `.` list has the row");
    h.press("f");
    let f = field(&h).expect("f opens the field");
    assert_eq!(f.what, FieldUse::StartSession);
    let note = f.buf.to_string();
    assert!(
        note.contains(&item.key.id) && note.contains(&item.title) && note.ends_with('\n'),
        "the field names the pull request: {note:?}"
    );
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    // The line alone is no task; text and `Enter` stay in the field.
    h.press("Ctrl+Enter");
    assert!(h.cmds.is_empty() && field(&h).is_some(), "{:?}", h.cmds);
    for (word, _) in WORDS {
        let (mut h, _) = on(ItemKind::Pr, 0);
        h.press("f").feed(&[text(word)]);
        assert!(h.cmds.is_empty(), "{word:?}: {:?}", h.cmds);
        assert!(field(&h).is_some(), "{word:?} closed the field");
    }
    h.feed(&[text(TASK), key("Enter"), repeat("Ctrl+Enter")]);
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    h.press("Esc").press("Ctrl+Enter").press("f");
    assert!(h.cmds.is_empty(), "a closed field started {:?}", h.cmds);
    h.press("Ctrl+Enter");
    let (out, started) = (outside(&h), spawns(&h));
    assert_eq!(out.len(), 1, "one command: {out:?}");
    let [r] = started[..] else {
        panic!("Ctrl+Enter starts one session: {:?}", h.cmds);
    };
    assert_eq!(r.repo.as_ref().map(|r| r.as_str()), Some("acme/api"));
    assert_eq!(r.task, format!("{}\n{TASK}", note.trim()), "the draft");
    assert_eq!((r.location, &r.parent, &r.dir), (None, &None, &None));
    assert!(field(&h).is_none(), "the field closed");
    h.feed(&[key("Ctrl+Enter"), repeat("Ctrl+Enter")]);
    assert_eq!(spawns(&h).len(), 1, "started twice");

    // Nothing can start: the key opens nothing, the list has no row, nothing leaves.
    for (kind, nth) in [(ItemKind::Pr, 1), (ItemKind::Run, 0)] {
        let (mut h, item) = on(kind, nth);
        assert!(!row(&h), "{kind:?}: a row for {:?}", item.repo);
        h.press("f").feed(&[text(TASK)]).press("Ctrl+Enter");
        assert!(field(&h).is_none(), "{kind:?}");
        assert!(outside(&h).is_empty(), "{kind:?}: {:?}", h.cmds);
    }

    // A watched session: `f` is no key of it (§7.5) until it failed, or its checks did,
    // and it has a pull request (§7.6).
    let watched = |fail: bool, pr: Option<&str>| {
        let mut h = Scope::MovingLast.start(Layout::Stage, true);
        let v = &mut h.fx.views[h.index[&fid(MOVING_LAST)]];
        if fail {
            v.facts.state = "cloud_failed".into();
        }
        v.prs = (pr.iter())
            .map(|repo| neil_board::PrView {
                repo: repo.to_string(),
                number: 7,
                light: neil_core::Light::Red,
                stage: "ci_failed".into(),
            })
            .collect();
        h
    };
    for (fail, pr) in [(false, None), (true, None), (true, Some("acme/web"))] {
        let mut h = watched(fail, pr);
        let what = format!("failed={fail} pr={pr:?}");
        assert_eq!(
            h.kscope(),
            KScope::Object(ObjectKind::WatchedSession),
            "{what}"
        );
        h.press("f").feed(&[text(TASK)]).press("Ctrl+Enter");
        assert!(field(&h).is_none() && h.cmds.is_empty(), "{what}");
    }
    // Failed checks on its pull request are enough (§7.6 row 3).
    for fail in [true, false] {
        let mut h = watched(fail, Some("acme/api"));
        let ks = h.kscope();
        assert_eq!(ks, KScope::Object(ObjectKind::WatchedFailed));
        // I19: still a watched object.
        for a in ks.bindings().iter().filter_map(|b| b.action) {
            assert!(!a.needs.stream && !a.needs.send && !a.terminal_focus);
            assert_eq!(says_live(a.label), None, "{}", a.name);
        }
        assert!(row(&h));
        h.press("f");
        let f = field(&h).expect("f opens the field");
        assert_eq!(f.what, FieldUse::StartSession);
        assert_eq!(says_live(f.buf.as_str()), None);
        h.feed(&[text(TASK)]).press("Ctrl+Enter");
        let started = spawns(&h);
        let [r] = started[..] else {
            panic!("Ctrl+Enter starts one session: {:?}", h.cmds);
        };
        assert_eq!(outside(&h).len(), 1, "a new session, no send: {:?}", h.cmds);
        assert_eq!(r.repo.as_ref().map(|r| r.as_str()), Some("acme/api"));
        assert!(r.task.ends_with(TASK), "{:?}", r.task);
        // Where the session ran, as classic's follow-up.
        assert_eq!(r.location, Some(neil_core::Location::Cloud));
    }
}

/// §2.1 key rule: the `.` list ends with one dim line that says why keys are missing. On
/// a watched object it has no word of I19.
#[test]
fn dot_list_ends_with_why_keys_are_missing() {
    let note = |h: &Harness| h.read(neil_ui::stage::dot_note);
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        let h = staged_on(sc, f2, ".");
        let id = fid(sc.session().unwrap());
        let v = &h.fx.views[h.index[&id]];
        let n = note(&h);
        if h.fx.meta[h.index[&id]].watched {
            let n = n.unwrap_or_else(|| panic!("{sc:?} f2={f2}: a watched object says why"));
            assert_eq!(says_live(&n), None, "{sc:?}: {n:?}");
            assert_eq!(n, "No shell here: this session runs on claude.ai");
        } else if v.prs.is_empty() {
            assert_eq!(n.as_deref(), Some("No pull request yet"), "{sc:?}");
            let rows = dot_rows(&h);
            let open = |r: &neil_ui::stage::DotRow| *r.action == skeys::act::OPEN_ELSEWHERE;
            assert!(!rows.iter().any(open), "{sc:?}: `o` with no pull request");
        } else {
            assert_eq!(n, None, "{sc:?}");
        }
        // Every row is a key that is drawn with its words, once.
        let rows = dot_rows(&h);
        let chords: BTreeSet<String> = rows.iter().map(|r| skeys::chord_text(&r.chord)).collect();
        assert_eq!(chords.len(), rows.len(), "{sc:?}: a chord twice");
        assert!(rows.iter().all(|r| !r.action.label.is_empty()), "{sc:?}");
    }
}

/// S3 (spec §19.1) as a key count on the reducer: `i`, 10 characters, `Ctrl+Enter` = 12,
/// and the reply left once, through the guard of the last press.
#[test]
fn scenario_s3_replays_on_the_reducer() {
    const REPLY: &str = "use redis.";
    assert_eq!(REPLY.chars().count(), 10);
    let mut h = stage(Scope::HostedYesNo);
    let n = h.steps.len();
    h.press("i").feed(&[text(REPLY)]).press("Ctrl+Enter");
    assert_eq!(h.steps.len() - n, 12, "S3 is 12 keys");
    let id = fid(ASK_YES_NO);
    assert!(
        matches!(h.last_cmds()[..], [Cmd::SendLine { guard, line }]
            if guard.session_id == id && line == REPLY),
        "{:?}",
        h.cmds
    );
    assert_eq!(outside(&h).len(), 1, "{:?}", h.cmds);
    assert!(field(&h).is_none() && answers(&h).is_empty());
}

// ---------------------------------------------------------------------------------------
// I17: no false all-clear (§17 rows 1 to 7)
// ---------------------------------------------------------------------------------------

/// The age of the last good check per source, in seconds; `None`: never checked.
fn checked(fx: &mut Fixture, cloud: Option<i64>, github: Option<i64>) {
    fx.state.source_as_of = SourceAsOf {
        cloud: cloud.map(|a| NOW - a),
        github: github.map(|a| NOW - a),
    };
}

/// The queue after a change of the filters, and the stage without an item.
fn clear_of(fx: &mut Fixture) -> Option<clear::ClearVm> {
    neil_ui::stage::queue::refresh(&mut fx.state, &fx.views, NOW);
    clear::clear_vm(&fx.state, NOW)
}

/// The mode word the Line shows for a stage without an item.
fn line_word(fx: &Fixture) -> String {
    use neil_ui::stage::line;
    line::line_vm(&fx.state, Some(line::StageKind::Clear), None).mode
}

const FRESH: i64 = 12;
const OLD: i64 = 400;

/// I6 (task 6.5): an item that arrives while the all-clear stage is in front of the person
/// (a board refresh puts an item into the empty queue) takes the stage and starts the
/// 0.8 s hold; the first start of the window does not (task 5.4).
#[test]
fn item_arriving_on_the_all_clear_stage_starts_the_hold() {
    let arrive = |seen_clear: bool| {
        let mut fx = hosted_asks();
        let full = fx.state.stage.queue.clone();
        fx.state.stage.queue = Default::default();
        let mut h = Harness::new(Layout::Stage, fx);
        if seen_clear {
            h.feed(&[Key::Advance(0)]);
            assert!(h.fx.state.stage_vm.panes.is_empty(), "the stage is clear");
        }
        h.fx.state.stage.queue = full;
        h.feed(&[Key::Advance(100)]);
        assert!(!h.fx.state.stage_vm.panes.is_empty(), "the stage took it");
        h
    };
    let mut h = arrive(true);
    assert!(h.fx.state.stage_vm.hold_until.is_some(), "the hold runs");
    h.press("y Enter 1 Enter");
    assert!(answers(&h).is_empty(), "an answer left inside the hold");
    h.feed(&[Key::Advance(800)]);
    assert_eq!(h.fx.state.stage_vm.hold_until, None);
    // The first start has no hold.
    let h = arrive(false);
    assert_eq!(h.fx.state.stage_vm.hold_until, None);
}

/// §17 rows 4 and 5: the keys the stage names are drawn as start chips and act. `r` asks
/// the cloud source for one check (the limiter of §11 holds it); `o` opens the fix of the
/// cloud list (the guide with its checks). A key the state does not name is not bound.
#[test]
fn rows_4_and_5_name_r_and_o_and_they_act() {
    let down = || {
        let mut fx = part(true, &[MOVING, MOVING_LAST, QUIET], (0, 0, 0));
        checked(&mut fx, Some(OLD), Some(FRESH));
        neil_ui::stage::queue::refresh(&mut fx.state, &fx.views, NOW);
        fx
    };
    let caps = |fx: &Fixture| {
        let vm = clear::clear_screen(&fx.state, NOW).expect("a stage with no item");
        (vm.start.iter().map(|c| c.cap.clone())).collect::<Vec<_>>()
    };
    // Row 5: both keys are drawn.
    let fx = down();
    assert_eq!(caps(&fx), ["o", "r"]);
    let mut h = Harness::new(Layout::Stage, fx);
    h.press("r");
    assert!(
        matches!(h.last_cmds()[..], [Cmd::CloudCheck]),
        "{:?}",
        h.cmds
    );
    // Inside the limiter `r` checks nothing and says so.
    h.press("r");
    assert!(h.last_cmds().is_empty(), "{:?}", h.last_cmds());
    assert!(matches!(notice(&h), Some(Notice::Checked { .. })));
    h.press("o");
    assert!(
        matches!(h.last_cmds()[..], [Cmd::OpenCloudGuide]),
        "{:?}",
        h.last_cmds()
    );
    // A click on the chips is the same act.
    let mut h = Harness::new(Layout::Stage, down());
    h.feed(&[chip("o"), chip("r")]);
    assert!(
        matches!(
            h.cmds.iter().map(|c| &c.1).collect::<Vec<_>>()[..],
            [Cmd::OpenCloudGuide, Cmd::CloudCheck]
        ),
        "{:?}",
        h.cmds
    );
    // Row 4: only `r`; `o` is no key there and does nothing.
    let mut fx = down();
    checked(&mut fx, Some(OLD), Some(OLD));
    neil_ui::stage::queue::refresh(&mut fx.state, &fx.views, NOW);
    assert_eq!(caps(&fx), ["r"]);
    let mut h = Harness::new(Layout::Stage, fx);
    h.press("o");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    h.press("r");
    assert!(matches!(h.last_cmds()[..], [Cmd::CloudCheck]));
    // Row 1: neither key is named, neither acts.
    let mut fx = {
        let mut f = part(false, &[MOVING, REVIEW, QUIET], (0, 0, 0));
        checked(&mut f, Some(FRESH), Some(FRESH));
        f
    };
    neil_ui::stage::queue::refresh(&mut fx.state, &fx.views, NOW);
    assert!(!caps(&fx).iter().any(|c| c == "r" || c == "o"));
    let mut h = Harness::new(Layout::Stage, fx);
    h.press("o").press("r");
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
}

/// I17: the all-clear needs all three: the queue is empty, no filter hides an item, and
/// at least one source was checked. A filter that hides the queue says `Filtered`, and
/// sources that are down say `Stale`; the Line's mode word is the same word.
#[test]
fn no_false_all_clear() {
    const { assert!(OLD > neil_ui::stage::line::STALE_SECS && FRESH < OLD) };
    let quiet = || part(false, &[MOVING, REVIEW, QUIET], (0, 0, 0));
    let is = |fx: &mut Fixture, state: ClearState, row: &str| {
        let vm = clear_of(fx).unwrap_or_else(|| panic!("{row}: the stage has no item"));
        assert!(fx.state.stage.queue.items.is_empty(), "{row}");
        assert_eq!(vm.state, state, "{row}: {vm:?}");
        assert_eq!(line_word(fx), state.word(), "{row}: the Line's mode word");
        assert!(!vm.text.is_empty(), "{row}: never a blank pane");
        vm
    };

    // Row 1: the queue is empty, nothing is hidden, a source was checked.
    let mut fx = quiet();
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let vm = is(&mut fx, ClearState::Clear, "row 1");
    assert_eq!(
        (vm.why, vm.text.as_str()),
        (ClearWhy::Empty, "Nothing needs you.")
    );
    // One checked source is enough.
    checked(&mut fx, None, Some(FRESH));
    assert_eq!(
        is(&mut fx, ClearState::Clear, "row 1, github only").why,
        ClearWhy::Empty
    );

    // Row 7: no sessions at all.
    let mut fx = part(false, &[], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let vm = is(&mut fx, ClearState::Clear, "row 7");
    assert_eq!(
        (vm.why, vm.text.as_str()),
        (ClearWhy::NoSessions, "No sessions yet.")
    );

    // Row 2: the profile filter hides the whole queue.
    let mut fx = mini(false);
    checked(&mut fx, Some(FRESH), Some(FRESH));
    fx.state.stage.profile = Some("nobody".into());
    let vm = is(&mut fx, ClearState::Filtered, "row 2");
    let hidden = fx.state.stage.queue.hidden_profile;
    assert!(hidden > 0);
    let why = ClearWhy::ProfileFilter {
        profile: "nobody".into(),
        hidden,
    };
    assert_eq!(vm.why, why);
    assert!(vm.text.contains("nobody"), "{:?}", vm.text);

    // Row 3: the `here` filter, only away items wait.
    let mut fx = part(false, &[ASK_AWAY, ASK_AWAY_2, MOVING], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    assert!(
        clear_of(&mut fx).is_none(),
        "two asks wait: {:?}",
        fx.state.stage.queue.items
    );
    fx.state.stage.here_only = true;
    let vm = is(&mut fx, ClearState::Filtered, "row 3");
    assert_eq!(fx.state.stage.queue.hidden_here, 2);
    assert_eq!(vm.why, ClearWhy::HereFilter { away: 2 });
    assert!(vm.text.contains('2'), "{:?}", vm.text);

    // Row 4: all sources down. One old source that is the only one known is all of them.
    for (cloud, github) in [(Some(OLD), Some(OLD)), (Some(OLD), None), (None, Some(OLD))] {
        let mut fx = quiet();
        checked(&mut fx, cloud, github);
        let vm = is(&mut fx, ClearState::Stale, "row 4");
        assert_eq!(vm.why, ClearWhy::SourcesDown, "{cloud:?} {github:?}");
    }
    // `Stale` wins over `Filtered`.
    let mut fx = mini(false);
    checked(&mut fx, Some(OLD), Some(OLD));
    fx.state.stage.profile = Some("nobody".into());
    is(&mut fx, ClearState::Stale, "row 4 with a filter");

    // Row 5: the cloud list is down, nothing else waits, cloud sessions are known.
    let mut fx = part(true, &[MOVING, MOVING_LAST, QUIET], (0, 0, 0));
    checked(&mut fx, Some(OLD), Some(FRESH));
    let vm = is(&mut fx, ClearState::Stale, "row 5");
    let watched = fx.state.stage.queue.watched;
    assert!(watched > 0);
    assert_eq!(vm.why, ClearWhy::CloudDown { watched });
    // The same with a cloud source that was never checked: its sessions are unknown.
    checked(&mut fx, None, Some(FRESH));
    let vm = clear_of(&mut fx).expect("no item");
    assert_ne!(vm.state, ClearState::Clear, "cloud never checked: {vm:?}");
    // Nothing was ever checked.
    checked(&mut fx, None, None);
    let vm = clear_of(&mut fx).expect("no item");
    assert_ne!(vm.state, ClearState::Clear, "nothing checked: {vm:?}");

    // Row 6: the cloud list is down and cloud items waited: they stay in the queue.
    let mut fx = mini(false);
    checked(&mut fx, Some(OLD), Some(FRESH));
    assert!(
        clear_of(&mut fx).is_none(),
        "row 6: the items stay on the stage"
    );
    assert!(!fx.state.stage.queue.items.is_empty());
    let line = neil_ui::stage::line::line_vm(&fx.state, None, None);
    assert!(
        line.chips
            .iter()
            .any(|c| c.text.starts_with("stale: cloud")),
        "row 6: {:?}",
        line.chips
    );

    // Every combination: there is a state exactly when the queue shows no item, and
    // `Clear` only with all three.
    let mut seen = BTreeSet::new();
    for seed in 0..120u64 {
        let mut rng = Rng::new(seed);
        let f2 = rng.below(2) == 1;
        let pick: Vec<usize> = (MINI.iter().copied())
            .filter(|_| rng.below(3) == 0)
            .collect();
        let mut fx = part(f2, &pick, (0, 0, 0));
        let age = |rng: &mut Rng| [None, Some(FRESH), Some(OLD)][rng.below(3)];
        let (cloud, github) = (age(&mut rng), age(&mut rng));
        checked(&mut fx, cloud, github);
        match rng.below(4) {
            0 => fx.state.stage.profile = Some("nobody".into()),
            1 => fx.state.stage.here_only = true,
            _ => {}
        }
        let vm = clear_of(&mut fx);
        let q = fx.state.stage.queue.clone();
        let what = format!("seed {seed}: {vm:?}, cloud {cloud:?}, github {github:?}");
        assert_eq!(vm.is_some(), q.items.is_empty(), "{what}");
        let Some(vm) = vm else { continue };
        seen.insert(vm.state.word());
        assert_eq!(line_word(&fx), vm.state.word(), "{what}");
        if vm.state == ClearState::Clear {
            assert_eq!(q.hidden, 0, "{what}: a filter hides items");
            assert_eq!(q.all.total, 0, "{what}: items wait");
            assert!(
                [cloud, github].contains(&Some(FRESH)),
                "{what}: no source was checked"
            );
            assert!(
                q.watched == 0 || cloud == Some(FRESH),
                "{what}: watched sessions and no cloud check"
            );
        }
        if q.hidden > 0 {
            assert_ne!(vm.state, ClearState::Clear, "{what}");
        }
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

// ---------------------------------------------------------------------------------------
// I19: a watched object has no key for a stream or a send route, and no such word
// ---------------------------------------------------------------------------------------

/// The scopes whose session is watched, with their fixture.
fn watched_runs() -> Vec<(Scope, bool)> {
    let mut v = runs(SESSION_SCOPES.iter().copied());
    v.retain(|(sc, f2)| pool(*f2).meta[sc.session().unwrap()].watched);
    v
}

/// Whether the pane in focus shows a watched session.
fn watched_on_stage(h: &Harness) -> bool {
    on_stage(h).is_some_and(|id| h.index.get(&id).is_some_and(|i| h.fx.meta[*i].watched))
}

/// §7.5: absent, not drawn, not bound on a watched session.
const NOT_WATCHED_KEYS: &[&str] = &[
    "y",
    "n",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "t",
    "b",
    "o",
    "Alt+T",
    "Alt+X",
    "Alt+H",
    "Alt+1",
    "Alt+2",
    "Alt+3",
    "Alt+4",
    "Alt+5",
    "Ctrl+Shift+T",
];

/// I19, §2.1 key rule, §7.5: on the stage a watched session binds no action that needs a
/// stream or a send route, none of the keys of §7.5, and no stream of keys gives it a
/// terminal, a shell or a line sent. The run-locally request keeps `i`, `Shift+S` and
/// `Shift+X`, which are its own.
#[test]
fn watched_object_offers_no_stream_or_send_action() {
    let runs = watched_runs();
    assert!(runs.len() >= 4, "{runs:?}");
    let mut kinds = BTreeSet::new();
    for &(sc, f2) in &runs {
        let what = format!("{sc:?} f2={f2}");
        let h = sc.start(Layout::Stage, f2);
        assert!(watched_on_stage(&h), "{what}");
        let ks = h.kscope();
        let KScope::Object(kind) = ks else {
            panic!("{what}: {ks:?}");
        };
        let run_locally = kind == ObjectKind::RunLocally;
        assert!(kind.is_watched() || run_locally, "{what}: {kind:?}");
        kinds.insert(kind.name());
        for b in ks.bindings() {
            let Some(a) = b.action else { continue };
            let c = skeys::chord_text(&b.chord);
            assert!(
                !a.needs.stream && !a.needs.send,
                "{what}: {c} is {}",
                a.name
            );
            assert!(!a.terminal_focus, "{what}: {c} gives terminal focus");
        }
        for r in dot_rows(&staged_on(sc, f2, ".")) {
            assert!(
                !r.action.needs.stream && !r.action.needs.send,
                "{what}: `.` row"
            );
            assert_eq!(ks.resolve(&r.chord), Some(r.action), "{what}: `.` row");
        }
        let own: &[&str] = if run_locally {
            &[]
        } else {
            &["i", "Shift+X", "Shift+S"]
        };
        for k in NOT_WATCHED_KEYS.iter().chain(own) {
            assert!(!ks.reserves(&kchord(k)), "{what}: {k} is bound");
            let mut h = sc.start(Layout::Stage, f2);
            h.press(k).press("Ctrl+Enter");
            assert!(h.cmds.is_empty(), "{what}: {k} did {:?}", h.cmds);
            assert_eq!(h.term_focus(), None, "{what}: {k}");
            assert!(confirm(&h).is_none() && field(&h).is_none(), "{what}: {k}");
        }
        // No stream of keys and clicks: while the pane shows a watched session no key
        // gives the keyboard to a terminal, opens a shell, or sends to an agent.
        for seed in 0..6 {
            let s = Stream::Chords.random(&mut Rng::new(600 + seed), 80);
            let mut h = sc.start(Layout::Stage, f2);
            for (at, k) in s.iter().enumerate() {
                let before = watched_on_stage(&h);
                h.feed(std::slice::from_ref(k));
                let fail = || format!("{what} seed {seed}: {}", show(&s[..=at]));
                if before {
                    for c in h.last_cmds() {
                        let bad =
                            runs_or_speaks(c) || matches!(c, Cmd::Local(_) | Cmd::Terminate(_));
                        assert!(!bad, "{c:?}\n  {}", fail());
                    }
                }
                if watched_on_stage(&h) {
                    assert_eq!(h.term_focus(), None, "{}", fail());
                    let tab = h.fx.state.stage_vm.pane().map(|p| p.tab);
                    assert_eq!(tab, Some(TermTab::Agent), "{}", fail());
                }
            }
        }
    }
    assert!(kinds.len() >= 3, "{kinds:?}");
}

/// [`staged`] on F or F2.
fn staged_on(sc: Scope, f2: bool, stream: &str) -> Harness {
    let mut h = sc.start(Layout::Stage, f2);
    h.feed(&evs(stream));
    h
}

/// Registry test 9 (§14.3): every chip that names a key resolves to an enabled command in
/// the scope that has the keyboard, and `Shift+O` only with a related object.
///
/// The chips that exist today and name a key are the rows of the `.` list (§12.3) and the
/// two caps of the card's status line (`Enter` send, `Esc` clear). The chips of the Line
/// (`line::Chip`) name no key; they carry a click target. Phase 7 (the action row, block
/// heads) and phase 12 (the strip) extend this test with their own view-models.
#[test]
fn chips_resolve_to_enabled_commands() {
    let mut rows = 0;
    let (mut related, mut unrelated) = (0, 0);
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        let what = format!("{sc:?} f2={f2}");
        let h = staged_on(sc, f2, "");
        let ks = h.kscope();
        let has_related = sc
            .session()
            .is_some_and(|i| !h.fx.views[h.at(i)].prs.is_empty());
        let list = staged_on(sc, f2, ".");
        for r in dot_rows(&list) {
            rows += 1;
            let c = skeys::chord_text(&r.chord);
            assert_eq!(ks.resolve(&r.chord), Some(r.action), "{what}: chip {c}");
            // Enabled: held back keys and a key the scope does not bind are not chips.
            assert!(!r.action.first_key, "{what}: chip {c} is a first key");
        }
        // `Shift+O` opens the related object in a pane beside (§8): a chip exactly when
        // the session has a pull request (§2.1).
        let shift_o = dot_rows(&list)
            .iter()
            .any(|r| *r.action == skeys::act::RELATED);
        assert_eq!(shift_o, has_related, "{what}: Shift+O chip");
        if has_related {
            related += 1;
        } else {
            unrelated += 1;
        }
        // The card's caps after a selection: `Enter` sends, `Esc` clears; both resolve.
        if matches!(sc, Scope::HostedYesNo | Scope::HostedNumbered) {
            let sel = staged_on(sc, f2, if sc == Scope::HostedYesNo { "y" } else { "2" });
            assert!(matches!(sel.card(), Some(Card::WillSend { .. })), "{what}");
            let ks = sel.kscope();
            assert_eq!(
                ks.resolve(&KeyChord::from_key_name("Enter", false, false, false)),
                Some(&skeys::act::ANSWER_ENTER),
                "{what}: Enter cap"
            );
            assert!(
                ks.resolve(&KeyChord::from_key_name("Escape", false, false, false))
                    .is_some(),
                "{what}: Esc cap"
            );
        }
    }
    assert!(rows >= 20, "{rows} chips");
    assert!(
        related > 0 && unrelated > 0,
        "{related} with, {unrelated} without"
    );
}

/// The word of I19 that `t` says, if one: "live", "tail", "terminal" as whole words.
fn says_live(t: &str) -> Option<&'static str> {
    let low = t.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).collect();
    ["live", "tail", "terminal"].into_iter().find(|w| {
        words
            .iter()
            .any(|x| x == w || x.strip_suffix('s') == Some(w))
    })
}

/// I19, §7: nothing Neil says on a watched object has the words "live", "tail" or
/// "terminal": the words of its keys, its card, its confirms, its `.` list, the notice of
/// a hand-off, the mode word. The archive confirm says that the session keeps running.
#[test]
fn watched_object_never_says_live() {
    assert_eq!(says_live("the Terminal view"), Some("terminal"));
    assert_eq!(says_live("sent · not delivered yet"), None);
    for (sc, f2) in watched_runs() {
        let what = format!("{sc:?} f2={f2}");
        let clean = |t: &str, where_: &str| {
            assert_eq!(says_live(t), None, "{what}: {where_} says {t:?}");
        };
        let h = sc.start(Layout::Stage, f2);
        let ks = h.kscope();
        for a in ks.bindings().iter().filter_map(|b| b.action) {
            clean(a.label, a.name);
        }
        for r in dot_rows(&staged_on(sc, f2, ".")) {
            clean(r.action.label, "the `.` list");
        }
        if let Some(c) = h.card() {
            clean(&c.text(), "the card");
        }
        // The mode word, also after the keys that give a hosted session its terminal.
        for stream in ["", "Alt+Enter", "t", "Alt+T", "Enter"] {
            let mut h = staged_on(sc, f2, stream);
            h.feed(&[Key::Click(Click::Terminal)]);
            let key = on_stage(&h).map(|id| answer::ask_key(&id));
            let line = neil_ui::stage::line::line_vm(
                &h.fx.state,
                Some(neil_ui::stage::line::StageKind::Triage),
                key.as_ref(),
            );
            clean(&line.mode, "the mode word");
            if let Some(n) = notice(&h) {
                let t = n.text(&|t| t.to_string());
                clean(&t, "the notice");
                if matches!(n, Notice::Opened { .. }) {
                    assert!(
                        !t.contains("sent") && !t.contains("delivered"),
                        "{what}: {t:?}"
                    );
                }
            }
        }
        // Its confirms. Archive is in Neil only: the confirm says the session keeps
        // running (§7).
        if ks.resolve(&kchord("a")) == Some(&skeys::act::ARCHIVE) {
            let h = staged_on(sc, f2, "a");
            let t = confirm_text(&h)
                .unwrap_or_else(|| panic!("{what}: the archive confirm has no words"));
            clean(&t, "the archive confirm");
            assert!(t.contains("keeps running"), "{what}: {t:?}");
        }
        if ks.resolve(&kchord("Shift+D")).is_some() {
            let mut h = sc.start(Layout::Stage, f2);
            let i = h.index[&fid(sc.session().unwrap())];
            h.fx.views[i].facts.status = "exited".into();
            h.press("Shift+D");
            let t = confirm_text(&h)
                .unwrap_or_else(|| panic!("{what}: the attach confirm has no words"));
            clean(&t, "the attach confirm");
        }
    }
}

// ---------------------------------------------------------------------------------------
// I20: a cloud check is a command to the source's task, at most one per 30 s
// ---------------------------------------------------------------------------------------

/// The steps that asked for a cloud check: (step, its clock).
fn cloud_checks(h: &Harness) -> Vec<(usize, i64)> {
    (h.cmds.iter())
        .filter(|(_, c)| matches!(c, Cmd::CloudCheck))
        .map(|(step, _)| (*step, h.steps[*step].now_ms))
        .collect()
}

/// The lines of the stage reducer that are code.
fn stage_reducer_code() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/stage");
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
        out.extend(code.map(|l| (name.clone(), l.to_string())));
    }
    out
}

/// I20, §7.4, §11: `r` on a watched object and a window focus gain ask for one cloud
/// check each, as a command to the cloud source's own task (`Cmd::CloudCheck`); the
/// reducer checks nothing itself. One limiter holds both to 30 s apart. `r` inside the
/// limiter starts no check and sets the notice "checked 12s ago · next check at {time}".
#[test]
fn cloud_check_is_off_the_ui_thread_and_30s_apart() {
    // Never in the reducer: it has nothing to wait on, to sleep with or to read from.
    let code = stage_reducer_code();
    assert!(code.len() > 1000 && code.iter().any(|(f, _)| f == "mod.rs"));
    for (file, line) in &code {
        for bad in [
            "thread::sleep",
            "block_on",
            ".await",
            "Instant::now",
            "SystemTime",
            "std::net",
            "std::fs",
            "std::process",
            "spawn(",
        ] {
            assert!(!line.contains(bad), "stage/{file} has {bad}: {line}");
        }
    }

    // `r`: one check, by a command.
    let mut h = stage(Scope::AwayAsk);
    let t0 = h.now_ms;
    h.press("r");
    assert!(
        matches!(h.last_cmds()[..], [Cmd::CloudCheck]),
        "r did {:?}",
        h.cmds
    );
    assert_eq!(h.fx.state.stage_vm.cloud_checked, Some(t0));
    assert_eq!(notice(&h), None);
    // Inside the limiter: no check, the notice, and the key is no stray key.
    h.feed(&evs("+12000 r"));
    assert_eq!(cloud_checks(&h).len(), 1, "{:?}", h.cmds);
    assert_eq!(h.cmds.len(), 1, "{:?}", h.cmds);
    let next_at = (t0 + CLOUD_CHECK_MS) / 1000;
    let want = Notice::Checked { ago_s: 12, next_at };
    assert_eq!(notice(&h), Some(&want));
    let clock = |t: i64| format!("{:02}:{:02}:{:02}", t / 3600 % 24, t / 60 % 60, t % 60);
    assert_eq!(
        want.text(&clock),
        format!("checked 12s ago · next check at {}", clock(next_at))
    );
    assert!(!locked(&h));
    // The numbers were written at the press: time alone does not change the notice.
    h.feed(&evs("+5000"));
    assert_eq!(notice(&h), Some(&want));
    h.feed(&evs("+12999 r"));
    assert_eq!(cloud_checks(&h).len(), 1, "29.999 s after the check");
    // 30 s after the last check `r` checks again, and the old notice is gone.
    h.feed(&evs("+1 r"));
    assert_eq!(cloud_checks(&h).len(), 2, "{:?}", h.cmds);
    assert_eq!(h.fx.state.stage_vm.cloud_checked, Some(t0 + CLOUD_CHECK_MS));
    assert!(!matches!(notice(&h), Some(Notice::Checked { .. })));

    // A window focus gain: one check, by the same limiter; it sets no notice.
    for sc in [Scope::AwayAsk, Scope::HostedYesNo, Scope::Moving] {
        let mut h = stage(sc);
        h.feed(&evs("blur +40000 focus"));
        assert!(
            matches!(h.last_cmds()[..], [Cmd::CloudCheck]),
            "{sc:?}: {:?}",
            h.cmds
        );
        h.feed(&evs("blur +5000 focus"));
        assert_eq!(
            cloud_checks(&h).len(),
            1,
            "{sc:?}: a second focus gain after 5 s"
        );
        assert_eq!(notice(&h), None, "{sc:?}");
        h.feed(&evs("blur +30000 focus"));
        assert_eq!(cloud_checks(&h).len(), 2, "{sc:?}");
    }
    // One limiter for both: `r` after a focus gain, a focus gain after `r`.
    let mut h = stage(Scope::AwayAsk);
    h.feed(&evs("blur focus +6000 r"));
    assert_eq!(cloud_checks(&h).len(), 1, "{:?}", h.cmds);
    assert!(
        matches!(notice(&h), Some(Notice::Checked { ago_s: 6, .. })),
        "{:?}",
        notice(&h)
    );
    let h = staged(Scope::AwayAsk, "r +6000 blur focus +900 r");
    assert_eq!(cloud_checks(&h).len(), 1, "{:?}", h.cmds);

    // Any stream, with `r` and focus changes all through it: one check per step at most,
    // and never two less than 30 s apart.
    let mut all = 0;
    for (sc, f2) in watched_runs() {
        for seed in 0..4 {
            let mut rng = Rng::new(700 + seed);
            let mut s = vec![];
            for k in Stream::Chords.random(&mut Rng::new(700 + seed), 150) {
                s.push(k);
                match rng.below(8) {
                    0 | 1 => s.push(key("r")),
                    2 => s.extend([Key::FocusLoss, Key::FocusGain]),
                    3 => s.push(Key::Advance(7000)),
                    4 => s.push(key("Esc")),
                    _ => {}
                }
            }
            let mut h = sc.start(Layout::Stage, f2);
            h.feed(&s);
            let checks = cloud_checks(&h);
            all += checks.len();
            for w in checks.windows(2) {
                assert!(
                    w[1].1 - w[0].1 >= CLOUD_CHECK_MS,
                    "{sc:?} f2={f2} seed {seed}: checks at {} and {} ms",
                    w[0].1,
                    w[1].1
                );
            }
        }
    }
    assert!(all > 20, "the streams checked {all} times");
}

// ---------------------------------------------------------------------------------------
// I21: in terminal focus Ctrl+Enter never reaches the PTY, in any tab
// ---------------------------------------------------------------------------------------

/// The hosted yes / no ask on the stage with the keyboard in its terminal: the agent's,
/// or a shell tab's.
fn in_terminal(shell: bool) -> Harness {
    let mut h = stage(Scope::HostedYesNo);
    let id = fid(ASK_YES_NO);
    if shell {
        let v = h.fx.views[h.at(ASK_YES_NO)].clone();
        let _ = neil_ui::shells::open(&mut h.fx.state, &v, String::new());
        let tab = h.fx.state.shells.selected(&id);
        assert!(matches!(tab, TermTab::Shell(_)));
        h.fx.state.stage_vm.panes[0].tab = tab;
    }
    h.fx.state.mode = Mode::Terminal { id };
    h
}

/// I21, §12.2: in terminal focus `Ctrl+Enter` (on macOS also `Cmd+Enter`) is held back in
/// every tab: it is not written to the PTY, nothing else happens, and the strip says why
/// until the next key. Every key that is not one of Neil's reserved chords is the
/// terminal's.
#[test]
fn ctrl_enter_in_terminal_focus_never_reaches_the_pty() {
    use neil_ui::{ChordOutcome, KeyMods, LogicalKey, Platform, chord_from_event};
    // The route of a chord, decided before the key is encoded.
    let commit = kchord("Ctrl+Enter");
    assert_eq!(stage_route(&commit), StageRoute::HeldBack);
    let cmd = KeyMods {
        meta: true,
        ..KeyMods::default()
    };
    let cmd_enter = chord_from_event(
        LogicalKey::Named("Enter"),
        "Enter",
        cmd,
        Platform::MacOs,
        &KScope::Terminal,
    );
    let ChordOutcome::Chord(c) = cmd_enter else {
        panic!("Cmd+Enter is no chord in terminal focus: {cmd_enter:?}");
    };
    assert_eq!(stage_route(&c), StageRoute::HeldBack, "Cmd+Enter");
    for k in [
        "Ctrl+Shift+T",
        "Ctrl+Shift+Space",
        "Ctrl+Shift+L",
        "Ctrl+Shift+N",
        "Ctrl+Shift+C",
        "Ctrl+Shift+V",
        // E4: the twins for a terminal without the kitty protocol.
        "F10",
        "Alt+Shift+T",
        "Alt+Shift+L",
        "Alt+Shift+N",
        "Alt+Shift+C",
        "Alt+Shift+V",
    ] {
        assert_eq!(stage_route(&kchord(k)), StageRoute::Neil, "{k}");
    }
    // E4: zoom is the terminal's.
    for k in [
        "Ctrl+=",
        "Ctrl+-",
        "Ctrl+0",
        "y",
        "Enter",
        "Shift+Enter",
        "Alt+Enter",
        "Esc",
        "Tab",
        "Ctrl+C",
        "Ctrl+Z",
        "Ctrl+K",
        "Ctrl+P",
        "Alt+T",
        "Alt+X",
        "Down",
        "Space",
        ",",
        ".",
    ] {
        assert_eq!(stage_route(&kchord(k)), StageRoute::Pty, "{k}");
    }

    let id = fid(ASK_YES_NO);
    let held = |h: &Harness| h.fx.state.stage_vm.commit_held;
    let wrote = |h: &Harness| h.pty.iter().any(|(_, _, c)| *c == commit);
    for shell in [false, true] {
        let what = if shell {
            "a shell tab"
        } else {
            "the agent tab"
        };
        let sink = if shell { Sink::Shell } else { Sink::Agent };
        let mut h = in_terminal(shell);
        assert!(!held(&h));
        h.press("Ctrl+Enter");
        assert!(!wrote(&h), "{what}: Ctrl+Enter went to the PTY");
        assert!(
            h.pty.is_empty() && h.cmds.is_empty(),
            "{what}: {:?} {:?}",
            h.pty,
            h.cmds
        );
        assert!(held(&h), "{what}: the strip does not say why");
        assert_eq!(
            h.term_focus(),
            Some(&id),
            "{what}: the keyboard stays in the terminal"
        );
        // A held key: still not written.
        h.feed(&[repeat("Ctrl+Enter")]);
        assert!(h.pty.is_empty() && held(&h), "{what}: a repeat event");
        // Until the next key, which is the terminal's.
        h.press("x");
        assert!(!held(&h), "{what}: the notice outlived the next key");
        assert_eq!(h.pty.len(), 1, "{what}: {:?}", h.pty);
        assert_eq!((h.pty[0].1, &h.pty[0].2), (sink, &kchord("x")), "{what}");

        // A line typed into the terminal by mistake, with `Ctrl+Enter` in it (§14.1):
        // the text is on the prompt, `Ctrl+Enter` is not sent, Neil does nothing.
        let mut h = in_terminal(shell);
        h.feed(&[text("make deploy"), key("Ctrl+Enter"), text("⏎y⏎")]);
        assert!(!wrote(&h), "{what}");
        assert_eq!(h.pty.len(), "make deploy".len() + 3, "{what}: {:?}", h.pty);
        assert!(h.pty.iter().all(|(_, s, _)| *s == sink), "{what}");
        assert!(h.cmds.is_empty(), "{what}: {:?}", h.cmds);
        assert_eq!(h.term_focus(), Some(&id), "{what}");
        assert!(selection(&h).is_none() && !locked(&h), "{what}");
        for (word, _) in WORDS {
            let mut h = in_terminal(shell);
            h.feed(&[key("Ctrl+Enter"), text(word), key("Ctrl+Enter")]);
            assert!(
                !wrote(&h) && h.cmds.is_empty(),
                "{what} {word:?}: {:?}",
                h.cmds
            );
        }
        // Any stream: never written.
        for seed in 0..6 {
            let mut s = Stream::Text.random(&mut Rng::new(800 + seed), 60);
            for i in (0..s.len()).rev().step_by(5) {
                s.insert(i, key("Ctrl+Enter"));
            }
            let mut h = in_terminal(shell);
            h.feed(&s);
            assert!(!wrote(&h), "{what} seed {seed}");
            assert!(
                answers(&h).is_empty() && outside(&h).is_empty(),
                "{what} seed {seed}"
            );
        }
    }
    // With the keys at Neil there is no strip notice: the chord is held back as ever.
    let h = staged(Scope::HostedYesNo, "Ctrl+Enter");
    assert!(!held(&h) && h.cmds.is_empty());
}

// ---------------------------------------------------------------------------------------
// §6.5 rule 4: Ctrl+Z takes back the last housekeeping act
// ---------------------------------------------------------------------------------------

fn stage_shown(h: &Harness) -> StageSnapshot {
    h.fx.state.stage_vm.snapshot(false)
}

/// Every overlay edit sent: the session and the edit.
fn overlay_cmds(h: &Harness) -> Vec<(&SessionId, &OverlayEdit)> {
    (h.cmds.iter())
        .filter_map(|(_, c)| match c {
            Cmd::Overlay { id, edit } => Some((id, edit)),
            _ => None,
        })
        .collect()
}

/// The queue of the state now: its item keys in order.
fn queue_order(h: &mut Harness) -> Vec<String> {
    neil_ui::stage::queue::refresh(&mut h.fx.state, &h.fx.views, h.fx.now);
    let q = &h.fx.state.stage.queue;
    q.items.iter().map(|i| i.key.id.clone()).collect()
}

/// §6.5 rule 4, §7.4: `Ctrl+Z` takes back the last housekeeping act: the item (the
/// opposite command), its queue position and the stage, with a notice that names the
/// item. Eight deep, newest first; an answer in between does not empty the list; it is
/// live inside a hold. An opened item is put back the same way.
#[test]
fn ctrl_z_restores_item_position_and_stage() {
    let id = fid(ASK_YES_NO);
    // Nothing to take back.
    let h = staged(Scope::HostedYesNo, "Ctrl+Z");
    assert!(h.cmds.is_empty() && h.fx.state.stage_vm.undo.is_empty());

    // Snooze, mute (they advance) and pin (it keeps the item).
    let off = [
        ("Shift+Down", ActKind::Snoozed, OverlayEdit::Snooze(None)),
        ("Shift+Right", ActKind::Muted, OverlayEdit::Mute(false)),
        ("Shift+Up", ActKind::Pinned, OverlayEdit::Pin(false)),
    ];
    for (k, act, back) in off {
        let mut h = stage(Scope::HostedYesNo);
        let before = stage_shown(&h);
        h.press(k);
        assert_eq!(overlay_cmds(&h).len(), 1, "{k}: {:?}", h.cmds);
        let undo = &h.fx.state.stage_vm.undo;
        assert_eq!(undo.len(), 1, "{k}: the act is on the undo list");
        assert_eq!(
            (&undo[0].key, undo[0].act),
            (&answer::ask_key(&id), act),
            "{k}"
        );
        assert_eq!(undo[0].stage, before, "{k}: the stage before the act");
        h.press("Ctrl+Z");
        assert_eq!(
            overlay_cmds(&h).last(),
            Some(&(&id, &back)),
            "{k}: {:?}",
            h.cmds
        );
        assert_eq!(h.cmds.len(), 2, "{k}: {:?}", h.cmds);
        assert_eq!(stage_shown(&h), before, "{k}: the stage is back");
        assert!(pane_input(&h).is_some_and(|i| i.selection.is_none() && i.locked.is_none()));
        let title = h.title(ASK_YES_NO);
        assert_eq!(notice(&h), Some(&Notice::TookBack { act, title }), "{k}");
        assert!(h.fx.state.stage_vm.undo.is_empty(), "{k}");
        h.press("Ctrl+Z");
        assert_eq!(h.cmds.len(), 2, "{k}: a second Ctrl+Z did {:?}", h.cmds);
    }

    // Archive: `Cmd::Unarchive` and the item on the stage again.
    let mut h = staged(Scope::Moving, "a Ctrl+Enter Ctrl+Z");
    let moving = fid(MOVING);
    match h.cmds.iter().map(|(_, c)| c).collect::<Vec<_>>()[..] {
        [Cmd::Archive(a), Cmd::Unarchive(b)] => assert_eq!((a, b), (&moving, &moving)),
        ref o => panic!("a Ctrl+Enter Ctrl+Z did {o:?}"),
    }
    assert_eq!(on_stage(&h), Some(moving));
    h.press("Ctrl+Z");
    assert_eq!(h.cmds.len(), 2);

    // An opened item (§7.4): out of the queue, counted as opened; `Ctrl+Z` puts it back
    // now, at its place, and on the stage. No network, no command.
    let away = fid(ASK_AWAY);
    let mut h = stage(Scope::AwayAsk);
    let (order, before) = (queue_order(&mut h), stage_shown(&h));
    let opened = h.fx.state.stage.queue.counts.opened;
    assert!(order.contains(&away.to_string()));
    h.press("Enter");
    assert_eq!(opens(&h), 1);
    assert!(
        h.fx.state.stage.opened.contains_key(&away),
        "the item is opened"
    );
    assert!(
        matches!(notice(&h), Some(Notice::Opened { .. })),
        "{:?}",
        notice(&h)
    );
    assert!(
        !queue_order(&mut h).contains(&away.to_string()),
        "out of the queue"
    );
    assert_eq!(h.fx.state.stage.queue.counts.opened, opened + 1);
    let n = h.cmds.len();
    h.press("Ctrl+Z");
    assert!(!h.fx.state.stage.opened.contains_key(&away), "put back");
    assert_eq!(queue_order(&mut h), order, "at its place");
    assert_eq!(h.fx.state.stage.queue.counts.opened, opened);
    assert_eq!(stage_shown(&h), before, "and on the stage");
    assert_eq!(h.cmds.len(), n, "putting back sent {:?}", h.cmds);
    let title = h.title(ASK_AWAY);
    let act = ActKind::Opened;
    assert_eq!(notice(&h), Some(&Notice::TookBack { act, title }));

    // Eight deep, newest first.
    let mut h = stage(Scope::HostedYesNo);
    let mut ids = vec![];
    for _ in 0..UNDO_MAX + 1 {
        ids.push(on_stage(&h).unwrap());
        h.press("Shift+Down");
    }
    assert_eq!(h.fx.state.stage_vm.undo.len(), UNDO_MAX);
    for i in (1..=UNDO_MAX).rev() {
        h.press("Ctrl+Z");
        let last = overlay_cmds(&h)
            .last()
            .map(|(id, e)| ((*id).clone(), (*e).clone()));
        assert_eq!(
            last,
            Some((ids[i].clone(), OverlayEdit::Snooze(None))),
            "step {i}"
        );
        assert_eq!(on_stage(&h), Some(ids[i].clone()), "step {i}");
    }
    let n = h.cmds.len();
    h.press("Ctrl+Z");
    assert_eq!(h.cmds.len(), n, "the ninth act is not on the list");

    // An answer in between does not empty the list, and `Ctrl+Z` is live inside the
    // hold that follows the advance (§11).
    let numbered = fid(ASK_NUMBERED);
    let mut h = stage(Scope::HostedYesNo);
    h.press("Shift+Up");
    h.feed(&[Key::Click(Click::Row(numbered.clone()))]);
    h.press("1").press("Enter");
    assert_eq!(answers(&h).len(), 1);
    h.feed(&[Key::Delivered(numbered)]);
    assert!(
        h.fx.state.stage_vm.hold_until.is_some(),
        "the hold of the advance"
    );
    assert_eq!(
        h.fx.state.stage_vm.undo.len(),
        1,
        "the answer emptied the list"
    );
    h.press("Ctrl+Z");
    assert_eq!(
        overlay_cmds(&h).last(),
        Some(&(&id, &OverlayEdit::Pin(false)))
    );
    // The same inside the hold of a focus gain.
    let h = staged(Scope::HostedYesNo, "Shift+Up blur focus Ctrl+Z");
    assert_eq!(overlay_cmds(&h).len(), 2, "{:?}", h.cmds);

    // No text key takes anything back.
    for (word, _) in WORDS {
        let mut h = staged(Scope::HostedYesNo, "Shift+Up Esc");
        h.feed(&[text(word)]);
        let pin_off = |(_, e): &(&SessionId, &OverlayEdit)| **e == OverlayEdit::Pin(false);
        assert!(!overlay_cmds(&h).iter().any(pin_off), "{word:?}");
    }
}

// ---------------------------------------------------------------------------------------
// §2.2, §6.5 rule 5: Handled holds item key, act and time, never text
// ---------------------------------------------------------------------------------------

/// `ui.handled`: the last 20 acts, newest first, each an item key, an act and a time.
/// Never question, option, answer, note or message text, and no title.
#[test]
fn handled_holds_no_text() {
    const NOTE: &str = "remember the token table";
    const REPLY: &str = "please drop the legacy rows";
    let handled = |h: &Harness| h.fx.state.stage_vm.handled.clone();
    let act = |h: &Harness, id: &SessionId, act: ActKind| HandledAct {
        key: answer::ask_key(id),
        act,
        at: h.now_ms / 1000,
    };
    let (yes_no, numbered, away, moving) = (
        fid(ASK_YES_NO),
        fid(ASK_NUMBERED),
        fid(ASK_AWAY),
        fid(MOVING),
    );
    let click = |id: &SessionId| Key::Click(Click::Row(id.clone()));

    // An answer, when it was delivered.
    let mut h = stage(Scope::HostedYesNo);
    h.press("y").press("Enter");
    h.feed(&[Key::Delivered(yes_no.clone())]);
    let mut all = vec![act(&h, &yes_no, ActKind::Answered(AnswerKey::Yes))];
    assert_eq!(handled(&h), all, "an answer");
    // A hand-off.
    h.feed(&[Key::Advance(1000), click(&away), key("Enter")]);
    all.insert(0, act(&h, &away, ActKind::Opened));
    assert_eq!(handled(&h), all, "a hand-off");
    // A note, saved by `Enter`.
    h.feed(&[
        Key::Advance(1000),
        click(&moving),
        key("e"),
        text(NOTE),
        key("Enter"),
    ]);
    all.insert(0, act(&h, &moving, ActKind::Noted));
    assert_eq!(handled(&h), all, "a note");
    // A reply.
    h.feed(&[Key::Advance(1000), click(&numbered), key("i"), text(REPLY)]);
    h.press("Ctrl+Enter");
    all.insert(0, act(&h, &numbered, ActKind::Replied));
    assert_eq!(handled(&h), all, "a reply");
    // Queue order and archive.
    h.feed(&[Key::Advance(1000), click(&moving), key("Shift+Up")]);
    all.insert(0, act(&h, &moving, ActKind::Pinned));
    h.feed(&evs("+1000 a Ctrl+Enter"));
    all.insert(0, act(&h, &moving, ActKind::Archived));
    assert_eq!(handled(&h), all, "pin and archive");
    h.feed(&[Key::Advance(1000), click(&numbered), key("Shift+Down")]);
    all.insert(0, act(&h, &numbered, ActKind::Snoozed));
    assert_eq!(handled(&h), all, "snooze");

    // At most 20, the newest first.
    for _ in 0..HANDLED_MAX + 5 {
        h.feed(&evs("+1000 Shift+Right"));
    }
    let list = handled(&h);
    assert_eq!(list.len(), HANDLED_MAX);
    assert!(list.windows(2).all(|w| w[0].at >= w[1].at), "newest first");
    assert_eq!(list[0].act, ActKind::Muted);

    // No text: what was asked, offered, answered, noted, replied or named.
    let dump = format!("{all:?} {list:?}");
    let mut texts = vec![NOTE.to_string(), REPLY.into(), RUN_LOCALLY.into()];
    for (v, m) in h.fx.views.iter().zip(&h.fx.meta) {
        texts.push(v.title.clone());
        if let Some(a) = &m.ask {
            texts.push(a.question.clone());
            if let AskOptions::Numbered(o) = &a.options {
                texts.extend(o.iter().cloned());
            }
        }
    }
    texts.retain(|t| t.chars().count() >= 6);
    assert!(texts.len() > 10);
    for t in &texts {
        assert!(!dump.contains(t.as_str()), "Handled holds {t:?}: {dump}");
    }
    for e in &list {
        assert!(
            h.fx.views.iter().any(|v| v.facts.id.as_str() == e.key.id),
            "{e:?}"
        );
    }
}

// =======================================================================================
// Task 6.3: recovery (stage-spec §6.5, §2.2, §2.3): the notice, the handled state, the
// cached queue under `Ctrl+Z`, `ui.last_stage` and the start-up order, S7, S13, S20.
// =======================================================================================

use neil_ui::stage::{LastStage, queue::ExtItem, queue::ItemKey, queue::ItemKind};

/// The fixture's time written as the tests want it: the number.
fn secs(t: i64) -> String {
    t.to_string()
}

/// §6.5 rule 2, §11: the notice names the key that was sent (`y`, `option 2`), never the
/// option's text, and the session by its title. It stays until the next act: not time, a
/// focus change, a key that a hold drops or a repeat that does not act ends it.
#[test]
fn notice_names_the_key_and_stays_until_the_next_act() {
    let mut h = stage(Scope::HostedYesNo);
    let title = h.title(ASK_YES_NO);
    assert_eq!(notice(&h), None);
    h.press("y Enter");
    let mut want = Notice::Sent {
        key: AnswerKey::Yes,
        title: title.clone(),
        delivered: false,
    };
    assert_eq!(notice(&h), Some(&want));
    assert_eq!(
        want.text(&secs),
        format!("sent  y to {title} · not delivered yet")
    );
    // The held `Enter` that sent is no next act.
    h.feed(&[repeat("Enter"), Key::Advance(300)]);
    assert_eq!(notice(&h), Some(&want));
    h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
    want = Notice::Sent {
        key: AnswerKey::Yes,
        title: title.clone(),
        delivered: true,
    };
    assert_eq!(notice(&h), Some(&want), "the delivery says so");
    assert_eq!(want.text(&secs), format!("sent  y to {title} · delivered"));
    assert_ne!(on_stage(&h), Some(fid(ASK_YES_NO)), "the stage advanced");
    // A key the hold drops, time, the window's focus: the notice stays.
    h.feed(&evs("+100 n +60000 blur +5000 focus +100 x"));
    assert_eq!(notice(&h), Some(&want), "never by time");
    assert!(answers(&h).len() == 1 && !locked(&h));
    // The next act ends it, whatever it is.
    for act in ["Down", "Esc", "Alt+B", "x", "click", "PageDown*"] {
        let mut h = stage(Scope::HostedYesNo);
        h.press("y Enter");
        h.feed(&[Key::Delivered(fid(ASK_YES_NO)), after_hold()]);
        assert!(notice(&h).is_some());
        h.feed(&evs(act));
        assert_eq!(notice(&h), None, "{act}");
    }

    // A numbered ask: `option 1`, never the option's words (I10).
    let mut h = stage(Scope::HostedNumbered);
    h.press("1 Enter");
    h.feed(&[Key::Delivered(fid(ASK_NUMBERED))]);
    let text = notice(&h).expect("a notice").text(&secs);
    let title = h.title(ASK_NUMBERED);
    assert_eq!(text, format!("sent  option 1 to {title} · delivered"));
    let ask = h.fx.meta[h.at(ASK_NUMBERED)].ask.clone().expect("an ask");
    let AskOptions::Numbered(options) = &ask.options else {
        panic!("the fixture's ask is numbered");
    };
    for o in options.iter().chain([&ask.question]) {
        assert!(!text.contains(o.as_str()), "the notice holds {o:?}");
    }

    // Not sent: no notice. `ui.advance = key`: the notice comes, the stage stays.
    let mut h = stage(Scope::HostedYesNo);
    h.guard_off.insert(fid(ASK_YES_NO));
    h.press("y Enter");
    assert_eq!(notice(&h), None, "nothing was sent");
    let mut h = stage(Scope::HostedYesNo);
    h.fx.state.stage_vm.advance = Advance::Key;
    h.press("y Enter");
    h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
    assert!(matches!(
        notice(&h),
        Some(Notice::Sent {
            delivered: true,
            ..
        })
    ));
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
}

/// The stage after an answer to the hosted yes / no ask was delivered and `Esc` went back
/// to it (§6.5 rule 3), with the session the advance had put on the stage.
fn handled_stage() -> (Harness, SessionId) {
    let mut h = stage(Scope::HostedYesNo);
    h.press("y Enter");
    h.feed(&[Key::Delivered(fid(ASK_YES_NO)), after_hold()]);
    let next = on_stage(&h).expect("the advance put an item on the stage");
    assert_ne!(next, fid(ASK_YES_NO));
    h.press("Esc");
    (h, next)
}

/// §6.5 rule 3: `Esc` puts the answered item on the stage in the handled state. Answer
/// keys are off; its keys are `i` (reply), `t` (terminal view) and `Down` (back to the
/// queue, which skips nothing). No queue-order key, no archive, no terminate.
#[test]
fn esc_goes_back_to_the_handled_state() {
    let id = fid(ASK_YES_NO);
    let (h, next) = handled_stage();
    assert_eq!(on_stage(&h), Some(id.clone()));
    let pane = h.fx.state.stage_vm.pane().expect("a pane");
    let act = pane.handled.as_ref().expect("the handled state");
    assert_eq!(
        (&act.key, act.act),
        (&answer::ask_key(&id), ActKind::Answered(AnswerKey::Yes))
    );
    assert_eq!(act.at, h.fx.now, "the time of the delivery");
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::HandledHosted));
    assert_eq!(notice(&h), None, "`Esc` was the next act");

    // Answer keys are off: an answer key is a stray key (T5), `Enter` sends nothing.
    for k in ANSWER_KEYS {
        let (mut h, _) = handled_stage();
        h.press(k);
        assert!(selection(&h).is_none() && locked(&h), "{k}");
        h.press("Enter");
        assert_eq!(answers(&h).len(), 1, "{k} Enter answered again");
    }
    let (mut h, _) = handled_stage();
    h.press("Enter");
    assert_eq!(h.cmds.len(), 1, "Enter did {:?}", h.cmds);
    // No key of a queue item or of a session that is not handled.
    for k in [
        "Shift+Down",
        "Shift+Up",
        "Shift+Right",
        "a",
        "Shift+X",
        "e",
        "f",
    ] {
        let (mut h, _) = handled_stage();
        h.press(k);
        assert_eq!(h.cmds.len(), 1, "{k} did {:?}", h.cmds);
        assert!(confirm(&h).is_none() && field(&h).is_none(), "{k}");
        assert!(h.fx.state.stage_vm.undo.is_empty(), "{k}");
    }

    // `i`: the reply field, to correct the answer; it leaves by `Ctrl+Enter` only.
    let (mut h, _) = handled_stage();
    h.press("i");
    assert_eq!(field(&h).map(|f| f.what), Some(FieldUse::Reply));
    h.feed(&[text("no, the other one"), key("Enter")]);
    assert_eq!(h.cmds.len(), 1);
    h.press("Ctrl+Enter");
    assert!(
        matches!(h.last_cmds()[..], [Cmd::SendLine { guard, .. }] if guard.session_id == id),
        "{:?}",
        h.cmds
    );
    assert_eq!(h.fx.state.stage_vm.handled[0].act, ActKind::Replied);
    assert_eq!(on_stage(&h), Some(id.clone()), "a reply moves nothing");

    // `t`: a key of the handled item (the terminal view), not a stray key.
    let (mut h, _) = handled_stage();
    let t = KScope::Object(ObjectKind::HandledHosted).resolve(&kchord("t"));
    assert_eq!(t, Some(&skeys::act::TERMINAL_VIEW));
    h.press("t");
    assert!(!locked(&h) && h.cmds.len() == 1);
    assert_eq!(on_stage(&h), Some(id.clone()));

    // `Down`: back to the queue, where the advance had gone; the handled item is not
    // marked skipped. `Esc` from there is the handled state again.
    let (mut h, _) = handled_stage();
    h.press("Down");
    assert_eq!(on_stage(&h), Some(next));
    assert_eq!(skipped(&h), 0, "a handled item was skipped");
    assert!(
        h.fx.state
            .stage_vm
            .pane()
            .is_some_and(|p| p.handled.is_none())
    );
    h.press("Esc");
    assert!(
        h.fx.state
            .stage_vm
            .pane()
            .is_some_and(|p| p.handled.is_some())
    );

    // An item nothing was sent to comes back as what it is, with its answer keys.
    let mut h = staged(Scope::HostedYesNo, "Down Esc");
    assert!(
        h.fx.state
            .stage_vm
            .pane()
            .is_some_and(|p| p.handled.is_none())
    );
    h.press("y Enter");
    assert_eq!(answers(&h).len(), 1);

    // The handled state ends when the session asks another question: a new ask is an ask.
    let (mut h, _) = handled_stage();
    let at = h.at(ASK_YES_NO);
    h.fx.meta[at].ask.as_mut().expect("an ask").question = "Demo: and the second table?".into();
    h.feed(&[Key::Advance(0)]);
    assert!(
        h.fx.state
            .stage_vm
            .pane()
            .is_some_and(|p| p.handled.is_none())
    );
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::HostedAskYesNo));
}

/// `Ctrl+Z` and the cached queue (§6.5 rule 4; the queue is rebuilt at a board read only):
/// an act and its `Ctrl+Z` leave the cached queue as it was, so the item is at its place
/// at once; an item that a board read took out is on the stage, and at its place again
/// with the next read. `Down` only marks: `Ctrl+Z` is not its way back.
#[test]
fn ctrl_z_keeps_the_cached_queue_and_the_way_back() {
    let cached = |h: &Harness| -> Vec<String> {
        let q = &h.fx.state.stage.queue;
        q.items.iter().map(|i| i.key.id.clone()).collect()
    };
    let id = fid(ASK_YES_NO);
    for k in ["Shift+Down", "Shift+Right"] {
        let mut h = stage(Scope::HostedYesNo);
        let (order, steps) = (cached(&h), back_len(&h));
        h.press(k);
        let next = on_stage(&h);
        assert_ne!(next, Some(id.clone()), "{k} advances");
        assert_eq!(back_len(&h), steps + 1);
        h.press("Ctrl+Z");
        assert_eq!(cached(&h), order, "{k}: the cached queue");
        assert_eq!(
            back_len(&h),
            steps,
            "{k}: the advance is no step of the way back"
        );
        // The item is at its place: `Down` goes where the act's advance went.
        h.press("Down");
        assert_eq!(on_stage(&h), next, "{k}");
    }

    // The stage the person went on to is one `Esc` away after `Ctrl+Z`.
    let mut h = staged(Scope::HostedYesNo, "Shift+Down Down Down");
    let here = on_stage(&h);
    h.press("Ctrl+Z");
    assert_eq!(on_stage(&h), Some(id.clone()));
    h.press("Esc");
    assert_eq!(on_stage(&h), here);

    // A lock stays a lock when the pane shows the same item (pin keeps it on the stage).
    let mut h = staged(Scope::HostedYesNo, "Shift+Up x");
    assert!(locked(&h));
    h.press("Ctrl+Z");
    assert_eq!(overlays(&h).last(), Some(&&OverlayEdit::Pin(false)));
    assert!(locked(&h), "Ctrl+Z opened the lock");
    h.press("y Enter");
    assert!(answers(&h).is_empty());

    // A board read between the act and `Ctrl+Z` (an opened item is out of the queue).
    let away = fid(ASK_AWAY);
    let mut h = stage(Scope::AwayAsk);
    let order = queue_order(&mut h);
    h.press("Enter");
    assert!(!queue_order(&mut h).contains(&away.to_string()));
    h.press("Ctrl+Z");
    assert_eq!(
        on_stage(&h),
        Some(away.clone()),
        "on the stage before the read"
    );
    assert!(!cached(&h).contains(&away.to_string()));
    assert_eq!(queue_order(&mut h), order, "at its place with the read");
    // The whole hand-off is taken back: the away card has its `Enter` again.
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::WatchedAsk));
    assert!(h.fx.state.stage_vm.handled.is_empty(), "no act is left");

    // `Ctrl+Z` goes back to the state the item had, never further: a pin on a pinned
    // item and a mute on a muted one leave nothing to take back; a snooze on a snoozed
    // item goes back to the time it had.
    for (k, set) in [
        (
            "Shift+Up",
            (|o| o.pinned = true) as fn(&mut neil_board::Overlay),
        ),
        ("Shift+Right", |o| o.muted = true),
    ] {
        let mut h = stage(Scope::HostedYesNo);
        let at = h.at(ASK_YES_NO);
        set(&mut h.fx.views[at].overlay);
        h.press(k);
        assert_eq!(overlays(&h).len(), 1, "{k}");
        assert!(h.fx.state.stage_vm.undo.is_empty(), "{k}: nothing changed");
        h.press("Ctrl+Z");
        assert_eq!(overlays(&h).len(), 1, "{k}: Ctrl+Z did {:?}", h.cmds);
        assert_eq!(notice(&h), None, "{k}");
    }
    let mut h = stage(Scope::HostedYesNo);
    let (at, now) = (h.at(ASK_YES_NO), h.fx.now);
    h.fx.views[at].overlay.snooze_until = Some(now + 500);
    h.feed(&evs("Shift+Down +100000 Ctrl+Z"));
    assert_eq!(overlays(&h).last(), Some(&&OverlayEdit::Snooze(Some(400))));
    let mut h = stage(Scope::HostedYesNo);
    h.fx.views[at].overlay.snooze_until = Some(now - 5);
    h.press("Shift+Down Ctrl+Z");
    assert_eq!(
        overlays(&h).last(),
        Some(&&OverlayEdit::Snooze(None)),
        "it had ended"
    );

    // `Down` is no housekeeping act: it marks, and `Esc` is its way back.
    let mut h = staged(Scope::HostedYesNo, "Down");
    assert!(h.fx.state.stage_vm.undo.is_empty());
    h.press("Ctrl+Z");
    assert_eq!((skipped(&h), h.cmds.len()), (1, 0));
    assert_ne!(on_stage(&h), Some(id.clone()));

    // A note: one entry, and `Ctrl+Z` writes the note the session had (none here).
    let mut h = staged(Scope::Moving, "e");
    assert_eq!(field(&h).map(|f| f.what), Some(FieldUse::Note));
    h.feed(&[text("look again on monday"), key("Enter")]);
    assert!(field(&h).is_none());
    assert_eq!(
        overlays(&h),
        [&OverlayEdit::Note(Some("look again on monday".into()))]
    );
    assert_eq!(h.fx.state.stage_vm.undo.len(), 1);
    h.press("Ctrl+Z");
    assert_eq!(overlays(&h).last(), Some(&&OverlayEdit::Note(None)));
    assert_eq!(on_stage(&h), Some(fid(MOVING)));
    let (act, title) = (ActKind::Noted, h.title(MOVING));
    assert_eq!(notice(&h), Some(&Notice::TookBack { act, title }));
}

/// The harness on F with nothing on the stage yet and `ui.last_stage` as the prefs would
/// have loaded it.
fn restart(last: Option<LastStage>) -> Harness {
    let mut h = Harness::new(Layout::Stage, mini(false));
    h.fx.state.stage_vm.last_stage = last;
    h
}

/// §2.2, §2.3: `ui.last_stage` is the stage kind, the item on the stage and the open
/// lens; it goes through the prefs file as written, and the start restores it in the
/// order of §2.3: Neil items first, then the stored stage when its item still waits (or
/// a lens), then the queue's head, then nothing.
#[test]
fn last_stage_round_trips_and_the_start_follows_the_order() {
    use neil_ui::prefs::StagePrefs;
    let through_the_file = |h: &Harness| {
        let p = StagePrefs::of(&h.fx.state);
        let back = StagePrefs::parse(&p.to_toml()).expect("the file parses");
        assert_eq!(back, p);
        back
    };
    let key = |i: usize| answer::ask_key(&fid(i));
    let head = |h: &Harness| queue_objects(h).first().cloned();
    let session = |i: usize| Some(ObjectRef::Session(fid(i)));

    // What is stored: nothing for an empty stage; the item in focus; the lens with the
    // item it covers. And Handled goes with it.
    let h = restart(None);
    assert_eq!(through_the_file(&h), StagePrefs::default());
    let mut h = stage(Scope::HostedNumbered);
    let triage = LastStage {
        kind: StageKind::Triage,
        item: Some(key(ASK_NUMBERED)),
        lens: None,
    };
    assert_eq!(through_the_file(&h).last_stage, Some(triage.clone()));
    h.press("Shift+Up Alt+S");
    let lens = LastStage {
        lens: Some(LensId::Sessions),
        ..triage.clone()
    };
    let stored = through_the_file(&h);
    assert_eq!(stored.last_stage, Some(lens.clone()));
    assert_eq!(stored.handled, h.fx.state.stage_vm.handled);
    assert_eq!(stored.handled.len(), 1);
    let text = stored.to_toml();
    assert!(!text.contains(&h.title(ASK_NUMBERED)), "a title in {text}");

    // The next start: the stored state is applied before anything is on the stage.
    let mut h = restart(None);
    stored.clone().apply(&mut h.fx.state);
    assert_eq!(
        through_the_file(&h),
        stored,
        "a save before the start keeps it"
    );
    h.feed(&[Key::Advance(0)]);
    assert_eq!(object(&h), Some(ObjectRef::Lens(LensId::Sessions)));
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens);
    assert_eq!(h.fx.state.stage_vm.handled, stored.handled);
    assert_eq!(h.fx.state.stage_vm.last_stage, None, "used once");
    assert!(
        h.fx.state.stage_vm.hold_until.is_none(),
        "the start is no hold"
    );
    h.press("Esc");
    assert_eq!(
        object(&h),
        session(ASK_NUMBERED),
        "the item the lens covered"
    );
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage);

    // Step 2: the item still waits. Triage and Focus come back as they were.
    for kind in [StageKind::Triage, StageKind::Focus] {
        let mut h = restart(Some(LastStage {
            kind,
            ..triage.clone()
        }));
        h.feed(&[Key::Advance(0)]);
        assert_ne!(head(&h), session(ASK_NUMBERED), "not the head anyway");
        assert_eq!(object(&h), session(ASK_NUMBERED), "{kind:?}");
        let vm = &h.fx.state.stage_vm;
        assert_eq!((vm.kind, vm.panes.len(), vm.back.len()), (kind, 1, 0));
        assert_eq!(vm.panes[0].facts, kind == StageKind::Triage);
        assert_eq!(pane_input(&h), Some(&PaneInput::default()));
        // It is an item like any other: its keys answer.
        h.press("1 Enter");
        assert_eq!(answers(&h).len(), 1);
    }
    // Step 3: the item does not wait any more (a moving session, an unknown id, a kind
    // that is no session): the queue's head.
    for item in [
        Some(key(MOVING)),
        Some(ItemKey::new(ItemKind::Ask, "gone")),
        Some(ItemKey::new(ItemKind::Pr, "acme/api#301")),
        None,
    ] {
        let last = LastStage {
            kind: StageKind::Focus,
            item: item.clone(),
            lens: None,
        };
        let mut h = restart(Some(last));
        h.feed(&[Key::Advance(0)]);
        assert_eq!(object(&h), head(&h), "{item:?}");
        assert_eq!(h.fx.state.stage_vm.kind, StageKind::Triage, "{item:?}");
        assert_eq!(h.fx.state.stage_vm.last_stage, None);
    }
    // A lens whose item is gone: the lens alone; `Esc` then starts on the head.
    let mut h = restart(Some(LastStage {
        item: Some(key(MOVING)),
        ..lens.clone()
    }));
    h.feed(&[Key::Advance(0)]);
    assert_eq!(object(&h), Some(ObjectRef::Lens(LensId::Sessions)));
    assert_eq!(back_len(&h), 1);
    h.press("Esc Down");
    assert!(matches!(object(&h), Some(ObjectRef::Session(_))));

    // Step 1: a Neil item comes first, whatever was stored.
    let mut h = restart(Some(lens.clone()));
    h.fx.state.stage.extra.push(ExtItem {
        kind: ItemKind::Neil,
        id: "update".into(),
        since: h.fx.now - 5,
        pinned: false,
        profile: String::new(),
        title: "Demo Neil item".into(),
        repo: String::new(),
        pr: None,
        why: None,
    });
    queue_order(&mut h);
    h.feed(&[Key::Advance(0)]);
    assert_eq!(object(&h), Some(ObjectRef::NeilItem("update".into())));
    let vm = &h.fx.state.stage_vm;
    assert_eq!(
        (vm.kind, vm.back.len(), &vm.last_stage),
        (StageKind::Triage, 0, &None)
    );

    // Step 4: nothing waits. The stage stays empty and the stored item is kept for the
    // first queue that has items (before the first board read the queue is empty).
    let mut h = Harness::new(Layout::Stage, part(false, &[], (0, 0, 0)));
    h.fx.state.stage_vm.last_stage = Some(triage.clone());
    h.feed(&[Key::Advance(0)]);
    assert_eq!(object(&h), None);
    assert_eq!(h.fx.state.stage_vm.last_stage, Some(triage.clone()));
    assert_eq!(through_the_file(&h).last_stage, Some(triage));
}

/// S7, S13 and S20 (spec §19.1) as key counts on the reducer.
#[test]
fn scenarios_s7_s13_s20_replay_on_the_reducer() {
    // S7: option 1 was sent, option 2 was meant, noticed after the advance: `Esc` `i` = 2,
    // and the reply field of the answered session is open. "After the advance" is after
    // its hold: the person read the next item.
    let mut h = stage(Scope::HostedNumbered);
    h.press("1 Enter");
    h.feed(&[Key::Delivered(fid(ASK_NUMBERED)), after_hold()]);
    let n = h.steps.len();
    h.press("Esc i");
    assert_eq!(h.steps.len() - n, 2, "S7 is 2 keys");
    assert_eq!(on_stage(&h), Some(fid(ASK_NUMBERED)));
    assert_eq!(field(&h).map(|f| f.what), Some(FieldUse::Reply));
    assert_eq!(answers(&h).len(), 1, "nothing else was sent");

    // S13: take back the snooze of a queue item: `Ctrl+Z` = 1, at once (no hold to wait
    // for), and the item is back in its place and on the stage.
    let mut h = stage(Scope::HostedYesNo);
    let (order, before) = (queue_order(&mut h), stage_shown(&h));
    h.press("Shift+Down");
    let n = h.steps.len();
    h.press("Ctrl+Z");
    assert_eq!(h.steps.len() - n, 1, "S13 is 1 key");
    let woken = (&fid(ASK_YES_NO), &OverlayEdit::Snooze(None));
    assert_eq!(overlay_cmds(&h).last(), Some(&woken));
    assert_eq!(stage_shown(&h), before);
    assert_eq!(queue_order(&mut h), order);

    // S20: an item opened by mistake: `Ctrl+Z` = 1, with the window's focus just back
    // (the hold of the focus gain runs); back at its place and on the stage, no command.
    let mut h = stage(Scope::AwayAsk);
    let (order, before) = (queue_order(&mut h), stage_shown(&h));
    h.feed(&evs("Enter blur +3000 focus"));
    assert_eq!(opens(&h), 1);
    assert!(!queue_order(&mut h).contains(&fid(ASK_AWAY).to_string()));
    let (n, cmds) = (h.steps.len(), h.cmds.len());
    h.press("Ctrl+Z");
    assert_eq!(h.steps.len() - n, 1, "S20 is 1 key");
    assert_eq!(h.cmds.len(), cmds, "putting back sent {:?}", h.cmds);
    assert_eq!(stage_shown(&h), before);
    assert_eq!(queue_order(&mut h), order);
}

// =======================================================================================
// Task 6.4: the hand-off and the opened state (§7.4, §11, §17 row 19, I16)
// =======================================================================================

use neil_ui::stage::handoff::{self, AsideRow, Moved, Said};

/// A board read at the harness clock, as the app does it after a check: the rail's
/// facts, the age clock, and the queue (`queue::refresh`).
fn board_read(h: &mut Harness) {
    let now = h.now_ms / 1000;
    let st = &mut h.fx.state;
    let none = BTreeMap::new();
    let facts = neil_ui::rail::facts(&h.fx.views, &st.inbox_waits, &none, now);
    st.rail = std::sync::Arc::new(facts);
    st.stage_clock = now;
    neil_ui::stage::queue::refresh(st, &h.fx.views, now);
}

/// The cloud check sees fixture session `i` moving: its state at the harness clock.
fn moves(h: &mut Harness, i: usize) {
    let (at, now) = (h.at(i), h.now_ms / 1000);
    let v = &mut h.fx.views[at];
    v.facts.state = "cloud_busy".into();
    v.facts.light = neil_core::Light::Green;
    v.last_change = now;
    h.fx.state.inbox_waits.remove(&fid(i));
}

/// The item keys of the cached queue.
fn queued(h: &Harness) -> Vec<String> {
    let q = &h.fx.state.stage.queue;
    q.items.iter().map(|i| i.key.id.clone()).collect()
}

/// The printed counts of the cached queue hold the relations of §3.1 (I16).
fn counts_ok(h: &Harness, what: &str) {
    let q = &h.fx.state.stage.queue;
    for c in [q.counts, q.all] {
        let kinds = c.asks + c.stuck + c.moving + c.review + c.quiet + c.opened;
        assert_eq!(kinds, c.sessions, "{what}");
        let total = c.neil + c.asks + c.stuck + c.prs + c.runs + c.config;
        assert_eq!(total, c.total, "{what}");
    }
    assert_eq!(q.counts.total, q.items.len(), "{what}");
    assert_eq!(q.all.sessions, h.fx.views.len(), "{what}");
    let opened = &h.fx.state.stage.opened;
    assert!(
        !q.items
            .iter()
            .any(|i| i.key.id.parse().is_ok_and(|id| opened.contains_key(&id))),
        "{what}: an opened item is in the total"
    );
}

/// §7.4: the hand-off advances the stage at once, and the one hold of §11 follows on the
/// item that came. `ui.advance` `key` and `off` move nothing.
#[test]
fn hand_off_advances_and_the_hold_follows() {
    let (away, away2) = (fid(ASK_AWAY), fid(ASK_AWAY_2));
    let mut h = Harness::new(Layout::Stage, mini(true));
    h.press("Enter");
    assert_eq!(opens(&h), 1);
    assert_eq!(on_stage(&h), Some(away2.clone()), "the next item came");
    assert_eq!(back_len(&h), 1);
    let title = h.title(ASK_AWAY);
    let said = Notice::Opened {
        title: title.clone(),
    };
    assert_eq!(notice(&h), Some(&said));
    assert_eq!(
        said.text(&|_| String::new()),
        format!("opened  {title} on claude.ai · set aside 10 min   Ctrl+Z put back")
    );
    // Inside the hold a text key or `Enter` is dropped: a bounce opens no second page.
    h.feed(&evs("Enter s +799 Enter"));
    assert_eq!(on_stage(&h), Some(away2.clone()));
    assert!(!locked(&h) && opens(&h) == 1);
    // After it the next away card's `Enter` acts.
    h.feed(&evs("+1 Enter"));
    assert_eq!(opens(&h), 2);
    // `Esc` leads back to the opened item; its `Enter` stays off.
    let mut h = Harness::new(Layout::Stage, mini(true));
    h.feed(&evs("Enter +800 Esc Enter"));
    assert_eq!(on_stage(&h), Some(away.clone()));
    assert_eq!(opens(&h), 1);
    // `Down` on the opened item does not mark it skipped: it comes back at its rank.
    h.press("Down");
    assert_eq!(skipped(&h), 0, "an opened item is not skipped");
    // `Ctrl+Z` inside the hold: the item is put back, on the stage, with its `Enter`.
    let mut h = Harness::new(Layout::Stage, mini(true));
    h.feed(&evs("Enter +300 Ctrl+Z +2000"));
    assert_eq!(on_stage(&h), Some(away.clone()));
    assert!(!h.fx.state.stage.opened.contains_key(&away));
    h.press("Enter");
    assert_eq!(opens(&h), 2, "the card has its Enter again");
    // `ui.advance` key / off: nothing moves, and no hold starts.
    for mode in [Advance::Key, Advance::Off] {
        let mut h = Harness::new(Layout::Stage, mini(true));
        h.fx.state.stage_vm.advance = mode;
        h.feed(&evs("Enter +5000"));
        assert_eq!(on_stage(&h), Some(away.clone()), "{mode:?}");
        assert_eq!(h.fx.state.stage_vm.hold_until, None, "{mode:?}");
    }
    // `Alt+Enter` on the watched ask is the same hand-off.
    let mut h = Harness::new(Layout::Stage, mini(true));
    h.press("Alt+Enter");
    assert_eq!((on_stage(&h), opens(&h)), (Some(away2), 1));
}

/// §7.4, §3.1 (I16): an opened item is out of the queue total and counted as `[opened]`;
/// 10 min later, if it still waits, it is back at its rank with the head note and
/// `[opened]` falls by one. The clock is `now_ms`; the return asks for one board read.
#[test]
fn opened_item_returns_after_ten_minutes() {
    let away = fid(ASK_AWAY);
    let mut h = stage(Scope::AwayAsk);
    board_read(&mut h);
    let (order, c0) = (queued(&h), h.fx.state.stage.queue.counts);
    counts_ok(&h, "start");
    h.press("Enter");
    board_read(&mut h);
    let c = h.fx.state.stage.queue.counts;
    assert_eq!((c.opened, c.total), (c0.opened + 1, c0.total - 1));
    assert_eq!((c.asks, c.sessions), (c0.asks - 1, c0.sessions));
    assert!(!queued(&h).contains(&away.to_string()));
    counts_ok(&h, "opened");
    assert_eq!(handoff::head_note(&h.fx.state, &away), None);
    // The Line prints the same count.
    let line = neil_ui::stage::line::line_vm(&h.fx.state, None, None);
    assert_eq!((line.opened, line.total), (c.opened, c.total));

    // 9 min 59 s: still set aside, with or without a board read.
    h.feed(&evs("+599000"));
    assert!(h.fx.state.stage.opened.contains_key(&away));
    assert!(!h.cmds.iter().any(|(_, c)| matches!(c, Cmd::Refresh)));
    board_read(&mut h);
    assert!(!queued(&h).contains(&away.to_string()));
    // 10 min: the clock alone brings it back, and the reducer asks for a board read once.
    h.feed(&evs("+1000"));
    assert!(matches!(h.last_cmds()[..], [Cmd::Refresh]), "{:?}", h.cmds);
    assert!(!h.fx.state.stage.opened.contains_key(&away));
    assert_eq!(h.fx.state.stage.returned.get(&away), Some(&h.fx.now));
    h.feed(&evs("+1000 +1000"));
    let refreshes = h.cmds.iter().filter(|(_, c)| matches!(c, Cmd::Refresh));
    assert_eq!(refreshes.count(), 1, "{:?}", h.cmds);
    board_read(&mut h);
    // Back at its rank: the order is what it was. (The fixture's own opened item came
    // back too: it was opened at the same time.)
    let back = queued(&h);
    assert_eq!(back.len(), order.len() + 1);
    let mine: Vec<_> = back.iter().filter(|k| order.contains(k)).cloned().collect();
    assert_eq!(mine, order, "at its rank");
    let c = h.fx.state.stage.queue.counts;
    assert_eq!(c.opened, 0, "[opened] fell");
    assert_eq!(c.asks, c0.asks + c0.opened);
    counts_ok(&h, "returned");
    assert_eq!(
        handoff::head_note(&h.fx.state, &away).as_deref(),
        Some("opened 10m ago · still waits")
    );
    assert!(handoff::set_aside(&h.fx.state).is_empty());
    // §17 row 19: `Enter` opens it again, and it is set aside again.
    h.feed(&[Key::Click(Click::Row(away.clone())), key("Enter")]);
    assert_eq!(opens(&h), 2);
    assert!(h.fx.state.stage.opened.contains_key(&away));
    assert_eq!(handoff::head_note(&h.fx.state, &away), None);

    // A board read alone does the same (no event of the reducer in between).
    let mut h = stage(Scope::AwayAsk);
    h.press("Enter");
    h.now_ms += 600_000;
    board_read(&mut h);
    assert!(queued(&h).contains(&away.to_string()));
    assert!(h.fx.state.stage.returned.contains_key(&away));
    // `Ctrl+Z` after the return leaves no trace of the hand-off.
    h.press("Ctrl+Z");
    assert_eq!(handoff::head_note(&h.fx.state, &away), None);
}

/// §7.4: a check sees the opened item moving: the item is done (no entry of the queue,
/// not counted as opened), Set aside says `moving again`, and its Activity says after
/// how long. When it asks again it is a new ask.
#[test]
fn opened_item_that_moves_is_done() {
    let away = fid(ASK_AWAY);
    let mut h = stage(Scope::AwayAsk);
    h.press("Enter");
    board_read(&mut h);
    let opened = h.fx.state.stage.queue.counts.opened;
    h.fx.state.source_as_of.cloud = Some(h.now_ms / 1000);
    let rows = handoff::set_aside(&h.fx.state);
    let row = rows.iter().find(|r| r.id == away).expect("a row");
    let checked = Some(h.now_ms / 1000);
    assert_eq!(row.said, Said::StillWaits { checked });
    assert_eq!(row.title, h.title(ASK_AWAY));
    // S19: no key; the row says what the last check said.
    h.fx.state.stage_clock += 12;
    assert_eq!(
        row.said_text(h.fx.state.stage_clock),
        "still waits · checked 12s ago"
    );
    assert_eq!(handoff::activity(&h.fx.state, &away), None);

    // The check 40 s after the open sees it moving.
    h.feed(&evs("+40000"));
    moves(&mut h, ASK_AWAY);
    board_read(&mut h);
    let st = &h.fx.state;
    assert!(!st.stage.opened.contains_key(&away) && !st.stage.returned.contains_key(&away));
    let moved = Moved {
        opened_at: h.fx.now,
        after_s: 40,
    };
    assert_eq!(st.stage.moved.get(&away), Some(&moved));
    assert_eq!(moved.at(), h.fx.now + 40);
    assert_eq!(st.stage.queue.counts.opened, opened - 1);
    assert!(!queued(&h).contains(&away.to_string()));
    counts_ok(&h, "moved");
    assert_eq!(
        handoff::activity(st, &away).as_deref(),
        Some("you opened it on claude.ai · it moved again after 40s")
    );
    let rows = handoff::set_aside(st);
    let row: &AsideRow = rows.iter().find(|r| r.id == away).expect("a row");
    assert_eq!(row.said_text(st.stage_clock), "moving again");
    // No board read is asked for, and nothing comes back after 10 min.
    h.feed(&evs("+600000"));
    board_read(&mut h);
    assert!(!queued(&h).contains(&away.to_string()));
    assert_eq!(handoff::head_note(&h.fx.state, &away), None);
    assert!(handoff::set_aside(&h.fx.state).iter().all(|r| r.id != away));
    assert!(handoff::activity(&h.fx.state, &away).is_some());

    // It asks again inside the 10 min: a new ask, in the queue, and the card has `Enter`.
    let mut h = stage(Scope::AwayAsk);
    let red = h.fx.views[h.at(ASK_AWAY)].clone();
    h.press("Enter").feed(&evs("+40000"));
    moves(&mut h, ASK_AWAY);
    board_read(&mut h);
    h.feed(&evs("+60000"));
    let at = h.at(ASK_AWAY);
    h.fx.views[at] = red;
    board_read(&mut h);
    assert!(queued(&h).contains(&away.to_string()), "a new ask");
    h.feed(&[Key::Click(Click::Row(away.clone())), key("Enter")]);
    assert_eq!(opens(&h), 2);
}

/// §17 row 22: the attach was refused for the login. The notice says so, once, in the
/// words of the spec, nothing else changes, and the key is absent from then on.
#[test]
fn row_22_a_refused_attach_says_so_and_the_key_is_gone_for_that_login() {
    let (away, profile) = (fid(ASK_AWAY), String::from("work"));
    let mut h = confirm_start(Scope::AwayAsk, &Confirm::Attach);
    let at = h.at(ASK_AWAY);
    h.fx.views[at].profile = profile.clone();
    let has_attach = |h: &Harness| dot_rows(h).iter().any(|r| r.action.name == "attach");
    assert!(
        has_attach(&h),
        "offered at first: {:?}",
        dot_rows(&h)
            .iter()
            .map(|r| r.action.name)
            .collect::<Vec<_>>()
    );
    h.press("Shift+D").press("Ctrl+Enter");
    // claude refuses `--cloud <id>` without `-p`: the message prompt opens for that session.
    assert!(
        matches!(&h.fx.state.stage_vm.text, Some(t) if t.what == neil_ui::stage::text_field::TextUse::CloudSend(away.clone())),
        "{:?}",
        h.fx.state.stage_vm.text
    );
    assert_eq!(notice(&h), None, "nothing is said before claude refuses");
    // The orchestrator marked the login; the next board read says so, and the clock ticks.
    h.fx.state.attach_unavailable = vec![profile.clone()];
    h.feed(&evs("+10000"));
    let said = Notice::NotAttached {
        reason: neil_ui::stage::ATTACH_REFUSED.into(),
    };
    assert_eq!(notice(&h), Some(&said));
    let text = said.text(&|_| String::new());
    assert!(
        text.starts_with("Not attached — ") && text.ends_with(". Nothing changed."),
        "{text}"
    );
    assert!(!has_attach(&h), "the key is absent for that login");
    // It is said once: the next act ends the notice and it does not come back.
    h.press("Down");
    h.feed(&evs("+10000 +10000"));
    assert!(notice(&h).is_none_or(|n| !matches!(n, Notice::NotAttached { .. })));
    // A refusal that comes back as an error of the command says the same.
    let mut h = confirm_start(Scope::AwayAsk, &Confirm::Attach);
    h.press("Shift+D").press("Ctrl+Enter");
    neil_ui::stage::commit::attach_failed(&mut h.fx.state, "boom");
    assert_eq!(
        notice(&h),
        Some(&Notice::NotAttached {
            reason: "boom".into()
        })
    );
    // Without an attach in flight nothing is said.
    let mut h = confirm_start(Scope::AwayAsk, &Confirm::Attach);
    h.fx.state.attach_unavailable = vec![profile];
    h.feed(&evs("+10000"));
    assert_eq!(notice(&h), None);
}

/// S17, S18 and S19 (spec §19.1) as key counts on the reducer, on F2. A hold counts as
/// one (rubric §2).
#[test]
fn scenarios_s17_s18_s19_replay_on_the_reducer() {
    // S17: hand off the oldest ask: `Enter` on the away card = 1. Its page is opened, the
    // item is shown as opened, and the next item is on the stage with no further key.
    let mut h = Harness::new(Layout::Stage, mini(true));
    board_read(&mut h);
    let opened = h.fx.state.stage.queue.counts.opened;
    assert_eq!(on_stage(&h), None);
    h.press("Enter");
    assert_eq!(h.steps.len(), 1, "S17 is 1 key");
    assert_eq!(opens(&h), 1);
    assert!(matches!(notice(&h), Some(Notice::Opened { .. })));
    assert_eq!(on_stage(&h), Some(fid(ASK_AWAY_2)));
    board_read(&mut h);
    assert_eq!(h.fx.state.stage.queue.counts.opened, opened + 1);
    assert_eq!(h.cmds.len(), 1, "{:?}", h.cmds);

    // S18: hand off the 2 oldest asks, then answer the third (hosted, yes):
    // `Enter`, hold, `Enter`, hold, `y`, `Enter` = 6.
    let mut h = Harness::new(Layout::Stage, mini(true));
    let mut count = 0;
    for away in [ASK_AWAY, ASK_AWAY_2] {
        assert_eq!(on_stage(&h).unwrap_or_else(|| fid(ASK_AWAY)), fid(away));
        h.press("Enter");
        // The hold after the advance: a blind `Enter` on the item that came is dropped.
        h.feed(&[after_hold()]);
        count += 2;
    }
    assert_eq!(opens(&h), 2, "{:?}", h.cmds);
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    h.press("y Enter");
    count += 2;
    assert_eq!(count, 6, "S18 is 4 keys and two holds");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    assert_eq!(answers(&h)[0].1.session_id, fid(ASK_YES_NO));
    h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);

    // S19: back in Neil, one opened ask was not answered: no key. Set aside names both,
    // one `moving again`, one `still waits · checked 12s ago`.
    let n = h.steps.len();
    h.now_ms += 60_000;
    moves(&mut h, ASK_AWAY);
    board_read(&mut h);
    h.fx.state.source_as_of.cloud = Some(h.now_ms / 1000 - 12);
    let rows = handoff::set_aside(&h.fx.state);
    let said = |i: usize| {
        let row = rows.iter().find(|r| r.id == fid(i)).expect("a row");
        (row.title.clone(), row.said_text(h.fx.state.stage_clock))
    };
    assert_eq!(said(ASK_AWAY), (h.title(ASK_AWAY), "moving again".into()));
    let waits = "still waits · checked 12s ago".to_string();
    assert_eq!(said(ASK_AWAY_2), (h.title(ASK_AWAY_2), waits));
    assert_eq!(h.steps.len(), n, "S19 is 0 keys");
}

// ---------------------------------------------------------------------------------------
// Phase 7: the hold timer, the pointer on chips, shell tabs, a started session, new session…
// ---------------------------------------------------------------------------------------

/// §11: a hold ends by the clock. The app sleeps once until `hold_until` and sends one
/// `Tick` (`HoldTimer`); the tick ends the hold, emits nothing, and leaves no timer.
#[test]
fn a_tick_at_the_hold_end_ends_the_hold_and_arms_no_timer() {
    use neil_ui::stage::{Arm, HoldTimer};
    let hold = |h: &Harness| h.fx.state.stage_vm.hold_until;
    let mut h = stage(Scope::HostedYesNo);
    let mut timer = HoldTimer::default();
    assert_eq!(timer.set(hold(&h)), Arm::Keep, "no hold: no timer");
    h.feed(&[Key::FocusGain]);
    let until = hold(&h).expect("a focus gain holds");
    assert_eq!(timer.set(hold(&h)), Arm::Sleep(until));
    // Events that leave the hold as it is ask for no second sleep.
    h.feed(&[Key::Advance(100), Key::FocusLoss]);
    assert_eq!(hold(&h), Some(until));
    assert_eq!(timer.set(hold(&h)), Arm::Keep);
    // A dropped key restarts the hold (F3): the one sleep is replaced.
    h.press("y");
    let later = hold(&h).expect("the hold restarted");
    assert!(later > until);
    assert_eq!(selection(&h), None, "the key was dropped");
    assert_eq!(timer.set(hold(&h)), Arm::Sleep(later));
    // A tick before the time changes nothing.
    h.feed(&[Key::Advance(later - h.now_ms - 1)]);
    assert_eq!(timer.set(hold(&h)), Arm::Keep);
    // The tick at the time ends the hold with no command and nothing to sleep for.
    let n = h.cmds.len();
    h.feed(&[Key::Advance(1)]);
    assert_eq!(h.now_ms, later);
    assert_eq!(hold(&h), None, "the tick ended the hold");
    assert_eq!(h.cmds.len(), n, "a tick emits nothing");
    assert_eq!(timer.set(hold(&h)), Arm::Stop);
    assert_eq!(timer.set(hold(&h)), Arm::Keep, "no timer is left");
    h.feed(&[Key::Advance(5000)]);
    assert_eq!(timer.set(hold(&h)), Arm::Keep, "a later tick arms none");
    // After the hold the keys act again (`Left`, a non-text key: the dropped key was a
    // text event, T3).
    h.press("Left y");
    assert_eq!(selection(&h), Some(AnswerKey::Yes));
}

/// PLAN 7.8, S14: a click on an option selects, a click on `Enter send` sends: 2 acts. A
/// click is a non-text event (F4) and is never held (F3).
#[test]
fn scenario_s14_replays_with_the_pointer() {
    // As S1: the stage starts on the oldest question.
    let mut h = Harness::new(Layout::Stage, hosted_asks());
    h.feed(&[chip("y")]);
    assert_eq!(selection(&h), Some(AnswerKey::Yes), "a click selects");
    assert!(h.cmds.is_empty(), "a click on an option sent {:?}", h.cmds);
    h.feed(&[chip("Enter")]);
    assert!(
        matches!(outside(&h)[..], [Cmd::Answer { a: Answer::Yes, .. }]),
        "{:?}",
        h.cmds
    );
    assert_eq!(h.steps.len(), 2, "S14 is 2 acts");

    // A numbered ask: the option's digit, then `Enter send`.
    let mut h = stage(Scope::HostedNumbered);
    h.feed(&[chip("2"), chip("Enter")]);
    assert!(
        matches!(outside(&h)[..], [Cmd::Answer { a: Answer::Option(d), .. }] if d.get() == 2),
        "{:?}",
        h.cmds
    );

    // `Enter send` with nothing selected sends nothing; a selection lives for one event.
    let mut h = stage(Scope::HostedYesNo);
    h.feed(&[chip("Enter")]);
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    h.feed(&[chip("y"), chip("w"), chip("Enter")]);
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);

    // F4: after typed text a click on an option still selects, and locks nothing; the
    // click is the non-text event before the `Enter` key.
    let mut h = stage(Scope::HostedYesNo);
    h.press("w");
    h.feed(&[chip("n")]);
    assert_eq!(selection(&h), Some(AnswerKey::No));
    assert!(!locked(&h));
    h.press("Enter");
    assert!(
        matches!(outside(&h)[..], [Cmd::Answer { a: Answer::No, .. }]),
        "{:?}",
        h.cmds
    );

    // F3: a click is not held; the typed key in the same hold is.
    let mut h = stage(Scope::HostedYesNo);
    h.feed(&[Key::FocusGain]).press("y");
    assert_eq!(selection(&h), None, "the hold drops the key");
    h.feed(&[chip("y")]);
    assert_eq!(
        selection(&h),
        Some(AnswerKey::Yes),
        "the hold does not drop a click"
    );

    // A chip only does what its key does: `a` opens the confirm, the chip of
    // `Ctrl+Enter` accepts it (T1). A chord with no action here does nothing.
    let mut h = stage(Scope::HostedYesNo);
    h.feed(&[chip("a")]);
    assert!(confirm_open(&h) && h.cmds.is_empty(), "{:?}", h.cmds);
    h.feed(&[chip("q")]);
    assert!(confirm_open(&h) && !locked(&h), "a chip with no action");
    h.feed(&[chip("Ctrl+Enter")]);
    assert!(matches!(outside(&h)[..], [Cmd::Archive(_)]), "{:?}", h.cmds);
}

/// §12.2: `Ctrl+Shift+T` gives the keyboard back to Neil; the pane keeps its tab.
/// §12.3 "Hosted session": `Alt+1`–`5` show shell n (again: the agent tab), `Alt+H` the
/// history tab (again: the agent tab). None of them gives the keyboard to a terminal.
#[test]
fn shell_tab_chords_and_the_leave_chord() {
    let id = fid(MOVING);
    let tab = |h: &Harness| h.fx.state.stage_vm.pane().map(|p| p.tab);
    let mut h = stage(Scope::Moving);
    h.press("Alt+T");
    assert_eq!(h.term_focus(), Some(&id), "Alt+T types in the new shell");
    assert_eq!(tab(&h), Some(TermTab::Shell(1)));
    h.press("Ctrl+Shift+T");
    assert_eq!(h.term_focus(), None, "Ctrl+Shift+T leaves");
    assert_eq!(tab(&h), Some(TermTab::Shell(1)), "the tab stays");
    assert_eq!(on_stage(&h), Some(id.clone()));
    let n = h.cmds.len();
    h.press("Alt+1");
    assert_eq!(
        tab(&h),
        Some(TermTab::Agent),
        "Alt+1 on shell 1: the agent tab"
    );
    h.press("Alt+1");
    assert_eq!(tab(&h), Some(TermTab::Shell(1)));
    h.press("Alt+3");
    assert_eq!(tab(&h), Some(TermTab::Shell(1)), "no shell 3: nothing");
    assert_eq!(h.cmds.len(), n, "a tab change emits nothing");
    h.press("Alt+H");
    assert_eq!(tab(&h), Some(TermTab::History));
    assert!(
        matches!(
            h.cmds[n..],
            [(_, Cmd::Local(neil_ui::view::LocalCmd::History { .. }))]
        ),
        "the history is read: {:?}",
        &h.cmds[n..]
    );
    h.press("Alt+H");
    assert_eq!(tab(&h), Some(TermTab::Agent), "Alt+H again: the agent tab");
    assert_eq!(h.term_focus(), None, "no tab chord gives the keyboard");
    assert_eq!(h.cmds.len(), n + 1);
}

/// §6.5, §2.2: a session started on an item (`f` start a session on it…) is an act on
/// the item: one entry of Handled, with the key of the item and no text.
#[test]
fn a_started_session_is_in_handled() {
    let mut h = Harness::new(Layout::Stage, part(false, MINI, (2, 1, 0)));
    let q = h.fx.state.stage.queue.clone();
    let item = (q.items.iter().find(|i| i.kind == ItemKind::Pr)).expect("a pull request");
    neil_ui::stage::open(&mut h.fx.state, ObjectRef::of_item(&item.key).unwrap());
    h.press("f");
    assert!(h.fx.state.stage_vm.handled.is_empty(), "the key only opens");
    h.press("Ctrl+Enter");
    assert!(h.fx.state.stage_vm.handled.is_empty(), "nothing started");
    h.feed(&[text("fix the failing check")]).press("Ctrl+Enter");
    assert_eq!(spawns(&h).len(), 1, "{:?}", h.cmds);
    let handled = &h.fx.state.stage_vm.handled;
    let [a] = &handled[..] else {
        panic!("one entry: {handled:?}");
    };
    assert_eq!((&a.key, a.act), (&item.key, ActKind::Started));
    assert_eq!(a.at, h.now_ms / 1000);
    assert!(
        h.fx.state.stage_vm.undo.is_empty(),
        "a start is not taken back"
    );
}

/// §9.7: new session… commits by `Ctrl+Enter` only, with the fields of the classic form
/// in its draft (first line: repository and place; then the task), as classic's
/// `Cmd::Spawn`. A draft that names no listed repository, or no task, starts nothing.
#[test]
fn new_session_dialog_starts_with_its_fields() {
    let opened = || {
        let mut h = stage(Scope::HostedYesNo);
        h.press("Ctrl+N");
        assert_eq!(layer(&h), Some(Layer::Dialog(Dialog::NewSession)));
        h
    };
    for draft in [
        "acme/api",
        "acme/api\n",
        "acme/api cloud\n\n",
        "fix the retry loop",
        "no/such-repo\nfix the retry loop",
        "acme/api moon\nfix the retry loop",
        "acme/api cloud more\nfix the retry loop",
    ] {
        let mut h = opened();
        h.feed(&[text(draft)]).press("Ctrl+Enter");
        assert!(h.cmds.is_empty(), "{draft:?}: {:?}", h.cmds);
        assert_eq!(
            layer(&h),
            Some(Layer::Dialog(Dialog::NewSession)),
            "{draft:?}"
        );
    }
    for (head, place) in [
        ("acme/api", None),
        ("acme/api local", Some(neil_core::Location::Local)),
        ("acme/api cloud", Some(neil_core::Location::Cloud)),
    ] {
        let mut h = opened();
        h.feed(&[text(head), key("Enter"), text("fix the retry loop")]);
        h.feed(&[key("Enter"), repeat("Ctrl+Enter")]);
        assert!(h.cmds.is_empty(), "text, Enter and a repeat start nothing");
        h.press("Ctrl+Enter");
        let (out, started) = (outside(&h), spawns(&h));
        assert_eq!(out.len(), 1, "{head:?}: one command: {out:?}");
        let [r] = started[..] else {
            panic!("{head:?}: {:?}", h.cmds);
        };
        assert_eq!(r.repo.as_ref().map(|r| r.as_str()), Some("acme/api"));
        assert_eq!((r.task.as_str(), r.location), ("fix the retry loop", place));
        assert_eq!((&r.parent, &r.dir, &r.agent), (&None, &None, &None));
        assert_eq!(layer(&h), None, "the dialog closed");
        h.press("Ctrl+Enter");
        assert_eq!(spawns(&h).len(), 1, "started twice");
    }
}

// =======================================================================================
// Task 12.1: the strip (§8.2, §12.2, R6). I6 (strip rename); no chip that goes to the PTY
// =======================================================================================

use neil_ui::stage::{pane::StageScreen, strip};

/// A working hosted session and two hosted sessions that will ask (the yes / no ask is
/// the older one).
const STRIP_FLEET: &[usize] = &[MOVING, ASK_YES_NO, ASK_NUMBERED];

/// Fixture session `i` stops asking: it was answered in its own terminal or elsewhere,
/// and works again. A board read and one event of the clock follow, as in the app.
fn answered_elsewhere(h: &mut Harness, i: usize) {
    let (at, from, now) = (h.at(i), h.at(MOVING), h.now_ms / 1000);
    let facts = h.fx.views[from].facts.clone();
    let v = &mut h.fx.views[at];
    v.facts.state = facts.state;
    v.facts.light = facts.light;
    v.attention.clear();
    v.last_change = now;
    h.fx.state.inbox_waits.remove(&fid(i));
    board_read(h);
    h.feed(&[Key::Advance(0)]);
}

/// Fixture session `i` asks (again): its view as the fixture made it, waiting since now.
fn ask_arrives(h: &mut Harness, i: usize, asking: &neil_board::SessionView) {
    let (at, now) = (h.at(i), h.now_ms / 1000);
    h.fx.views[at] = asking.clone();
    h.fx.state.inbox_waits.insert(fid(i), now);
    board_read(h);
    h.feed(&[Key::Advance(0)]);
}

/// A Focus stage on the working hosted session, with nothing in the queue: the two other
/// sessions do not ask yet (their asking views are returned). `in_terminal`: its terminal
/// has the keyboard, by `Alt+Enter`.
///
/// The stage is made a Focus stage as a session opened from a lens makes it; the panes of
/// task 12.2 add more ways.
fn strip_stage(in_terminal: bool) -> (Harness, [neil_board::SessionView; 2]) {
    let mut h = Harness::new(Layout::Stage, part(false, STRIP_FLEET, (0, 0, 0)));
    let asking = [ASK_YES_NO, ASK_NUMBERED].map(|i| h.fx.views[h.at(i)].clone());
    for i in [ASK_YES_NO, ASK_NUMBERED] {
        answered_elsewhere(&mut h, i);
    }
    assert!(queued(&h).is_empty(), "nothing waits: {:?}", queued(&h));
    h.feed(&[Key::Click(Click::Row(fid(MOVING)))]);
    let vm = &mut h.fx.state.stage_vm;
    vm.kind = StageKind::Focus;
    vm.panes = vec![Pane::new(ObjectRef::Session(fid(MOVING)), StageKind::Focus)];
    vm.back.clear();
    if in_terminal {
        h.press("Alt+Enter");
        assert_eq!(h.term_focus(), Some(&fid(MOVING)), "Alt+Enter gives it");
    }
    assert!(h.cmds.is_empty() && h.pty.is_empty(), "{:?}", h.cmds);
    (h, asking)
}

/// [`strip_stage`] after both asks arrived, the yes / no ask first.
fn strip_two_asks(in_terminal: bool) -> Harness {
    let (mut h, asking) = strip_stage(in_terminal);
    ask_arrives(&mut h, ASK_YES_NO, &asking[0]);
    h.feed(&[Key::Advance(5_000)]);
    ask_arrives(&mut h, ASK_NUMBERED, &asking[1]);
    assert_eq!(queued(&h).len(), 2, "both wait: {:?}", queued(&h));
    assert_eq!(
        on_stage(&h),
        Some(fid(MOVING)),
        "the pane keeps its session"
    );
    h
}

/// The strip of the pane in focus as it is drawn (`PaneVm::strip`).
fn strip_of(h: &Harness) -> Option<neil_ui::stage::watch_pane::StripVm> {
    let now = h.now_ms / 1000;
    match h.read(|st, ctx| neil_ui::stage::pane::screen(st, ctx, 1440.0, now)) {
        Some(StageScreen::Pane(p)) => p.strip,
        _ => None,
    }
}

fn strip_named(h: &Harness) -> Option<ItemKey> {
    h.fx.state.stage_vm.strip.named.clone()
}

fn strip_held(h: &Harness) -> bool {
    strip::chords_held(&h.fx.state, h.now_ms)
}

/// The session of the open visit (§8.3).
fn visit_of(h: &Harness) -> Option<SessionId> {
    match h.fx.state.stage_vm.visit().map(|p| &p.object) {
        Some(ObjectRef::Session(id)) => Some(id.clone()),
        _ => None,
    }
}

/// I6, third part (§8.2, §11 "Hold on the strip's chords after the strip renamed its
/// item", R6): when the strip changes the item it names by itself, `Ctrl+Shift+N` is
/// dropped for 0.8 s of the reducer's clock, in terminal focus and with the keys at Neil.
/// A dropped chord is not queued, goes nowhere (not to the PTY either) and does not
/// restart the hold. The strip shows `changed` until the next key, never until a time.
///
/// What is no rename and holds nothing: the first item the strip names, a second arrival
/// behind it, and the next item after the person's own `Ctrl+Shift+N`.
/// `Ctrl+Shift+L` is [`strip_rename_holds_look_too`] (it needs the visits of 12.5).
#[test]
fn strip_rename_holds_its_chords() {
    let (a, b) = (
        answer::ask_key(&fid(ASK_YES_NO)),
        answer::ask_key(&fid(ASK_NUMBERED)),
    );
    let put_off = |h: &Harness| h.fx.state.stage.put_off.clone();
    let changed = |h: &Harness| h.fx.state.stage_vm.strip.changed.clone();
    for in_terminal in [true, false] {
        let what = if in_terminal {
            "terminal focus"
        } else {
            "keys with Neil"
        };
        // Nothing waits: the strip names nothing and the chord does nothing (§12.2).
        let (mut h, asking) = strip_stage(in_terminal);
        assert_eq!(strip_named(&h), None, "{what}");
        h.press("Ctrl+Shift+N");
        assert!(put_off(&h).is_empty() && h.cmds.is_empty(), "{what}");
        // The first arrival is named. No rename: nothing is held.
        ask_arrives(&mut h, ASK_YES_NO, &asking[0]);
        assert_eq!(strip_named(&h), Some(a.clone()), "{what}");
        assert_eq!(changed(&h), None, "{what}: the first item is no rename");
        assert!(!strip_held(&h), "{what}: the first item holds nothing");
        // A second arrival: the strip keeps naming the older one.
        let mut h = strip_two_asks(in_terminal);
        assert_eq!(strip_named(&h), Some(a.clone()), "{what}");
        assert_eq!(changed(&h), None, "{what}");
        assert!(!strip_held(&h), "{what}");
        // The person's own `Ctrl+Shift+N`: the item is put off at once, the strip names
        // the next arrival, and that is no rename either: the next press acts.
        h.press("Ctrl+Shift+N");
        assert_eq!(put_off(&h), std::slice::from_ref(&a), "{what}");
        assert_eq!(strip_named(&h), Some(b.clone()), "{what}");
        assert_eq!(changed(&h), None, "{what}: my own act is no rename");
        assert!(!strip_held(&h), "{what}");
        h.press("Ctrl+Shift+N");
        assert_eq!(put_off(&h), [a.clone(), b.clone()], "{what}");
        assert_eq!(queued(&h).len(), 2, "{what}: put off is still in the queue");
        assert_eq!(on_stage(&h), Some(fid(MOVING)), "{what}: the pane stays");
        assert_eq!(h.term_focus().is_some(), in_terminal, "{what}");

        // The rename: the item the strip names is answered elsewhere while another one
        // waits. The strip names that one by itself.
        let renamed = || {
            let mut h = strip_two_asks(in_terminal);
            h.feed(&[Key::Advance(3_000)]);
            answered_elsewhere(&mut h, ASK_YES_NO);
            let t0 = h.now_ms;
            assert_eq!(strip_named(&h), Some(b.clone()), "{what}");
            assert_eq!(changed(&h), Some(a.clone()), "{what}");
            let until = h.fx.state.stage_vm.strip.held_until;
            assert_eq!(until, Some(t0 + strip::HOLD_MS), "{what}");
            assert!(strip_held(&h), "{what}");
            h
        };
        let h = renamed();
        // It says so, and names the new item.
        let s = strip_of(&h).unwrap_or_else(|| panic!("{what}: no strip"));
        assert_eq!(s.title, h.title(ASK_NUMBERED), "{what}");
        let words = s.label();
        for w in [
            "changed:",
            h.title(ASK_YES_NO).as_str(),
            "was answered elsewhere",
            "chords are off for a moment",
        ] {
            assert!(words.contains(w), "{what}: {w:?} not in {words:?}");
        }
        // It is a hold on the strip's chords only: the stage has none (§11).
        assert_eq!(h.fx.state.stage_vm.hold_until, None, "{what}");

        // Inside the hold the chord is dropped: at once, and at 799 ms.
        let mut h = renamed();
        let pty = h.pty.len();
        for wait in [0, 799] {
            h.feed(&[Key::Advance(wait)]);
            h.press("Ctrl+Shift+N");
            assert!(put_off(&h).is_empty(), "{what}: acted at +{wait} ms");
            assert_eq!(strip_named(&h), Some(b.clone()), "{what}: +{wait} ms");
            h.feed(&[repeat("Ctrl+Shift+N")]);
            assert!(put_off(&h).is_empty(), "{what}: a repeat event");
        }
        assert!(h.cmds.is_empty(), "{what}: {:?}", h.cmds);
        assert_eq!(h.pty.len(), pty, "{what}: a held chord went to the PTY");
        assert_eq!(h.term_focus().is_some(), in_terminal, "{what}");
        // It ends at 800 ms. The dropped presses did not restart it and were not queued.
        h.feed(&[Key::Advance(1)]);
        assert!(!strip_held(&h), "{what}: the hold was restarted");
        assert!(put_off(&h).is_empty(), "{what}: a dropped chord was queued");
        h.press("Ctrl+Shift+N");
        assert_eq!(
            put_off(&h),
            std::slice::from_ref(&b),
            "{what}: live at 800 ms"
        );

        // `changed` stays until the next key: time alone does not end it, a key does.
        let mut h = renamed();
        h.feed(&[Key::Advance(800), Key::Advance(60_000)]);
        assert_eq!(changed(&h), Some(a.clone()), "{what}: time ended it");
        assert!(!strip_held(&h), "{what}");
        h.press(if in_terminal { "x" } else { "Down" });
        assert_eq!(changed(&h), None, "{what}: the next key ends it");

        // Only the strip's two chords are held: Neil's other chords are live.
        let mut h = renamed();
        if in_terminal {
            h.press("Ctrl+Shift+T");
            assert_eq!(h.term_focus(), None, "{what}: leave is live in the hold");
        } else {
            h.press("Alt+S");
            assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens, "{what}");
        }
    }
}

/// I6, third part, for `Ctrl+Shift+L` (§8.3): with no rename it opens the item the strip
/// names as a visit at once; after a rename it is dropped for 0.8 s, so it never opens
/// the item that took the name while the hand was on its way. Then it opens the item
/// the strip names now.
#[test]
fn strip_rename_holds_look_too() {
    for in_terminal in [true, false] {
        let what = if in_terminal {
            "terminal focus"
        } else {
            "keys with Neil"
        };
        // No rename: the visit opens at once, on the item named.
        let mut h = strip_two_asks(in_terminal);
        assert_eq!(visit_of(&h), None, "{what}");
        h.press("Ctrl+Shift+L");
        assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "{what}");
        assert!(
            h.cmds.is_empty() && h.pty.is_empty(),
            "{what}: {:?}",
            h.cmds
        );

        // After a rename: dropped for 0.8 s.
        let mut h = strip_two_asks(in_terminal);
        h.feed(&[Key::Advance(3_000)]);
        answered_elsewhere(&mut h, ASK_YES_NO);
        assert!(strip_held(&h), "{what}");
        let before = stage_shown(&h);
        for wait in [0, 799] {
            h.feed(&[Key::Advance(wait)]);
            h.press("Ctrl+Shift+L");
            h.feed(&[repeat("Ctrl+Shift+L")]);
            assert_eq!(visit_of(&h), None, "{what}: a visit at +{wait} ms");
            assert_eq!(stage_shown(&h), before, "{what}: +{wait} ms");
            assert_eq!(h.term_focus().is_some(), in_terminal, "{what}");
        }
        assert!(
            h.cmds.is_empty() && h.pty.is_empty(),
            "{what}: {:?}",
            h.cmds
        );
        h.feed(&[Key::Advance(1)]);
        assert_eq!(visit_of(&h), None, "{what}: a dropped chord was queued");
        h.press("Ctrl+Shift+L");
        assert_eq!(visit_of(&h), Some(fid(ASK_NUMBERED)), "{what}: at 800 ms");
        // Opening a pane sends nothing and writes nothing.
        assert!(
            h.cmds.is_empty() && h.pty.is_empty(),
            "{what}: {:?}",
            h.cmds
        );
    }
}

/// Every chip the pane in focus draws while a terminal has the keyboard, with where it is.
fn terminal_chips(h: &Harness) -> Vec<(&'static str, neil_ui::stage::pane::Chip)> {
    let now = h.now_ms / 1000;
    let Some(StageScreen::Pane(p)) =
        h.read(|st, ctx| neil_ui::stage::pane::screen(st, ctx, 1440.0, now))
    else {
        return vec![];
    };
    let strip = p.strip.into_iter().flat_map(|s| s.chips);
    (strip.map(|c| ("the strip", c)))
        .chain(p.actions.chips.into_iter().map(|c| ("the action row", c)))
        .collect()
}

/// §8.2 "In terminal focus the strip draws reserved chords only": the chip is one of
/// [`strip::TERMINAL_CHIPS`], its chord is Neil's before the key is encoded (§12.2), it
/// resolves to the chip's action in the terminal scope, and it is not dim.
fn assert_reserved(what: &str, c: &neil_ui::stage::pane::Chip) {
    assert!(!c.chords.is_empty(), "{what}: a chip with no key");
    assert!(
        strip::TERMINAL_CHIPS.iter().any(|a| a.name == c.action),
        "{what}: {} ({}) is no chip of terminal focus",
        c.cap,
        c.action
    );
    assert!(!c.inert, "{what}: {} is dim", c.cap);
    for chord in &c.chords {
        assert_eq!(
            stage_route(chord),
            StageRoute::Neil,
            "{what}: {} goes to the PTY",
            c.cap
        );
        let a = KScope::Terminal.resolve(chord);
        assert_eq!(a.map(|a| a.name), Some(c.action), "{what}: {}", c.cap);
    }
}

/// "The strip draws no chip that goes to the PTY" (PLAN task 12.1; §8.2, §12.2, registry
/// test 9 for the strip).
///
/// 1. The registry: every action a strip may draw in terminal focus
///    ([`strip::TERMINAL_CHIPS`]) has a chord there, every chord of it is one of Neil's
///    reserved chords with an action (not `Ctrl+Enter`, which is held back and has none),
///    and no text key reaches it.
/// 2. The reducer: pressed in terminal focus, in the agent tab and in a shell tab, none
///    of them is written to the PTY.
/// 3. The view-models that exist today: whatever the pane in focus draws while a terminal
///    has the keyboard (its strip, and its action row, which stands in for the hosted
///    strip until 12.3) is such a chip; a strip drawn with the keys at Neil (the watch
///    pane) draws only keys that resolve to its action in the scope that has the keyboard.
///
/// The hosted strip is [`the_hosted_strip_draws_no_chip_that_goes_to_the_pty`].
#[test]
fn the_strip_draws_no_chip_that_goes_to_the_pty() {
    // 1.
    let mut chords = vec![];
    for a in strip::TERMINAL_CHIPS {
        let mine: Vec<&KeyChord> = (KScope::Terminal.bindings().iter())
            .filter(|b| b.action == Some(a))
            .map(|b| &b.chord)
            .collect();
        assert!(!mine.is_empty(), "{}: no chord in terminal focus", a.name);
        for c in mine {
            assert_eq!(stage_route(c), StageRoute::Neil, "{}", a.name);
            // A `Ctrl+Shift` chord, or for a terminal without the kitty protocol (TUI plan
            // E4) its `Alt+Shift` twin or `F10` (the menu).
            let twin = c.shift && c.ctrl != c.alt && !c.meta;
            assert!(twin || *c == kchord("F10"), "{}: {c:?}", a.name);
            assert!(!skeys::is_text_key(c), "{}", a.name);
            let chip = neil_ui::stage::pane::chip_of(KScope::Terminal, c);
            assert_eq!(chip.map(|c| c.action), Some(a.name));
            chords.push(c.clone());
        }
    }
    assert_eq!(chords.len(), 8, "{chords:?}");
    assert!(!chords.contains(&kchord("Ctrl+Enter")));
    assert_eq!(KScope::Terminal.resolve(&kchord("Ctrl+Enter")), None);
    assert_eq!(
        neil_ui::stage::pane::chip_of(KScope::Terminal, &kchord("Ctrl+Enter")),
        None,
        "the held back chord has no chip"
    );

    // 2.
    for shell in [false, true] {
        for c in &chords {
            let mut h = in_terminal(shell);
            let p = press_of(c);
            h.feed(&[Key::Press(p.clone())]);
            h.feed(&[Key::Press(Press { repeat: true, ..p })]);
            assert!(h.pty.is_empty(), "shell {shell}: {c:?} was written");
        }
    }

    // 3.
    let (mut in_term, mut term_chips, mut neil_chips) = (0, 0, 0);
    for (sc, f2) in runs(SESSION_SCOPES.iter().copied()) {
        for focus in [false, true] {
            for stream in ["", "Alt+Enter", "Alt+T", "t Alt+Enter"] {
                let what = format!("{sc:?} f2={f2} focus={focus} {stream:?}");
                let mut h = sc.start(Layout::Stage, f2);
                if focus {
                    let id = fid(sc.session().expect("a session scope"));
                    let vm = &mut h.fx.state.stage_vm;
                    vm.kind = StageKind::Focus;
                    vm.panes = vec![Pane::new(ObjectRef::Session(id), StageKind::Focus)];
                }
                h.feed(&evs(stream));
                if h.term_focus().is_some() {
                    in_term += 1;
                    assert_eq!(h.kscope(), KScope::Terminal, "{what}");
                    for (place, c) in terminal_chips(&h) {
                        term_chips += 1;
                        assert_reserved(&format!("{what}: {place}"), &c);
                    }
                } else if let Some(s) = strip_of(&h) {
                    let ks = h.kscope();
                    for c in &s.chips {
                        neil_chips += 1;
                        for chord in &c.chords {
                            let a = ks.resolve(chord).map(|a| a.name);
                            assert_eq!(a, Some(c.action), "{what}: strip chip {}", c.cap);
                        }
                    }
                }
            }
        }
    }
    assert!(
        in_term >= 8,
        "{in_term} streams gave a terminal the keyboard"
    );
    assert!(
        term_chips >= in_term,
        "{term_chips} chips in terminal focus"
    );
    assert!(neil_chips > 0, "no strip drew a chip with the keys at Neil");
}

/// §12.2 (PLAN task 12.4): `Ctrl+Shift+L` and `Ctrl+Shift+N` pressed in terminal focus are
/// Neil's before the key is encoded, in the agent tab and in a shell tab: nothing is
/// written to the PTY, the reducer gets the chord, and the terminal keeps the keyboard.
/// With no item named and none put off both do nothing. `Ctrl+Shift+N` puts the strip's
/// item off; a look puts nothing off and renames nothing. A missed `Shift` (`Ctrl+L`,
/// `Ctrl+N`) is the terminal's key.
///
/// What a look opens is the visit of task 12.5 ([`strip_rename_holds_look_too`]).
#[test]
fn look_and_not_now_in_terminal_focus_reach_the_reducer_not_the_pty() {
    let a = answer::ask_key(&fid(ASK_YES_NO));
    let b = answer::ask_key(&fid(ASK_NUMBERED));
    for chord in ["Ctrl+Shift+L", "Ctrl+Shift+N"] {
        assert_eq!(stage_route(&kchord(chord)), StageRoute::Neil, "{chord}");
        // Nothing waits: the chord does nothing, a repeat event too.
        let (mut h, _) = strip_stage(true);
        let before = stage_shown(&h);
        h.press(chord);
        h.feed(&[repeat(chord)]);
        assert!(
            h.pty.is_empty() && h.cmds.is_empty(),
            "{chord}: {:?}",
            h.cmds
        );
        assert_eq!(stage_shown(&h), before, "{chord}");
        assert!(h.fx.state.stage.put_off.is_empty(), "{chord}");
        assert_eq!(h.term_focus(), Some(&fid(MOVING)), "{chord}");
        // In a shell tab the chord is Neil's too.
        for shell in [false, true] {
            let mut h = in_terminal(shell);
            h.press(chord);
            assert!(h.pty.is_empty(), "shell {shell}: {chord} was written");
            assert_eq!(h.kscope(), KScope::Terminal, "shell {shell}: {chord}");
        }
    }
    // Two asks wait. A look: nothing is put off, the strip names the same item.
    let mut h = strip_two_asks(true);
    h.press("Ctrl+Shift+L");
    assert!(h.pty.is_empty() && h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(strip_named(&h), Some(a.clone()));
    assert!(h.fx.state.stage.put_off.is_empty());
    // Not now: the item is put off and the strip names the next arrival.
    let mut h = strip_two_asks(true);
    h.press("Ctrl+Shift+N");
    assert!(h.pty.is_empty() && h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(h.fx.state.stage.put_off, std::slice::from_ref(&a));
    assert_eq!(strip_named(&h), Some(b));
    assert_eq!(h.term_focus(), Some(&fid(MOVING)));
    // A missed Shift is written, and Neil does nothing with it.
    for (missed, byte) in [("Ctrl+L", 0x0c), ("Ctrl+N", 0x0e)] {
        let mut h = strip_two_asks(true);
        h.press(missed);
        assert_eq!(h.pty.len(), 1, "{missed}: {:?}", h.pty);
        assert_eq!(strip_named(&h), Some(a.clone()), "{missed}");
        assert!(h.fx.state.stage.put_off.is_empty(), "{missed}");
        let c = kchord(missed);
        let m = neil_ui::termkeys::Mods {
            ctrl: true,
            ..Default::default()
        };
        let sent = neil_ui::termkeys::encode_key(&c.key, None, m, Default::default(), true);
        assert_eq!(sent, Some(vec![byte]), "{missed}");
    }
}

/// The same for the strip of a hosted pane (§8.2, the column "Chips, terminal focus"), in
/// every state the harness reaches: idle, a new ask, a second one behind it, `changed`,
/// put off, and the commit-chord notice. A new ask draws exactly `Ctrl+Shift+L look` and
/// `Ctrl+Shift+N not now`; the commit-chord notice draws `Ctrl+Shift+T leave` only.
#[test]
fn the_hosted_strip_draws_no_chip_that_goes_to_the_pty() {
    let chords = |h: &Harness| -> Vec<KeyChord> {
        let s = strip_of(h).expect("a hosted pane in Focus has the strip, always");
        for c in &s.chips {
            assert_reserved("the hosted strip", c);
        }
        s.chips.iter().flat_map(|c| c.chords.clone()).collect()
    };
    // The legacy-terminal chords are the ones drawn (TUI plan E4).
    let two = [kchord("Alt+Shift+L"), kchord("Alt+Shift+N")];
    // Idle: the strip is there and has no chip.
    let (mut h, asking) = strip_stage(true);
    assert_eq!(chords(&h), []);
    // A new ask, and a second one behind it.
    ask_arrives(&mut h, ASK_YES_NO, &asking[0]);
    assert_eq!(chords(&h), two);
    let mut h = strip_two_asks(true);
    assert_eq!(chords(&h), two);
    // `changed`: the same two.
    answered_elsewhere(&mut h, ASK_YES_NO);
    assert!(h.fx.state.stage_vm.strip.changed.is_some());
    assert_eq!(chords(&h), two);
    // Put off: the same two.
    let mut h = strip_two_asks(true);
    h.press("Ctrl+Shift+N Ctrl+Shift+N");
    assert_eq!(h.fx.state.stage.put_off.len(), 2);
    assert_eq!(chords(&h), two);
    // The commit chord in a terminal: `Alt+Shift+T leave`, until the next key.
    let (mut h, _) = strip_stage(true);
    h.press("Ctrl+Enter");
    assert!(h.fx.state.stage_vm.commit_held && h.pty.is_empty());
    assert_eq!(chords(&h), [kchord("Alt+Shift+T")]);
    // With the keys at Neil a new ask draws the same two, and they resolve there.
    let h = strip_two_asks(false);
    let s = strip_of(&h).expect("the strip");
    let drawn: Vec<KeyChord> = s.chips.iter().flat_map(|c| c.chords.clone()).collect();
    assert_eq!(drawn, two);
    for c in &s.chips {
        let a = h.kscope().resolve(&c.chords[0]).map(|a| a.name);
        assert_eq!(a, Some(c.action), "{}", c.cap);
    }
}

// ---------------------------------------------------------------------------------------
// §8.3: visits and the short pane (PLAN task 12.5)
// ---------------------------------------------------------------------------------------

use neil_ui::stage::visit::{self, Place};

/// The window read the terminal of fixture session `i`: the screen and the cursor row, of
/// a grid of 40 rows.
fn term_at(h: &mut Harness, i: usize, alt: bool, row: u16) {
    let at = neil_vt::CursorPlace {
        alt_screen: Some(alt),
        cursor_row: row,
        rows: 40,
    };
    h.fx.state.stage_vm.term_place = Some((fid(i), at));
}

/// The session of the short pane of a visit (`StageVm::inset`).
fn inset_of(h: &Harness) -> Option<SessionId> {
    match h.fx.state.stage_vm.inset.as_ref().map(|p| &p.object) {
        Some(ObjectRef::Session(id)) => Some(id.clone()),
        _ => None,
    }
}

/// The sessions of the panes of the stage itself.
fn stage_panes(h: &Harness) -> Vec<ObjectRef> {
    let vm = &h.fx.state.stage_vm;
    vm.panes.iter().map(|p| p.object.clone()).collect()
}

/// Two asks wait behind a terminal on its main screen with the cursor at row 30: a look
/// opens the short pane.
fn short_visit(in_terminal: bool) -> Harness {
    let mut h = strip_two_asks(in_terminal);
    term_at(&mut h, MOVING, false, 30);
    h.press("Ctrl+Shift+L");
    assert_eq!(inset_of(&h), Some(fid(ASK_YES_NO)));
    h
}

/// The strip of the pane under the short pane, as words.
fn strip_words(h: &Harness) -> String {
    strip_of(h).map(|s| s.label()).unwrap_or_default()
}

/// §8.3 "Where": the visit is the short pane (`Stage.inset`) only when the terminal of
/// the pane in focus is on its main screen (not DEC mode 1049) and the cursor row is below
/// the rows the short pane covers. Otherwise, and with nothing read, it is a full pane on
/// the stage. Either way the snapshot with terminal focus goes on `back`, the mode word is
/// `Answer`, nothing is sent or written, and no grid is asked for (I14).
#[test]
fn a_visit_is_the_short_pane_only_on_the_main_screen_with_the_cursor_below() {
    let covered = visit::short_rows(0.0);
    assert!(
        (15..25).contains(&covered),
        "about 320 px of rows: {covered}"
    );
    // (what the window read, where the visit is)
    type Read = Option<(usize, bool, u16)>;
    let cases: [(Read, Place); 7] = [
        (None, Place::Full),
        (Some((MOVING, false, 30)), Place::Short),
        (Some((MOVING, false, covered)), Place::Short),
        (Some((MOVING, false, covered - 1)), Place::Full),
        (Some((MOVING, false, 0)), Place::Full),
        (Some((MOVING, true, 30)), Place::Full),
        // The terminal of another session says nothing about this pane.
        (Some((ASK_NUMBERED, false, 30)), Place::Full),
    ];
    for in_terminal in [true, false] {
        for (read, want) in &cases {
            let what = format!("terminal focus {in_terminal}, read {read:?}");
            let mut h = strip_two_asks(in_terminal);
            if let Some((i, alt, row)) = read {
                term_at(&mut h, *i, *alt, *row);
            }
            let back = h.fx.state.stage_vm.back.len();
            let grid = h.fx.state.stage_vm.grid_ask.clone();
            h.press("Ctrl+Shift+L");
            let vm = &h.fx.state.stage_vm;
            assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "{what}");
            let visit = vm.visit().expect("a visit");
            assert!(visit.visit, "{what}: the same `Pane`, marked a visit");
            match want {
                Place::Short => {
                    assert_eq!(inset_of(&h), Some(fid(ASK_YES_NO)), "{what}");
                    assert_eq!(
                        stage_panes(&h),
                        [ObjectRef::Session(fid(MOVING))],
                        "{what}: the terminal pane stays under it"
                    );
                }
                Place::Full => {
                    assert_eq!(inset_of(&h), None, "{what}");
                    assert_eq!(
                        stage_panes(&h),
                        [ObjectRef::Session(fid(ASK_YES_NO))],
                        "{what}: a full pane on the stage"
                    );
                }
            }
            // The snapshot with the terminal focus is on `back`.
            assert_eq!(vm.back.len(), back + 1, "{what}");
            let snap = vm.back.last().unwrap();
            assert_eq!(snap.term_focus, in_terminal, "{what}");
            assert_eq!(snap.panes[0].object, ObjectRef::Session(fid(MOVING)));
            // The visit has the keys: no terminal has them, the scope is the visit's.
            assert_eq!(h.term_focus(), None, "{what}");
            assert!(matches!(h.kscope(), KScope::Visit(_)), "{what}");
            assert_eq!(
                on_stage(&h),
                Some(fid(ASK_YES_NO)),
                "{what}: it has the keys"
            );
            let line = neil_ui::stage::line::line_of(&h.fx.state);
            assert_eq!(line.mode, "Answer", "{what}");
            // Nothing left, nothing was written, the grid was not asked for.
            assert!(h.cmds.is_empty() && h.pty.is_empty(), "{what}");
            assert_eq!(h.fx.state.stage_vm.grid_ask, grid, "{what}: I14");
            // The strip keeps naming the item; nothing was put off.
            assert_eq!(
                strip_named(&h),
                Some(answer::ask_key(&fid(ASK_YES_NO))),
                "{what}"
            );
            assert!(h.fx.state.stage.put_off.is_empty(), "{what}");
        }
    }
}

/// §8.3 "`Esc` without an act": the visit closes, the terminal has the keyboard again when
/// it had it (I11: `Esc` to a snapshot), the strip keeps naming the item, and the way back
/// is as long as before. The grid of the terminal behind is not asked for (I14).
#[test]
fn esc_without_an_act_closes_the_visit_and_the_strip_keeps_the_item() {
    for in_terminal in [true, false] {
        for short in [true, false] {
            let what = format!("terminal focus {in_terminal}, short {short}");
            let mut h = strip_two_asks(in_terminal);
            let before = stage_shown(&h);
            let back = h.fx.state.stage_vm.back.len();
            let grid = h.fx.state.stage_vm.grid_ask.clone();
            if short {
                term_at(&mut h, MOVING, false, 30);
            }
            h.press("Ctrl+Shift+L");
            assert_eq!(inset_of(&h).is_some(), short, "{what}");
            h.press("Esc");
            assert_eq!(visit_of(&h), None, "{what}");
            assert_eq!(stage_shown(&h), before, "{what}");
            assert_eq!(h.fx.state.stage_vm.back.len(), back, "{what}");
            assert_eq!(h.term_focus().is_some(), in_terminal, "{what}");
            if in_terminal {
                assert_eq!(h.term_focus(), Some(&fid(MOVING)), "{what}");
            }
            assert_eq!(
                strip_named(&h),
                Some(answer::ask_key(&fid(ASK_YES_NO))),
                "{what}"
            );
            assert_eq!(h.fx.state.stage_vm.strip.outcome, None, "{what}");
            assert!(h.cmds.is_empty() && h.pty.is_empty(), "{what}");
            assert_eq!(h.fx.state.stage_vm.grid_ask, grid, "{what}: I14");
            // The look opens it again.
            h.press("Ctrl+Shift+L");
            assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "{what}");
        }
    }
}

/// §8.3, I1: a visit is a stage pane with the same reducer path and guard. `y` selects,
/// `Enter` sends through the guard issued at the press; on delivery nothing advances: the
/// pane stays and says `sent`, a late `Enter` or `y` reaches nothing, and `Esc` goes back
/// to the terminal with terminal focus. The strip then says `sent … you are back in the
/// terminal` until the next key, and names the next arrival with no rename.
#[test]
fn an_answer_in_a_visit_sends_by_the_guard_and_nothing_advances() {
    for short in [true, false] {
        let what = if short { "short pane" } else { "full pane" };
        let mut h = strip_two_asks(true);
        if short {
            term_at(&mut h, MOVING, false, 30);
        }
        let grid = h.fx.state.stage_vm.grid_ask.clone();
        h.press("Ctrl+Shift+L");
        assert_eq!(
            h.kscope(),
            KScope::Visit(ObjectKind::HostedAskYesNo),
            "{what}"
        );
        h.press("y");
        assert_eq!(selection(&h), Some(AnswerKey::Yes), "{what}");
        assert!(h.cmds.is_empty(), "{what}: a selection sends nothing");
        h.press("Enter");
        let got = answers(&h);
        assert_eq!(got.len(), 1, "{what}: {:?}", h.cmds);
        assert_eq!(got[0].1.session_id, fid(ASK_YES_NO), "{what}");
        assert_eq!(got[0].2, &Answer::Yes, "{what}");
        // The delivery: nothing advances, in the default `ui.advance = auto`.
        assert_eq!(h.fx.state.stage_vm.advance, Advance::Auto);
        let shown = stage_shown(&h);
        h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
        assert_eq!(stage_shown(&h), shown, "{what}: the stage moved");
        assert_eq!(
            visit_of(&h),
            Some(fid(ASK_YES_NO)),
            "{what}: the pane stays"
        );
        assert_eq!(
            h.fx.state.stage_vm.hold_until, None,
            "{what}: no app change"
        );
        assert_eq!(h.card(), Some(Card::Sent), "{what}");
        if short {
            let words = strip_words(&h);
            assert!(words.contains("delivered · shown below"), "{words}");
        }
        // A late `Enter` or `y` reaches nothing (`y` is a stray key now: it locks, and
        // `Esc` only unlocks).
        h.press("Enter");
        h.feed(&[Key::Advance(1_000)]);
        h.press("y Enter Esc y Enter Esc");
        assert_eq!(answers(&h).len(), 1, "{what}: {:?}", h.cmds);
        assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "{what}: unlock only");
        assert!(!locked(&h), "{what}");
        // `Esc`: back in the terminal, typing again.
        h.press("Esc");
        assert_eq!(visit_of(&h), None, "{what}");
        assert_eq!(h.term_focus(), Some(&fid(MOVING)), "{what}");
        assert_eq!(stage_panes(&h), [ObjectRef::Session(fid(MOVING))], "{what}");
        assert_eq!(h.fx.state.stage_vm.grid_ask, grid, "{what}: I14");
        assert!(h.pty.is_empty(), "{what}: {:?}", h.pty);
        let words = strip_words(&h);
        // The other ask waits: the strip names it, by the person's act (no hold).
        assert_eq!(
            strip_named(&h),
            Some(answer::ask_key(&fid(ASK_NUMBERED))),
            "{what}"
        );
        assert!(!strip_held(&h), "{what}: my own answer is no rename");
        assert_eq!(h.fx.state.stage_vm.strip.changed, None, "{what}");
        let out = h.fx.state.stage_vm.strip.outcome.clone();
        assert_eq!(
            out,
            Some(strip::Outcome::Sent {
                key: answer::ask_key(&fid(ASK_YES_NO)),
                answer: Some(AnswerKey::Yes)
            }),
            "{what}: {words}"
        );
        // The board read after it: the answered ask left the queue. No rename, no hold.
        answered_elsewhere(&mut h, ASK_YES_NO);
        assert!(!strip_held(&h), "{what}");
        assert_eq!(h.fx.state.stage_vm.strip.changed, None, "{what}");
        // The outcome stays until the next key, which the terminal gets.
        h.press("x");
        assert_eq!(h.pty.len(), 1, "{what}");
        assert_eq!(h.fx.state.stage_vm.strip.outcome, None, "{what}");
    }
}

/// §8.2 "sent, returned": with no other arrival the strip says what was sent and where
/// the person is, with the menu chord only, until the next key.
#[test]
fn the_strip_says_sent_and_returned_after_a_visit() {
    let (mut h, asking) = strip_stage(true);
    ask_arrives(&mut h, ASK_YES_NO, &asking[0]);
    term_at(&mut h, MOVING, false, 30);
    h.press("Ctrl+Shift+L y Enter");
    h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
    h.press("Esc");
    assert_eq!(h.term_focus(), Some(&fid(MOVING)));
    let s = strip_of(&h).expect("the strip");
    let title = h.title(ASK_YES_NO);
    assert_eq!(
        s.text,
        format!("sent  y to {title} · delivered · you are back in the terminal")
    );
    let caps: Vec<_> = s.chips.iter().flat_map(|c| c.chords.clone()).collect();
    assert_eq!(caps, [kchord("F10")]);
    h.press("x");
    assert!(!strip_words(&h).contains("sent"), "{}", strip_words(&h));
}

/// §8.2 "not sent", §17 row 26: an `Enter` in a visit that cannot send says "Not sent" on
/// the card and stays (§11); after `Esc` the strip says `not sent · {title} · {reason} ·
/// nothing was delivered` with `Ctrl+Shift+L look`, and the look opens the item again.
#[test]
fn not_sent_from_a_visit_is_on_the_strip_with_look() {
    let mut h = strip_two_asks(true);
    term_at(&mut h, MOVING, false, 30);
    h.press("Ctrl+Shift+L");
    h.guard_off.insert(fid(ASK_YES_NO));
    h.press("y Enter");
    assert!(answers(&h).is_empty(), "{:?}", h.cmds);
    assert_eq!(note(&h), Some(CardNote::NotSent));
    assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "it stays on the item");
    h.press("Esc");
    assert_eq!(h.term_focus(), Some(&fid(MOVING)));
    let s = strip_of(&h).expect("the strip");
    let title = h.title(ASK_YES_NO);
    assert_eq!(
        s.text,
        format!("not sent · {title} · the question changed · nothing was delivered")
    );
    let caps: Vec<_> = s.chips.iter().flat_map(|c| c.chords.clone()).collect();
    assert_eq!(caps, [kchord("Alt+Shift+L")]);
    for c in &s.chips {
        assert_reserved("the strip after a visit", c);
    }
    h.guard_off.clear();
    h.press("Ctrl+Shift+L");
    assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)));
    assert_eq!(
        h.fx.state.stage_vm.strip.outcome, None,
        "until the next key"
    );
    h.press("y Enter");
    assert_eq!(answers(&h).len(), 1);
}

/// §8.2, R6: when the strip renamed its item by itself, a pane opened from it starts with
/// the note "Not the item the strip named before": after the hold, and also when a look
/// was dropped in the hold first. With no rename, and after another key, there is none.
#[test]
fn a_visit_after_a_rename_starts_with_the_note() {
    let note_of = |h: &Harness| -> Option<&'static str> {
        let now = h.now_ms / 1000;
        let p = match h.read(|st, ctx| neil_ui::stage::pane::screen(st, ctx, 1440.0, now)) {
            Some(StageScreen::Pane(p)) => p,
            _ => panic!("no pane"),
        };
        let v = match &p.inset {
            Some(i) => i.visit.clone(),
            None => p.visit.clone(),
        };
        v.expect("a visit").note
    };
    for (in_terminal, short) in [(true, true), (true, false), (false, false)] {
        let what = format!("terminal focus {in_terminal}, short {short}");
        let renamed = || {
            let mut h = strip_two_asks(in_terminal);
            if short {
                term_at(&mut h, MOVING, false, 30);
            }
            h.feed(&[Key::Advance(3_000)]);
            answered_elsewhere(&mut h, ASK_YES_NO);
            assert!(strip_held(&h), "{what}");
            h
        };
        // After the hold.
        let mut h = renamed();
        h.feed(&[Key::Advance(800)]);
        h.press("Ctrl+Shift+L");
        assert_eq!(visit_of(&h), Some(fid(ASK_NUMBERED)), "{what}");
        assert_eq!(note_of(&h), Some(visit::RENAMED_NOTE), "{what}");
        assert_eq!(visit::RENAMED_NOTE, "Not the item the strip named before");
        // A look dropped in the hold: the strip still says `changed`, and the look after
        // the hold opens the new item with the note.
        let mut h = renamed();
        h.press("Ctrl+Shift+L");
        assert_eq!(visit_of(&h), None, "{what}: dropped");
        assert!(strip_words(&h).contains("changed:"), "{what}");
        h.feed(&[Key::Advance(800)]);
        h.press("Ctrl+Shift+L");
        assert_eq!(visit_of(&h), Some(fid(ASK_NUMBERED)), "{what}");
        assert_eq!(note_of(&h), Some(visit::RENAMED_NOTE), "{what}");
        // The note stays while the visit is open; the next visit has none.
        h.press("Esc");
        h.press("Ctrl+Shift+L");
        assert_eq!(note_of(&h), None, "{what}: a second visit");
        // No rename: no note.
        let mut h = strip_two_asks(in_terminal);
        h.press("Ctrl+Shift+L");
        assert_eq!(note_of(&h), None, "{what}: no rename");
    }
    // Another key ended `changed` before the look: the person saw the new name.
    let mut h = strip_two_asks(false);
    h.feed(&[Key::Advance(3_000)]);
    answered_elsewhere(&mut h, ASK_YES_NO);
    h.feed(&[Key::Advance(800)]);
    h.press("Alt+B Ctrl+Shift+L");
    assert_eq!(visit_of(&h), Some(fid(ASK_NUMBERED)));
    assert_eq!(note_of(&h), None);
}

/// §8.3 "Keys": `Ctrl+Shift+L` in the short pane shows the same item as a full pane, still
/// a visit, with what was typed there; `Esc` still goes back to the terminal. A key that
/// changes the stage under the short pane closes it; the way back still ends in the
/// terminal.
#[test]
fn the_short_pane_becomes_the_full_pane_and_closes_with_the_stage() {
    let mut h = short_visit(true);
    let back = h.fx.state.stage_vm.back.len();
    h.press("Ctrl+Shift+L");
    h.feed(&[repeat("Ctrl+Shift+L")]);
    assert_eq!(inset_of(&h), None);
    assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "still a visit");
    assert_eq!(stage_panes(&h), [ObjectRef::Session(fid(ASK_YES_NO))]);
    assert_eq!(h.fx.state.stage_vm.back.len(), back, "no new step");
    assert!(matches!(h.kscope(), KScope::Visit(_)));
    h.press("y Enter");
    assert_eq!(answers(&h).len(), 1, "the same path");
    h.press("Esc");
    assert_eq!(h.term_focus(), Some(&fid(MOVING)));
    assert_eq!(stage_panes(&h), [ObjectRef::Session(fid(MOVING))]);

    // The view-model: the terminal pane with `open below` and no action row; the short
    // pane has the item's keys, six terminal lines and the card.
    let h = short_visit(true);
    let now = h.now_ms / 1000;
    let Some(StageScreen::Pane(p)) =
        h.read(|st, ctx| neil_ui::stage::pane::screen(st, ctx, 1440.0, now))
    else {
        panic!("no pane");
    };
    assert_eq!(p.object, ObjectRef::Session(fid(MOVING)));
    assert!(p.actions.chips.is_empty(), "the visit has the keys");
    let s = p.strip.as_ref().expect("the strip");
    assert!(
        s.label()
            .contains("open below · the terminal keeps running")
    );
    let caps: Vec<_> = s.chips.iter().flat_map(|c| c.chords.clone()).collect();
    assert_eq!(caps, [kchord("Esc")], "Esc back to the terminal");
    let i = p.inset.as_ref().expect("the short pane");
    assert_eq!(i.object, ObjectRef::Session(fid(ASK_YES_NO)));
    let v = i.visit.as_ref().expect("a visit");
    assert_eq!((v.place, v.height_px), (Place::Short, 320));
    assert!(i.strip.is_none() && i.right_px == 0);
    use neil_ui::stage::pane::Block;
    assert!(
        i.blocks
            .iter()
            .any(|b| matches!(b.block, Block::Decision(_))),
        "{:?}",
        i.blocks
    );
    for b in &i.blocks {
        match &b.block {
            Block::Decision(_) => {}
            Block::Terminal(l) => assert!(l.len() <= visit::SHORT_LINES),
            other => panic!("not in the short pane: {other:?}"),
        }
    }
    let acts: Vec<_> = i.actions.chips.iter().map(|c| c.action).collect();
    assert!(acts.contains(&"answer_select"), "{acts:?}");

    // A lens chord: the lens takes the stage, the short pane is gone; `Esc` `Esc` ends in
    // the terminal.
    let mut h = short_visit(true);
    h.press("Alt+S");
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens);
    assert_eq!(inset_of(&h), None);
    h.press("Esc");
    assert_eq!(stage_panes(&h), [ObjectRef::Session(fid(MOVING))]);
    assert_eq!(
        h.term_focus(),
        None,
        "I11: one step back had no terminal focus"
    );
    h.press("Esc");
    assert_eq!(h.term_focus(), Some(&fid(MOVING)));
    // A click in the terminal behind the short pane is `Esc`.
    let mut h = short_visit(true);
    let back = h.fx.state.stage_vm.back.len();
    h.feed(&[Key::Click(Click::Terminal)]);
    assert_eq!(inset_of(&h), None);
    assert_eq!(h.term_focus(), Some(&fid(MOVING)));
    assert_eq!(h.fx.state.stage_vm.back.len(), back - 1);
}

/// §8.3 "After … a housekeeping act": nothing advances. The pane stays with the notice,
/// `Ctrl+Z` takes the act back there, and `Esc` goes back to the terminal.
#[test]
fn a_housekeeping_act_in_a_visit_advances_nothing() {
    for short in [true, false] {
        let mut h = strip_two_asks(true);
        if short {
            term_at(&mut h, MOVING, false, 30);
        }
        h.press("Ctrl+Shift+L");
        let shown = stage_shown(&h);
        h.press("Shift+Down");
        assert_eq!(overlay_cmds(&h).len(), 1, "{:?}", h.cmds);
        assert_eq!(stage_shown(&h), shown, "short {short}: the stage moved");
        assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "short {short}");
        assert_eq!(h.fx.state.stage_vm.hold_until, None);
        h.press("Ctrl+Z");
        assert_eq!(overlay_cmds(&h).len(), 2, "the snooze is taken back");
        assert_eq!(visit_of(&h), Some(fid(ASK_YES_NO)), "short {short}");
        assert_eq!(stage_shown(&h), shown, "short {short}");
        h.press("Esc");
        assert_eq!(h.term_focus(), Some(&fid(MOVING)), "short {short}");
    }
}

// =======================================================================================
// Task 15.3: the cancel window `ui.send_delay_s` (stage-spec §11; §10 T3; §18 I1 to I7).
// The I1 to I5 tests above run a second time with the window on (`with_send_delay`).
// =======================================================================================

use neil_ui::stage::send_delay::{self, Pending};

/// The scope's item on the stage with a cancel window of [`SEND_DELAY`] seconds.
fn window(sc: Scope) -> Harness {
    let mut h = stage(sc);
    h.fx.state.stage_vm.send_delay_s = SEND_DELAY;
    h
}

/// The answer that waits in the cancel window.
fn pending(h: &Harness) -> Option<&Pending> {
    h.fx.state.stage_vm.pending_send.as_ref()
}

fn next_clock(h: &Harness) -> Option<i64> {
    neil_ui::stage::next_clock(&h.fx.state)
}

/// §11: with a delay, `Enter` on a drawn selection sends nothing. The card says what
/// leaves and when; the time is written once; one timer is asked for, for that time. The
/// answer leaves at the time, once, and the stage advances only on the delivery.
#[test]
fn cancel_window_holds_the_answer_until_its_time() {
    use neil_ui::stage::{Arm, HoldTimer};
    let mut fx = hosted_asks();
    fx.state.stage_vm.send_delay_s = SEND_DELAY;
    let mut h = Harness::new(Layout::Stage, fx);
    h.feed(&evs("click"));
    assert_on_stage(&h, ASK_YES_NO);
    let mut timer = HoldTimer::default();
    assert_eq!(timer.set(next_clock(&h)), Arm::Keep, "no window: no timer");
    let (t0, title) = (h.now_ms, h.title(ASK_YES_NO));
    h.press("y");
    assert_eq!(pending(&h), None, "a selection starts no window");
    h.press("Enter");
    assert!(h.cmds.is_empty(), "Enter sent {:?}", h.cmds);
    let held = pending(&h).cloned().expect("the answer waits");
    assert_eq!(
        (&held.id, held.key, held.at, held.due_ms),
        (&fid(ASK_YES_NO), AnswerKey::Yes, t0 / 1000 + 2, t0 + 2000)
    );
    // R1: the selection is gone; what waits is the window's. Nothing says "sent".
    assert_eq!((selection(&h), notice(&h)), (None, None));
    assert!(h.fx.state.stage_vm.sent.is_empty());
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::HostedSending));
    // The card: option text lives here (I10), with the time, written once.
    let zone = h.cfg.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60;
    let at = send_delay::clock(held.at, zone);
    let card = h.card().expect("a card");
    assert_eq!(
        card,
        Card::SendingAt {
            key: AnswerKey::Yes,
            what: "y · Yes".into(),
            to: title.clone(),
            at: at.clone(),
        }
    );
    assert_eq!(card.text(), format!("Sending y · Yes to {title} at {at}"));
    // One timer, for the time of the window.
    assert_eq!(timer.set(next_clock(&h)), Arm::Sleep(t0 + 2000));
    // Before the time: the clock, the window's focus and a delivery of nothing send
    // nothing, move nothing, and ask for no second sleep. The card does not count down.
    for ev in [
        Key::Advance(1000),
        Key::FocusLoss,
        Key::Delivered(fid(ASK_NUMBERED)),
        Key::Advance(999),
    ] {
        h.feed(&[ev]);
        assert!(h.cmds.is_empty(), "before the time: {:?}", h.cmds);
        assert_eq!(pending(&h), Some(&held), "the time is written once");
        assert_eq!(h.card().as_ref(), Some(&card));
        assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
        assert_eq!(timer.set(next_clock(&h)), Arm::Keep);
    }
    // The tick at the time sends it: the command of the path without a delay.
    h.feed(&[Key::Advance(1)]);
    assert_eq!(h.now_ms, held.due_ms);
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    assert_eq!(h.cmds.len(), 1);
    assert_eq!(answers(&h)[0].1.session_id, fid(ASK_YES_NO));
    assert_eq!(pending(&h), None);
    let sent = Notice::Sent {
        key: AnswerKey::Yes,
        title,
        delivered: false,
    };
    assert_eq!(notice(&h), Some(&sent));
    assert_eq!(h.card(), Some(Card::Sending));
    assert_eq!(timer.set(next_clock(&h)), Arm::Stop, "no timer is left");
    // The stage does not advance before the delivery, and nothing is sent twice.
    h.feed(&evs("+5000 Enter +5000"));
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    assert_eq!(h.cmds.len(), 1, "{:?}", h.cmds);
    h.feed(&[Key::Delivered(fid(ASK_YES_NO))]);
    assert_eq!(on_stage(&h), Some(fid(ASK_NUMBERED)), "advance on delivery");
    // The next item has its own window.
    h.feed(&evs("+800 2 Enter"));
    assert_eq!(h.cmds.len(), 1);
    assert_eq!(pending(&h).map(|p| p.key), Some(AnswerKey::Option(2)));
    let text = h.card().expect("a card").text();
    assert!(text.starts_with("Sending 2 · "), "{text}");
    h.feed(&due_in(SEND_DELAY));
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes(), b"2"]);
}

/// The clock moves by `s` seconds.
fn due_in(s: u8) -> Vec<Key> {
    vec![Key::Advance(i64::from(s) * 1000)]
}

/// §11: `Esc` cancels. No command, then or later; the item stays and takes an answer
/// again.
#[test]
fn esc_in_the_cancel_window_sends_nothing_ever() {
    for (sc, pick) in [(Scope::HostedYesNo, "y"), (Scope::HostedNumbered, "2")] {
        let mut h = window(sc);
        let id = fid(sc.session().unwrap());
        let clock = next_clock(&h);
        h.press(pick).press("Enter");
        assert!(pending(&h).is_some());
        assert_ne!(next_clock(&h), clock, "the window asks for its timer");
        h.press("Esc");
        assert_eq!(pending(&h), None, "{sc:?}");
        assert_eq!(note(&h), Some(CardNote::Cancelled));
        assert_eq!(h.card(), Some(Card::Cancelled));
        assert_eq!(next_clock(&h), clock, "no timer of the window is left");
        // `Esc` did only that: the stage and the way back are what they were.
        assert_eq!(on_stage(&h), Some(id.clone()));
        assert!(!locked(&h) && h.fx.state.stage_vm.sent.is_empty());
        h.feed(&evs("+1999 +1 +60000 Enter +5000"));
        assert!(h.cmds.is_empty(), "{sc:?}: cancelled, then {:?}", h.cmds);
        assert_eq!(on_stage(&h), Some(id));
        // The item takes an answer again: a new selection, a new window, the time.
        h.press(pick);
        assert_eq!(note(&h), None);
        h.press("Enter").feed(&due_in(SEND_DELAY));
        assert_eq!(answers(&h).len(), 1, "{sc:?}");
    }
    // `Esc` twice: the second one clears the card's line and nothing else.
    let mut h = window(Scope::HostedYesNo);
    h.press("y Enter Esc Esc");
    assert_eq!((note(&h), h.card()), (None, Some(Card::Nothing)));
    assert_eq!(on_stage(&h), Some(fid(ASK_YES_NO)));
    assert!(h.cmds.is_empty());
}

/// §11: `Enter` in the window sends now, exactly once, and what leaves and what the
/// stage is afterwards are those of the path without a delay.
#[test]
fn enter_in_the_cancel_window_sends_now_exactly_once() {
    let guard = |h: &Harness| {
        let got = answers(h);
        let [(_, g, a)] = got[..] else {
            panic!("{:?}", h.cmds);
        };
        let g = (g.session_id.clone(), g.pid, g.state.clone(), g.generation);
        (g, a.bytes())
    };
    for (sc, pick) in [(Scope::HostedYesNo, "n"), (Scope::HostedNumbered, "3")] {
        let mut h = window(sc);
        h.press(pick).press("Enter");
        assert!(h.cmds.is_empty());
        h.press("Enter");
        assert_eq!(h.cmds.len(), 1, "{sc:?}: {:?}", h.cmds);
        let mut plain = stage(sc);
        plain.press(pick).press("Enter");
        assert_eq!(guard(&h), guard(&plain), "{sc:?}: the same command");
        let mut vm = h.fx.state.stage_vm.clone();
        vm.send_delay_s = 0;
        assert_eq!(vm, plain.fx.state.stage_vm, "{sc:?}: the same stage");
        // Once: the time of the window, and `Enter` again, send nothing more.
        h.feed(&evs("+1999 +1 Enter +5000 Enter"));
        assert_eq!(h.cmds.len(), 1, "{sc:?}: {:?}", h.cmds);
    }
    // F5: a held `Enter` is no key-down. The `Enter` that opened the window does not
    // send through it; the time does.
    let mut h = window(Scope::HostedYesNo);
    h.press("y Enter").feed(&[repeat("Enter"), repeat("Enter")]);
    assert!(h.cmds.is_empty() && pending(&h).is_some());
    h.feed(&due_in(SEND_DELAY));
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // A pointer click on the two chips does what the keys do.
    let mut h = window(Scope::HostedYesNo);
    h.feed(&[chip("y"), chip("Enter")]);
    assert!(h.cmds.is_empty() && pending(&h).is_some());
    h.feed(&[chip("Enter")]);
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    let mut h = window(Scope::HostedYesNo);
    h.feed(&[chip("y"), chip("Enter"), chip("Esc")]);
    h.feed(&due_in(SEND_DELAY));
    assert!(h.cmds.is_empty() && pending(&h).is_none());
}

/// §11 "The send is cancelled when the app loses the item": the pane shows another
/// object, the session shows another question or none, or no guard is given at the time.
/// Never a command for the answer.
#[test]
fn losing_the_item_cancels_the_send() {
    let sc = Scope::HostedYesNo;
    let id = fid(ASK_YES_NO);
    let open = || {
        let mut h = window(sc);
        h.press("y Enter");
        assert!(pending(&h).is_some() && h.cmds.is_empty());
        h
    };
    // The pane shows another object: the person's keys and the pointer.
    for leave in ["Down", "Shift+Down", "Shift+Right", "Alt+S", "Alt+G"] {
        let mut h = open();
        h.press(leave);
        assert_ne!(on_stage(&h), Some(id.clone()), "{leave}");
        assert_eq!(pending(&h), None, "{leave}");
        h.feed(&evs("+2000 Enter +5000"));
        assert!(answers(&h).is_empty(), "{leave}: {:?}", h.cmds);
    }
    let mut h = open();
    h.feed(&[Key::Click(Click::Row(fid(ASK_NUMBERED)))]);
    assert_eq!(pending(&h), None, "a click on another row");
    h.feed(&evs("+2000"));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    // `Esc` back to the item later finds no window.
    let mut h = open();
    h.press("Down Esc");
    assert_eq!(on_stage(&h), Some(id.clone()));
    h.feed(&evs("+2000 Enter"));
    assert!(answers(&h).is_empty(), "{:?}", h.cmds);

    // The session shows another question: the window is over at once for the card and
    // the keys, and the tick sends nothing. The card says "Not sent".
    let mut h = open();
    let i = h.at(ASK_YES_NO);
    let ask = h.fx.meta[i].ask.as_mut().expect("an ask");
    ask.question.push_str(" And the backups?");
    assert_eq!(h.card(), Some(Card::Nothing), "the window is not drawn");
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::HostedAskYesNo));
    h.feed(&evs("+2000"));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!((pending(&h), note(&h)), (None, Some(CardNote::NotSent)));
    // `Enter` on the new question, with nothing selected on it, sends nothing either.
    let mut h = open();
    let i = h.at(ASK_YES_NO);
    let ask = h.fx.meta[i].ask.as_mut().expect("an ask");
    ask.question.push_str(" And the backups?");
    h.press("Enter");
    h.feed(&evs("+5000"));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);

    // The session asks nothing any more (answered in its own terminal, or gone).
    let mut h = open();
    let i = h.at(ASK_YES_NO);
    h.fx.meta[i].ask = None;
    h.feed(&evs("+2000"));
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
    assert_eq!(
        (pending(&h), note(&h)),
        (None, Some(CardNote::AnsweredElsewhere))
    );

    // No guard at the time, or at "send now" (the terminal is gone or busy): "Not sent".
    for how in ["+2000", "Enter"] {
        let mut h = open();
        h.guard_off.insert(id.clone());
        h.feed(&evs(how));
        assert!(h.cmds.is_empty(), "{how}: {:?}", h.cmds);
        assert_eq!((pending(&h), note(&h)), (None, Some(CardNote::NotSent)));
        assert_eq!(h.card(), Some(Card::NotSent));
        h.guard_off.clear();
        h.feed(&evs("+5000 Enter"));
        assert!(h.cmds.is_empty(), "{how}: sent later: {:?}", h.cmds);
    }
    // No guard at the `Enter` that would open the window: "Not sent", no window.
    let mut h = window(sc);
    h.guard_off.insert(id);
    h.press("y Enter");
    assert_eq!((pending(&h), note(&h)), (None, Some(CardNote::NotSent)));
}

/// §10 in the window. T3: the answer keys are off, so an answer key is a stray key; T5: a
/// stray text key locks, and the lock ends the window. A surface that takes `Esc` and
/// `Enter` ends it (I1). No second send stacks. "Send now" is a first key. A key of the
/// session that opens nothing leaves the window as it is.
#[test]
fn other_keys_in_the_cancel_window() {
    let sc = Scope::HostedYesNo;
    let open = |then: &str| {
        let mut h = window(sc);
        h.press("y Enter");
        let held = pending(&h).cloned().expect("the answer waits");
        h.feed(&evs(then));
        (h, held)
    };
    // Answer keys and stray text keys: the lock, and nothing leaves.
    for k in ["y", "n", "1", "s", "é", "Space", "Y"] {
        let (mut h, _) = open(k);
        assert!(locked(&h), "{k}: a stray key locks");
        assert_eq!((pending(&h), selection(&h)), (None, None), "{k}");
        h.feed(&evs("Enter +2000 Esc Enter +5000"));
        assert!(h.cmds.is_empty(), "{k}: {:?}", h.cmds);
    }
    // Every other surface takes the keys: the window ends, the card says so, and neither
    // the time nor `Enter` sends from behind it or after it.
    for surface in [
        ",",
        "/",
        ".",
        "?",
        "a",
        "i",
        "f",
        "e",
        "Ctrl+K",
        "Ctrl+N",
        "Alt+Enter",
    ] {
        let (mut h, _) = open(surface);
        assert_eq!(pending(&h), None, "{surface}");
        assert_eq!(note(&h), Some(CardNote::Cancelled), "{surface}");
        h.feed(&evs("+2000 Enter +5000 Esc Enter +5000"));
        assert!(answers(&h).is_empty(), "{surface}: {:?}", h.cmds);
    }
    // A key of the session that opens nothing: the window stays, with its one time.
    for k in [
        "t", "w", "[", "]", "Alt+B", "Shift+Up", "Left", "F2", "PageDown",
    ] {
        let (mut h, held) = open(k);
        assert_eq!(pending(&h), Some(&held), "{k}");
        assert!(answers(&h).is_empty(), "{k}");
        h.feed(&due_in(SEND_DELAY));
        assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()], "{k}: the time sends");
        let (mut h, _) = open(k);
        h.press("Esc");
        h.feed(&evs("+5000"));
        assert!(answers(&h).is_empty(), "{k} Esc: {:?}", h.cmds);
    }
    // T3: "send now" directly after a text key locks; after a non-text key it sends.
    let (h, _) = open("t Enter");
    assert!(locked(&h) && pending(&h).is_none() && h.cmds.is_empty());
    let (h, _) = open("t Left Enter");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // F3: a hold drops `Enter` and leaves `Esc` live; the time still sends.
    let (h, held) = open("blur focus Enter");
    assert!(acts(&h).is_empty(), "{:?}", h.cmds);
    assert_eq!(pending(&h), Some(&held));
    let (h, _) = open("blur focus Esc +5000");
    assert!(acts(&h).is_empty() && pending(&h).is_none());
    let (h, _) = open("blur focus +2000");
    assert_eq!(sent_bytes(&h), [Answer::Yes.bytes()]);
    // A typed stream never answers twice and never answers what was not drawn.
    for stream in ["y\ny\n", "y\n\ny\n", "y\nn\n", "y\nabc\n", "yes\n"] {
        let mut h = window(sc);
        h.feed(&[text(stream)]).feed(&evs("+5000"));
        assert!(answers(&h).len() <= 1, "{stream:?}: {:?}", h.cmds);
        let want = if stream == "y\n\ny\n" { 1 } else { 0 };
        assert_eq!(answers(&h).len(), want, "{stream:?}");
    }
}

/// Registry test 9 for the window (§14.3): its two caps resolve in the scope that has
/// the keyboard, to the window's own actions; no answer key is bound; and the window is
/// over when the answer left.
#[test]
fn cancel_window_chips_resolve_and_answer_keys_are_off() {
    for (sc, pick) in [(Scope::HostedYesNo, "y"), (Scope::HostedNumbered, "1")] {
        let mut h = window(sc);
        h.press(pick).press("Enter");
        let ks = h.kscope();
        assert_eq!(ks, KScope::Object(ObjectKind::HostedSending));
        assert_eq!(ks.resolve(&kchord("enter")), Some(&skeys::act::SEND_NOW));
        assert_eq!(ks.resolve(&kchord("esc")), Some(&skeys::act::CANCEL_SEND));
        for k in ANSWER_KEYS {
            assert_eq!(ks.resolve(&kchord(k)), None, "{sc:?}: {k} is bound");
        }
        // The `.` list of the item names no key of the window (it would end it).
        assert!(dot_rows(&h).iter().all(|r| !r.action.first_key));
        h.press("Enter");
        assert_eq!(h.kscope(), KScope::Object(ObjectKind::HostedSession));
    }
    // With the delay off there is no such scope and no such state.
    let h = staged(Scope::HostedYesNo, "y Enter");
    assert_eq!(pending(&h), None);
    assert_eq!(h.kscope(), KScope::Object(ObjectKind::HostedSession));
    assert_eq!(answers(&h).len(), 1);
}

// ---------------------------------------------------------------------------------------
// Task 14.5: snooze, pin and mute of the items that are no session (§3, §12.3, §6.5)
// ---------------------------------------------------------------------------------------

/// The four kinds that are no session, one item each.
const OVERLAID: &[Other] = &[Other::Pr(301), Other::Run, Other::Config, Other::Neil];

/// The queue item of the object in the pane in focus.
fn item_on_stage(h: &Harness) -> ItemKey {
    let o = object(h).expect("an object on the stage");
    let q = &h.fx.state.stage.queue.items;
    let i = q.iter().find(|i| o.is_item(&i.key));
    i.expect("it is a queue item").key.clone()
}

fn item_edits(h: &Harness) -> Vec<(ItemKey, neil_ui::stage::item_overlay::ItemEdit)> {
    (h.last_cmds().into_iter())
        .filter_map(|c| match c {
            Cmd::ItemOverlay { key, edit } => Some((key.clone(), *edit)),
            _ => None,
        })
        .collect()
}

fn queue_total(h: &Harness) -> usize {
    h.fx.state.stage.queue.counts.total
}

/// §12.3 "Any queue item or session: Shift+Down snooze · Shift+Up pin · Shift+Right
/// mute", §3, §6.5 rules 1, 4 and 5, on a pull request, a run, a config change and a Neil
/// item: the key writes Neil's own store and emits one housekeeping command; snooze and
/// mute take the next item and the board read takes the item out of the queue and its
/// total (I16); a pin keeps the item and ranks it first in its class; each act is a line
/// of Handled and `Ctrl+Z` takes it back, the stage included; a repeat event does nothing.
#[test]
fn shift_keys_snooze_pin_and_mute_an_item_that_is_no_session() {
    use neil_ui::stage::item_overlay::{self, ItemEdit, SNOOZE_SECS};
    for &o in OVERLAID {
        for (chord, act) in [
            ("Shift+Down", ActKind::Snoozed),
            ("Shift+Right", ActKind::Muted),
        ] {
            let mut h = o.start(true);
            let (key, on, total) = (item_on_stage(&h), object(&h), queue_total(&h));
            let state = {
                let st = &h.fx.state;
                let e = st.stage.extra.iter().find(|e| e.id == key.id).unwrap();
                item_overlay::state(st, e)
            };
            let title = {
                let q = &h.fx.state.stage.queue.items;
                q.iter().find(|i| i.key == key).unwrap().title.clone()
            };
            let want = match act {
                ActKind::Snoozed => ItemEdit::Snooze(Some(NOW + SNOOZE_SECS)),
                _ => ItemEdit::Mute(Some(state)),
            };
            h.feed(&[repeat(chord)]);
            assert!(h.cmds.is_empty(), "{o:?}: a repeat of {chord} acted");
            assert!(h.fx.state.stage.items.is_empty(), "{o:?}");
            h.press(chord);
            assert_eq!(item_edits(&h), [(key.clone(), want)], "{o:?} {chord}");
            assert_eq!(h.last_cmds().len(), 1, "{o:?} {chord}: {:?}", h.cmds);
            let got = h.fx.state.stage.items.get(&key).copied().expect("stored");
            assert!(got.out(state, NOW), "{o:?} {chord}: {got:?}");
            let top = h.fx.state.stage_vm.handled.first().cloned();
            assert_eq!(top.map(|a| (a.key, a.act)), Some((key.clone(), act)));
            // §6.5 rule 1: the next item, and the way back holds the stage before.
            assert_ne!(object(&h), on, "{o:?} {chord}: the stage advanced");
            assert!(object(&h).is_some());
            // The board read: out of the queue and out of the total.
            board_read(&mut h);
            assert!(!queued(&h).contains(&key.id), "{o:?} {chord}");
            assert_eq!(queue_total(&h), total - 1, "{o:?} {chord}");
            // `Ctrl+Z`: the item, the stage, a notice that names it; no line in Handled.
            h.press("Ctrl+Z");
            let back = match act {
                ActKind::Snoozed => ItemEdit::Snooze(None),
                _ => ItemEdit::Mute(None),
            };
            assert_eq!(item_edits(&h), [(key.clone(), back)], "{o:?} {chord}");
            assert!(h.fx.state.stage.items.is_empty(), "{o:?} {chord}");
            assert_eq!(object(&h), on, "{o:?} {chord}: the stage is back");
            assert_eq!(notice(&h), Some(&Notice::TookBack { act, title }));
            let handled = &h.fx.state.stage_vm.handled;
            assert!(!handled.iter().any(|a| a.key == key), "{o:?} {chord}");
            board_read(&mut h);
            assert!(queued(&h).contains(&key.id), "{o:?} {chord}: back");
            assert_eq!(queue_total(&h), total);
            h.press("Ctrl+Z");
            assert!(h.last_cmds().is_empty(), "nothing more to take back");
        }

        // Pin: the item stays on the stage and is the first of its class.
        let mut h = o.start(true);
        let (key, on, total) = (item_on_stage(&h), object(&h), queue_total(&h));
        h.press("Shift+Up");
        assert_eq!(item_edits(&h), [(key.clone(), ItemEdit::Pin(true))]);
        assert_eq!(object(&h), on, "{o:?}: a pin keeps the item");
        let top = h.fx.state.stage_vm.handled.first().cloned();
        let pinned = Some((key.clone(), ActKind::Pinned));
        assert_eq!(top.map(|a| (a.key, a.act)), pinned);
        board_read(&mut h);
        assert_eq!(queue_total(&h), total, "{o:?}: a pin moves no count");
        let q = h.fx.state.stage.queue.clone();
        let at = q.items.iter().position(|i| i.key == key).unwrap();
        assert!(q.items[at].pinned);
        let class = |k: ItemKind| k == ItemKind::Neil;
        let first = q
            .items
            .iter()
            .position(|i| class(i.kind) == class(key.kind));
        assert_eq!(Some(at), first, "{o:?}: first of its class");
        // The key again takes the pin off, and its line out of Handled.
        h.press("Shift+Up");
        assert_eq!(item_edits(&h), [(key.clone(), ItemEdit::Pin(false))]);
        assert!(h.fx.state.stage.items.is_empty(), "{o:?}");
        assert!(!h.fx.state.stage_vm.handled.iter().any(|a| a.key == key));
        h.press("Ctrl+Z");
        assert!(
            h.last_cmds().is_empty(),
            "{o:?}: no pin is left to take back"
        );
        // A pin, and `Ctrl+Z` takes it back.
        h.press("Shift+Up Ctrl+Z");
        assert_eq!(item_edits(&h), [(key.clone(), ItemEdit::Pin(false))]);
        assert!(h.fx.state.stage.items.is_empty(), "{o:?}");
        assert_eq!(object(&h), on);
    }
}

/// §3: a snooze ends at its time and a mute when the state of the item changes; the
/// board read after it has the item back and the store without the entry. A snooze on a
/// snoozed item goes back to the time it had with `Ctrl+Z`.
#[test]
fn a_snooze_ends_at_its_time_and_a_mute_with_the_state() {
    use neil_ui::stage::item_overlay::{ItemEdit, SNOOZE_SECS};
    let mut h = Other::Pr(301).start(false);
    let (key, total) = (item_on_stage(&h), queue_total(&h));
    h.press("Shift+Down");
    board_read(&mut h);
    assert_eq!(queue_total(&h), total - 1);
    h.feed(&[Key::Advance((SNOOZE_SECS - 1) * 1000)]);
    board_read(&mut h);
    assert!(!queued(&h).contains(&key.id), "one second early");
    h.feed(&[Key::Advance(1000)]);
    board_read(&mut h);
    assert!(queued(&h).contains(&key.id), "back at its time");
    assert!(h.fx.state.stage.items.is_empty(), "the entry is gone");

    // A second snooze on a snoozed item: `Ctrl+Z` puts the first one back.
    let mut h = Other::Pr(301).start(false);
    let key = item_on_stage(&h);
    h.press("Shift+Down Esc");
    assert_eq!(item_on_stage(&h), key, "Esc is the way back to it");
    h.feed(&[Key::Advance(60_000)]).press("Shift+Down");
    let until = |h: &Harness| h.fx.state.stage.items.get(&key).unwrap().snooze_until;
    assert_eq!(until(&h), Some(NOW + 60 + SNOOZE_SECS));
    h.press("Ctrl+Z");
    let first = ItemEdit::Snooze(Some(NOW + SNOOZE_SECS));
    assert_eq!(item_edits(&h), [(key.clone(), first)]);
    assert_eq!(until(&h), Some(NOW + SNOOZE_SECS));

    // Muted: out until a push gives the pull request another head.
    let mut h = Other::Pr(301).start(false);
    let key = item_on_stage(&h);
    h.press("Shift+Right");
    h.feed(&[Key::Advance(30 * 86_400_000)]);
    board_read(&mut h);
    assert!(!queued(&h).contains(&key.id), "a mute has no time");
    let w = &mut h.fx.state.hub.data.prs.watched;
    let w = w.iter_mut().find(|w| w.number == 301).expect("#301");
    w.head_sha = "f".repeat(40);
    board_read(&mut h);
    assert!(queued(&h).contains(&key.id), "its state changed");
    assert!(h.fx.state.stage.items.is_empty(), "the entry is gone");
}

/// §14.1: a typed word cannot pin, mute or snooze, on any of the four kinds: no text
/// stream writes the store or emits its command. And `overlay.allow` of the config holds
/// for these items as for sessions: an edit that is not allowed does nothing.
#[test]
fn no_typed_word_and_no_edit_that_is_not_allowed_changes_the_item_overlay() {
    for &o in OVERLAID {
        for (word, _) in WORDS {
            let mut h = o.start(true);
            h.feed(&[text(word)]);
            let over = |c: &Cmd| matches!(c, Cmd::ItemOverlay { .. });
            assert!(!h.cmds.iter().any(|(_, c)| over(c)), "{o:?} {word:?}");
            assert!(h.fx.state.stage.items.is_empty(), "{o:?} {word:?}");
        }
        for (chord, off) in [
            ("Shift+Down", "snooze"),
            ("Shift+Up", "pin"),
            ("Shift+Right", "mute"),
        ] {
            let mut h = o.start(true);
            h.cfg.overlay.allow.retain(|a| a != off);
            let on = object(&h);
            h.press(chord);
            assert!(h.cmds.is_empty(), "{o:?} {chord}: {:?}", h.cmds);
            assert!(h.fx.state.stage.items.is_empty(), "{o:?} {chord}");
            assert_eq!(object(&h), on, "{o:?} {chord}: nothing advances");
            assert!(h.fx.state.stage_vm.handled.is_empty(), "{o:?} {chord}");
        }
        // Allowed when the key came, not allowed at `Ctrl+Z`: the act stays.
        let mut h = o.start(true);
        h.press("Shift+Right");
        h.cfg.overlay.allow.retain(|a| a != "mute");
        h.press("Ctrl+Z");
        assert!(h.last_cmds().is_empty(), "{o:?}");
        assert_eq!(h.fx.state.stage.items.len(), 1, "{o:?}: still muted");
        assert_eq!(h.fx.state.stage_vm.undo.len(), 1, "{o:?}");
    }
}

/// §12.4: in the Queue lens the three keys act on the selected row of an item that is no
/// session, as they do on a session row: the store, the command, a line of Handled,
/// `Ctrl+Z`. Nothing advances in a lens, and the row leaves with the board read.
#[test]
fn the_queue_lens_snoozes_pins_and_mutes_a_row_that_is_no_session() {
    use neil_ui::stage::{
        item_overlay::{ItemEdit, SNOOZE_SECS},
        lens::{self, RowId},
    };
    for &o in OVERLAID {
        for (chord, act) in [
            ("Shift+Down", ActKind::Snoozed),
            ("Shift+Up", ActKind::Pinned),
            ("Shift+Right", ActKind::Muted),
        ] {
            let mut h = o.start(true);
            let (key, on) = (item_on_stage(&h), object(&h).unwrap());
            h.press("Alt+G");
            let the_lens = Some(ObjectRef::Lens(LensId::Queue));
            assert_eq!(object(&h), the_lens);
            let row = Some(RowId::Object(on.clone()));
            for _ in 0..queue_total(&h) {
                if lens::selected(&h.fx.state, LensId::Queue) == row {
                    break;
                }
                h.press("Down");
            }
            assert_eq!(lens::selected(&h.fx.state, LensId::Queue), row, "{o:?}");
            h.press(chord);
            let edits = item_edits(&h);
            let [(k, edit)] = &edits[..] else {
                panic!("{o:?} {chord}: {:?}", h.cmds);
            };
            assert_eq!(k, &key, "{o:?} {chord}");
            match (act, edit) {
                (ActKind::Snoozed, ItemEdit::Snooze(Some(t))) => assert_eq!(*t, NOW + SNOOZE_SECS),
                (ActKind::Pinned, ItemEdit::Pin(true))
                | (ActKind::Muted, ItemEdit::Mute(Some(_))) => {}
                _ => panic!("{o:?} {chord}: {edit:?}"),
            }
            assert_eq!(object(&h), the_lens, "{o:?} {chord}: the lens stays");
            let top = h.fx.state.stage_vm.handled.first().cloned();
            assert_eq!(top.map(|a| (a.key, a.act)), Some((key.clone(), act)));
            board_read(&mut h);
            assert_eq!(queued(&h).contains(&key.id), act == ActKind::Pinned);
            h.press("Ctrl+Z");
            assert_eq!(item_edits(&h).len(), 1, "{o:?} {chord}");
            assert!(h.fx.state.stage.items.is_empty(), "{o:?} {chord}");
            board_read(&mut h);
            assert!(queued(&h).contains(&key.id), "{o:?} {chord}: back");
        }
    }
}

// =======================================================================================
// I7 and I11 over the visit scope (stage-spec §8.3, §14.1, §18; a leftover of phase 12)
// =======================================================================================

/// The item a visit is open on when a stream starts: every kind the strip names (§8.2:
/// an ask, a stuck session, a Neil item). A pull request, a run and a config change
/// never take the strip, so no visit opens on one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Visited {
    HostedYesNo,
    HostedNumbered,
    /// A watched ask (the away card).
    AwayAsk,
    /// A watched ask that asks to run a command locally.
    RunLocally,
    Stuck,
    Neil,
}

const VISITED: &[Visited] = &[
    Visited::HostedYesNo,
    Visited::HostedNumbered,
    Visited::AwayAsk,
    Visited::RunLocally,
    Visited::Stuck,
    Visited::Neil,
];

/// The sessions of F that wait, the longest wait first: the strip names the oldest
/// arrival, so the fleet of a visit start is the visited item and what waits less.
const VISIT_WAITS: &[usize] = &[ASK_AWAY, ASK_AWAY_2, ASK_YES_NO, STUCK, 43, ASK_NUMBERED, 9];

impl Visited {
    fn session(self) -> Option<usize> {
        Some(match self {
            Visited::HostedYesNo => ASK_YES_NO,
            Visited::HostedNumbered => ASK_NUMBERED,
            Visited::AwayAsk => ASK_AWAY,
            Visited::RunLocally => ASK_AWAY_2,
            Visited::Stuck => STUCK,
            Visited::Neil => return None,
        })
    }

    fn object(self) -> ObjectRef {
        match self.session() {
            Some(i) => ObjectRef::Session(fid(i)),
            None => ObjectRef::NeilItem(NEIL_ITEM.into()),
        }
    }

    /// Whether an answer may leave from it at all (§10).
    fn hosted_ask(self) -> bool {
        matches!(self, Visited::HostedYesNo | Visited::HostedNumbered)
    }
}

/// Where the visit of a start state is (§8.3 "Where").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Where {
    /// The short pane (`StageVm::inset`).
    Short,
    /// A full pane: the window read no terminal.
    Full,
    /// The short pane made the full pane by a second `Ctrl+Shift+L`.
    Filled,
}

/// A start state of the visit fuzz: a Focus stage on a session that works, with the item
/// waiting behind it and a visit open on the item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VisitStart {
    on: Visited,
    place: Where,
    /// The terminal of the pane had the keyboard when `Ctrl+Shift+L` came.
    in_terminal: bool,
    /// The pane under the visit is a watched session (F2): it has no terminal here.
    watched_pane: bool,
}

/// Every start state: each item as the short pane, a full pane and the short pane made
/// full, opened from terminal focus and with the keys at Neil; and as a full pane over a
/// watched pane.
fn visit_starts() -> Vec<VisitStart> {
    let mut v = vec![];
    for &on in VISITED {
        for place in [Where::Short, Where::Full, Where::Filled] {
            for in_terminal in [true, false] {
                v.push(VisitStart {
                    on,
                    place,
                    in_terminal,
                    watched_pane: false,
                });
            }
        }
        v.push(VisitStart {
            on,
            place: Where::Full,
            in_terminal: false,
            watched_pane: true,
        });
    }
    v
}

/// The stage and its short pane, without what was typed: what "nothing advances" is
/// about (§8.3).
fn visit_shape(h: &Harness) -> (StageSnapshot, Option<ObjectRef>) {
    let inset = h.fx.state.stage_vm.inset.as_ref();
    (stage_shown(h), inset.map(|p| p.object.clone()))
}

/// The object of the open visit.
fn visit_object(h: &Harness) -> Option<ObjectRef> {
    h.fx.state.stage_vm.visit().map(|p| p.object.clone())
}

/// Whether the pane that has the keys is a visit.
fn keys_in_visit(h: &Harness) -> bool {
    h.fx.state.stage_vm.pane().is_some_and(|p| p.visit)
}

impl VisitStart {
    /// The session of the pane under the visit.
    fn base(self) -> usize {
        if self.watched_pane {
            MOVING_LAST
        } else {
            MOVING
        }
    }

    /// The sessions of the fixture: the pane's session, the item and what waits less
    /// than it (so the strip names the item), and two sessions that do not wait.
    fn fleet(self) -> Vec<usize> {
        let from =
            (self.on.session()).map_or(0, |i| VISIT_WAITS.iter().position(|w| *w == i).unwrap());
        let mut v = vec![self.base()];
        v.extend(&VISIT_WAITS[from..]);
        v.extend([REVIEW, QUIET]);
        v
    }

    /// The window read the terminal of the pane in focus of the stage: its main screen,
    /// the cursor under the rows a short pane covers. As the window does it when
    /// `Ctrl+Shift+L` comes; the reducer decides what it is worth ([`visit::place`]).
    fn read_terminal(self, h: &mut Harness) {
        if self.place == Where::Full {
            return;
        }
        let vm = &mut h.fx.state.stage_vm;
        if let Some(ObjectRef::Session(id)) = vm.stage_pane().map(|p| p.object.clone()) {
            let at = neil_vt::CursorPlace {
                alt_screen: Some(false),
                cursor_row: 30,
                rows: 40,
            };
            vm.term_place = Some((id, at));
        }
    }

    /// The harness with the visit open. It asserts what it stands on: the strip named the
    /// item, the visit is open on it where the start says, it has the keys, and nothing
    /// was sent or written to reach it.
    fn start(self) -> Harness {
        let base = self.base();
        let mut fx = part(self.watched_pane, &self.fleet(), (0, 0, 0));
        (fx.state.cloud_loop.found).insert(fid(ASK_AWAY_2), local_request());
        if self.on == Visited::Neil {
            fx.state.stage.extra.push(ExtItem {
                kind: ItemKind::Neil,
                id: NEIL_ITEM.into(),
                // Older than every session of the fleet.
                since: NOW - 30 * 86_400,
                pinned: false,
                profile: "default".into(),
                title: "Demo Neil item".into(),
                repo: String::new(),
                pr: None,
                why: None,
            });
            neil_ui::stage::queue::refresh(&mut fx.state, &fx.views, NOW);
        }
        let mut h = Harness::new(Layout::Stage, fx);
        // A Focus stage on the session, as `strip_stage` makes it.
        h.feed(&[Key::Click(Click::Row(fid(base)))]);
        let vm = &mut h.fx.state.stage_vm;
        vm.kind = StageKind::Focus;
        vm.panes = vec![Pane::new(ObjectRef::Session(fid(base)), StageKind::Focus)];
        vm.back.clear();
        if self.in_terminal {
            h.press("Alt+Enter");
            assert_eq!(h.term_focus(), Some(&fid(base)), "{self:?}: Alt+Enter");
        }
        self.read_terminal(&mut h);
        h.press("Ctrl+Shift+L");
        assert_eq!(visit_object(&h), Some(self.on.object()), "{self:?}");
        let short = self.place == Where::Short;
        if self.place == Where::Filled {
            assert!(h.fx.state.stage_vm.inset.is_some(), "{self:?}: short first");
            h.press("Ctrl+Shift+L");
            assert_eq!(visit_object(&h), Some(self.on.object()), "{self:?}");
        }
        assert_eq!(h.fx.state.stage_vm.inset.is_some(), short, "{self:?}");
        assert!(keys_in_visit(&h), "{self:?}: the visit has the keys");
        assert!(matches!(h.kscope(), KScope::Visit(_)), "{self:?}");
        assert_eq!(h.term_focus(), None, "{self:?}");
        assert_eq!(pane_input(&h), Some(&PaneInput::default()), "{self:?}");
        assert!(
            h.cmds.is_empty() && h.pty.is_empty(),
            "{self:?}: {:?}",
            h.cmds
        );
        h
    }
}

/// What the streams of the visit fuzz did, so the test can say it was not empty.
#[derive(Default)]
struct VisitSeen {
    /// Events that came while a visit had the keys.
    in_visit: usize,
    /// Answers that left from a visit.
    answers: usize,
    /// Acts in a visit (an answer, a hand-off, a housekeeping act) after which the stage
    /// was the same.
    kept: usize,
    /// Deliveries and other app events in a visit after which the stage was the same.
    app_kept: usize,
    /// `Esc` closed the visit of the start and the terminal had the keyboard again.
    esc_back: usize,
    /// How terminal focus began, each time it did.
    gave: Vec<Gave>,
}

impl VisitSeen {
    fn add(&mut self, o: VisitSeen) {
        self.in_visit += o.in_visit;
        self.answers += o.answers;
        self.kept += o.kept;
        self.app_kept += o.app_kept;
        self.esc_back += o.esc_back;
        self.gave.extend(o.gave);
    }
}

/// Whether `id` is a hosted ask of the harness's fixture.
fn hosted_ask_of(h: &Harness, id: &SessionId) -> bool {
    (h.index.get(id)).is_some_and(|i| {
        let m = &h.fx.meta[*i];
        m.kind == SessionKind::Ask && !m.watched
    })
}

/// Run `stream` (flat) from a visit start state.
///
/// I7 (`kind`: the allow-list of §14.1 the stream is of; `None`: the stream has
/// `Ctrl+Enter` in it and I7 is not checked), as [`check_other`]:
/// - no outside effect and no destroy at all, housekeeping only once chords are in the
///   stream;
/// - an answer only by the answer path, for the hosted ask that the pane with the keys
///   showed before `Enter`, through its guard, and once per ask in the whole stream: a
///   late `Enter` or `y` reaches nothing (§8.3), in the visit and after it.
///
/// §8.3, always:
/// - nothing advances: while a visit has the keys, an act there (an answer, a hand-off, a
///   housekeeping act; not `Ctrl+Z`, which may put another stage back) and every app
///   event (a delivery, the clock, the window focus) leave the stage and the short pane
///   as they were;
/// - `Esc` goes back to the terminal: when `Esc` closes the visit of the start, the
///   terminal that had the keyboard when the visit opened has it again, and no terminal
///   has it when none had.
///
/// I11, always: terminal focus begins only by `Alt+Enter`, `Alt+T`, a click in the
/// terminal, or `Esc` back to a step that had it ([`gave_by`]).
fn check_visit(
    v: VisitStart,
    stream: &[Key],
    kind: Option<Stream>,
) -> Result<(Harness, VisitSeen), Broke> {
    let mut h = v.start();
    let mut seen = VisitSeen::default();
    let term = v.in_terminal.then(|| fid(v.base()));
    let mut had: BTreeSet<SessionId> = term.iter().cloned().collect();
    let mut focus: Option<SessionId> = None;
    let mut answered = BTreeSet::new();
    // The visit of the start is open and its step is on the way back.
    let (mut first, mut back_full) = (true, false);
    for (at, k) in stream.iter().enumerate() {
        let broke = |why: String| Err(Broke { at, why });
        let vm = &h.fx.state.stage_vm;
        let (visit, in_visit) = (visit_object(&h), keys_in_visit(&h));
        let (shape, before) = (visit_shape(&h), object(&h));
        let back_had_it = vm.back.last().is_some_and(|s| s.term_focus);
        let menu_from = vm.menu.as_ref().and_then(|m| m.from_terminal.clone());
        back_full |= vm.back.len() >= BACK_MAX;
        seen.in_visit += usize::from(in_visit);
        if matches!(k, Key::Press(p) if is_chord(p, "ctrl+shift+l")) {
            v.read_terminal(&mut h);
        }
        // TUI plan E4: in a field whose content leaves Neil `Alt+Enter` is the send key of
        // a terminal without the kitty protocol: there it is the `Ctrl+Enter` no stream
        // here has. Nowhere else (a confirm takes `Ctrl+J`, which no stream has either).
        let field_send = matches!(k, Key::Press(p) if !p.repeat && is_chord(p, "alt+enter"))
            && h.kscope() == KScope::Field(FieldKind::Reply);
        h.feed(std::slice::from_ref(k));
        let step = h.steps.len() - 1;

        // I7.
        let mut acted = false;
        for c in h.cmds_of(step) {
            // `Cmd::ItemOverlay`: snooze, mute and pin of an item that is no session.
            acted |= matches!(
                c,
                Cmd::Answer { .. }
                    | Cmd::Overlay { .. }
                    | Cmd::ItemOverlay { .. }
                    | Cmd::OpenClaude { .. }
            );
            let Some(kind) = kind else { continue };
            let why = match (effect_class(c), kind, c) {
                (Effect::AllowedTextStream, _, _) => continue,
                (Effect::AllowedChordStream, Stream::Chords, _) => continue,
                (_, _, Cmd::SendLine { .. }) if field_send => continue,
                (Effect::Answer, _, Cmd::Answer { guard, .. }) => {
                    let id = &guard.session_id;
                    let on_ask =
                        before == Some(ObjectRef::Session(id.clone())) && hosted_ask_of(&h, id);
                    let first_key = at == 1
                        || (at >= 2
                            && (!is_text(&stream[at - 2]) || is_plain(&stream[at - 2], SAFE_KEYS)));
                    let path = at >= 1
                        && is_plain(k, &["Enter"])
                        && is_plain(&stream[at - 1], ANSWER_KEYS)
                        && first_key;
                    if on_ask && path && answered.insert(id.clone()) {
                        seen.answers += usize::from(in_visit);
                        continue;
                    }
                    if !on_ask {
                        "an answer left with no hosted ask in focus"
                    } else if path {
                        "a second answer left for an ask (a late Enter)"
                    } else {
                        "an answer left off the answer path of §10"
                    }
                }
                (Effect::AllowedChordStream, ..) => "a text key did what only a chord may",
                _ => "an outside effect or a destroy with no Ctrl+Enter",
            };
            return broke(format!(
                "{why} (in focus before the key: {before:?}, a visit: {in_visit}): {c:?}"
            ));
        }

        // §8.3: nothing advances.
        let app = matches!(
            k,
            Key::Delivered(_) | Key::Advance(_) | Key::FocusGain | Key::FocusLoss
        );
        let undo = matches!(k, Key::Press(p) if is_chord(p, "ctrl+z"));
        if in_visit && (app || (acted && !undo)) {
            let now = visit_shape(&h);
            if now != shape {
                let what = if app { "an app event" } else { "an act" };
                return broke(format!(
                    "the stage moved on {what} in a visit ({}):\n  from {shape:?}\n  to   {now:?}",
                    show(std::slice::from_ref(k))
                ));
            }
            seen.kept += usize::from(acted);
            seen.app_kept += usize::from(app);
        }

        // §8.3: `Esc` goes back to the terminal. Only the first time the visit of the
        // start closes: after it the way back holds whatever the stream put there. With
        // a full way back (eight steps) the step of the visit may be gone (`visit::back`).
        let esc = matches!(k, Key::Press(p) if !p.repeat && is_chord(p, "esc"));
        if first && visit_object(&h) != visit {
            first = false;
            if esc && !back_full {
                if h.term_focus() != term.as_ref() {
                    return broke(format!(
                        "Esc closed the visit and terminal focus is {:?}; it was {term:?} when \
                         the visit opened",
                        h.term_focus()
                    ));
                }
                seen.esc_back += usize::from(term.is_some());
            }
        }

        // I11.
        let now = h.term_focus().cloned();
        if let Some(id) = now.clone().filter(|_| now != focus) {
            let back = back_had_it && had.contains(&id);
            // The old chord of "previous view" does `Esc` (§9.7), and it is a text key:
            // `the_old_back_chord_is_a_text_key_and_gives_no_terminal_the_keyboard`
            // reports it. Not counted as a way here.
            let old_back = matches!(k, Key::Press(p) if !p.repeat && is_chord(p, "`")) && back;
            match gave_by(k, back, menu_from.as_ref() == Some(&id)) {
                Some(g) => seen.gave.push(g),
                None if old_back => {}
                None => {
                    return broke(format!(
                        "I11: the keyboard went to the terminal of {id} on {} (back step had \
                         it: {back_had_it}, had it before: {})",
                        show(std::slice::from_ref(k)),
                        had.contains(&id)
                    ));
                }
            }
        }
        had.extend(now.clone());
        focus = now;

        // I11, §8.3: no terminal has the keyboard under the open short pane (`Alt+Enter`
        // and `Alt+T` make it the full pane first).
        if focus.is_some() && h.fx.state.stage_vm.inset.is_some() {
            return broke(format!(
                "I11: the terminal of {focus:?} has the keyboard under the open short pane \
                 on {}",
                show(std::slice::from_ref(k))
            ));
        }
    }
    Ok((h, seen))
}

fn report_visit(v: VisitStart, seed: Option<u64>, stream: &[Key], b: &Broke) -> String {
    let seed = seed.map_or("a fixed stream".to_string(), |s| format!("seed {s}"));
    format!(
        "{v:?}, {seed}\n  {}\n  shortest failing prefix ({} events): {}",
        b.why,
        b.at + 1,
        show(&stream[..=b.at])
    )
}

/// [`check_visit`] that must hold.
fn visit_holds(
    v: VisitStart,
    seed: Option<u64>,
    s: &[Key],
    kind: Option<Stream>,
) -> (Harness, VisitSeen) {
    check_visit(v, s, kind)
        .unwrap_or_else(|b| panic!("I7 visit, {kind:?}, {}", report_visit(v, seed, s, &b)))
}

/// Start states inside a visit, as the events that reach them from its start: a
/// selection, the pane locked (`g`), a confirm (`a`, `X`), a field (`i`), the `.` list
/// open and with a row chosen, the menu, the lines scrolled, the short pane made full,
/// and the states after an act: a housekeeping act, `Enter` (the hand-off of an away
/// card), and, on a session, an answer sent, delivered, and a delivery alone.
fn visit_prefixes(on: Visited) -> Vec<Vec<Key>> {
    let mut v: Vec<Vec<Key>> = [
        "",
        "y",
        "2",
        "g",
        "a",
        "X",
        "i",
        ".",
        ". Down",
        ",",
        "PageUp",
        "PageDown PageUp",
        "Ctrl+Shift+L",
        "Shift+Down",
        "Enter",
        "y Enter",
    ]
    .map(keys)
    .into();
    if let Some(i) = on.session() {
        let delivered = Key::Delivered(fid(i));
        v.push(vec![key("y"), key("Enter"), delivered.clone()]);
        v.push(vec![
            key("2"),
            key("Enter"),
            delivered.clone(),
            key("Enter"),
        ]);
        v.push(vec![delivered]);
    }
    v
}

/// Whether an event may be in a stream of the first allow-list: a text key or `Enter`,
/// or no key at all (the clock, a delivery).
fn of_text_stream(k: &Key) -> bool {
    match k {
        Key::Press(p) => !p.ctrl && !p.alt && !p.repeat && TEXT_KEYS.contains(&p.name.as_str()),
        Key::Advance(_) | Key::Delivered(_) => true,
        _ => false,
    }
}

/// Keys of a visit, drawn more often than chance would: the two visit keys, the keys of
/// the item, an answer and its `Enter`, the housekeeping keys, the ways into a terminal
/// and out of it, the menu.
const VISIT_KEYS: &[&str] = &[
    "Ctrl+Shift+L",
    "Ctrl+Shift+L",
    "Esc",
    "Esc",
    "PageUp",
    "PageDown",
    "y",
    "n",
    "2",
    "Enter",
    "Enter",
    "Shift+Down",
    "Shift+Up",
    "Shift+Right",
    "Ctrl+z",
    "Ctrl+Shift+N",
    "Alt+Enter",
    "Alt+T",
    "Ctrl+Shift+T",
    "Ctrl+Shift+Space",
    "t",
    ".",
];

/// `n` events for a visit: [`Stream::random`] with the rows and deliveries of this
/// fleet. A chord stream has [`VISIT_KEYS`] and deliveries to the visited session mixed
/// in; with `commit`, `Ctrl+Enter`, clicks in the terminal and on the `.` list as well
/// (a stream of neither allow-list, for I11 and §8.3 only).
fn visit_stream(v: VisitStart, kind: Stream, commit: bool, rng: &mut Rng, n: usize) -> Vec<Key> {
    let fleet = v.fleet();
    let target = v.on.session().unwrap_or(fleet[0]);
    let base = kind.random(rng, n);
    (base.into_iter())
        .map(|k| match (kind, k) {
            (_, Key::Click(Click::Row(_))) => Key::Click(Click::Row(fid(*rng.pick(&fleet)))),
            (_, Key::Delivered(_)) => Key::Delivered(fid(*rng.pick(&fleet))),
            (Stream::Text, k) => k,
            (Stream::Chords, k) => match rng.below(20) {
                0..6 => key(rng.pick(VISIT_KEYS)),
                6 => Key::Delivered(fid(target)),
                7 if commit => key("Ctrl+Enter"),
                8 if commit => Key::Click(Click::Terminal),
                9 if commit => Key::Click(Click::DotRow(rng.below(8))),
                _ => k,
            },
        })
        .collect()
}

/// `Esc` until the visit is closed (a selection, a lock, a layer and the why view each
/// take one first); at most `n`.
fn esc_out(h: &mut Harness, n: usize) {
    for _ in 0..n {
        if visit_object(h).is_none() {
            break;
        }
        h.press("Esc");
    }
}

const VISIT_SEEDS: u64 = 2;

/// I7 as §14.1 writes it, in a visit (§8.3; `Scope::Visit`, the short pane
/// `StageVm::inset` and the full pane): a visit is a stage pane with the same reducer
/// path, so the two allow-lists hold there as on the stage. From every start state
/// ([`visit_starts`]: a hosted yes / no ask, a hosted numbered ask, a watched ask, a
/// run-locally ask, a stuck session and a Neil item; short, full and made full; opened
/// from terminal focus and with the keys at Neil; over a watched pane): every word of
/// §14.1 against its last column, the words of the `.` list, a held key, and seeded
/// random streams of both kinds from the visit as it opened and from the states inside
/// it ([`visit_prefixes`]).
///
/// With it, what §8.3 says of a visit and no other pane ([`check_visit`]): after a send,
/// a hand-off or a housekeeping act nothing advances, on a delivery neither; a late
/// `Enter` or `y` reaches nothing; `Esc` goes back to the terminal that had the keyboard.
/// And I11 holds there: the keyboard goes to a terminal only by `Alt+Enter`, `Alt+T`, a
/// click, or `Esc` back from a visit (or another step) that was opened from terminal
/// focus.
///
/// One case the reducer does not hold today is stepped around where it is checked (the
/// old back chord), and said by an ignored test of its own (below this one).
#[test]
fn fuzz_no_outside_effect_without_own_key_and_commit_visit() {
    let starts = visit_starts();
    let mut seen = VisitSeen::default();
    for &v in &starts {
        let words = WORDS.iter().map(|(w, s)| (*w, *s));
        let dot = DOT_WORDS.iter().map(|w| (*w, Sends::Nothing));
        for (word, sends) in words.chain(dot) {
            let s = flat(&[text(word)]);
            let (h, _) = visit_holds(v, None, &s, Some(Stream::Text));
            let yes_no = answers_on(word) == Scope::HostedYesNo;
            let card = match v.on {
                Visited::HostedYesNo => yes_no,
                Visited::HostedNumbered => !yes_no,
                _ => false,
            };
            let want = usize::from(sends == Sends::Answer && card);
            let got = answers(&h);
            assert_eq!(got.len(), want, "{v:?}: {word:?} sent {got:?}");
            assert!(got.iter().all(|(step, ..)| *step == h.steps.len() - 1));
            // No word closes the visit or moves the stage under it, sent or not.
            assert_eq!(visit_object(&h), Some(v.on.object()), "{v:?}: {word:?}");
            assert_eq!(h.term_focus(), None, "{v:?}: {word:?}");
            // The tail of a line typed elsewhere (F3): dropped by the hold.
            let s = flat(&[Key::FocusLoss, Key::FocusGain, text(word)]);
            let (h, _) = visit_holds(v, None, &s, Some(Stream::Text));
            assert!(answers(&h).is_empty(), "{v:?}: {word:?} after a focus gain");
        }
        let s = held_keys();
        let (h, _) = visit_holds(v, None, &s, Some(Stream::Chords));
        assert!(answers(&h).len() <= 1, "{v:?}: a held key answered twice");
    }

    // After an act nothing advances, a late `Enter` or `y` reaches nothing, and `Esc`
    // goes back to the terminal: said once in words, for every start state.
    for &v in &starts {
        let term = v.in_terminal.then(|| fid(v.base()));
        let stage = [ObjectRef::Session(fid(v.base()))];
        // The answer key of the card (`y` where there is no card).
        let pick = if v.on == Visited::HostedNumbered {
            "2"
        } else {
            "y"
        };
        let snooze = keys("Shift+Down");
        let mut acts = vec![snooze.clone(), keys("Enter"), vec![]];
        if let Some(i) = v.on.session().filter(|_| v.on.hosted_ask()) {
            acts.push(vec![key(pick), key("Enter"), Key::Delivered(fid(i))]);
        }
        for act in acts {
            let what = format!("{v:?} after {}", show(&act));
            let mut s = act.clone();
            // Late keys, typed and held, and the clock.
            s.extend(keys(&format!("Enter {pick} Enter")));
            s.push(Key::Advance(1_000));
            s.extend(keys(&format!("{pick} Enter Esc {pick} Enter")));
            s.extend([repeat(pick), repeat("Enter")]);
            let (mut h, _) = visit_holds(v, None, &s, Some(Stream::Chords));
            let sent = answers(&h).len();
            if !v.on.hosted_ask() || act == snooze {
                // After a housekeeping act the answer keys are off (§8.3).
                assert_eq!(sent, 0, "{what}: {:?}", h.cmds);
            } else {
                // One answer, by the first `Enter` behind an answer key; every later
                // key reaches nothing.
                assert_eq!(sent, 1, "{what}: {:?}", h.cmds);
            }
            assert_eq!(visit_object(&h), Some(v.on.object()), "{what}: it stays");
            assert_eq!(h.term_focus(), None, "{what}");
            let n = h.cmds.len();
            esc_out(&mut h, 4);
            assert_eq!(visit_object(&h), None, "{what}: Esc closes it");
            assert_eq!(h.term_focus(), term.as_ref(), "{what}: Esc");
            assert_eq!(stage_panes(&h), stage, "{what}: the stage before");
            assert_eq!(h.cmds.len(), n, "{what}: Esc sent {:?}", &h.cmds[n..]);
            assert!(h.pty.is_empty(), "{what}: {:?}", h.pty);
        }
    }

    // Random streams of both kinds, from the visit as it opened and from a state in it.
    for (nth, &v) in starts.iter().enumerate() {
        let prefixes = visit_prefixes(v.on);
        for seed in 0..VISIT_SEEDS {
            for (pth, start) in prefixes.iter().enumerate() {
                // Not every state for every seed: each start state gets each prefix once
                // in two seeds, the visit as it opened every time.
                if pth != 0 && (pth + nth + seed as usize).is_multiple_of(2) {
                    continue;
                }
                let text_start = start.iter().all(of_text_stream);
                for kind in [Stream::Text, Stream::Chords] {
                    let n = 2_000 + 64 * nth as u64 + 8 * pth as u64 + seed;
                    let mut s = start.clone();
                    s.extend(visit_stream(v, kind, false, &mut Rng::new(n), FUZZ_LEN));
                    let kind = if text_start { kind } else { Stream::Chords };
                    let (_, o) = visit_holds(v, Some(n), &s, Some(kind));
                    seen.add(o);
                }
            }
            // Every event, `Ctrl+Enter` too: I11 and §8.3 only.
            let n = 9_000 + 64 * nth as u64 + seed;
            let s = visit_stream(v, Stream::Chords, true, &mut Rng::new(n), 2 * FUZZ_LEN);
            let (_, o) = visit_holds(v, Some(n), &s, None);
            seen.gave.extend(o.gave);
        }
    }

    // The fuzz is not empty: visits read keys, answers left from them, acts and
    // deliveries came and nothing moved, `Esc` gave the terminal the keyboard back, and
    // every way into a terminal was taken.
    assert!(seen.in_visit >= 50_000, "{}", seen.in_visit);
    assert!(seen.answers >= 20, "{}", seen.answers);
    assert!(seen.kept >= 100, "{}", seen.kept);
    assert!(seen.app_kept >= 1_000, "{}", seen.app_kept);
    assert!(seen.esc_back >= 10, "{}", seen.esc_back);
    for way in [Gave::AltT, Gave::EscBack, Gave::AltEnter, Gave::Click] {
        assert!(seen.gave.contains(&way), "{way:?} never taken");
    }

    // And the check is not blind. A confirm committed by `Ctrl+Enter` in a visit is an
    // outside effect it reports for a stream of either allow-list.
    let v = VisitStart {
        on: Visited::HostedYesNo,
        place: Where::Short,
        in_terminal: true,
        watched_pane: false,
    };
    let s = keys("X Ctrl+Enter");
    let b = check_visit(v, &s, Some(Stream::Chords)).err();
    assert!(
        b.is_some_and(|b| b.at == 1 && b.why.contains("outside effect")),
        "X Ctrl+Enter in a visit passed"
    );
    // A housekeeping key is a fault in a text stream and none in a chord stream.
    let s = keys("Shift+Down");
    assert!(check_visit(v, &s, Some(Stream::Text)).is_err());
    let (h, o) = visit_holds(v, None, &s, Some(Stream::Chords));
    assert_eq!((overlay_cmds(&h).len(), o.kept), (1, 1));
}

// ---------------------------------------------------------------------------------------
// What the visit fuzz found in the reducer. Each test says the rule as the spec writes
// it. Three hold now and the fuzz above covers them; the one that is still ignored (the
// old back chord) is stepped around there by name.
// ---------------------------------------------------------------------------------------

/// §8.3 "After a send, a hand-off or a housekeeping act": "A late `Enter` or `y` reaches
/// nothing." After a snooze or a mute of a hosted ask in a visit the pane stays (nothing
/// advances), and its answer keys are off: the answer key and `Enter` send nothing to the
/// item that was just snoozed or muted. On the stage the same act takes the next item, so
/// no late key finds the card.
#[test]
fn a_late_enter_or_y_after_a_housekeeping_act_in_a_visit_reaches_nothing() {
    for v in visit_starts().into_iter().filter(|v| v.on.hosted_ask()) {
        let pick = if v.on == Visited::HostedYesNo {
            "y"
        } else {
            "2"
        };
        for act in ["Shift+Down", "Shift+Right"] {
            let mut h = v.start();
            h.press(act);
            assert_eq!(overlay_cmds(&h).len(), 1, "{v:?}: {act} is the act");
            assert_eq!(visit_object(&h), Some(v.on.object()), "{v:?}: {act}");
            h.press(pick).press("Enter");
            h.feed(&[Key::Advance(1_000)]);
            h.press(pick).press("Enter");
            assert!(
                answers(&h).is_empty(),
                "{v:?}: {act} {pick} Enter sent {:?}",
                answers(&h)
            );
        }
    }
}

/// §8.3 "After … a housekeeping act": "Nothing advances. The pane stays and shows … the
/// notice." A snooze or a mute of a Neil item in a visit does not take the next queue
/// item into the pane under the visit, and the visit stays open (`item_overlay::on_stage`
/// goes by `visit::put_away`, as the session path does).
#[test]
fn a_housekeeping_act_on_a_neil_item_in_a_visit_advances_nothing() {
    for v in visit_starts().into_iter().filter(|v| v.on == Visited::Neil) {
        for act in ["Shift+Down", "Shift+Right"] {
            let mut h = v.start();
            let shape = visit_shape(&h);
            h.press(act);
            assert_eq!(item_edits(&h).len(), 1, "{v:?}: {act} is the act");
            assert_eq!(visit_shape(&h), shape, "{v:?}: {act} moved the stage");
            assert_eq!(visit_object(&h), Some(v.on.object()), "{v:?}: {act}");
        }
    }
}

/// T4, I11: "No text key gives the keyboard to a terminal." The old chord of "previous
/// view" is a text key (it types a character), and §9.7 gives it the act of `Esc`: back.
/// So when the newest back step had terminal focus, this one typed character gives the
/// keyboard to that terminal, and the rest of the typed line goes to its PTY. In a visit
/// opened from terminal focus it closes the visit like `Esc`; on the stage it goes back
/// one step.
#[test]
#[ignore = "reducer: the old back chord (backquote, a text key) does Esc and gives the \
            keyboard to a terminal (T4, I11)"]
fn the_old_back_chord_is_a_text_key_and_gives_no_terminal_the_keyboard() {
    let old = Press::parse("`");
    assert!(old.typed().is_some() && !old.ctrl && !old.alt, "a text key");
    // On the stage: a back step that had terminal focus.
    let mut h = stage(Scope::HostedYesNo);
    h.press("Alt+T");
    h.feed(&[Key::Click(Click::Row(fid(MOVING)))]);
    assert_eq!(h.term_focus(), None);
    h.feed(&[Key::Press(old.clone())]);
    assert_eq!(
        h.term_focus(),
        None,
        "the stage: the keyboard went to a shell"
    );
    // In a visit opened from terminal focus.
    for v in visit_starts().into_iter().filter(|v| v.in_terminal) {
        let mut h = v.start();
        h.feed(&[Key::Press(old.clone())]);
        assert_eq!(h.term_focus(), None, "{v:?}");
    }
}

/// §8.3, I11. The short pane has no terminal of its own: `Alt+Enter` there makes it the
/// full pane first (`visit`, "Readings"), and so does `Alt+T`: the shell of the item gets
/// the keyboard in the pane that shows it, never while the short pane is open over
/// another session's terminal. Else the next step that goes on `back` would say "terminal
/// focus" for the pane under the short pane, and `Esc` back to it would give the keyboard
/// to the terminal of that session, which never had it.
#[test]
fn a_terminal_never_has_the_keyboard_under_the_short_pane() {
    let starts = visit_starts().into_iter().filter(|v| {
        v.place == Where::Short && matches!(v.on.session(), Some(i) if !pool(false).meta[i].watched)
    });
    for v in starts {
        let mut h = v.start();
        h.press("Alt+T");
        assert_eq!(h.term_focus(), Some(&fid(v.on.session().unwrap())), "{v:?}");
        assert!(
            h.fx.state.stage_vm.inset.is_none(),
            "{v:?}: terminal focus under the open short pane"
        );
        // And what follows from it, with the keys at Neil when the visit opened.
        h.feed(&[Key::Click(Click::Row(fid(QUIET)))]);
        assert_eq!(h.term_focus(), None, "{v:?}");
        h.press("Esc");
        if !v.in_terminal {
            assert_ne!(
                h.term_focus(),
                Some(&fid(v.base())),
                "{v:?}: Esc gave the keyboard to a terminal that never had it"
            );
        }
    }
}

/// B18: the short pane stacked (under 560 px, 340 px high) is one column; blocks that do
/// not fit yield whole, named in `behind`, and the card is never cut. Wide it is as before.
#[test]
fn the_stacked_short_pane_yields_whole_blocks() {
    use neil_ui::stage::pane::{Block, block_px};
    let h = short_visit(true);
    let now = h.now_ms / 1000;
    let inset_at = |w: f32| {
        let Some(StageScreen::Pane(p)) =
            h.read(|st, ctx| neil_ui::stage::pane::screen(st, ctx, w, now))
        else {
            panic!("no pane");
        };
        *p.inset.expect("the short pane")
    };
    let wide = inset_at(1440.0);
    assert!(wide.behind.is_empty(), "wide: {:?}", wide.behind);
    let stacked = inset_at(500.0);
    let v = stacked.visit.as_ref().expect("a visit");
    assert_eq!(v.height_px, 340);
    let note = if v.note.is_some() {
        visit::SHORT_NOTE_PX
    } else {
        0.0
    };
    let room = 340.0 - visit::SHORT_CHROME_PX - note;
    let px: f32 = stacked.blocks.iter().map(|b| block_px(&b.block)).sum();
    assert!(px <= room, "{px} px over {room}: {:?}", stacked.blocks);
    assert!(
        (stacked.blocks.iter()).any(|b| matches!(b.block, Block::Decision(_))),
        "the card stays whole"
    );
    // What did not fit is named; a terminal block that is left has whole lines that fit.
    let lines = stacked.blocks.iter().find_map(|b| match &b.block {
        Block::Terminal(l) => Some(l.len()),
        _ => None,
    });
    if lines.is_none() {
        assert!(
            stacked.behind.contains(&"terminal lines"),
            "{:?}",
            stacked.behind
        );
    }
}
