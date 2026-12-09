//! Brief v1 (UI redesign round 3, §3.3): the center for a session without a live terminal
//! here. Pure: a function of the board row, the detail already loaded and the lists the
//! detail loader adds later ([`Lists`]). No model call, no I/O.
//!
//! Order on screen: header, verdict (or the QUESTION card), action row, blocks. A block
//! without data is not drawn (D10, D17).
use crate::{
    keymap::{Action, Keymap},
    model::{PrInfo, SessionDetail, fmt_age},
    view::{Choice, TimelineItem, clip, cloud_live, timeline},
};
use neil_board::SessionView;
use neil_core::{Event, Location, SessionId};

/// What the center shows (§3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CenterKind {
    /// A local session whose terminal is hosted here.
    Terminal,
    /// A session without a live terminal: verdict and blocks.
    Brief,
    /// A section head, more line, ready line, fold, group head or marks (WP7).
    Table,
    /// Nothing selected.
    Zero,
}

/// The center kind of a selection. `table`: the selection is a rail line, not a session.
pub fn center_kind(selected: bool, terminal: bool, table: bool) -> CenterKind {
    match (table, selected, terminal) {
        (true, ..) => CenterKind::Table,
        (_, false, _) => CenterKind::Zero,
        (_, true, true) => CenterKind::Terminal,
        (_, true, false) => CenterKind::Brief,
    }
}

/// The brief's reading of a session, most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Waits for an answer. `channel`: Neil can send it (a terminal hosted here).
    Asks {
        channel: bool,
    },
    CiFailed,
    Ready,
    Merged,
    /// A local session that has ended.
    Exited,
    Moving,
    Quiet,
    Starting,
}

/// Lists the detail loader fills (round 3 WP6). Empty until it lands: the blocks are then
/// not drawn and the verdict uses the board facts only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists {
    /// Newest first: (age, subject, short sha).
    pub commits: Vec<(String, String, String)>,
    /// Unix seconds of each commit, parallel to `commits` (0: unknown). Empty when the
    /// times were not loaded. The stage's Commits block shows the time (stage-spec §7.2).
    pub commit_at: Vec<i64>,
    /// Commits the branch is ahead in total (`None`: unknown).
    pub ahead: Option<u32>,
    /// Commits in the last hour (`None`: unknown).
    pub last_hour: Option<u32>,
    /// (path, additions, deletions), largest change first.
    pub files: Vec<(String, u64, u64)>,
    /// Files changed in total (`None`: unknown).
    pub files_total: Option<u32>,
    /// The session's own summary lines (claude.ai recap).
    pub recap: Vec<String>,
    /// Lines added and removed over all changed files (`None`: sum the rows shown).
    pub add_del: Option<(u64, u64)>,
    /// Where the detail load stands (the lists stay empty until it is `Idle` with data).
    pub load: Load,
}

/// State of the detail load for the selected session (WP6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Load {
    /// Nothing to load, or loaded: the lists say what there is.
    #[default]
    Idle,
    /// Under way: static skeleton rows keep the height (§5.6).
    Loading,
    /// Failed: one yellow block names the cause; the other blocks stay.
    Failed(String),
}

