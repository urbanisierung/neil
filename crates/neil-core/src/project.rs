//! Projects and activities (docs/design/tui/03-plan.md, phase 6).
//!
//! A project is the user's own folder of work: a name, the repositories it covers and a
//! default account. An activity is one thing that happens in it: a local or cloud session,
//! a plain terminal, a PR, a Slack thread or a watcher. Activities are derived from what Neil
//! already stores; a new one lands in **Unsorted** (no project) with a suggested project, and
//! the user files it. Everything here is local metadata: never synced, never sent anywhere.
//!
//! This module is pure (no storage, no I/O): kinds, validation, derivation and suggestion.

/// Project id (SQLite rowid).
pub type ProjectId = i64;
/// Activity id (SQLite rowid).
pub type ActivityId = i64;

/// Longest project name, in characters.
pub const MAX_NAME: usize = 80;
/// Longest project note, in bytes.
pub const MAX_NOTE: usize = 4096;
/// Most repositories one project lists.
pub const MAX_REPOS: usize = 64;

/// Deepest nesting of projects (a top-level project has depth 0).
pub const MAX_DEPTH: usize = 16;

/// Would giving `id` the parent `new_parent` make a loop? `parents` is every
/// `(project, parent)` pair. True when `new_parent` is `id` or one of its descendants.
pub fn creates_cycle(
    parents: &[(ProjectId, Option<ProjectId>)],
    id: ProjectId,
    new_parent: Option<ProjectId>,
) -> bool {
    let Some(p) = new_parent else { return false };
    p == id || subtree(parents, id).contains(&p)
}

/// `root` first, then its descendants (depth first, children in slice order).
/// Safe on malformed input: every project is visited once.
pub fn subtree(parents: &[(ProjectId, Option<ProjectId>)], root: ProjectId) -> Vec<ProjectId> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        out.push(n);
        for (c, _) in parents.iter().rev().filter(|(_, p)| *p == Some(n)) {
            stack.push(*c);
        }
    }
    out
}

/// What an activity is. The string forms are stored; never rename one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActivityKind {
    /// A session running on this machine (claude, opencode).
    Local,
    /// A claude.ai cloud session.
    Cloud,
    /// A plain terminal (a shell of a session, or one of its own).
    Terminal,
    /// A pull request a session opened.
    Pr,
    /// A Slack thread followed for a session.
    Slack,
    /// A pull request watched without a session.
    WatchPr,
    /// A command run on an interval, fired on a rising edge.
    WatchCmd,
}

impl ActivityKind {
    pub const ALL: [ActivityKind; 7] = [
        Self::Local,
        Self::Cloud,
        Self::Terminal,
        Self::Pr,
        Self::Slack,
        Self::WatchPr,
        Self::WatchCmd,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Cloud => "cloud",
            Self::Terminal => "terminal",
            Self::Pr => "pr",
            Self::Slack => "slack",
            Self::WatchPr => "watch_pr",
            Self::WatchCmd => "watch_cmd",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Short label for lists.
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "local session",
            Self::Cloud => "cloud session",
            Self::Terminal => "terminal",
            Self::Pr => "pull request",
            Self::Slack => "Slack thread",
            Self::WatchPr => "watched PR",
            Self::WatchCmd => "command watcher",
        }
    }
}

/// An activity as derived from stored data, before it has a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewActivity {
    pub kind: ActivityKind,
    /// Stable identity within the kind (session id, `owner/name#12`, …). `(kind, key)` is unique.
    pub key: String,
    pub title: String,
    /// `owner/name`, lowercase, when the activity belongs to one repository.
    pub repo: Option<String>,
    /// Account (profile) the activity runs under, when known.
    pub account: Option<String>,
    /// `(kind, key)` of the activity this one belongs to (a session's PR, shell or thread):
    /// a new child is filed where its parent is.
    pub parent: Option<(ActivityKind, String)>,
}

/// What derivation reads: plain values, filled from storage by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Session {
        id: String,
        cloud: bool,
        repo: Option<String>,
        title: String,
        profile: String,
    },
    /// Terminal `term` of session `session` (`session` empty: a terminal of its own).
    Shell {
        session: String,
        term: u8,
    },
    Pr {
        session: String,
        repo: String,
        number: u64,
    },
    Slack {
        session: String,
        bridge: String,
        external_id: String,
    },
    WatchPr {
        repo: String,
        number: u64,
        title: String,
    },
    WatchCmd {
        id: String,
        title: String,
    },
}

