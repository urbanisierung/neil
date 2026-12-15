//! The generic poll (§3.3): one queue for every polled kind. A row is read when its last
//! read is older than [`TTL`] ([`TTL_RUNNING`] while it runs), [`BATCH`] rows at a time, one
//! batch at a time, on a job: the loop never waits. The selected row goes first, then the
//! rows read longest ago (never read first), so no row starves. A failed read keeps the last
//! good value. No timer: it rides the snapshot load and the selection, as before. Only the
//! leader instance reads; the others show what it stored in `activity_state`.
//!
//! A kind joins by returning a [`PollReq`] from `KindView::poll`; its read runs on the job
//! with the [`Store`] and comes back as [`Polled`].

use super::super::{Msg, root};
use super::view_of;
use crate::App;
use crate::rt::Fx;
use crate::views::home::store::Store;
use neil_core::kind::{ItemState, State};
use neil_core::pr_status::PrStatus;
use neil_core::project::ActivityId;
use neil_storage::ActivityRow;
use std::collections::BTreeMap;

/// Seconds a read is trusted.
pub const TTL: i64 = 120;
/// Seconds a read is trusted while the row runs.
pub const TTL_RUNNING: i64 = 30;
/// Rows read in one batch (the rest follow on a later pass).
pub const BATCH: usize = 8;

/// What one read returned. `None`: the source could not say (the last value stays).
#[derive(Clone, Debug, PartialEq)]
pub enum Polled {
    /// A pull request (kept in the PR cache the PR lists share).
    Pr(Option<PrStatus>),
    /// An item kind's state.
    Item(Option<ItemState>),
}

/// The read of one row: runs on a job, never on the loop.
pub type Read = fn(&dyn Store, &ActivityRow) -> Polled;

/// What a kind asks of the queue for one row.
#[derive(Clone, Copy, Debug)]
pub struct PollReq {
    pub read: Read,
    /// The row runs: read it every [`TTL_RUNNING`] seconds.
    pub fast: bool,
    /// When a value arrived by another path (seconds), so the queue does not read again.
    pub fresh_at: Option<i64>,
}

impl PollReq {
    pub fn new(read: Read) -> Self {
        Self {
            read,
            fast: false,
            fresh_at: None,
        }
    }
}

/// What the queue knows (in memory, per run).
#[derive(Debug, Default)]
pub struct Cache {
    /// Activity -> when it was last read (seconds; a failed read counts).
    pub at: BTreeMap<ActivityId, i64>,
    /// Item states read this run.
    pub items: BTreeMap<ActivityId, ItemState>,
    /// A batch is being read.
    pub busy: bool,
    /// A value per row the user has seen (a kind's unread mark compares with it). Set while
    /// drawing (the row's Details, or the first read as the baseline), hence a cell.
    pub seen: std::cell::RefCell<BTreeMap<ActivityId, String>>,
}

/// Whether this instance polls: the leader of its profile, or alone (no registry).
pub fn leader(app: &App) -> bool {
    let Some(s) = app.lanes.instances.snap.as_ref() else {
        return true;
    };
    let Some(me) = s.mine() else {
        return true;
    };
    s.is_leader(&me.profile, (app.clock)())
}

/// The fast cadence applies to a row whose known state is running.
pub fn running(app: &App, x: &ActivityRow) -> bool {
    super::state(app, x).is_some_and(|s| s.state == State::Running)
}

