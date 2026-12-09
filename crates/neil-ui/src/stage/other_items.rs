//! Workflow runs, config changes by Claude and Neil items as queue items (stage-spec §3
//! "workflow run (failed or wants review)", "config change by Claude", "Neil item (safe
//! mode, restart needed, integration needs a token, limit hit, sessions to resume)", §6.1,
//! §17 rows 8 and 9; PLAN task 14.4).
//!
//! Pure and feature-free: no I/O, no clock. [`items`] reads what is already in the state
//! (loaded off the UI thread, or told by the shell: [`Told`]) and gives the queue's outside
//! items ([`ExtItem`]). [`fed`] and [`feed`] put them in `StageData::extra` when the value
//! changed: on a load of the Feed or the Ledger, on a change of the config status, and on a
//! board read, never per frame. The queue itself is made again by the board read
//! (`queue::of`), as for every kind.
//!
//! Readings (the spec names the kinds; these are the rules on today's data):
//! - **Workflow run** — source: the newest runs of the Feed load
//!   (`views::feed::Data::runs`, read from `wf_runs` by the hub, newest first). Of each
//!   workflow only its newest finished run counts: a later good run answers an earlier
//!   failure. That run is an item while it is unread (it ended after the workflow watermark
//!   of the Updates drawer, `updates::wf_watermark`) and
//!   - its status is `failed` ([`RunWhy::Failed`]), or
//!   - its status is `dry-run` ([`RunWhy::Review`]): a dry run ran nothing; it was made to
//!     be read. No other status "wants review" today.
//!
//!   A run that is `running`, `ok` or `skipped` is no item. The id is the id of the run
//!   (`ObjectRef::Run`); the title is the name of the workflow (the person's own file name,
//!   without control characters, clipped); the wait counts from the end of the run. Marking
//!   the runs read in the Updates drawer takes them out at the next board read.
//! - **Config change by Claude** — source: "Configure with Claude" (`configure.rs`). The
//!   shell keeps the file as it was before Claude's session and compares it off the UI
//!   thread; while it differs and the person has not chosen Keep or Undo, the change waits
//!   ([`Told::config`], the time the shell first saw the difference). One change at a time:
//!   the id is [`CONFIG_ID`]. The diff, keep and discard are the shell's (the bar of the
//!   classic layout has the same three acts); nothing here reads the file.
//! - **Neil items**, at most one of each, with a fixed id:
//!   - [`NeilWhy::SafeMode`], id `safe-mode`: `UiState::safe_mode` is set (the config did
//!     not load; `setup.rs`).
//!   - [`NeilWhy::Restart`], id `restart`: the config file changed after the start
//!     (`ConfigStatus::restart_needed` of the shell's config watch; [`Told::restart`]). Not
//!     while safe mode is on: the safe-mode item says what to do first.
//!   - [`NeilWhy::Integration`], id `integration:{id}`: an integration is turned on and
//!     misses something required, or its check fails (`integrations::HubInfo::statuses`:
//!     `NeedsSetup`, `Error`; what the top-bar pill counts as "need you"). One item for the
//!     first of them in display order; its title says how many more. Neil never reads a
//!     token: the status is all it knows.
//!   - [`NeilWhy::Limit`], id `limit`: the usage data of the Ledger load is fresh and a
//!     window was refused (`rejected`) or is at 100 % or more (`view::usage_limits`, the
//!     data of the usage segment of the Line).
//!   - [`NeilWhy::Resume`], id `resume`: sessions left by a restart can be resumed
//!     (`UiState::resumable`).
//!   - [`NeilWhy::Storage`], id `storage`: a write to Neil's database failed
//!     (`storage.degraded` on the bus, once per kind of fault; [`Told::storage`]). Data may
//!     not be saved. The reason is one of a fixed list ([`StorageWhy`]), never the error
//!     text. Until restart: nothing tells Neil the fault is gone.
//!   - [`NeilWhy::Untested`], id `untested-version`: a local claude is a version Neil's
//!     screen reading was not tested with (`detect.untested_version`, once per run;
//!     [`Told::untested`]). PLAN 3.5 names it a Neil item (class 0, by age, as every
//!     one); a question may be missed but nothing failed yet, so `Down` or a mute puts
//!     it aside, and a mute holds until another version is seen. The title holds the version as digits and dots only
//!     ([`ClaudeVersion`]).
//! - **The wait** of an item with no time in its source counts from the feed that first
//!   found it (the `since` of the item already in the queue is kept), so a later feed never
//!   resets a wait. A pin is kept the same way.
//! - **Titles** are fixed words, with a count, the name of a workflow or of an integration
//!   from a fixed list, or the label of a usage window from a fixed list. No text from
//!   outside (I10).
//! - **Profile**: filed under the active profile (`UiState::profile`; `default` when
//!   none), as the pull requests are (`stage::pr_items`).
//! - **Classic** has no queue: [`fed`] gives nothing there and `extra` stays empty.
//! - **No answer keys**: these kinds are no session (§6 rule 3). The panes are task 14.8.
use super::queue::{ExtItem, ItemKind, Queue, QueueItem};
use crate::{UiState, model::LayoutKind};
use neil_core::integrations::{Id, Status};
use std::collections::BTreeSet;

