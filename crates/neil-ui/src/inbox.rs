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
use neil_runner::Redactor;

/// Unix time of the newest `vt.decision` event: since when the session has been waiting.
pub fn waiting_since(events: &[Event]) -> Option<i64> {
    events
        .iter()
        .rev()
        .find(|e| e.kind == "vt.decision")
        .map(|e| e.ts.unix_timestamp())
}

/// Unix time of the `session.cloud_status` event that first recorded the current waiting
/// state of a watched session (stage-spec §3): the oldest event of the newest run of
/// `cloud_waiting` status events. Later checks that saw the same state do not move it.
/// `None`: the newest status is not a waiting one, or there is none.
pub fn cloud_waiting_since(events: &[Event]) -> Option<i64> {
    cloud_state_since(events, "cloud_waiting")
}

/// Unix time of the oldest `session.cloud_status` event of the newest run of events that
/// say `state`. `None`: the newest status event says another state, or there is none.
pub fn cloud_state_since(events: &[Event], state: &str) -> Option<i64> {
    let mut since = None;
    for e in events
        .iter()
        .rev()
        .filter(|e| e.kind == "session.cloud_status")
    {
        if e.data["state"].as_str() != Some(state) {
            break;
        }
        since = Some(e.ts.unix_timestamp());
    }
    since
}

/// Since when a session waits, for the stage's queue: a hosted ask from its newest
/// `vt.decision`; a watched ask (no decision event) from [`cloud_waiting_since`]. The
/// classic inbox keeps [`waiting_since`] (`stage`: false).
pub fn wait_since(events: &[Event], stage: bool) -> Option<i64> {
    waiting_since(events).or_else(|| stage.then(|| cloud_waiting_since(events)).flatten())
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

/// How loud the wait time of a row is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitTone {
    Normal,
    /// Waiting five minutes or more.
    Warn,
    /// Waiting a quarter of an hour or more.
    Hot,
}

pub const WAIT_WARN_SECS: u64 = 5 * 60;
pub const WAIT_HOT_SECS: u64 = 15 * 60;

/// Tone of a wait of `secs` seconds.
pub fn wait_tone(secs: u64) -> WaitTone {
    match secs {
        s if s >= WAIT_HOT_SECS => WaitTone::Hot,
        s if s >= WAIT_WARN_SECS => WaitTone::Warn,
        _ => WaitTone::Normal,
    }
}

impl WaitTone {
    /// CSS class of the wait label (`neil.css`).
    pub fn class(self) -> &'static str {
        match self {
            Self::Normal => "inbox-wait",
            Self::Warn => "inbox-wait warn",
            Self::Hot => "inbox-wait hot",
        }
    }
}

/// Terminal lines shown under the highlighted question.
pub const CONTEXT_LINES: usize = 4;
/// Columns a context line is cut to (mono 11 px in the 700 px overlay; the renderer paints
/// no ellipsis, so the cut is made here).
pub const CONTEXT_COLS: usize = 92;

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// The last few non-blank lines of the live `screen` above the prompt that asks `question`
/// (the whole screen when the question is not found on it), redacted and cut to width.
/// Display only: context for reading the question, never input to anything.
pub fn context_lines(screen: &str, question: &str) -> Vec<String> {
    let lines: Vec<&str> = screen.lines().collect();
    let q = question.lines().map(str::trim).find(|l| !l.is_empty());
    let end = q
        .and_then(|q| lines.iter().rposition(|l| l.contains(q)))
        .unwrap_or(lines.len());
    // Redacted as one text, before any line is picked: a secret that spans lines (a PEM
    // block) is only recognised whole.
    let above = Redactor::default().redact(&lines[..end].join("\n"));
    let mut v: Vec<String> = above
        .lines()
        .rev()
        // Blank lines and bare box borders carry nothing to read.
        .filter(|l| l.chars().any(char::is_alphanumeric))
        .take(CONTEXT_LINES)
        .map(|l| cut(l.trim_end(), CONTEXT_COLS))
        .collect();
    v.reverse();
    v
}

