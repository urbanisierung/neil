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
use neil_core::pr_status::{Ci, PrState, PrStatus};
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;

pub struct WatchPr;

pub static VIEW: WatchPr = WatchPr;

fn read(s: &dyn Store, x: &ActivityRow) -> Polled {
    Polled::Pr(super::pr::split(&x.key).and_then(|(r, n)| s.pr_status(r, n)))
}

/// What another instance shows of a PR this one read: the state, "needs you" as the badge
/// says, and the GitHub page.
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
        facts: vec![],
        read_at,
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
        match c.pr.get(&x.key) {
            Some((Some(s), _)) => {
                let unread = c.seen.get(&x.key).is_some_and(|u| *u != s.updated);
                status::pr(s, unread)
            }
            // Another instance read it: what it stored.
            _ => match super::state(app, x) {
                Some(st) => status::item(st, st.needs),
                None => status::pr_unknown(),
            },
        }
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
