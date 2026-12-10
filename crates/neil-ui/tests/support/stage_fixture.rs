//! Fixtures F and F2 of docs/design/redesign/rubric.md §3 and §5 (round-8 numbers), for the
//! stage integration tests. Include with
//! `#[path = "support/stage_fixture.rs"] mod stage_fixture;`. Standalone: it does not use
//! `common.rs`. Demo data only. Deterministic: a fixed `now`, no clock, no randomness.
//!
//! Representation on `SessionView`:
//! - hosted: `location = Local`, no `cloud_session_id`, state `needs_me` / `stalled` / ...
//! - watched: `location = Cloud`, `cloud_session_id = Some(..)`, state `cloud_*`.
//! - ask: light Red (`needs_me` hosted, `cloud_waiting` watched); stuck: light Yellow
//!   (`stalled` / `cloud_failed`); moving: Green; review: state `cloud_pr` and a Blue PR;
//!   quiet: Grey, changed long ago.
//! - opened: a watched ask the person opened on claude.ai. Opened is Neil's own state, not a
//!   `SessionView` field: the view looks like a watched ask, `SessionMeta.kind` says opened,
//!   and `state.stage.opened` holds it, opened at `NOW` (inside the 10 minutes).
//! - `state.stage`: `opened`, the pull requests, runs and config items as `extra`
//!   ([`extras`]; the app feeds none before phase 14), and the queue built from them.
#![allow(dead_code)]

use neil_board::{BoardFilter, PrView, SessionView, build};
use neil_core::{
    Light, LightRank,
    config::{Config, load_str},
    local::Location,
};
use neil_rules::{ContextUsage, SessionFacts};
use neil_ui::{
    UiState, set_board,
    stage::queue::{ExtItem, ItemKey, ItemKind},
};

/// The fixed clock of both fixtures.
pub const NOW: i64 = 2_000_000_000;
const REPOS: [&str; 3] = ["acme/api", "acme/web", "acme/infra"];
/// Round-6 demo waits in minutes (oldest first); asks 2880 = 2 d.
const ASK_MIN: [i64; 40] = [
    2880, 1800, 1560, 1140, 540, 420, 300, 240, 200, 180, 150, 120, 100, 90, 75, 60, 50, 45, 40,
    35, 30, 28, 25, 22, 20, 18, 16, 14, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1,
];
const STUCK_MIN: [i64; 23] = [
    1300, 900, 700, 600, 480, 400, 360, 300, 240, 200, 160, 130, 110, 90, 70, 55, 45, 35, 25, 15,
    9, 7, 3,
];
const PR_MIN: [i64; 9] = [1440, 1200, 900, 600, 300, 200, 120, 60, 30];
/// Asks (by age rank) answerable in Neil in both fixtures; all others are cloud. Index 2 is
/// the third oldest, a yes/no.
const HOSTED_ASKS: [usize; 10] = [2, 5, 9, 13, 17, 21, 25, 29, 33, 37];
/// Hosted non-ask sessions in F2: all 23 stuck and the first 207 moving.
const F2_HOSTED_OTHERS: usize = 230;

/// The counts of §3.1 for one fixture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixtureCounts {
    pub neil: usize,
    pub asks: usize,
    /// Asks with `answer = here` (hosted).
    pub asks_here: usize,
    pub stuck: usize,
    pub prs: usize,
    pub runs: usize,
    pub config: usize,
    pub moving: usize,
    pub review: usize,
    pub quiet: usize,
    pub opened: usize,
    pub sessions: usize,
    /// Queue length: not including `opened`.
    pub total: usize,
}

pub const F_COUNTS: FixtureCounts = FixtureCounts {
    neil: 0,
    asks: 40,
    asks_here: 10,
    stuck: 23,
    prs: 9,
    runs: 2,
    config: 1,
    moving: 208,
    review: 300,
    quiet: 1427,
    opened: 2,
    sessions: 2000,
    total: 75,
};

/// F2 has the same counts as F; it differs in how many sessions are watched.
pub const F2_COUNTS: FixtureCounts = F_COUNTS;
pub const F_WATCHED: usize = 30 + 2;
pub const F2_WATCHED: usize = 1760;