/// The id of the one config change that can wait (`ObjectRef::ConfigChange`).
pub const CONFIG_ID: &str = "config";
/// Longest title of a run item (the name of its workflow), in characters.
const TITLE_MAX: usize = 60;

/// Why a workflow run is a queue item (§3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RunWhy {
    Failed,
    /// A dry run: it wants to be read.
    Review,
}

/// Why Neil itself needs the person (§3), in the order of the spec.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NeilWhy {
    SafeMode,
    Restart,
    Integration,
    Limit,
    Resume,
    Storage,
    Untested,
}

/// Why a write to Neil's database failed, from the fixed list of
/// `neil_storage::WriteFault` (the `reason` of `storage.degraded`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StorageWhy {
    Locked,
    ReadOnly,
    Full,
    Io,
    Corrupt,
    /// A reason this build does not know.
    Other,
}

impl StorageWhy {
    pub fn of(reason: &str) -> StorageWhy {
        match reason {
            "locked" => StorageWhy::Locked,
            "read_only" => StorageWhy::ReadOnly,
            "full" => StorageWhy::Full,
            "io" => StorageWhy::Io,
            "corrupt" => StorageWhy::Corrupt,
            _ => StorageWhy::Other,
        }
    }

    /// Fixed words: `the disk is full`.
    pub fn words(self) -> &'static str {
        match self {
            StorageWhy::Locked => "the database stayed locked",
            StorageWhy::ReadOnly => "the data folder cannot be written",
            StorageWhy::Full => "the disk is full",
            StorageWhy::Io => "the disk reported an error",
            StorageWhy::Corrupt => "the database is damaged",
            StorageWhy::Other => "a write failed",
        }
    }
}

/// A claude version as digits and dots only (at most four parts), so a title never holds
/// text from outside (I10). `Copy`, as [`Told`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClaudeVersion {
    parts: [u32; 4],
    len: u8,
}

impl ClaudeVersion {
    /// `2.1.339` (a leading `v` and anything after the first space are left out); `None`
    /// when it is not one.
    pub fn parse(s: &str) -> Option<ClaudeVersion> {
        let s = s.split_whitespace().next()?;
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut v = ClaudeVersion::default();
        for p in s.split('.') {
            if usize::from(v.len) == v.parts.len() || p.is_empty() || p.len() > 9 {
                return None;
            }
            v.parts[usize::from(v.len)] = p.parse().ok()?;
            v.len += 1;
        }
        (v.len > 0).then_some(v)
    }
}

impl std::fmt::Display for ClaudeVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<String> = (self.parts[..usize::from(self.len)].iter())
            .map(u32::to_string)
            .collect();
        f.write_str(&parts.join("."))
    }
}

/// Why an item that is no session and no pull request waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    Run(RunWhy),
    /// Claude changed the config; keep or discard.
    Config,
    Neil(NeilWhy),
}

impl Why {
    /// The `what it needs` of a row (§9.2), from a fixed list.
    pub fn words(self) -> &'static str {
        match self {
            Why::Run(RunWhy::Failed) => "failed",
            Why::Run(RunWhy::Review) => "dry run to review",
            Why::Config => "keep or discard",
            Why::Neil(NeilWhy::SafeMode) => "config has a problem",
            Why::Neil(NeilWhy::Restart) => "restart to apply the config",
            Why::Neil(NeilWhy::Integration) => "an integration needs a token or setup",
            Why::Neil(NeilWhy::Limit) => "usage limit hit",
            Why::Neil(NeilWhy::Resume) => "sessions to resume",
            Why::Neil(NeilWhy::Storage) => "data may not be saved",
            Why::Neil(NeilWhy::Untested) => "claude version not tested",
        }
    }

    pub fn kind(self) -> ItemKind {
        match self {
            Why::Run(_) => ItemKind::Run,
            Why::Config => ItemKind::Config,
            Why::Neil(_) => ItemKind::Neil,
        }
    }
}