/// The newest claude.ai recap of a cloud session (from its `session.cloud_status`
/// events), split into sentences; empty when it has none.
pub fn recap_of(events: &[Event]) -> Vec<String> {
    let Some(text) = events
        .iter()
        .rev()
        .filter(|e| e.kind == "session.cloud_status")
        .find_map(|e| {
            e.data["recap"]
                .as_str()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
        })
    else {
        return vec![];
    };
    let mut out = vec![];
    let mut cur = String::new();
    for w in text.split_whitespace() {
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
        if w.ends_with(['.', '!', '?']) && cur.len() > 24 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .take(RECAP_LINES)
        .map(|l| clip(&l, 200))
        .collect()
}

/// Most recap lines the brief shows.
pub const RECAP_LINES: usize = 4;

impl Lists {
    /// The detail loader's lists (WP6), newest commit first, largest file change first.
    pub fn from_detail(l: &neil_core::detail::Lists, now: i64) -> Self {
        let mut commits = l.commits.clone();
        commits.sort_by_key(|c| std::cmp::Reverse(c.at));
        let mut files = l.files.clone();
        files.sort_by_key(|f| std::cmp::Reverse(f.additions as u64 + f.deletions as u64));
        let cap = |n: u64| n.min(u32::MAX as u64) as u32;
        Self {
            last_hour: (l.commits.len() as u64 >= l.total_commits.min(50)).then(|| {
                cap(l
                    .commits
                    .iter()
                    .filter(|c| c.at > 0 && now - c.at <= 3600)
                    .count() as u64)
            }),
            commit_at: commits.iter().map(|c| c.at).collect(),
            commits: commits
                .into_iter()
                .map(|c| {
                    let age = if c.at > 0 {
                        fmt_age((now - c.at).max(0) as u64)
                    } else {
                        String::new()
                    };
                    (age, c.subject, c.sha7)
                })
                .collect(),
            ahead: Some(cap(l.total_commits)),
            files: files
                .into_iter()
                .map(|f| (f.path, f.additions as u64, f.deletions as u64))
                .collect(),
            files_total: Some(cap(l.total_files)),
            recap: vec![],
            add_del: Some((l.additions, l.deletions)),
            load: Load::Idle,
        }
    }
}

/// Rows per list (COMMITS, FILES) the brief draws: 5 under 1600 px (D9). The wide layout
/// shows [`LIST_ROWS_WIDE`].
pub const LIST_ROWS: usize = neil_core::detail::SKELETON_COMMITS;
/// Rows per list side by side at 1600 px and up (D9).
pub const LIST_ROWS_WIDE: usize = 9;

/// One block of the brief, in screen order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Recap(Vec<String>),
    Commits {
        rows: Vec<(String, String, String)>,
        total: u32,
    },
    Files {
        rows: Vec<(String, u64, u64)>,
        total: u32,
        add: u64,
        del: u64,
    },
    Checks(Checks),
    /// What "fix CI…" puts into the wizard (D21).
    FixCiSends(String),
    /// The 3 events before the session asked.
    BeforeItAsked(Vec<TimelineItem>),
    /// The last lines of an ended local session's terminal.
    Scrollback(Vec<String>),
    /// COMMITS and FILES while they load: static rows, same height (WP6).
    ListsLoading {
        commits: usize,
        files: usize,
    },
    /// The commits-and-files load failed: the cause, in yellow (WP6).
    ListsFailed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    /// The first failed check, when one failed.
    pub failed: Option<String>,
    /// Its first error lines (at most 2).
    pub lines: Vec<String>,
    /// Failed checks after the first.
    pub more_failed: Vec<String>,
    /// Passed checks (names when known).
    pub passed: Vec<String>,
    /// Passed count when names are unknown.
    pub passed_count: u32,
}

/// One answer option of the QUESTION card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QOption {
    pub n: u8,
    pub label: String,
    /// Selected, not sent (D1).
    pub picked: bool,
}

/// The QUESTION card (§3.5: nothing selected, selected, cannot answer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub options: Vec<QOption>,
    /// Neil can send the answer (a terminal hosted here).
    pub channel: bool,
    /// The free-text line (`i`), when Neil can send.
    pub typed: bool,
}

/// The header line (44 px): mark, title, chip, meta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub light: neil_core::Light,
    pub title: String,
    pub chip: String,
    /// `tag-red`, `tag-yellow`, or "" (neutral).
    pub chip_tone: &'static str,
    /// `repo · where · watch-only · #PR`.
    pub meta: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BriefView {
    pub state: State,
    pub header: Header,
    pub verdict: Option<String>,
    pub question: Option<Question>,
    /// First = primary (`Enter`).
    pub actions: Vec<Choice>,
    pub blocks: Vec<Block>,
}

/// An answer option picked on the QUESTION card and not sent yet (D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A numbered option.
    Option(u8),
    /// The prompt's own default (a prompt without numbers).
    Default,
}

/// The newest pull request of a session, if any.
pub(crate) fn newest_pr(d: &SessionDetail) -> Option<&PrInfo> {
    d.prs.iter().max_by_key(|p| p.updated_at)
}

