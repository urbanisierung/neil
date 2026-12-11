//! PRs view (plan 3 §3.3): Neil's own pull requests (the board's, archived sessions with an
//! open PR included) next to the open PRs the signed-in user authored or must review, which
//! the app polls with `gh search prs` (`apps/neil-desktop/src/hub/prs.rs`). A PR that is a
//! Neil PR is listed once, under the Neil group. Read-only, plus "start a session".
use super::list::{self, Row};
use super::{DetailLine, LineStyle};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::{Confirm, ConfirmKind, Mode, PrLink, Toast, UiState, fmt_age};
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};
use neil_core::sort::Gather;
use neil_core::{Light, SessionId};
use std::collections::BTreeSet;

pub const VIEW: ViewId = ViewId::Prs;

/// `ui_kv` key of the scope toggle (`"1"`: everything `gh` can see).
pub const SCOPE_KEY: &str = "prs.external_all";
/// `ui_kv` key of the watched filter (`all` / `mine` / `others`).
pub const WATCH_FILTER_KEY: &str = "prs.watch_filter";

/// This view's actions (D15), carried by `Action::Prs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// `s`: new session in the PR's repository, with `PR #n: title` as the task text.
    Spawn,
    /// `shift+f`: configured repositories only <-> everything `gh` can see.
    ToggleScope,
    /// `f`: read the failing check of the PR and start a session to fix it.
    FixCi,
    /// `a`: read the unresolved review threads of the PR and start a session to address them.
    AddressReview,
    /// `m`: watched PRs: all / only mine / only others'.
    ToggleWatchFilter,
    /// `shift+a`: approve the watched PR under the cursor (confirm dialog first).
    Approve,
    /// `ctrl+shift+a`: approve every ready PR of a watch that is not mine (confirm dialog
    /// with the count and the titles first).
    ApproveAll,
    /// `shift+m`: enable auto-merge on my own watched PR (confirm dialog first).
    AutoMerge,
    /// `space`: mark / unmark the watched PR under the cursor for "approve selected". My own
    /// PRs cannot be marked.
    ToggleMark,
    /// `alt+a`: approve the marked PRs (confirm dialog with the count and the titles first;
    /// marked PRs that cannot be approved are listed as skipped, with the reason).
    ApproveSelected,
}

/// What the session of a PR action is for (`Cmd::PrTask`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    FixCi,
    AddressReview,
}

impl TaskKind {
    /// "Reading the failing check…" for the toast while the app reads GitHub.
    pub fn reading(self) -> &'static str {
        match self {
            Self::FixCi => "Reading the failing check",
            Self::AddressReview => "Reading the review comments",
        }
    }
}

/// Most characters of a PR task: the wizard's task limit.
pub const TASK_MAX: usize = crate::wizard::MAX_TEXT;

/// This view's action specs; the registry appends them to its table.
pub const SPECS: &[ActionSpec] = &[
    crate::action_spec!(
        Action::Prs(Act::Spawn),
        "prs_spawn",
        "start a session for this pull request",
        &["s"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::ToggleScope),
        "prs_toggle_scope",
        "other people's PRs: configured repos only / all",
        &["shift+f"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::FixCi),
        "prs_fix_ci",
        "fix the failing check of my pull request (new session, you see the text first)",
        &["f"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::AddressReview),
        "prs_address_review",
        "address the review comments of my pull request (new session, you see the text first)",
        &["a"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::ToggleWatchFilter),
        "prs_toggle_watch_filter",
        "watched PRs: all / mine / others'",
        &["m"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it filters the watched rows")
    ),
    crate::action_spec!(
        Action::Prs(Act::Approve),
        "prs_approve",
        "approve this watched pull request (you confirm first)",
        &["shift+a"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::ApproveAll),
        "prs_approve_all",
        "approve every ready watched PR that is not mine (you confirm the list first)",
        &["ctrl+shift+a"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the watched rows, not on the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::ToggleMark),
        "prs_toggle_mark",
        "mark or unmark this watched PR for approve selected (not my own)",
        &["space"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::ApproveSelected),
        "prs_approve_selected",
        "approve the marked watched PRs (you confirm the list first)",
        &["alt+a"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the marked rows, not on the cursor")
    ),
    crate::action_spec!(
        Action::Prs(Act::AutoMerge),
        "prs_auto_merge",
        "enable auto-merge on my watched pull request (you confirm first)",
        &["shift+m"],
        Scope::View(VIEW),
        false,
        Some("PRs"),
        None,
        Some("a key of the PRs view: it acts on the row under the cursor")
    ),
];

/// What this view keeps for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
    /// Watched PRs marked for "approve selected" (`space`); cleared once they are sent.
    pub marked: BTreeSet<(String, u64)>,
}

/// A pull request of one of Neil's sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeilPr {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub session: SessionId,
    pub session_title: String,
    pub archived: bool,
    pub stage: String,
    pub light: Light,
    pub problems: Vec<String>,
    pub updated_at: i64,
    pub checks: Option<String>,
    pub draft: Option<bool>,
    pub head_ref: Option<String>,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

impl Default for NeilPr {
    fn default() -> Self {
        Self {
            repo: String::new(),
            number: 0,
            title: String::new(),
            session: SessionId::default(),
            session_title: String::new(),
            archived: false,
            stage: String::new(),
            light: Light::Unknown,
            problems: vec![],
            updated_at: 0,
            checks: None,
            draft: None,
            head_ref: None,
            additions: None,
            deletions: None,
        }
    }
}

/// Which search a row came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Author,
    Review,
}

/// An open PR from `ext_prs` (title already redacted).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtPr {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub role: Role,
    pub draft: bool,
    pub updated_at: i64,
}

/// Which watched PRs the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WatchFilter {
    #[default]
    All,
    Mine,
    Others,
}