impl NeilWhy {
    /// The reason of a Neil item by its id (`ObjectRef::NeilItem`).
    pub fn of_id(id: &str) -> Option<NeilWhy> {
        Some(match id {
            "safe-mode" => NeilWhy::SafeMode,
            "restart" => NeilWhy::Restart,
            "limit" => NeilWhy::Limit,
            "resume" => NeilWhy::Resume,
            STORAGE_ID => NeilWhy::Storage,
            UNTESTED_ID => NeilWhy::Untested,
            _ => return integration_of(id).map(|_| NeilWhy::Integration),
        })
    }
}

/// The integration a Neil item with the id `integration:{id}` is about.
pub fn integration_of(id: &str) -> Option<Id> {
    let name = id.strip_prefix("integration:")?;
    Id::ALL.into_iter().find(|i| i.as_str() == name)
}

/// What the shell knows and the state does not hold otherwise. The shell writes a field
/// when its own value changed, never per frame; `neil demo` seeds it (demo data only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// The config file changed after the start and a restart applies it
    /// (`ConfigStatus::restart_needed`): since when (unix s).
    pub restart: Option<i64>,
    /// "Configure with Claude" changed the config and the person has neither kept nor
    /// discarded it: since when (unix s).
    pub config: Option<i64>,
    /// A write to the database failed (`storage.degraded`): since when (unix s), and the
    /// first reason. Until restart.
    pub storage: Option<(i64, StorageWhy)>,
    /// A local claude is an untested version (`detect.untested_version`): since when (unix
    /// s), and the version. The newest one seen this run.
    pub untested: Option<(i64, ClaudeVersion)>,
}

impl Told {
    /// What a bus event tells at `now`: `storage.degraded` with its `reason`,
    /// `detect.untested_version` with its `version` (`value`); `None` when it tells nothing
    /// new. A second storage fault keeps the first reason and time; another untested
    /// version replaces the one shown.
    pub fn with_event(self, kind: &str, value: &str, now: i64) -> Option<Told> {
        let mut t = self;
        match kind {
            "storage.degraded" if self.storage.is_none() => {
                t.storage = Some((now, StorageWhy::of(value)));
            }
            "detect.untested_version" => {
                let v = ClaudeVersion::parse(value)?;
                if self.untested.is_some_and(|(_, was)| was == v) {
                    return None;
                }
                t.untested = Some((now, v));
            }
            _ => return None,
        }
        Some(t)
    }
}

/// The id of the storage Neil item.
pub const STORAGE_ID: &str = "storage";
/// The id of the untested-version Neil item.
pub const UNTESTED_ID: &str = "untested-version";

/// The name of an integration, from a fixed list.
pub(super) fn integration_name(id: Id) -> &'static str {
    match id {
        Id::Claude => "Claude",
        Id::Github => "GitHub",
        Id::Slack => "Slack",
        Id::Notify => "Notifications",
        Id::Anu => "anu.network",
        Id::Narro => "Browser checks",
        Id::Tools => "Tools",
        Id::Web => "Web page",
        Id::Plugins => "Plugins",
        Id::Workflows => "Workflows",
        Id::Backup => "Backup",
        Id::Update => "Updates",
    }
}

/// The label of a usage window, when it is one of the fixed ones.
fn window_word(label: &str) -> Option<&'static str> {
    ["5h", "7d", "7d opus", "7d sonnet", "spend"]
        .into_iter()
        .find(|w| *w == label)
}

/// A name from a file of the person as a title: no control characters, clipped.
fn name(s: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_control()).collect();
    crate::view::clip(t.trim(), TITLE_MAX)
}

/// One found item, before the wait and the pin of the queue are kept.
struct Found {
    why: Why,
    id: String,
    title: String,
    /// The time of the source; `None`: the first feed that found it.
    since: Option<i64>,
}