impl FixtureCounts {
    /// The §3.1 relations.
    pub fn check(&self) {
        assert_eq!(
            self.total,
            self.neil + self.asks + self.stuck + self.prs + self.runs + self.config,
            "total = neil + asks + stuck + PRs + runs + config"
        );
        assert_eq!(
            self.asks + self.stuck + self.moving + self.review + self.quiet + self.opened,
            self.sessions,
            "kinds of session = session count"
        );
        assert!(self.asks_here <= self.asks);
        assert!(self.total < self.sessions + self.prs + self.runs + self.config + self.neil);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionKind {
    Ask,
    Stuck,
    Moving,
    Review,
    Quiet,
    Opened,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskOptions {
    YesNo,
    Numbered(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskInfo {
    /// Demo question text (never put it on the Line).
    pub question: String,
    pub options: AskOptions,
    /// `answer = here` (hosted) or away (cloud).
    pub here: bool,
    /// Seconds waiting at `NOW`.
    pub wait: i64,
}

/// What the fixture knows about `views[i]`, beyond the `SessionView`.
#[derive(Clone, Debug)]
pub struct SessionMeta {
    pub kind: SessionKind,
    pub watched: bool,
    pub ask: Option<AskInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrRole {
    ToApprove,
    ToReview,
    MineReady,
}

/// Test-local: a pull request in the queue (phase 4 makes the product type).
#[derive(Clone, Debug)]
pub struct PrItem {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub role: PrRole,
    pub wait: i64,
}

#[derive(Clone, Debug)]
pub struct RunItem {
    pub name: String,
    pub note: String,
    pub wait: i64,
}

#[derive(Clone, Debug)]
pub struct ConfigItem {
    pub title: String,
    pub wait: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueKind {
    Ask,
    Stuck,
    Pr,
    Run,
    Config,
}

impl QueueKind {
    /// Weight of §3.
    pub fn weight(self) -> i64 {
        match self {
            QueueKind::Ask => 4,
            QueueKind::Stuck => 2,
            _ => 1,
        }
    }
}

/// One queue entry: `index` is into `Fixture::views` for `Ask` and `Stuck`, else into
/// `prs`, `runs` or `config`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueRef {
    pub kind: QueueKind,
    pub index: usize,
    pub wait: i64,
}

pub struct Fixture {
    pub views: Vec<SessionView>,
    /// Parallel to `views`.
    pub meta: Vec<SessionMeta>,
    pub prs: Vec<PrItem>,
    pub runs: Vec<RunItem>,
    pub config: Vec<ConfigItem>,
    pub state: UiState,
    pub now: i64,
    pub counts: FixtureCounts,
}

impl Fixture {
    /// The queue, oldest first (rank = wait x weight, ties older first, then position).
    pub fn queue(&self) -> Vec<QueueRef> {
        let mut q = Vec::new();
        for (i, m) in self.meta.iter().enumerate() {
            let kind = match m.kind {
                SessionKind::Ask => QueueKind::Ask,
                SessionKind::Stuck => QueueKind::Stuck,
                _ => continue,
            };
            let wait = m
                .ask
                .as_ref()
                .map_or(NOW - self.views[i].last_change, |a| a.wait);
            q.push(QueueRef {
                kind,
                index: i,
                wait,
            });
        }
        let item = |kind, index, wait| QueueRef { kind, index, wait };
        q.extend(
            self.prs
                .iter()
                .enumerate()
                .map(|(i, p)| item(QueueKind::Pr, i, p.wait)),
        );
        q.extend(
            self.runs
                .iter()
                .enumerate()
                .map(|(i, r)| item(QueueKind::Run, i, r.wait)),
        );
        q.extend(
            self.config
                .iter()
                .enumerate()
                .map(|(i, c)| item(QueueKind::Config, i, c.wait)),
        );
        // Stable sort keeps the generation order as the last tie-break.
        q.sort_by_key(|r| (-(r.wait * r.kind.weight()), -r.wait));
        q
    }

    /// Count what was generated (not the constants).
    pub fn counted(&self) -> FixtureCounts {
        let n = |k| self.meta.iter().filter(|m| m.kind == k).count();
        let asks = n(SessionKind::Ask);
        let (prs, runs, config) = (self.prs.len(), self.runs.len(), self.config.len());
        let stuck = n(SessionKind::Stuck);
        FixtureCounts {
            neil: 0,
            asks,
            asks_here: self
                .meta
                .iter()
                .filter(|m| m.ask.as_ref().is_some_and(|a| a.here))
                .count(),
            stuck,
            prs,
            runs,
            config,
            moving: n(SessionKind::Moving),
            review: n(SessionKind::Review),
            quiet: n(SessionKind::Quiet),
            opened: n(SessionKind::Opened),
            sessions: self.views.len(),
            total: asks + stuck + prs + runs + config,
        }
    }

    /// The pull requests, runs and config items as the queue takes them.
    pub fn extras(&self) -> Vec<ExtItem> {
        extras(&self.prs, &self.runs, &self.config)
    }

    /// The queue key of a golden entry.
    pub fn key(&self, r: &QueueRef) -> ItemKey {
        match r.kind {
            QueueKind::Ask => ItemKey::new(ItemKind::Ask, self.views[r.index].facts.id.as_str()),
            QueueKind::Stuck => {
                ItemKey::new(ItemKind::Stuck, self.views[r.index].facts.id.as_str())
            }
            QueueKind::Pr => ItemKey::new(ItemKind::Pr, pr_id(&self.prs[r.index])),
            QueueKind::Run => ItemKey::new(ItemKind::Run, self.runs[r.index].name.as_str()),
            QueueKind::Config => ItemKey::new(ItemKind::Config, config_id(r.index)),
        }
    }

    pub fn watched(&self) -> usize {
        self.meta.iter().filter(|m| m.watched).count()
    }

    /// The oldest queue item is a watched ask (the Line prints `oldest ≥ age`).
    pub fn oldest_is_watched_ask(&self) -> bool {
        self.queue()
            .first()
            .is_some_and(|r| r.kind == QueueKind::Ask && self.meta[r.index].watched)
    }

    pub fn ask(&self, r: &QueueRef) -> Option<&AskInfo> {
        (r.kind == QueueKind::Ask)
            .then(|| self.meta[r.index].ask.as_ref())
            .flatten()
    }
}

fn pr_id(p: &PrItem) -> String {
    format!("{}#{}", p.repo, p.number)
}

fn config_id(i: usize) -> String {
    format!("config-{i}")
}

/// Pull requests, runs and config items as queue input (`ExtItem`), waiting since
/// `NOW - wait`.
pub fn extras(prs: &[PrItem], runs: &[RunItem], config: &[ConfigItem]) -> Vec<ExtItem> {
    let ext = |kind, id: String, wait: i64, title: &str, repo: &str| ExtItem {
        kind,
        id,
        since: NOW - wait,
        pinned: false,
        profile: "default".into(),
        title: title.into(),
        repo: repo.into(),
        pr: None,
        why: None,
    };
    let mut out = Vec::new();
    out.extend(
        prs.iter()
            .map(|p| ext(ItemKind::Pr, pr_id(p), p.wait, &p.title, &p.repo)),
    );
    out.extend(
        runs.iter()
            .map(|r| ext(ItemKind::Run, r.name.clone(), r.wait, &r.name, "")),
    );
    out.extend(
        config
            .iter()
            .enumerate()
            .map(|(i, c)| ext(ItemKind::Config, config_id(i), c.wait, &c.title, "")),
    );
    out
}

/// Fills `state.stage` for a fixture: the opened sessions (opened at `NOW`), `extra`, and
/// the queue. Call it after `state.rail` is set.
pub fn fill_stage(
    state: &mut UiState,
    views: &[SessionView],
    meta: &[SessionMeta],
    extra: Vec<ExtItem>,
) {
    for (v, m) in views.iter().zip(meta) {
        if m.kind == SessionKind::Opened {
            state.stage.opened.insert(v.facts.id.clone(), NOW);
        }
    }
    state.stage.extra = extra;
    neil_ui::stage::queue::refresh(state, views, NOW);
}

fn cfg() -> Config {
    load_str(include_str!("../../../../examples/neil.toml")).unwrap()
}

/// Session `n` of a fixture: id `f{n:04}`, title `Task {n}`, last change `wait` seconds
/// before [`NOW`]; watched or hosted (module doc).
pub fn base(
    n: usize,
    repo: &str,
    light: Light,
    state: &str,
    watched: bool,
    wait: i64,
) -> SessionView {
    let id = format!("f{n:04}");
    SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some(repo.into()),
            status: "running".into(),
            state: state.into(),
            light,
            age_secs: wait as u64,
            unread: 0,
            context: Some(ContextUsage {
                percent: 40,
                is_estimate: false,
            }),
            blocked_children: 0,
        },
        parent: None,
        title: format!("Task {n}"),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: watched.then(|| format!("session_{n:04}")),
        location: if watched {
            Location::Cloud
        } else {
            Location::Local
        },
        agent: Default::default(),
        discovered: false,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: NOW - wait,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

/// `hosted_others`: how many of the 1,958 sessions that are neither ask nor opened are
/// hosted (the first ones in stuck, moving, review, quiet order); the rest are watched.
fn build_fixture(hosted_others: usize) -> Fixture {
    let mut views = Vec::with_capacity(2000);
    let mut meta = Vec::with_capacity(2000);
    let repo = |n: usize| REPOS[n % 3];
    let cnt = std::cell::Cell::new(0usize);
    let mut push = |v: SessionView, kind, watched, ask| {
        cnt.set(cnt.get() + 1);
        views.push(v);
        meta.push(SessionMeta { kind, watched, ask });
    };
    // Asks, oldest first. Ask 2 is hosted and yes/no; asks 0 and 1 are cloud.
    for (i, min) in ASK_MIN.iter().enumerate() {
        let n = cnt.get();
        let here = HOSTED_ASKS.contains(&i);
        let wait = min * 60;
        let state = if here { "needs_me" } else { "cloud_waiting" };
        let v = base(n, repo(i), Light::Red, state, !here, wait);
        let options = if i < 3 || i % 2 == 0 {
            AskOptions::YesNo
        } else {
            AskOptions::Numbered(vec!["Keep".into(), "Replace".into(), "Skip".into()])
        };
        let ask = AskInfo {
            question: format!("Demo question {}: apply change {}?", i + 1, i + 1),
            options,
            here,
            wait,
        };
        push(v, SessionKind::Ask, !here, Some(ask));
    }
    for i in 0..F_COUNTS.opened {
        let n = cnt.get();
        let v = base(
            n,
            repo(i),
            Light::Red,
            "cloud_waiting",
            true,
            3600 * (i as i64 + 1),
        );
        push(v, SessionKind::Opened, true, None);
    }
    let mut others = 0usize;
    let mut other = |n: usize, light, state: &str, cstate: &str, wait: i64| {
        let hosted = others < hosted_others;
        others += 1;
        let st = if hosted { state } else { cstate };
        (base(n, repo(n), light, st, !hosted, wait), !hosted)
    };
    for min in STUCK_MIN {
        let n = cnt.get();
        let (v, w) = other(n, Light::Yellow, "stalled", "cloud_failed", min * 60);
        push(v, SessionKind::Stuck, w, None);
    }
    for i in 0..F_COUNTS.moving {
        let n = cnt.get();
        let (v, w) = other(
            n,
            Light::Green,
            "working",
            "cloud_running",
            5 + i as i64 % 600,
        );
        push(v, SessionKind::Moving, w, None);
    }
    for i in 0..F_COUNTS.review {
        let n = cnt.get();
        let (mut v, w) = other(n, Light::Grey, "done", "cloud_pr", 3 * 3600 + i as i64 * 7);
        v.prs = vec![PrView {
            repo: repo(n).into(),
            number: 100 + i as u64,
            light: Light::Blue,
            stage: "open".into(),
        }];
        push(v, SessionKind::Review, w, None);
    }
    for i in 0..F_COUNTS.quiet {
        let n = cnt.get();
        let (v, w) = other(n, Light::Grey, "done", "cloud_done", 86_400 + i as i64 * 11);
        push(v, SessionKind::Quiet, w, None);
    }

    let role = |i: usize| match i {
        3 => PrRole::MineReady,
        i if i % 2 == 0 => PrRole::ToApprove,
        _ => PrRole::ToReview,
    };
    let prs: Vec<PrItem> = PR_MIN
        .iter()
        .enumerate()
        .map(|(i, m)| PrItem {
            repo: REPOS[i % 3].into(),
            number: 452 + 3 * i as u64,
            title: format!("Demo pull request {}", i + 1),
            role: role(i),
            wait: m * 60,
        })
        .collect();
    let runs = vec![
        RunItem {
            name: "nightly-deps".into(),
            note: "failed at step 3".into(),
            wait: 540 * 60,
        },
        RunItem {
            name: "release-notes".into(),
            note: "finished, review the result".into(),
            wait: 180 * 60,
        },
    ];
    let config = vec![ConfigItem {
        title: "Config changed by Claude: 2 keys".into(),
        wait: 20 * 60,
    }];

    let mut state = UiState::default();
    let rank = LightRank::default_rank();
    let board = build(&neil_board::BoardInput {
        cfg: &cfg(),
        user_groups: &[],
        rank: &rank,
        sessions: &views,
        now: NOW,
        filter: BoardFilter::default(),
    });
    set_board(&mut state, board);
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
    fill_stage(&mut state, &views, &meta, extras(&prs, &runs, &config));
    Fixture {
        views,
        meta,
        prs,
        runs,
        config,
        state,
        now: NOW,
        counts: F_COUNTS,
    }
}

/// A fixture of these sessions alone: no pull request, run or config item. `seen`: when
/// the person last saw a session (the rail's `seen`). The counts are what was generated.
pub fn fixture_of(
    views: Vec<SessionView>,
    meta: Vec<SessionMeta>,
    seen: &std::collections::BTreeMap<neil_core::SessionId, i64>,
) -> Fixture {
    let mut state = UiState::default();
    let rank = LightRank::default_rank();
    let board = build(&neil_board::BoardInput {
        cfg: &cfg(),
        user_groups: &[],
        rank: &rank,
        sessions: &views,
        now: NOW,
        filter: BoardFilter::default(),
    });
    set_board(&mut state, board);
    for (v, m) in views.iter().zip(&meta) {
        if let Some(a) = &m.ask {
            state.inbox_waits.insert(v.facts.id.clone(), NOW - a.wait);
        }
    }
    state.rail = std::sync::Arc::new(neil_ui::rail::facts(&views, &state.inbox_waits, seen, NOW));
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

/// Fixture F: 2,000 sessions in 3 repositories; the queue holds 75 items; only the 30 away
/// asks and the 2 opened ones are watched.
pub fn fixture_f() -> Fixture {
    build_fixture(usize::MAX)
}

/// Fixture F2: F with 1,760 of the 2,000 sessions watched (no terminal stream).
pub fn fixture_f2() -> Fixture {
    build_fixture(F2_HOSTED_OTHERS)
}

/// The board of `fx` again with these own groups (the person's, by hand), in this order:
/// (id, title, members in their order). The rail and the queue are unchanged.
pub fn with_own_groups(fx: &mut Fixture, groups: &[(i64, &str, Vec<neil_core::SessionId>)]) {
    let user_groups: Vec<neil_board::UserGroup> = (groups.iter())
        .map(|(id, title, members)| neil_board::UserGroup {
            id: *id,
            title: (*title).into(),
            collapsed: false,
            auto: false,
            members: members.clone(),
        })
        .collect();
    let rank = LightRank::default_rank();
    let board = build(&neil_board::BoardInput {
        cfg: &cfg(),
        user_groups: &user_groups,
        rank: &rank,
        sessions: &fx.views,
        now: NOW,
        filter: BoardFilter::default(),
    });
    set_board(&mut fx.state, board);
}
