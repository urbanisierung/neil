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
/// An id the config does not know counts as the cloud when it is `cloud` (the demo records
/// that). Several sources of one kind: the newest good check. A failed newer read does not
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
            _ => continue,
        };
        *slot = (*slot).max(s.ok_at);
    }
    out
}