fn runs(st: &UiState, out: &mut Vec<Found>) {
    let mark = crate::updates::wf_watermark(st);
    let mut seen = BTreeSet::new();
    for r in &st.hub.data.feed.runs {
        if r.status == "running" || !seen.insert(r.workflow.as_str()) {
            continue;
        }
        let why = match r.status.as_str() {
            "failed" => RunWhy::Failed,
            "dry-run" => RunWhy::Review,
            _ => continue,
        };
        let at = r.ended.unwrap_or(r.started);
        if at <= mark {
            continue;
        }
        out.push(Found {
            why: Why::Run(why),
            id: r.id.clone(),
            title: name(&r.workflow),
            since: Some(at).filter(|t| *t > 0),
        });
    }
}

fn neil(st: &UiState, out: &mut Vec<Found>) {
    let mut push = |why, id: String, title: String, since| {
        out.push(Found {
            why: Why::Neil(why),
            id,
            title,
            since,
        })
    };
    let safe = st.safe_mode.is_some();
    if safe {
        let t = "Neil started in safe mode";
        push(NeilWhy::SafeMode, "safe-mode".into(), t.into(), None);
    }
    if let Some(at) = st.stage.told.restart.filter(|_| !safe) {
        let t = "Restart to apply the config";
        push(NeilWhy::Restart, "restart".into(), t.into(), Some(at));
    }
    if let Some(info) = &st.integrations {
        let needs = |s: Status| matches!(s, Status::NeedsSetup | Status::Error);
        let mut all = (Id::ALL.into_iter()).filter(|i| info.status(*i).is_some_and(needs));
        if let Some(first) = all.next() {
            let title = match all.count() {
                0 => format!("{} needs you", integration_name(first)),
                n => format!("{} needs you · and {n} more", integration_name(first)),
            };
            let id = format!("integration:{}", first.as_str());
            push(NeilWhy::Integration, id, title, None);
        }
    }
    let limits = crate::view::usage_limits(st);
    let hit = (limits.lines.iter())
        .filter(|_| !limits.stale)
        .find(|l| l.info == "rejected" || l.pct.is_some_and(|p| p >= 100.0));
    if let Some(l) = hit {
        let title = match window_word(&l.label) {
            Some(w) => format!("Usage limit hit · {w}"),
            None => "Usage limit hit".into(),
        };
        push(NeilWhy::Limit, "limit".into(), title, None);
    }
    if let Some((at, why)) = st.stage.told.storage {
        let t = format!("Data may not be saved · {}", why.words());
        push(NeilWhy::Storage, STORAGE_ID.into(), t, Some(at));
    }
    if let Some((at, v)) = st.stage.told.untested {
        let t = format!("Claude {v} is not a tested version");
        push(NeilWhy::Untested, UNTESTED_ID.into(), t, Some(at));
    }
    match st.resumable.len() {
        0 => {}
        1 => push(
            NeilWhy::Resume,
            "resume".into(),
            "1 session to resume".into(),
            None,
        ),
        n => push(
            NeilWhy::Resume,
            "resume".into(),
            format!("{n} sessions to resume"),
            None,
        ),
    }
}

/// The runs, the config change and the Neil items of the state as queue items. `prev`:
/// the items now in the queue; an item that stays keeps its pin, and its `since` when its
/// source has no time. `now`: the time of this feed (unix s).
pub fn items(st: &UiState, prev: &[ExtItem], now: i64) -> Vec<ExtItem> {
    let mut found = Vec::new();
    neil(st, &mut found);
    runs(st, &mut found);
    if let Some(at) = st.stage.told.config {
        found.push(Found {
            why: Why::Config,
            id: CONFIG_ID.into(),
            title: "Config changed by Claude".into(),
            since: Some(at),
        });
    }
    let profile = match st.profile.as_str() {
        "" => "default",
        p => p,
    };
    (found.into_iter())
        .map(|f| {
            let kind = f.why.kind();
            let was = prev.iter().find(|e| e.kind == kind && e.id == f.id);
            ExtItem {
                kind,
                since: f.since.or(was.map(|e| e.since)).unwrap_or(now),
                pinned: was.is_some_and(|e| e.pinned),
                profile: profile.to_string(),
                title: f.title,
                repo: String::new(),
                pr: None,
                why: Some(f.why),
                id: f.id,
            }
        })
        .collect()
}