fn merged(p: &PrInfo) -> bool {
    p.stage == "merged"
}

fn ci_failed(p: &PrInfo) -> bool {
    !merged(p) && p.stage != "closed" && p.checks.as_deref() == Some("failure")
}

fn ready(p: &PrInfo) -> bool {
    !merged(p)
        && p.stage != "closed"
        && p.draft != Some(true)
        && p.checks.as_deref() == Some("success")
}

/// How a session reads in the brief.
pub fn state(v: &SessionView, d: &SessionDetail, live: bool) -> State {
    let pr = newest_pr(d);
    if matches!(v.facts.state.as_str(), "needs_me" | "cloud_waiting") {
        return State::Asks { channel: live };
    }
    if pr.is_some_and(ci_failed) {
        return State::CiFailed;
    }
    if pr.is_some_and(merged) {
        return State::Merged;
    }
    if pr.is_some_and(ready) {
        return State::Ready;
    }
    if cloud_live(v).is_none()
        && v.location == Location::Local
        && crate::next_steps::ended(&v.facts.status)
    {
        return State::Exited;
    }
    match v.facts.status.as_str() {
        "queued" | "spawning" => return State::Starting,
        "running" if cloud_live(v).is_none() => return State::Moving,
        _ => {}
    }
    match cloud_live(v) {
        Some("busy" | "active") => State::Moving,
        _ => State::Quiet,
    }
}