impl WatchFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Mine,
            Self::Mine => Self::Others,
            Self::Others => Self::All,
        }
    }
    /// The `ui_kv` value.
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Mine => "mine",
            Self::Others => "others",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "mine" => Self::Mine,
            "others" => Self::Others,
            _ => Self::All,
        }
    }
    fn shows(self, mine: bool) -> bool {
        match self {
            Self::All => true,
            Self::Mine => mine,
            Self::Others => !mine,
        }
    }
}

/// An open PR of a `pr_watch` source (title already redacted), with its readiness.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watched {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    /// Authored by the signed-in user: never approved from here.
    pub mine: bool,
    pub ready: bool,
    /// Why it is not ready (fixed wording); empty when ready.
    pub reasons: Vec<String>,
    pub head_sha: String,
    pub url: String,
    /// Label of the watch (the section title).
    pub label: String,
}

/// What the config's policy allows for one repository (`neil_github::permits_repo`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoPolicy {
    pub repo: String,
    pub approve_allowed: bool,
    pub auto_merge_allowed: bool,
}

/// One pull request a confirmed write acts on, pinned to the head the user saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrTarget {
    pub repo: String,
    pub number: u64,
    pub head: String,
    pub title: String,
}

/// A confirmed write of this view, for the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrWrite {
    Approve(Vec<PrTarget>),
    AutoMerge(PrTarget),
}

/// State of the GitHub reads behind the external rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gh {
    #[default]
    Ok,
    /// `gh` is missing or not signed in.
    SignedOut,
    /// Rate-limited: no polling until this Unix time. Old rows stay.
    Paused { until: i64 },
}

/// What the app loads for this view (`hub::prs::load`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub neil: Vec<NeilPr>,
    pub ext: Vec<ExtPr>,
    /// Repositories of the config (the default scope of the external rows).
    pub configured: Vec<String>,
    /// `ui_kv` `prs.external_all`.
    pub external_all: bool,
    pub gh: Gh,
    /// Open PRs of the `pr_watch` sources (mine and others').
    pub watched: Vec<Watched>,
    /// Per repository: what the policy allows (a repository missing here allows nothing).
    pub policies: Vec<RepoPolicy>,
    /// `ui_kv` `prs.watch_filter`.
    pub watch_filter: WatchFilter,
    /// Unix time of the load (ages).
    /// Charts of this view (`crate::chart`), built and downsampled by the loader off the UI thread.
    pub charts: Vec<crate::chart::Chart>,
    pub now: i64,
}

/// How many list modes `v` cycles through: attention, repo, stage, flat.
pub const MODES: usize = 4;

const NEEDS_ME: &str = "needs_me";
const WAITING: &str = "waiting";
const MINE: &str = "mine";
const REVIEW: &str = "review";
const WATCHED: &str = "watched";

/// One PR of the merged list.
struct Item {
    repo: String,
    number: u64,
    title: String,
    updated: i64,
    stage: String,
    group: &'static str,
    session: Option<SessionId>,
    light: Light,
    /// Index into `Data::watched` of a watched PR.
    watch: Option<usize>,
}

impl Item {
    fn key(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }
}

fn short(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

/// Neil PRs, then the external ones that are not Neil PRs and are in scope.
fn items(d: &Data) -> Vec<Item> {
    let mut out: Vec<Item> = d
        .neil
        .iter()
        .map(|p| Item {
            repo: p.repo.clone(),
            number: p.number,
            title: p.title.clone(),
            updated: p.updated_at,
            stage: p.stage.clone(),
            group: if p.light == Light::Red || !p.problems.is_empty() {
                NEEDS_ME
            } else {
                WAITING
            },
            session: Some(p.session.clone()),
            light: p.light,
            watch: None,
        })
        .collect();
    let neil: BTreeSet<(String, u64)> = d.neil.iter().map(|p| (p.repo.clone(), p.number)).gather();
    let mut seen = BTreeSet::new();
    // Watched PRs next to Neil's: a PR of Neil's is listed once, under Neil. The filter
    // (`m`) applies to the watched rows only.
    for (k, w) in d.watched.iter().enumerate() {
        let id = (w.repo.clone(), w.number);
        if neil.contains(&id) || !d.watch_filter.shows(w.mine) || !seen.insert(id) {
            continue;
        }
        out.push(Item {
            repo: w.repo.clone(),
            number: w.number,
            title: w.title.clone(),
            updated: 0,
            stage: if w.ready { "ready" } else { "not ready" }.into(),
            group: WATCHED,
            session: None,
            light: Light::Grey,
            watch: Some(k),
        });
    }
    // The filter hides a PR from the watched group only; the other lists still skip it.
    let watched_ids: BTreeSet<(String, u64)> = d
        .watched
        .iter()
        .map(|w| (w.repo.clone(), w.number))
        .gather();
    for e in &d.ext {
        let id = (e.repo.clone(), e.number);
        if neil.contains(&id) || watched_ids.contains(&id) || !seen.insert(id) {
            continue;
        }
        if !d.external_all && !d.configured.iter().any(|c| c == &e.repo) {
            continue;
        }
        out.push(Item {
            repo: e.repo.clone(),
            number: e.number,
            title: e.title.clone(),
            updated: e.updated_at,
            stage: match (e.role, e.draft) {
                (_, true) => "draft",
                (Role::Review, _) => "review",
                _ => "open",
            }
            .into(),
            group: match e.role {
                Role::Author => MINE,
                Role::Review => REVIEW,
            },
            session: None,
            light: Light::Grey,
            watch: None,
        });
    }
    out
}

fn newest_first(v: &mut [&Item]) {
    neil_core::sort::by(&mut *v, |a, b| {
        b.updated
            .cmp(&a.updated)
            .then_with(|| a.repo.cmp(&b.repo))
            .then(a.number.cmp(&b.number))
    });
}

/// `WATCHED (label)`: the labels of the watches that have rows here.
fn watched_title(d: &Data) -> String {
    let labels: BTreeSet<&str> = d
        .watched
        .iter()
        .map(|w| w.label.as_str())
        .filter(|l| !l.is_empty())
        .gather();
    if labels.is_empty() {
        "WATCHED".into()
    } else {
        format!(
            "WATCHED ({})",
            labels.into_iter().collect::<Vec<_>>().join(", ")
        )
    }
}

fn group_title(g: &str) -> &'static str {
    match g {
        NEEDS_ME => "NEEDS ME",
        WAITING => "WAITING",
        MINE => "MINE, NOT FROM NEIL",
        _ => "REVIEW REQUESTED",
    }
}