/// The state of a run, a config change and a Neil item, for a mute
/// (`stage::item_overlay`, §3 "Muted: out until its state changes"). A run: why and its id
/// (a later run is another item). A config change: the time it was first seen (one change
/// waits at a time, under one id). A Neil item: why, its id and its title, which holds
/// the count (`3 sessions to resume`).
pub fn state(e: &ExtItem) -> String {
    match e.kind {
        ItemKind::Config => format!("config:{}", e.since),
        ItemKind::Neil => format!("neil:{:?}:{}:{}", e.why, e.id, e.title),
        _ => format!("run:{:?}:{}", e.why, e.id),
    }
}

/// The kinds this module feeds.
fn mine(k: ItemKind) -> bool {
    matches!(k, ItemKind::Run | ItemKind::Config | ItemKind::Neil)
}

/// `StageData::extra` with its runs, config change and Neil items made again from the
/// state, when that changes it; `None`: nothing to write (and always in the classic
/// layout). The pull requests keep their place; the order of `extra` has no meaning.
pub fn fed(st: &UiState, now: i64) -> Option<Vec<ExtItem>> {
    if st.layout != LayoutKind::Stage {
        return None;
    }
    let extra = &st.stage.extra;
    let new = items(st, extra, now);
    if extra.iter().filter(|e| mine(e.kind)).eq(new.iter()) {
        return None;
    }
    let mut all: Vec<ExtItem> = (extra.iter()).filter(|e| !mine(e.kind)).cloned().collect();
    all.extend(new);
    Some(all)
}

/// Writes [`fed`]. Returns whether `extra` changed: the queue is then out of date, and
/// the caller asks for a board read (it makes the queue; nothing here does).
pub fn feed(st: &mut UiState, now: i64) -> bool {
    match fed(st, now) {
        Some(extra) => {
            st.stage.extra = extra;
            true
        }
        None => false,
    }
}

/// The head of a Neil item when more than one waits (§6.1, §17 row 9): `1 of 2 Neil
/// items`, counted among the Neil items in queue order. `None`: `items[at]` is no Neil
/// item, or it is the only one (the head then has the place in the queue, as every item).
pub fn neil_position(items: &[QueueItem], at: usize) -> Option<String> {
    let neil = |i: &&QueueItem| i.kind == ItemKind::Neil;
    let n = items.iter().filter(neil).count();
    (items.get(at).filter(neil).is_some() && n > 1).then(|| {
        let k = items[..at].iter().filter(neil).count() + 1;
        format!("{k} of {n} Neil items")
    })
}