/// Newest `session.cloud_activity` of the session: (commits, last commit time, branch).
fn activity(events: &[Event]) -> Option<(u32, i64, Option<String>)> {
    let e = events
        .iter()
        .rev()
        .find(|e| e.kind == "session.cloud_activity")?;
    let n = e.data["commits"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
    let at = e.data["last_commit_at"].as_i64().unwrap_or(0);
    let br = e.data["branch"]
        .as_str()
        .filter(|b| !b.is_empty())
        .map(str::to_string);
    Some((n, at, br))
}

/// Commits the session's branch is ahead: the loader's count, else discovery's.
fn ahead(d: &SessionDetail, l: &Lists) -> Option<u32> {
    l.ahead.or_else(|| activity(&d.events).map(|a| a.0))
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Facts the verdict templates read. Built from board facts only (§3.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerdictFacts {
    pub ahead: Option<u32>,
    pub last_hour: Option<u32>,
    pub pr: Option<u64>,
    /// Stage words of the PR ("open", "draft"...).
    pub pr_stage: String,
    pub checks_total: Option<u32>,
    pub checks_failed: Option<u32>,
    pub add: Option<u64>,
    pub del: Option<u64>,
    pub files: Option<u32>,
    /// Seconds since the PR changed (merged at).
    pub pr_age: u64,
    /// Seconds since the session's last output.
    pub idle: u64,
    /// The session itself is still working.
    pub moving: bool,
    /// Ended local: exit code and run time.
    pub exit_code: Option<i64>,
    pub ran_secs: Option<u64>,
}

/// "41 min", "2 h 5 min", "3 d".
pub fn span(secs: u64) -> String {
    match secs {
        0..60 => "under a minute".into(),
        60..3600 => format!("{} min", secs / 60),
        3600..86400 if secs % 3600 / 60 == 0 => format!("{} h", secs / 3600),
        3600..86400 => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
        _ => format!("{} d", secs / 86400),
    }
}

/// The verdict (D8): what is open and whether you must act. Never repeats the chip.
/// `None` for a question (the card is the first line).
pub fn verdict(s: State, f: &VerdictFacts) -> Option<String> {
    let pr = f.pr.map(|n| format!("#{n}")).unwrap_or_default();
    Some(match s {
        State::Asks { .. } => return None,
        State::CiFailed => {
            let who = if f.moving {
                "The session is working."
            } else {
                "The session is idle and does not know."
            };
            match (f.checks_failed, f.checks_total) {
                (Some(x), Some(t)) if t > 0 => {
                    format!(
                        "{x} of {} failed on {pr}. {who}",
                        plural(t as u64, "check", "checks")
                    )
                }
                _ => format!("Checks failed on {pr}. {who}"),
            }
        }
        State::Ready => {
            let mut t = format!("{pr} is ready for review");
            let mut parts = vec![];
            if let Some(n) = f.checks_total.filter(|n| *n > 0) {
                parts.push(format!("{n} checks ok"));
            }
            if let (Some(a), Some(d)) = (f.add, f.del) {
                let files = f
                    .files
                    .map(|n| format!(" in {}", plural(n as u64, "file", "files")))
                    .unwrap_or_default();
                parts.push(format!("+{a} −{d}{files}"));
            }
            if !parts.is_empty() {
                t.push_str(": ");
                t.push_str(&parts.join(", "));
            }
            t.push('.');
            t
        }
        State::Merged => format!("{pr} merged {} ago. Safe to archive.", fmt_age(f.pr_age)),
        State::Exited => {
            let ran = f
                .ran_secs
                .map(|s| format!(" after {}", span(s)))
                .unwrap_or_default();
            match f.exit_code {
                Some(0) | None => format!("Ended ok{ran}."),
                Some(c) => format!("Ended with exit code {c}{ran}."),
            }
        }
        State::Moving => match f.last_hour {
            Some(n) if n > 0 => format!(
                "Working. {} in the last hour.",
                plural(n as u64, "commit", "commits")
            ),
            _ => "Working.".into(),
        },
        State::Starting => "Starting. The terminal attaches when the session runs.".into(),
        State::Quiet => match (f.pr, f.ahead) {
            (Some(_), _) => format!("{pr} is {}. Nothing waits for you.", f.pr_stage),
            (None, Some(n)) if n > 0 => format!(
                "{} ahead of main, no pull request. Nothing waits for you.",
                plural(n as u64, "commit", "commits")
            ),
            _ => format!("No commits yet. Last output {} ago.", fmt_age(f.idle)),
        },
    })
}

/// Board and detail facts for [`verdict`].
pub fn verdict_facts(v: &SessionView, d: &SessionDetail, l: &Lists, s: State) -> VerdictFacts {
    let pr = newest_pr(d);
    let (runs_failed, runs_total) = pr
        .map(|p| {
            let failed = p
                .check_runs
                .iter()
                .filter(|(_, b)| matches!(b.as_str(), "fail" | "cancel"))
                .count() as u32;
            (failed, p.check_runs.len() as u32)
        })
        .unwrap_or_default();
    let spawned = d.events.iter().find(|e| e.kind == "session.spawned");
    let exited = d.events.iter().rev().find(|e| e.kind == "session.exited");
    VerdictFacts {
        ahead: ahead(d, l),
        last_hour: l.last_hour,
        pr: pr.map(|p| p.number),
        pr_stage: pr.map(|p| p.stage.replace('_', " ")).unwrap_or_default(),
        checks_total: (runs_total > 0).then_some(runs_total),
        checks_failed: if runs_total > 0 {
            Some(runs_failed)
        } else {
            pr.and_then(|p| p.checks_failing)
        },
        add: pr.and_then(|p| p.additions),
        del: pr.and_then(|p| p.deletions),
        files: l.files_total,
        pr_age: pr.map_or(0, |p| (d.now - p.updated_at).max(0) as u64),
        idle: v.facts.age_secs,
        moving: matches!(cloud_live(v), Some("busy" | "active"))
            || (v.facts.status == "running" && cloud_live(v).is_none()),
        exit_code: exited.and_then(|e| e.data["code"].as_i64()),
        ran_secs: match (spawned, exited) {
            (Some(a), Some(b)) => Some((b.ts - a.ts).whole_seconds().max(0) as u64),
            _ => None,
        }
        .filter(|_| s == State::Exited),
    }
}

/// The header chip: the state word and its age ("quiet 18m", "asks · 12m").
fn chip(s: State, v: &SessionView, d: &SessionDetail) -> (String, &'static str) {
    let age = fmt_age(v.facts.age_secs);
    match s {
        State::Asks { .. } => (format!("asks · {age}"), "tag-red"),
        State::CiFailed => {
            let at = d
                .events
                .iter()
                .rev()
                .find(|e| e.kind == "pr.checks_failed")
                .map_or(v.facts.age_secs, |e| {
                    (d.now - e.ts.unix_timestamp()).max(0) as u64
                });
            (format!("CI failed {}", fmt_age(at)), "tag-yellow")
        }
        State::Ready => ("ready".into(), ""),
        State::Merged => ("merged".into(), ""),
        State::Exited => ("ended".into(), ""),
        State::Moving => (format!("working {age}"), ""),
        State::Quiet => (format!("quiet {age}"), ""),
        State::Starting => ("starting".into(), ""),
    }
}

fn header_of(s: State, v: &SessionView, d: &SessionDetail) -> Header {
    let (chip, chip_tone) = chip(s, v, d);
    let mut meta: Vec<String> = vec![];
    if let Some(r) = &v.facts.repo {
        meta.push(r.clone());
    }
    meta.push(v.location.to_string());
    let pr = v
        .prs
        .first()
        .map(|p| p.number)
        .or(newest_pr(d).map(|p| p.number));
    // Watch-only: Neil did not start it and hosts no terminal for it (D4: a word, not a mark).
    if v.discovered && !matches!(s, State::Asks { channel: true }) && pr.is_none() {
        meta.push("watch-only".into());
    }
    if let Some(n) = pr {
        meta.push(format!("#{n}"));
    }
    Header {
        light: v.facts.light,
        title: v.title.clone(),
        chip,
        chip_tone,
        meta: meta.join(" · "),
    }
}

/// The CHECKS block of the newest PR (WP9): failed first with its first error lines (from
/// the `pr.checks_failed` event), passed in one line.
pub fn checks(d: &SessionDetail) -> Option<Checks> {
    let p = newest_pr(d)?;
    let mut c = Checks::default();
    let ev = d
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "pr.checks_failed" && e.data["number"].as_u64() == Some(p.number));
    let red = neil_runner::Redactor::default();
    if let Some(e) = ev {
        c.failed = e.data["check"].as_str().map(|s| clip(s, 80));
        c.lines = e.data["lines"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|l| l.as_str())
                    .take(2)
                    .map(|l| clip(&red.redact(l), 120))
                    .collect()
            })
            .unwrap_or_default();
    }
    for (name, bucket) in &p.check_runs {
        match bucket.as_str() {
            "fail" | "cancel" if c.failed.is_none() => c.failed = Some(name.clone()),
            "fail" | "cancel" if c.failed.as_deref() != Some(name) => {
                c.more_failed.push(name.clone())
            }
            "pass" => c.passed.push(name.clone()),
            _ => {}
        }
    }
    if c.failed.is_none() && p.checks.as_deref() == Some("failure") {
        c.failed = Some(match p.checks_failing {
            Some(n) if n > 1 => format!("{n} checks"),
            _ => "a check".into(),
        });
    }
    (c.failed.is_some() || !c.passed.is_empty()).then_some(c)
}

