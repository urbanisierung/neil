//! Edge states (stage-spec §17 "Empty and error states"; PLAN task 16.5): one test for each
//! row of the table, rows 1 to 35 and 29a, in the order of the table. Each drives the stage
//! reducer or the view-models into the state of its row and asserts the words of the spec
//! (placeholders filled), the mode word and the style, and the key it names (the chip is
//! drawn; the key acts). A row that other files test deeper is still here, short, so the
//! table is covered in one place. `every_row_has_exactly_one_test` checks the file against
//! [`ROWS`].
//!
//! Readings of the words (the spec writes a sample, the app writes the same words with its
//! one age style, `6m`, and keeps the reason of a source in the warn card):
//! - rows 4 and 5: ages are `age_text` (`6m`), the Line's style, not "6 minutes" / "6 min";
//! - row 4: the first line holds no source text (the reason is in the card);
//! - row 11: Neil cannot read which key the other terminal got, so the card says
//!   "Answered elsewhere. Nothing was sent from here."
#![allow(dead_code)]
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_board::SessionView;
use neil_core::{
    Light, LightRank, SessionId,
    config::{Config, load_str},
    sync_status::Tone as SourceTone,
};
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, ReduceCtx, UiState,
    profiles::ProfileTag,
    stage::{
        self, Input,
        clear::{ClearState, ClearVm, ClearWhy},
        line::{self, Tone},
        pane::{Block, PaneSrc, PaneVm, StageScreen},
        queue,
        reach::SourceAsOf,
    },
};
use stage_fixture::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::Instant,
};

/// The rows of §17, in order. The last test checks that each has one test here.
const ROWS: &[&str] = &[
    "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "29a", "30",
    "31", "32", "33", "34", "35",
];

// ---------------------------------------------------------------------------------------
// The driver: the window's loop without the window
// ---------------------------------------------------------------------------------------

fn cfg() -> Config {
    static C: OnceLock<Config> = OnceLock::new();
    C.get_or_init(|| load_str(include_str!("../../../examples/neil.toml")).unwrap())
        .clone()
}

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

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    index: BTreeMap<SessionId, usize>,
    /// Hosted sessions whose terminal has no guard (gone or busy).
    guard_off: BTreeSet<SessionId>,
}

impl H {
    fn new(fx: Fixture) -> H {
        let index = (fx.views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        H {
            cfg: cfg(),
            now_ms: fx.now * 1000,
            index,
            fx,
            guard_off: BTreeSet::new(),
        }
    }

    /// Runs `f` with the reducer context of the fixture as it is now.
    fn with<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx, i64) -> R) -> R {
        let H {
            fx,
            cfg,
            now_ms,
            index,
            guard_off,
            ..
        } = self;
        let Fixture {
            views, meta, state, ..
        } = &mut *fx;
        let hosted = |id: &SessionId| index.get(id).filter(|i| !meta[**i].watched).copied();
        let guard = |id: &SessionId| {
            hosted(id)
                .filter(|_| !guard_off.contains(id))
                .map(|i| PtyGuard {
                    session_id: id.clone(),
                    pid: 9,
                    state: views[i].facts.state.clone(),
                    generation: 3,
                    fingerprint: None,
                    issued_at: Instant::now(),
                })
        };
        let has_decision = |id: &SessionId| {
            (index.get(id)).is_some_and(|i| meta[*i].ask.is_some() && meta[*i].ask_is_here())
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
        f(state, &ctx, *now_ms)
    }

    fn event(&mut self, ev: Input) -> Vec<Cmd> {
        self.with(|st, ctx, now| stage::event(st, ev, ctx, now))
    }

    /// Keys, one after the other; the commands they gave.
    fn press(&mut self, keys: &str) -> Vec<Cmd> {
        let mut out = vec![];
        for k in keys.split_whitespace() {
            let (c, typed) = chord(k);
            out.extend(self.event(Input::Key {
                chord: &c,
                typed: typed.as_deref(),
                repeat: false,
            }));
        }
        out
    }

    /// The clock moves `ms`, and the reducer ticks.
    fn advance(&mut self, ms: i64) {
        self.now_ms += ms;
        self.fx.state.stage_clock = self.now_ms / 1000;
        self.event(Input::Tick);
    }

    /// The stage takes its first item and the hold of §6.5 ends: keys act from here on.
    fn start(&mut self) {
        self.advance(0);
        self.advance(900);
    }

    /// What the stage body shows, at `width` px.
    fn screen(&mut self, width: f32) -> Option<StageScreen> {
        self.screen_with(&PaneSrc::default(), width)
    }

    fn screen_with(&mut self, src: &PaneSrc, width: f32) -> Option<StageScreen> {
        self.with(|st, ctx, _| stage::pane::screen_with(st, ctx, src, width, ctx.now))
    }

    fn pane(&mut self) -> PaneVm {
        match self.screen(1440.0) {
            Some(StageScreen::Pane(p)) => *p,
            other => panic!("a pane was expected: {other:?}"),
        }
    }

    fn clear(&mut self) -> ClearVm {
        match self.screen(1440.0) {
            Some(StageScreen::Clear(c)) => *c,
            other => panic!("the stage without an item was expected: {other:?}"),
        }
    }

    fn line(&mut self) -> line::LineVm {
        self.with(|st, _, _| line::line_of(st))
    }

    fn on_stage(&self) -> Option<SessionId> {
        match self.fx.state.stage_vm.pane().map(|p| &p.object) {
            Some(stage::ObjectRef::Session(id)) => Some(id.clone()),
            _ => None,
        }
    }

    /// The queue after a change of the views or the filters.
    fn refresh(&mut self) {
        let now = self.fx.now;
        queue::refresh(&mut self.fx.state, &self.fx.views, now);
    }

    fn idx(&self, i: usize) -> usize {
        self.index[&fid(i)]
    }
}

trait AskHere {
    fn ask_is_here(&self) -> bool;
}
impl AskHere for SessionMeta {
    fn ask_is_here(&self) -> bool {
        !self.watched
    }
}

// ---------------------------------------------------------------------------------------
// Fixtures: parts of F and F2
// ---------------------------------------------------------------------------------------

struct Pool {
    views: Vec<SessionView>,
    meta: Vec<SessionMeta>,
    prs: Vec<PrItem>,
    runs: Vec<RunItem>,
    config: Vec<ConfigItem>,
}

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

// Positions in F and F2: asks 0..40 by age (0 and 1 away, 2 the hosted yes / no, 5 and 9
// hosted numbered), opened 40..42, stuck 42..65, moving 65..273 (272 is watched in F2),
// review 273..573, quiet 573..
const ASK_AWAY: usize = 0;
const ASK_AWAY_2: usize = 1;
const ASK_YES_NO: usize = 2;
const ASK_NUMBERED: usize = 5;
const NUMBERED_2: usize = 9;
const OPENED: usize = 40;
const STUCK: usize = 42;
const MOVING: usize = 65;
const MOVING_LAST: usize = 272;
const REVIEW: usize = 273;
const QUIET: usize = 573;

fn fid(i: usize) -> SessionId {
    pool(false).views[i].facts.id.clone()
}

/// The sessions `pick` of F or F2 and the first `extras` pull requests, runs and config
/// items; the state is built as the fixtures build theirs (an ask has the attention hit).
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
    let ext = extras_of(p, extras);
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

fn extras_of(p: &Pool, e: (usize, usize, usize)) -> Vec<neil_ui::stage::queue::ExtItem> {
    stage_fixture::extras(&p.prs[..e.0], &p.runs[..e.1], &p.config[..e.2])
}

/// The three oldest hosted asks (yes / no, numbered, numbered).
fn hosted_asks() -> Fixture {
    part(false, &[ASK_YES_NO, ASK_NUMBERED, NUMBERED_2], (0, 0, 0))
}

/// Both sources were last checked this many seconds ago; `None`: never.
fn checked(fx: &mut Fixture, cloud: Option<i64>, github: Option<i64>) {
    fx.state.source_as_of = SourceAsOf {
        cloud: cloud.map(|a| NOW - a),
        github: github.map(|a| NOW - a),
    };
}

const FRESH: i64 = 12;
const OLD: i64 = 360;