fn row(d: &Data, marked: &BTreeSet<(String, u64)>, i: &Item, group: Option<&str>) -> Row {
    if let Some(w) = i.watch.and_then(|k| d.watched.get(k)) {
        let mine = if w.mine { " · mine" } else { "" };
        let mark = if marked.contains(&(w.repo.clone(), w.number)) {
            "[x] "
        } else {
            ""
        };
        let ready = if w.ready {
            "ready".to_string()
        } else {
            format!("not ready: {}", w.reasons.join(", "))
        };
        return Row {
            key: i.key(),
            text: format!(
                "{mark}{} {} #{} {}{mine}",
                if w.ready { "✓" } else { "○" },
                short(&i.repo),
                i.number,
                i.title
            ),
            detail: format!("{} · {ready}{mine}", i.repo),
            group: group.map(str::to_string),
            header: false,
            session: None,
        };
    }
    let glyph = if i.session.is_some() {
        crate::render::light_glyph(i.light)
    } else {
        "○"
    };
    Row {
        key: i.key(),
        text: format!("{glyph} {} #{} {}", short(&i.repo), i.number, i.title),
        detail: format!("{} · {}", i.repo, i.stage),
        group: group.map(str::to_string),
        header: false,
        session: i.session.clone(),
    }
}

fn header(key: &str, title: &str, n: usize) -> Row {
    Row {
        key: key.into(),
        text: format!("{title} ({n})"),
        header: true,
        ..Row::default()
    }
}

/// "14:05" of a Unix time (UTC).
fn hhmm(t: i64) -> String {
    let m = t.rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub fn rows(ui: &UiState) -> Vec<Row> {
    let d = &ui.hub.data.prs;
    let all = items(d);
    let mut out = vec![];
    match ui.hub.prs.list.mode % MODES {
        0 => {
            for g in [NEEDS_ME, WAITING, MINE, REVIEW, WATCHED] {
                let mut v: Vec<&Item> = all.iter().filter(|i| i.group == g).collect();
                newest_first(&mut v);
                let external = g == MINE || g == REVIEW;
                let paused = match d.gh {
                    Gh::Paused { until } if external => Some(until),
                    _ => None,
                };
                if v.is_empty() && paused.is_none() {
                    continue;
                }
                if g == WATCHED {
                    out.push(header(g, &watched_title(d), v.len()));
                } else {
                    out.push(header(g, group_title(g), v.len()));
                }
                out.extend(v.iter().map(|i| row(d, &ui.hub.prs.marked, i, Some(g))));
                if let Some(until) = paused {
                    out.push(Row {
                        key: format!("{g}:paused"),
                        text: format!("paused until {} UTC", hhmm(until)),
                        group: Some(g.into()),
                        ..Row::default()
                    });
                }
            }
        }
        1 => {
            let repos: BTreeSet<&str> = all.iter().map(|i| i.repo.as_str()).gather();
            for r in repos {
                let mut v: Vec<&Item> = all.iter().filter(|i| i.repo == r).collect();
                newest_first(&mut v);
                let k = format!("repo:{r}");
                out.push(header(&k, r, v.len()));
                out.extend(v.iter().map(|i| row(d, &ui.hub.prs.marked, i, Some(&k))));
            }
        }
        2 => {
            const ORDER: [&str; 4] = ["draft", "open", "review", "approved"];
            let stages: BTreeSet<&str> = all.iter().map(|i| i.stage.as_str()).gather();
            let mut order: Vec<&str> = ORDER.into_iter().filter(|s| stages.contains(s)).collect();
            order.extend(stages.iter().filter(|s| !ORDER.contains(s)));
            for s in order {
                let mut v: Vec<&Item> = all.iter().filter(|i| i.stage == s).collect();
                newest_first(&mut v);
                let k = format!("stage:{s}");
                out.push(header(&k, &s.to_uppercase(), v.len()));
                out.extend(v.iter().map(|i| row(d, &ui.hub.prs.marked, i, Some(&k))));
            }
        }
        _ => {
            let mut v: Vec<&Item> = all.iter().collect();
            newest_first(&mut v);
            out.extend(v.iter().map(|i| row(d, &ui.hub.prs.marked, i, None)));
        }
    }
    out
}

/// The PR under the cursor (not a header, not a "paused" note).
pub fn selected_pr(ui: &UiState) -> Option<(String, u64)> {
    let r = list::selected(&rows(ui), &ui.hub.prs.list)?;
    if r.header {
        return None;
    }
    let (repo, n) = r.key.rsplit_once('#')?;
    Some((repo.to_string(), n.parse().ok()?))
}

fn title_of(d: &Data, repo: &str, n: u64) -> String {
    d.neil
        .iter()
        .find(|p| p.repo == repo && p.number == n)
        .map(|p| p.title.clone())
        .or_else(|| {
            d.watched
                .iter()
                .find(|p| p.repo == repo && p.number == n)
                .map(|p| p.title.clone())
        })
        .or_else(|| {
            d.ext
                .iter()
                .find(|p| p.repo == repo && p.number == n)
                .map(|p| p.title.clone())
        })
        .unwrap_or_default()
}

fn warn(ui: &mut UiState, m: &str) -> Vec<Cmd> {
    ui.toast = Some(Toast::warn(m));
    vec![]
}

fn spawn(ui: &mut UiState, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some((repo, n)) = selected_pr(ui) else {
        return warn(ui, "Select a pull request first");
    };
    let Some(mut run) = crate::next_steps::prefilled_wizard(ctx.cfg, &repo, None) else {
        return warn(ui, "This repository is not in the config");
    };
    run.profile = Some(ui.profile.clone()).filter(|p| !p.is_empty());
    // A reference only: number and title, never comment text. Control characters go, the
    // rest is clipped; the user sees and may edit it before Enter.
    let title: String = title_of(&ui.hub.data.prs, &repo, n)
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    let note = format!("PR #{n}: {title}");
    let at_task = ctx
        .cfg
        .wizard
        .iter()
        .find(|w| w.id == run.id)
        .is_some_and(|w| {
            w.steps
                .get(run.step)
                .is_some_and(|s| s.ask == "task" && s.kind != "choice")
        });
    ui.wizard = Some(run);
    ui.input = Default::default();
    // The note waits in `follow_note` and fills the task step when it is reached (an
    // untouched note alone is not a task).
    if at_task {
        ui.input = note.as_str().into();
    }
    ui.follow_note = note;
    ui.choice = 0;
    ui.mode = Mode::Wizard;
    vec![]
}

/// `f` / `a`: only on a PR of the user's own (a Neil PR, or one they authored): a session
/// that pushes fixes must never aim at someone else's branch. The app reads GitHub off the
/// UI thread and answers with `pr_task_ready`, which opens the wizard with the text in
/// its task step: the user sees and edits it, and picks local or cloud there.
fn pr_task(ui: &mut UiState, ctx: &ReduceCtx, kind: TaskKind) -> Vec<Cmd> {
    let Some((repo, number)) = selected_pr(ui) else {
        return warn(ui, "Select a pull request first");
    };
    let d = &ui.hub.data.prs;
    let own = d.neil.iter().any(|p| p.repo == repo && p.number == number)
        || d.ext
            .iter()
            .any(|p| p.repo == repo && p.number == number && p.role == Role::Author);
    if !own {
        return warn(
            ui,
            "Only for your own pull requests: this one is for you to review",
        );
    }
    if crate::next_steps::prefilled_wizard(ctx.cfg, &repo, None).is_none() {
        return warn(ui, "This repository is not in the config");
    }
    ui.toast = Some(Toast::ok(format!("{}…", kind.reading())));
    vec![Cmd::PrTask { kind, repo, number }]
}

/// The watched PR under the cursor (a Neil PR with the same number is a Neil row).
pub(crate) fn selected_watched(ui: &UiState) -> Option<&Watched> {
    let (repo, n) = selected_pr(ui)?;
    let d = &ui.hub.data.prs;
    if d.neil.iter().any(|p| p.repo == repo && p.number == n) {
        return None;
    }
    d.watched.iter().find(|w| w.repo == repo && w.number == n)
}

fn policy_of<'a>(d: &'a Data, repo: &str) -> Option<&'a RepoPolicy> {
    d.policies.iter().find(|p| p.repo == repo)
}

