//! The rest of the "needs me" queue (roadmap-next idea 8). Session prompts stay in
//! [`crate::inbox`] (they have answer keys); this module lists the other things that wait for
//! the user, oldest first, from data the views already hold: no read of its own, so nothing
//! here can block the UI.
//!
//! * a cloud session that asks the user to run something locally ([`Kind::Local`]);
//! * a review that is requested of the user ([`Kind::Review`]);
//! * a Neil pull request whose checks fail ([`Kind::Checks`]);
//! * a feedback draft an agent left (`neil feedback draft`, [`Kind::Feedback`]);
//! * an unread Feed item (a Slack thread, a mention, a plugin event) ([`Kind::Feed`]).
//!
//! Nothing is acted on here. Each row names the one action a click or key dispatches; the
//! dispatch goes through the ordinary reducer.
use crate::{
    Action,
    model::{UiState, fmt_age},
    registry::ViewId,
    views::{feed, prs},
};
use neil_board::SessionView;
use neil_core::SessionId;
use std::collections::BTreeSet;

/// Where a row comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Local,
    Review,
    Checks,
    Feedback,
    Feed,
}

impl Kind {
    /// The small tag at the start of the row.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Local => "run locally",
            Self::Review => "review",
            Self::Checks => "checks failed",
            Self::Feedback => "feedback",
            Self::Feed => "feed",
        }
    }
}

/// One thing that waits for the user, besides a session prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extra {
    /// Stable within one load; the list key.
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub repo: Option<String>,
    /// Unix time since when it waits (`None`: not known, sorted last).
    pub since: Option<i64>,
    /// "12m" next to the title.
    pub wait: Option<String>,
    /// The session of a [`Kind::Local`] row.
    pub session: Option<SessionId>,
    /// What a click does (for `Local`: opens its card instead, see [`crate::inbox`]).
    pub action: Option<Action>,
    /// Said on the button of the row.
    pub verb: &'static str,
}

/// Most rows of the section: the queue is a to-do list, not an archive.
pub const MAX_EXTRAS: usize = 12;
/// Most cloud rows read for a local request each time the inbox opens.
pub const MAX_PREFETCH: usize = 6;
/// Feed items older than this are not "waiting" any more (they stay in the Feed view).
pub const FEED_WINDOW_SECS: i64 = 3 * 24 * 3600;

fn is_infra(kind: &str) -> bool {
    kind.starts_with("sub.")
}

fn failing(checks: &str) -> bool {
    matches!(checks, "failure" | "failed" | "checks_failed")
}

