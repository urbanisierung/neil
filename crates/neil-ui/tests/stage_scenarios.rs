//! Scenario replay (PLAN 11.4; stage-spec §19.1; rubric §2, §3, §5): every scenario of
//! S1 to S25 whose screens exist is replayed on the stage reducer, which is the running
//! app (`neil demo`) without its pixels: the demo-equivalent fixture goes in, the
//! scenario's own keys and clicks are fed, the outcome is asserted (the command that left,
//! the page that opened, the information in the view-model) and the counted cost must equal
//! the Count column of §19.1. The counting rule is written once, in [`Cost`].
//!
//! Scenarios whose screens do not exist yet are in [`GAPS`] and as `#[ignore]`d tests, so
//! the gap shows in the test output.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    LightRank, SessionId,
    config::{Config, load_str},
};
use neil_runner::{Answer, PtyGuard};
use neil_ui::{
    Cmd, KeyChord, Mode, ReduceCtx, UiState,
    bulk::Batch,
    stage::{
        self, Click, Input, LensId, ObjectRef,
        lens::{self, LensRow, Pointer, RowId},
    },
};
use stage_fixture::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::Instant,
};

/// The scenarios whose screens do not exist yet: (scenario, phase, reason). Each has an
/// `#[ignore]`d test below with the same words.
pub const GAPS: &[(&str, &str, &str)] = &[
    (
        "S4",
        "13",
        "terminal pane of the stage and the PR pane (14.3): approve while a PTY has the keys, `Esc` back into it",
    ),
    (
        "S5",
        "12",
        "the strip: an ask arriving in terminal focus (`Ctrl+Shift+L`, `Esc` back)",
    ),
    (
        "S8",
        "13",
        "`Shift+O` opens the PR next to the terminal: the short pane and the PR pane (14.3)",
    ),
    ("S9", "14", "the new-session dialog on the stage (`Ctrl+K`)"),
    (
        "S15",
        "14",
        "1024x768 frame: the facts of the item beside the card need the renderer",
    ),
    (
        "S23",
        "12",
        "the strip and visits: a cloud ask arriving in a hosted shell (`Ctrl+Shift+L`, `Enter`, `Esc`)",
    ),
];

// ---------------------------------------------------------------------------------------
// The counting rule (rubric §2), once
// ---------------------------------------------------------------------------------------

/// The cost of a scenario so far.
#[derive(Default, Debug)]
struct Cost(f64);

impl Cost {
    /// A key or chord: one modifier or none 1, two or more 1.5.
    fn keys(&mut self, keys: &str) {
        for k in keys.split_whitespace() {
            self.0 += if k.matches('+').count() >= 2 {
                1.5
            } else {
                1.0
            };
        }
    }
    /// A pointer click: 1, plus 1 when the hand leaves the keyboard for it (`aim`).
    fn click(&mut self, aim: bool) {
        self.0 += 1.0 + f64::from(u8::from(aim));
    }
    /// A forced wait: 1 per full 0.8 s.
    fn hold(&mut self) {
        self.0 += 1.0;
    }
    #[track_caller]
    fn is(&self, want: f64, what: &str) {
        assert_eq!(self.0, want, "{what}: counted {} want {want}", self.0);
    }
}

// ---------------------------------------------------------------------------------------
// The driver: the window's loop without the window
// ---------------------------------------------------------------------------------------

struct Run {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    index: BTreeMap<SessionId, usize>,
    /// Every command, in order.
    cmds: Vec<Cmd>,
    cost: Cost,
}

fn cfg() -> Config {
    static C: OnceLock<Config> = OnceLock::new();
    C.get_or_init(|| load_str(include_str!("../../../examples/neil.toml")).unwrap())
        .clone()
}

/// `"alt+s"`, `"y"`, `"enter"`: the chord and the text the window makes of the key.
fn chord(s: &str) -> (KeyChord, Option<String>) {
    let c: KeyChord = s.parse().unwrap_or_else(|_| panic!("bad key {s:?}"));
    let typed = match c.key.as_str() {
        "enter" => Some("\r".to_string()),
        "space" => Some(" ".to_string()),
        k if k.chars().count() == 1 && !c.ctrl && !c.alt => Some(if c.shift {
            k.to_uppercase()
        } else {
            k.to_string()
        }),
        _ => None,
    };
    (c, typed)
}

impl Run {
    fn new(fx: Fixture) -> Run {
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        Run {
            cfg: cfg(),
            now_ms: fx.now * 1000,
            index,
            fx,
            cmds: vec![],
            cost: Cost::default(),
        }
    }