/// A fleet that has no item: the moving, a review and a quiet session, both sources fresh.
fn quiet_fleet() -> Fixture {
    let mut fx = part(false, &[MOVING, REVIEW, QUIET], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    fx
}

fn caps(vm: &ClearVm) -> Vec<String> {
    vm.start.iter().map(|c| c.cap.clone()).collect()
}

// ---------------------------------------------------------------------------------------
// Stage, rows 1 to 8
// ---------------------------------------------------------------------------------------

/// Row 1: the queue is empty. "Nothing needs you." + the digest + what is moving now +
/// start chips; `Clear`; `Ctrl+K`.
#[test]
fn edge_01_queue_empty() {
    let mut h = H::new(quiet_fleet());
    h.refresh();
    let vm = h.clear();
    assert_eq!(
        (vm.state, vm.why.clone()),
        (ClearState::Clear, ClearWhy::Empty)
    );
    assert_eq!(vm.text, "Nothing needs you.");
    assert_eq!(vm.state.word(), "Clear");
    // What is moving now: the fleet by state. The digest has no record yet (a reading
    // of clear.rs): it is empty and not drawn.
    assert_eq!(vm.moving_rows.len(), 3, "{:?}", vm.moving_rows);
    assert!(vm.moving >= 1);
    assert_eq!(caps(&vm), ["Ctrl+K"]);
    assert_eq!(h.line().mode, "Clear");
    // No source text and no card: nothing hides, nothing is stale.
    assert_eq!(vm.card, None);
}

/// Row 2: a filter hides the whole queue. "Nothing in Work needs you." + the warn card
/// "14 items wait in Personal. The profile filter hides them. Oldest 1d."; `Filtered`;
/// `Shift+P` (the list of profiles) and `Ctrl+Shift+P` (every filter off).
#[test]
fn edge_02_profile_filter_hides_the_queue() {
    // Fourteen asks, all of the Personal profile; the filter is Work.
    let pick: Vec<usize> = (0..14).collect();
    let mut fx = part(true, &pick, (0, 0, 0));
    for v in &mut fx.views {
        v.profile = "personal".into();
    }
    checked(&mut fx, Some(FRESH), Some(FRESH));
    fx.state.profiles = vec![
        ProfileTag {
            name: "default".into(),
            label: "Work".into(),
        },
        ProfileTag {
            name: "personal".into(),
            label: "Personal".into(),
        },
    ];
    fx.state.stage.profile = Some("default".into());
    let mut h = H::new(fx);
    h.refresh();
    let q = h.fx.state.stage.queue.clone();
    assert!(
        q.items.is_empty() && q.hidden_profile == 14,
        "{:?}",
        q.hidden
    );
    let oldest = stage::age::age_text(q.hidden_profile_since.unwrap(), NOW);
    let vm = h.clear();
    assert_eq!(vm.state, ClearState::Filtered);
    assert_eq!(vm.text, "Nothing in Work needs you.");
    assert_eq!(
        vm.card.as_deref(),
        Some(
            format!("14 items wait in Personal. The profile filter hides them. Oldest {oldest}.")
                .as_str()
        )
    );
    assert_eq!(vm.keys, ["Shift+P", "Ctrl+Shift+P"]);
    assert_eq!(caps(&vm), ["Shift+P", "Ctrl+Shift+P"]);
    assert_eq!(h.line().mode, "Filtered");
    // `Shift+P` opens the list of profiles, with the filter in force as the current row.
    h.press("shift+p");
    assert_eq!(h.fx.state.stage_vm.layer, Some(stage::Layer::Profile));
    h.press("esc");
    // `Ctrl+Shift+P` puts every filter off: the 14 are in the queue again.
    let out = h.press("ctrl+shift+p");
    assert!(out.iter().any(|c| matches!(c, Cmd::Refresh)), "{out:?}");
    assert_eq!(h.fx.state.stage.profile, None);
    h.refresh();
    assert_eq!(h.fx.state.stage.queue.items.len(), 14);
}

/// Row 3: the `here` filter and only away items wait. "Nothing here needs you. 2 wait on
/// claude.ai."; `Filtered`; `Ctrl+Shift+P`.
#[test]
fn edge_03_here_filter_only_away_wait() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2, MOVING], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    fx.state.stage.here_only = true;
    let mut h = H::new(fx);
    h.refresh();
    let vm = h.clear();
    assert_eq!(vm.state, ClearState::Filtered);
    assert_eq!(vm.why, ClearWhy::HereFilter { away: 2 });
    assert_eq!(vm.text, "Nothing here needs you. 2 wait on claude.ai.");
    assert_eq!(vm.keys, ["Ctrl+Shift+P"]);
    assert_eq!(caps(&vm), ["Ctrl+Shift+P"]);
    assert_eq!(h.line().mode, "Filtered");
    h.press("ctrl+shift+p");
    assert!(!h.fx.state.stage.here_only);
    h.refresh();
    assert_eq!(h.fx.state.stage.queue.items.len(), 2);
}

fn failed(source: &str, why: &str) -> (String, SourceTone) {
    (format!("{source}: {why}"), SourceTone::Failed)
}

/// Row 4: all sources down. "Cannot check anything — {reason}. Shown: the last known
/// state, 6m old." (the reason in the warn card, see the module words); answer keys off;
/// `Stale`; `r` check now.
#[test]
fn edge_04_all_sources_down() {
    let mut fx = quiet_fleet();
    checked(&mut fx, Some(OLD), Some(OLD));
    fx.state.source_ages = vec![failed("cloud", "not signed in")];
    let mut h = H::new(fx);
    h.refresh();
    let vm = h.clear();
    assert_eq!(
        (vm.state, vm.why.clone()),
        (ClearState::Stale, ClearWhy::SourcesDown)
    );
    assert_eq!(
        vm.text,
        "Cannot check anything. Shown: the last known state, 6m old."
    );
    assert_eq!(vm.card.as_deref(), Some("not signed in"));
    assert!(vm.answer_keys_off);
    assert_eq!(vm.keys, ["r"]);
    assert_eq!(caps(&vm), ["r"]);
    assert_eq!(vm.state.word(), "Stale");
    assert_eq!(h.line().mode, "Stale");
    // `r` asks the cloud source for one check; `o` is no key here.
    assert!(h.press("o").is_empty());
    let out = h.press("r");
    assert!(matches!(out[..], [Cmd::CloudCheck]), "{out:?}");
}

/// Row 5: the cloud list is down, nothing else waits. "Nothing known needs you — but N
/// cloud sessions were not checked for 6m." + the warn card with the helper's reason and
/// the last-known counts; `Stale`; `o` open the fix, `r`.
#[test]
fn edge_05_cloud_list_down_nothing_else_waits() {
    let mut fx = part(true, &[MOVING, MOVING_LAST, QUIET], (0, 0, 0));
    checked(&mut fx, Some(OLD), Some(FRESH));
    fx.state.source_ages = vec![failed("cloud", "the helper is not installed")];
    let mut h = H::new(fx);
    h.refresh();
    let q = h.fx.state.stage.queue.clone();
    let (n, c) = (q.watched, q.all);
    assert!(n > 0);
    let vm = h.clear();
    assert_eq!(vm.state, ClearState::Stale);
    assert_eq!(vm.why, ClearWhy::CloudDown { watched: n });
    assert_eq!(
        vm.text,
        format!("Nothing known needs you — but {n} cloud sessions were not checked for 6m.")
    );
    assert_eq!(
        vm.card,
        Some(format!(
            "the helper is not installed Last known: {} moving, {} review, {} quiet.",
            c.moving, c.review, c.quiet
        ))
    );
    assert!(!vm.answer_keys_off);
    assert_eq!(vm.keys, ["o", "r"]);
    assert_eq!(caps(&vm), ["o", "r"]);
    assert_eq!(h.line().mode, "Stale");
    let out = h.press("o");
    assert!(matches!(out[..], [Cmd::OpenCloudGuide]), "{out:?}");
    let out = h.press("r");
    assert!(matches!(out[..], [Cmd::CloudCheck]), "{out:?}");
}

/// Row 6: the cloud list is down and cloud items waited when last checked. They stay in
/// the queue and the count; the head note `cloud state 6m old`; the Line has `stale: cloud
/// 6m` and `oldest ≥`; `Enter` and `r`.
#[test]
fn edge_06_stale_cloud_items_stay_in_the_queue() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2, MOVING], (0, 0, 0));
    checked(&mut fx, Some(OLD), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    assert_eq!(
        h.fx.state.stage.queue.items.len(),
        2,
        "they stay in the queue"
    );
    h.start();
    assert_eq!(h.on_stage(), Some(fid(ASK_AWAY)));
    let line = h.line();
    assert_eq!(line.total, 2, "and in the count");
    assert!(line.oldest.starts_with('≥'), "{:?}", line.oldest);
    let chip = line
        .chips
        .iter()
        .find(|c| c.text.starts_with("stale: cloud"));
    let chip = chip.expect("the stale chip");
    assert_eq!(
        (chip.text.as_str(), chip.tone),
        ("stale: cloud 6m", Tone::Warn)
    );
    let vm = h.pane();
    assert!(
        vm.head.notes.contains(&"cloud state 6m old".to_string()),
        "{:?}",
        vm.head.notes
    );
    assert!(
        vm.actions.chips.iter().any(|c| c.cap == "Enter"),
        "Enter opens it"
    );
    // `r` checks the cloud again.
    let out = h.press("r");
    assert!(matches!(out[..], [Cmd::CloudCheck]), "{out:?}");
}

