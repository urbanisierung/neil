//! The inbox: what needs you across the fleet, longest waiting first, and the order in
//! which "answer and go to the next one" walks it. Pure view-model logic; answers still go
//! reducer -> `Cmd::Answer { guard }` -> orchestrator, only for the *selected* session
//! (the highlighted row), whose question is the one on screen.
use crate::{
    keymap::{Action, Keymap},
    model::{UiState, fmt_age},
    view::{DecisionView, Hint, decision_view},
};
use neil_board::SessionView;
use neil_core::{Event, Light, SessionId};

/// Unix time of the newest `vt.decision` event: since when the session has been waiting.
pub fn waiting_since(events: &[Event]) -> Option<i64> {
    events
        .iter()
        .rev()
        .find(|e| e.kind == "vt.decision")
        .map(|e| e.ts.unix_timestamp())
}

/// Sort key of a waiting session: known wait first (oldest first), then by id. Only data
/// the board and the wait feed hold, so every caller sees the same order.
fn key(id: &SessionId, since: Option<i64>) -> (bool, i64, String) {
    (since.is_none(), since.unwrap_or(0), id.to_string())
}

/// The sessions that need you, longest waiting first.
pub fn order(st: &UiState) -> Vec<SessionId> {
    let mut v: Vec<_> = st
        .board
        .needs_me
        .iter()
        .map(|id| (key(id, st.inbox_waits.get(id).copied()), id.clone()))
        .collect();
    v.sort();
    v.into_iter().map(|(_, id)| id).collect()
}

/// The next session after `cur` in `order`, wrapping; never `cur` itself. `None` when
/// nothing else waits. A `cur` that is not in the list yields the first entry.
pub fn next_after(order: &[SessionId], cur: &SessionId) -> Option<SessionId> {
    match order.iter().position(|x| x == cur) {
        Some(i) => order
            .iter()
            .cycle()
            .skip(i + 1)
            .take(order.len() - 1)
            .next()
            .cloned(),
        None => order.first().cloned(),
    }
}

/// `by` steps from `cur` in `order`, clamped (the inbox list does not wrap on `j` / `k`).
pub fn step(order: &[SessionId], cur: Option<&SessionId>, by: i32) -> Option<SessionId> {
    let at = cur.and_then(|c| order.iter().position(|x| x == c));
    let n = match at {
        None => 0,
        Some(i) => (i as i64 + i64::from(by)).clamp(0, order.len() as i64 - 1) as usize,
    };
    order.get(n).cloned()
}

/// Rows shown at once (the highlighted one is expanded).
pub const ROWS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxRow {
    pub id: SessionId,
    pub title: String,
    pub repo: Option<String>,
    pub light: Light,
    /// "12m" — how long it has waited; `None` when no decision event is on record.
    pub wait: Option<String>,
    pub question: String,
    /// Offered answers, as text only (no key) for rows that are not highlighted.
    pub options: Vec<String>,
    pub selected: bool,
    /// Answer keys and buttons, only on the highlighted row: the card of that session.
    pub card: Option<DecisionView>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxView {
    pub rows: Vec<InboxRow>,
    pub total: usize,
    pub above: usize,
    pub below: usize,
    /// Where the next answer goes after this one (title), when auto-advance is on.
    pub next: Option<String>,
}

/// The overlay's content. `screen` is the live terminal text of a session hosted here,
/// `live` whether this window hosts it.
pub fn inbox_view(
    st: &UiState,
    views: &[SessionView],
    screen: &dyn Fn(&SessionId) -> Option<String>,
    live: &dyn Fn(&SessionId) -> bool,
    km: &Keymap,
    now: i64,
) -> InboxView {
    let find = |id: &SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
    let ids = order(st);
    let at = st
        .selected
        .as_ref()
        .and_then(|s| ids.iter().position(|x| x == s))
        .unwrap_or(0);
    let start = at
        .saturating_sub(ROWS - 1)
        .min(ids.len().saturating_sub(ROWS));
    let rows: Vec<InboxRow> = ids
        .iter()
        .enumerate()
        .skip(start)
        .take(ROWS)
        .filter_map(|(i, id)| {
            let v = find(id)?;
            let sel = i == at;
            let text = screen(id);
            let card = decision_view(&v, text.as_deref(), live(id), km)?;
            let wait = st
                .inbox_waits
                .get(id)
                .map(|t| fmt_age(now.saturating_sub(*t).max(0) as u64));
            let label = format!(
                "{}, {}, waiting {}",
                v.title,
                v.facts.repo.clone().unwrap_or_default(),
                wait.clone().unwrap_or_else(|| "unknown".into())
            );
            Some(InboxRow {
                id: id.clone(),
                title: v.title.clone(),
                repo: v.facts.repo.clone(),
                light: v.facts.light,
                wait,
                question: card.question.clone(),
                options: card.options.iter().map(|o| o.label.clone()).collect(),
                selected: sel,
                // Keys and buttons exist only for the row whose question is expanded.
                card: sel.then_some(card),
                label,
            })
        })
        .collect();
    let next = next_after(&ids, ids.get(at).unwrap_or(&SessionId::new()))
        .and_then(|n| find(&n))
        .map(|v| v.title);
    InboxView {
        total: ids.len(),
        above: start,
        below: ids.len().saturating_sub(start + rows.len()),
        rows,
        next,
    }
}

/// Footer hints while the inbox is open (generated from the live keymap).
pub fn footer_hints(km: &Keymap) -> Vec<Hint> {
    let one = |a: &Action, l: &str| {
        km.key_for(a).map(|keys| Hint {
            keys,
            label: l.into(),
        })
    };
    let mv = km
        .key_for(&Action::SelectDown)
        .zip(km.key_for(&Action::SelectUp))
        .map(|(d, u)| Hint {
            keys: format!("{d}/{u}"),
            label: "move".into(),
        });
    [
        one(&Action::AnswerYes, "yes"),
        one(&Action::AnswerNo, "no"),
        one(&Action::AnswerEnter, "confirm"),
        mv,
        one(&Action::ToggleInbox, "close"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> SessionId {
        s.parse().unwrap()
    }

    #[test]
    fn next_skips_the_current_and_wraps() {
        let o = [id("a"), id("b"), id("c")];
        assert_eq!(next_after(&o, &id("a")), Some(id("b")));
        assert_eq!(next_after(&o, &id("c")), Some(id("a")));
        assert_eq!(next_after(&[id("a")], &id("a")), None);
        assert_eq!(next_after(&o, &id("z")), Some(id("a")));
        assert_eq!(next_after(&[], &id("a")), None);
    }

    #[test]
    fn step_clamps_at_both_ends() {
        let o = [id("a"), id("b")];
        assert_eq!(step(&o, Some(&id("a")), -1), Some(id("a")));
        assert_eq!(step(&o, Some(&id("a")), 1), Some(id("b")));
        assert_eq!(step(&o, Some(&id("b")), 1), Some(id("b")));
        assert_eq!(step(&o, None, 1), Some(id("a")));
        assert_eq!(step(&[], None, 1), None);
    }

    #[test]
    fn longest_wait_sorts_first_unknown_last() {
        assert!(key(&id("a"), Some(100)) < key(&id("b"), Some(200)));
        assert!(key(&id("a"), Some(900)) < key(&id("b"), None));
    }
}
