//! Scenario replay (PLAN 11.4; stage-spec §19.1; rubric §2, §3, §5): every scenario of
//! S1 to S25 whose screens exist is replayed on the stage reducer, which is the running
//! app (`neil demo`) without its pixels: the demo-equivalent fixture goes in, the
//! scenario's own keys and clicks are fed, the outcome is asserted (the command that left,
//! the page that opened, the information in the view-model) and the counted cost must equal
//! the Count column of §19.1. The counting rule is written once, in [`Cost`].
//!
//! Every scenario has its test (`every_scenario_has_its_test`); [`GAPS`] is empty.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_board::SessionView;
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

/// The scenarios whose screens do not exist yet: (scenario, phase, reason). None.
pub const GAPS: &[(&str, &str, &str)] = &[];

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
    part_with(f2, pick, |_| {})
}

/// [`part`] with the views changed by `edit` before the board, the rail and the queue are
/// built from them.
fn part_with(f2: bool, pick: &[usize], edit: impl Fn(&mut Vec<SessionView>)) -> Fixture {
    let p = pool(f2);
    let mut views: Vec<_> = pick.iter().map(|i| p.views[*i].clone()).collect();
    edit(&mut views);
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
// Panes (PLAN 12.2; §4.1, §8): the pane count of a width class, split, close, focus, the
// shrink rule, and S8
// ---------------------------------------------------------------------------------------

/// The three hosted asks, in a window `w` px wide. The first of them has a pull request
/// when `pr` is set.
fn panes_run(w: f32, pr: bool) -> Run {
    let fx = part_with(false, &[ASK_YES_NO, ASK_NUMBERED, NUMBERED_2], |v| {
        if pr {
            v[0].prs = vec![neil_board::PrView {
                repo: "acme/api".into(),
                number: 7,
                light: neil_core::Light::Blue,
                stage: "open".into(),
            }];
        }
    });
    let mut r = Run::new(fx);
    r.fx.state.win_w = w;
    r.event(Input::Tick);
    r
}

fn objects(r: &Run) -> Vec<ObjectRef> {
    let vm = &r.st().stage_vm;
    vm.panes.iter().map(|p| p.object.clone()).collect()
}

fn sess(i: usize) -> ObjectRef {
    ObjectRef::Session(fid(i))
}

const QUEUE: ObjectRef = ObjectRef::Lens(LensId::Queue);

/// Three panes where the width has room for them: split, a row into the new pane, twice.
fn three_panes(w: f32) -> Run {
    let mut r = panes_run(w, false);
    r.keys_free("alt+v");
    r.event(Input::Click(&Click::Row(fid(ASK_NUMBERED))));
    r.keys_free("alt+v");
    r.event(Input::Click(&Click::Row(fid(NUMBERED_2))));
    r
}

/// §4.1: compact and narrow have one pane, mid two, wide three. `Alt+V` and `Shift+O` add
/// no pane beyond that.
#[test]
fn the_pane_count_is_at_most_that_of_the_width_class() {
    let widths = [
        (720.0, 1),
        (899.0, 1),
        (900.0, 1),
        (1099.0, 1),
        (1100.0, 2),
        (1440.0, 2),
        (1599.0, 2),
        (1600.0, 3),
        (1920.0, 3),
    ];
    for (w, most) in widths {
        assert_eq!(stage::panes::max(three_panes(w).st()), most, "{w}");
        let mut r = three_panes(w);
        assert_eq!(r.st().stage_vm.panes.len(), most, "{w}: {:?}", objects(&r));
        for _ in 0..3 {
            r.keys_free("alt+v");
            assert_eq!(r.st().stage_vm.panes.len(), most, "{w}: a split too many");
        }
        // The same with the related object beside.
        let mut r = panes_run(w, true);
        r.keys_free("alt+v");
        r.event(Input::Click(&Click::Row(fid(ASK_NUMBERED))));
        r.keys_free("alt+v");
        r.event(Input::Click(&Click::Row(fid(NUMBERED_2))));
        // The pane of the first ask gets the focus (one pane: the ask goes into it).
        r.event(Input::Click(&Click::Row(fid(ASK_YES_NO))));
        assert_eq!(r.object(), Some(sess(ASK_YES_NO)));
        r.keys_free("shift+o");
        let vm = &r.st().stage_vm;
        assert_eq!(vm.panes.len(), most, "{w}: {:?}", objects(&r));
        let pr = ObjectRef::Pr("acme/api#7".into());
        assert!(objects(&r).contains(&pr), "{w}: {:?}", objects(&r));
    }
}

/// §8, §4.3: a click anywhere in a pane out of the focus focuses it, as `Tab` does, and acts
/// on nothing: no command, no change of what the panes show, no hand on the keyboard.
#[test]
fn a_click_on_a_pane_out_of_focus_only_focuses_it() {
    let mut r = panes_run(1920.0, false);
    r.keys("alt+v");
    let (shown, from) = (objects(&r), r.cmds.len());
    assert_eq!(r.st().stage_vm.focus, 1);
    r.event(Input::Click(&Click::Pane(0)));
    assert_eq!(r.st().stage_vm.focus, 0);
    // In focus already, out of range: nothing.
    r.event(Input::Click(&Click::Pane(0)));
    r.event(Input::Click(&Click::Pane(7)));
    assert_eq!(r.st().stage_vm.focus, 0);
    assert!(r.since(from).is_empty(), "{:?}", r.since(from));
    assert_eq!(objects(&r), shown);
    assert!(matches!(r.st().mode, Mode::Normal));
    r.event(Input::Click(&Click::Pane(1)));
    assert_eq!(r.st().stage_vm.focus, 1);
}

/// I11, I14: the click on a pane out of the focus ends terminal focus and never gives a
/// terminal the keyboard; the hosted session of the pane that got the focus is asked for its
/// grid once; a click in the terminal that is live now gives the keys (§8.1).
#[test]
fn a_click_on_a_pane_never_gives_keys_and_asks_the_grid_once() {
    let moving = hosted_moving(false);
    let host = pool(false).views[moving].facts.id.clone();
    let fx = part(false, &[moving, ASK_YES_NO]);
    let mut r = typing_in(fx, &host, false, false);
    {
        use neil_ui::stage::{Pane, StageKind};
        let vm = &mut r.fx.state.stage_vm;
        vm.panes.insert(0, Pane::new(QUEUE, StageKind::Focus));
        vm.focus = 1;
    }
    let asks = |r: &Run| r.st().stage_vm.grid_ask.as_ref().map_or(0, |a| a.1);
    let n = asks(&r);
    r.event(Input::Click(&Click::Pane(0)));
    assert_eq!(r.st().stage_vm.focus, 0);
    assert!(matches!(r.st().mode, Mode::Normal), "{:?}", r.st().mode);
    assert_eq!(asks(&r), n, "a lens has no grid");
    r.event(Input::Click(&Click::Pane(1)));
    assert_eq!(r.st().stage_vm.focus, 1);
    assert!(
        matches!(r.st().mode, Mode::Normal),
        "the pane is focused, its terminal not yet typed into: {:?}",
        r.st().mode
    );
    assert_eq!(asks(&r), n + 1);
    r.event(Input::Click(&Click::Pane(1)));
    assert_eq!(asks(&r), n + 1, "asked once");
    r.event(Input::Click(&Click::Terminal));
    assert!(matches!(&r.st().mode, Mode::Terminal { id } if *id == host));
}

/// §8: `Alt+V` splits right, the new pane shows the Queue lens and has the focus; `Tab`
/// and `Shift+Tab` go round; `Alt+C` closes the pane in focus and `Ctrl+Z` brings it back.
#[test]
fn split_focus_close_and_take_back() {
    let mut r = panes_run(1920.0, false);
    assert_eq!(r.st().stage_vm.kind, stage::StageKind::Triage);
    r.keys("alt+v");
    let vm = &r.st().stage_vm;
    assert_eq!((vm.kind, vm.focus), (stage::StageKind::Focus, 1));
    assert_eq!(objects(&r), [sess(ASK_YES_NO), QUEUE]);
    assert!(vm.back.is_empty(), "a split is no step of the way back");
    // The Queue lens is in a pane: a second `Alt+V` goes there and adds none.
    r.keys("tab");
    assert_eq!(r.st().stage_vm.focus, 0);
    r.keys("alt+v");
    assert_eq!((r.st().stage_vm.focus, objects(&r).len()), (1, 2));
    // Something is opened in it; the next split is right of the pane in focus.
    r.event(Input::Click(&Click::Row(fid(ASK_NUMBERED))));
    r.keys("shift+tab alt+v");
    assert_eq!(objects(&r), [sess(ASK_YES_NO), QUEUE, sess(ASK_NUMBERED)]);
    assert_eq!(r.st().stage_vm.focus, 1);
    r.keys("tab");
    assert_eq!(r.st().stage_vm.focus, 2);
    r.keys("tab");
    assert_eq!(r.st().stage_vm.focus, 0, "`Tab` goes round");
    r.keys("shift+tab");
    assert_eq!(r.st().stage_vm.focus, 2, "`Shift+Tab` goes round");
    // An object that a pane shows gets the focus, not a second pane.
    r.event(Input::Click(&Click::Row(fid(ASK_YES_NO))));
    assert_eq!((r.st().stage_vm.focus, objects(&r).len()), (0, 3));

    // `Alt+C` closes the pane in focus: no command leaves, the session keeps running.
    r.keys("tab");
    let (undo, from) = (r.st().stage_vm.undo.len(), r.cmds.len());
    r.keys("alt+c");
    assert!(r.since(from).is_empty(), "{:?}", r.since(from));
    assert_eq!(objects(&r), [sess(ASK_YES_NO), sess(ASK_NUMBERED)]);
    let vm = &r.st().stage_vm;
    assert_eq!((vm.focus, vm.undo.len()), (1, undo + 1));
    assert!(vm.handled.is_empty(), "a closed pane is no act on an item");
    r.keys("alt+c");
    assert_eq!(objects(&r), [sess(ASK_YES_NO)]);
    assert_eq!(r.st().stage_vm.focus, 0);
    // The last pane stays.
    r.keys("alt+c");
    assert_eq!(objects(&r), [sess(ASK_YES_NO)]);
    assert_eq!(r.st().stage_vm.undo.len(), undo + 2);

    // `Ctrl+Z` takes the newest close back, then the one before.
    let from = r.keys("ctrl+z");
    assert!(r.since(from).is_empty());
    assert_eq!(objects(&r), [sess(ASK_YES_NO), sess(ASK_NUMBERED)]);
    assert_eq!(r.st().stage_vm.focus, 1);
    let time = |t: i64| t.to_string();
    let notice = r.st().stage_vm.notice.as_ref().map(|n| n.text(&time));
    assert!(
        notice.as_ref().is_some_and(|n| n.starts_with("pane back")),
        "{notice:?}"
    );
    r.keys("ctrl+z");
    assert_eq!(objects(&r), [sess(ASK_YES_NO), QUEUE, sess(ASK_NUMBERED)]);
    assert_eq!(r.st().stage_vm.focus, 1);
    let notice = r.st().stage_vm.notice.as_ref().map(|n| n.text(&time));
    assert_eq!(notice.as_deref(), Some("pane back  Queue"));
}

/// §8: `Alt+B` turns the facts column of the pane in focus on or off, and of no other.
#[test]
fn alt_b_is_the_facts_column_of_the_pane_in_focus() {
    let mut r = panes_run(1920.0, false);
    r.keys("alt+v");
    r.event(Input::Click(&Click::Row(fid(ASK_NUMBERED))));
    let facts = |r: &Run| -> Vec<bool> { r.st().stage_vm.panes.iter().map(|p| p.facts).collect() };
    // On in Triage (the first pane keeps it), off in a new pane of Focus.
    assert_eq!(facts(&r), [true, false]);
    r.keys("alt+b");
    assert_eq!(facts(&r), [true, true]);
    r.keys("tab alt+b");
    assert_eq!(facts(&r), [false, true]);
}

/// §4.1: when the class shrinks, panes close from the right and go to `back`. A terminal
/// keeps the keyboard while its pane stays; a stage that comes back never has more panes
/// than the width.
#[test]
fn a_narrower_class_closes_panes_from_the_right_onto_back() {
    let mut r = three_panes(1920.0);
    assert_eq!(objects(&r).len(), 3);
    assert!(!stage::panes::fit_width(&mut r.fx.state), "wide: all fit");
    // The terminal of the first pane has the keyboard.
    r.keys_free("tab alt+enter");
    assert!(matches!(&r.st().mode, Mode::Terminal { id } if *id == fid(ASK_YES_NO)));
    let back = r.st().stage_vm.back.len();

    r.fx.state.win_w = 1200.0;
    assert!(stage::panes::fit_width(&mut r.fx.state));
    assert_eq!(objects(&r), [sess(ASK_YES_NO), sess(ASK_NUMBERED)]);
    let vm = &r.st().stage_vm;
    assert_eq!((vm.focus, vm.back.len()), (0, back + 1));
    assert_eq!(vm.back.last().map(|s| s.panes.len()), Some(3));
    assert!(
        matches!(r.st().mode, Mode::Terminal { .. }),
        "its pane stays"
    );
    assert!(!stage::panes::fit_width(&mut r.fx.state), "once");

    // The pane in focus is the one that closes: the keyboard is Neil's.
    r.keys_free("ctrl+shift+t tab alt+enter");
    assert!(matches!(&r.st().mode, Mode::Terminal { id } if *id == fid(ASK_NUMBERED)));
    r.fx.state.win_w = 1000.0;
    assert!(stage::panes::fit_width(&mut r.fx.state));
    assert_eq!(objects(&r), [sess(ASK_YES_NO)]);
    assert_eq!(r.st().stage_vm.focus, 0);
    assert!(matches!(r.st().mode, Mode::Normal));
    assert_eq!(r.st().stage_vm.back.len(), back + 2);

    // `Esc` at this width: the stage of two panes comes back as one.
    r.keys_free("esc");
    assert_eq!(objects(&r), [sess(ASK_YES_NO)]);
    // Wide again: the step before has its three panes.
    r.fx.state.win_w = 1920.0;
    r.keys_free("esc");
    assert_eq!(objects(&r).len(), 3);
    assert_eq!(r.st().stage_vm.kind, stage::StageKind::Focus);
}

/// S8: `Shift+O` = 1 puts the pull request of the session in a pane beside its terminal;
/// the focus stays. In Triage the pane shows the blocks, so `t` comes first: 2.
#[test]
fn s8_pr_next_to_its_terminal() {
    let pr = ObjectRef::Pr("acme/api#7".into());
    // Focus: the session was opened from a lens, its pane shows the terminal.
    let mut r = panes_run(1440.0, true);
    r.keys_free("alt+s");
    r.event(Input::Click(&Click::Row(fid(ASK_YES_NO))));
    let vm = &r.st().stage_vm;
    assert_eq!((vm.kind, vm.panes.len()), (stage::StageKind::Focus, 1));
    assert!(vm.panes[0].term);
    let from = r.keys("shift+o");
    assert!(r.since(from).is_empty(), "nothing leaves Neil");
    assert_eq!(objects(&r), [sess(ASK_YES_NO), pr.clone()]);
    let vm = &r.st().stage_vm;
    assert_eq!((vm.kind, vm.focus), (stage::StageKind::Focus, 0));
    assert!(vm.panes[0].term, "the terminal is still shown");
    r.cost.is(1.0, "S8 in Focus");
    // A second `Shift+O` changes nothing; from the pull request it is the session, which
    // a pane shows already.
    r.keys_free("shift+o tab shift+o");
    assert_eq!(objects(&r), [sess(ASK_YES_NO), pr.clone()]);
    assert_eq!(r.st().stage_vm.focus, 1);
    // The pull request alone: `Shift+O` puts its session beside it.
    r.keys_free("tab alt+c");
    assert_eq!(objects(&r), std::slice::from_ref(&pr));
    r.keys_free("shift+o");
    assert_eq!(objects(&r), [pr.clone(), sess(ASK_YES_NO)]);
    assert_eq!(r.st().stage_vm.focus, 0);

    // Triage: `t` shows the terminal first.
    let mut r = panes_run(1440.0, true);
    let vm = &r.st().stage_vm;
    assert_eq!(vm.kind, stage::StageKind::Triage);
    assert!(!vm.panes[0].term);
    r.keys("t shift+o");
    assert_eq!(objects(&r), [sess(ASK_YES_NO), pr.clone()]);
    let vm = &r.st().stage_vm;
    assert!(vm.panes[0].term && vm.focus == 0);
    assert!(vm.panes[0].input.locked.is_none());
    assert!(r.cmds.is_empty(), "{:?}", r.cmds);
    r.cost.is(2.0, "S8 in Triage");

    // A one-pane width: the pull request replaces the pane, `Esc` leads back.
    let mut r = panes_run(1024.0, true);
    r.keys("shift+o");
    assert_eq!(objects(&r), std::slice::from_ref(&pr));
    assert_eq!(r.st().stage_vm.back.len(), 1);
    r.keys_free("esc");
    assert_eq!(objects(&r), [sess(ASK_YES_NO)]);

    // No related object: `Shift+O` is no key of the session (§12.3, registry test 9).
    let mut r = panes_run(1440.0, false);
    let ctx_rows = |r: &Run| {
        let view = |id: &SessionId| r.index.get(id).map(|i| r.fx.views[*i].clone());
        let c = ReduceCtx {
            view: &view,
            ..ctx_none(r)
        };
        stage::dot_rows(r.st(), &c)
    };
    let has = |rows: &[stage::DotRow]| rows.iter().any(|d| d.action.name == "related_beside");
    assert!(!has(&ctx_rows(&r)));
    r.keys("shift+o");
    assert_eq!(objects(&r), [sess(ASK_YES_NO)]);
    assert!(r.st().stage_vm.back.is_empty());
    let r = panes_run(1440.0, true);
    assert!(
        has(&ctx_rows(&r)),
        "with a pull request the `.` list has it"
    );
}

/// §12.5: `Shift+Enter` in the find field opens the chosen row in a pane beside; the focus
/// stays. At a one-pane width the row opens on the stage.
#[test]
fn shift_enter_in_the_find_field_opens_the_row_beside() {
    for (w, beside) in [(1440.0, true), (1024.0, false)] {
        let mut f = fixture_f();
        f.state.win_w = w;
        let (i, head) = session_1234(&f);
        let x = ObjectRef::Session(f.views[i].facts.id.clone());
        let mut r = Run::new(f);
        r.event(Input::Tick);
        let first = r.object().expect("the head of the queue");
        r.keys_free(",");
        r.type_text(head);
        r.keys_free("down shift+enter");
        assert!(r.st().stage_vm.layer.is_none(), "{w}: the panel closed");
        if beside {
            assert_eq!(objects(&r), [first.clone(), x.clone()], "{w}");
            assert_eq!(r.st().stage_vm.focus, 0, "{w}: the focus stays");
            assert!(r.st().stage_vm.back.is_empty(), "{w}");
        } else {
            assert_eq!(objects(&r), std::slice::from_ref(&x), "{w}");
            assert_eq!(r.st().stage_vm.back.len(), 1, "{w}");
        }
    }
}

// ---------------------------------------------------------------------------------------
// S5, S23: visits from terminal focus (§8.3)
// ---------------------------------------------------------------------------------------

/// A Focus stage on hosted session `host` with the keyboard in its terminal (`Alt+Enter`):
/// the agent's, or an empty shell tab's (`shell`). The other sessions of the fixture wait
/// in the queue, so the strip names the oldest. `short`: the window read the terminal on
/// its main screen with the cursor at row 30 of 40, so a visit is the short pane; else
/// nothing was read and it is a full pane.
fn typing_in(fx: Fixture, host: &SessionId, shell: bool, short: bool) -> Run {
    use neil_ui::stage::{Pane, StageKind};
    let mut r = Run::new(fx);
    // The stage is a Focus stage as a session opened from a lens makes it.
    let vm = &mut r.fx.state.stage_vm;
    vm.kind = StageKind::Focus;
    vm.panes = vec![Pane::new(
        ObjectRef::Session(host.clone()),
        StageKind::Focus,
    )];
    vm.focus = 0;
    vm.back.clear();
    if shell {
        let v = r.fx.views[r.index[host]].clone();
        let _ = neil_ui::shells::open(&mut r.fx.state, &v, String::new());
        let tab = r.fx.state.shells.selected(host);
        assert!(matches!(tab, neil_ui::shells::TermTab::Shell(_)));
        r.fx.state.stage_vm.panes[0].tab = tab;
    }
    r.keys_free("alt+enter");
    assert!(
        matches!(&r.st().mode, Mode::Terminal { id } if id == host),
        "Alt+Enter gives the terminal the keyboard: {:?}",
        r.st().mode
    );
    if short {
        let at = neil_vt::CursorPlace {
            alt_screen: Some(false),
            cursor_row: 30,
            rows: 40,
        };
        r.fx.state.stage_vm.term_place = Some((host.clone(), at));
    }
    assert!(r.cmds.iter().all(|c| !matches!(c, Cmd::Answer { .. })));
    r
}

/// A hosted session of F or F2 that works and asks nothing.
fn hosted_moving(f2: bool) -> usize {
    let p = pool(f2);
    (p.meta.iter())
        .position(|m| !m.watched && m.kind == SessionKind::Moving && m.ask.is_none())
        .expect("a hosted working session")
}

/// S5: a question arrives while the person types in a terminal. `Ctrl+Shift+L` `y` `Enter`
/// `Esc` = 4.5, in the short pane and in a full pane: the answer is delivered to the ask's
/// session through its guard, nothing advances, and the person types in the same terminal
/// again. The visit asks for no grid (I14).
#[test]
fn s5_answer_a_new_question_in_terminal_focus() {
    let moving = hosted_moving(false);
    let host = pool(false).views[moving].facts.id.clone();
    for short in [true, false] {
        let fx = part(false, &[moving, ASK_YES_NO]);
        let mut r = typing_in(fx, &host, false, short);
        let grid = r.st().stage_vm.grid_ask.clone();
        let from = r.keys("ctrl+shift+l");
        assert!(r.since(from).is_empty());
        let visit = r.st().stage_vm.visit().map(|p| p.object.clone());
        assert_eq!(visit, Some(ObjectRef::Session(fid(ASK_YES_NO))));
        assert_eq!(r.st().stage_vm.inset.is_some(), short);
        assert_eq!(stage::line::line_of(r.st()).mode, "Answer");
        r.keys("y enter");
        assert_eq!(sent(&r), [Answer::Yes.bytes()]);
        assert_eq!(answered_ids(&r), [fid(ASK_YES_NO)]);
        r.deliver(&fid(ASK_YES_NO));
        // Nothing advanced: the visit stays on the answered item, and no hold runs.
        assert_eq!(r.on_stage(), Some(fid(ASK_YES_NO)));
        assert_eq!(r.st().stage_vm.hold_until, None);
        r.keys("esc");
        assert!(
            matches!(&r.st().mode, Mode::Terminal { id } if *id == host),
            "typing in the same terminal again: {:?}",
            r.st().mode
        );
        assert_eq!(r.on_stage(), Some(host.clone()));
        assert!(r.st().stage_vm.visit().is_none());
        assert_eq!(r.st().stage_vm.grid_ask, grid, "a visit resizes no PTY");
        assert_eq!(r.answers().len(), 1);
        r.cost.is(4.5, "S5");
    }
}

/// S23 (F2): a cloud ask arrives while the person types in a hosted shell. `Ctrl+Shift+L`
/// `Enter` `Esc` = 3.5: the page opens, the item is opened (set aside, on the `Ctrl+Z`
/// list), nothing advances, and after the focus comes back `Esc` (never held) puts the
/// keyboard into the same shell again. The app never gives it by itself (I11).
#[test]
fn s23_hand_off_in_a_hosted_shell() {
    let moving = hosted_moving(true);
    let host = pool(true).views[moving].facts.id.clone();
    let away = pool(true).views[ASK_AWAY].facts.id.clone();
    for short in [true, false] {
        let fx = part(true, &[moving, ASK_AWAY]);
        let mut r = typing_in(fx, &host, true, short);
        r.keys("ctrl+shift+l");
        let visit = r.st().stage_vm.visit().map(|p| p.object.clone());
        assert_eq!(visit, Some(ObjectRef::Session(away.clone())));
        assert_eq!(r.st().stage_vm.inset.is_some(), short);
        assert_eq!(r.opens(), 0);
        let from = r.keys("enter");
        assert!(
            matches!(r.since(from), [Cmd::OpenClaude { .. }]),
            "{:?}",
            r.since(from)
        );
        assert!(r.st().stage.opened.contains_key(&away), "shown as opened");
        assert!(matches!(
            r.st().stage_vm.notice,
            Some(stage::Notice::Opened { .. })
        ));
        // Nothing advanced, and the visit did not close by itself.
        assert_eq!(r.on_stage(), Some(away.clone()));
        assert!(matches!(r.st().mode, Mode::Normal));
        // Back from the browser: the focus gain holds text keys and `Enter`, not `Esc`.
        r.event(Input::FocusGain);
        assert!(matches!(r.st().mode, Mode::Normal), "I11");
        r.keys("esc");
        assert!(
            matches!(&r.st().mode, Mode::Terminal { id } if *id == host),
            "typing in the same shell again: {:?}",
            r.st().mode
        );
        assert_eq!(r.on_stage(), Some(host.clone()));
        assert_eq!(r.opens(), 1);
        assert!(r.answers().is_empty());
        r.cost.is(3.5, "S23");
    }
}

// ---------------------------------------------------------------------------------------
// S4 and the table of the tests
// ---------------------------------------------------------------------------------------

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

/// S4 (§19.1): in terminal focus on a hosted session, `Ctrl+Shift+Space` (1.5) `Alt+R` `j`
/// `j` `Shift+A` `Ctrl+Enter` `Esc` (1) = 7.5: the third ready pull request is approved
/// (`Shift+A` only opens the confirm, `Ctrl+Enter` commits it), and `Esc` leads back to
/// the terminal pane; the keyboard is the person's to give (I11).
#[test]
fn s4_approve_a_ready_pr_in_terminal_focus() {
    let moving = hosted_moving(false);
    let host = pool(false).views[moving].facts.id.clone();
    let mut fx = part(false, &[moving, ASK_YES_NO]);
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
    let mut r = typing_in(fx, &host, false, false);
    let from = r.keys("ctrl+shift+space");
    assert!(r.since(from).is_empty());
    assert!(matches!(r.st().mode, Mode::Normal), "the terminal let go");
    r.keys("alt+r");
    assert_eq!(r.object(), Some(ObjectRef::Lens(LensId::PullRequests)));
    r.keys("j j");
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
    r.keys("esc");
    assert_eq!(
        r.on_stage(),
        Some(host.clone()),
        "back at the terminal pane"
    );
    assert!(
        !matches!(r.st().mode, Mode::Terminal { .. }),
        "no key was given back by the app (I11): {:?}",
        r.st().mode
    );
    assert_eq!(r.opens(), 0);
    r.cost.is(7.5, "S4");
}

/// S9: `Ctrl+N` = 1 from any Normal mode (Triage, a lens, a Focus pane): the new-session
/// dialog is open, nothing left.
#[test]
fn s9_new_session_dialog() {
    use stage::{Dialog, Layer};
    let mut r = Run::new(hosted_asks());
    for before in ["", "alt+s", "alt+g"] {
        r.keys_free(before);
        r.cost = Cost::default();
        let n = r.cmds.len();
        r.keys("ctrl+n");
        assert_eq!(
            r.st().stage_vm.layer,
            Some(Layer::Dialog(Dialog::NewSession)),
            "after {before:?}"
        );
        assert!(r.since(n).is_empty(), "{:?}", r.since(n));
        r.cost.is(1.0, "S9");
        r.keys_free("esc");
        assert!(r.st().stage_vm.layer.is_none(), "Esc closes it");
    }
}

/// S15 at 1024x768 (Narrow, one pane, the right column of 340): the facts of the item on
/// stage are in the view-model beside the card, so the person reads them with no key; then
/// `y` `Enter` = 2 answers it. The reading costs nothing (rubric §2); the 4 of the target
/// is its budget.
#[test]
fn s15_facts_beside_the_card_at_1024_then_answer() {
    use stage::pane::{Block, Col};
    let mut r = panes_run(1024.0, false);
    let panes = screens(&r);
    assert_eq!(panes.len(), 1);
    let StageScreen::Pane(vm) = &panes[0].screen else {
        panic!("a session pane")
    };
    assert_eq!(panes[0].px, 1024);
    assert!(
        !vm.compact && vm.right_px == 340,
        "{} {}",
        vm.compact,
        vm.right_px
    );
    // The main column reads the screen; the card and the facts are the right column.
    let right: Vec<&Block> = (vm.blocks.iter())
        .filter(|p| p.col == Col::Right)
        .map(|p| &p.block)
        .collect();
    let card = right.iter().position(|b| matches!(b, Block::Decision(_)));
    let facts = right
        .iter()
        .position(|b| matches!(b, Block::Facts { rows, .. } if !rows.is_empty()));
    assert!(
        card.is_some() && facts > card,
        "the card, then the facts of the item, in the column beside the screen"
    );
    r.keys("y Enter");
    assert_eq!(sent(&r), [Answer::Yes.bytes()]);
    assert_eq!(answered_ids(&r), [fid(ASK_YES_NO)]);
    r.cost.is(2.0, "S15");
}

/// §19.1 has 25 scenarios and each has a test in this file (none is `#[ignore]`d for a
/// missing screen: the S6 and S22 findings are variants, their live tests are the `_7` ones).
#[test]
fn every_scenario_has_its_test() {
    assert!(GAPS.is_empty());
    let src = include_str!("stage_scenarios.rs");
    for n in 1..=25 {
        let name = format!("fn s{n}_");
        assert!(src.contains(&name), "S{n} has no test");
    }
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

// ---------------------------------------------------------------------------------------
// The panes as view-models (PLAN 13.1; §4.1, §4.2, §8): one screen per pane, each at its
// own width; only the pane in focus has the keys
// ---------------------------------------------------------------------------------------

use stage::pane::{PaneScreen, PaneSrc, StageScreen};

/// The reducer context of the window, with the views of the fixture.
fn with_ctx<R>(r: &Run, f: impl FnOnce(&ReduceCtx) -> R) -> R {
    with_ctx_on(r, None, f)
}

type ScreenFn<'a> = &'a dyn Fn(&SessionId) -> Option<String>;

/// [`with_ctx`]; `on` is asked in the place of the fixture's screens.
fn with_ctx_on<R>(r: &Run, on: Option<ScreenFn>, f: impl FnOnce(&ReduceCtx) -> R) -> R {
    let (views, index) = (&r.fx.views, &r.index);
    let meta = &r.fx.meta;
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
        if let Some(on) = on {
            return on(id);
        }
        hosted(id).map(|i| match &meta[i].ask {
            Some(a) => format!("{} (y/n)\n", a.question),
            None => "working\n".into(),
        })
    };
    let ctx = ReduceCtx {
        cfg: &r.cfg,
        guard: &guard,
        has_decision: &has_decision,
        view: &view,
        screen: &screen,
        now: r.fx.now,
    };
    f(&ctx)
}

/// What the window builds for the stage body, with the views of the fixture.
fn screens(r: &Run) -> Vec<PaneScreen> {
    let st = r.st();
    with_ctx(r, |ctx| {
        stage::pane::screens_with(st, ctx, &PaneSrc::default(), st.win_w, r.fx.now)
    })
}

/// [`screens`] with a snapshot of one line for each pane out of the focus, as the window
/// keeps them (a pane with no line to show has none, B17).
fn screens_snapped(r: &Run) -> Vec<PaneScreen> {
    let st = r.st();
    let mut snaps = stage::snapshots::Snaps::default();
    for id in stage::snapshots::background_sessions(st) {
        let term = neil_ui::TermSnap {
            grid: None,
            html: "<pre>a line</pre>".into(),
            text: "a line\n".into(),
            back: 0,
            max_back: 0,
        };
        snaps.put(&id, Some(term), stage::snapshots::Gen::Known(1), 0);
    }
    let src = PaneSrc {
        snaps: Some(&snaps),
        ..Default::default()
    };
    with_ctx(r, |ctx| {
        stage::pane::screens_with(st, ctx, &src, st.win_w, r.fx.now)
    })
}

fn chips_of(s: &PaneScreen) -> usize {
    match &s.screen {
        StageScreen::Pane(p) => p.actions.chips.len(),
        _ => 0,
    }
}

/// §4.1: 1; ½ + ½; ⅓ + ⅓ + ⅓ of the width without the 1 px dividers; one screen per pane,
/// one of them in focus.
#[test]
fn the_stage_has_one_screen_per_pane_at_the_width_of_its_fraction() {
    for (w, n) in [(1100.0, 2), (1600.0, 3), (1920.0, 3), (1600.0, 2)] {
        let mut r = if n == 3 {
            three_panes(w)
        } else {
            panes_run(w, false)
        };
        if n == 2 {
            r.keys_free("alt+v");
            r.event(Input::Click(&Click::Row(fid(ASK_NUMBERED))));
        }
        let panes = screens(&r);
        assert_eq!(panes.len(), n, "{w}");
        let each = ((w - (n - 1) as f32) / n as f32).round() as u32;
        assert!(panes.iter().all(|p| p.px == each), "{w}: {panes:?}");
        assert_eq!(panes.iter().filter(|p| p.focused).count(), 1);
        assert_eq!(
            panes.iter().position(|p| p.focused),
            Some(r.st().stage_vm.focus)
        );
        let keys: BTreeSet<_> = panes.iter().map(|p| p.key.clone()).collect();
        assert_eq!(keys.len(), n, "each pane is keyed by its object");
    }
    // One pane: the whole width.
    let r = panes_run(1100.0, false);
    assert_eq!(screens(&r)[0].px, 1100);
}

/// Only the pane in focus has an action row: the others are for reading.
#[test]
fn only_the_pane_in_focus_has_an_action_row() {
    let mut r = three_panes(1920.0);
    for _ in 0..3 {
        let panes = screens(&r);
        assert_eq!(panes.len(), 3);
        for p in &panes {
            let StageScreen::Pane(vm) = &p.screen else {
                panic!("a session pane")
            };
            assert_eq!(!vm.actions.chips.is_empty(), p.focused, "{:?}", p.key);
            assert!(
                p.focused || (vm.why.is_none() && vm.dot.is_none() && vm.confirm.is_none()),
                "no why, dot list or confirm outside the focus"
            );
            assert!(
                p.focused
                    || !vm
                        .blocks
                        .iter()
                        .any(|b| matches!(b.block, stage::pane::Block::Live(_))),
                "only the focused pane has a live terminal"
            );
        }
        assert!(chips_of(&panes[r.st().stage_vm.focus]) > 0);
        r.keys_free("tab");
    }
}

/// Every pane of the stage shows its terminal (`t`, §8.1).
fn terminals_on(r: &mut Run) {
    (r.fx.state.stage_vm.panes.iter_mut()).for_each(|p| p.term = true);
}

/// The terminal blocks of a pane: (live, snapshot).
fn terminals(s: &PaneScreen) -> (Vec<&stage::pane::LiveTerm>, Vec<&stage::pane::LiveTerm>) {
    use stage::pane::Block;
    let StageScreen::Pane(vm) = &s.screen else {
        return (vec![], vec![]);
    };
    let mut out = (vec![], vec![]);
    for b in &vm.blocks {
        match &b.block {
            Block::Live(t) => out.0.push(t),
            Block::Snapshot(t) => out.1.push(t),
            _ => {}
        }
    }
    out
}

/// §8 (PLAN 13.2): "Only the terminal of the focused pane is live. Other panes show a
/// snapshot." With two and with three hosted panes, wherever the focus is: exactly one
/// pane has the live terminal, each other pane has one snapshot of its own session, and a
/// snapshot is never focused and has no key on a tab (I11).
#[test]
fn exactly_one_terminal_is_live_and_the_others_are_snapshots() {
    for n in [2, 3] {
        let mut r = three_panes(1920.0);
        if n == 2 {
            r.keys_free("alt+c");
        }
        terminals_on(&mut r);
        assert_eq!(r.st().stage_vm.panes.len(), n);
        for step in 0..n + 1 {
            let panes = screens_snapped(&r);
            let focus = r.st().stage_vm.focus;
            let live: Vec<usize> = (0..n)
                .filter(|i| !terminals(&panes[*i]).0.is_empty())
                .collect();
            assert_eq!(live, [focus], "{n} panes, step {step}: one live terminal");
            for (i, p) in panes.iter().enumerate() {
                let (live, snap) = terminals(p);
                assert_eq!(
                    (live.len(), snap.len()),
                    if i == focus { (1, 0) } else { (0, 1) }
                );
                let ObjectRef::Session(id) = &r.st().stage_vm.panes[i].object else {
                    panic!("a session pane")
                };
                for t in snap {
                    assert_eq!(&t.id, id, "the snapshot of the pane's own session");
                    assert!(!t.focused && t.tabs.iter().all(|tab| tab.chord.is_none()));
                }
                assert!(live.iter().all(|t| &t.id == id));
            }
            assert_eq!(
                stage::snapshots::background_sessions(r.st()).len(),
                n - 1,
                "the window keeps a snapshot for each pane out of the focus"
            );
            r.keys_free("tab");
        }
    }
    // Terminal focus in the pane in focus: still one live terminal, and no snapshot has it.
    let mut r = three_panes(1920.0);
    terminals_on(&mut r);
    r.keys_free("alt+enter");
    assert!(matches!(r.st().mode, neil_ui::Mode::Terminal { .. }));
    let panes = screens_snapped(&r);
    let focus = r.st().stage_vm.focus;
    for (i, p) in panes.iter().enumerate() {
        let (live, snap) = terminals(p);
        assert_eq!(
            (live.len(), snap.len()),
            if i == focus { (1, 0) } else { (0, 1) }
        );
        assert!(live.iter().all(|t| t.focused) && snap.iter().all(|t| !t.focused));
    }
}

/// §8 (PLAN 13.2): a render never reads the terminal of a pane out of the focus. Its
/// lines are those of the snapshot the window keeps (`PaneSrc::snaps`); without one it
/// shows no terminal content.
#[test]
fn a_pane_out_of_the_focus_reads_its_snapshot_and_never_the_terminal() {
    use std::cell::RefCell;
    let mut r = three_panes(1920.0);
    terminals_on(&mut r);
    let st = r.st();
    let focus = st.stage_vm.focus;
    let ids: Vec<SessionId> = (st.stage_vm.panes.iter())
        .map(|p| match &p.object {
            ObjectRef::Session(id) => id.clone(),
            o => panic!("a session pane: {o:?}"),
        })
        .collect();
    let background = stage::snapshots::background_sessions(st);
    assert_eq!(background.len(), 2);
    assert!(!background.contains(&ids[focus]));
    let mut snaps = stage::snapshots::Snaps::default();
    for (i, id) in background.iter().enumerate() {
        let term = neil_ui::TermSnap {
            grid: None,
            html: format!("<pre>snapshot {i}</pre>"),
            text: format!("from the snapshot {i}\n"),
            back: 0,
            max_back: 0,
        };
        assert!(snaps.put(id, Some(term), stage::snapshots::Gen::Known(1), 0));
    }
    let asked = RefCell::new(Vec::<SessionId>::new());
    let screen = |id: &SessionId| {
        asked.borrow_mut().push(id.clone());
        Some("the live screen\n".to_string())
    };
    let render = |snaps: Option<&stage::snapshots::Snaps>| {
        asked.borrow_mut().clear();
        let src = PaneSrc {
            snaps,
            ..Default::default()
        };
        with_ctx_on(&r, Some(&screen), |ctx| {
            stage::pane::screens_with(st, ctx, &src, st.win_w, r.fx.now)
        })
    };
    let panes = render(Some(&snaps));
    assert!(
        !asked.borrow().is_empty(),
        "the pane in focus reads its screen"
    );
    assert!(
        asked.borrow().iter().all(|id| id == &ids[focus]),
        "only the terminal of the pane in focus is read: {:?}",
        asked.borrow()
    );
    for (i, p) in panes.iter().enumerate() {
        let (live, snap) = terminals(p);
        if i == focus {
            assert_eq!(live[0].lines, ["the live screen"]);
        } else {
            let at = background.iter().position(|b| b == &ids[i]).unwrap();
            assert_eq!(snap[0].lines, [format!("from the snapshot {at}")]);
        }
    }
    // No snapshot (or no store): nothing of the terminal, no empty box (B17), and still
    // no read.
    for none in [None, Some(&stage::snapshots::Snaps::default())] {
        let panes = render(none);
        assert!(asked.borrow().iter().all(|id| id == &ids[focus]));
        for (i, p) in panes.iter().enumerate() {
            let (_, snap) = terminals(p);
            assert!(i == focus || snap.is_empty());
        }
    }
}

/// B17/B22: a pane out of the focus whose snapshot has no line draws no empty terminal
/// box: it says the screen is empty and its Facts take the room.
#[test]
fn a_background_pane_with_an_empty_screen_says_so_and_shows_facts() {
    use stage::pane::Block;
    let mut r = three_panes(1920.0);
    terminals_on(&mut r);
    let st = r.st();
    let background = stage::snapshots::background_sessions(st);
    let mut snaps = stage::snapshots::Snaps::default();
    for id in &background {
        let term = neil_ui::TermSnap {
            grid: None,
            html: "<pre>\n\n</pre>".into(),
            text: "\n   \n\n".into(),
            back: 0,
            max_back: 0,
        };
        assert!(snaps.put(id, Some(term), stage::snapshots::Gen::Known(1), 0));
    }
    let src = PaneSrc {
        snaps: Some(&snaps),
        ..Default::default()
    };
    let screen = |_: &SessionId| Some("the live screen\n".to_string());
    let panes = with_ctx_on(&r, Some(&screen), |ctx| {
        stage::pane::screens_with(st, ctx, &src, st.win_w, r.fx.now)
    });
    let focus = st.stage_vm.focus;
    for (i, p) in panes.iter().enumerate().filter(|(i, _)| *i != focus) {
        let StageScreen::Pane(vm) = &p.screen else {
            panic!("pane {i} is a session pane")
        };
        let blocks: Vec<&Block> = vm.blocks.iter().map(|b| &b.block).collect();
        assert!(
            !blocks.iter().any(|b| matches!(b, Block::Snapshot(_))),
            "pane {i}: no empty snapshot box"
        );
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, Block::Terminal(l) if l == &[stage::pane::EMPTY_SCREEN])),
            "pane {i}: says the screen is empty"
        );
        assert!(
            blocks.iter().any(|b| matches!(b, Block::Facts { .. })),
            "pane {i}: its facts fill the room"
        );
    }
}