/// The `75` of "75 others wait" on a Neil item (§6.1, §17 row 9): the queue without its
/// Neil items, from the one count function (I16).
pub fn others_wait(q: &Queue) -> usize {
    q.counts.total - q.counts.neil
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SafeMode;
    use crate::updates::RunResult;
    use crate::views::ledger::limits::{Level, LimitLine};

    const NOW: i64 = 2_000_000_000;

    fn stage() -> UiState {
        UiState {
            layout: LayoutKind::Stage,
            ..Default::default()
        }
    }

    fn run(id: &str, wf: &str, status: &str, ended_ago: i64) -> RunResult {
        RunResult {
            id: id.into(),
            workflow: wf.into(),
            status: status.into(),
            started: NOW - ended_ago - 60,
            ended: (status != "running").then_some(NOW - ended_ago),
            ..Default::default()
        }
    }

    fn got(st: &UiState) -> Vec<(String, Why)> {
        (items(st, &[], NOW).into_iter())
            .map(|e| (e.id, e.why.expect("it says why")))
            .collect()
    }

    #[test]
    fn a_run_is_an_item_when_the_newest_of_its_workflow_failed_or_is_a_dry_run() {
        let mut st = stage();
        st.hub.data.feed.runs = vec![
            run("r6", "audit", "running", 0),
            run("r5", "notes", "failed", 100),
            run("r4", "nightly", "ok", 200),
            run("r3", "nightly", "failed", 300),
            run("r2", "plan\u{7}", "dry-run", 400),
            run("r1", "audit", "failed", 500),
            run("r0", "skip", "skipped", 600),
        ];
        assert_eq!(
            got(&st),
            [
                ("r5".to_string(), Why::Run(RunWhy::Failed)),
                ("r2".to_string(), Why::Run(RunWhy::Review)),
                // The run of `audit` now is not finished: its last finished one counts.
                ("r1".to_string(), Why::Run(RunWhy::Failed)),
            ],
            "a later good run answers the failure of `nightly`"
        );
        let all = items(&st, &[], NOW);
        assert!(
            all.iter()
                .all(|e| e.kind == ItemKind::Run && e.pr.is_none())
        );
        assert_eq!((all[0].title.as_str(), all[0].since), ("notes", NOW - 100));
        assert_eq!(all[1].title, "plan", "no control character");
        // Read in the Updates drawer: out.
        st.updates.wf_read = Some(NOW - 450);
        assert_eq!(got(&st).len(), 2);
        st.hub.data.feed.wf_read_upto = NOW;
        assert_eq!(got(&st), []);
    }

    #[test]
    fn a_config_change_waits_while_the_shell_says_so() {
        let mut st = stage();
        assert_eq!(got(&st), []);
        st.stage.told.config = Some(NOW - 90);
        let all = items(&st, &[], NOW);
        assert_eq!(all.len(), 1);
        let c = &all[0];
        assert_eq!((c.kind, c.id.as_str()), (ItemKind::Config, CONFIG_ID));
        assert_eq!((c.why, c.since), (Some(Why::Config), NOW - 90));
        assert_eq!(c.title, "Config changed by Claude");
    }

    fn hot(label: &str, pct: Option<f64>, info: &str) -> LimitLine {
        LimitLine {
            label: label.into(),
            pct,
            level: Level::Hot,
            info: info.into(),
            ..Default::default()
        }
    }

    #[test]
    fn every_neil_source_gives_at_most_one_item_with_a_fixed_id() {
        let mut st = stage();
        st.safe_mode = Some(SafeMode::default());
        st.stage.told.restart = Some(NOW - 30);
        st.integrations = Some(crate::integrations::HubInfo {
            need_you: 2,
            statuses: vec![
                (Id::Claude, Status::Connected),
                (Id::Backup, Status::Error),
                (Id::Slack, Status::NeedsSetup),
                (Id::Web, Status::Off),
            ],
            hidden: false,
        });
        st.hub.data.ledger.limits.lines = vec![hot("5h", Some(97.0), "rejected")];
        st.resumable = vec![
            ("s-1".parse().unwrap(), "One".into()),
            ("s-2".parse().unwrap(), "Two".into()),
        ];
        let all = items(&st, &[], NOW);
        let ids: Vec<&str> = all.iter().map(|e| e.id.as_str()).collect();
        // Safe mode: the restart item waits behind it.
        assert_eq!(ids, ["safe-mode", "integration:slack", "limit", "resume"]);
        let titles: Vec<&str> = all.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Neil started in safe mode",
                "Slack needs you · and 1 more",
                "Usage limit hit · 5h",
                "2 sessions to resume",
            ]
        );
        for e in &all {
            assert_eq!(e.kind, ItemKind::Neil);
            let why = NeilWhy::of_id(&e.id).expect("the id says why");
            assert_eq!(e.why, Some(Why::Neil(why)), "{}", e.id);
            assert_eq!(e.since, NOW, "no time in the source: the first feed");
        }
        assert_eq!(integration_of("integration:slack"), Some(Id::Slack));
        assert_eq!(NeilWhy::of_id("integration:nothing"), None);
        // The config loads again: the restart item, with the time of the shell.
        st.safe_mode = None;
        let all = items(&st, &[], NOW);
        assert_eq!(
            (all[0].id.as_str(), all[0].since),
            ("restart", NOW - 30),
            "{all:?}"
        );
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn a_limit_is_hit_when_refused_or_full_and_the_data_is_fresh() {
        let mut st = stage();
        let limit = |st: &UiState| got(st).iter().any(|(id, _)| id == "limit");
        st.hub.data.ledger.limits.lines = vec![hot("5h", Some(93.0), "")];
        assert!(!limit(&st), "red is not hit");
        st.hub.data.ledger.limits.lines = vec![hot("7d", Some(100.0), "")];
        assert!(limit(&st));
        assert_eq!(items(&st, &[], NOW)[0].title, "Usage limit hit · 7d");
        // A label from the server is not a title.
        st.hub.data.ledger.limits.lines = vec![hot("tokens_per_day", None, "rejected")];
        assert_eq!(items(&st, &[], NOW)[0].title, "Usage limit hit");
        st.hub.data.ledger.limits.stale = true;
        assert!(!limit(&st), "old data says nothing");
    }

    #[test]
    fn no_integration_item_before_the_first_check_or_when_none_needs_you() {
        let mut st = stage();
        st.integrations = Some(Default::default());
        assert_eq!(got(&st), []);
        st.integrations = Some(crate::integrations::HubInfo {
            need_you: 1,
            statuses: vec![(Id::Github, Status::Error), (Id::Slack, Status::Off)],
            hidden: true,
        });
        let all = items(&st, &[], NOW);
        assert_eq!(all[0].id, "integration:github");
        assert_eq!(all[0].title, "GitHub needs you");
        st.resumable = vec![("s-1".parse().unwrap(), "One".into())];
        assert_eq!(items(&st, &[], NOW)[1].title, "1 session to resume");
    }

    #[test]
    fn a_later_feed_keeps_the_wait_and_the_pin() {
        let mut st = stage();
        st.safe_mode = Some(SafeMode::default());
        st.stage.told.config = Some(NOW - 5);
        let mut prev = items(&st, &[], NOW);
        prev[0].pinned = true;
        let next = items(&st, &prev, NOW + 600);
        assert_eq!(next, prev);
        // Gone and back: a new wait.
        st.safe_mode = None;
        let without = items(&st, &next, NOW + 700);
        st.safe_mode = Some(SafeMode::default());
        let back = items(&st, &without, NOW + 800);
        assert_eq!((back[0].since, back[0].pinned), (NOW + 800, false));
    }

    #[test]
    fn feed_replaces_its_kinds_only_and_writes_on_a_change_only() {
        let mut st = stage();
        let pr = ExtItem {
            kind: ItemKind::Pr,
            id: "acme/api#1".into(),
            since: NOW - 60,
            pinned: false,
            profile: "default".into(),
            title: "Demo pull request".into(),
            repo: "acme/api".into(),
            pr: None,
            why: None,
        };
        let mut stale = pr.clone();
        (stale.kind, stale.id) = (ItemKind::Run, "gone".into());
        st.stage.extra = vec![stale, pr.clone()];
        st.hub.data.feed.runs = vec![run("r1", "nightly", "failed", 100)];
        st.stage.told.restart = Some(NOW - 10);
        assert!(feed(&mut st, NOW));
        let ids: Vec<&str> = st.stage.extra.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["acme/api#1", "restart", "r1"]);
        assert_eq!(st.stage.extra[0], pr);
        assert!(!feed(&mut st, NOW + 60), "the same state writes nothing");
        assert_eq!(fed(&st, NOW + 60), None);
        st.profile = "work".into();
        assert!(feed(&mut st, NOW + 60));
        assert!(st.stage.extra[1..].iter().all(|e| e.profile == "work"));
        st.hub.data.feed.runs.clear();
        st.stage.told = Told::default();
        assert!(feed(&mut st, NOW + 60));
        assert_eq!(st.stage.extra, [pr]);
    }

    #[test]
    fn classic_feeds_nothing() {
        let mut st = UiState::default();
        assert_ne!(st.layout, LayoutKind::Stage, "classic is the default");
        st.safe_mode = Some(SafeMode::default());
        st.stage.told.config = Some(NOW);
        assert!(!feed(&mut st, NOW));
        assert!(st.stage.extra.is_empty());
    }

    #[test]
    fn the_words_are_a_fixed_list() {
        use NeilWhy::*;
        let all = [
            Why::Run(RunWhy::Failed),
            Why::Run(RunWhy::Review),
            Why::Config,
            Why::Neil(SafeMode),
            Why::Neil(Restart),
            Why::Neil(Integration),
            Why::Neil(Limit),
            Why::Neil(Resume),
        ];
        assert_eq!(
            all.map(Why::words),
            [
                "failed",
                "dry run to review",
                "keep or discard",
                "config has a problem",
                "restart to apply the config",
                "an integration needs a token or setup",
                "usage limit hit",
                "sessions to resume",
            ]
        );
        let kinds = all.map(Why::kind);
        assert_eq!(kinds[..3], [ItemKind::Run, ItemKind::Run, ItemKind::Config]);
        assert!(kinds[3..].iter().all(|k| *k == ItemKind::Neil));
    }
}