/// The pending question of `screen` as the inbox shows it (redacted): what "copy question"
/// puts on the clipboard. `None` when the screen holds no question text.
pub fn question_text(screen: &str) -> Option<String> {
    let q = crate::decision::extract(screen)?.question;
    let q = Redactor::default().redact(q.trim());
    (!q.trim().is_empty()).then_some(q)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxRow {
    pub id: SessionId,
    pub title: String,
    pub repo: Option<String>,
    pub light: Light,
    /// 1-based place in the inbox order (1 = waiting longest), shown in front of the row.
    pub pos: usize,
    /// "12m" — how long it has waited; `None` when no decision event is on record.
    pub wait: Option<String>,
    pub wait_tone: WaitTone,
    /// Highlighted row only: the last lines of its live terminal above the prompt.
    pub context: Vec<String>,
    pub question: String,
    /// Offered answers, as text only (no key) for rows that are not highlighted.
    pub options: Vec<String>,
    pub selected: bool,
    /// Answer keys and buttons, only on the highlighted row: the card of that session.
    pub card: Option<DecisionView>,
    /// Highlighted cloud row that asks to run something locally: its card.
    pub local: Option<crate::view::LocalCard>,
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
    /// "Also waiting": what needs you besides a session prompt (see [`crate::needs`]), oldest
    /// first. Counted in `total`.
    pub also: Vec<AlsoRow>,
}

/// A row of the "also waiting" section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlsoRow {
    pub extra: crate::needs::Extra,
    pub wait_tone: WaitTone,
    /// The highlighted row of a cloud session that asks to run something locally: its card
    /// (question, command, buttons). Nothing runs from the card.
    pub card: Option<crate::view::LocalCard>,
    pub selected: bool,
    pub label: String,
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
    let red = Redactor::default();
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
            // A session that waits without a prompt on a terminal here (a cloud session) is
            // a plain row: it is counted, so it must be listed.
            let mut card = decision_view(&v, text.as_deref(), live(id), km);
            if let Some(card) = card.as_mut() {
                // Terminal text on display goes through the redactor first.
                card.question = red.redact(&card.question);
                for o in card.options.iter_mut() {
                    o.label = red.redact(&o.label);
                }
                // "confirm “label”" quotes the current option.
                for c in card.choices.iter_mut() {
                    c.label = red.redact(&c.label);
                }
            }
            let question = card.as_ref().map_or_else(
                || "Waiting for you in the cloud — open it to answer".to_string(),
                |c| c.question.clone(),
            );
            let options: Vec<String> = card
                .as_ref()
                .map(|c| c.options.iter().map(|o| o.label.clone()).collect())
                .unwrap_or_default();
            let waited = st
                .inbox_waits
                .get(id)
                .map(|t| now.saturating_sub(*t).max(0) as u64);
            let wait = waited.map(fmt_age);
            let context = match (sel, text.as_deref()) {
                (true, Some(t)) => context_lines(t, &question),
                _ => vec![],
            };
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
                pos: i + 1,
                wait,
                wait_tone: waited.map_or(WaitTone::Normal, wait_tone),
                context,
                question,
                options,
                selected: sel,
                // Keys and buttons exist only for the row whose question is expanded.
                local: sel.then(|| crate::view::local_card(st, &v, km)).flatten(),
                card: card.filter(|_| sel),
                label,
            })
        })
        .collect();
    let next = next_after(&ids, ids.get(at).unwrap_or(&SessionId::new()))
        .and_then(|n| find(&n))
        .map(|v| v.title);
    let extras = crate::needs::extras(st, &|id| find(id), now);
    let also: Vec<AlsoRow> = extras
        .into_iter()
        .map(|x| {
            let selected = x.session.is_some()
                && x.session == st.selected
                && matches!(x.kind, crate::needs::Kind::Local);
            let card = selected
                .then(|| x.session.as_ref().and_then(find))
                .flatten()
                .and_then(|v| crate::view::local_card(st, &v, km));
            let secs = x.since.map(|t| now.saturating_sub(t).max(0) as u64);
            AlsoRow {
                wait_tone: secs.map_or(WaitTone::Normal, wait_tone),
                label: format!(
                    "{}: {}, waiting {}",
                    x.kind.tag(),
                    x.title,
                    x.wait.clone().unwrap_or_else(|| "unknown".into())
                ),
                card,
                selected,
                extra: x,
            }
        })
        .collect();
    InboxView {
        total: crate::needs::total(ids.len(), also.len()),
        also,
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
        one(&Action::ToggleStable, "skip"),
        one(&Action::Snooze, "snooze 1h"),
        one(&Action::CopyTerm, "copy question"),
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

    fn status(at: i64, state: &str) -> Event {
        Event {
            id: at,
            session_id: "s1".parse().unwrap(),
            ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
            kind: "session.cloud_status".into(),
            data: serde_json::json!({ "state": state }),
        }
    }

    #[test]
    fn a_watched_wait_counts_from_the_status_that_first_recorded_it() {
        // working → waiting (first recorded at 200) → still waiting (a later check, 500).
        let ev = [
            status(100, "cloud_busy"),
            status(200, "cloud_waiting"),
            status(500, "cloud_waiting"),
        ];
        assert_eq!(cloud_waiting_since(&ev), Some(200));
        // It moved and asked again: the wait counts from the newer run.
        let again = [
            status(100, "cloud_waiting"),
            status(200, "cloud_busy"),
            status(300, "cloud_waiting"),
        ];
        assert_eq!(cloud_waiting_since(&again), Some(300));
        // Not waiting now, and no status at all: no wait.
        assert_eq!(
            cloud_waiting_since(&[status(100, "cloud_waiting"), status(200, "cloud_busy")]),
            None
        );
        assert_eq!(cloud_waiting_since(&[]), None);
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
