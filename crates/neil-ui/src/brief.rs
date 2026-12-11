//! Brief v1 (UI redesign round 3, §3.3): the center for a session without a live terminal
//! here. Pure: a function of the board row, the detail already loaded and the lists the
//! detail loader adds later ([`Lists`]). No model call, no I/O.
//!
//! Order on screen: header, verdict (or the QUESTION card), action row, blocks. A block
//! without data is not drawn (D10, D17).
use crate::{
    keymap::Action,
    model::{PrInfo, SessionDetail, fmt_age},
    view::{clip, cloud_live},
};
use neil_board::SessionView;
use neil_core::{Event, Location, SessionId};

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
        neil_core::sort::by_key(&mut *commits, |c| std::cmp::Reverse(c.at));
        let mut files = l.files.clone();
        neil_core::sort::by_key(&mut *files, |f| {
            std::cmp::Reverse(f.additions as u64 + f.deletions as u64)
        });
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