/// The rows due now, in reading order, at most [`BATCH`]; none on a non-leader.
pub fn due(app: &App) -> Vec<(ActivityRow, PollReq)> {
    if !leader(app) {
        return Vec::new();
    }
    let now = app.home.snap.now;
    let sel = match super::super::selected(app) {
        Some(super::super::rows::ASel::Act(a)) => Some(a),
        _ => None,
    };
    let c = &app.lanes.poll;
    let mut v: Vec<(bool, i64, &ActivityRow, PollReq)> = (app.home.snap.acts.iter())
        .filter(|x| x.kind.spec().polled)
        .filter_map(|x| {
            let r = view_of(x.kind).poll(app, x)?;
            let last = (c.at.get(&x.id).copied()).max(r.fresh_at);
            let ttl = if r.fast { TTL_RUNNING } else { TTL };
            last.is_none_or(|t| now - t >= ttl)
                .then(|| (Some(x.id) != sel, last.unwrap_or(i64::MIN), x, r))
        })
        .collect();
    // Selected first, then the oldest read; stable, so ties keep the snapshot's order.
    neil_core::sort::by_key(&mut v, |(s, t, _, _)| (*s, *t));
    // Two rows of one source (the same PR watched twice) are one read.
    let mut seen = std::collections::BTreeSet::new();
    v.retain(|(_, _, x, _)| seen.insert((x.kind, x.key.clone())));
    v.truncate(BATCH);
    v.into_iter().map(|(_, _, x, r)| (x.clone(), r)).collect()
}

/// Reads the rows that are due, one batch at a time, off the loop. Called when the
/// snapshot loads and when a row is selected.
pub fn refresh(app: &mut App) {
    if !app.lanes.on {
        return;
    }
    if !leader(app) {
        // The leader reads; this instance shows what it stored.
        super::watch_pr::adopt(app);
        return;
    }
    if app.lanes.poll.busy {
        return;
    }
    let want = due(app);
    if want.is_empty() {
        return;
    }
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        return;
    };
    let now = app.home.snap.now;
    app.lanes.poll.busy = true;
    for (x, _) in &want {
        app.lanes.poll.at.insert(x.id, now);
    }
    j.run(move |send| run_batch(s.as_ref(), want, now, send));
}

/// One batch, on a job: each read, its state stored for a restart and for the other
/// instances (a failed write only costs that), then a message per row and one at the end.
pub fn run_batch(
    s: &dyn Store,
    want: Vec<(ActivityRow, PollReq)>,
    now: i64,
    send: &dyn Fn(crate::Msg),
) {
    for (x, r) in want {
        // A reader that panics is a failed read; the batch still ends (`PollDone`), so the
        // queue never stays busy.
        let v = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (r.read)(s, &x)))
            .unwrap_or(Polled::Item(None));
        let stored = match &v {
            Polled::Item(Some(st)) => Some(st.clone()),
            Polled::Pr(Some(p)) => Some(super::watch_pr::as_item(p, now)),
            _ => None,
        };
        if let Some(st) = stored {
            let _ = s.activity_state_put(x.id, &st);
        }
        send(root(Msg::Polled(x.id, x.key.clone(), v)));
    }
    send(root(Msg::PollDone));
}

/// A read came back.
pub fn got(app: &mut App, a: ActivityId, key: String, v: Polled, fx: &mut Fx) {
    let now = app.home.snap.now;
    // Every row of the same source got this read (`due` reads one of them).
    let kind = app
        .home
        .snap
        .acts
        .iter()
        .find(|x| x.id == a)
        .map(|x| x.kind);
    let same: Vec<ActivityId> = (app.home.snap.acts.iter())
        .filter(|x| x.id == a || (Some(x.kind) == kind && x.key == key))
        .map(|x| x.id)
        .collect();
    for id in &same {
        app.lanes.poll.at.insert(*id, now);
    }
    if same.is_empty() {
        app.lanes.poll.at.insert(a, now);
    }
    match v {
        Polled::Pr(st) => super::super::status::got(app, key, st, fx),
        // A failed read keeps the last good state (stale beats blank).
        Polled::Item(None) => {}
        Polled::Item(Some(st)) => {
            let st = st.clean();
            for id in same {
                app.lanes.poll.items.insert(id, st.clone());
            }
            app.lanes.poll.items.entry(a).or_insert(st);
        }
    }
}
