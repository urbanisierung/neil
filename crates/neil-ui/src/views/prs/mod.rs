//! PRs view (plan 3 §3.3): Neil's own pull requests (the board's, archived sessions with an
//! open PR included) next to the open PRs the signed-in user authored or must review, which
//! the app polls with `gh search prs` (`apps/neil-desktop/src/hub/prs.rs`). A PR that is a
//! Neil PR is listed once, under the Neil group. Read-only, plus "start a session".
use super::list::{self, Row};
use super::{DetailLine, LineStyle};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::{Mode, PrLink, Toast, UiState, fmt_age};
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};
use neil_core::{Light, SessionId};
use std::collections::BTreeSet;

pub const VIEW: ViewId = ViewId::Prs;

/// `ui_kv` key of the scope toggle (`"1"`: everything `gh` can see).
pub const SCOPE_KEY: &str = "prs.external_all";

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
];

/// What this view keeps for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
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
        })
        .collect();
    let neil: BTreeSet<(String, u64)> = d.neil.iter().map(|p| (p.repo.clone(), p.number)).collect();
    let mut seen = BTreeSet::new();
    for e in &d.ext {
        let id = (e.repo.clone(), e.number);
        if neil.contains(&id) || !seen.insert(id) {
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
        });
    }
    out
}

fn newest_first(v: &mut [&Item]) {
    v.sort_by(|a, b| {
        b.updated
            .cmp(&a.updated)
            .then_with(|| a.repo.cmp(&b.repo))
            .then(a.number.cmp(&b.number))
    });
}

fn group_title(g: &str) -> &'static str {
    match g {
        NEEDS_ME => "NEEDS ME",
        WAITING => "WAITING",
        MINE => "MINE, NOT FROM NEIL",
        _ => "REVIEW REQUESTED",
    }
}

fn row(i: &Item, group: Option<&str>) -> Row {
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
            for g in [NEEDS_ME, WAITING, MINE, REVIEW] {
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
                out.push(header(g, group_title(g), v.len()));
                out.extend(v.iter().map(|i| row(i, Some(g))));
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
            let repos: BTreeSet<&str> = all.iter().map(|i| i.repo.as_str()).collect();
            for r in repos {
                let mut v: Vec<&Item> = all.iter().filter(|i| i.repo == r).collect();
                newest_first(&mut v);
                let k = format!("repo:{r}");
                out.push(header(&k, r, v.len()));
                out.extend(v.iter().map(|i| row(i, Some(&k))));
            }
        }
        2 => {
            const ORDER: [&str; 4] = ["draft", "open", "review", "approved"];
            let stages: BTreeSet<&str> = all.iter().map(|i| i.stage.as_str()).collect();
            let mut order: Vec<&str> = ORDER.into_iter().filter(|s| stages.contains(s)).collect();
            order.extend(stages.iter().filter(|s| !ORDER.contains(s)));
            for s in order {
                let mut v: Vec<&Item> = all.iter().filter(|i| i.stage == s).collect();
                newest_first(&mut v);
                let k = format!("stage:{s}");
                out.push(header(&k, &s.to_uppercase(), v.len()));
                out.extend(v.iter().map(|i| row(i, Some(&k))));
            }
        }
        _ => {
            let mut v: Vec<&Item> = all.iter().collect();
            newest_first(&mut v);
            out.extend(v.iter().map(|i| row(i, None)));
        }
    }
    out
}

/// The PR under the cursor (not a header, not a "paused" note).
fn selected_pr(ui: &UiState) -> Option<(String, u64)> {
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
    format!(
        "PRs · {} ({n}) · {scope}",
        MODE_NAMES[ui.hub.prs.list.mode % MODES]
    )
}

/// `checks_failed` → `checks failed`.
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

pub fn inspector(ui: &UiState) -> Vec<(String, String)> {
    let d = &ui.hub.data.prs;
    let Some((repo, n)) = selected_pr(ui) else {
        return vec![];
    };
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