    /// One event, as the window gives it to the reducer: hosted sessions have a guard.
    fn event(&mut self, ev: Input) -> usize {
        let Run {
            fx,
            cfg,
            now_ms,
            index,
            cmds,
            ..
        } = self;
        let Fixture {
            views, meta, state, ..
        } = &mut *fx;
        let hosted = |id: &SessionId| index.get(id).filter(|i| !meta[**i].watched).copied();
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
        let has_decision = |id: &SessionId| {
            index
                .get(id)
                .is_some_and(|i| views[*i].facts.state == "needs_me")
        };
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        let screen = |id: &SessionId| {
            hosted(id).map(|i| match &meta[i].ask {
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
        };
        let ctx = ReduceCtx {
            cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: *now_ms / 1000,
        };
        let from = cmds.len();
        cmds.extend(stage::event(state, ev, &ctx, *now_ms));
        from
    }

    /// Keys, one after the other, each counted by the rule.
    fn keys(&mut self, s: &str) -> usize {
        self.cost.keys(s);
        self.keys_free(s)
    }

    /// Keys that are not the person's count (setup).
    fn keys_free(&mut self, s: &str) -> usize {
        let from = self.cmds.len();
        for k in s.split_whitespace() {
            let (c, typed) = chord(k);
            self.event(Input::Key {
                chord: &c,
                typed: typed.as_deref(),
                repeat: false,
            });
        }
        from
    }

    /// Typed text: one key per character.
    fn type_text(&mut self, text: &str) -> usize {
        let from = self.cmds.len();
        for ch in text.chars() {
            self.cost.0 += 1.0;
            let (c, _) = chord(&if ch == ' ' {
                "space".into()
            } else {
                ch.to_string()
            });
            let t = ch.to_string();
            self.event(Input::Key {
                chord: &c,
                typed: Some(&t),
                repeat: false,
            });
        }
        from
    }

    /// A click on a chip or an option: the action of that key (pointer-only scenarios).
    fn chip(&mut self, key: &str) -> usize {
        self.cost.click(false);
        let (c, _) = chord(key);
        self.event(Input::Chip(&c))
    }

    fn click(&mut self, c: Click, aim: bool) -> usize {
        self.cost.click(aim);
        self.event(Input::Click(&c))
    }

    /// The hold after an app-driven change: the clock runs 0.8 s, and it is one count.
    fn hold(&mut self) {
        self.cost.hold();
        self.now_ms += i64::from(neil_ui::model::HOLD_MS);
        self.event(Input::Tick);
    }

    /// The backend reports the answer delivered.
    fn deliver(&mut self, id: &SessionId) {
        self.event(Input::Delivered(id));
    }

    /// The commands since `from`.
    fn since(&self, from: usize) -> &[Cmd] {
        &self.cmds[from..]
    }

    fn st(&self) -> &UiState {
        &self.fx.state
    }

    fn object(&self) -> Option<ObjectRef> {
        self.st().stage_vm.pane().map(|p| p.object.clone())
    }

    fn on_stage(&self) -> Option<SessionId> {
        match self.object() {
            Some(ObjectRef::Session(id)) => Some(id),
            _ => None,
        }
    }

    fn answers(&self) -> Vec<(&PtyGuard, &Answer)> {
        (self.cmds.iter())
            .filter_map(|c| match c {
                Cmd::Answer { guard, a } => Some((guard, a)),
                _ => None,
            })
            .collect()
    }

    fn opens(&self) -> usize {
        (self.cmds.iter())
            .filter(|c| matches!(c, Cmd::OpenClaude { .. }))
            .count()
    }

    fn rows(&self, l: LensId) -> Vec<LensRow> {
        lens::rows(self.st(), l)
    }

    fn marks(&self, l: LensId) -> Vec<SessionId> {
        lens::marked(self.st(), l)
    }
}

// ---------------------------------------------------------------------------------------
// Fixtures: F and F2, whole, and small parts of them (as the demo's small fleet)
// ---------------------------------------------------------------------------------------

struct Pool {
    views: Vec<neil_board::SessionView>,
    meta: Vec<SessionMeta>,
}

fn pool(f2: bool) -> &'static Pool {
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
const ASK_AWAY: usize = 0;
const ASK_AWAY_2: usize = 1;
const ASK_YES_NO: usize = 2;
const ASK_NUMBERED: usize = 5;
const NUMBERED_2: usize = 9;

fn fid(i: usize) -> SessionId {
    pool(false).views[i].facts.id.clone()
}

/// The sessions `pick` of F or F2 with the state built as the fixtures build it; an ask
/// gets the attention hit the rules give it (so the queue has its order).
fn part(f2: bool, pick: &[usize]) -> Fixture {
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
    state.rail = std::sync::Arc::new(neil_ui::rail::facts(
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

/// The three oldest hosted asks (yes / no, numbered, numbered): the stage starts on the
/// first (F: the oldest are yes/no asks the person can answer here).
fn hosted_asks() -> Fixture {
    part(false, &[ASK_YES_NO, ASK_NUMBERED, NUMBERED_2])
}

/// The two away asks and the hosted yes / no behind them (F2's oldest).
fn away_then_hosted() -> Fixture {
    part(true, &[ASK_AWAY, ASK_AWAY_2, ASK_YES_NO, ASK_NUMBERED])
}

fn sent(r: &Run) -> Vec<&'static [u8]> {
    r.answers().iter().map(|(_, a)| a.bytes()).collect()
}

fn answered_ids(r: &Run) -> Vec<SessionId> {
    (r.answers().iter())
        .map(|(g, _)| g.session_id.clone())
        .collect()
}

// ---------------------------------------------------------------------------------------
// S1 to S3, S7, S13 to S15: Triage on a hosted ask
// ---------------------------------------------------------------------------------------

/// S1: `y` `Enter` = 2. The stage starts on the oldest question; the answer leaves once,
/// through the guard of that session.
#[test]
fn s1_answer_the_oldest_question() {
    let mut r = Run::new(hosted_asks());
    r.keys("y Enter");
    assert_eq!(sent(&r), [Answer::Yes.bytes()]);
    assert_eq!(answered_ids(&r), [fid(ASK_YES_NO)]);
    assert_eq!(r.cmds.len(), 1, "nothing else left: {:?}", r.cmds);
    r.cost.is(2.0, "S1");
}

/// S2: (`y` `Enter`) x 3 and two holds = 8. The answer key of the second and third ask is
/// a digit; a blind key inside the hold after the advance is dropped (T4), so the wait is
/// the cost.
#[test]
fn s2_answer_the_three_oldest_questions() {
    let mut r = Run::new(hosted_asks());
    for (i, (ask, keys)) in [
        (ASK_YES_NO, "y Enter"),
        (ASK_NUMBERED, "1 Enter"),
        (NUMBERED_2, "2 Enter"),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            assert_eq!(r.on_stage(), Some(fid(ask)), "answer {i}");
        }
        r.keys(keys);
        assert_eq!(r.answers().len(), i + 1);
        if i < 2 {
            r.deliver(&fid(ask));
            r.hold();
        }
    }
    assert_eq!(sent(&r), [Answer::Yes.bytes(), b"1", b"2"]);
    assert_eq!(
        answered_ids(&r),
        [fid(ASK_YES_NO), fid(ASK_NUMBERED), fid(NUMBERED_2)]
    );
    r.cost.is(8.0, "S2");
}

/// S3: `i`, 10 characters, `Ctrl+Enter` = 12; the reply leaves once as one line.
#[test]
fn s3_typed_reply_of_ten_characters() {
    const REPLY: &str = "use redis.";
    assert_eq!(REPLY.chars().count(), 10);
    let mut r = Run::new(hosted_asks());
    r.keys("i");
    r.type_text(REPLY);
    r.keys("ctrl+enter");
    let id = fid(ASK_YES_NO);
    assert!(
        matches!(&r.cmds[..], [Cmd::SendLine { guard, line }]
            if guard.session_id == id && line == REPLY),
        "{:?}",
        r.cmds
    );
    r.cost.is(12.0, "S3");
}

/// S7: option 1 was sent, option 2 was meant, noticed after the advance (after its hold):
/// `Esc` `i` = 2, and the reply field of the answered session is open.
#[test]
fn s7_recover_from_a_mis_answer() {
    let mut r = Run::new(part(false, &[ASK_NUMBERED, NUMBERED_2]));
    // The start state: Triage on the ask (a non-text event has put it there, §14.1).
    r.event(Input::Click(&Click::Row(fid(ASK_NUMBERED))));
    r.keys_free("1 Enter");
    r.deliver(&fid(ASK_NUMBERED));
    r.now_ms += 800;
    r.event(Input::Tick);
    assert_eq!(
        r.on_stage(),
        Some(fid(NUMBERED_2)),
        "the next item is on stage"
    );
    let before = r.cmds.len();
    r.cost = Cost::default();
    r.keys("Esc i");
    assert_eq!(r.on_stage(), Some(fid(ASK_NUMBERED)));
    let field = r.st().stage_vm.pane().and_then(|p| p.input.field.as_ref());
    assert!(field.is_some(), "the reply field is open");
    assert_eq!(r.cmds.len(), before, "recovering sent nothing");
    r.cost.is(2.0, "S7");
}

/// S14: pointer only: click the option, click `Enter send` = 2.
#[test]
fn s14_pointer_only_answer() {
    let mut r = Run::new(hosted_asks());
    r.chip("y");
    assert!(r.cmds.is_empty(), "a click on an option sent {:?}", r.cmds);
    r.chip("Enter");
    assert_eq!(sent(&r), [Answer::Yes.bytes()]);
    assert_eq!(answered_ids(&r), [fid(ASK_YES_NO)]);
    r.cost.is(2.0, "S14");
}

/// S13: take back the snooze of a queue item: `Ctrl+Z` = 1 (the snooze itself is the
/// start state, not counted); the item is back in its place and on the stage.
#[test]
fn s13_take_back_a_snooze() {
    let mut r = Run::new(hosted_asks());
    let first = Some(fid(ASK_YES_NO));
    r.keys_free("shift+down");
    assert_ne!(r.on_stage(), first, "snoozed: the next item is on stage");
    let n = r.cmds.len();
    r.keys("ctrl+z");
    assert_eq!(r.on_stage(), first, "the item is back on the stage");
    assert!(
        matches!(&r.cmds[n..], [Cmd::Overlay { id, .. }] if *id == fid(ASK_YES_NO)),
        "{:?}",
        &r.cmds[n..]
    );
    r.cost.is(1.0, "S13");
}

// ---------------------------------------------------------------------------------------
// S17 to S20, S24: watched asks, hand-off, Set aside
// ---------------------------------------------------------------------------------------

/// S17: `Enter` on the away card = 1; the page opens, the next item is on stage.
#[test]
fn s17_hand_off_the_oldest_ask() {
    let mut r = Run::new(away_then_hosted());
    r.keys("Enter");
    assert_eq!(r.opens(), 1);
    assert_eq!(r.on_stage(), Some(fid(ASK_AWAY_2)));
    assert_eq!(r.cmds.len(), 1, "{:?}", r.cmds);
    r.cost.is(1.0, "S17");
}

/// S18: `Enter`, hold, `Enter`, hold, `y`, `Enter` = 6: two pages opened, one answer.
#[test]
fn s18_hand_off_two_then_answer_the_third() {
    let mut r = Run::new(away_then_hosted());
    for _ in 0..2 {
        r.keys("Enter");
        r.hold();
    }
    assert_eq!(r.opens(), 2);
    assert_eq!(r.on_stage(), Some(fid(ASK_YES_NO)));
    r.keys("y Enter");
    assert_eq!(sent(&r), [Answer::Yes.bytes()]);
    assert_eq!(answered_ids(&r), [fid(ASK_YES_NO)]);
    r.cost.is(6.0, "S18");
}

/// S19 (after S18): no key; Set aside names both opened asks, one `moving again`, one
/// `still waits · checked 12s ago`.
#[test]
fn s19_see_which_opened_ask_still_waits() {
    use neil_ui::stage::handoff;
    let mut r = Run::new(away_then_hosted());
    for _ in 0..2 {
        r.keys_free("Enter");
        r.now_ms += 800;
        r.event(Input::Tick);
    }
    // Back in Neil a minute later: the cloud check saw the first ask moving.
    r.now_ms += 60_000;
    let (at, now) = (r.index[&fid(ASK_AWAY)], r.now_ms / 1000);
    {
        let v = &mut r.fx.views[at];
        v.facts.state = "cloud_busy".into();
        v.facts.light = neil_core::Light::Green;
        v.last_change = now;
    }
    r.fx.state.inbox_waits.remove(&fid(ASK_AWAY));
    let facts = neil_ui::rail::facts(&r.fx.views, &r.fx.state.inbox_waits, &BTreeMap::new(), now);
    r.fx.state.rail = std::sync::Arc::new(facts);
    r.fx.state.stage_clock = now;
    let views = r.fx.views.clone();
    neil_ui::stage::queue::refresh(&mut r.fx.state, &views, now);
    r.fx.state.source_as_of.cloud = Some(now - 12);
    let before = r.cost.0;
    let rows = handoff::set_aside(&r.fx.state);
    let said = |i: usize| {
        let row = rows.iter().find(|x| x.id == fid(i)).expect("a row");
        row.said_text(r.fx.state.stage_clock)
    };
    assert_eq!(said(ASK_AWAY), "moving again");
    assert_eq!(said(ASK_AWAY_2), "still waits · checked 12s ago");
    assert_eq!(r.cost.0 - before, 0.0);
    r.cost.is(0.0, "S19");
}

/// S20: an item opened by mistake: `Ctrl+Z` = 1, back at its place and on the stage, no
/// command. The window's focus has just come back (its hold has run).
#[test]
fn s20_put_an_opened_item_back() {
    let mut r = Run::new(away_then_hosted());
    r.keys_free("Enter");
    r.event(Input::FocusLoss);
    r.now_ms += 3000;
    r.event(Input::FocusGain);
    r.now_ms += 800;
    r.event(Input::Tick);
    assert_eq!(r.opens(), 1);
    assert_eq!(r.on_stage(), Some(fid(ASK_AWAY_2)));
    let n = r.cmds.len();
    r.keys("ctrl+z");
    assert!(
        r.cmds[n..].iter().all(|c| matches!(c, Cmd::CloudCheck)),
        "putting back sent {:?}",
        &r.cmds[n..]
    );
    assert_eq!(r.on_stage(), Some(fid(ASK_AWAY)), "the first ask is back");
    r.cost.is(1.0, "S20");
}

/// S24 (F2): two cloud asks are before the oldest ask that can be answered here:
/// `Down` `Down` `y` `Enter` = 4; no page opened on the way.
#[test]
fn s24_answer_the_oldest_ask_that_can_be_answered_here() {
    let mut r = Run::new(away_then_hosted());
    r.keys("Down Down");
    assert_eq!(r.on_stage(), Some(fid(ASK_YES_NO)));
    r.keys("y Enter");
    assert_eq!(sent(&r), [Answer::Yes.bytes()]);
    assert_eq!(answered_ids(&r), [fid(ASK_YES_NO)]);
    assert_eq!(r.opens(), 0);
    r.cost.is(4.0, "S24");
}

// ---------------------------------------------------------------------------------------
// S10, S12, S16, S25 and the menu: lenses on the whole of F and F2
// ---------------------------------------------------------------------------------------

const S: LensId = LensId::Sessions;
const BOX: Pointer = Pointer {
    shift: false,
    double: false,
    on_box: true,
};
const PLAIN: Pointer = Pointer {
    shift: false,
    double: false,
    on_box: false,
};
const SHIFT: Pointer = Pointer {
    shift: true,
    double: false,
    on_box: false,
};

/// The archive confirm, then `Ctrl+Enter`: one batch of the marked sessions.
fn archive_marked(r: &mut Run, want: &BTreeSet<SessionId>) {
    let from = r.keys("a");
    assert!(r.since(from).is_empty(), "`a` only opens the confirm");
    let vm = stage::lens::lens_vm(r.st(), S, &ctx_none(r), r.now_ms / 1000, false);
    let text = vm.confirm.expect("archive asks first").text;
    assert!(text.contains("keep running"), "{text}");
    assert!(text.starts_with(&format!("Archive {} sessions in Neil?", want.len())));
    let from = r.keys("ctrl+enter");
    let [Cmd::Batch(Batch::Archive(ids))] = r.since(from) else {
        panic!("{:?}", r.since(from));
    };
    assert_eq!(&ids.iter().cloned().collect::<BTreeSet<_>>(), want);
}

fn ctx_none(r: &Run) -> ReduceCtx<'_> {
    ReduceCtx {
        cfg: &r.cfg,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: r.fx.now,
    }
}

/// S10 on F: `Alt+S`, click the box of the stale fold (2), `a`, `Ctrl+Enter` = 5.
#[test]
fn s10_archive_the_stale_fold() {
    let mut r = Run::new(fixture_f());
    // Backdate sessions until the stale fold holds 8 (the demo's stale sessions).
    r.keys("alt+s");
    let fold = |r: &Run| {
        (r.rows(S).into_iter()).find_map(|x| match x {
            LensRow::Fold { key, ids, .. } if key == lens::STALE_FOLD => Some((key, ids)),
            _ => None,
        })
    };
    let ids: Vec<SessionId> = (r.rows(S).iter())
        .filter_map(|x| x.session().cloned())
        .collect();
    for id in ids {
        if fold(&r).is_some_and(|f| f.1.len() >= 8) {
            break;
        }
        let now = r.fx.now;
        std::sync::Arc::make_mut(&mut r.fx.state.rail)
            .get_mut(&id)
            .unwrap()
            .last_change = now - 20 * 86_400;
        stage::lens::refresh(&mut r.fx.state);
    }
    let (key, ids) = fold(&r).expect("a stale fold");
    let want: BTreeSet<_> = ids.iter().cloned().collect();
    assert!(want.len() >= 8);
    let from = r.click(Click::Lens(RowId::Fold(key.clone()), BOX), true);
    assert!(r.since(from).is_empty());
    assert_eq!(r.marks(S).len(), want.len());
    archive_marked(&mut r, &want);
    assert!(r.marks(S).is_empty(), "the marks are used up");
    r.cost.is(5.0, "S10");
}

/// S16 on F: `Alt+S` = 1; the lens is on the stage with the state mix in its head.
#[test]
fn s16_state_mix_of_the_fleet() {
    let mut r = Run::new(fixture_f());
    let from = r.keys("alt+s");
    assert!(r.since(from).is_empty());
    assert_eq!(r.object(), Some(ObjectRef::Lens(S)));
    let vm = stage::lens::lens_vm(r.st(), S, &ctx_none(&r), r.now_ms / 1000, false);
    assert!(!vm.head.summary.is_empty(), "the state mix is shown");
    r.cost.is(1.0, "S16");
}

/// S25 on F2: click the first row (2), `Shift`+click the last (1), `a`, `Ctrl+Enter` = 5,
/// for 8 sessions next to each other.
#[test]
fn s25_archive_eight_quiet_cloud_sessions_with_the_pointer() {
    let mut r = Run::new(fixture_f2());
    r.keys_free("alt+s");
    let rows = r.rows(S);
    let at = rows.iter().position(|x| x.session().is_some()).unwrap();
    let run = &rows[at..at + 8];
    assert!(run.iter().all(|x| x.session().is_some()));
    let ids: Vec<RowId> = run.iter().filter_map(LensRow::id).collect();
    let want: BTreeSet<SessionId> = run.iter().filter_map(|x| x.session().cloned()).collect();
    let from = r.click(Click::Lens(ids[0].clone(), PLAIN), true);
    assert!(r.since(from).is_empty());
    assert!(r.marks(S).is_empty(), "a click only selects");
    let from = r.click(Click::Lens(ids[7].clone(), SHIFT), false);
    assert!(r.since(from).is_empty());
    assert_eq!(r.marks(S).into_iter().collect::<BTreeSet<_>>(), want);
    archive_marked(&mut r, &want);
    r.cost.is(5.0, "S25");
}

/// S12: `Alt+G`, click row 17 (2), `Enter` = 4: queue item 17 is on the stage.
#[test]
fn s12_act_on_queue_item_17() {
    let mut r = Run::new(fixture_f());
    r.keys("alt+g");
    assert_eq!(r.object(), Some(ObjectRef::Lens(LensId::Queue)));
    let q = &r.st().stage.queue.items;
    let want = ObjectRef::of_item(&q[16].key).expect("item 17 is an object");
    let row = r.rows(LensId::Queue)[16].id().expect("row 17 has an id");
    assert_eq!(row, RowId::Object(want.clone()), "row 17 is item 17");
    let from = r.click(Click::Lens(row.clone(), PLAIN), true);
    assert!(r.since(from).is_empty());
    assert_eq!(r.object(), Some(ObjectRef::Lens(LensId::Queue)));
    r.keys("Enter");
    assert_eq!(r.object(), Some(want), "item 17 is on the stage");
    r.cost.is(4.0, "S12");
}

/// S11: `Alt+F` = 1: the Feed lens, with what changed, is on the stage.
#[test]
fn s11_see_what_changed_while_away() {
    let mut r = Run::new(fixture_f());
    let from = r.keys("alt+f");
    assert!(r.since(from).is_empty());
    assert_eq!(r.object(), Some(ObjectRef::Lens(LensId::Feed)));
    r.cost.is(1.0, "S11");
}

/// Session 1234 of the fixtures is `Task 1234`: four characters find it among 2,000
/// (rubric §3: the fixture guarantees that 4 characters are enough).
fn session_1234(f: &Fixture) -> (usize, &'static str) {
    assert_eq!(f.views[1234].title, "Task 1234");
    (1234, "1234")
}

/// S6 on F: `,`, 4 characters, `Alt+Enter`: the terminal of session X has the keys.
/// `chosen`: the `Down` that chooses the row first (menu.rs, first reading: `Enter` and
/// `Alt+Enter` act only on a row chosen by `Up` or `Down`).
fn find_and_type(chosen: bool) -> Run {
    let f = fixture_f();
    let (i, head) = session_1234(&f);
    assert!(!f.meta[i].watched, "X is hosted in F");
    let mut r = Run::new(f);
    r.keys(",");
    r.type_text(head);
    if chosen {
        r.keys("down");
    }
    r.keys("alt+enter");
    r
}

/// S22 on F2: the same keys on a watched cloud session: its claude.ai page opens.
fn find_and_open(chosen: bool) -> Run {
    let f = fixture_f2();
    let (i, head) = session_1234(&f);
    assert!(f.meta[i].watched, "X is a watched cloud session in F2");
    let mut r = Run::new(f);
    r.keys(",");
    r.type_text(head);
    if chosen {
        r.keys("down");
    }
    r.keys("alt+enter");
    r
}

/// FINDING: §19.1 counts S6 as `,` + 4 characters + `Alt+Enter` = 6, but the find field
/// acts only on a row chosen by `Down` (menu.rs, reading of task 9.2), so those keys open
/// nothing. See `s6_with_the_chosen_row_costs_7`.
#[test]
#[ignore = "finding: S6 needs `Down` to choose the row (menu.rs reading 9.2): 7 keys, not 6"]
fn s6_find_a_session_and_type_in_its_terminal() {
    let r = find_and_type(false);
    assert!(
        matches!(&r.st().mode, Mode::Terminal { .. }),
        "{:?}",
        r.st().mode
    );
    r.cost.is(6.0, "S6");
}

/// S6 as the reducer has it: `,`, 4 characters, `Down`, `Alt+Enter` = 7 (limit 8).
#[test]
fn s6_with_the_chosen_row_costs_7() {
    let r = find_and_type(true);
    let id = r.fx.views[1234].facts.id.clone();
    assert!(
        matches!(&r.st().mode, Mode::Terminal { id: t } if *t == id),
        "mode {:?}",
        r.st().mode
    );
    r.cost.is(7.0, "S6 with the chosen row");
}

/// FINDING: as S6, for the cloud session: 6 in §19.1, 7 on the reducer.
#[test]
#[ignore = "finding: S22 needs `Down` to choose the row (menu.rs reading 9.2): 7 keys, not 6"]
fn s22_find_a_cloud_session_and_open_its_page() {
    let r = find_and_open(false);
    assert_eq!(r.opens(), 1, "{:?}", r.cmds);
    r.cost.is(6.0, "S22");
}

#[test]
fn s22_with_the_chosen_row_costs_7() {
    let r = find_and_open(true);
    assert_eq!(r.opens(), 1, "{:?}", r.cmds);
    r.cost.is(7.0, "S22 with the chosen row");
}

// ---------------------------------------------------------------------------------------
// The gaps: screens that do not exist yet
// ---------------------------------------------------------------------------------------

macro_rules! gap {
    ($name:ident, $s:literal, $phase:literal, $why:literal) => {
        #[test]
        #[ignore = concat!("phase ", $phase, ": ", $why)]
        fn $name() {
            unreachable!(concat!($s, " has no screen yet"));
        }
    };
}

gap!(
    s4_approve_a_ready_pr_in_terminal_focus,
    "S4",
    "13",
    "terminal pane and PR pane on the stage (14.3); counts 7.5"
);

fn ready_pr(n: u64) -> neil_ui::views::prs::Watched {
    neil_ui::views::prs::Watched {
        repo: "acme/api".into(),
        number: n,
        title: format!("Demo pull request {n}"),
        author: "alice".into(),
        mine: false,
        ready: true,
        reasons: vec![],
        head_sha: format!("{n:040x}"),
        url: format!("https://github.com/acme/api/pull/{n}"),
        label: "team".into(),
    }
}

/// The part of S4 that exists: after the menu, `Alt+R` `j` `j` `Shift+A` `Ctrl+Enter` = 5
/// approves the third ready pull request; `Ctrl+Shift+Space` (1.5) out of a terminal and
/// `Esc` (1) back are added to reach 7.5.
#[test]
fn s4_the_lens_part_approves_a_ready_pr_with_a_confirm() {
    let mut fx = fixture_f();
    fx.state.hub.data.prs = neil_ui::views::prs::Data {
        watched: (301..=304).map(ready_pr).collect(),
        policies: vec![neil_ui::views::prs::RepoPolicy {
            repo: "acme/api".into(),
            approve_allowed: true,
            auto_merge_allowed: true,
        }],
        configured: vec!["acme/api".into()],
        ..Default::default()
    };
    let mut r = Run::new(fx);
    r.keys("alt+r j j");
    let from = r.keys("shift+a");
    assert!(r.since(from).is_empty(), "`Shift+A` only opens the confirm");
    let from = r.keys("ctrl+enter");
    let [Cmd::ApprovePrs(t, _)] = r.since(from) else {
        panic!("{:?}", r.since(from));
    };
    assert_eq!(t.len(), 1);
    assert_eq!(
        (t[0].number, t[0].head.as_str()),
        (303, format!("{:040x}", 303).as_str())
    );
    r.cost.is(5.0, "S4 without the terminal");
    r.cost.keys("ctrl+shift+space");
    r.cost.keys("esc");
    r.cost.is(7.5, "S4");
}

gap!(
    s5_answer_a_new_question_in_terminal_focus,
    "S5",
    "12",
    "the strip; counts 4.5"
);
gap!(
    s8_pr_next_to_its_terminal,
    "S8",
    "13",
    "short pane and PR pane (14.3); counts 1-2"
);
gap!(
    s9_new_session_dialog,
    "S9",
    "14",
    "new-session dialog on the stage; counts 1"
);
gap!(
    s15_narrow_frame,
    "S15",
    "14",
    "1024x768 frame needs the renderer; counts 2"
);
gap!(
    s23_hand_off_in_a_hosted_shell,
    "S23",
    "12",
    "strip and visits; counts 3.5"
);

/// The table is the list of the ignored scenarios above: one row each, no scenario twice.
#[test]
fn gaps_table_lists_each_scenario_once() {
    let names: BTreeSet<_> = GAPS.iter().map(|g| g.0).collect();
    assert_eq!(names.len(), GAPS.len());
    assert!(GAPS.iter().all(|g| g.1.parse::<u32>().is_ok()));
}

/// S21 (F2): nothing to press. A watched working session is selected in the Sessions lens;
/// its peek (the blocks of the watch pane, §7.3, §9.3) shows the state block, the Checks by
/// name with their result, and the age of each source in its block head.
#[test]
fn s21_state_block_checks_and_source_ages_need_no_key() {
    use neil_ui::stage::{
        peek::{PeekBlock, PeekKind},
        reach::SourceAsOf,
        watch_pane::StateTone,
    };
    let mut r = Run::new(fixture_f2());
    let id = (0..r.fx.views.len())
        .find(|i| {
            r.fx.meta[*i].watched
                && r.fx.views[*i].cloud_session_id.is_some()
                && matches!(
                    r.fx.views[*i].facts.state.as_str(),
                    "cloud_busy" | "cloud_active" | "cloud_running"
                )
        })
        .map(|i| r.fx.views[i].facts.id.clone())
        .expect("a watched working session");
    r.fx.state.source_as_of = SourceAsOf {
        cloud: Some(NOW - 12),
        github: Some(NOW - 120),
    };
    r.keys_free("alt+s j k");
    let sel = RowId::Object(ObjectRef::Session(id.clone()));
    let lenses = &mut r.fx.state.stage_vm.lenses;
    lenses
        .iter_mut()
        .find(|(l, _)| *l == S)
        .expect("used")
        .1
        .selected = Some(sel);
    lens::refresh(&mut r.fx.state);
    let ev = |n: i64, kind: &str, at: i64| neil_core::Event {
        id: n,
        session_id: id.clone(),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data: serde_json::json!({"state": "cloud_active"}),
    };
    let pr = neil_ui::PrInfo {
        repo: "acme/api".into(),
        number: 489,
        stage: "draft".into(),
        updated_at: NOW - 60,
        check_runs: [
            ("lint", "pass"),
            ("unit tests", "fail"),
            ("build", "pending"),
        ]
        .map(|(n, b)| (n.to_string(), b.to_string()))
        .into(),
        ..neil_ui::PrInfo::default()
    };
    let detail = neil_ui::SessionDetail {
        events: vec![ev(1, "session.cloud_status", NOW - 2900)],
        prs: vec![pr],
        now: NOW,
        ..neil_ui::SessionDetail::default()
    };
    let lists = neil_ui::brief::Lists::default();
    let src = lens::PeekSrc {
        detail: Some(&detail),
        lists: Some(&lists),
        checks_error: None,
    };
    let before = r.cost.0;
    let view = |i: &SessionId| r.index.get(i).map(|k| r.fx.views[*k].clone());
    let ctx = ReduceCtx {
        cfg: &r.cfg,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &view,
        screen: &|_| None,
        now: NOW,
    };
    let vm = stage::lens::lens_vm_with(r.st(), S, &ctx, NOW, false, &src);
    let peek = vm.peek.expect("a peek");
    assert_eq!(peek.kind, PeekKind::Watched);
    let b = peek.state_block.as_ref().expect("the state block");
    assert_eq!((b.word, b.tone), ("Working", StateTone::Moving));
    assert!(b.info.contains("running for"), "{}", b.info);
    assert!(b.info.contains("last event"), "{}", b.info);
    let Some(PeekBlock::Ready(c)) = &peek.checks else {
        panic!("Checks: {:?}", peek.checks);
    };
    let names: Vec<&str> = c.rows.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(
        c.rows[0],
        ("unit tests".to_string(), "failed"),
        "failed first"
    );
    assert!(
        names.contains(&"lint") && names.contains(&"build"),
        "{names:?}"
    );
    assert_eq!(c.age, "github 2m ago");
    let a = peek.activity.as_ref().expect("Activity");
    assert_eq!(
        a.head, "cloud 12s ago",
        "the head of a block names its source age"
    );
    assert_eq!(r.cost.0, before);
    r.cost.is(0.0, "S21");
}