/// The extra rows, oldest first. `view` finds a board session (to see which cloud sessions
/// wait), `now` is Unix seconds.
pub fn extras(
    st: &UiState,
    view: &dyn Fn(&SessionId) -> Option<SessionView>,
    now: i64,
) -> Vec<Extra> {
    let mut v: Vec<Extra> = vec![];
    let wait = |since: i64| Some(fmt_age(now.saturating_sub(since).max(0) as u64));

    // Cloud sessions that ask to run something locally (one transcript read per state, done
    // off the UI thread by the window; here only what it found).
    for (id, req) in st.cloud_loop.known() {
        let Some(sv) = view(&id) else {
            continue;
        };
        // A prompt row of the inbox already shows the card.
        if st.board.needs_me.contains(&id) {
            continue;
        }
        if sv.facts.state != "cloud_waiting" && !st.shells.has(&id) {
            continue;
        }
        if st
            .cloud_loop
            .skipped
            .contains(&(id.clone(), req.command.clone()))
        {
            continue;
        }
        let since = Some(now.saturating_sub(sv.facts.age_secs as i64));
        v.push(Extra {
            key: format!("local:{id}"),
            kind: Kind::Local,
            title: sv.title.clone(),
            repo: sv.facts.repo.clone(),
            since,
            wait: since.and_then(wait),
            session: Some(id.clone()),
            action: None,
            verb: "open a local terminal",
        });
    }

    let d = &st.hub.data;
    let mut seen: BTreeSet<(String, u64)> = BTreeSet::new();
    for p in d
        .prs
        .ext
        .iter()
        .filter(|p| p.role == prs::Role::Review && !p.draft)
    {
        seen.insert((p.repo.clone(), p.number));
        v.push(Extra {
            key: format!("review:{}#{}", p.repo, p.number),
            kind: Kind::Review,
            title: format!("#{} {}", p.number, p.title),
            repo: Some(p.repo.clone()),
            since: Some(p.updated_at),
            wait: wait(p.updated_at),
            session: None,
            action: Some(Action::OpenPrNum(p.repo.clone(), p.number)),
            verb: "open on GitHub",
        });
    }
    for p in d
        .prs
        .neil
        .iter()
        .filter(|p| !p.archived && p.draft != Some(true))
        .filter(|p| p.checks.as_deref().is_some_and(failing))
    {
        seen.insert((p.repo.clone(), p.number));
        v.push(Extra {
            key: format!("checks:{}#{}", p.repo, p.number),
            kind: Kind::Checks,
            title: format!("#{} {}", p.number, p.title),
            repo: Some(p.repo.clone()),
            since: Some(p.updated_at),
            wait: wait(p.updated_at),
            session: Some(p.session.clone()),
            action: Some(Action::OpenPrNum(p.repo.clone(), p.number)),
            verb: "open on GitHub",
        });
    }

    for d in &st.feedback_drafts {
        v.push(Extra {
            key: format!("feedback:{}", d.id),
            kind: Kind::Feedback,
            title: format!("Feedback draft from {}", d.agent),
            repo: Some(d.title.chars().take(40).collect()),
            since: Some(d.at),
            wait: wait(d.at),
            session: None,
            action: Some(Action::OpenFeedbackDraft(d.id.clone())),
            verb: "review, edit and open the issue on GitHub",
        });
    }

    let mark = feed_mark(st);
    for e in d
        .feed
        .events
        .iter()
        .filter(|e| e.id > mark && !is_infra(&e.kind) && e.ts >= now - FEED_WINDOW_SECS)
    {
        // A PR already listed above is not listed twice.
        if let (Some(r), Some(n)) = (&e.repo, e.number)
            && seen.contains(&(r.clone(), n))
        {
            continue;
        }
        v.push(Extra {
            key: format!("feed:{}", e.id),
            kind: Kind::Feed,
            title: e.title.clone(),
            repo: e.repo.clone(),
            since: Some(e.ts),
            wait: wait(e.ts),
            session: None,
            action: Some(Action::GoView(ViewId::Feed)),
            verb: "open the Feed",
        });
    }
    neil_core::sort::by(&mut *v, |a, b| {
        (a.since.is_none(), a.since, &a.key).cmp(&(b.since.is_none(), b.since, &b.key))
    });
    v.truncate(MAX_EXTRAS);
    v
}

fn feed_mark(st: &UiState) -> i64 {
    feed::watermark(st)
}

/// Rows in all: the number the inbox header shows (`sessions` are the prompts).
pub fn total(sessions: usize, extras: usize) -> usize {
    sessions + extras
}

