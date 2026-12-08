//! Pull requests as queue items (stage-spec §3 "pull request (to approve, to review, mine
//! ready to merge)", §6.1; PLAN task 14.2).
//!
//! Pure and feature-free: no I/O, no clock. [`items`] reads what the PRs view already
//! loaded off the UI thread (`views::prs::Data`, the hub load) and gives the queue's
//! outside items ([`ExtItem`]). [`fed`] and [`feed`] put them in `StageData::extra` when
//! the value changed: on a load of the pull requests and on a board read, never per frame.
//! The queue itself is made again by the board read (`queue::of`), as for every kind.
//!
//! Readings (the spec names the kinds; these are the rules on today's data):
//! - **Source**: the open pull requests of the `pr_watch` sources (`Data::watched`), as
//!   the PLAN says. A watch lists what the person chose to see, so every pull request of
//!   another author in it waits for a review. The search rows (`Data::ext`, "review
//!   requested") and the pull requests of Neil's own sessions (`Data::neil`) are no items:
//!   a session with an open pull request is already counted as a session (§3).
//! - **To approve** ([`PrWhy::Approve`]): exactly the gate of "approve all"
//!   (`views::prs::approvable`): ready, not mine, the head commit known, and the policy of
//!   the repository allows approve. An own pull request is never in it, a pull request
//!   that is not ready is never in it (I9).
//! - **To review** ([`PrWhy::Review`]): every other watched pull request that is not mine
//!   (not ready, or approve is off by policy, or the head is unknown). It can be read and
//!   opened here; `Shift+A` is refused by the gate.
//! - **Mine, ready to merge** ([`PrWhy::MergeMine`]): mine and ready (`Watched::ready`:
//!   the watch found no reason against it). Whether `Shift+M` may turn auto-merge on is
//!   the gate of that key (`views::prs::auto_mergeable`: policy, head known), not of the
//!   item: with the policy off it is still ready, and `o` opens it. An own pull request
//!   that is not ready waits for nobody: no item.
//! - **Id**: `owner/name#N`, the id of `ObjectRef::Pr`. A pull request listed by two
//!   watches is one item (the first row).
//! - **The wait** counts from the last change of the pull request where a row of the same
//!   load has it (`ExtPr::updated_at`, `NeilPr::updated_at`); `Watched` has no time of its
//!   own. Else it counts from the load that first listed it in this state (the `since` of
//!   the item already in the queue is kept), so a reload never resets a wait.
//! - **Profile**: a pull request has no profile (GitHub has one login for all of Neil). It
//!   is filed under the active profile (`UiState::profile`; `default` when none), so the
//!   profile filter of the active profile keeps it.
//! - **Classic** has no queue: [`fed`] gives nothing there and `extra` stays empty.
use super::queue::{ExtItem, ItemKind};
use crate::{UiState, model::LayoutKind, views::prs};
use std::collections::BTreeSet;

/// Why a pull request is a queue item (§3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrWhy {
    /// Of another author, and it passes the approve gate.
    Approve,
    /// Of another author; the approve gate does not pass.
    Review,
    /// Mine, and ready.
    MergeMine,
}

impl PrWhy {
    /// The `what it needs` of a row (§9.2), from a fixed list: no text of the pull request.
    pub fn words(self) -> &'static str {
        match self {
            PrWhy::Approve => "ready to approve",
            PrWhy::Review => "to review",
            PrWhy::MergeMine => "yours, ready to merge",
        }
    }
}

/// `owner/name#N`: the id of the item and of `ObjectRef::Pr`.
pub fn id(repo: &str, number: u64) -> String {
    format!("{repo}#{number}")
}

