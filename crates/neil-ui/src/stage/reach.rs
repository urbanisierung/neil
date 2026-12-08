//! `reach` (stage-spec.md §2.1): what Neil can do with a session, from data it already has.
//! Cards, action rows, `.`, the menu band and the registry scope are built from it, never
//! from "cloud" or "local".
//!
//! Pure and feature-free: no I/O, no clock. Computed on data change only (a board read, a
//! change of the unavailable logins), never per frame; the queue (PLAN.md 4.5) stores it.
//!
//! Readings (the spec names the fields; these are the rules on today's data):
//! - **Hosted** (`stream: live`, `answer: here`): a session on this machine, and a cloud
//!   session whose state comes from a Neil terminal (the person attached it with
//!   `claude --cloud <id>`: "a cloud session that the person attaches becomes hosted").
//! - **Watched** (`stream: none`): `location = cloud` and a state that only the cloud
//!   sources write: `in_cloud`, `discovered`, `cloud_*`. `facts.status` is not used for this:
//!   it is the status of Neil's own process, and a cloud session that still waits has an
//!   exited launcher. When in doubt this reading says watched: a watched object has no key
//!   that needs a stream or a send route (I19), so the doubt can only hide keys.
//! - `answer: away`: a watched session with a claude.ai id. The id is not validated here
//!   (it is on use, `neil_core::claude_ai::session_url`). No id: `none`.
//! - `attach` is for watched sessions only and follows what `Action::CloudAttach` accepts:
//!   `offered` with a claude.ai id while Neil runs no process for the session;
//!   `when_stopped` while Neil's own process for it has not ended (`queued`, `spawning`,
//!   `running`: the action refuses "still running here"); `off` when the profile's login
//!   is marked unavailable, and also when there is nothing to attach (hosted, no id,
//!   archived).
//! - `as_of` is per source, not per session: [`SourceAsOf`].
use neil_board::SessionView;
use neil_core::{Location, config::schema::Source, sync_status::SourceAge};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stream {
    /// Neil hosts a terminal.
    Live,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    /// Hosted: the guard path.
    Here,
    /// A claude.ai link exists.
    Away,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attach {
    Offered,
    WhenStopped,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Reach {
    pub stream: Stream,
    pub answer: Answer,
    pub attach: Attach,
}

impl Reach {
    pub const HOSTED: Reach = Reach {
        stream: Stream::Live,
        answer: Answer::Here,
        attach: Attach::Off,
    };

    pub fn hosted(self) -> bool {
        self.stream == Stream::Live
    }

    pub fn watched(self) -> bool {
        self.stream == Stream::None
    }
}

/// One [`Reach`] per view, in the order of the views.
pub type ReachMap = Vec<Reach>;

/// A state that only the cloud sources write (no Neil terminal behind it).
fn cloud_state(state: &str) -> bool {
    state.starts_with("cloud_") || matches!(state, "in_cloud" | "discovered")
}

/// The reach of one session. `attach_unavailable`: the login of the session's profile is
/// marked unavailable for attach (`UiState::attach_unavailable` holds the profiles).
pub fn reach(view: &SessionView, attach_unavailable: bool) -> Reach {
    if view.location != Location::Cloud || !cloud_state(&view.facts.state) {
        return Reach::HOSTED;
    }
    let linked = view.cloud_session_id.is_some();
    let attach = if attach_unavailable || !linked || view.archived {
        Attach::Off
    } else if matches!(
        view.facts.status.as_str(),
        "queued" | "spawning" | "running"
    ) {
        Attach::WhenStopped
    } else {
        Attach::Offered
    };
    Reach {
        stream: Stream::None,
        answer: if linked { Answer::Away } else { Answer::None },
        attach,
    }
}

/// [`reach`] for every view. `unavailable_profiles`: the profiles whose login is marked
/// unavailable for attach, as the board read gives them.
pub fn reach_all(views: &[SessionView], unavailable_profiles: &[String]) -> ReachMap {
    views
        .iter()
        .map(|v| reach(v, unavailable_profiles.contains(&v.profile)))
        .collect()
}

/// `as_of`: unix seconds of the last good check, per source. `None`: no good check yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceAsOf {
    pub cloud: Option<i64>,
    pub github: Option<i64>,
}

/// From the `neil_core::sync_status::snapshot()` the window already reads. A snapshot entry
/// is named by its source id; `sources` (the config's `[[source]]`) gives the kind:
/// `cloud_api` and `cloud_discovery` are the cloud, `github_pr` and `pr_watch` are GitHub.
/// An id the config does not know counts as the cloud when it is `cloud`, and as GitHub when
/// it is `github` (the demo records those). Several sources of one kind: the newest good check. A failed newer read does not
/// move it.
pub fn source_as_of(snapshot: &[SourceAge], sources: &[Source]) -> SourceAsOf {
    let mut out = SourceAsOf::default();
    for s in snapshot {
        let kind = sources
            .iter()
            .find(|c| c.id == s.id)
            .map(|c| c.kind.as_str());
        let slot = match kind {
            Some("cloud_api" | "cloud_discovery") => &mut out.cloud,
            Some("github_pr" | "pr_watch") => &mut out.github,
            None if s.id == "cloud" => &mut out.cloud,
            None if s.id == "github" => &mut out.github,
            _ => continue,
        };
        *slot = (*slot).max(s.ok_at);
    }
    out
}

/// Why the newest cloud read failed, from the same snapshot: the reason of the newest
/// failure of a cloud source, when it is newer than its last good read. `None`: no cloud
/// source failed (or it has no reason).
pub fn cloud_why(snapshot: &[SourceAge], sources: &[Source]) -> Option<String> {
    (snapshot.iter())
        .filter(|s| {
            let kind = (sources.iter().find(|c| c.id == s.id)).map(|c| c.kind.as_str());
            matches!(kind, Some("cloud_api" | "cloud_discovery")) || s.id == "cloud"
        })
        .filter_map(|s| {
            let (at, why) = s.failed.as_ref()?;
            (s.ok_at.is_none_or(|ok| *at > ok) && !why.is_empty()).then(|| (*at, why.clone()))
        })
        .max_by_key(|f| f.0)
        .map(|f| f.1)
}

/// The one source of a row of Facts, Changed, Checks, Commits and Activity (§7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RowSource {
    Cloud,
    Github,
    /// Neil's own record. Not polled: it has no age in a block head.
    Neil,
}

