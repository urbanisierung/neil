//! Status of the Activities rows: what each needs from the user and how it stands. Sessions
//! read the board (live), command watches read the snapshot's log, watched PRs read a cache
//! filled by `gh` off the loop. A PR is read at most once per [`TTL`] and one batch at a
//! time, so a busy bus never becomes a request storm; nothing here blocks the loop.

use super::{Msg, root};
use crate::App;
use crate::rt::Fx;
use crate::views::status::{self, Badge};
use neil_core::SessionId;
use neil_core::pr_status::PrStatus;
use neil_core::project::{ActivityKind, ProjectId};
use neil_storage::ActivityRow;
use std::collections::BTreeMap;

/// Seconds a PR's status is trusted before it is read again.
pub const TTL: i64 = 120;
/// PRs read in one batch (the rest follow on a later pass).
const BATCH: usize = 8;

/// What the lanes know of watched PRs (in memory, per run).
#[derive(Debug, Default)]
pub struct Cache {
    /// `repo#number` -> (status or `None` when gh could not say, read at).
    pub pr: BTreeMap<String, (Option<PrStatus>, i64)>,
    /// A batch is being read.
    pub busy: bool,
    /// `repo#number` -> the `updated` stamp the user last looked at.
    pub seen: BTreeMap<String, String>,
}

fn split(key: &str) -> Option<(&str, u64)> {
    let (r, n) = key.rsplit_once('#')?;
    Some((r, n.parse().ok()?))
}

/// The status of one activity (`Badge::default()`: this kind shows none).
pub fn badge(app: &App, x: &ActivityRow) -> Badge {
    match x.kind {
        ActivityKind::Local | ActivityKind::Cloud => {
            let Ok(id) = x.key.parse::<SessionId>() else {
                return Badge::default();
            };
            match crate::views::stage::drive::view_of(app, &id) {
                Some(v) if v.facts.status == "queued" => {
                    status::queued(&super::usage::queued_word(app))
                }
                Some(v) => status::session(&v.facts.state, v.facts.light, v.facts.unread),
                None => Badge::default(),
            }
        }
        ActivityKind::WatchCmd => status::command(app.home.snap.log(x.id), app.home.snap.now),
        ActivityKind::WatchPr => match app.lanes.status_cache.pr.get(&x.key) {
            Some((Some(s), _)) => {
                let c = &app.lanes.status_cache;
                let unread = c.seen.get(&x.key).is_some_and(|u| *u != s.updated);
                status::pr(s, unread)
            }
            _ => status::pr_unknown(),
        },
        _ => Badge::default(),
    }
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
}

/// Reads the PRs whose status is missing or older than [`TTL`], one batch at a time, off the
/// loop. Called when the snapshot loads and when a PR is selected: no timer of its own.
pub fn refresh(app: &mut App) {
    super::usage::refresh(app);
    let c = &app.lanes.status_cache;
    if !app.lanes.on || c.busy {
        return;
    }
    let now = app.home.snap.now;
    let sel = match super::selected(app) {
        Some(super::rows::ASel::Act(a)) => Some(a),
        _ => None,
    };
    let mut want: Vec<(String, String, u64)> = Vec::new();
    for x in &app.home.snap.acts {
        let stale = c.pr.get(&x.key).is_none_or(|(_, at)| now - at >= TTL);
        let Some((r, n)) = split(&x.key).filter(|_| stale && x.kind == ActivityKind::WatchPr)
        else {
            continue;
        };
        let v = (x.key.clone(), r.to_string(), n);
        // The selected PR is read first.
        if Some(x.id) == sel {
            want.insert(0, v);
        } else {
            want.push(v);
        }
    }
    want.truncate(BATCH);
    if want.is_empty() {
        return;
    }
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        return;
    };
    app.lanes.status_cache.busy = true;
    j.run(move |send| {
        for (key, repo, n) in want {
            send(root(Msg::PrStatus(key, s.pr_status(&repo, n))));
        }
        send(root(Msg::PrBatchDone));
    });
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