fn target(w: &Watched) -> PrTarget {
    PrTarget {
        repo: w.repo.clone(),
        number: w.number,
        head: w.head_sha.clone(),
        title: w.title.clone(),
    }
}

fn confirm(ui: &mut UiState, kind: ConfirmKind) -> Vec<Cmd> {
    ui.mode = Mode::Confirm(Confirm {
        kind,
        id: SessionId::default(),
        ids: vec![],
    });
    vec![]
}

fn reasons_text(w: &Watched) -> String {
    if w.reasons.is_empty() {
        "no reason given".into()
    } else {
        w.reasons.join(", ")
    }
}

/// `shift+a`: approve the PR under the cursor, after a confirm. Never on my own PR (auto-
/// merge is offered instead), never when the policy is off, never when it is not ready.
fn approve_one(ui: &mut UiState) -> Vec<Cmd> {
    let Some(w) = selected_watched(ui) else {
        return warn(ui, "Select a watched pull request first");
    };
    let w = w.clone();
    let d = &ui.hub.data.prs;
    if w.mine {
        return warn(
            ui,
            "That is your own pull request: it is never approved here. Shift+M turns on auto-merge instead",
        );
    }
    if !policy_of(d, &w.repo).is_some_and(|p| p.approve_allowed) {
        return warn(ui, &format!("Policy: approve is off for {}", w.repo));
    }
    if !w.ready {
        let m = format!("Not ready: {}", reasons_text(&w));
        return warn(ui, &m);
    }
    if w.head_sha.is_empty() {
        return warn(ui, "The head commit is unknown: refresh first");
    }
    confirm(ui, ConfirmKind::ApprovePrs(vec![target(&w)], vec![]))
}

/// The PRs "approve all" may touch: ready, not mine, approve allowed by the policy.
/// Mine are never in it.
pub fn approvable(d: &Data) -> Vec<PrTarget> {
    let mut seen = BTreeSet::new();
    d.watched
        .iter()
        .filter(|w| w.ready && !w.mine && !w.head_sha.is_empty())
        .filter(|w| policy_of(d, &w.repo).is_some_and(|p| p.approve_allowed))
        .filter(|w| seen.insert((w.repo.clone(), w.number)))
        .map(target)
        .collect()
}

fn approve_all(ui: &mut UiState) -> Vec<Cmd> {
    let items = approvable(&ui.hub.data.prs);
    if items.is_empty() {
        return warn(ui, "Nothing to approve: no ready pull request of others");
    }
    confirm(ui, ConfirmKind::ApprovePrs(items, vec![]))
}

