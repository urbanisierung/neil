//! C1: the "linked to" line of a session row, and the session a link points to (track C,
//! docs/design/enterprise/PLAN.md). Reads `UiState::links`, a map the board read builds off
//! the UI thread: one lookup per row.

use crate::UiState;
use neil_core::SessionId;

/// Line 2 of a session row: its newest link, and its pull request when it has one
/// ("linked to Fix login · PR 1234 · checks failed").
pub fn line(st: &UiState, id: &SessionId) -> Option<String> {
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

/// The Neil session `id` is linked to, either way, when Neil shows it (`Shift+O`).
pub fn linked_session(st: &UiState, id: &SessionId) -> Option<SessionId> {
    (st.links.get(id)?.iter().rev())
        .filter_map(|l| l.other_id.parse::<SessionId>().ok())
        .find(|o| o != id && st.rail.contains_key(o))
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
    fn the_confirm_names_the_worktree() {
        let w = teleport_words("Fix", "acme/api", "session_01X", None);
        assert!(w.contains("worktrees/api/session_01X") && w.contains("nothing is stashed"));
    }
}