fn lc(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

fn pr_key(repo: &str, number: u64) -> String {
    format!("{}#{number}", lc(repo))
}

fn session_kind(cloud: bool) -> ActivityKind {
    if cloud {
        ActivityKind::Cloud
    } else {
        ActivityKind::Local
    }
}

/// One activity per source. Children name their session as parent; the parent's kind is
/// looked up in `sources` (a child whose session is not among them has no parent).
pub fn derive(sources: &[Source]) -> Vec<NewActivity> {
    use std::collections::HashMap;
    let sessions: HashMap<&str, (bool, Option<&str>, &str)> = sources
        .iter()
        .filter_map(|s| match s {
            Source::Session {
                id,
                cloud,
                repo,
                profile,
                ..
            } => Some((id.as_str(), (*cloud, repo.as_deref(), profile.as_str()))),
            _ => None,
        })
        .collect();
    let parent = |sid: &str| {
        sessions
            .get(sid)
            .map(|(cloud, _, _)| (session_kind(*cloud), sid.to_string()))
    };
    let account_of = |sid: &str| sessions.get(sid).map(|(_, _, p)| p.to_string());
    let repo_of = |sid: &str| sessions.get(sid).and_then(|(_, r, _)| r.map(lc));
    sources
        .iter()
        .map(|s| match s {
            Source::Session {
                id,
                cloud,
                repo,
                title,
                profile,
            } => NewActivity {
                kind: session_kind(*cloud),
                key: id.clone(),
                title: title.clone(),
                repo: repo.as_deref().map(lc),
                account: Some(profile.clone()).filter(|p| !p.is_empty()),
                parent: None,
            },
            Source::Shell { session, term } => NewActivity {
                kind: ActivityKind::Terminal,
                key: format!("{session}/{term}"),
                title: format!("terminal {}", u16::from(*term) + 1),
                repo: repo_of(session),
                account: account_of(session),
                parent: parent(session),
            },
            Source::Pr {
                session,
                repo,
                number,
            } => NewActivity {
                kind: ActivityKind::Pr,
                key: pr_key(repo, *number),
                title: format!("{}#{number}", lc(repo)),
                repo: Some(lc(repo)),
                account: account_of(session),
                parent: parent(session),
            },
            Source::Slack {
                session,
                bridge,
                external_id,
            } => NewActivity {
                kind: ActivityKind::Slack,
                key: format!("{bridge}:{external_id}"),
                title: format!("{bridge} thread"),
                repo: repo_of(session),
                account: account_of(session),
                parent: parent(session),
            },
            Source::WatchPr {
                repo,
                number,
                title,
            } => NewActivity {
                kind: ActivityKind::WatchPr,
                key: pr_key(repo, *number),
                title: title.clone(),
                repo: Some(lc(repo)),
                account: None,
                parent: None,
            },
            Source::WatchCmd { id, title } => NewActivity {
                kind: ActivityKind::WatchCmd,
                key: id.clone(),
                title: title.clone(),
                repo: None,
                account: None,
                parent: None,
            },
        })
        .collect()
}

/// The project an Unsorted activity on `repo` is suggested for: the one project listing
/// that repository (exact `owner/name` before `owner/*`). Several candidates at the same
/// rank, or none: no suggestion. `projects` = (id, its repository patterns).
pub fn suggest<S: AsRef<str>>(
    repo: Option<&str>,
    projects: &[(ProjectId, Vec<S>)],
) -> Option<ProjectId> {
    let repo = lc(repo?);
    let owner = repo.split_once('/').map(|(o, _)| o.to_string())?;
    let pick = |hit: &dyn Fn(&str) -> bool| {
        let mut ids = projects
            .iter()
            .filter(|(_, pats)| pats.iter().any(|p| hit(&lc(p.as_ref()))))
            .map(|(id, _)| *id);
        match (ids.next(), ids.next()) {
            (Some(id), None) => Some(Some(id)),
            (Some(_), Some(_)) => Some(None),
            _ => None,
        }
    };
    pick(&|p| p == repo)
        .or_else(|| pick(&|p| p.strip_suffix("/*") == Some(owner.as_str())))
        .flatten()
}

/// A project name: 1..=[`MAX_NAME`] characters, no control characters, not blank.
pub fn valid_name(n: &str) -> bool {
    !n.trim().is_empty() && n.chars().count() <= MAX_NAME && !n.chars().any(char::is_control)
}

/// A repository pattern a project may list: `owner/name` or `owner/*` (GitHub charset).
pub fn valid_repo_pattern(p: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && s != "."
            && s != ".."
    };
    match p.split_once('/') {
        Some((o, "*")) => ok(o),
        Some((o, n)) => ok(o) && ok(n),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{creates_cycle, subtree};

    const TREE: &[(i64, Option<i64>)] = &[
        (1, None),
        (2, Some(1)),
        (3, Some(2)),
        (4, Some(1)),
        (5, None),
    ];

    #[test]
    fn subtree_is_depth_first_in_slice_order() {
        assert_eq!(subtree(TREE, 1), vec![1, 2, 3, 4]);
        assert_eq!(subtree(TREE, 5), vec![5]);
        assert_eq!(subtree(TREE, 99), vec![99]);
    }

    #[test]
    fn subtree_survives_a_loop() {
        let bad = [(1, Some(2)), (2, Some(1))];
        assert_eq!(subtree(&bad, 1), vec![1, 2]);
    }

    #[test]
    fn cycles_are_found() {
        assert!(creates_cycle(TREE, 1, Some(1)));
        assert!(creates_cycle(TREE, 1, Some(3)));
        assert!(!creates_cycle(TREE, 3, Some(1)));
        assert!(!creates_cycle(TREE, 1, None));
        assert!(!creates_cycle(TREE, 1, Some(5)));
    }
    use super::*;

    fn session(id: &str, cloud: bool, repo: Option<&str>) -> Source {
        Source::Session {
            id: id.into(),
            cloud,
            repo: repo.map(Into::into),
            title: format!("t-{id}"),
            profile: "work".into(),
        }
    }

    #[test]
    fn kinds_round_trip_and_are_seven() {
        for k in ActivityKind::ALL {
            assert_eq!(ActivityKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(ActivityKind::parse("nope"), None);
        let set: std::collections::HashSet<_> =
            ActivityKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(set.len(), 7);
    }

    #[test]
    fn derive_covers_every_kind_and_links_children() {
        let src = vec![
            session("s1", false, Some("Acme/Api")),
            session("c1", true, Some("acme/web")),
            Source::Shell {
                session: "s1".into(),
                term: 0,
            },
            Source::Pr {
                session: "c1".into(),
                repo: "acme/web".into(),
                number: 7,
            },
            Source::Slack {
                session: "s1".into(),
                bridge: "slack".into(),
                external_id: "C1/123.4".into(),
            },
            Source::WatchPr {
                repo: "other/lib".into(),
                number: 3,
                title: "Bump".into(),
            },
            Source::WatchCmd {
                id: "build".into(),
                title: "build green".into(),
            },
        ];
        let a = derive(&src);
        let kinds: Vec<_> = a.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, ActivityKind::ALL);
        assert_eq!(a[0].repo.as_deref(), Some("acme/api"));
        assert_eq!(a[2].key, "s1/0");
        assert_eq!(a[2].parent, Some((ActivityKind::Local, "s1".into())));
        assert_eq!(a[2].repo.as_deref(), Some("acme/api"));
        assert_eq!(a[3].key, "acme/web#7");
        assert_eq!(a[3].parent, Some((ActivityKind::Cloud, "c1".into())));
        assert_eq!(a[3].account.as_deref(), Some("work"));
        assert_eq!(a[5].parent, None);
    }

    #[test]
    fn orphan_child_has_no_parent() {
        let a = derive(&[Source::Shell {
            session: "gone".into(),
            term: 2,
        }]);
        assert_eq!(a[0].parent, None);
        assert_eq!(a[0].title, "terminal 3");
    }

    #[test]
    fn suggest_prefers_exact_then_owner_and_refuses_ties() {
        let p = vec![
            (1, vec!["acme/api"]),
            (2, vec!["acme/*"]),
            (3, vec!["other/x", "other/y"]),
        ];
        assert_eq!(suggest(Some("ACME/api"), &p), Some(1));
        assert_eq!(suggest(Some("acme/web"), &p), Some(2));
        assert_eq!(suggest(Some("other/y"), &p), Some(3));
        assert_eq!(suggest(Some("nobody/z"), &p), None);
        assert_eq!(suggest(None, &p), None);
        let tie = vec![(1, vec!["acme/api"]), (2, vec!["acme/api"])];
        assert_eq!(suggest(Some("acme/api"), &tie), None);
    }

    #[test]
    fn names_and_patterns() {
        assert!(valid_name("Billing revamp"));
        assert!(!valid_name("  "));
        assert!(!valid_name("a\nb"));
        assert!(!valid_name(&"x".repeat(MAX_NAME + 1)));
        assert!(valid_repo_pattern("acme/api"));
        assert!(valid_repo_pattern("acme/*"));
        assert!(!valid_repo_pattern("acme"));
        assert!(!valid_repo_pattern("acme/.."));
        assert!(!valid_repo_pattern("a b/c"));
        assert!(!valid_repo_pattern("*/x"));
    }
}