/// Why a watched PR cannot be approved from here; `None` when it can.
fn not_approvable(d: &Data, w: &Watched) -> Option<String> {
    if w.mine {
        return Some("your own pull request".into());
    }
    if !policy_of(d, &w.repo).is_some_and(|p| p.approve_allowed) {
        return Some(format!("policy: approve is off for {}", w.repo));
    }
    if !w.ready {
        return Some(format!("not ready: {}", reasons_text(w)));
    }
    if w.head_sha.is_empty() {
        return Some("head commit unknown".into());
    }
    None
}

/// `space`: mark / unmark the watched PR under the cursor. My own PRs are never marked.
fn toggle_mark(ui: &mut UiState) -> Vec<Cmd> {
    let Some(w) = selected_watched(ui) else {
        return warn(ui, "Only watched pull requests can be marked");
    };
    if w.mine {
        return warn(
            ui,
            "That is your own pull request: it is never approved here. Shift+M turns on auto-merge instead",
        );
    }
    let id = (w.repo.clone(), w.number);
    let m = &mut ui.hub.prs.marked;
    if !m.remove(&id) {
        m.insert(id);
    }
    vec![]
}

/// The marked PRs split into the ones a confirm may approve and the skipped ones (with the
/// reason). A mark whose PR is no longer listed is skipped as "no longer listed".
pub fn selected(d: &Data, marked: &BTreeSet<(String, u64)>) -> (Vec<PrTarget>, Vec<String>) {
    let (mut ok, mut skipped) = (vec![], vec![]);
    for (repo, n) in marked {
        match d.watched.iter().find(|w| &w.repo == repo && w.number == *n) {
            None => skipped.push(format!("{repo}#{n}: no longer listed")),
            Some(w) => match not_approvable(d, w) {
                Some(why) => skipped.push(format!("{repo}#{n}: {why}")),
                None => ok.push(target(w)),
            },
        }
    }
    (ok, skipped)
}

/// `alt+a`: approve the marked PRs, after a confirm that lists them and the skipped ones.
fn approve_selected(ui: &mut UiState) -> Vec<Cmd> {
    if ui.hub.prs.marked.is_empty() {
        return warn(ui, "Nothing marked: space marks a watched pull request");
    }
    let (ok, skipped) = selected(&ui.hub.data.prs, &ui.hub.prs.marked);
    if ok.is_empty() {
        let m = format!("Nothing to approve. Skipped: {}", skipped.join("; "));
        return warn(ui, &m);
    }
    confirm(ui, ConfirmKind::ApprovePrs(ok, skipped))
}

/// Whether `t` may still be auto-merged: a watched pull request of my own that the policy
/// lets (the check of `shift+m`, again at the commit of a stage lens).
pub fn auto_mergeable(d: &Data, t: &PrTarget) -> bool {
    (d.watched.iter())
        .find(|w| w.repo == t.repo && w.number == t.number)
        .is_some_and(|w| {
            w.mine
                && !w.head_sha.is_empty()
                && policy_of(d, &w.repo).is_some_and(|p| p.auto_merge_allowed)
        })
}

/// `shift+m`: auto-merge on my own watched PR, after a confirm.
fn auto_merge(ui: &mut UiState) -> Vec<Cmd> {
    let Some(w) = selected_watched(ui) else {
        return warn(ui, "Select a watched pull request first");
    };
    let w = w.clone();
    if !w.mine {
        return warn(ui, "Auto-merge is only for your own pull requests");
    }
    if !policy_of(&ui.hub.data.prs, &w.repo).is_some_and(|p| p.auto_merge_allowed) {
        return warn(ui, &format!("Policy: auto-merge is off for {}", w.repo));
    }
    if w.head_sha.is_empty() {
        return warn(ui, "The head commit is unknown: refresh first");
    }
    confirm(ui, ConfirmKind::AutoMergePr(target(&w)))
}

fn sha7(h: &str) -> String {
    h.chars().take(7).collect()
}

fn one(t: &PrTarget) -> String {
    format!(
        "{}#{} “{}” at {}",
        t.repo,
        t.number,
        crate::view::clip(&t.title, 60),
        sha7(&t.head)
    )
}

/// The question of `Cmd::ApprovePrs`: one PR by name, several by count and titles; marked
/// PRs that will not be approved are listed under "Skipped" with their reason.
pub fn approve_confirm(items: &[PrTarget], skipped: &[String]) -> crate::view::ConfirmView {
    const LISTED: usize = 12;
    let rule = "Neil submits an approving review with gh, only if each head is still the commit \
                shown and the PR is still ready. Nothing else is written.";
    let skip = if skipped.is_empty() {
        String::new()
    } else {
        let mut v: Vec<String> = skipped.iter().take(LISTED).cloned().collect();
        if skipped.len() > LISTED {
            v.push(format!("… and {} more", skipped.len() - LISTED));
        }
        format!("\n\nSkipped ({}):\n{}", skipped.len(), v.join("\n"))
    };
    let (title, body) = match items {
        [t] => (format!("Approve {}?", one(t)), format!("{rule}{skip}")),
        _ => {
            let mut lines: Vec<String> = items.iter().take(LISTED).map(one).collect();
            if items.len() > LISTED {
                lines.push(format!("… and {} more", items.len() - LISTED));
            }
            (
                format!("Approve {} pull requests?", items.len()),
                format!("{}\n\n{rule}{skip}", lines.join("\n")),
            )
        }
    };
    crate::view::ConfirmView {
        title,
        body,
        yes: if items.len() == 1 {
            "approve".into()
        } else {
            format!("approve {}", items.len())
        },
        danger: false,
        alt: None,
    }
}

/// The question of `Cmd::AutoMergePr`.
pub fn auto_merge_confirm(t: &PrTarget) -> crate::view::ConfirmView {
    crate::view::ConfirmView {
        title: format!("Turn on auto-merge for {}?", one(t)),
        body: "GitHub merges it once the required checks pass. Neil sets it only if the head \
               is still this commit. Nothing else is written."
            .into(),
        yes: "auto-merge".into(),
        danger: false,
        alt: None,
    }
}