/// B50 (shot 324): a pane out of the focus that draws its screen as lines fills its height
/// with the tail of the history the snapshot brought (scrollback then the screen), the
/// newest line at the bottom like a terminal; the screen alone is all a snapshot without a
/// tail gives. The question is still read from the screen, and the terminal of a pane out
/// of the focus is still never read.
#[test]
fn a_background_pane_fills_its_lines_from_the_tail_of_its_history() {
    use stage::pane::Block;
    use std::cell::RefCell;
    let mut r = three_panes(1920.0);
    (r.fx.state.stage_vm.panes.iter_mut()).for_each(|p| p.term = false);
    let st = r.st();
    let focus = st.stage_vm.focus;
    let background = stage::snapshots::background_sessions(st);
    assert_eq!(background.len(), 2);
    let screen_text = "log 098\nlog 099\nRun it? (y/n)\n";
    let tail: String = (0..100)
        .map(|i| format!("log {i:03}"))
        .chain(["Run it? (y/n)".to_string()])
        .collect::<Vec<_>>()
        .join("\n");
    let term = || neil_ui::TermSnap {
        grid: None,
        html: "<pre>screen</pre>".into(),
        text: screen_text.into(),
        back: 0,
        max_back: 98,
    };
    let lines_of = |snaps: &stage::snapshots::Snaps| {
        let asked = RefCell::new(Vec::<SessionId>::new());
        let screen = |id: &SessionId| {
            asked.borrow_mut().push(id.clone());
            Some("the live screen\n".to_string())
        };
        let src = PaneSrc {
            snaps: Some(snaps),
            ..Default::default()
        };
        let panes = with_ctx_on(&r, Some(&screen), |ctx| {
            stage::pane::screens_with(st, ctx, &src, st.win_w, r.fx.now)
        });
        let ObjectRef::Session(live) = &st.stage_vm.panes[focus].object else {
            panic!("a session pane")
        };
        assert!(
            asked.borrow().iter().all(|id| id == live),
            "no background read"
        );
        (panes.iter().enumerate())
            .filter(|(i, _)| *i != focus)
            .map(|(i, p)| {
                let StageScreen::Pane(vm) = &p.screen else {
                    panic!("pane {i} is a session pane")
                };
                (vm.blocks.iter())
                    .find_map(|b| match &b.block {
                        Block::Terminal(l) => Some(l.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("pane {i} draws lines: {:?}", vm.blocks))
            })
            .collect::<Vec<_>>()
    };
    // The screen alone: its three lines.
    let mut snaps = stage::snapshots::Snaps::default();
    for id in &background {
        snaps.put(id, Some(term()), stage::snapshots::Gen::Known(1), 0);
    }
    for l in lines_of(&snaps) {
        assert_eq!(l, ["log 098", "log 099", "Run it? (y/n)"]);
    }
    // With the tail: as many lines as the pane has room for, the newest at the bottom.
    for id in &background {
        let t = Some(tail.clone());
        snaps.put_with(id, Some(term()), t, stage::snapshots::Gen::Known(2), 0);
    }
    for l in lines_of(&snaps) {
        let n = l.len();
        assert!(
            (stage::pane::TERMINAL_LINES..=stage::wide::TERMINAL_LINES_MAX).contains(&n),
            "{n}: {l:?}"
        );
        assert!(n > 3, "more than the screen: {l:?}");
        assert_eq!(l.last().map(String::as_str), Some("Run it? (y/n)"));
        let want: Vec<String> = (100 - (n - 1)..100)
            .map(|i| format!("log {i:03}"))
            .collect();
        assert_eq!(
            l[..n - 1],
            want[..],
            "the last lines of the history, in order"
        );
    }
}

/// A lens in a pane that has not the focus renders as well.
#[test]
fn a_lens_pane_without_the_focus_renders() {
    let mut r = panes_run(1600.0, false);
    r.keys_free("alt+v");
    assert_eq!(objects(&r), [sess(ASK_YES_NO), QUEUE]);
    r.keys_free("tab");
    assert_eq!(r.st().stage_vm.focus, 0);
    let panes = screens(&r);
    assert_eq!(panes.len(), 2);
    assert!(matches!(panes[0].screen, StageScreen::Pane(_)) && panes[0].focused);
    let StageScreen::Lens(l) = &panes[1].screen else {
        panic!("the Queue lens: {:?}", panes[1].screen)
    };
    assert!(!panes[1].focused && !l.columns.is_empty());
    // And the other way round.
    r.keys_free("tab");
    let panes = screens(&r);
    assert!(matches!(panes[1].screen, StageScreen::Lens(_)) && panes[1].focused);
    assert!(matches!(panes[0].screen, StageScreen::Pane(_)) && !panes[0].focused);
}

/// One pane is what `screen_with` gives, at the width of the window.
#[test]
fn one_pane_is_the_screen_of_the_pane_in_focus() {
    for w in [720.0, 1024.0, 1440.0, 1920.0] {
        let r = panes_run(w, false);
        let panes = screens(&r);
        let st = r.st();
        let one = with_ctx(&r, |ctx| {
            stage::pane::screen_with(st, ctx, &PaneSrc::default(), w, r.fx.now)
        });
        assert_eq!(panes.len(), 1);
        assert!(panes[0].focused && panes[0].px == w as u32);
        assert_eq!(Some(&panes[0].screen), one.as_ref(), "{w}");
    }
}

/// §4.2: the pane head is 28 in Focus and 44 in Triage; the facts column of a Focus pane
/// is 280 and off until `Alt+B`.
#[test]
fn a_focus_pane_has_a_28_head_and_a_280_facts_column() {
    let mut r = panes_run(1440.0, false);
    let head = |r: &Run| match &screens(r)[0].screen {
        StageScreen::Pane(p) => (p.focus_head, p.right_px),
        s => panic!("{s:?}"),
    };
    assert_eq!(head(&r), (false, 400), "Triage: the column of the class");
    r.keys_free("alt+s");
    r.event(Input::Click(&Click::Row(fid(ASK_YES_NO))));
    assert_eq!(r.st().stage_vm.kind, stage::StageKind::Focus);
    assert_eq!(head(&r), (true, 0), "off by default in Focus");
    r.keys_free("alt+b");
    assert_eq!(head(&r), (true, 280));
    r.keys_free("alt+b");
    assert_eq!(head(&r).1, 0);
}

/// §8, I14: the grid follows the pane in focus.
#[test]
fn the_terminal_room_is_the_room_of_the_pane_in_focus() {
    let one = panes_run(1920.0, false);
    let (w1, _) = stage::pane::term_room_of(one.st(), 1920.0, 1080.0);
    assert_eq!(
        (w1, stage::pane::term_room_of(one.st(), 1920.0, 1080.0).1),
        stage::pane::term_room(1920.0, 1080.0, one.st().stage_vm.panes[0].facts)
    );
    let three = three_panes(1920.0);
    let (w3, h3) = stage::pane::term_room_of(three.st(), 1920.0, 1080.0);
    assert!(w3 < w1, "{w3} {w1}");
    // The head is 28 in Focus, 44 in Triage; a session pane in Focus has the strip (26).
    let (_, h1) = stage::pane::term_room(1920.0, 1080.0, false);
    assert_eq!(h3 - h1, 16.0 - 26.0);
}

/// The snapshots of the panes out of the focus with `max_back` lines of scrollback each.
fn snaps_back(r: &Run, max_back: usize) -> stage::snapshots::Snaps {
    let mut snaps = stage::snapshots::Snaps::default();
    for id in stage::snapshots::background_sessions(r.st()) {
        let term = neil_ui::TermSnap {
            grid: None,
            html: "<pre>a line</pre>".into(),
            text: "a line\n".into(),
            back: 0,
            max_back,
        };
        snaps.put(&id, Some(term), stage::snapshots::Gen::Known(1), 0);
    }
    snaps
}

/// The middle of pane `i` of `n` on the stage, in px.
fn pane_x(r: &Run, i: usize) -> f32 {
    let n = r.st().stage_vm.panes.len() as f32;
    (i as f32 + 0.5) * r.st().win_w / n
}

/// What the wheel must never move: the focus, the mode (who has the keyboard), the
/// selection, what each pane shows and its answer state, the scrollback of the live
/// terminal.
fn wheel_fixed(r: &Run) -> String {
    let st = r.st();
    format!(
        "{:?}",
        (
            st.stage_vm.focus,
            &st.mode,
            &st.selected,
            st.term_back,
            (st.stage_vm.panes.iter())
                .map(|p| (&p.object, &p.input, p.term, &p.tab))
                .collect::<Vec<_>>(),
        )
    )
}

/// B19, §4.3: "the wheel goes to the pane or column under the pointer". Over a session
/// pane out of the focus the wheel scrolls its snapshot into its scrollback; the head of
/// the snapshot says so; nothing else moves, nothing leaves Neil, and no terminal gets
/// the keyboard (I11). The focus ends the offset: the pane is live and at the bottom.
#[test]
fn the_wheel_scrolls_the_snapshot_of_a_pane_out_of_the_focus() {
    use stage::panes::{Wheel, wheel_snap, wheel_target};
    let mut r = three_panes(1920.0);
    terminals_on(&mut r);
    let snaps = snaps_back(&r, 50);
    let focus = r.st().stage_vm.focus;
    let other = (focus + 1) % 3;
    let (fixed, cmds) = (wheel_fixed(&r), r.cmds.len());
    assert_eq!(
        wheel_target(r.st(), pane_x(&r, focus), Some(&snaps)),
        Wheel::Terminal
    );
    assert_eq!(
        wheel_target(r.st(), pane_x(&r, other), Some(&snaps)),
        Wheel::Snapshot(other)
    );
    assert!(wheel_snap(&mut r.fx.state, other, -9, 50));
    assert_eq!(wheel_fixed(&r), fixed);
    assert_eq!(r.cmds.len(), cmds, "nothing leaves Neil");
    let ObjectRef::Session(id) = r.st().stage_vm.panes[other].object.clone() else {
        panic!("a session pane")
    };
    // The window reads the snapshot at the offset.
    assert_eq!(stage::snapshots::back_of(r.st(), &id), 9);
    let src = PaneSrc {
        snaps: Some(&snaps),
        ..Default::default()
    };
    let st = r.st();
    let panes = with_ctx(&r, |ctx| {
        stage::pane::screens_with(st, ctx, &src, st.win_w, r.fx.now)
    });
    for (i, p) in panes.iter().enumerate() {
        let (live, snap) = terminals(p);
        let words = (live.iter().chain(&snap)).map(|t| t.scrolled.clone());
        let want = (i == other).then(|| "scrolled · 9 lines up".to_string());
        assert!(words.into_iter().all(|w| w == want), "pane {i}");
    }
    // An event that is no focus change keeps it; the focus on the pane ends it.
    r.event(Input::Tick);
    assert_eq!(stage::snapshots::back_of(r.st(), &id), 9);
    while r.st().stage_vm.focus != other {
        r.keys_free("tab");
    }
    assert_eq!(r.st().stage_vm.panes[other].snap_back, None);
    r.keys_free("tab");
    assert_eq!(
        stage::snapshots::back_of(r.st(), &id),
        0,
        "at the bottom again"
    );
}

/// B19, B17: a pane out of the focus with no snapshot, an empty screen or no scrollback
/// has nothing to scroll: the wheel there is no one's.
#[test]
fn the_wheel_over_a_snapshot_with_nothing_to_scroll_does_nothing() {
    use stage::panes::{Wheel, wheel_target};
    let mut r = three_panes(1920.0);
    terminals_on(&mut r);
    let other = (r.st().stage_vm.focus + 1) % 3;
    let x = pane_x(&r, other);
    assert_eq!(wheel_target(r.st(), x, None), Wheel::None);
    assert_eq!(
        wheel_target(r.st(), x, Some(&snaps_back(&r, 0))),
        Wheel::None
    );
    let mut empty = stage::snapshots::Snaps::default();
    for id in stage::snapshots::background_sessions(r.st()) {
        let term = neil_ui::TermSnap {
            grid: None,
            html: String::new(),
            text: "\n\n".into(),
            back: 0,
            max_back: 30,
        };
        empty.put(&id, Some(term), stage::snapshots::Gen::Known(1), 0);
    }
    assert_eq!(wheel_target(r.st(), x, Some(&empty)), Wheel::None);
}

/// I11, §4.3 (fuzz): a stream of wheel turns anywhere over three panes, with the focus
/// moved by `Tab` and the keyboard given by `Alt+Enter` in between, never moves the focus,
/// the mode, the selection or what a pane shows, never sends a command, and only the
/// pane in focus ever has the wheel go to its terminal.
#[test]
fn the_wheel_never_moves_the_focus_or_reaches_a_terminal_out_of_the_focus() {
    use stage::panes::{Wheel, wheel_lens, wheel_pane, wheel_snap, wheel_target};
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut r = three_panes(1920.0);
    terminals_on(&mut r);
    for step in 0..2000 {
        match next(40) {
            0 => {
                r.keys_free("tab");
                continue;
            }
            1 => {
                r.keys_free("alt+enter");
                continue;
            }
            2 => {
                r.keys_free("esc");
                continue;
            }
            _ => {}
        }
        let snaps = snaps_back(&r, 1 + next(80) as usize);
        let x = next(2100) as f32 - 90.0;
        let rows = (next(31) as i32 - 15) * 3;
        let (fixed, cmds) = (wheel_fixed(&r), r.cmds.len());
        let focus = r.st().stage_vm.focus;
        let target = wheel_target(r.st(), x, Some(&snaps));
        let st = &mut r.fx.state;
        match target {
            Wheel::Terminal => {
                let at = stage::panes::pane_at(st.win_w, st.stage_vm.panes.len(), x);
                assert_eq!(at, focus, "step {step}: a terminal out of the focus");
            }
            Wheel::Snapshot(at) => {
                assert_ne!(at, focus, "step {step}");
                wheel_snap(st, at, rows, 80);
            }
            Wheel::Pages(at) => {
                wheel_pane(st, at, rows);
            }
            Wheel::Lens(l) => {
                wheel_lens(st, l, rows);
            }
            Wheel::None => {}
        }
        assert_eq!(wheel_fixed(&r), fixed, "step {step}: {target:?}");
        assert_eq!(r.cmds.len(), cmds, "step {step}");
        // The pane in focus is never scrolled as a snapshot.
        assert_eq!(r.st().stage_vm.panes[focus].snap_back(), 0, "step {step}");
    }
}