/// What "fix CI…" puts into the wizard, in words (D21). The wizard shows the text itself.
pub const FIX_CI_SENDS: &str = "The failing check names, the end of the failed log and the \
run link, as the task of a new session on this repository. The wizard shows the text; you \
confirm it first.";

fn add(out: &mut Vec<Choice>, km: &Keymap, a: Action, label: &str) {
    if let Some(keys) = km.key_for(&a) {
        out.push(Choice {
            keys,
            label: label.into(),
            action: a,
            primary: false,
        });
    }
}

/// The primary choice: always on `Enter` (D1: it never sends on the first press).
fn primary(label: &str) -> Choice {
    Choice {
        keys: "Enter".into(),
        label: label.into(),
        action: Action::AnswerEnter,
        primary: true,
    }
}

/// What `Enter` does on a brief that shows no question. Resolved by the reducer to an
/// existing path (a wizard, a confirm, a browser page); nothing is sent to a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Primary {
    /// GitHub's own "open a pull request" form for the branch (nothing is written by Neil).
    CreatePr { repo: String, branch: String },
    /// The fix-CI wizard (existing `PrTask`): the text is shown and confirmed there.
    FixCi { repo: String, number: u64 },
    /// An existing action (open PR, follow-up, archive…).
    Act(Action),
}

