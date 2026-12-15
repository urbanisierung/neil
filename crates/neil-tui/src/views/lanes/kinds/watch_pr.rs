//! A pull request watched without a session: its status is read by the generic poll (the
//! first user of `poll.rs`) through `gh`, read-only; the PR lists share the cache.

use super::super::open::Target;
use super::super::{Op, local};
use super::poll::{PollReq, Polled};
use super::{AddRow, Flow, KindView};
use crate::App;
use crate::ui::Role;
use crate::views::home::store::Store;
use crate::views::status::{self, Badge};
use neil_core::kind::{ItemState, State};
use neil_core::plan::Step;
use neil_core::pr_status::{Ci, Merge, PrState, PrStatus, Review};
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;

pub struct WatchPr;

pub static VIEW: WatchPr = WatchPr;

fn read(s: &dyn Store, x: &ActivityRow) -> Polled {
    Polled::Pr(super::pr::split(&x.key).and_then(|(r, n)| s.pr_status(r, n)))
}

/// The fact a PR's full status is stored under (`activity_state`), so another instance
/// draws the same badge: `state ci review merge updated`, as indices and the stamp.
const PR_FACT: &str = "pr";

const STATES: [PrState; 4] = [
    PrState::Open,
    PrState::Draft,
    PrState::Merged,
    PrState::Closed,
];
const CIS: [Ci; 4] = [Ci::None, Ci::Pass, Ci::Fail, Ci::Running];
const REVIEWS: [Review; 4] = [
    Review::None,
    Review::Approved,
    Review::Changes,
    Review::Required,
];
const MERGES: [Merge; 3] = [Merge::Unknown, Merge::Clean, Merge::Conflicts];

fn idx<T: PartialEq>(all: &[T], v: &T) -> usize {
    all.iter().position(|x| x == v).unwrap_or(0)
}

/// `PrStatus` as one short fact value.
pub fn encode(s: &PrStatus) -> String {
    format!(
        "{} {} {} {} {}",
        idx(&STATES, &s.state),
        idx(&CIS, &s.ci),
        idx(&REVIEWS, &s.review),
        idx(&MERGES, &s.merge),
        s.updated
    )
}

/// The `PrStatus` an [`encode`]d fact holds (`None`: not that shape).
pub fn decode(v: &str) -> Option<PrStatus> {
    let mut it = v.split(' ');
    let mut n = || it.next()?.parse::<usize>().ok();
    let (a, b, c, d) = (n()?, n()?, n()?, n()?);
    Some(PrStatus {
        state: *STATES.get(a)?,
        ci: *CIS.get(b)?,
        review: *REVIEWS.get(c)?,
        merge: *MERGES.get(d)?,
        updated: v.splitn(5, ' ').nth(4).unwrap_or_default().to_string(),
    })
}

/// What another instance shows of a PR this one read: the state, "needs you" as the badge
/// says, and the full status as one fact (it draws the same PR badge from it).
pub fn as_item(s: &PrStatus, read_at: i64) -> ItemState {
    let state = match (s.state, s.ci) {
        (PrState::Merged, _) => State::Done,
        (PrState::Closed, _) => State::Closed,
        (_, Ci::Fail) => State::Failed,
        (_, Ci::Running) => State::Running,
        _ => State::Open,
    };
    ItemState {
        state,
        needs: status::pr(s, false).needs,
        text: status::headline(s).map(|(t, _)| t).unwrap_or_default(),
        url: None,
        facts: vec![(PR_FACT.into(), encode(s))],
        read_at,
    }
}

/// The PR status stored for row `x` (`activity_state`), when there is one.
fn stored(app: &App, x: &ActivityRow) -> Option<PrStatus> {
    let st = super::state(app, x)?;
    let (_, v) = st.facts.iter().find(|(k, _)| k == PR_FACT)?;
    decode(v)
}

/// On an instance that does not poll: the stored PR states fill the PR cache the lists
/// share (the PRs lens, the badges), so they show what the leader read.
pub fn adopt(app: &mut App) {
    let now = app.home.snap.now;
    let found: Vec<(String, PrStatus)> = (app.home.snap.acts.iter())
        .filter(|x| x.kind == neil_core::project::ActivityKind::WatchPr)
        .filter(|x| !app.lanes.status_cache.pr.contains_key(&x.key))
        .filter_map(|x| Some((x.key.clone(), stored(app, x)?)))
        .collect();
    let c = &mut app.lanes.status_cache;
    for (k, s) in found {
        c.seen.entry(k.clone()).or_insert_with(|| s.updated.clone());
        c.pr.insert(k, (Some(s), now));
    }
}

/// `owner/name#12` typed in a field -> the step that watches it.
pub fn op(project: ProjectId, t: &str) -> Result<Op, String> {
    let bad = || "Write it as owner/name#12".to_string();
    let (r, n) = t.trim().split_once('#').ok_or_else(bad)?;
    let number: u64 = n.trim().parse().map_err(|_| bad())?;
    let r = r.trim().to_ascii_lowercase();
    if !neil_core::project::valid_repo_pattern(&r) || r.ends_with("/*") {
        return Err(bad());
    }
    Ok(Op::Add(project, Step::WatchPr { repo: r, number }))
}

impl KindView for WatchPr {
    fn role(&self) -> Role {
        Role::Warning
    }

    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        let c = &app.lanes.status_cache;
        let mut b = match c.pr.get(&x.key) {
            Some((Some(s), _)) => {
                let unread = c.seen.get(&x.key).is_some_and(|u| *u != s.updated);
                status::pr(s, unread)
            }
            _ => status::pr_unknown(),
        };
        // A "review requested" subscription: it needs the user until the review is on it.
        if app.home.snap.review.iter().any(|k| k == &x.key) {
            status::wants_review(&mut b);
        }
        b
    }

    fn target(&self, _app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(super::pr::target(x))
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'p',
            label: "Watch a pull request",
            mark: ("+", Role::Accent),
            flow: Flow::Open(|app, p, fx| local::update(app, local::Msg::OpenWatch(p), fx)),
        }]
    }

    fn add_op(
        &self,
        project: ProjectId,
        _letter: char,
        text: &str,
        _repo: Option<String>,
    ) -> Result<Op, String> {
        op(project, text)
    }

    fn poll(&self, app: &App, x: &ActivityRow) -> Option<PollReq> {
        super::pr::split(&x.key)?;
        Some(PollReq {
            // A status that arrived by another path (a PR list) counts as a read.
            fresh_at: app.lanes.status_cache.pr.get(&x.key).map(|(_, at)| *at),
            ..PollReq::new(read)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pr_status_survives_its_fact() {
        let s = PrStatus {
            state: PrState::Draft,
            ci: Ci::Running,
            review: Review::Changes,
            merge: Merge::Conflicts,
            updated: "2026-12-01T10:00:00Z".into(),
        };
        assert_eq!(decode(&encode(&s)), Some(s));
        assert_eq!(decode("9 0 0 0 x"), None);
        assert_eq!(decode("junk"), None);
    }
}