/// Row 7: no sessions at all. "No sessions yet." + the setup checklist; `Clear`; `Ctrl+K`
/// and `Ctrl+,`.
#[test]
fn edge_07_no_sessions() {
    use neil_core::onboard::{
        State,
        status::{Checklist, Item, ItemState, Need, Page},
    };
    let mut fx = part(false, &[], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    fx.state.setup = Some(neil_ui::model::SetupInfo {
        state: State::default(),
        detected: Default::default(),
        dismissed: false,
        hidden: false,
        checklist: Some(Checklist {
            items: vec![Item {
                id: "agent.claude".into(),
                page: Page::Agents,
                need: Need::Required,
                state: ItemState::Missing,
                title: "agent.claude".into(),
                detail: String::new(),
                fix: None,
            }],
        }),
    });
    let mut h = H::new(fx);
    h.refresh();
    let vm = h.clear();
    assert_eq!(
        (vm.state, vm.why.clone()),
        (ClearState::Clear, ClearWhy::NoSessions)
    );
    assert_eq!(vm.text, "No sessions yet.");
    assert!(!vm.setup.is_empty(), "the setup checklist");
    assert_eq!(vm.keys, ["Ctrl+K", "Ctrl+,"]);
    assert_eq!(caps(&vm), ["Ctrl+K", "Ctrl+,"]);
    assert_eq!(h.line().mode, "Clear");
    // `Ctrl+K` opens the new-session dialog.
    h.press("ctrl+k");
    assert_eq!(
        h.fx.state.stage_vm.layer,
        Some(stage::Layer::Dialog(stage::Dialog::NewSession))
    );
}

// ---------------------------------------------------------------------------------------
// Triage, rows 8 to 22
// ---------------------------------------------------------------------------------------

/// The words of the blocks of the pane of a Neil item, run or config change.
fn other_text(vm: &PaneVm) -> String {
    let o = vm.other.as_ref().expect("the body of a Neil item");
    format!("{:?} {:?}", o.main, o.side)
}

/// Row 8: safe mode is a Neil item. "Config has a problem — Neil started in safe mode." +
/// the reason; the head `NEIL`; `o` opens the fix.
#[test]
fn edge_08_safe_mode_is_a_neil_item() {
    let mut fx = quiet_fleet();
    let problem = neil_core::Located {
        file: Some("/home/u/.config/neil/neil.toml".into()),
        line: Some(4),
        col: Some(1),
        err: neil_core::ConfigError::invalid("global.default_environment", "unknown environment"),
    };
    fx.state.safe_mode = Some(neil_ui::model::SafeMode::new(vec![problem]));
    assert!(neil_ui::stage::other_items::feed(&mut fx.state, NOW));
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    let vm = h.pane();
    assert_eq!(vm.head.boxed, Some("NEIL"));
    assert_eq!(vm.object, stage::ObjectRef::NeilItem("safe-mode".into()));
    let text = other_text(&vm);
    assert!(
        text.contains("Config has a problem — Neil started in safe mode."),
        "{text}"
    );
    assert!(text.contains("unknown environment"), "the reason: {text}");
    assert!(
        vm.actions
            .chips
            .iter()
            .any(|c| c.cap == "o" && c.action == "open_fix")
    );
    // No answer key is on: nothing here asks a question.
    assert!(vm.actions.chips.iter().all(|c| c.action != "answer_select"));
    let out = h.press("o");
    assert!(
        matches!(
            out[..],
            [Cmd::OpenSetupPage(neil_core::onboard::status::Page::Config)]
        ),
        "{out:?}"
    );
}

/// Row 9: two Neil items. The head says `1 of 2 Neil items`; the Line counts them first;
/// "75 others wait"; `NEIL` head; `o` and `Down`.
#[test]
fn edge_09_two_neil_items() {
    let mut fx = fixture_f();
    fx.state.stage.told.restart = Some(NOW - 600);
    fx.state.resumable = vec![("s-left".parse().unwrap(), "left".into())];
    // The two Neil items join the 75 items of F (the feed would replace its runs).
    let neil = neil_ui::stage::other_items::items(&fx.state, &[], NOW);
    assert_eq!(neil.len(), 2);
    fx.state.stage.extra.extend(neil);
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    let q = h.fx.state.stage.queue.clone();
    assert_eq!((q.counts.neil, q.counts.total), (2, 77));
    let vm = h.pane();
    assert_eq!(vm.head.position, "1 of 2 Neil items");
    assert_eq!(vm.head.boxed, Some("NEIL"));
    let text = other_text(&vm);
    assert!(text.contains("75 others wait"), "{text}");
    // The Line counts the Neil items first.
    let line = h.line();
    assert_eq!(line.kinds[0].kind, queue::ItemKind::Neil);
    assert_eq!(line.kinds[0].n, 2);
    assert!(vm.actions.chips.iter().any(|c| c.cap == "o"));
    assert!(
        vm.actions.chips.iter().any(|c| c.cap == "Down"),
        "{:?}",
        vm.actions.chips
    );
    // `Down` moves to the second.
    h.press("down");
    assert_eq!(h.pane().head.position, "2 of 2 Neil items");
}

/// Row 10: the only item was skipped. The head note "skipped once · nothing else waits, so
/// it is here again"; the Line says `1 ask`; no `Down next` chip; `Shift+Down` and the
/// answer keys.
#[test]
fn edge_10_the_only_item_was_skipped() {
    let mut fx = part(false, &[ASK_YES_NO], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    let caps_of = |vm: &PaneVm| {
        vm.actions
            .chips
            .iter()
            .map(|c| c.cap.clone())
            .collect::<Vec<_>>()
    };
    assert!(
        caps_of(&h.pane()).contains(&"Down".to_string()),
        "before the skip"
    );
    h.press("down");
    // The next ranking (a board read) puts it at the end of the queue; it is the only one.
    h.refresh();
    assert_eq!(h.on_stage(), Some(fid(ASK_YES_NO)), "it is here again");
    let vm = h.pane();
    assert!(
        vm.head
            .notes
            .contains(&"skipped once · nothing else waits, so it is here again".to_string()),
        "{:?}",
        vm.head.notes
    );
    assert_eq!(h.line().kinds[0].text(true), "1 ask");
    let caps = caps_of(&vm);
    assert!(
        !caps.contains(&"Down".to_string()),
        "no `Down next` chip: {caps:?}"
    );
    assert!(caps.contains(&"Shift+Down".to_string()), "{caps:?}");
    assert!(
        caps.contains(&"y n".to_string()),
        "the answer keys: {caps:?}"
    );
    // `Shift+Down` snoozes it; an answer key answers it.
    let out = h.press("y enter");
    assert!(
        out.iter().any(|c| matches!(c, Cmd::Answer { .. })),
        "{out:?}"
    );
}

/// Row 11: answered elsewhere. "Answered elsewhere. Nothing was sent from here." (the
/// module words); nothing moves until a key; `Down` and `t`.
#[test]
fn edge_11_answered_elsewhere() {
    let mut h = H::new(hosted_asks());
    h.start();
    assert_eq!(h.on_stage(), Some(fid(ASK_YES_NO)));
    h.press("y");
    // Someone answered in the session's own terminal: the screen asks nothing now.
    let i = h.idx(ASK_YES_NO);
    h.fx.meta[i].ask = None;
    let out = h.press("enter");
    assert!(out.is_empty(), "nothing was sent: {out:?}");
    let vm = h.pane();
    let Block::Decision(d) = &vm
        .blocks
        .iter()
        .find(|b| matches!(b.block, Block::Decision(_)))
        .unwrap()
        .block
    else {
        unreachable!()
    };
    assert_eq!(
        d.status_text,
        "Answered elsewhere. Nothing was sent from here."
    );
    assert!(d.options.is_empty(), "no answer key is left");
    // Nothing moves until a key: time and `Enter` leave it where it is.
    h.advance(60_000);
    h.press("enter");
    assert_eq!(h.on_stage(), Some(fid(ASK_YES_NO)));
    let caps: Vec<_> = h
        .pane()
        .actions
        .chips
        .iter()
        .map(|c| c.cap.clone())
        .collect();
    assert!(
        caps.contains(&"Down".to_string()) && caps.contains(&"t".to_string()),
        "{caps:?}"
    );
    h.press("down");
    assert_ne!(h.on_stage(), Some(fid(ASK_YES_NO)), "`Down` moves on");
}

/// The session at `pick` of the fixture moved on its own (someone answered on claude.ai):
/// the board read says it works, and the queue is built again.
fn moves_on(h: &mut H, pick: usize) {
    let i = h.idx(pick);
    h.fx.views[i].facts.state = "cloud_running".into();
    h.fx.views[i].facts.light = Light::Green;
    h.fx.views[i].last_change = NOW - 5;
    h.fx.meta[i].kind = SessionKind::Moving;
    h.fx.state.inbox_waits.remove(&fid(pick));
    h.fx.state.rail = std::sync::Arc::new(neil_ui::rail::facts(
        &h.fx.views,
        &h.fx.state.inbox_waits,
        &Default::default(),
        NOW,
    ));
    h.refresh();
}

/// Row 12: the ask on the stage was answered on claude.ai. The head note "Answered on
/// claude.ai · moving again"; `Down` goes on.
#[test]
fn edge_12_answered_on_claude_ai_while_on_stage() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2, MOVING], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    assert_eq!(h.on_stage(), Some(fid(ASK_AWAY)));
    assert!(h.pane().head.notes.is_empty(), "it still waits: no note");
    moves_on(&mut h, ASK_AWAY);
    h.advance(100);
    // The pane stays where the person is reading; it says what happened.
    assert_eq!(h.on_stage(), Some(fid(ASK_AWAY)));
    let vm = h.pane();
    assert!(
        vm.head
            .notes
            .contains(&"Answered on claude.ai · moving again".to_string()),
        "{:?}",
        vm.head.notes
    );
    // Nothing was sent from here, and `Down` goes on to the next item.
    assert!(
        vm.actions.chips.iter().any(|c| c.cap == "Down"),
        "{:?}",
        vm.actions.chips
    );
    let out = h.press("down");
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(h.on_stage(), Some(fid(ASK_AWAY_2)));
}