/// The branch of a session: discovery's, else the newest PR's head.
pub fn branch(v: &SessionView, d: &SessionDetail) -> Option<String> {
    v.branch
        .clone()
        .or_else(|| activity(&d.events).and_then(|a| a.2))
        .or_else(|| newest_pr(d).and_then(|p| p.head_ref.clone()))
}

/// What the detail loader reads for one session (WP6). Read-only either way.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DetailTarget {
    /// A cloud session's branch, compared with its repository's default branch on GitHub.
    Cloud {
        profile: String,
        repo: String,
        branch: String,
    },
    /// An ended local session's working tree (`git status`). The directory never leaves
    /// this machine.
    Local { dir: String },
}

/// The detail target of a briefed session: a cloud (or discovered) session with a repo and a
/// branch, or an ended local session with a working directory. `None`: nothing to load.
pub fn detail_target(v: &SessionView, d: &SessionDetail) -> Option<DetailTarget> {
    let cloud = v.location == Location::Cloud || v.discovered;
    if cloud {
        let repo = v.facts.repo.clone().filter(|r| r.contains('/'))?;
        let branch = branch(v, d).filter(|b| !b.is_empty())?;
        return Some(DetailTarget::Cloud {
            profile: v.profile.clone(),
            repo,
            branch,
        });
    }
    let dir = v.work_dir.clone().filter(|w| !w.is_empty())?;
    crate::next_steps::ended(&v.facts.status).then_some(DetailTarget::Local { dir })
}

/// The primary of a brief with its button label, by state (§3.3 table).
pub fn primary_of(
    s: State,
    v: &SessionView,
    d: &SessionDetail,
    cfg: &neil_core::config::Config,
) -> Option<(Primary, String)> {
    let pr = newest_pr(d);
    match s {
        State::Asks { .. } | State::Starting => None,
        State::CiFailed => {
            let p = pr?;
            crate::next_steps::prefilled_wizard(cfg, &p.repo, None)?;
            Some((
                Primary::FixCi {
                    repo: p.repo.clone(),
                    number: p.number,
                },
                "fix CI…".into(),
            ))
        }
        State::Ready => Some((Primary::Act(Action::OpenPr), "open PR".into())),
        State::Merged => Some((Primary::Act(Action::Archive), "archive…".into())),
        State::Exited => {
            let steps = crate::next_steps::next_steps(v, &d.prs, &Keymap::defaults(), cfg);
            let c = steps
                .buttons
                .iter()
                .find(|c| c.primary)
                .or(steps.buttons.first())?;
            Some((Primary::Act(c.action.clone()), c.label.clone()))
        }
        State::Moving | State::Quiet => {
            if pr.is_some() {
                return Some((Primary::Act(Action::OpenPr), "open PR".into()));
            }
            let repo = v.facts.repo.clone()?;
            let branch = branch(v, d)?;
            ahead(d, &Lists::default()).filter(|n| *n > 0)?;
            Some((Primary::CreatePr { repo, branch }, "create PR…".into()))
        }
    }
}

/// The QUESTION card. `screen`: the terminal text, when hosted here.
fn question(v: &SessionView, screen: Option<&str>, channel: bool, pick: Option<Pick>) -> Question {
    let d = screen.and_then(crate::decision::extract);
    let text = d
        .as_ref()
        .map(|d| d.question.clone())
        .filter(|q| !q.is_empty())
        .unwrap_or_else(|| {
            if v.location == Location::Cloud || v.discovered {
                "This session waits for you on claude.ai.".into()
            } else {
                "This session is waiting for your answer.".into()
            }
        });
    let options = d
        .map(|d| {
            d.options
                .into_iter()
                .filter(|o| (1..=9).contains(&o.number))
                .map(|o| QOption {
                    n: o.number,
                    label: o
                        .label
                        .split_once(". ")
                        .map_or(o.label.clone(), |(_, r)| r.to_string()),
                    picked: channel && pick == Some(Pick::Option(o.number)),
                })
                .collect()
        })
        .unwrap_or_default();
    Question {
        text,
        options,
        channel,
        typed: channel,
    }
}