impl RowSource {
    /// The source tag of an Activity row: `cloud`, `github`, `neil`.
    pub fn tag(self) -> &'static str {
        match self {
            RowSource::Cloud => "cloud",
            RowSource::Github => "github",
            RowSource::Neil => "neil",
        }
    }

    /// A polled source has an age: its rows are as old as its last good check.
    pub fn polled(self) -> bool {
        self != RowSource::Neil
    }
}

impl SourceAsOf {
    /// The last good check of a polled source. `None`: no good check yet, and for `neil`.
    pub fn of(self, src: RowSource) -> Option<i64> {
        match src {
            RowSource::Cloud => self.cloud,
            RowSource::Github => self.github,
            RowSource::Neil => None,
        }
        .filter(|t| *t > 0)
    }
}

/// One polled source with its age: `cloud 12s ago`. `now`: the one age clock
/// (`UiState::stage_clock`). Empty for `neil`.
///
/// Reading: an unknown age is never `0s` (rules of the stage). No good check yet is
/// `cloud not checked yet`. A check with no clock value yet (`now <= 0`, before the first
/// tick) is `cloud checked`: the check is known, its age is not, so none is claimed.
pub fn source_age(src: RowSource, as_of: SourceAsOf, now: i64) -> String {
    if !src.polled() {
        return String::new();
    }
    match as_of.of(src) {
        None => format!("{} not checked yet", src.tag()),
        Some(_) if now <= 0 => format!("{} checked", src.tag()),
        Some(t) => format!("{} {} ago", src.tag(), super::age::age_text(t, now)),
    }
}

/// The right side of a block head (§7.1): each polled source of the rows the block shows,
/// `cloud` then `github`, each with its age: `cloud 12s ago · github 41s ago`. Empty when
/// no row shown is polled.
pub fn head_ages(
    sources: impl IntoIterator<Item = RowSource>,
    as_of: SourceAsOf,
    now: i64,
) -> String {
    let (mut cloud, mut github) = (false, false);
    for s in sources {
        cloud |= s == RowSource::Cloud;
        github |= s == RowSource::Github;
    }
    let parts = [(cloud, RowSource::Cloud), (github, RowSource::Github)];
    let parts: Vec<String> = (parts.into_iter())
        .filter(|(on, _)| *on)
        .map(|(_, s)| source_age(s, as_of, now))
        .collect();
    parts.join(" · ")
}

/// Changed: `github 41s ago · top 8 of 14`. Its rows are GitHub's.
pub fn changed_head(as_of: SourceAsOf, now: i64, shown: usize, total: usize) -> String {
    let age = source_age(RowSource::Github, as_of, now);
    format!("{age} · top {shown} of {total}")
}

/// Checks: `github 41s ago`.
pub fn checks_head(as_of: SourceAsOf, now: i64) -> String {
    source_age(RowSource::Github, as_of, now)
}

/// Commits: `github 41s ago · newest 5`.
pub fn commits_head(as_of: SourceAsOf, now: i64, shown: usize) -> String {
    let age = source_age(RowSource::Github, as_of, now);
    format!("{age} · newest {shown}")
}

/// The source of a Facts row, by its name (§7.2: State · Since · Last event · Branch · PR ·
/// Checks · Diff · Origin).
///
/// Reading: what GitHub gave (`PR`, `Checks`, `Diff`) is `github` for every session. On a
/// watched session the state, its times, the branch and the origin are what the cloud
/// check said. Every other row (note, age, flags) is Neil's own record, and so is every
/// other row of a hosted session.
pub fn fact_source(name: &str, watched: bool) -> RowSource {
    match name {
        "PR" | "Checks" | "Diff" => RowSource::Github,
        "State" | "Status" | "Since" | "Last event" | "Branch" | "Origin" | "Repo" if watched => {
            RowSource::Cloud
        }
        _ => RowSource::Neil,
    }
}

/// [`fact_source`] for a session that may have no claude.ai link: GitHub gave every fact of
/// one found on GitHub only (its branch, its last push, its origin), and its state is
/// Neil's own finding ("Unknown", §7.6).
pub fn fact_source_linked(name: &str, watched: bool, linked: bool) -> RowSource {
    if linked || !watched {
        return fact_source(name, watched);
    }
    match name {
        "State" => RowSource::Neil,
        "PR" | "Checks" | "Diff" | "Last push" | "Branch" | "Origin" => RowSource::Github,
        _ => RowSource::Neil,
    }
}