/// The watched pull requests of `d` as queue items. `profile`: the profile they are filed
/// under. `prev`: the items now in the queue; an item that stays in its state keeps its
/// `since` and its pin when the load has no time for it.
pub fn items(d: &prs::Data, profile: &str, prev: &[ExtItem]) -> Vec<ExtItem> {
    let approve: BTreeSet<(String, u64)> = (prs::approvable(d).into_iter())
        .map(|t| (t.repo, t.number))
        .collect();
    let changed = |repo: &str, n: u64| {
        (d.ext.iter())
            .find(|e| e.repo == repo && e.number == n)
            .map(|e| e.updated_at)
            .or_else(|| {
                (d.neil.iter())
                    .find(|p| p.repo == repo && p.number == n)
                    .map(|p| p.updated_at)
            })
            .filter(|t| *t > 0)
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for w in &d.watched {
        let why = match (w.mine, w.ready) {
            (true, true) => PrWhy::MergeMine,
            (true, false) => continue,
            (false, _) if approve.contains(&(w.repo.clone(), w.number)) => PrWhy::Approve,
            (false, _) => PrWhy::Review,
        };
        let id = id(&w.repo, w.number);
        if !seen.insert(id.clone()) {
            continue;
        }
        let was = (prev.iter()).find(|e| e.kind == ItemKind::Pr && e.id == id);
        let kept = was.filter(|e| e.pr == Some(why)).map(|e| e.since);
        out.push(ExtItem {
            kind: ItemKind::Pr,
            since: changed(&w.repo, w.number).or(kept).unwrap_or(d.now),
            pinned: was.is_some_and(|e| e.pinned),
            profile: profile.to_string(),
            title: w.title.clone(),
            repo: w.repo.clone(),
            pr: Some(why),
            why: None,
            id,
        });
    }
    out
}

/// The state of a pull request item, for a mute (`stage::item_overlay`, §3 "Muted: out
/// until its state changes"): why it waits and its head commit as the load has it. A push
/// and a change of the reason make another state. Words of Neil and a commit id only.
pub fn state(d: &prs::Data, e: &ExtItem) -> String {
    let head = (d.watched.iter())
        .find(|w| id(&w.repo, w.number) == e.id)
        .map_or("", |w| w.head_sha.as_str());
    format!("pr:{:?}:{head}", e.pr)
}

/// `StageData::extra` with its pull requests made again from the loaded data, when that
/// changes it; `None`: nothing to write (and always in the classic layout). The other
/// kinds keep their place; the order of `extra` has no meaning (the queue has its own).
pub fn fed(st: &UiState) -> Option<Vec<ExtItem>> {
    if st.layout != LayoutKind::Stage {
        return None;
    }
    let profile = match st.profile.as_str() {
        "" => "default",
        p => p,
    };
    let extra = &st.stage.extra;
    let new = items(&st.hub.data.prs, profile, extra);
    if extra
        .iter()
        .filter(|e| e.kind == ItemKind::Pr)
        .eq(new.iter())
    {
        return None;
    }
    let mut all: Vec<ExtItem> = (extra.iter())
        .filter(|e| e.kind != ItemKind::Pr)
        .cloned()
        .collect();
    all.extend(new);
    Some(all)
}

/// Writes [`fed`]. Returns whether `extra` changed: the queue is then out of date, and
/// the caller asks for a board read (it makes the queue; nothing here does).
pub fn feed(st: &mut UiState) -> bool {
    match fed(st) {
        Some(extra) => {
            st.stage.extra = extra;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::prs::{Data, ExtPr, RepoPolicy, Watched};

    const NOW: i64 = 2_000_000_000;

    fn watched(n: u64, mine: bool, ready: bool) -> Watched {
        Watched {
            repo: "acme/api".into(),
            number: n,
            title: format!("Demo pull request {n}"),
            author: if mine { "me" } else { "ada" }.into(),
            mine,
            ready,
            reasons: if ready {
                vec![]
            } else {
                vec!["checks failing".into()]
            },
            head_sha: format!("{n:040x}"),
            url: String::new(),
            label: "team".into(),
        }
    }

    fn data(watched: Vec<Watched>) -> Data {
        Data {
            watched,
            policies: vec![RepoPolicy {
                repo: "acme/api".into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            }],
            now: NOW,
            ..Default::default()
        }
    }

    fn whys(d: &Data) -> Vec<(String, PrWhy)> {
        (items(d, "default", &[]).into_iter())
            .map(|e| (e.id, e.pr.expect("a pull request says why")))
            .collect()
    }

    fn other(kind: ItemKind, id: &str) -> ExtItem {
        ExtItem {
            kind,
            id: id.into(),
            since: NOW - 60,
            pinned: false,
            profile: "default".into(),
            title: id.into(),
            repo: String::new(),
            pr: None,
            why: None,
        }
    }

    #[test]
    fn approve_review_and_mine_ready() {
        let d = data(vec![
            watched(1, false, true),
            watched(2, false, false),
            watched(3, true, true),
            watched(4, true, false),
        ]);
        assert_eq!(
            whys(&d),
            [
                ("acme/api#1".to_string(), PrWhy::Approve),
                ("acme/api#2".to_string(), PrWhy::Review),
                ("acme/api#3".to_string(), PrWhy::MergeMine),
            ],
            "an own pull request that is not ready is no item"
        );
        let all = items(&d, "work", &[]);
        assert!(all.iter().all(|e| e.kind == ItemKind::Pr
            && e.profile == "work"
            && e.repo == "acme/api"
            && e.since == NOW
            && !e.pinned));
        assert_eq!(all[0].title, "Demo pull request 1");
    }

    /// I9: "to approve" is the gate of approve all, nothing wider.
    #[test]
    fn to_approve_is_exactly_the_approve_gate() {
        let mut no_head = watched(5, false, true);
        no_head.head_sha.clear();
        let mut elsewhere = watched(6, false, true);
        elsewhere.repo = "acme/web".into();
        let d = data(vec![
            watched(1, false, true),
            watched(2, false, false),
            watched(3, true, true),
            watched(4, true, false),
            no_head,
            elsewhere,
        ]);
        let gate: Vec<String> = (prs::approvable(&d).iter())
            .map(|t| id(&t.repo, t.number))
            .collect();
        let approve: Vec<String> = (whys(&d).into_iter())
            .filter(|(_, w)| *w == PrWhy::Approve)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(approve, gate);
        assert_eq!(approve, ["acme/api#1"]);
        for (id, why) in whys(&d) {
            let w = (d.watched.iter())
                .find(|w| super::id(&w.repo, w.number) == id)
                .unwrap();
            // An own pull request is never "to approve"; one that is not ready never is.
            assert!(why != PrWhy::Approve || (!w.mine && w.ready), "{id}");
            assert_eq!(why == PrWhy::MergeMine, w.mine, "{id}");
        }
        // No head, or no policy for the repository: it can be reviewed, not approved.
        let why = |id: &str| whys(&d).into_iter().find(|w| w.0 == id).map(|w| w.1);
        assert_eq!(why("acme/api#5"), Some(PrWhy::Review));
        assert_eq!(why("acme/web#6"), Some(PrWhy::Review));
        // Policy off: nothing is "to approve".
        let mut off = d.clone();
        off.policies[0].approve_allowed = false;
        assert!(whys(&off).iter().all(|(_, w)| *w != PrWhy::Approve));
        // Auto-merge off by policy: mine and ready is still an item (the key has the gate).
        off.policies[0].auto_merge_allowed = false;
        assert_eq!(why("acme/api#3"), Some(PrWhy::MergeMine));
        assert!(whys(&off).contains(&("acme/api#3".to_string(), PrWhy::MergeMine)));
    }

    #[test]
    fn one_item_for_a_pull_request_of_two_watches() {
        let mut again = watched(1, false, true);
        again.label = "other watch".into();
        let d = data(vec![watched(1, false, true), again]);
        assert_eq!(whys(&d).len(), 1);
    }

    #[test]
    fn the_wait_is_the_last_change_else_the_first_load_and_a_reload_keeps_it() {
        let mut d = data(vec![watched(1, false, true), watched(2, false, false)]);
        d.ext.push(ExtPr {
            repo: "acme/api".into(),
            number: 1,
            updated_at: NOW - 7200,
            ..Default::default()
        });
        let first = items(&d, "default", &[]);
        assert_eq!((first[0].since, first[1].since), (NOW - 7200, NOW));
        // A later load: the item that has no time keeps the one it has; so does a pin.
        let mut prev = first.clone();
        prev[1].pinned = true;
        d.now = NOW + 600;
        let second = items(&d, "default", &prev);
        assert_eq!(second, prev, "a reload changes nothing");
        // It became ready: a new state, a new wait.
        d.watched[1].ready = true;
        d.watched[1].reasons.clear();
        let third = items(&d, "default", &second);
        assert_eq!(
            (third[1].pr, third[1].since),
            (Some(PrWhy::Approve), NOW + 600)
        );
        assert!(third[1].pinned);
    }

    #[test]
    fn feed_replaces_the_pull_requests_only_and_writes_on_a_change_only() {
        let mut st = UiState {
            layout: LayoutKind::Stage,
            ..Default::default()
        };
        st.stage.extra = vec![
            other(ItemKind::Neil, "restart"),
            other(ItemKind::Pr, "acme/api#99"),
            other(ItemKind::Run, "nightly"),
        ];
        st.hub.data.prs = data(vec![watched(1, false, true), watched(3, true, true)]);
        assert!(feed(&mut st));
        let ids: Vec<&str> = st.stage.extra.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["restart", "nightly", "acme/api#1", "acme/api#3"]);
        assert!(st.stage.extra.iter().all(|e| e.profile == "default"));
        assert!(!feed(&mut st), "the same data writes nothing");
        assert_eq!(fed(&st), None);
        // The pull requests are gone from the load: the other kinds stay.
        st.hub.data.prs.watched.clear();
        assert!(feed(&mut st));
        let ids: Vec<&str> = st.stage.extra.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["restart", "nightly"]);
        // The active profile files them.
        st.profile = "work".into();
        st.hub.data.prs = data(vec![watched(1, false, true)]);
        assert!(feed(&mut st));
        assert_eq!(st.stage.extra[2].profile, "work");
    }

    #[test]
    fn classic_feeds_nothing() {
        let mut st = UiState::default();
        assert_ne!(st.layout, LayoutKind::Stage, "classic is the default");
        st.hub.data.prs = data(vec![watched(1, false, true)]);
        assert!(!feed(&mut st));
        assert!(st.stage.extra.is_empty());
    }

    #[test]
    fn the_words_are_a_fixed_list() {
        let w = [PrWhy::Approve, PrWhy::Review, PrWhy::MergeMine].map(PrWhy::words);
        assert_eq!(
            w,
            ["ready to approve", "to review", "yours, ready to merge"]
        );
    }
}