/// Inputs of [`brief`] that are not the session itself.
pub struct Ctx<'a> {
    pub km: &'a Keymap,
    pub cfg: &'a neil_core::config::Config,
    pub lists: &'a Lists,
    /// Terminal text, when the terminal is hosted here.
    pub screen: Option<&'a str>,
    /// The terminal is hosted here (an answer can be sent).
    pub live: bool,
    /// The answer option selected and not sent, for this session.
    pub pick: Option<Pick>,
}

/// The brief of a session.
pub fn brief(v: &SessionView, d: &SessionDetail, c: &Ctx) -> BriefView {
    let s = state(v, d, c.live);
    let f = verdict_facts(v, d, c.lists, s);
    let mut actions = vec![];
    let mut blocks = vec![];
    let mut q = None;
    let km = c.km;
    let cloud = v.location == Location::Cloud || v.discovered;
    match s {
        State::Asks { channel } => {
            let card = question(v, c.screen, channel, c.pick);
            if channel {
                let label = match c.pick {
                    Some(Pick::Option(n)) => format!("send “{n}”"),
                    Some(Pick::Default) => "send the default".into(),
                    None if card.options.is_empty() => "select the default".into(),
                    None => "select the first option".into(),
                };
                actions.push(primary(&label));
                if c.pick.is_some() {
                    add(&mut actions, km, Action::Cancel, "cancel");
                }
            } else if cloud {
                actions.push(Choice {
                    primary: true,
                    ..choice(km, Action::OpenClaude, "answer on claude.ai")
                });
            }
            if channel || !cloud {
                add(&mut actions, km, Action::OpenClaude, "answer on claude.ai");
            }
            if !channel && v.cloud_session_id.is_some() {
                add(&mut actions, km, Action::CloudAttach, "run locally…");
            }
            add(&mut actions, km, Action::Snooze, "snooze");
            actions.retain(|a| !(a.action == Action::OpenClaude && !cloud));
            q = Some(card);
            let before: Vec<TimelineItem> = timeline(&d.events, d.now, 4)
                .into_iter()
                .skip(1)
                .take(3)
                .collect();
            if !before.is_empty() {
                blocks.push(Block::BeforeItAsked(before));
            }
        }
        _ => {
            if let Some((_, label)) = primary_of(s, v, d, c.cfg) {
                actions.push(primary(&label));
            }
            let first = actions.first().map(|a| a.label.clone()).unwrap_or_default();
            match s {
                State::CiFailed => add(&mut actions, km, Action::OpenPr, "open PR"),
                State::Exited => {
                    for b in crate::next_steps::next_steps(v, &d.prs, km, c.cfg).buttons {
                        if b.label != first {
                            actions.push(Choice {
                                primary: false,
                                ..b
                            });
                        }
                    }
                }
                _ => {}
            }
            if cloud && v.cloud_session_id.is_some() {
                add(&mut actions, km, Action::OpenClaude, "open on claude.ai");
            }
            if matches!(s, State::Quiet | State::Moving) && v.cloud_session_id.is_some() {
                add(&mut actions, km, Action::CloudAttach, "run locally…");
            }
            match s {
                State::CiFailed => add(&mut actions, km, Action::Snooze, "snooze"),
                State::Exited | State::Starting => {}
                _ if !v.archived => add(&mut actions, km, Action::Archive, "archive"),
                _ => {}
            }
        }
    }
    // Blocks, in the §3.3 order per state.
    let l = c.lists;
    let recap = (!l.recap.is_empty()).then(|| Block::Recap(l.recap.clone()));
    let commits = (!l.commits.is_empty()).then(|| Block::Commits {
        rows: l.commits.clone(),
        total: l.ahead.unwrap_or(l.commits.len() as u32),
    });
    let (add, del) = l.add_del.unwrap_or_else(|| {
        (
            l.files.iter().map(|f| f.1).sum(),
            l.files.iter().map(|f| f.2).sum(),
        )
    });
    let files = (!l.files.is_empty()).then(|| Block::Files {
        rows: l.files.clone(),
        total: l.files_total.unwrap_or(l.files.len() as u32),
        add,
        del,
    });
    // While loading or after a failure there are no lists: one block holds their place.
    let pending = |commits: usize, files: usize| match &l.load {
        Load::Idle => None,
        Load::Loading => Some(Block::ListsLoading { commits, files }),
        Load::Failed(c) => Some(Block::ListsFailed(c.clone())),
    };
    let both = LIST_ROWS;
    match s {
        State::CiFailed => {
            if let Some(ch) = checks(d) {
                blocks.push(Block::Checks(ch));
            }
            if actions.first().is_some_and(|a| a.label == "fix CI…") {
                blocks.push(Block::FixCiSends(FIX_CI_SENDS.into()));
            }
            if let Some(Block::Commits { rows, total }) = commits {
                blocks.push(Block::Commits {
                    rows: rows.into_iter().take(3).collect(),
                    total,
                });
            } else {
                blocks.extend(pending(3, 0));
            }
        }
        State::Ready => {
            blocks.extend(checks(d).map(Block::Checks));
            if files.is_none() && commits.is_none() {
                blocks.extend(pending(both, both));
            }
            blocks.extend(files);
            blocks.extend(commits);
        }
        State::Exited => {
            if files.is_none() {
                blocks.extend(pending(0, both));
            }
            blocks.extend(files);
            let lines: Vec<String> = c
                .screen
                .map(|t| {
                    let all: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
                    let from = all.len().saturating_sub(12);
                    all[from..].iter().map(|l| clip(l, 160)).collect()
                })
                .unwrap_or_default();
            if !lines.is_empty() {
                blocks.push(Block::Scrollback(lines));
            }
        }
        State::Asks { .. } => {}
        _ => {
            blocks.extend(recap);
            if files.is_none() && commits.is_none() {
                blocks.extend(pending(both, both));
            }
            blocks.extend(commits);
            blocks.extend(files);
        }
    }
    BriefView {
        state: s,
        header: header_of(s, v, d),
        verdict: verdict(s, &f),
        question: q,
        actions,
        blocks,
    }
}