/// Row 13: not sent. "Not sent — the question on the screen changed while you answered.
/// Nothing was delivered. Select again." in red; the selection is cleared; no advance.
#[test]
fn edge_13_not_sent() {
    let mut h = H::new(hosted_asks());
    h.start();
    let id = fid(ASK_YES_NO);
    // The terminal has no guard at the press.
    h.guard_off.insert(id.clone());
    let out = h.press("y enter");
    assert!(out.is_empty(), "nothing was delivered: {out:?}");
    let vm = h.pane();
    let d = vm
        .blocks
        .iter()
        .find_map(|b| match &b.block {
            Block::Decision(d) => Some(d.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        d.status_text,
        "Not sent — the question on the screen changed while you answered. Nothing was \
         delivered. Select again."
    );
    assert_eq!(d.status, stage::Card::NotSent);
    assert!(d.status.red(), "red");
    assert!(
        d.options.iter().all(|o| !o.selected),
        "the selection is cleared"
    );
    h.advance(5000);
    assert_eq!(h.on_stage(), Some(id.clone()), "no advance");
    // Select again: it leaves.
    h.guard_off.clear();
    let out = h.press("n enter");
    assert!(
        out.iter().any(|c| matches!(c, Cmd::Answer { .. })),
        "{out:?}"
    );
}

/// Row 14: a long question and many options (§6.2). The question is cut at three lines
/// with the line that says so; nine options have keys `1` to `9` and `i` replies; more
/// than nine: the first nine are shown, and "3 more have no key. Name one in a reply."
/// Reading: a menu of more than nine options is not anchored (`neil-vt` `decision`: fail
/// closed), so no digit answers it and `i` is not a key of that pane; the nine shown keep
/// their numbers and no key, and `Alt+Enter` types into the session.
#[test]
fn edge_14_long_question_many_options() {
    let long = "Which palette should the dark mode charts use for the eight series? ".repeat(8);
    let build = |n: usize| {
        let mut fx = part(false, &[ASK_NUMBERED], (0, 0, 0));
        let a = fx.meta[0].ask.as_mut().unwrap();
        a.question = long.trim().to_string();
        a.options = AskOptions::Numbered((1..=n).map(|k| format!("Option number {k}")).collect());
        let mut h = H::new(fx);
        h.refresh();
        h.start();
        h
    };
    let card = |h: &mut H| {
        let vm = h.pane();
        let d = vm.blocks.iter().find_map(|b| match &b.block {
            Block::Decision(d) => Some(d.clone()),
            _ => None,
        });
        (
            d.unwrap(),
            vm.actions
                .chips
                .iter()
                .map(|c| c.cap.clone())
                .collect::<Vec<_>>(),
        )
    };
    // Nine options: every one has its key.
    let mut h = build(9);
    let (d, caps) = card(&mut h);
    assert!(d.question.len() <= 3, "{:?}", d.question);
    assert_eq!(
        d.question_cut.as_deref(),
        Some("Question cut at 3 lines. The full text is the end of the terminal.")
    );
    assert!(
        d.question.last().unwrap().ends_with(" …"),
        "{:?}",
        d.question
    );
    assert_eq!(d.options.iter().filter(|o| o.key.is_some()).count(), 9);
    assert_eq!(d.more, None);
    assert!(
        caps.contains(&"1–9".to_string()) && caps.contains(&"i".to_string()),
        "{caps:?}"
    );
    h.press("9");
    let (d, _) = card(&mut h);
    assert!(d.options[8].selected, "`9` selects option 9");
    h.press("esc i");
    assert!(h.pane().field.is_some(), "`i` opens the reply field");
    // Twelve: nine shown, three named.
    let mut h = build(12);
    let (d, _) = card(&mut h);
    assert_eq!(d.options.len(), 9);
    assert_eq!(
        d.more.as_deref(),
        Some("3 more have no key. Name one in a reply.")
    );
    // Not anchored: no digit answers it, and the pane is a hosted session's (`Alt+Enter`
    // types into it), so the reply the card names is not `i` here.
    let caps = card(&mut h).1;
    assert!(!caps.contains(&"1–9".to_string()), "{caps:?}");
    assert!(caps.contains(&"Alt+Enter".to_string()), "{caps:?}");
}

/// Row 15: a stray key. The lock card "Keys are off. You typed `r`. Nothing was sent."
/// (warn); `Esc` ends it.
#[test]
fn edge_15_stray_key_locks_the_pane() {
    let mut h = H::new(hosted_asks());
    h.start();
    let out = h.press("r");
    assert!(out.is_empty(), "{out:?}");
    let vm = h.pane();
    let lock = vm.lock.clone().expect("the lock card");
    assert_eq!(lock.text, "Keys are off. You typed `r`. Nothing was sent.");
    // Exactly three caps, `Esc` first.
    let caps: Vec<_> = vm.actions.chips.iter().map(|c| c.cap.clone()).collect();
    assert_eq!(caps.first().map(String::as_str), Some("Esc"), "{caps:?}");
    // An answer key does nothing while locked.
    assert!(h.press("y enter").is_empty());
    h.press("esc");
    assert!(h.pane().lock.is_none(), "`Esc` unlocks");
}

/// A pull request pane of acme/api#301 on a fixture: the board has it ready, not mine, at
/// the head `was`.
fn pr_pane(was: &str) -> H {
    use neil_ui::views::prs::{Data, RepoPolicy, Watched};
    let mut fx = quiet_fleet();
    fx.state.hub.data.prs = Data {
        watched: vec![Watched {
            repo: "acme/api".into(),
            number: 301,
            title: "pr 301".into(),
            author: "alice".into(),
            mine: false,
            ready: true,
            reasons: vec![],
            head_sha: was.into(),
            url: String::new(),
            label: "team".into(),
        }],
        policies: vec![RepoPolicy {
            repo: "acme/api".into(),
            approve_allowed: true,
            auto_merge_allowed: true,
        }],
        now: 100,
        ..Default::default()
    };
    let mut h = H::new(fx);
    let pane = stage::Pane::new(
        stage::ObjectRef::Pr("acme/api#301".into()),
        stage::StageKind::Triage,
    );
    h.fx.state.stage_vm.panes = vec![pane];
    h.fx.state.stage_vm.focus = 0;
    h
}

/// Row 16: approve refused. "Not approved. GitHub refused: the head moved. It was 77b0d13
/// when you confirmed. It is 9c1e4aa now. Nothing changed on GitHub." in a warn card; `d`,
/// `o` and `Shift+A` (again, at the head now).
#[test]
fn edge_16_approve_refused() {
    let was = format!("77b0d13{}", "0".repeat(33));
    let now = format!("9c1e4aa{}", "0".repeat(33));
    let mut h = pr_pane(&was);
    // `Shift+A` opens the confirm at the head shown; `Ctrl+Enter` sends it.
    h.press("shift+a");
    let out = h.press("ctrl+enter");
    assert!(
        matches!(&out[..], [Cmd::ApprovePrs(items, _)] if items[0].head == was),
        "{out:?}"
    );
    // The head moved; the writer refused. The card says so.
    h.fx.state.hub.data.prs.watched[0].head_sha = now.clone();
    stage::pr_pane::approve_refused_moved(&mut h.fx.state, "acme/api#301", &was, &now);
    let vm = h.pane();
    let r = vm
        .pr
        .expect("the pull request pane")
        .refused
        .expect("the refused card");
    assert_eq!(
        format!("{}. {} {}", r.head, r.reason, r.note),
        "Not approved. GitHub refused: the head moved. It was 77b0d13 when you confirmed. \
         It is 9c1e4aa now. Nothing changed on GitHub."
    );
    let caps: Vec<_> = vm.actions.chips.iter().map(|c| c.cap.clone()).collect();
    for k in ["d", "o", "Shift+A"] {
        assert!(caps.contains(&k.to_string()), "{k} in {caps:?}");
    }
    // `Shift+A` again confirms at the head now.
    h.press("shift+a");
    let out = h.press("ctrl+enter");
    assert!(
        matches!(&out[..], [Cmd::ApprovePrs(items, _)] if items[0].head == now),
        "{out:?}"
    );
    // The gate's own refusal keeps its words: nothing was sent.
    let mut h = pr_pane(&was);
    h.fx.state.hub.data.prs.watched[0].ready = false;
    h.fx.state.hub.data.prs.watched[0].reasons = vec!["behind base".into()];
    h.press("shift+a");
    let r = h.pane().pr.unwrap().refused.unwrap();
    assert_eq!(
        (r.head.as_str(), r.note.as_str()),
        ("Not approved", "Nothing was sent.")
    );
}

/// The keys that act now on the pane in focus: the rows of the `.` list (§12.3), as text.
fn keys_now(h: &mut H) -> Vec<String> {
    h.with(|st, ctx, _| stage::dot_rows(st, ctx))
        .iter()
        .map(|r| stage::keys::chord_text(&r.chord))
        .collect()
}

/// The pane in focus is the session `pick` (a lens row, a hand-off, a queue item).
fn show(h: &mut H, pick: usize) {
    let pane = stage::Pane::new(
        stage::ObjectRef::Session(fid(pick)),
        stage::StageKind::Triage,
    );
    h.fx.state.stage_vm.panes = vec![pane];
    h.fx.state.stage_vm.focus = 0;
}

fn block<'a, T>(vm: &'a PaneVm, f: impl Fn(&'a Block) -> Option<T>) -> Option<T> {
    vm.blocks.iter().find_map(|b| f(&b.block))
}

/// Row 17: a detail failed to load. "Could not load {what} — {reason}. Shown: last known."
/// On a pull request `r` is not a key (it would lock), the load retries at the next poll and
/// `Down` moves on.
#[test]
fn edge_17_detail_failed_to_load() {
    let head = "a".repeat(40);
    let mut h = pr_pane(&head);
    let id = "acme/api#301";
    let now = h.fx.state.hub.data.prs.now;
    let mut d = stage::pr_pane::demo_detail("acme/api", 301);
    d.head_sha = head;
    h.fx.state.stage_vm.pr.finish(id, Ok(d), now);
    h.fx.state
        .stage_vm
        .pr
        .finish(id, Err("GitHub answered 502".into()), now + 60);
    let vm = h.pane();
    let main = vm.pr.expect("the pull request pane").main;
    let stage::pr_pane::PrMain::Evidence { note, .. } = main else {
        panic!("the last known evidence is shown: {main:?}");
    };
    assert_eq!(
        note.as_deref(),
        Some("Could not load the pull request — GitHub answered 502. Shown: last known.")
    );
    // Nothing known yet: the state line says it is read again, and `Down` moves on.
    let mut h = pr_pane(&"a".repeat(40));
    h.fx.state
        .stage_vm
        .pr
        .finish(id, Err("timeout".into()), now);
    let main = h.pane().pr.unwrap().main;
    assert!(
        matches!(&main, stage::pr_pane::PrMain::State { text, warn: true }
            if text.starts_with("Could not load the pull request — timeout.")
                && text.ends_with("Down moves on.")),
        "{main:?}"
    );
    // `r` is a stray key on a pull request: it locks, and nothing is retried by it.
    let out = h.press("r");
    assert!(out.is_empty(), "{out:?}");
    assert!(h.pane().lock.is_some(), "`r` locks the pane");
    // A block of a lens peek says it in the same words.
    assert_eq!(
        stage::peek::warn_line("checks", "timeout"),
        "Could not load checks — timeout"
    );
}

/// Row 18: a watched ask whose question text is unknown. The away card says "It waits for
/// you. Neil could not read what it asks." and the reason; `Enter` opens it on claude.ai.
#[test]
fn edge_18_watched_ask_question_unknown() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    assert_eq!(h.on_stage(), Some(fid(ASK_AWAY)));
    // The window has not loaded the session's record: no question is known.
    let vm = h.pane();
    let card = block(&vm, |b| match b {
        Block::Away(a) => Some(a.clone()),
        _ => None,
    })
    .expect("the away card");
    assert_eq!(
        card.title,
        "It waits for you. Neil could not read what it asks."
    );
    assert!(
        card.note.contains("The question is on claude.ai."),
        "{}",
        card.note
    );
    assert_eq!(card.open.cap, "Enter");
    let out = h.press("enter");
    assert!(
        out.iter().any(|c| matches!(c, Cmd::OpenClaude { .. })),
        "{out:?}"
    );
}

/// Row 19: opened and still waiting. The head note `opened 10m ago · still waits`; the
/// Set aside block has a row for the other opened ask; `Enter`.
#[test]
fn edge_19_opened_and_still_waiting() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2, MOVING], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    // The first came back 10 min after the open and still waits; the second was opened now.
    fx.state.stage.returned.insert(fid(ASK_AWAY), NOW - 600);
    fx.state.stage.opened.insert(fid(ASK_AWAY_2), NOW - 100);
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    assert_eq!(h.on_stage(), Some(fid(ASK_AWAY)));
    let vm = h.pane();
    assert!(
        vm.head
            .notes
            .contains(&"opened 10m ago · still waits".to_string()),
        "{:?}",
        vm.head.notes
    );
    let aside = block(&vm, |b| match b {
        Block::Aside(a) => Some(a.clone()),
        _ => None,
    })
    .expect("the Set aside block");
    assert_eq!(aside.len(), 1);
    assert!(
        aside[0].said.starts_with("still waits · checked "),
        "{}",
        aside[0].said
    );
    assert!(!aside[0].moving);
    assert!(vm.actions.chips.iter().any(|c| c.cap == "Enter"));
}

