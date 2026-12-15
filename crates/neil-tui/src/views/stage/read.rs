//! The board read of the stage (stage-spec §3): what the GUI's `read_board` and its apply
//! do for the stage, split in two. [`read`] runs on a blocking thread of the app's runtime
//! (storage, the orchestrator); [`apply`] runs on the loop and is CPU only: the board, the
//! waits, the rail facts, the outside items and the queue.

use crate::App;
use crate::app::Fleet;
use neil_board::{Board, BoardFilter, SessionView};
use neil_core::SessionId;
use neil_ui::handle::AppHandle;
use neil_ui::stage;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// One read, made off the loop.
pub struct Read {
    pub views: Arc<Vec<SessionView>>,
    pub board: Board,
    /// Since when each waiting session waits (unix s).
    pub waits: BTreeMap<SessionId, i64>,
    /// Waiting sessions that wait for a permission.
    pub perms: BTreeSet<SessionId>,
    /// Since when a stalled terminal gave no output.
    pub stalls: BTreeMap<SessionId, i64>,
    /// Unix seconds of the read.
    pub now: i64,
    /// Queue items whose activity row is snoozed (`HubHooks::rows`).
    pub row_snoozed: BTreeSet<stage::queue::ItemKey>,
}

impl std::fmt::Debug for Read {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Read")
            .field("views", &self.views.len())
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Reads the board and what the stage needs with it. Blocking: call it on a runtime
/// thread, never on the loop (H3).
pub fn read(h: &AppHandle) -> Read {
    let v = (h.views)();
    let board = neil_ui::view::archive_drawer(
        (h.build)(&v, BoardFilter::default()),
        &v.iter()
            .filter(|s| s.archived)
            .map(|s| s.facts.id.clone())
            .collect(),
    );
    let mut perms = BTreeSet::new();
    let watched_asks = (v.iter())
        .filter(|s| !s.archived && s.facts.state == "cloud_waiting")
        .map(|s| &s.facts.id);
    let waiting: Vec<SessionId> = board.needs_me.iter().chain(watched_asks).cloned().collect();
    let events = (h.events)(&waiting);
    let waits = waiting
        .iter()
        .filter_map(|id| {
            let ev = events.get(id).map_or(&[][..], |v| v.as_slice());
            if neil_ui::needs::is_permission(ev) {
                perms.insert(id.clone());
            }
            Some((id.clone(), neil_ui::inbox::wait_since(ev, true)?))
        })
        .collect::<BTreeMap<_, _>>();
    let now = now_s();
    let rail = neil_ui::rail::facts(&v, &waits, &BTreeMap::new(), now);
    let stuck: Vec<SessionId> = (rail.iter())
        .filter(|(_, f)| f.bucket == neil_ui::rail::Bucket::Stuck)
        .map(|(id, _)| id.clone())
        .collect();
    let stuck_events = (h.events)(&stuck);
    let stalls = (stuck.iter())
        .filter_map(|id| {
            let ev = stuck_events.get(id).map_or(&[][..], |v| v.as_slice());
            Some((id.clone(), neil_ui::rail::stalled_output_at(ev)?))
        })
        .collect();
    let row_snoozed = (h.hub.as_ref().and_then(|x| x.rows.as_ref()))
        .map(|r| (r.snoozed)(now).into_iter().collect())
        .unwrap_or_default();
    Read {
        row_snoozed,
        views: Arc::new(v),
        board,
        waits,
        perms,
        stalls,
        now,
    }
}

/// Applies a read to the stage state (on the loop; no I/O).
pub fn apply(app: &mut App, r: &Read) {
    let st = &mut app.host.st;
    let changed = neil_ui::view::fleet_rows(&r.board, None)
        != neil_ui::view::fleet_rows(&st.all, None)
        || r.board.needs_me != st.all.needs_me;
    if changed || !app.loaded {
        neil_ui::set_board(st, r.board.clone());
    }
    if st.inbox_waits != r.waits {
        st.inbox_waits = r.waits.clone();
    }
    let mut rail = neil_ui::rail::facts(&r.views, &r.waits, &st.seen_mem, r.now);
    neil_ui::rail::mark_permissions(&mut rail, &r.perms);
    neil_ui::rail::mark_stalls(&mut rail, &r.stalls);
    st.rail = Arc::new(rail);
    st.rail_now = r.now;
    if let Some(seed) = app.seed.take()
        && !r.views.is_empty()
    {
        seed(&mut st.stage, r.now);
    }
    if let Some(extra) = stage::pr_items::fed(st) {
        st.stage.extra = extra;
    }
    if let Some(extra) = stage::other_items::fed(st, r.now) {
        st.stage.extra = extra;
    }
    if st.stage.row_snoozed != r.row_snoozed {
        st.stage.row_snoozed = r.row_snoozed.clone();
    }
    if let Some(items) = stage::item_overlay::settled(st, r.now) {
        st.stage.items = items;
    }
    stage::queue::refresh(st, &r.views, r.now);
    if stage::lens::lens_in_focus(st).is_some() {
        stage::lens::refresh(st);
    }
    app.src.views = r.views.clone();
    app.host.set_views(r.views.clone());
    app.host.now = r.now;
    app.host.remake();
    app.fleet = Arc::new(Fleet::from_board(&r.board));
    app.loaded = true;
}
