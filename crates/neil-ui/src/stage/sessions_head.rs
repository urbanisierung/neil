//! B2: the state line of the Sessions and Queue head (track B), and the feed the desktop
//! sources publish to: the local sessions `claude agents --json` lists (B1) and the state
//! of the cloud session list (B2). The sources run off the UI thread; the window takes what
//! they published once a pass ([`take`]) and the view reads `UiState` only.

use crate::{
    UiState,
    model::{CloudListState, LocalAgent},
};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// The organization refused the cloud list (`Unavailable::Policy`).
pub const REFUSED: &str = "Your organization does not let Neil list cloud sessions. \
                           Local sessions and pull requests still work.";
/// The CLI has no cloud list (no answer, or the helper exited before `initialize`).
pub const OLD_CLI: &str = "This claude version cannot list cloud sessions; update claude.";
/// Rows of the last good poll stay (greyed, "as of") this long after it, then go.
pub const KEEP_SECS: i64 = 24 * 3600;

/// The one sentence on the Sessions/Queue head: never blank and never a spinner while the
/// list is refused or missing; `None` while it works (or is not known yet).
pub fn line(st: &UiState) -> Option<String> {
    match &st.cloud_list_state {
        CloudListState::Refused { .. } => Some(REFUSED.into()),
        CloudListState::Unsupported => Some(OLD_CLI.into()),
        CloudListState::Ok | CloudListState::Unknown => None,
    }
}

/// True while the head shows the state line (and the `open claude.ai` chip).
pub fn degraded(st: &UiState) -> bool {
    matches!(
        st.cloud_list_state,
        CloudListState::Refused { .. } | CloudListState::Unsupported
    )
}

/// While the list is refused: the time of the last good poll (0: none). Cloud rows are
/// then greyed "as of" it, dropped after [`KEEP_SECS`], and make no queue item.
pub fn held_since(st: &UiState) -> Option<i64> {
    match &st.cloud_list_state {
        CloudListState::Refused { as_of, .. } => Some(*as_of),
        _ => None,
    }
}

/// Whether a cloud row of the last good poll is still shown at `now`.
pub fn kept(as_of: i64, now: i64) -> bool {
    as_of > 0 && now - as_of <= KEEP_SECS
}

/// What the sources published since the last [`take`].
#[derive(Default)]
struct Feed {
    agents: Option<Vec<LocalAgent>>,
    /// The state of each cloud list source (one per login), by source id.
    states: BTreeMap<String, CloudListState>,
    state_new: bool,
}

static FEED: Mutex<Feed> = Mutex::new(Feed {
    agents: None,
    states: BTreeMap::new(),
    state_new: false,
});
static DIRTY: AtomicBool = AtomicBool::new(false);
/// The Sessions or Queue lens is on screen: the local source polls every 15 s, else 60 s.
static VISIBLE: AtomicBool = AtomicBool::new(false);

/// Read by the local source between polls.
pub fn visible() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}

fn feed() -> std::sync::MutexGuard<'static, Feed> {
    FEED.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// B1: the local sessions of the last `claude agents --json` (empty: none, or the source is
/// hidden). Called by the desktop source, never on the UI thread.
pub fn publish_agents(v: Vec<LocalAgent>) {
    feed().agents = Some(v);
    DIRTY.store(true, Ordering::Release);
}

/// B2: the state of the cloud list of `source` (one login).
pub fn publish_state(source: &str, s: CloudListState) {
    let mut f = feed();
    if f.states.get(source) == Some(&s) {
        return;
    }
    f.states.insert(source.into(), s);
    f.state_new = true;
    DIRTY.store(true, Ordering::Release);
}

/// One state for all logins: a refusal wins (the oldest "as of"), then an old CLI, then a
/// list that works.
pub fn combined<'a>(states: impl IntoIterator<Item = &'a CloudListState>) -> CloudListState {
    let mut out = CloudListState::Unknown;
    for s in states {
        out = match (out, s) {
            (
                CloudListState::Refused { reason, as_of },
                CloudListState::Refused { as_of: b, .. },
            ) => CloudListState::Refused {
                reason,
                as_of: as_of.min(*b),
            },
            (o @ CloudListState::Refused { .. }, _) => o,
            (_, r @ CloudListState::Refused { .. }) => r.clone(),
            (CloudListState::Unsupported, _) | (_, CloudListState::Unsupported) => {
                CloudListState::Unsupported
            }
            (CloudListState::Ok, _) | (_, CloudListState::Ok) => CloudListState::Ok,
            _ => CloudListState::Unknown,
        };
    }
    out
}

/// What the window applies to `UiState`, taken once.
pub struct Pending {
    agents: Option<Vec<LocalAgent>>,
    state: Option<CloudListState>,
}

/// One pass of the window: notes whether a list lens is on screen and takes what was
/// published since the last pass (`None`, two atomic ops, when nothing was).
pub fn pass(st: &UiState) -> Option<Pending> {
    let on = matches!(
        super::lens::lens_in_focus(st),
        Some(super::LensId::Sessions | super::LensId::Queue)
    );
    VISIBLE.store(on, Ordering::Relaxed);
    take()
}

/// What was published since the last call; `None` (one atomic load) when nothing was.
pub fn take() -> Option<Pending> {
    if !DIRTY.swap(false, Ordering::AcqRel) {
        return None;
    }
    let mut f = feed();
    let state = std::mem::take(&mut f.state_new).then(|| combined(f.states.values()));
    Some(Pending {
        agents: f.agents.take(),
        state,
    })
}

impl Pending {
    /// Writes what changed; true when anything did.
    pub fn apply(self, st: &mut UiState) -> bool {
        let mut changed = false;
        if let Some(a) = self.agents.filter(|a| *a != st.local_agents) {
            st.local_agents = a;
            changed = true;
        }
        if let Some(s) = self.state.filter(|s| *s != st.cloud_list_state) {
            st.cloud_list_state = s;
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(as_of: i64) -> CloudListState {
        CloudListState::Refused {
            reason: "policy".into(),
            as_of,
        }
    }

    #[test]
    fn a_refusal_wins_and_keeps_the_oldest_as_of() {
        let all = [
            CloudListState::Ok,
            refused(20),
            CloudListState::Unsupported,
            refused(10),
        ];
        assert_eq!(combined(&all), refused(10));
        let old = [CloudListState::Ok, CloudListState::Unsupported];
        assert_eq!(combined(&old), CloudListState::Unsupported);
        assert_eq!(combined(&[]), CloudListState::Unknown);
    }

    #[test]
    fn the_line_is_one_sentence_or_nothing() {
        let mut st = UiState::default();
        assert_eq!(line(&st), None);
        st.cloud_list_state = refused(0);
        assert!(line(&st).is_some_and(|l| l.contains("organization")));
        st.cloud_list_state = CloudListState::Unsupported;
        assert!(line(&st).is_some_and(|l| l.contains("update claude")));
        assert!(kept(100, 100 + KEEP_SECS) && !kept(100, 101 + KEEP_SECS) && !kept(0, 1));
    }
}