fn open_url(ui: &UiState) -> Vec<Cmd> {
    selected_pr(ui)
        .and_then(|(r, n)| PrLink::new(&r, n))
        .map(Cmd::OpenPr)
        .into_iter()
        .collect()
}

/// `None`: not this view's action (the shell goes on with it).
pub fn reduce(ui: &mut UiState, a: &Action, ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    match a {
        Action::Prs(Act::Spawn) => Some(spawn(ui, ctx)),
        Action::Prs(Act::FixCi) => Some(pr_task(ui, ctx, TaskKind::FixCi)),
        Action::Prs(Act::AddressReview) => Some(pr_task(ui, ctx, TaskKind::AddressReview)),
        Action::Prs(Act::Approve) => Some(approve_one(ui)),
        Action::Prs(Act::ApproveAll) => Some(approve_all(ui)),
        Action::Prs(Act::AutoMerge) => Some(auto_merge(ui)),
        Action::Prs(Act::ToggleMark) => Some(toggle_mark(ui)),
        Action::Prs(Act::ApproveSelected) => Some(approve_selected(ui)),
        Action::Prs(Act::ToggleWatchFilter) => {
            let d = &mut ui.hub.data.prs;
            d.watch_filter = d.watch_filter.next();
            let v = d.watch_filter.name();
            ui.hub.prs.list.sel = 0;
            Some(vec![
                Cmd::HubKv(WATCH_FILTER_KEY.into(), v.into()),
                Cmd::ReloadView(VIEW),
            ])
        }
        Action::Prs(Act::ToggleScope) => {
            let d = &mut ui.hub.data.prs;
            d.external_all = !d.external_all;
            let v = if d.external_all { "1" } else { "0" };
            ui.hub.prs.list.sel = 0;
            Some(vec![
                Cmd::HubKv(SCOPE_KEY.into(), v.into()),
                Cmd::ReloadView(VIEW),
            ])
        }
        Action::OpenPr => Some(open_url(ui)),
        // A Neil PR goes to its session (the list does that); an external one to the browser.
        Action::AnswerEnter | Action::Submit => {
            let external = list::selected(&rows(ui), &ui.hub.prs.list)
                .is_some_and(|r| !r.header && r.session.is_none());
            if external {
                Some(open_url(ui))
            } else {
                super::list_reduce(ui, VIEW, &rows(ui), a, MODES)
            }
        }
        _ => super::list_reduce(ui, VIEW, &rows(ui), a, MODES),
    }
}

/// A key while a field of this view is in edit; `true` when the edit ended.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    list::edit_key(&mut ui.hub.prs.list, c, typed)
}

const MODE_NAMES: [&str; MODES] = ["attention", "by repo", "by stage", "by update"];

pub fn title(ui: &UiState) -> String {
    let n = rows(ui)
        .iter()
        .filter(|r| !r.header && !r.key.ends_with(":paused"))
        .count();
    let scope = if ui.hub.data.prs.external_all {
        "all repos"
    } else {
        "configured repos"
    };
    let watch = match ui.hub.data.prs.watch_filter {
        WatchFilter::All => String::new(),
        f => format!(" · watched: {}", f.name()),
    };
    format!(
        "PRs · {} ({n}) · {scope}{watch}",
        MODE_NAMES[ui.hub.prs.list.mode % MODES]
    )
}

/// `checks_failed` → `checks failed`. Not inlined: one copy for its many callers.
#[inline(never)]
fn words(s: &str) -> String {
    s.replace(['_', '-'], " ")
}

/// A check state in words: `failure` → `failing`.
fn checks_words(s: &str) -> String {
    match s {
        "failure" | "failed" => "failing".into(),
        "success" | "passed" => "passing".into(),
        "pending" | "running" => "running".into(),
        o => words(o),
    }
}

pub fn detail(ui: &UiState) -> Vec<String> {
    lines(ui).iter().map(DetailLine::plain).collect()
}

/// The conditions of `neil_runner::ready::not_ready`, in words, with the reason texts
/// that say each is not met.
const READY_WHEN: [(&str, &[&str]); 6] = [
    ("open and not a draft", &["not open", "draft"]),
    (
        "no merge conflicts",
        &["merge conflicts", "mergeability unknown"],
    ),
    ("up to date with its base", &["behind base"]),
    (
        "required checks pass",
        &["check(s) failing", "check(s) pending"],
    ),
    ("no changes requested", &["changes requested"]),
    ("conversations resolved", &["unresolved conversation"]),
];