/// The session `pick` has no claude.ai link and one pull request (GitHub only).
fn github_only(h: &mut H, pick: usize, pr: bool) {
    let i = h.idx(pick);
    let v = &mut h.fx.views[i];
    v.cloud_session_id = None;
    v.facts.state = "cloud_quiet".into();
    v.facts.light = Light::Blue;
    v.prs = if pr {
        vec![neil_board::PrView {
            repo: "acme/api".into(),
            number: 482,
            light: Light::Unknown,
            stage: "draft".into(),
        }]
    } else {
        vec![]
    };
    h.refresh();
}

/// Row 20: a session with no claude.ai link. The card "Neil found this session on GitHub
/// only. It has no claude.ai link."; `Shift+O` when a pull request exists, no `Enter`.
#[test]
fn edge_20_session_with_no_claude_ai_link() {
    let mut fx = part(true, &[ASK_AWAY, MOVING], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    github_only(&mut h, ASK_AWAY, true);
    show(&mut h, ASK_AWAY);
    let vm = h.pane();
    let card = block(&vm, |b| match b {
        Block::NoLink(c) => Some(c.clone()),
        _ => None,
    })
    .expect("the no-link card");
    assert_eq!(
        card.title,
        "Neil found this session on GitHub only. It has no claude.ai link."
    );
    assert_eq!(card.pr.as_ref().map(|c| c.cap.as_str()), Some("Shift+O"));
    assert!(vm.head.github_only);
    let keys = keys_now(&mut h);
    assert!(keys.contains(&"shift+o".to_string()), "{keys:?}");
    assert!(
        !keys.contains(&"enter".to_string()),
        "no page to open: {keys:?}"
    );
    // Without a pull request there is no `Shift+O`.
    github_only(&mut h, ASK_AWAY, false);
    let vm = h.pane();
    let card = block(&vm, |b| match b {
        Block::NoLink(c) => Some(c.clone()),
        _ => None,
    })
    .unwrap();
    assert_eq!(card.pr, None);
    assert!(!keys_now(&mut h).contains(&"shift+o".to_string()));
}

/// Row 21: a watched session with no pull request yet. "No pull request yet. Neil looks
/// again at {time}." (the last good GitHub check plus one poll); no `Shift+O`; `r`.
#[test]
fn edge_21_watched_no_pull_request_yet() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(41));
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    assert!(h.fx.state.stage_vm.pane().is_some());
    let vm = h.pane();
    let line = block(&vm, |b| match b {
        Block::NoPr(t) => Some(t.clone()),
        _ => None,
    })
    .expect("the line");
    let off = h.cfg.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60;
    let at = neil_ui::views::ledger::limits::clock(NOW - 41 + line::POLL_SECS, off);
    assert_eq!(
        line,
        format!("No pull request yet. Neil looks again at {at}.")
    );
    let keys = keys_now(&mut h);
    assert!(!keys.contains(&"shift+o".to_string()), "{keys:?}");
    assert!(keys.contains(&"r".to_string()), "{keys:?}");
    // With a pull request the line is gone.
    let i = h.idx(ASK_AWAY);
    h.fx.views[i].prs = vec![neil_board::PrView {
        repo: "acme/api".into(),
        number: 482,
        light: Light::Unknown,
        stage: "open".into(),
    }];
    assert!(block(&h.pane(), |b| matches!(b, Block::NoPr(_)).then_some(())).is_none());
}

/// Row 22: attach refused. The notice "Not attached — {reason}. Nothing changed."; the key is
/// absent for that login from then on.
#[test]
fn edge_22_attach_refused() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let profile = String::from("work");
    fx.views[0].profile = profile.clone();
    fx.views[0].facts.status = "stopped".into();
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    let offered = |h: &mut H| keys_now(h).contains(&"shift+d".to_string());
    assert!(offered(&mut h), "offered at first");
    h.press("shift+d");
    let out = h.press("ctrl+enter");
    // claude refuses `--cloud <id>` without `-p`: the message field opens, nothing runs yet.
    assert!(out.is_empty(), "{out:?}");
    assert!(
        matches!(&h.fx.state.stage_vm.text, Some(t) if matches!(t.what, neil_ui::stage::text_field::TextUse::CloudSend(_))),
        "{:?}",
        h.fx.state.stage_vm.text
    );
    assert!(
        h.fx.state.stage_vm.notice.is_none(),
        "nothing is said before claude refuses"
    );
    // The board read says the login cannot attach; the clock ticks.
    h.fx.state.attach_unavailable = vec![profile];
    h.advance(10_000);
    let n = h.fx.state.stage_vm.notice.clone().expect("the notice");
    let text = n.text(&|_| String::new());
    assert!(
        text.starts_with("Not attached — ") && text.ends_with(". Nothing changed."),
        "{text}"
    );
    assert!(!offered(&mut h), "the key is absent for that login");
}

// ---------------------------------------------------------------------------------------
// Pane and strip, rows 23 to 27
// ---------------------------------------------------------------------------------------

fn event_of(id: &SessionId, kind: &str, at: i64, data: serde_json::Value) -> neil_core::Event {
    neil_core::Event {
        id: 1,
        session_id: id.clone(),
        ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
        kind: kind.into(),
        data,
    }
}