/// The newest prompt of a waiting session asks for a permission (run a tool, allow an edit),
/// not a question: a cloud session's pending action, or a local prompt worded as a yes/no
/// approval. Round 3 §3.3: "14 ask a question, 6 need a permission".
pub fn is_permission(events: &[neil_core::Event]) -> bool {
    let Some(e) = events
        .iter()
        .rev()
        .find(|e| matches!(e.kind.as_str(), "vt.decision" | "session.cloud_status"))
    else {
        return false;
    };
    if e.kind == "session.cloud_status" {
        return e.data["pending_action"]
            .as_str()
            .is_some_and(|a| !a.trim().is_empty());
    }
    let text = |k: &str| e.data[k].as_str().unwrap_or("").to_lowercase();
    let q = format!("{} {}", text("question"), text("line"));
    q.contains("(y/n)")
        || q.contains("[y/n]")
        || q.contains("permission")
        || q.contains("allow ")
        || q.trim_start().starts_with("do you want to")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{feed::Event, prs::ExtPr};

    fn st() -> UiState {
        UiState::default()
    }

    #[test]
    fn nothing_waits_on_an_empty_state() {
        assert!(extras(&st(), &|_| None, 1000).is_empty());
    }

    #[test]
    fn review_requests_are_listed_drafts_are_not() {
        let mut s = st();
        s.hub.data.prs.ext = vec![
            ExtPr {
                repo: "a/b".into(),
                number: 7,
                title: "Add x".into(),
                role: prs::Role::Review,
                updated_at: 100,
                ..Default::default()
            },
            ExtPr {
                repo: "a/b".into(),
                number: 8,
                role: prs::Role::Review,
                draft: true,
                ..Default::default()
            },
            ExtPr {
                repo: "a/b".into(),
                number: 9,
                role: prs::Role::Author,
                ..Default::default()
            },
        ];
        let v = extras(&s, &|_| None, 700);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, Kind::Review);
        assert_eq!(v[0].wait.as_deref(), Some("10m"));
        assert_eq!(v[0].action, Some(Action::OpenPrNum("a/b".into(), 7)));
    }

    #[test]
    fn failing_checks_of_a_neil_pr_are_listed() {
        let mut s = st();
        s.hub.data.prs.neil = vec![
            prs::NeilPr {
                repo: "a/b".into(),
                number: 3,
                checks: Some("failure".into()),
                updated_at: 50,
                ..Default::default()
            },
            prs::NeilPr {
                number: 4,
                checks: Some("success".into()),
                ..Default::default()
            },
            prs::NeilPr {
                number: 5,
                checks: Some("failure".into()),
                archived: true,
                ..Default::default()
            },
        ];
        let v = extras(&s, &|_| None, 100);
        assert_eq!(v.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::Checks]);
    }

    #[test]
    fn unread_feed_items_after_the_watermark_without_duplicates() {
        let mut s = st();
        s.hub.data.prs.ext = vec![ExtPr {
            repo: "a/b".into(),
            number: 7,
            role: prs::Role::Review,
            updated_at: 90,
            ..Default::default()
        }];
        let ev = |id, kind: &str, repo: Option<&str>, number| Event {
            id,
            ts: 100 + id,
            kind: kind.into(),
            title: format!("e{id}"),
            repo: repo.map(Into::into),
            number,
            ..Default::default()
        };
        s.hub.data.feed.events = vec![
            ev(5, "claude.message", None, None),
            ev(4, "gh.review", Some("a/b"), Some(7)), // same PR as the review row
            ev(3, "sub.failed", None, None),          // infrastructure, not for the user
            ev(2, "gh.ci_failed", Some("a/b"), Some(1)),
            ev(1, "claude.message", None, None), // read
        ];
        s.hub.data.feed.read_upto = 1;
        let v = extras(&s, &|_| None, 200);
        let keys: Vec<_> = v.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["review:a/b#7", "feed:2", "feed:5"], "oldest first");
    }

    #[test]
    fn old_feed_items_fall_out_and_the_list_is_capped() {
        let mut s = st();
        s.hub.data.feed.events = (1..=40)
            .map(|id| Event {
                id,
                ts: 1_000_000 + id,
                kind: "claude.message".into(),
                ..Default::default()
            })
            .chain([Event {
                id: 99,
                ts: 1,
                kind: "claude.message".into(),
                ..Default::default()
            }])
            .collect();
        let v = extras(&s, &|_| None, 1_000_100);
        assert_eq!(v.len(), MAX_EXTRAS);
        assert!(v.iter().all(|e| e.key != "feed:99"));
    }

    #[test]
    fn an_agent_feedback_draft_waits_with_one_action() {
        let mut s = st();
        s.feedback_drafts = vec![
            neil_runner::feedback::AgentDraft::new(
                neil_runner::feedback::Kind::Bug,
                "claude",
                "Crash on start\nit dies",
                100,
                None,
            )
            .unwrap(),
        ];
        let v = extras(&s, &|_| None, 700);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, Kind::Feedback);
        assert_eq!(v[0].title, "Feedback draft from claude");
        assert_eq!(v[0].repo.as_deref(), Some("Crash on start"));
        assert_eq!(v[0].wait.as_deref(), Some("10m"));
        assert!(matches!(v[0].action, Some(Action::OpenFeedbackDraft(_))));
    }
}