/// The reasons a watched PR is not ready, as one line: `behind base · 1 required check
/// pending` (the plural made right, no `(s)`).
fn why_not(reasons: &[String]) -> String {
    let plural = |r: &str| -> String {
        let n: Option<u64> = r.split_whitespace().next().and_then(|w| w.parse().ok());
        match n {
            Some(1) => r.replace("(s)", ""),
            _ => r.replace("(s)", "s"),
        }
    };
    reasons
        .iter()
        .map(|r| plural(r))
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn lines(ui: &UiState) -> Vec<DetailLine> {
    let d = &ui.hub.data.prs;
    let Some((repo, n)) = selected_pr(ui) else {
        return vec![];
    };
    let age = |t: i64| fmt_age(d.now.saturating_sub(t).max(0) as u64);
    if let Some(p) = d.neil.iter().find(|p| p.repo == repo && p.number == n) {
        let mut v = vec![
            DetailLine::new(LineStyle::Title, p.title.clone()),
            DetailLine::new(LineStyle::Meta, format!("{repo} #{n}")),
            DetailLine::field("Stage", words(&p.stage)),
        ];
        if let Some(c) = &p.checks {
            v.push(DetailLine::field("Checks", checks_words(c)));
        }
        if let (Some(a), Some(r)) = (p.additions, p.deletions) {
            v.push(DetailLine::field("Diff", format!("+{a} −{r}")));
        }
        if let Some(h) = &p.head_ref {
            v.push(DetailLine::field("Branch", h.clone()));
        }
        if !p.session_title.is_empty() {
            v.push(DetailLine::field("Session", p.session_title.clone()));
        }
        v.extend(
            p.problems
                .iter()
                .map(|x| DetailLine::field("Problem", words(x))),
        );
        return v;
    }
    if let Some(w) = d.watched.iter().find(|p| p.repo == repo && p.number == n) {
        let mut v = vec![
            DetailLine::new(LineStyle::Title, w.title.clone()),
            DetailLine::new(LineStyle::Meta, format!("{repo} #{n}")),
            DetailLine::field("Author", w.author.clone()),
            DetailLine::field("Whose", if w.mine { "mine" } else { "someone else's" }),
        ];
        // One row: ready, or why not (282: two `Reason` rows).
        v.push(match w.reasons.is_empty() {
            true => DetailLine::field("Ready", "yes"),
            false => DetailLine::field("Why not ready", why_not(&w.reasons)),
        });
        if !w.head_sha.is_empty() {
            v.push(DetailLine::field("Head", sha7(&w.head_sha)));
        }
        if let Some(p) = policy_of(d, &repo) {
            let on = |b: bool| if b { "on" } else { "off" };
            v.push(DetailLine::field(
                "Policy",
                format!(
                    "approve {} · auto-merge {}",
                    on(p.approve_allowed),
                    on(p.auto_merge_allowed)
                ),
            ));
        } else {
            v.push(DetailLine::field("Policy", "approve off · auto-merge off"));
        }
        // B51: its checks, reviewers and files, read off the UI thread when the row is
        // selected in the PR lens (`stage::pr_pane::lens_wants`).
        v.extend(read_lines(ui, &format!("{repo}#{n}")));
        // What "ready to approve" checks, each met or not (`neil_runner::ready`).
        v.push(DetailLine::new(LineStyle::Meta, "Ready to approve when:"));
        for (cond, blocks) in READY_WHEN {
            let open = w
                .reasons
                .iter()
                .any(|r| blocks.iter().any(|b| r.contains(b)));
            let mark = if open { "○" } else { "✓" };
            v.push(DetailLine::field(mark, cond.to_string()));
        }
        return v;
    }
    match d.ext.iter().find(|p| p.repo == repo && p.number == n) {
        Some(p) => vec![
            DetailLine::new(LineStyle::Title, p.title.clone()),
            DetailLine::new(LineStyle::Meta, format!("{repo} #{n}")),
            DetailLine::field("Author", p.author.clone()),
            DetailLine::field("State", if p.draft { "draft" } else { "open" }),
            DetailLine::field("Updated", format!("{} ago", age(p.updated_at))),
        ],
        None => vec![],
    }
}

/// Checks drawn by name at most; the rest is a count.
const CHECKS_SHOWN: usize = 8;
/// Files drawn by name at most (the largest changes first); the rest is a count.
const FILES_SHOWN: usize = 5;

/// B51: the checks (failed first), the reviewers (changes requested first) and the largest
/// files of a watched PR, from its detail at the head shown (`stage::pr_pane::lens_read`).
/// Every text came from GitHub through the reader's clean and redact.
fn read_lines(ui: &UiState, id: &str) -> Vec<DetailLine> {
    use crate::stage::pr_pane::{LensRead, lens_read};
    let d = match lens_read(ui, id) {
        LensRead::Reading => return vec![DetailLine::new(LineStyle::Note, "reading checks…")],
        LensRead::Failed(why) => {
            return vec![DetailLine::new(
                LineStyle::Note,
                format!("Checks, reviewers and files not read: {why}"),
            )];
        }
        LensRead::Known(d) => d,
    };
    let mut v = vec![];
    // Checks: failing, cancelled, running, passing, skipped; by name within each.
    const BUCKETS: [(&str, &str); 5] = [
        ("fail", "failing"),
        ("cancel", "cancelled"),
        ("pending", "running"),
        ("pass", "passing"),
        ("skipping", "skipped"),
    ];
    // The rank of a bucket in `BUCKETS`; `BUCKETS.len()` for any other.
    let rank = |b: &str| {
        BUCKETS
            .iter()
            .position(|(k, _)| *k == b)
            .unwrap_or(BUCKETS.len())
    };
    if d.checks.is_empty() {
        v.push(DetailLine::field("Checks", "none reported"));
    } else {
        let ranked: Vec<(usize, &neil_core::pr_detail::PrCheck)> =
            d.checks.iter().map(|c| (rank(&c.bucket), c)).collect();
        let mut n = [0usize; BUCKETS.len() + 1];
        for (r, _) in &ranked {
            n[*r] += 1;
        }
        let mut head = String::from("Checks");
        for (i, n) in n.into_iter().enumerate() {
            if n > 0 {
                let w = BUCKETS.get(i).map_or("other", |(_, w)| w);
                head.push_str(&format!(" · {n} {w}"));
            }
        }
        v.push(DetailLine::new(LineStyle::Meta, head));
        let shown = crate::search::top_by(&ranked, CHECKS_SHOWN, |a, b| {
            (a.0, &a.1.name) < (b.0, &b.1.name)
        });
        for (r, c) in shown {
            let word = BUCKETS
                .get(r)
                .map_or_else(|| words(&c.bucket), |(_, w)| (*w).to_string());
            v.push(DetailLine::field(&word, c.name.clone()));
        }
        if d.checks.len() > CHECKS_SHOWN {
            v.push(DetailLine::new(
                LineStyle::Note,
                format!("{} more checks", d.checks.len() - CHECKS_SHOWN),
            ));
        }
    }
    // Reviewers: changes requested first, then approved, then the rest as read.
    if d.reviewers.is_empty() {
        v.push(DetailLine::field("Reviewers", "none yet"));
    } else {
        v.push(DetailLine::new(LineStyle::Meta, "Reviewers"));
        let first = |s: &str| match s {
            "CHANGES_REQUESTED" => 0,
            "APPROVED" => 1,
            _ => 2,
        };
        for pass in 0..3 {
            for x in d.reviewers.iter().filter(|x| first(&x.state) == pass) {
                v.push(DetailLine::field(&x.author, words(&x.state.to_lowercase())));
            }
        }
    }
    // Files: the count and the total, then the largest changes.
    let (add, del) = (d.files.iter()).fold((0u64, 0u64), |(a, r), f| {
        (a.saturating_add(f.additions), r.saturating_add(f.deletions))
    });
    v.push(DetailLine::new(
        LineStyle::Meta,
        format!("Files · {} · +{add} −{del}", d.files.len()),
    ));
    let size = |f: &&neil_core::pr_detail::PrFile| f.additions.saturating_add(f.deletions);
    let files: Vec<&neil_core::pr_detail::PrFile> = d.files.iter().collect();
    for f in crate::search::top_by(&files, FILES_SHOWN, |a, b| size(a) > size(b)) {
        v.push(DetailLine::field(
            &format!("+{} −{}", f.additions, f.deletions),
            f.path.clone(),
        ));
    }
    if d.files.len() > FILES_SHOWN {
        v.push(DetailLine::new(
            LineStyle::Note,
            format!("{} more files", d.files.len() - FILES_SHOWN),
        ));
    }
    v
}

pub fn inspector(ui: &UiState) -> Vec<(String, String)> {
    let d = &ui.hub.data.prs;
    let Some((repo, n)) = selected_pr(ui) else {
        return vec![];
    };
    if let Some(w) = d.watched.iter().find(|p| p.repo == repo && p.number == n)
        && !d.neil.iter().any(|p| p.repo == repo && p.number == n)
    {
        let mut v = vec![(
            "whose".into(),
            if w.mine { "mine" } else { "others" }.into(),
        )];
        // Ready, or why not: one fact, as the detail has it.
        v.push(match w.reasons.is_empty() {
            true => ("ready".into(), if w.ready { "yes" } else { "no" }.into()),
            false => ("why not ready".into(), why_not(&w.reasons)),
        });
        return v;
    }
    match d.neil.iter().find(|p| p.repo == repo && p.number == n) {
        Some(p) => vec![
            ("session".into(), p.session_title.clone()),
            (
                "age".into(),
                fmt_age(d.now.saturating_sub(p.updated_at).max(0) as u64),
            ),
            (
                "archived".into(),
                if p.archived { "yes" } else { "no" }.into(),
            ),
        ],
        None => vec![],
    }
}

pub fn error(ui: &UiState) -> Option<String> {
    matches!(ui.hub.data.prs.gh, Gh::SignedOut)
        .then(|| "GitHub CLI is not signed in. `ctrl+,` → Integrations.".to_string())
}

pub fn empty(_ui: &UiState, km: &Keymap) -> EmptyState {
    EmptyState {
        title: "No pull requests".into(),
        body: "No open pull requests. Sessions that open a PR appear here.".into(),
        hints: km
            .key_for(&Action::Refresh)
            .map(|keys| Hint {
                keys,
                label: "refresh".into(),
            })
            .into_iter()
            .collect(),
    }
}

pub fn footer(_ui: &UiState, km: &Keymap) -> Vec<Hint> {
    let mut h = super::list_hints(km, "open");
    for (a, label) in [
        (Action::Prs(Act::Spawn), "start session"),
        (Action::Prs(Act::FixCi), "fix CI"),
        (Action::Prs(Act::AddressReview), "address review"),
        (Action::OpenPr, "browser"),
        (Action::Prs(Act::ToggleScope), "scope"),
        (Action::Prs(Act::ToggleWatchFilter), "watched filter"),
        (Action::Prs(Act::Approve), "approve"),
        (Action::Prs(Act::ToggleMark), "mark"),
        (Action::Prs(Act::ApproveSelected), "approve marked"),
        (Action::Prs(Act::AutoMerge), "auto-merge"),
    ] {
        if let Some(keys) = km.key_for(&a) {
            h.push(Hint {
                keys,
                label: label.into(),
            });
        }
    }
    super::footer_with(km, h)
}

/// Tab badge: pull requests that need you.
pub fn badge(ui: &UiState) -> Option<String> {
    let n = items(&ui.hub.data.prs)
        .iter()
        .filter(|i| i.group == NEEDS_ME)
        .count();
    (n > 0).then(|| n.to_string())
}

/// Extra palette entries of this view (listed in every view).
pub fn palette(_ui: &UiState) -> Vec<(String, Action)> {
    vec![]
}

#[cfg(test)]
mod r4_tests {
    use super::*;

    /// 282: one "why not ready" line, the plural made right.
    #[test]
    fn why_not_ready_is_one_line() {
        let r = |v: &[&str]| why_not(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            r(&["behind base", "1 required check(s) pending"]),
            "behind base · 1 required check pending"
        );
        assert_eq!(
            r(&["3 required check(s) failing"]),
            "3 required checks failing"
        );
    }

    /// Every reason `neil_runner::ready` gives marks one condition of the checklist.
    #[test]
    fn each_reason_marks_a_condition() {
        use neil_runner::ready::NotReady::*;
        for n in [
            NotOpen,
            Draft,
            Conflicts,
            MergeUnknown,
            Behind,
            ChecksFailing(2),
            ChecksPending(1),
            ChangesRequested,
            Unresolved(3),
        ] {
            let l = n.label();
            let hits = (READY_WHEN.iter())
                .filter(|(_, b)| b.iter().any(|b| l.contains(b)))
                .count();
            assert_eq!(hits, 1, "{l}");
        }
    }
}
