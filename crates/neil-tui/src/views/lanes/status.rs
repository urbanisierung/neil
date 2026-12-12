//! Status of the Activities rows: what each needs from the user and how it stands. Each
//! kind's view says (`kinds/`): sessions read the board (live), command watches read the
//! snapshot's log, watched PRs read a cache filled by `gh` off the loop through the generic
//! poll (`kinds/poll.rs`: at most once per TTL, one batch at a time, so a busy bus never
//! becomes a request storm); nothing here blocks the loop.

use crate::App;
use crate::rt::Fx;
use crate::views::status::Badge;
use neil_core::pr_status::PrStatus;
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;
use std::collections::BTreeMap;

/// Seconds a PR's status is trusted before it is read again.
pub const TTL: i64 = super::kinds::poll::TTL;

/// What the lanes know of watched PRs (in memory, per run).
#[derive(Debug, Default)]
pub struct Cache {
    /// `repo#number` -> (status or `None` when gh could not say, read at).
    pub pr: BTreeMap<String, (Option<PrStatus>, i64)>,
    /// `repo#number` -> the `updated` stamp the user last looked at.
    pub seen: BTreeMap<String, String>,
}

/// The status of one activity (`Badge::default()`: this kind shows none): its kind's view.
pub fn badge(app: &App, x: &ActivityRow) -> Badge {
    super::kinds::view_of(x.kind).badge(app, x)
}

/// One badge per row, and the number of activities that need the user under each group.
pub fn for_rows(app: &App, rows: &[super::rows::ARow]) -> (Vec<Badge>, BTreeMap<ProjectId, usize>) {
    use super::rows::ARow;
    let snap = &app.home.snap;
    let badges = rows
        .iter()
        .map(|r| match r {
            ARow::Act { idx, .. } => badge(app, &snap.acts[*idx]),
            ARow::Group { .. } | ARow::Title { .. } | ARow::Branch { .. } | ARow::Pr { .. } => {
                Badge::default()
            }
        })
        .collect();
    let mut groups = BTreeMap::new();
    for r in rows {
        if let ARow::Group { id, .. } = r {
            let mut n = 0;
            let mut stack = vec![*id];
            let mut seen = vec![];
            while let Some(p) = stack.pop() {
                if seen.contains(&p) {
                    continue;
                }
                seen.push(p);
                n += snap.in_project(p).filter(|a| needs(app, a)).count();
                stack.extend(
                    (snap.projects.iter())
                        .filter(|q| q.parent_id == Some(p))
                        .map(|q| q.id),
                );
            }
            groups.insert(*id, n);
        }
    }
    (badges, groups)
}

/// Whether `x` waits for the user.
pub fn needs(app: &App, x: &ActivityRow) -> bool {
    badge(app, x).needs
}

/// Marks what the user is looking at as seen (clears its "new activity").
pub fn mark_seen(app: &mut App) {
    let Some(super::rows::ASel::Act(a)) = super::selected(app) else {
        return;
    };
    if !matches!(
        app.lanes.focus,
        super::Lane::Activities | super::Lane::Details
    ) {
        return;
    }
    let Some(x) = app.home.snap.acts.iter().find(|x| x.id == a) else {
        return;
    };
    if let Some((Some(s), _)) = app.lanes.status_cache.pr.get(&x.key) {
        let (k, u) = (x.key.clone(), s.updated.clone());
        app.lanes.status_cache.seen.insert(k, u);
    }
    // A polled row that marks its state with a `rev` fact is seen at that `rev`.
    if x.kind.spec().can_need
        && let Some(st) = super::kinds::state(app, x)
        && let Some((_, rev)) = st.facts.iter().find(|(k, _)| k == "rev")
    {
        let (k, r) = (x.key.clone(), rev.clone());
        app.lanes.status_cache.seen.insert(k, r);
    }
}

/// Reads what is stale: the usage strip, then the rows of polled kinds through the generic
/// poll (`kinds/poll.rs`). Called when the snapshot loads and when a row is selected: no
/// timer of its own.
pub fn refresh(app: &mut App) {
    super::usage::refresh(app);
    super::kinds::poll::refresh(app);
}

/// A PR was read.
pub fn got(app: &mut App, key: String, st: Option<PrStatus>, _fx: &mut Fx) {
    let now = app.home.snap.now;
    let c = &mut app.lanes.status_cache;
    // A failed read keeps the last good status (stale beats blank) and waits out the TTL.
    let st = st.or_else(|| c.pr.get(&key).and_then(|(s, _)| s.clone()));
    if let Some(s) = &st {
        // First sight is the baseline: only later changes are "new".
        c.seen
            .entry(key.clone())
            .or_insert_with(|| s.updated.clone());
    }
    c.pr.insert(key, (st, now));
    mark_seen(app);
}