/// Row 23: a session ended (§9.3 "Ended session", the peek of the pane in the Sessions
/// lens). "Ended ok after 41 min." (or "Ended with exit 1.") + next steps; `f` on a hosted
/// one.
#[test]
fn edge_23_session_ended() {
    use neil_ui::stage::{
        LensId, ObjectRef,
        lens::{self, PeekSrc, RowId},
        peek::PeekKind,
    };
    let mut fx = part(false, &[MOVING, ASK_YES_NO], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.press("alt+s j k");
    let i = h.idx(MOVING);
    h.fx.views[i].facts.status = "exited".into();
    let id = fid(MOVING);
    {
        let (_, ls) =
            h.fx.state
                .stage_vm
                .lenses
                .iter_mut()
                .find(|(l, _)| *l == LensId::Sessions)
                .expect("the lens was used");
        ls.selected = Some(RowId::Object(ObjectRef::Session(id.clone())));
    }
    lens::refresh(&mut h.fx.state);
    let peek = |h: &mut H, code: i64| {
        let mut detail = neil_ui::SessionDetail {
            events: vec![
                event_of(&id, "session.spawned", NOW - 7800, serde_json::json!({})),
                event_of(
                    &id,
                    "session.exited",
                    NOW - 7800 + 41 * 60,
                    serde_json::json!({"code": code}),
                ),
            ],
            now: NOW,
            ..Default::default()
        };
        detail.prs = vec![];
        let lists = neil_ui::brief::Lists::default();
        let src = PeekSrc {
            detail: Some(&detail),
            lists: Some(&lists),
            checks_error: None,
        };
        let vm =
            h.with(|st, ctx, _| lens::lens_vm_with(st, LensId::Sessions, ctx, NOW, false, &src));
        vm.peek.expect("a peek")
    };
    let p = peek(&mut h, 0);
    assert_eq!(p.kind, PeekKind::Ended);
    assert_eq!(p.verdict, "Ended ok after 41 min.");
    assert!(p.state.starts_with("ended · "), "{}", p.state);
    assert!(!p.next_steps.is_empty(), "next steps");
    assert!(
        p.next_steps.iter().any(|(k, _)| k == "f"),
        "`f` follows up: {:?}",
        p.next_steps
    );
    assert_eq!(peek(&mut h, 1).verdict, "Ended with exit 1.");
}

/// A hosted session in Focus with its terminal in the keys, and the yes / no ask that
/// arrives behind it (the strip names it).
fn strip_stage() -> H {
    let mut fx = part(false, &[MOVING, ASK_YES_NO], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    // The ask does not ask yet: it works as the moving session does.
    let working = fx.views[0].facts.clone();
    let v = &mut fx.views[1];
    v.facts.state = working.state;
    v.facts.light = working.light;
    v.attention.clear();
    fx.state.inbox_waits.remove(&fid(ASK_YES_NO));
    let mut h = H::new(fx);
    board_read(&mut h);
    h.press("alt+g");
    let vm = &mut h.fx.state.stage_vm;
    vm.kind = stage::StageKind::Focus;
    vm.panes = vec![stage::Pane::new(
        stage::ObjectRef::Session(fid(MOVING)),
        stage::StageKind::Focus,
    )];
    vm.back.clear();
    h.press("alt+enter");
    assert!(
        matches!(&h.fx.state.mode, neil_ui::Mode::Terminal { id } if *id == fid(MOVING)),
        "Alt+Enter gives the terminal the keys"
    );
    h
}

/// A board read: the rail and the queue from the views, at the clock of the driver.
fn board_read(h: &mut H) {
    let now = h.now_ms / 1000;
    let st = &mut h.fx.state;
    st.rail = std::sync::Arc::new(neil_ui::rail::facts(
        &h.fx.views,
        &st.inbox_waits,
        &Default::default(),
        now,
    ));
    st.stage_clock = now;
    queue::refresh(st, &h.fx.views, now);
}

/// The ask of the strip fleet arrives: it asks, as the fixture made it.
fn the_ask_arrives(h: &mut H) {
    let i = h.idx(ASK_YES_NO);
    let asking = pool(false).views[ASK_YES_NO].clone();
    let mut v = asking;
    v.attention = vec![neil_rules::AttentionHit {
        name: "needs_me".into(),
        priority: 100,
        notify: vec![],
    }];
    h.fx.views[i] = v;
    h.fx.state.inbox_waits.insert(fid(ASK_YES_NO), NOW - 5);
    board_read(h);
    h.advance(0);
}

fn strip(h: &mut H) -> stage::strip::StripVm {
    h.pane().strip.expect("the strip")
}

/// Row 24: a terminal ended. §8.1 "This terminal ended. What you see is its last screen. It
/// takes no keys." over the last screen; mode `Focus`; `Alt+T` opens a new shell.
#[test]
fn edge_24_terminal_ended() {
    let mut h = H::new(part(false, &[ASK_YES_NO], (0, 0, 0)));
    h.refresh();
    h.start();
    let id = fid(ASK_YES_NO);
    let v = h.fx.views[0].clone();
    neil_ui::shells::open(&mut h.fx.state, &v, String::new());
    h.fx.state.mode = neil_ui::Mode::Normal;
    let n = h.fx.state.shells.active(&id).expect("a shell tab");
    h.fx.state.shells.get_mut(&id, n).unwrap().ended = true;
    let vm = &mut h.fx.state.stage_vm;
    vm.kind = stage::StageKind::Focus;
    vm.panes = vec![stage::Pane::new(
        stage::ObjectRef::Session(id.clone()),
        stage::StageKind::Focus,
    )];
    let vm = h.pane();
    let live = block(&vm, |b| match b {
        Block::Live(t) => Some(t.clone()),
        _ => None,
    })
    .expect("the terminal");
    assert_eq!(
        live.ended.as_deref(),
        Some("This terminal ended. What you see is its last screen. It takes no keys.")
    );
    // It takes no keys: `Alt+Enter` does not give it the keyboard.
    h.press("alt+enter");
    assert!(!matches!(h.fx.state.mode, neil_ui::Mode::Terminal { .. }));
    assert_eq!(line_mode(&mut h), "Focus");
    // `Alt+T` opens a new shell.
    let out = h.press("alt+t");
    assert!(out.iter().any(|c| matches!(c, Cmd::Local(_))), "{out:?}");
}

fn line_mode(h: &mut H) -> String {
    h.line().mode
}

/// Row 25: no related object. No `Shift+O`; the `.` list ends with "No pull request yet"
/// (the dim line, §2.1).
#[test]
fn edge_25_no_related_object() {
    let mut h = H::new(hosted_asks());
    h.start();
    let keys = keys_now(&mut h);
    assert!(!keys.contains(&"shift+o".to_string()), "{keys:?}");
    assert!(!h.pane().actions.chips.iter().any(|c| c.cap == "Shift+O"));
    h.press(".");
    assert_eq!(
        h.with(|st, ctx, _| stage::dot_note(st, ctx)).as_deref(),
        Some("No pull request yet")
    );
    let dot = h.pane().dot.expect("the list is open");
    assert_eq!(dot.note.as_deref(), Some("No pull request yet"));
    assert!(!dot.rows.iter().any(|r| r.chip.cap == "Shift+O"));
}

/// Row 26: not sent from a visit. After `Esc` the strip says `not sent · {title} · the
/// question changed · nothing was delivered`, red, with `Ctrl+Shift+L look`.
#[test]
fn edge_26_not_sent_from_a_visit() {
    let mut h = strip_stage();
    the_ask_arrives(&mut h);
    h.press("ctrl+shift+l");
    assert!(h.fx.state.stage_vm.visit().is_some(), "the visit is open");
    h.guard_off.insert(fid(ASK_YES_NO));
    let out = h.press("y enter");
    assert!(out.is_empty(), "{out:?}");
    h.press("esc");
    let s = strip(&mut h);
    let title = h.fx.views[h.idx(ASK_YES_NO)].title.clone();
    assert_eq!(s.tone, stage::strip::StripTone::Ask, "red");
    assert_eq!(
        s.text,
        format!("not sent · {title} · the question changed · nothing was delivered")
    );
    let caps: Vec<_> = s
        .chips
        .iter()
        .map(|c| (c.cap.clone(), c.label.clone()))
        .collect();
    assert_eq!(caps, [("Ctrl+Shift+L".to_string(), "look".to_string())]);
}

/// Row 27: `Ctrl+Enter` in a terminal. The strip says `not sent  Ctrl+Enter is Neil's commit
/// key · you are in a terminal` (warn) until the next key; `Ctrl+Shift+T` leaves.
#[test]
fn edge_27_ctrl_enter_in_a_terminal() {
    let mut h = strip_stage();
    let out = h.press("ctrl+enter");
    assert!(out.is_empty(), "nothing leaves: {out:?}");
    let s = strip(&mut h);
    assert_eq!(s.tone, stage::strip::StripTone::Warn);
    assert_eq!(
        s.text,
        "not sent  Ctrl+Enter is Neil's commit key · you are in a terminal"
    );
    let caps: Vec<_> = s.chips.iter().map(|c| c.cap.clone()).collect();
    assert_eq!(caps, ["Ctrl+Shift+T"]);
    // `Ctrl+Shift+T` gives the keys back to Neil.
    h.press("ctrl+shift+t");
    assert!(!matches!(h.fx.state.mode, neil_ui::Mode::Terminal { .. }));
}

// ---------------------------------------------------------------------------------------
// Lens, menu, feed, workflows, settings: rows 28 to 35
// ---------------------------------------------------------------------------------------

fn lens_vm(h: &mut H, l: stage::LensId) -> stage::lens::LensVm {
    h.with(|st, ctx, _| stage::lens::lens_vm(st, l, ctx, NOW, false))
}

/// The filter of the lens in focus: `/`, the text, `Down` to the list.
fn filter(h: &mut H, text: &str) {
    h.press("/");
    for c in text.chars() {
        match c {
            ' ' => h.press("space"),
            c => h.press(&c.to_string()),
        };
    }
    h.press("down");
}

/// Row 28: a lens with no rows. "{Lens} is empty." + what fills it; the key is the lens's
/// own (`Ctrl+K` starts a session in Sessions).
#[test]
fn edge_28_lens_with_no_rows() {
    use stage::LensId::*;
    let mut fx = part(false, &[], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    for (key, lens, title) in [
        ("alt+s", Sessions, "Sessions"),
        ("alt+r", PullRequests, "Pull requests"),
        ("alt+o", Workflows, "Workflows"),
        ("alt+f", Feed, "Feed"),
        ("alt+l", Ledger, "Ledger"),
        ("alt+d", Diary, "Diary"),
    ] {
        h.press(key);
        let vm = lens_vm(&mut h, lens);
        let head = format!("{title} is empty. ");
        assert!(vm.empty.starts_with(&head), "{lens:?}: {:?}", vm.empty);
        let fills = &vm.empty[head.len()..];
        assert!(
            fills.len() > 8 && fills.ends_with('.'),
            "{lens:?} says what fills it: {fills:?}"
        );
    }
    // The Sessions lens: `Ctrl+K` starts one.
    h.press("alt+s ctrl+k");
    assert_eq!(
        h.fx.state.stage_vm.layer,
        Some(stage::Layer::Dialog(stage::Dialog::NewSession))
    );
}

/// Row 29: the filter of a lens matches nothing. "No match for “{text}” in 2,000
/// sessions."; the field keeps the text; `Esc` clears it; `,` finds anything.
#[test]
fn edge_29_filter_matches_nothing() {
    let mut h = H::new(fixture_f());
    h.press("alt+s");
    filter(&mut h, "zzzq");
    let vm = lens_vm(&mut h, stage::LensId::Sessions);
    assert_eq!(vm.empty, "No match for “zzzq” in 2,000 sessions.");
    assert_eq!(vm.head.field.value, "zzzq", "the field keeps the text");
    assert!(vm.columns.iter().all(|c| c.is_empty()));
    // `,` opens the menu to find anything.
    h.press(",");
    assert_eq!(h.fx.state.stage_vm.layer, Some(stage::Layer::Menu));
    h.press("esc");
    // `Esc` clears the filter: the rows are back.
    h.press("esc");
    let vm = lens_vm(&mut h, stage::LensId::Sessions);
    assert_eq!(vm.head.field.value, "");
    assert!(
        vm.empty.is_empty() && !vm.columns[0].is_empty(),
        "{:?}",
        vm.empty
    );
}

/// Row 29a: the Sessions lens when nothing needs the person. Needs you is one dim line,
/// "Nothing needs you."; the groups start under it.
#[test]
fn edge_29a_nothing_needs_you_in_sessions() {
    let mut fx = part(false, &[MOVING, REVIEW, QUIET], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.press("alt+s");
    let vm = lens_vm(&mut h, stage::LensId::Sessions);
    assert_eq!(vm.needs_none, "Nothing needs you.");
    assert!(vm.empty.is_empty(), "the lens is not empty: {:?}", vm.empty);
    assert!(!vm.columns[0].is_empty(), "the groups start under it");
    // With an ask waiting the line is gone.
    let mut fx = part(false, &[ASK_YES_NO, MOVING], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.press("alt+s");
    assert_eq!(lens_vm(&mut h, stage::LensId::Sessions).needs_none, "");
}

/// Row 30: a source of a lens is stale or failing. The head notes `github: last ok 4m ago —
/// {error}` and `cloud: last ok 6m ago — {reason}` (no dash with no reason); `r` checks.
#[test]
fn edge_30_lens_source_stale_or_failing() {
    let mut fx = part(true, &[MOVING, MOVING_LAST, ASK_AWAY], (0, 0, 0));
    checked(&mut fx, Some(OLD), Some(240));
    fx.state.source_ages = vec![
        failed("github", "GitHub answered 502"),
        failed("cloud", "the helper is not signed in"),
    ];
    let mut h = H::new(fx);
    h.refresh();
    h.press("alt+s");
    let vm = lens_vm(&mut h, stage::LensId::Sessions);
    assert_eq!(
        vm.head.stale,
        [
            "cloud: last ok 6m ago — the helper is not signed in",
            "github: last ok 4m ago — GitHub answered 502"
        ]
    );
    // Stale with no failure on record: the age alone.
    h.fx.state.source_ages.clear();
    let vm = lens_vm(&mut h, stage::LensId::Sessions);
    assert_eq!(
        vm.head.stale,
        ["cloud: last ok 6m ago", "github: last ok 4m ago"]
    );
    // `r` checks again.
    let out = h.press("r");
    assert!(out.iter().any(|c| matches!(c, Cmd::CloudCheck)), "{out:?}");
    // Fresh sources: no note.
    h.fx.state.source_as_of = SourceAsOf {
        cloud: Some(NOW - FRESH),
        github: Some(NOW - FRESH),
    };
    assert!(
        lens_vm(&mut h, stage::LensId::Sessions)
            .head
            .stale
            .is_empty()
    );
}

/// Row 31: the menu finds nothing. "Nothing found."; `Esc` closes it.
#[test]
fn edge_31_menu_no_result() {
    let mut h = H::new(hosted_asks());
    h.start();
    h.press(",");
    let m = h.fx.state.stage_vm.menu.as_ref().expect("the menu is open");
    assert!(
        m.shows_map() && m.empty_text().is_none(),
        "the map is not a miss"
    );
    for c in "zzqxj".chars() {
        h.press(&c.to_string());
    }
    let m = h.fx.state.stage_vm.menu.as_ref().unwrap();
    assert!(m.hits.is_empty());
    assert_eq!(m.empty_text(), Some("Nothing found."));
    h.press("esc");
    assert_eq!(h.fx.state.stage_vm.layer, None);
}

/// Row 32: the feed's digest is empty. "Nothing changed since {time}." (the last check).
#[test]
fn edge_32_feed_digest_empty() {
    use neil_ui::views::feed::{Data, SubInfo};
    const T: i64 = 1_700_000_000;
    let mut d = Data {
        subs: vec![SubInfo {
            id: "api-prs".into(),
            kind: "github".into(),
            last_run: Some(T - 30),
            ..SubInfo::default()
        }],
        now: T,
        ..Data::default()
    };
    let mut st = UiState::default();
    st.hub.data.feed = d.clone();
    let km = neil_ui::Keymap::defaults();
    assert_eq!(
        neil_ui::views::feed::empty(&st, &km).body,
        "Nothing changed since 22:12."
    );
    // No subscription at all is another words: it says what to do.
    d.subs.clear();
    st.hub.data.feed = d;
    assert_eq!(
        neil_ui::views::feed::empty(&st, &km).body,
        "No subscriptions. `a` adds one."
    );
}

/// Row 33: no workflows. "No workflows. They live in {dir}…"; the key is by name: "Edit
/// config with Claude…" in the menu.
#[test]
fn edge_33_no_workflows() {
    use neil_ui::views::workflows::{Data, State};
    let d = Data {
        dir: "/home/u/.config/neil/workflows".into(),
        loaded: true,
        ..Data::default()
    };
    let body = neil_ui::views::workflows::empty(&d, &State::default()).body;
    assert!(
        body.starts_with("No workflows. They live in /home/u/.config/neil/workflows"),
        "{body}"
    );
    // By name: the menu finds "Edit config with Claude…".
    let mut h = H::new(hosted_asks());
    h.start();
    h.press(",");
    for c in "edit config".chars() {
        match c {
            ' ' => h.press("space"),
            c => h.press(&c.to_string()),
        };
    }
    let m = h.fx.state.stage_vm.menu.as_ref().unwrap();
    assert!(
        m.rows().any(|r| r
            .label
            .to_lowercase()
            .starts_with("edit config with claude")),
        "{:?}",
        m.rows().map(|r| &r.label).collect::<Vec<_>>()
    );
}

/// Row 34: `keys.go_modifier = super` is not used on a desktop that takes Super. The notice
/// of §13.4 in its words, with the desktop; Neil keeps Alt; `super!` and other systems say
/// nothing. (Reading: the words and the choice are built; showing them once per start and
/// as a row in Settings is not wired yet, see the report.)
#[test]
fn edge_34_super_not_used() {
    use neil_core::config::GoModifier;
    use neil_ui::{GoMod, Platform, resolve_go_modifier};
    let c = resolve_go_modifier(GoModifier::Super, Platform::Linux, "ubuntu:GNOME");
    assert_eq!(c.modifier, GoMod::Alt, "Neil keeps Alt");
    assert_eq!(
        c.notice.as_deref(),
        Some(
            "`keys.go_modifier = super` is not used. GNOME takes Super+L, D, S, V, H and the \
             digits, and Neil cannot see a chord the desktop took. Neil keeps Alt. To use Super \
             anyway set `super!`. To move one chord use `[[bind]]`."
        )
    );
    assert_eq!(
        resolve_go_modifier(GoModifier::SuperForced, Platform::Linux, "GNOME").notice,
        None
    );
    assert_eq!(
        resolve_go_modifier(GoModifier::Super, Platform::Windows, "").notice,
        None
    );
    assert_eq!(
        resolve_go_modifier(GoModifier::Super, Platform::Linux, "i3").modifier,
        GoMod::Super
    );
}

/// Row 35: any refused act says why in a notice, until the next act. `r` inside the
/// limiter checks nothing and says when it will; a refused attach says why.
#[test]
fn edge_35_refused_act_has_a_notice() {
    let mut fx = part(true, &[ASK_AWAY, ASK_AWAY_2], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    h.start();
    h.press("r");
    let out = h.press("r");
    assert!(out.is_empty(), "nothing was checked: {out:?}");
    let n =
        h.fx.state
            .stage_vm
            .notice
            .clone()
            .expect("the refused check says why");
    assert!(matches!(n, stage::Notice::Checked { .. }), "{n:?}");
    let text = n.text(&|t| t.to_string());
    assert!(
        text.starts_with("checked ") && text.contains("next check at"),
        "{text}"
    );
    // The next act ends it.
    h.press("down");
    assert!(h.fx.state.stage_vm.notice.is_none());
    // A refused attach.
    stage::commit::attach_failed(&mut h.fx.state, "no login");
    let n = h.fx.state.stage_vm.notice.clone().unwrap();
    assert_eq!(
        n.text(&|_| String::new()),
        "Not attached — no login. Nothing changed."
    );
}

/// Every row of §17 has exactly one test in this file, in the order of the table.
#[test]
fn every_row_has_exactly_one_test() {
    let src = include_str!("stage_edges.rs");
    let found: Vec<&str> = src
        .lines()
        .filter_map(|l| l.strip_prefix("fn edge_"))
        .map(|l| l.split('_').next().unwrap_or(""))
        .collect();
    assert_eq!(found, ROWS, "one `edge_NN_` test per row, in order");
    // And the table of the spec has those rows and no other.
    let spec = include_str!("../../../docs/design/redesign/stage-spec.md");
    let table = spec.split("## 17. Empty and error states").nth(1).unwrap();
    let table = table.split("## 18.").next().unwrap();
    let rows: Vec<String> = table
        .lines()
        .filter_map(|l| l.strip_prefix("| "))
        .filter_map(|l| l.split(" |").next())
        .filter(|c| c.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(|c| format!("{:0>2}", c))
        .collect();
    assert_eq!(rows, ROWS, "the rows of the spec");
}

/// B41: `f` on a pull request pane opened from the lens (no queue item) opens the start a
/// session on it… field with the PR named; it never locks the pane ("Keys are off").
#[test]
fn f_on_a_pr_pane_opens_the_start_field() {
    let mut h = pr_pane("77b0d13");
    let out = h.press("f");
    assert!(out.is_empty(), "{out:?}");
    let vm = h.pane();
    assert!(vm.lock.is_none(), "f locked the PR pane");
    let f = vm.field.expect("the start a session on it… field");
    assert!(f.text.contains("acme/api#301"), "{:?}", f.text);
    assert!(f.text.contains("pr 301"), "{:?}", f.text);
}

/// C6 (§17 rows 1 to 7, "the frame"): under the card the stage with no item shows what
/// the model knows, as many blocks as the width has room for: Moving now (the sessions
/// that move or wait for a review, newest change first, with its age), Handled (the last
/// acts) and Next (enabled schedules, the watched sources, the go-to keys). No block on a
/// card alone; a block with no row says so.
#[test]
fn the_frame_under_the_clear_card_holds_moving_handled_and_next() {
    use neil_ui::stage::{
        ActKind, HandledAct,
        clear::{ClearBlockKind as K, block_rows, blocks_for},
        line::FleetKind,
        queue::{ItemKey, ItemKind},
    };
    let mut h = H::new(quiet_fleet());
    h.refresh();
    let kinds = |vm: &ClearVm| vm.blocks.iter().map(|b| b.kind).collect::<Vec<_>>();
    let vm = h.clear();
    assert_eq!(
        kinds(&vm),
        [K::Moving, K::Handled, K::Next],
        "1440: three blocks"
    );
    // Moving now: the moving and the review session, not the quiet one, newest first.
    let moving = &vm.blocks[0];
    let title = |i: usize| neil_ui::rail::clean_title(&pool(false).views[i].title);
    let mut want = vec![
        (title(MOVING), FleetKind::Moving),
        (title(REVIEW), FleetKind::Review),
    ];
    let change = |i: usize| pool(false).views[i].last_change;
    if change(REVIEW) > change(MOVING) {
        want.reverse();
    }
    let got: Vec<_> = (moving.rows.iter())
        .map(|r| (r.title.clone(), r.mark.unwrap()))
        .collect();
    assert_eq!(got, want);
    assert!(
        moving.rows.iter().all(|r| !r.age.is_empty()),
        "{:?}",
        moving.rows
    );
    assert_eq!(moving.head, "1 moving · 1 review · 1 quiet");
    let caps = |b: &neil_ui::stage::clear::ClearBlock| {
        b.chips.iter().map(|c| c.cap.clone()).collect::<Vec<_>>()
    };
    assert_eq!(caps(moving), ["Alt+S"]);
    // Handled: none yet, in one dim line.
    assert!(vm.blocks[1].rows.is_empty() && !vm.blocks[1].empty.is_empty());
    assert_eq!(caps(&vm.blocks[1]), ["Alt+G"]);
    // Next: no schedule, no source label yet; the go-to keys.
    assert!(vm.blocks[2].rows.is_empty());
    assert_eq!(caps(&vm.blocks[2]), ["Alt+R", "Alt+O"]);

    // An act, a schedule and the sources: each in its block.
    let st = &mut h.fx.state;
    st.stage_vm.handled.insert(
        0,
        HandledAct {
            key: ItemKey::new(ItemKind::Stuck, fid(MOVING).as_str()),
            act: ActKind::Snoozed,
            at: NOW - 300,
        },
    );
    st.schedules = vec![
        neil_ui::ScheduleLine {
            name: "nightly-deps".into(),
            enabled: true,
            next: "2026-12-03 02:30".into(),
        },
        neil_ui::ScheduleLine {
            name: "paused-one".into(),
            enabled: false,
            next: "never".into(),
        },
    ];
    st.source_ages = vec![
        ("cloud now".into(), SourceTone::Quiet),
        ("github: rate limited".into(), SourceTone::Failed),
        ("slack …".into(), SourceTone::Quiet),
    ];
    let vm = h.clear();
    let r = &vm.blocks[1].rows[0];
    assert_eq!(
        (
            r.lead.as_str(),
            r.title.clone(),
            r.note.as_str(),
            r.age.as_str()
        ),
        ("snoozed", title(MOVING), "stuck", "5m")
    );
    assert_eq!(vm.blocks[1].head, "1 in all");
    let next: Vec<_> = (vm.blocks[2].rows.iter())
        .map(|r| (r.lead.as_str(), r.title.as_str(), r.age.as_str()))
        .collect();
    assert_eq!(
        next,
        [
            ("nightly-deps", "", "2026-12-03 02:30"),
            ("cloud", "checked", "now"),
            ("github", "failed: rate limited", ""),
            ("slack", "not checked yet", ""),
        ]
    );

    // Narrower: two blocks at 1024, one at 760; the first stays.
    for (w, n) in [
        (1920.0, 3),
        (1440.0, 3),
        (1024.0, 2),
        (900.0, 2),
        (760.0, 1),
    ] {
        assert_eq!(blocks_for(w), n, "{w}");
        let Some(StageScreen::Clear(vm)) = h.screen(w) else {
            panic!("clear at {w}")
        };
        assert_eq!(kinds(&vm), [K::Moving, K::Handled, K::Next][..n], "{w}");
    }
    // The rows a block lists follow the height: 3 to 12.
    assert_eq!(
        (block_rows(500.0), block_rows(900.0), block_rows(4000.0)),
        (3, 12, 12)
    );
    h.fx.state.win_h = 500.0;
    h.fx.state.schedules = (0..9)
        .map(|i| neil_ui::ScheduleLine {
            name: format!("s{i}"),
            enabled: true,
            next: "later".into(),
        })
        .collect();
    assert_eq!(h.clear().blocks[2].rows.len(), 3);
}

/// C6: the filtered and the stale card have the frame too; "No sessions yet." (row 7) has
/// no Moving now (the checklist is its content) and Next gives `Alt+S` itself.
#[test]
fn the_frame_follows_the_filtered_stale_and_setup_cards() {
    use neil_ui::stage::clear::ClearBlockKind as K;
    let kinds = |vm: &ClearVm| vm.blocks.iter().map(|b| b.kind).collect::<Vec<_>>();
    let mut fx = quiet_fleet();
    checked(&mut fx, Some(OLD), Some(OLD));
    let mut h = H::new(fx);
    h.refresh();
    let vm = h.clear();
    assert_eq!(vm.state, ClearState::Stale);
    assert_eq!(kinds(&vm), [K::Moving, K::Handled, K::Next]);

    // Row 2: the asks of the fleet are all Personal; the filter is Work.
    let mut fx = part(true, &(0..14).collect::<Vec<_>>(), (0, 0, 0));
    for v in &mut fx.views {
        v.profile = "personal".into();
    }
    checked(&mut fx, Some(FRESH), Some(FRESH));
    fx.state.profiles = vec![
        ProfileTag {
            name: "default".into(),
            label: "Work".into(),
        },
        ProfileTag {
            name: "personal".into(),
            label: "Personal".into(),
        },
    ];
    fx.state.stage.profile = Some("default".into());
    let mut h = H::new(fx);
    h.refresh();
    let vm = h.clear();
    assert_eq!(vm.state, ClearState::Filtered, "{vm:?}");
    assert_eq!(kinds(&vm), [K::Moving, K::Handled, K::Next]);

    let mut fx = part(false, &[], (0, 0, 0));
    checked(&mut fx, Some(FRESH), Some(FRESH));
    let mut h = H::new(fx);
    h.refresh();
    let vm = h.clear();
    assert_eq!(vm.why, ClearWhy::NoSessions);
    assert_eq!(kinds(&vm), [K::Handled, K::Next]);
    let caps: Vec<_> = vm.blocks[1].chips.iter().map(|c| c.cap.clone()).collect();
    assert_eq!(caps, ["Alt+S", "Alt+R", "Alt+O"]);
}
