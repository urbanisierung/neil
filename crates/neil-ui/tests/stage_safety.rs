//! Safety harness of the stage layout (PLAN phase 2, task 2.2; stage-spec §18): a fixture
//! and a key stream go in; every backend `Cmd` (in order), the mode after each key and the
//! terminal focus come out. It drives the real reducer of the layout:
//!
//! - `Layout::Classic`: the path of `gui/app.rs` (`KeyboardInput`), copied without the
//!   window: key name + modifiers -> `KeyChord::from_key_name` -> go-to-view chords -> the
//!   open text field (`textfield::edit_key`) -> a view's field (`views::edit_key`) ->
//!   terminal focus (the key is the PTY's, logged in `Harness::pty`) ->
//!   `Keymap::resolve_meta` -> `reduce`.
//! - `Layout::Stage`: `StageReducer`. Phase 5 puts the real reducer behind it; until then
//!   the stub emits nothing and stage tests are `#[ignore = "phase 5: stage reducer"]`.
//!
//! The clock is the harness's (`now_ms`; `Key::Advance` moves it). No sleep, no wall clock.
//! Task 2.3 adds the invariant tests to this file.
#![allow(dead_code)]

#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::{GroupEdit, OverlayEdit};
use neil_runner::{Answer, PtyGuard};
use neil_ui::{
    Action, AnuAct, Cmd, KeyChord, Keymap, Mode, ReduceCtx, Toast, UiState, bulk::Batch, reduce,
    shells::TermTab, textfield, view::LocalCmd, views::diary::DiaryCmd,
};
use stage_fixture::*;
use std::{collections::BTreeMap, time::Instant};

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
    /// The clock moved (`Key::Advance`); holds end by `now_ms`, never by a timer here.
    Tick,
}

/// The seam of `Layout::Stage`. Phase 5 implements it with the real stage reducer.
pub trait StageReducer {
    fn event(&mut self, st: &mut UiState, ev: StageEvent, ctx: &ReduceCtx, now_ms: i64)
    -> Vec<Cmd>;
}

/// Phase 2 stub: there is no stage reducer yet. It changes nothing and emits nothing.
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

impl Harness {
    pub fn new(layout: Layout, fx: Fixture) -> Self {
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        Harness {
            layout,
            cfg: load_str(include_str!("../../../examples/neil.toml")).unwrap(),
            km: Keymap::defaults(),
            now_ms: fx.now * 1000,
            window_focused: true,
            cmds: vec![],
            steps: vec![],
            pty: vec![],
            stage: Box::new(NoStageReducer),
            index,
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
                fxr(id).map(|i| PtyGuard {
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
                    }
                    format!("{c:?}")
                }
                // Classic: window focus and time change no UI state (`WindowEvent::Focused`
                // only tells the notifier), so there is nothing to reduce.
                (k, Layout::Classic) => format!("{k:?}"),
                (Key::Press(p), Layout::Stage) => {
                    let (chord, typed) = (p.chord(), p.typed());
                    let ev = StageEvent::Key {
                        chord: &chord,
                        typed: typed.as_deref(),
                        repeat: p.repeat,
                    };
                    out = stage.event(state, ev, &ctx, now_ms);
                    p.label()
                }
                (k, Layout::Stage) => {
                    let ev = match k {
                        Key::FocusGain => StageEvent::FocusGain,
                        Key::FocusLoss => StageEvent::FocusLoss,
                        Key::Click(c) => StageEvent::Click(c),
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
        self.steps.push(Step {
            input,
            actions,
            mode: self.fx.state.mode.clone(),
            term_focus: self.term_focus().cloned(),
            window_focused: self.window_focused,
            cmds: (first, self.cmds.len()),
            now_ms: self.now_ms,
        });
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
        Cmd::Spawn(_) | Cmd::Resume(_) | Cmd::FollowCloud(..) => Out,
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
        // A read of a PR's failing check or review threads (doubtful: it is a network
        // read on demand, the nearest list entry is `check_now`).
        Cmd::PrTask { .. } => Text,
        // View only: an overlay or a screen of Neil opens, or small view state is stored.
        Cmd::OpenMemory(_)
        | Cmd::OpenSetup(_)
        | Cmd::OpenSetupPage(_)
        | Cmd::ExplainSetting
        | Cmd::ShowPaths
        | Cmd::OpenIntegrations(_)
        | Cmd::OpenAddTool
        | Cmd::OpenCapabilities
        | Cmd::OpenFeedback
        | Cmd::OpenFeedbackDraft(_)
        | Cmd::OpenCharts
        | Cmd::OpenOrganize
        | Cmd::OpenSlackThread(_)
        | Cmd::OpenCloudGuide
        | Cmd::HubKv(..) => Text,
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

#[test]
#[ignore = "phase 5: stage reducer"]
fn stage_layout_runs_through_the_stage_reducer() {
    let fx = fixture_f();
    let id = fx.views[fx.queue()[2].index].facts.id.clone();
    let stream = [
        Key::Click(Click::Row(id)),
        Key::FocusGain,
        key("y"), // inside the 0.8 s hold after a focus gain: dropped
        Key::Advance(800),
        key("y"),
        key("Enter"),
    ];
    let h = run(Layout::Stage, fx, &stream);
    assert_eq!(h.steps.len(), stream.len());
    assert_eq!(h.effects(), [Effect::Answer]);
}