fn choice(km: &Keymap, a: Action, label: &str) -> Choice {
    Choice {
        keys: km.key_for(&a).unwrap_or_default(),
        label: label.into(),
        action: a,
        primary: false,
    }
}

/// The brief applies to this selection: no terminal of it is shown here (§3.3). A local
/// session whose terminal runs here keeps the terminal.
pub fn applies(v: &SessionView, live: bool, local_shell: bool) -> bool {
    if local_shell {
        return false;
    }
    let ended_local = v.location == Location::Local
        && cloud_live(v).is_none()
        && crate::next_steps::ended(&v.facts.status);
    ended_local || !live
}

/// Inspector facts of a brief (§3.4, D17): Branch, Started (or First seen), Parent, Asked — only rows with a
/// value.
pub fn facts(
    v: &SessionView,
    d: &SessionDetail,
    parent: Option<&str>,
    asked: Option<String>,
) -> Vec<(String, String)> {
    let mut out = vec![];
    if let Some(b) = branch(v, d) {
        out.push(("Branch".into(), b));
    }
    // The oldest event is the start only when it is the spawn; otherwise it is where Neil's
    // record begins (a session Neil adopted or found), and "Started 1m ago" on a session
    // that asked 25 minutes ago would be false (B6).
    // The oldest by time, not by id: an event can be written later with an earlier time
    // (a question found on the first screen), and the session was there then.
    if let Some(e) = d.events.iter().min_by_key(|e| e.ts) {
        let label = if e.kind == "session.spawned" {
            "Started"
        } else {
            "First seen"
        };
        out.push((
            label.into(),
            format!(
                "{} ago",
                fmt_age((d.now - e.ts.unix_timestamp()).max(0) as u64)
            ),
        ));
    }
    if let Some(p) = parent.filter(|p| !p.is_empty()) {
        out.push(("Parent".into(), clip(p, 40)));
    }
    if let Some(a) = asked {
        out.push(("Asked".into(), a));
    }
    out
}

/// The session the pick belongs to is still selected and still asks: otherwise it is gone.
pub fn pick_for(pick: &Option<(SessionId, Pick)>, sel: Option<&SessionId>) -> Option<Pick> {
    pick.as_ref()
        .filter(|(id, _)| Some(id) == sel)
        .map(|(_, p)| *p)
}

#[cfg(test)]
mod tests;
