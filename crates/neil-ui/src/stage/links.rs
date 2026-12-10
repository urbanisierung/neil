//! C1: the "linked to" line of a session row, and the session a link points to (track C,
//! docs/design/enterprise/PLAN.md). Reads `UiState::links`, a map the board read builds off
//! the UI thread: one lookup per row.

use crate::UiState;
use neil_core::SessionId;

/// Line 2 of a session row: its newest link, and its pull request when it has one
/// ("linked to Fix login · PR 1234 · checks failed").
pub fn line(st: &UiState, id: &SessionId) -> Option<String> {
    // A cloud session with several local ones alongside says how many.
    let n = alongside_locals(st, id).len();
    if n > 1 {
        return Some(format!("linked to {n} local sessions"));
    }
    let l = st.links.get(id)?.last()?;
    let other = match l.other_id.strip_prefix("pr:") {
        Some(n) => format!("PR {n}"),
        None => match linked_session(st, id) {
            Some(o) => st.rail.get(&o).map(|f| f.title.clone())?,
            None => "its claude.ai session".into(),
        },
    };
    let mut s = format!("linked to {other}");
    if let Some(f) = st.rail.get(id)
        && let Some(n) = f.pr
        && !l.other_id.starts_with("pr:")
    {
        s.push_str(&format!(" · PR {n}"));
        match f.check {
            Some(crate::rail::Check::Failed) => s.push_str(" · checks failing"),
            Some(crate::rail::Check::Running) => s.push_str(" · checks running"),
            Some(crate::rail::Check::Ok) => s.push_str(" · checks passed"),
            None => {}
        }
    }
    Some(s)
}

/// The local sessions started alongside cloud session `id`, oldest first, that Neil shows.
pub fn alongside_locals(st: &UiState, id: &SessionId) -> Vec<SessionId> {
    let Some(ls) = st.links.get(id) else {
        return vec![];
    };
    (ls.iter())
        .filter(|l| l.kind == "alongside")
        .filter_map(|l| l.other_id.parse::<SessionId>().ok())
        .filter(|o| o != id && st.rail.get(o).is_some_and(|f| f.local))
        .collect()
}

/// The Neil session `id` is linked to, either way, when Neil shows it (`Shift+O`).
pub fn linked_session(st: &UiState, id: &SessionId) -> Option<SessionId> {
    (st.links.get(id)?.iter().rev())
        .filter_map(|l| l.other_id.parse::<SessionId>().ok())
        .find(|o| o != id && st.rail.contains_key(o))
}

/// The words of the alongside confirm: the branch and the worktree it makes.
pub fn alongside_words(title: &str, repo: &str, csid: &str, branch: &str) -> String {
    let name = repo
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or("repo");
    let short = csid.strip_prefix("session_").unwrap_or(csid);
    let short = &short[short.len().saturating_sub(8)..];
    format!(
        "Start a local session alongside {title}? Neil fetches {branch}, makes a worktree at \
         <data dir>/worktrees/{name}/{short}-<n> on a new branch neil/{short}-<n>, and starts \
         claude there. The cloud session is not touched; nothing is pushed, stashed or reset."
    )
}

/// The words of the teleport confirm: where the work lands (the worktree path is named).
pub fn teleport_words(title: &str, repo: &str, csid: &str, from_pr: Option<u64>) -> String {
    let what = match from_pr {
        Some(n) => format!("Work on PR {n} of {title} here?"),
        None => format!("Work on {title} here?"),
    };
    let name = repo
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or("repo");
    format!(
        "{what} claude continues it in its checkout. If the checkout has uncommitted changes, \
         Neil makes a worktree at <data dir>/worktrees/{name}/{csid} instead; nothing is stashed or reset."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Link;

    fn fact(title: &str, pr: Option<u64>) -> crate::rail::Fact {
        crate::rail::Fact {
            title: title.into(),
            pr,
            check: pr.map(|_| crate::rail::Check::Failed),
            ..Default::default()
        }
    }

    #[test]
    fn a_link_shows_both_ways_with_the_pr() {
        let (a, b) = (SessionId::new(), SessionId::new());
        let mut st = UiState::default();
        let mut rail = crate::rail::Facts::new();
        rail.insert(a.clone(), fact("Local fix", Some(1234)));
        rail.insert(b.clone(), fact("Cloud fix", None));
        st.rail = std::sync::Arc::new(rail);
        let link = |o: &SessionId| Link {
            other_id: o.to_string(),
            kind: "manual".into(),
            created_at: 1,
        };
        st.links.insert(a.clone(), vec![link(&b)]);
        st.links.insert(b.clone(), vec![link(&a)]);
        assert_eq!(
            line(&st, &a).as_deref(),
            Some("linked to Cloud fix · PR 1234 · checks failing")
        );
        assert_eq!(line(&st, &b).as_deref(), Some("linked to Local fix"));
        assert_eq!(linked_session(&st, &a), Some(b.clone()));
        assert_eq!(linked_session(&st, &b), Some(a));
        assert_eq!(line(&st, &SessionId::new()), None);
    }

    #[test]
    fn a_cloud_row_counts_its_local_sessions() {
        let (c, a, b) = (SessionId::new(), SessionId::new(), SessionId::new());
        let mut st = UiState::default();
        let mut rail = crate::rail::Facts::new();
        rail.insert(c.clone(), fact("Cloud fix", None));
        for (i, n) in [(&a, "L1"), (&b, "L2")] {
            let mut f = fact(n, None);
            f.local = true;
            rail.insert(i.clone(), f);
        }
        st.rail = std::sync::Arc::new(rail);
        let link = |o: &SessionId| Link {
            other_id: o.to_string(),
            kind: "alongside".into(),
            created_at: 1,
        };
        st.links.insert(a.clone(), vec![link(&c)]);
        st.links.insert(b.clone(), vec![link(&c)]);
        st.links.insert(c.clone(), vec![link(&a)]);
        assert_eq!(line(&st, &c).as_deref(), Some("linked to L1"));
        st.links.insert(c.clone(), vec![link(&a), link(&b)]);
        assert_eq!(line(&st, &c).as_deref(), Some("linked to 2 local sessions"));
        assert_eq!(line(&st, &a).as_deref(), Some("linked to Cloud fix"));
        assert_eq!(alongside_locals(&st, &c), vec![a, b]);
    }

    #[test]
    fn the_alongside_confirm_names_branch_and_worktree() {
        let w = alongside_words(
            "Fix",
            "acme/api",
            "session_01AbCdEfGhJkMnPqRsTuVw",
            "claude/x",
        );
        assert!(
            w.contains("claude/x")
                && w.contains("worktrees/api/PqRsTuVw-<n>")
                && w.contains("not touched"),
            "{w}"
        );
    }

    #[test]
    fn the_confirm_names_the_worktree() {
        let w = teleport_words("Fix", "acme/api", "session_01X", None);
        assert!(w.contains("worktrees/api/session_01X") && w.contains("nothing is stashed"));
    }
}
