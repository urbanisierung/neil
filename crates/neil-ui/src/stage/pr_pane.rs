//! The pull-request pane (stage-spec §6.1 rows "Pull request to approve or review" and
//! "Pull request of mine, ready", §6.3, §12.3 "Pull request", §17 rows 16 and 17; PLAN task
//! 14.3). Feature-free and pure: the GUI (`gui/stage_pr.rs`) only maps a [`PrPaneVm`].
//!
//! - **Approve (I9, §6.3, §10, §18).** `Shift+A` on a pull request item runs the gate of
//!   the PRs view (`views::prs::selected`, the one the PR lens uses, [`super::hub_lens`]). A
//!   pull request that passes opens the stage confirm [`Confirm::ApprovePrs`] with its
//!   target pinned to the head shown now; one that does not shows the refused card with
//!   the reason in words, sends nothing and opens no confirm. `Ctrl+Enter` in the confirm
//!   is [`super::hub_lens::accept`]: it checks the gate again and sends at the pinned head
//!   (`Cmd::ApprovePrs`). Every other key closes the confirm and is used up (T2). Nothing
//!   here runs on an app event or on a repeat event, and an own pull request never passes
//!   the gate. `Shift+M` on "mine, ready" is the same path through [`Confirm::AutoMergePr`]
//!   and `views::prs::auto_mergeable`.
//! - **Evidence (§6.3).** The main column pages by block with `PgUp` `PgDn`: the
//!   description with the first files and the checks, more files, the discussion (it yields
//!   first: two entries, then "n more · PgDn"), the commits. The foot says where the person
//!   is and what the next pages hold. `d` makes the main column the diff, file by file;
//!   `PgDn` is the next page, `/` searches, the head says `file 2 of 23`.
//! - **"You opened n of m files."** counts the files the person paged to in the diff view of
//!   this pull request at this head. It is kept by (pull request, head commit), so a push
//!   starts the count again ([`PrState::opened`]). The ready card and the approve confirm
//!   say it.
//! - **Detail.** What the pane shows of the pull request is a [`PrDetail`], read off the UI
//!   thread by the window (`HubHooks::pr_detail`; read-only `gh`) when the item reaches the
//!   stage and for the next item of the queue ([`wants`]). It is kept by the id of the pull
//!   request in [`PrState`]. A failed read keeps what was last known and says why (§17 row
//!   17); it is asked again at the next poll of the pull requests, never per frame.
//!
//! Readings (the choice that keeps the rules):
//! - **A page of the diff** is [`DIFF_PAGE_LINES`] lines: the reducer knows no height.
//! - **The pages of the evidence** are made from the detail alone ([`pages`]): the first
//!   holds the description, the first [`FILES_FIRST`] files and the checks; then files
//!   [`FILES_PAGE`] at a time; the discussion; the commits. An empty discussion is one line
//!   on the first page.
//! - **`/` on a pull request** shows the diff view with its search field.
//! - **`Shift+O`** is bound by §12.3 for any object with a related object; a pull request
//!   has one when a session of Neil has opened it ([`related_session`]), and the key is
//!   drawn only when a pane beside can open (PLAN 12.2, [`super::dot::panes_beside_open`]).
use super::{
    CardNote, Confirm, Layer, ObjectRef, Press, StageAction, act,
    pr_items::PrWhy,
    queue::{ItemKey, ItemKind},
};
use crate::{Cmd, UiState, lineedit::LineEdit, model::PrLink, views::prs};
use neil_core::{
    SessionId,
    pr_detail::{PrCheck, PrComment, PrCommit, PrDetail, PrFile, PrReviewer},
};
use std::collections::{BTreeMap, BTreeSet};

/// Files on the first page of the evidence (with the description and the checks).
pub const FILES_FIRST: usize = 10;
/// Files on a later page.
pub const FILES_PAGE: usize = 15;
/// Entries of the discussion on its first page: it yields first (§6.3).
pub const DISCUSSION_FIRST: usize = 2;
/// Entries of the discussion on a later page.
pub const DISCUSSION_PAGE: usize = 5;
/// Commits on a page.
pub const COMMITS_PAGE: usize = 12;
/// Lines of the description that are shown.
pub const DESC_LINES: usize = 6;
/// Lines of the diff on a page.
pub const DIFF_PAGE_LINES: usize = 28;
/// Detail kept at most (pull requests).
const SLOTS_MAX: usize = 12;
/// Opened-file counts kept at most (pull request and head).
const OPENED_MAX: usize = 64;
/// Characters of a description or discussion line.
const LINE_MAX: usize = 120;

// ---------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------

/// What the window read of one pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// The last detail read; kept when a later read fails (§17 row 17: "Shown: last known").
    pub detail: Option<Box<PrDetail>>,
    /// The `Data::now` of the poll of pull requests the detail was read under.
    pub poll: i64,
    /// The last read failed: the short reason and the poll it failed under.
    pub failed: Option<(String, i64)>,
}

/// The pull requests the stage read, and the files the person opened. In memory only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrState {
    slots: BTreeMap<String, Slot>,
    /// The files shown in the diff view, by (pull request id, head commit).
    opened: BTreeMap<(String, String), BTreeSet<usize>>,
}

impl PrState {
    /// What was read of `id`.
    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.slots.get(id)
    }

    /// The window read `id`: `poll` is `Data::now` when the read started. Keeps what was
    /// last known on a failure (§17 row 17).
    pub fn finish(&mut self, id: &str, read: Result<PrDetail, String>, poll: i64) {
        let slot = self.slots.entry(id.to_string()).or_default();
        match read {
            Ok(d) => {
                slot.detail = Some(Box::new(d));
                slot.poll = poll;
                slot.failed = None;
            }
            Err(why) => slot.failed = Some((short_reason(&why), poll)),
        }
        if self.slots.len() > SLOTS_MAX
            && let Some(old) = self.slots.keys().find(|k| *k != id).cloned()
        {
            self.slots.remove(&old);
        }
    }

    /// The files of `id` shown in the diff view at `head`.
    pub fn opened(&self, id: &str, head: &str) -> usize {
        (self.opened.get(&(id.to_string(), head.to_string()))).map_or(0, BTreeSet::len)
    }

    fn mark(&mut self, id: &str, head: &str, file: usize) {
        let key = (id.to_string(), head.to_string());
        if self.opened.len() >= OPENED_MAX
            && !self.opened.contains_key(&key)
            && let Some(old) = self.opened.keys().next().cloned()
        {
            self.opened.remove(&old);
        }
        self.opened.entry(key).or_default().insert(file);
    }
}

/// The reason of a failed read, short and on one line.
fn short_reason(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 100 {
        format!("{} …", one.chars().take(98).collect::<String>().trim_end())
    } else {
        one
    }
}

/// The view state of one pull request pane. A pane is new for each object (`Pane::new`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrView {
    /// `d`: the main column is the diff.
    pub diff: bool,
    /// The evidence page, from 0.
    pub page: usize,
    /// The file of the diff view and its page.
    pub file: usize,
    pub file_page: usize,
    /// The search text of the diff view (`/`).
    pub find: String,
    /// Why the last `Shift+A` or `Shift+M` was refused: words, from the gate.
    pub refused: Option<String>,
    /// GitHub refused it after the confirm (§17 row 16): nothing changed there.
    pub refused_by_github: bool,
}

/// The id of the pull request in the pane in focus.
fn pane_id(st: &UiState) -> Option<&str> {
    match &st.stage_vm.pane()?.object {
        ObjectRef::Pr(id) => Some(id),
        _ => None,
    }
}

/// The title of pull request `repo#n` in the hub's data (watched, Neil's, external).
pub fn title_of(st: &UiState, repo: &str, n: u64) -> Option<String> {
    let d = &st.hub.data.prs;
    let hit = |r: &str, m: u64| r == repo && m == n;
    (d.watched
        .iter()
        .find(|p| hit(&p.repo, p.number))
        .map(|p| p.title.clone()))
    .or_else(|| (d.neil.iter().find(|p| hit(&p.repo, p.number))).map(|p| p.title.clone()))
    .or_else(|| (d.ext.iter().find(|p| hit(&p.repo, p.number))).map(|p| p.title.clone()))
}

/// `owner/name#N` as (repository, number).
pub fn split_id(id: &str) -> Option<(&str, u64)> {
    let (repo, n) = id.rsplit_once('#')?;
    Some((repo, n.parse().ok().filter(|n| *n > 0)?))
}

fn watched<'a>(d: &'a prs::Data, repo: &str, n: u64) -> Option<&'a prs::Watched> {
    d.watched.iter().find(|w| w.repo == repo && w.number == n)
}

fn detail_of<'a>(st: &'a UiState, id: &str) -> Option<&'a PrDetail> {
    st.stage_vm.pr.slot(id)?.detail.as_deref()
}

/// The head commit shown: the watched pull request's, else the one the detail was read at.
fn head_of(st: &UiState, id: &str) -> String {
    let known = split_id(id)
        .and_then(|(r, n)| watched(&st.hub.data.prs, r, n))
        .map(|w| w.head_sha.clone())
        .filter(|h| !h.is_empty());
    known.unwrap_or_else(|| detail_of(st, id).map_or_else(String::new, |d| d.head_sha.clone()))
}

fn sha7(h: &str) -> String {
    h.chars().take(7).collect()
}

/// Why the pull request is an item: the queue's reading, else the one of the data (the
/// rules of `pr_items`).
pub fn why_of(st: &UiState, id: &str) -> Option<PrWhy> {
    let queued = (st.stage.queue.items.iter())
        .find(|i| i.kind == ItemKind::Pr && i.key.id == id)
        .and_then(|i| i.pr);
    if queued.is_some() {
        return queued;
    }
    let (repo, n) = split_id(id)?;
    let d = &st.hub.data.prs;
    let w = watched(d, repo, n)?;
    Some(match (w.mine, w.ready) {
        (true, true) => PrWhy::MergeMine,
        (true, false) => return None,
        (false, _) if approve_gate(d, repo, n).is_ok() => PrWhy::Approve,
        (false, _) => PrWhy::Review,
    })
}

/// The session of Neil that opened the pull request (a related object, §12.3).
pub fn related_session(st: &UiState, id: &str) -> Option<SessionId> {
    let (repo, n) = split_id(id)?;
    (st.hub.data.prs.neil.iter())
        .find(|p| p.repo == repo && p.number == n)
        .map(|p| p.session.clone())
}

// ---------------------------------------------------------------------------------------
// The gates (I9): the PRs view's, not a second one
// ---------------------------------------------------------------------------------------

/// The gate of approve (`views::prs::selected`, the gate of the PR lens and of classic's
/// confirm): the pull request as a target pinned to the head that is shown now, or why it
/// may not be approved, in words.
pub fn approve_gate(d: &prs::Data, repo: &str, n: u64) -> Result<prs::PrTarget, String> {
    let marked = BTreeSet::from([(repo.to_string(), n)]);
    let (ok, skipped) = prs::selected(d, &marked);
    if let Some(t) = ok.into_iter().next() {
        return Ok(t);
    }
    let said = skipped.first().map_or("", String::as_str);
    let why = said.split_once(": ").map_or(said, |(_, w)| w);
    Err(if why == "your own pull request" {
        "Your own pull request: approve is never offered here.".to_string()
    } else if why.starts_with("policy:") {
        format!("Policy: approve is off for {repo}.")
    } else if let Some(r) = why.strip_prefix("not ready: ") {
        format!("Not ready: {r}.")
    } else if why == "head commit unknown" {
        "The head commit is unknown, so an approval cannot be pinned to it.".to_string()
    } else if why == "no longer listed" {
        "It is no longer listed.".to_string()
    } else {
        "It cannot be approved from here.".to_string()
    })
}

/// The gate of auto-merge (`views::prs::auto_mergeable`): the target pinned to the head
/// shown now, or why not.
pub fn auto_merge_gate(d: &prs::Data, repo: &str, n: u64) -> Result<prs::PrTarget, String> {
    let Some(w) = watched(d, repo, n) else {
        return Err("It is no longer listed.".into());
    };
    let t = prs::PrTarget {
        repo: w.repo.clone(),
        number: w.number,
        head: w.head_sha.clone(),
        title: w.title.clone(),
    };
    if !w.mine {
        return Err("Auto-merge is only for your own pull requests.".into());
    }
    if !(d.policies.iter()).any(|p| p.repo == repo && p.auto_merge_allowed) {
        return Err(format!("Policy: auto-merge is off for {repo}."));
    }
    if w.head_sha.is_empty() {
        return Err("The head commit is unknown, so auto-merge cannot be pinned to it.".into());
    }
    if prs::auto_mergeable(d, &t) {
        Ok(t)
    } else {
        Err("Auto-merge cannot be turned on from here.".into())
    }
}

// ---------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------

/// Whether the key of `a` acts on pull request `o` (§2.1 key rule); `None`: not decided
/// here, the general rule goes on. The rows of §6.1: approve is a key of a pull request of
/// another author (the gate refuses it, in words, when it does not pass); auto-merge of a
/// pull request of mine that is ready; `Shift+O` of one a session opened.
pub(super) fn can_act(st: &UiState, a: &StageAction, o: &ObjectRef) -> Option<bool> {
    let ObjectRef::Pr(id) = o else { return None };
    if *a == act::APPROVE {
        Some(matches!(
            why_of(st, id),
            Some(PrWhy::Approve | PrWhy::Review)
        ))
    } else if *a == act::AUTO_MERGE {
        Some(why_of(st, id) == Some(PrWhy::MergeMine))
    } else if *a == act::RELATED {
        Some(related_session(st, id).is_some())
    } else {
        None
    }
}

/// A key of the pull request pane in focus ([`super::answer::on_pane`]). `None`: not a
/// key of this pane that is decided here (the general rules go on).
pub(super) fn key(st: &mut UiState, action: &'static StageAction, k: &Press) -> Option<Vec<Cmd>> {
    let id = pane_id(st)?.to_string();
    let (repo, n) = split_id(&id).map(|(r, n)| (r.to_string(), n))?;
    let is = |a: &StageAction| action == a;
    let interesting = is(&act::APPROVE)
        || is(&act::AUTO_MERGE)
        || is(&act::DIFF)
        || is(&act::OPEN_PAGE)
        || is(&act::PAGE_UP)
        || is(&act::PAGE_DOWN);
    if !interesting {
        return None;
    }
    // A key ends the refused card of the key before it.
    if let Some(p) = st.stage_vm.pane_mut() {
        if matches!(
            p.input.note,
            Some(CardNote::ApproveRefused | CardNote::AutoMergeRefused)
        ) {
            p.input.note = None;
        }
        p.pr.refused = None;
    }
    if is(&act::APPROVE) || is(&act::AUTO_MERGE) {
        // Only a key-down of the person opens a confirm (F5: the registry drops a repeat
        // before this point; this holds it too).
        if k.repeat {
            return Some(vec![]);
        }
        let approve = is(&act::APPROVE);
        let gate = if approve {
            approve_gate(&st.hub.data.prs, &repo, n).map(|t| Confirm::ApprovePrs(vec![t], vec![]))
        } else {
            auto_merge_gate(&st.hub.data.prs, &repo, n).map(Confirm::AutoMergePr)
        };
        if let Some(p) = st.stage_vm.pane_mut() {
            match gate {
                Ok(c) => p.input.confirm = Some(c),
                Err(why) => {
                    p.pr.refused = Some(why);
                    p.pr.refused_by_github = false;
                    p.input.note = Some(if approve {
                        CardNote::ApproveRefused
                    } else {
                        CardNote::AutoMergeRefused
                    });
                }
            }
        }
        return Some(vec![]);
    }
    if is(&act::OPEN_PAGE) {
        return Some(PrLink::new(&repo, n).map(Cmd::OpenPr).into_iter().collect());
    }
    if is(&act::DIFF) {
        if let Some(p) = st.stage_vm.pane_mut() {
            p.pr.diff = !p.pr.diff;
            p.pr.file = 0;
            p.pr.file_page = 0;
        }
        mark_shown(st);
        return Some(vec![]);
    }
    let down = is(&act::PAGE_DOWN);
    page(st, &id, down);
    Some(vec![])
}

/// `PgDn` and `PgUp`: the next page of the evidence, or of the diff (and then the next
/// file). Pages are clamped to what the detail has.
fn page(st: &mut UiState, id: &str, down: bool) {
    if st.stage_vm.inset.is_some() {
        // The short pane of a visit: a pane of its own, not one of the stage.
        let Some(d) = detail_of(st, id).cloned() else {
            return;
        };
        if let Some(p) = st.stage_vm.pane_mut() {
            turn(&mut p.pr, &d, down);
        }
        mark_shown(st);
        return;
    }
    let at = st.stage_vm.focus;
    page_at(st, at, down);
}

/// One page down or up in stage pane `at`, as `PgDn` `PgUp` there (the wheel over it,
/// §4.3). Returns whether the page changed. Neither the focus nor a selection moves.
pub(super) fn page_at(st: &mut UiState, at: usize, down: bool) -> bool {
    let Some(ObjectRef::Pr(id)) = st.stage_vm.panes.get(at).map(|p| p.object.clone()) else {
        return false;
    };
    let Some(d) = detail_of(st, &id).cloned() else {
        return false;
    };
    let Some(p) = st.stage_vm.panes.get_mut(at) else {
        return false;
    };
    let was = p.pr.clone();
    turn(&mut p.pr, &d, down);
    let moved = p.pr != was;
    if p.pr.diff && p.pr.file < d.files.len() {
        let file = p.pr.file;
        st.stage_vm.pr.mark(&id, &d.head_sha, file);
    }
    moved
}

/// The pane `at` shows a pull request with more than one page in its main column: the
/// wheel has something to page.
pub(super) fn pages_more_than_one(st: &UiState, at: usize) -> bool {
    let Some(p) = st.stage_vm.panes.get(at) else {
        return false;
    };
    let ObjectRef::Pr(id) = &p.object else {
        return false;
    };
    let Some(d) = detail_of(st, id) else {
        return false;
    };
    if p.pr.diff {
        let total: usize = (0..d.files.len()).map(|f| diff_pages(d.files.get(f))).sum();
        total > 1
    } else {
        pages(d).len() > 1
    }
}

fn turn(v: &mut PrView, d: &PrDetail, down: bool) {
    if v.diff {
        let pages_of = |f: usize| diff_pages(d.files.get(f));
        if down {
            if v.file_page + 1 < pages_of(v.file) {
                v.file_page += 1;
            } else if v.file + 1 < d.files.len() {
                v.file += 1;
                v.file_page = 0;
            }
        } else if v.file_page > 0 {
            v.file_page -= 1;
        } else if v.file > 0 {
            v.file -= 1;
            v.file_page = pages_of(v.file) - 1;
        }
    } else {
        let last = pages(d).len().saturating_sub(1);
        v.page = if down {
            (v.page + 1).min(last)
        } else {
            v.page.saturating_sub(1)
        };
    }
}

/// The write of `Shift+A` came back refused because the head moved after the confirm (§17
/// row 16): the refused card of the pane that shows `id`, with the head at the confirm and
/// the head now (seven characters each). `Shift+A` again opens a confirm for the head now.
/// Reading: the window calls this from the answer of the write (the writer's `head moved`
/// refusal); nothing here reads GitHub.
pub fn approve_refused_moved(st: &mut UiState, id: &str, confirmed: &str, now: &str) {
    let short = |s: &str| s.chars().take(7).collect::<String>();
    let why = format!(
        "GitHub refused: the head moved. It was {} when you confirmed. It is {} now.",
        short(confirmed),
        short(now)
    );
    for p in &mut st.stage_vm.panes {
        if matches!(&p.object, ObjectRef::Pr(s) if s == id) {
            p.pr.refused = Some(why.clone());
            p.pr.refused_by_github = true;
            p.input.note = Some(CardNote::ApproveRefused);
        }
    }
}

/// The file the diff view shows now is opened (§6.3): kept by (pull request, head).
fn mark_shown(st: &mut UiState) {
    let Some(id) = pane_id(st).map(str::to_string) else {
        return;
    };
    let Some(v) = st.stage_vm.pane().map(|p| p.pr.clone()).filter(|v| v.diff) else {
        return;
    };
    let Some(head) = detail_of(st, &id)
        .filter(|d| v.file < d.files.len())
        .map(|d| d.head_sha.clone())
    else {
        return;
    };
    st.stage_vm.pr.mark(&id, &head, v.file);
}

/// The detail of the pull request in focus arrived: a diff view that waited for it counts
/// its first file now. Called by the app after [`PrState::finish`].
pub fn arrived(st: &mut UiState) {
    mark_shown(st);
}

/// `Esc` in the diff view goes back to the evidence first. Returns whether it did.
pub(super) fn peel(st: &mut UiState) -> bool {
    match st.stage_vm.pane_mut() {
        Some(p) if matches!(p.object, ObjectRef::Pr(_)) && p.pr.diff => {
            p.pr.diff = false;
            true
        }
        _ => false,
    }
}

/// `/` on a pull request (§6.3): the diff view with its search field. Returns whether the
/// pane in focus is a pull request (the key is then this pane's, not a layer of the shell).
pub(super) fn on_find(st: &mut UiState, action: &StageAction) -> bool {
    if *action != act::FIND_IN_PANE || pane_id(st).is_none() {
        return false;
    }
    if let Some(p) = st.stage_vm.pane_mut() {
        p.pr.diff = true;
        p.pr.refused = None;
    }
    st.stage_vm.layer = Some(Layer::Find);
    mark_shown(st);
    true
}

/// A key while the search field is open over a pull request. Text and editing keys change
/// the text and jump to the first match from the page on; `Enter` and `Down` close the
/// field and keep the text. Returns whether the key was the field's.
pub(super) fn find_key(st: &mut UiState, action: Option<&'static StageAction>, k: &Press) -> bool {
    let Some(id) = pane_id(st).map(str::to_string) else {
        return false;
    };
    match action {
        None => {
            let Some(p) = st.stage_vm.pane_mut() else {
                return false;
            };
            let mut buf = LineEdit::with_text(&p.pr.find, false);
            super::commit::edit(&mut buf, k);
            if buf.text != p.pr.find {
                p.pr.find = buf.text.clone();
                jump_to_match(st, &id);
            }
        }
        Some(a) if *a == act::FILTER_ACCEPT || *a == act::FILTER_TO_LIST => {
            if !k.repeat {
                st.stage_vm.layer = None;
            }
        }
        Some(_) => return false,
    }
    true
}

/// The first page at or after the one shown whose lines hold the search text, wrapping to
/// the start; the page stays when nothing matches.
fn jump_to_match(st: &mut UiState, id: &str) {
    let Some(d) = detail_of(st, id).cloned() else {
        return;
    };
    let Some(v) = st.stage_vm.pane().map(|p| p.pr.clone()) else {
        return;
    };
    if let Some((file, file_page)) = find_from(&d, &v.find, (v.file, v.file_page))
        && let Some(p) = st.stage_vm.pane_mut()
    {
        p.pr.file = file;
        p.pr.file_page = file_page;
    }
    mark_shown(st);
}

fn matches_line(line: &str, q: &str) -> bool {
    !q.is_empty() && line.to_lowercase().contains(&q.to_lowercase())
}

/// The (file, page) of the first match at or after `from`, wrapping.
fn find_from(d: &PrDetail, q: &str, from: (usize, usize)) -> Option<(usize, usize)> {
    if q.is_empty() {
        return None;
    }
    let hits: Vec<(usize, usize)> = (d.files.iter().enumerate())
        .flat_map(|(i, f)| {
            let mut pages: Vec<usize> = (f.patch.iter().enumerate())
                .filter(|(_, l)| matches_line(l, q))
                .map(|(n, _)| n / DIFF_PAGE_LINES)
                .collect();
            pages.dedup();
            pages.into_iter().map(move |p| (i, p))
        })
        .collect();
    hits.iter()
        .copied()
        .find(|h| *h >= from)
        .or_else(|| hits.first().copied())
}

fn match_count(d: &PrDetail, q: &str) -> usize {
    if q.is_empty() {
        return 0;
    }
    (d.files.iter())
        .flat_map(|f| f.patch.iter())
        .filter(|l| matches_line(l, q))
        .count()
}

/// The words of the confirm that follow the pull request's (§6.3: "the approve confirm say
/// `You opened 2 of 23 files.`"). `None`: the confirm is not about a pull request pane.
pub(super) fn confirm_note(st: &UiState, c: &Confirm) -> Option<String> {
    if !matches!(c, Confirm::ApprovePrs(..) | Confirm::AutoMergePr(_)) {
        return None;
    }
    let id = pane_id(st)?;
    Some(opened_words(st, id))
}

fn opened_words(st: &UiState, id: &str) -> String {
    match detail_of(st, id) {
        Some(d) => format!(
            "You opened {} of {} files.",
            st.stage_vm.pr.opened(id, &head_of(st, id)),
            d.files.len()
        ),
        None => "The files are not loaded: you opened none.".to_string(),
    }
}

// ---------------------------------------------------------------------------------------
// Loading: what the window asks for
// ---------------------------------------------------------------------------------------

/// The pull requests whose detail the window reads now: the one on the stage and the next
/// item of the queue (§3 prefetch), when nothing is known of them, when the last read
/// failed under an earlier poll (§17 row 17: retried at the next poll), or when the head
/// moved since the read (once per poll). `asked`: reads in flight. Cheap: a few lookups.
pub fn wants(st: &UiState, asked: &BTreeSet<String>) -> Vec<String> {
    let on_stage = pane_id(st).map(|id| ItemKey::new(ItemKind::Pr, id));
    let on_stage_any = st.stage_vm.pane().and_then(|p| match &p.object {
        ObjectRef::Session(id) => Some(ItemKey::new(ItemKind::Ask, id.as_str())),
        ObjectRef::Pr(id) => Some(ItemKey::new(ItemKind::Pr, id.as_str())),
        _ => None,
    });
    let next = super::queue::prefetch_next(&st.stage.queue, on_stage_any.as_ref())
        .filter(|k| k.kind == ItemKind::Pr);
    let mut out: Vec<String> = Vec::new();
    for key in on_stage.into_iter().chain(next) {
        let id = key.id;
        if asked.contains(&id) || out.contains(&id) {
            continue;
        }
        let Some((repo, n)) = split_id(&id) else {
            continue;
        };
        if watched(&st.hub.data.prs, repo, n).is_none() {
            continue;
        }
        if due(st, &id) {
            out.push(id);
        }
    }
    out
}

/// Whether the detail of `id` is to be read: never read, failed under an earlier poll of
/// the pull requests, or read at a head that is no longer the one shown (once a poll). The
/// cache is by (pull request, head): a poll that did not move the head reads nothing.
fn due(st: &UiState, id: &str) -> bool {
    let poll = st.hub.data.prs.now;
    match st.stage_vm.pr.slot(id) {
        None => true,
        Some(s) => match (&s.failed, &s.detail) {
            (Some((_, at)), _) => *at != poll,
            (None, Some(d)) => {
                let head = head_of(st, id);
                s.poll != poll && !head.is_empty() && head != d.head_sha
            }
            (None, None) => true,
        },
    }
}

/// B51: how long the selection of the PR lens stays on a row before its detail is read
/// (`gui/app.rs` waits this long, then asks [`lens_still_wants`]): moving through the rows
/// reads only the row the person stops on.
pub const LENS_SETTLE_MS: u64 = 250;

/// B51: the watched pull request selected in the PR lens in focus (a Neil row, an external
/// row or a group head is none).
fn lens_pr(st: &UiState) -> Option<String> {
    if super::lens::lens_in_focus(st) != Some(super::LensId::PullRequests) {
        return None;
    }
    prs::selected_watched(st).map(|w| format!("{}#{}", w.repo, w.number))
}

/// B51: the read the PR lens wants: its selected watched pull request, when it is due
/// ([`due`]) and not being read (`asked`). At most one read a pull request is in flight.
pub fn lens_wants(st: &UiState, asked: &BTreeSet<String>) -> Option<String> {
    lens_pr(st).filter(|id| !asked.contains(id) && due(st, id))
}

/// B51: after [`LENS_SETTLE_MS`]: `id` is still the selection of the lens and still due.
pub fn lens_still_wants(st: &UiState, id: &str) -> bool {
    lens_pr(st).as_deref() == Some(id) && due(st, id)
}

/// B51: what the stage knows of the checks, reviewers and files of a watched pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LensRead<'a> {
    /// Not read yet at the head shown.
    Reading,
    /// The last read failed: the short reason.
    Failed(&'a str),
    /// Read at the head shown (or the last known when a later read failed at that head).
    Known(&'a PrDetail),
}

/// B51: [`LensRead`] of `id`. A detail read at another head than the one the watch shows
/// is not shown as this head's.
pub fn lens_read<'a>(st: &'a UiState, id: &str) -> LensRead<'a> {
    let Some(s) = st.stage_vm.pr.slot(id) else {
        return LensRead::Reading;
    };
    let shown = split_id(id)
        .and_then(|(r, n)| watched(&st.hub.data.prs, r, n))
        .map_or("", |w| w.head_sha.as_str());
    match (&s.detail, &s.failed) {
        (Some(d), _) if shown.is_empty() || shown == d.head_sha => LensRead::Known(d),
        (_, Some((why, _))) => LensRead::Failed(why),
        _ => LensRead::Reading,
    }
}

// ---------------------------------------------------------------------------------------
// The view-model
// ---------------------------------------------------------------------------------------

/// One row of a block of the evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvRow {
    /// A line of text (description, a note).
    Text(String),
    /// A changed file; `opened`: it was shown in the diff view at this head.
    File {
        path: String,
        add: u64,
        del: u64,
        opened: bool,
    },
    Check {
        name: String,
        bucket: String,
    },
    Comment {
        author: String,
        text: String,
    },
    Commit {
        sha: String,
        headline: String,
        author: String,
    },
    /// "3 more · PgDn".
    More(String),
}

/// A block of the evidence page: its caption (with a count) and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvBlock {
    pub title: String,
    pub rows: Vec<EvRow>,
}

/// How a line of a diff reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Add,
    Del,
    Hunk,
    Meta,
    Ctx,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    /// The line holds the search text.
    pub hit: bool,
}

/// What the main column shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrMain {
    /// The detail is not here: loading, or a failed read with nothing known (§17 row 17).
    State { text: String, warn: bool },
    Evidence {
        /// §17 row 17 on a failed read with a last known detail.
        note: Option<String>,
        blocks: Vec<EvBlock>,
        foot: String,
    },
    Diff {
        /// `file 2 of 23`.
        head: String,
        path: String,
        add: u64,
        del: u64,
        lines: Vec<DiffLine>,
        foot: String,
        /// The search field is open: its text.
        find: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardTone {
    /// Ready to approve or to merge.
    Ready,
    /// To review, or refused.
    Warn,
}

/// The ready card (§6.3): its word, lines and the count of opened files. It keeps its
/// lower boundary and 12 px under it (`neil.css`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyCard {
    pub tone: CardTone,
    pub head: String,
    pub lines: Vec<String>,
    /// `You opened 2 of 23 files.`
    pub opened: String,
}

/// The refused card of `Shift+A` (§17 row 16): the reason, in words; nothing was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedCard {
    pub head: String,
    pub reason: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrPaneVm {
    pub id: String,
    pub main: PrMain,
    pub card: ReadyCard,
    pub refused: Option<RefusedCard>,
    /// `checks · 3 pass · 1 fail` and the checks (right column).
    pub checks_head: String,
    pub checks: Vec<PrCheck>,
    /// The review of the pull request: `review · changes requested`.
    pub review_head: String,
    pub reviewers: Vec<PrReviewer>,
    /// The policy tags: `approve on`, `auto-merge off`.
    pub policy: Vec<String>,
}

/// The kinds of pages of the evidence, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    First,
    Files(std::ops::Range<usize>),
    Discussion(std::ops::Range<usize>),
    Commits(std::ops::Range<usize>),
}

/// The pages of the evidence of `d`: the first (description, files, checks), more files,
/// the discussion (two entries first, §6.3), the commits.
fn pages(d: &PrDetail) -> Vec<Page> {
    let mut v = vec![Page::First];
    let mut at = FILES_FIRST.min(d.files.len());
    while at < d.files.len() {
        let to = (at + FILES_PAGE).min(d.files.len());
        v.push(Page::Files(at..to));
        at = to;
    }
    let n = d.comments.len();
    if n > 0 {
        let first = DISCUSSION_FIRST.min(n);
        v.push(Page::Discussion(0..first));
        let mut at = first;
        while at < n {
            let to = (at + DISCUSSION_PAGE).min(n);
            v.push(Page::Discussion(at..to));
            at = to;
        }
    }
    let mut at = 0;
    while at < d.commits.len() {
        let to = (at + COMMITS_PAGE).min(d.commits.len());
        v.push(Page::Commits(at..to));
        at = to;
    }
    v
}

/// What a page is called in the foot ("files 11–23", "discussion", "commits").
fn page_name(p: &Page) -> String {
    match p {
        Page::First => "description".to_string(),
        Page::Files(r) if r.len() == 1 => format!("file {}", r.start + 1),
        Page::Files(r) => format!("files {}–{}", r.start + 1, r.end),
        Page::Discussion(_) => "discussion".to_string(),
        Page::Commits(_) => "commits".to_string(),
    }
}

fn diff_pages(f: Option<&PrFile>) -> usize {
    f.map_or(1, |f| f.patch.len().div_ceil(DIFF_PAGE_LINES).max(1))
}

fn line_of(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > LINE_MAX {
        format!(
            "{} …",
            one.chars()
                .take(LINE_MAX - 2)
                .collect::<String>()
                .trim_end()
        )
    } else {
        one
    }
}

/// The counts of the checks as words (`3 pass · 1 fail · 1 pending`).
pub fn checks_words(checks: &[PrCheck]) -> String {
    let n = |b: &[&str]| {
        checks
            .iter()
            .filter(|c| b.contains(&c.bucket.as_str()))
            .count()
    };
    let mut parts = vec![];
    for (word, buckets) in [
        ("pass", &["pass"][..]),
        ("fail", &["fail", "cancel"]),
        ("pending", &["pending"]),
        ("skipped", &["skipping"]),
    ] {
        let c = n(buckets);
        if c > 0 {
            parts.push(format!("{c} {word}"));
        }
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join(" · ")
    }
}

fn evidence(st: &UiState, id: &str, d: &PrDetail, v: &PrView, note: Option<String>) -> PrMain {
    let all = pages(d);
    let at = v.page.min(all.len() - 1);
    let head = head_of(st, id);
    let file_row = |i: usize, f: &PrFile| EvRow::File {
        path: f.path.clone(),
        add: f.additions,
        del: f.deletions,
        opened: st
            .stage_vm
            .pr
            .opened
            .get(&(id.to_string(), d.head_sha.clone()))
            .is_some_and(|s| s.contains(&i))
            && d.head_sha == head,
    };
    let mut blocks = vec![];
    match &all[at] {
        Page::First => {
            let lines: Vec<EvRow> = (d.body.lines())
                .map(line_of)
                .filter(|l| !l.is_empty())
                .take(DESC_LINES)
                .map(EvRow::Text)
                .collect();
            let lines = if lines.is_empty() {
                vec![EvRow::Text("No description.".into())]
            } else {
                lines
            };
            blocks.push(EvBlock {
                title: "Description".into(),
                rows: lines,
            });
            let shown = FILES_FIRST.min(d.files.len());
            blocks.push(EvBlock {
                title: if shown < d.files.len() {
                    format!("Files · 1–{shown} of {}", d.files.len())
                } else {
                    format!("Files · {}", d.files.len())
                },
                rows: (d.files.iter().enumerate())
                    .take(shown)
                    .map(|(i, f)| file_row(i, f))
                    .collect(),
            });
            let failing: Vec<String> = (d.checks.iter())
                .filter(|c| matches!(c.bucket.as_str(), "fail" | "cancel"))
                .map(|c| c.name.clone())
                .collect();
            let mut rows = vec![EvRow::Text(checks_words(&d.checks))];
            if !failing.is_empty() {
                rows.push(EvRow::Text(format!("failing: {}", failing.join(", "))));
            }
            blocks.push(EvBlock {
                title: "Checks".into(),
                rows,
            });
            if d.comments.is_empty() {
                blocks.push(EvBlock {
                    title: "Discussion".into(),
                    rows: vec![EvRow::Text("Nothing said yet.".into())],
                });
            }
        }
        Page::Files(r) => blocks.push(EvBlock {
            title: format!("Files · {}–{} of {}", r.start + 1, r.end, d.files.len()),
            rows: (d.files.iter().enumerate())
                .skip(r.start)
                .take(r.len())
                .map(|(i, f)| file_row(i, f))
                .collect(),
        }),
        Page::Discussion(r) => {
            let mut rows: Vec<EvRow> = (d.comments[r.clone()].iter())
                .map(|c: &PrComment| EvRow::Comment {
                    author: c.author.clone(),
                    text: line_of(&c.body),
                })
                .collect();
            let left = d.comments.len() - r.end;
            if left > 0 {
                rows.push(EvRow::More(format!("{left} more · PgDn")));
            }
            blocks.push(EvBlock {
                title: format!("Discussion · {}", d.comments.len()),
                rows,
            });
        }
        Page::Commits(r) => blocks.push(EvBlock {
            title: format!("Commits · {}", d.commits.len()),
            rows: (d.commits[r.clone()].iter())
                .map(|c: &PrCommit| EvRow::Commit {
                    sha: c.sha.clone(),
                    headline: c.headline.clone(),
                    author: c.author.clone(),
                })
                .collect(),
        }),
    }
    // The foot: where the person is and what the next pages hold (§6.3).
    let mut next: Vec<String> = vec![];
    for p in all.iter().skip(at + 1) {
        let name = page_name(p);
        if next.last() != Some(&name) || !matches!(p, Page::Discussion(_)) {
            next.push(name);
        }
        if next.len() == 3 {
            break;
        }
    }
    let n = all.len();
    let mut foot = format!("Evidence page {} of {n}", at + 1);
    if !next.is_empty() {
        foot.push_str(&format!(" · PgDn {}", next.join(", ")));
    }
    if at > 0 {
        foot.push_str(" · PgUp back");
    }
    PrMain::Evidence { note, blocks, foot }
}

pub(super) fn diff_kind(l: &str) -> DiffKind {
    if l.starts_with("@@") {
        DiffKind::Hunk
    } else if l.starts_with("+++")
        || l.starts_with("---")
        || l.starts_with("diff ")
        || l.starts_with("index ")
        || l.starts_with("new file")
        || l.starts_with("deleted file")
        || l.starts_with("similarity")
        || l.starts_with("rename ")
        || l.starts_with("Binary")
    {
        DiffKind::Meta
    } else if l.starts_with('+') {
        DiffKind::Add
    } else if l.starts_with('-') {
        DiffKind::Del
    } else {
        DiffKind::Ctx
    }
}

fn diff_main(d: &PrDetail, v: &PrView, find_open: bool) -> PrMain {
    let find = find_open.then(|| v.find.clone());
    let Some(f) = d.files.get(v.file) else {
        return PrMain::Diff {
            head: "no files".into(),
            path: String::new(),
            add: 0,
            del: 0,
            lines: vec![DiffLine {
                kind: DiffKind::Meta,
                text: "This pull request changes no file.".into(),
                hit: false,
            }],
            foot: "d evidence".into(),
            find,
        };
    };
    let pages = diff_pages(Some(f));
    let page = v.file_page.min(pages - 1);
    let mut lines: Vec<DiffLine> = (f.patch.iter())
        .skip(page * DIFF_PAGE_LINES)
        .take(DIFF_PAGE_LINES)
        .map(|l| DiffLine {
            kind: diff_kind(l),
            text: l.clone(),
            hit: matches_line(l, &v.find),
        })
        .collect();
    if f.patch.is_empty() {
        let text = if d.diff_note.is_empty() {
            "No text diff for this file (binary, or too large).".to_string()
        } else {
            format!("The diff could not be read: {}", d.diff_note)
        };
        lines.push(DiffLine {
            kind: DiffKind::Meta,
            text,
            hit: false,
        });
    }
    let mut foot = format!(
        "File {} of {} · page {} of {pages}",
        v.file + 1,
        d.files.len(),
        page + 1
    );
    if v.file + 1 < d.files.len() || page + 1 < pages {
        foot.push_str(" · PgDn next page");
    }
    if v.file > 0 || page > 0 {
        foot.push_str(" · PgUp back");
    }
    foot.push_str(" · / search · d evidence");
    if !v.find.is_empty() {
        let n = match_count(d, &v.find);
        foot.push_str(&if n == 0 {
            format!(" · “{}”: no match", v.find)
        } else {
            format!(
                " · “{}”: {n} match{}",
                v.find,
                if n == 1 { "" } else { "es" }
            )
        });
    }
    PrMain::Diff {
        head: format!("file {} of {}", v.file + 1, d.files.len()),
        path: f.path.clone(),
        add: f.additions,
        del: f.deletions,
        lines,
        foot,
        find,
    }
}

fn card(st: &UiState, id: &str, why: Option<PrWhy>) -> ReadyCard {
    let head = head_of(st, id);
    let head_line = if head.is_empty() {
        "head commit unknown".to_string()
    } else {
        format!("head {}", sha7(&head))
    };
    let (repo, n) = split_id(id).unwrap_or(("", 0));
    let w = watched(&st.hub.data.prs, repo, n);
    let (tone, word, mut lines) = match why {
        Some(PrWhy::Approve) => (
            CardTone::Ready,
            "Ready to approve",
            vec![head_line, "Approve is pinned to this commit.".to_string()],
        ),
        Some(PrWhy::MergeMine) => (
            CardTone::Ready,
            "Yours, ready to merge",
            vec![
                head_line,
                "Auto-merge waits for the required checks.".to_string(),
            ],
        ),
        _ => {
            let mut l = vec![head_line];
            match approve_gate(&st.hub.data.prs, repo, n) {
                Err(why) => l.push(why),
                Ok(_) => l.push("Not offered for approval.".to_string()),
            }
            (CardTone::Warn, "To review", l)
        }
    };
    if why != Some(PrWhy::Approve)
        && let Some(w) = w
        && !w.mine
        && !w.ready
    {
        lines.truncate(1);
        lines.push(format!("Not ready: {}.", w.reasons.join(", ")).replace(": .", "."));
    }
    ReadyCard {
        tone,
        head: word.to_string(),
        lines,
        opened: opened_words(st, id),
    }
}

fn policy_tags(d: &prs::Data, repo: &str) -> Vec<String> {
    match d.policies.iter().find(|p| p.repo == repo) {
        Some(p) => vec![
            format!("approve {}", if p.approve_allowed { "on" } else { "off" }),
            format!(
                "auto-merge {}",
                if p.auto_merge_allowed { "on" } else { "off" }
            ),
        ],
        None => vec!["policy: nothing allowed".to_string()],
    }
}

/// The view-model of the pull request pane in focus. `None`: the pane is no pull request.
pub fn vm(st: &UiState) -> Option<PrPaneVm> {
    let p = st.stage_vm.pane()?;
    let ObjectRef::Pr(id) = &p.object else {
        return None;
    };
    let (repo, _) = split_id(id).unwrap_or(("", 0));
    let slot = st.stage_vm.pr.slot(id);
    let detail = slot.and_then(|s| s.detail.as_deref());
    let find_open = st.stage_vm.layer == Some(Layer::Find);
    let main = match (detail, slot.and_then(|s| s.failed.as_ref())) {
        (None, None) => PrMain::State {
            text: "Loading the pull request…".into(),
            warn: false,
        },
        (None, Some((why, _))) => PrMain::State {
            text: format!(
                "Could not load the pull request — {why}. It is read again at the next check. Down moves on."
            ),
            warn: true,
        },
        (Some(d), failed) => {
            let note = failed.map(|(why, _)| {
                format!("Could not load the pull request — {why}. Shown: last known.")
            });
            if p.pr.diff {
                diff_main(d, &p.pr, find_open)
            } else {
                evidence(st, id, d, &p.pr, note)
            }
        }
    };
    let refused = (p.pr.refused.as_ref())
        .filter(|_| {
            matches!(
                p.input.note,
                Some(CardNote::ApproveRefused | CardNote::AutoMergeRefused)
            )
        })
        .map(|why| RefusedCard {
            head: if matches!(p.input.note, Some(CardNote::AutoMergeRefused)) {
                "Auto-merge not turned on".to_string()
            } else {
                "Not approved".to_string()
            },
            reason: why.clone(),
            note: if p.pr.refused_by_github {
                "Nothing changed on GitHub."
            } else {
                "Nothing was sent."
            }
            .to_string(),
        });
    Some(PrPaneVm {
        id: id.clone(),
        main,
        card: card(st, id, why_of(st, id)),
        refused,
        checks_head: format!(
            "Checks · {}",
            checks_words(detail.map_or(&[][..], |d| &d.checks))
        ),
        checks: detail.map(|d| d.checks.clone()).unwrap_or_default(),
        review_head: "Review".to_string(),
        reviewers: detail.map(|d| d.reviewers.clone()).unwrap_or_default(),
        policy: policy_tags(&st.hub.data.prs, repo),
    })
}

// ---------------------------------------------------------------------------------------
// Demo data
// ---------------------------------------------------------------------------------------

/// The detail of a demo pull request (`neil demo`, no network): made-up and the same on
/// every start. The head is the one the demo's watch rows have (`demo.rs`).
pub fn demo_detail(repo: &str, number: u64) -> PrDetail {
    let head = format!("{:07x}{:033x}", number * 7919 + 4242, number);
    let (n_files, comments): (usize, &[(&str, &str)]) = match number {
        301 => (
            23,
            &[
                (
                    "reviewer",
                    "Can the cursor be opaque? The client should not parse it.",
                ),
                ("alice", "Yes, base64 of the last id. Pushed."),
                ("bot", "Coverage 91% (+1.2)."),
                ("reviewer", "The default page size of 50 is fine by me."),
                ("alice", "Docs updated in docs/API.md."),
            ],
        ),
        302 => (4, &[("bot", "Coverage 89% (-0.1).")]),
        88 => (
            7,
            &[
                ("bob", "Rebasing on main."),
                (
                    "reviewer",
                    "Contrast of the muted text is low in the dark theme.",
                ),
            ],
        ),
        _ => (
            3,
            &[(
                "reviewer",
                "Please keep the old knob as an alias for one release.",
            )],
        ),
    };
    let names = [
        "src/sessions/list.rs",
        "src/sessions/cursor.rs",
        "src/api/routes.rs",
        "src/api/page.rs",
        "docs/API.md",
        "tests/sessions_list.rs",
        "src/settings.rs",
        "src/theme/dark.rs",
    ];
    let files: Vec<PrFile> = (0..n_files)
        .map(|i| {
            // #88 (dark mode) changes the theme and settings files first.
            let name = names[(i + if number == 88 { 6 } else { 0 }) % names.len()];
            let path = if i < names.len() {
                name.to_string()
            } else {
                format!(
                    "src/part{}/{}",
                    i / names.len(),
                    name.rsplit('/').next().unwrap_or(name)
                )
            };
            let add = 3 + (i as u64 * 5) % 17;
            let del = (i as u64 * 3) % 7;
            let mut patch = vec![
                format!("diff --git a/{path} b/{path}"),
                format!("--- a/{path}"),
                format!("+++ b/{path}"),
                format!("@@ -10,{} +10,{} @@", del + 4, add + 4),
            ];
            for k in 0..add.max(del) + 4 {
                if k < del {
                    patch.push(format!("-    let old_{k} = lookup({k});"));
                }
                if k < add {
                    patch.push(format!("+    let cursor_{k} = decode(page.cursor, {k});"));
                }
                patch.push(format!("     keep_{k}();"));
            }
            PrFile {
                path,
                additions: add,
                deletions: del,
                patch,
            }
        })
        .collect();
    PrDetail {
        head_sha: head,
        body: format!(
            "Adds cursor pagination to the list of sessions.\nThe cursor is opaque; the page size defaults to 50.\nSee docs/API.md for the new query parameters.\n\nTests cover the first, a middle and the last page of {repo}#{number}."
        ),
        checks: demo_checks(number),
        comments: comments
            .iter()
            .map(|(a, b)| PrComment {
                author: (*a).into(),
                body: (*b).into(),
            })
            .collect(),
        commits: [
            ("a1b2c3d", "Add the cursor type"),
            ("b2c3d4e", "Page the list by cursor"),
            ("c3d4e5f", "Document the parameters"),
        ]
        .iter()
        .map(|(s, h)| PrCommit {
            sha: (*s).into(),
            headline: (*h).into(),
            author: "alice".into(),
        })
        .collect(),
        reviewers: demo_reviewers(number),
        files,
        diff_note: String::new(),
    }
}

/// The checks of a demo pull request (B51: the PR lens shows them by name). The watched
/// demo rows say why each is not ready (`demo.rs`): #88 waits on one required check.
fn demo_checks(number: u64) -> Vec<PrCheck> {
    let mut v: Vec<(&str, &str)> = vec![
        ("test (ubuntu)", "pass"),
        ("lint", "pass"),
        (
            "build (macos)",
            if number == 88 { "pending" } else { "pass" },
        ),
    ];
    if number == 88 {
        v.extend([
            ("e2e (chromium)", "pass"),
            ("visual diff (optional)", "fail"),
            ("preview deploy", "skipping"),
        ]);
    }
    (v.into_iter())
        .map(|(n, b)| PrCheck {
            name: n.into(),
            bucket: b.into(),
        })
        .collect()
}

/// The reviewers of a demo pull request: #303 has changes requested (its demo reason).
fn demo_reviewers(number: u64) -> Vec<PrReviewer> {
    let v: &[(&str, &str)] = match number {
        303 => &[("reviewer", "CHANGES_REQUESTED"), ("carol", "COMMENTED")],
        88 => &[("carol", "APPROVED"), ("reviewer", "COMMENTED")],
        _ => &[("reviewer", "COMMENTED")],
    };
    (v.iter())
        .map(|(a, s)| PrReviewer {
            author: (*a).into(),
            state: (*s).into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        stage::{Pane, StageKind, queue},
        views::prs::{Data, RepoPolicy, Watched},
    };

    fn w(n: u64, mine: bool, ready: bool, head: &str) -> Watched {
        Watched {
            repo: "acme/api".into(),
            number: n,
            title: format!("pr {n}"),
            author: "alice".into(),
            mine,
            ready,
            reasons: if ready {
                vec![]
            } else {
                vec!["behind base".into()]
            },
            head_sha: head.into(),
            url: String::new(),
            label: "team".into(),
        }
    }

    fn state() -> UiState {
        let mut st = UiState {
            ..Default::default()
        };
        st.hub.data.prs = Data {
            watched: vec![
                w(301, false, true, &"a".repeat(40)),
                w(302, true, true, &"b".repeat(40)),
                w(303, false, false, &"c".repeat(40)),
                w(305, false, true, ""),
            ],
            policies: vec![RepoPolicy {
                repo: "acme/api".into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            }],
            now: 100,
            ..Default::default()
        };
        st
    }

    fn show(st: &mut UiState, n: u64) {
        let p = Pane::new(ObjectRef::Pr(format!("acme/api#{n}")), StageKind::Triage);
        st.stage_vm.panes = vec![p];
        st.stage_vm.focus = 0;
    }

    fn load(st: &mut UiState, n: u64, d: PrDetail) {
        st.stage_vm
            .pr
            .finish(&format!("acme/api#{n}"), Ok(d), st.hub.data.prs.now);
    }

    fn detail(files: usize, comments: usize, commits: usize) -> PrDetail {
        let mut d = demo_detail("acme/api", 301);
        d.files.truncate(files);
        d.comments.resize(
            comments,
            PrComment {
                author: "x".into(),
                body: "y".into(),
            },
        );
        d.commits.resize(
            commits,
            PrCommit {
                sha: "abcdef0".into(),
                headline: "c".into(),
                author: "a".into(),
            },
        );
        d.head_sha = "a".repeat(40);
        d
    }

    fn main_foot(st: &UiState) -> String {
        match vm(st).unwrap().main {
            PrMain::Evidence { foot, .. } => foot,
            PrMain::Diff { foot, .. } => foot,
            PrMain::State { text, .. } => text,
        }
    }

    /// B19, §4.3: the wheel over a pull request pane out of the focus pages it as `PgDn`
    /// `PgUp` there, two notches a page; the focus and the pane in focus stay.
    #[test]
    fn the_wheel_pages_a_pull_request_pane_out_of_the_focus() {
        use crate::stage::panes::{WHEEL_PAGE_ROWS, Wheel, wheel_pane, wheel_target};
        let mut st = state();
        st.win_w = 302.0;
        show(&mut st, 301);
        let s = ObjectRef::Session(neil_core::SessionId::new());
        st.stage_vm.panes.insert(0, Pane::new(s, StageKind::Focus));
        st.stage_vm.focus = 0;
        assert_eq!(wheel_target(&st, 250.0, None), Wheel::None, "no detail yet");
        load(&mut st, 301, detail(23, 5, 3));
        assert_eq!(wheel_target(&st, 250.0, None), Wheel::Pages(1));
        let half = WHEEL_PAGE_ROWS / 2;
        assert!(!wheel_pane(&mut st, 1, half), "half a page");
        assert!(wheel_pane(&mut st, 1, half));
        assert_eq!(st.stage_vm.panes[1].pr.page, 1);
        // A turn the other way starts again; up past the first page stays there.
        assert!(!wheel_pane(&mut st, 1, half) && !wheel_pane(&mut st, 1, -half));
        assert!(wheel_pane(&mut st, 1, -half));
        assert_eq!(st.stage_vm.panes[1].pr.page, 0);
        assert!(!wheel_pane(&mut st, 1, -10 * WHEEL_PAGE_ROWS));
        // Far down: the last page, no further.
        assert!(wheel_pane(&mut st, 1, 99 * WHEEL_PAGE_ROWS));
        assert_eq!(st.stage_vm.panes[1].pr.page, 4);
        assert_eq!(st.stage_vm.focus, 0, "the focus stays");
        assert!(matches!(st.stage_vm.panes[0].object, ObjectRef::Session(_)));
        // The diff view: file by file, and a file the wheel showed counts as opened.
        st.stage_vm.panes[1].pr.diff = true;
        let head = "a".repeat(40);
        assert_eq!(st.stage_vm.pr.opened("acme/api#301", &head), 0);
        assert!(wheel_pane(&mut st, 1, WHEEL_PAGE_ROWS));
        let v = &st.stage_vm.panes[1].pr;
        assert_eq!((v.file, v.file_page), (1, 0));
        assert_eq!(st.stage_vm.pr.opened("acme/api#301", &head), 1);
        // A pane with one page has nothing to page.
        st.stage_vm.panes[1].pr.diff = false;
        load(&mut st, 301, detail(1, 0, 0));
        assert_eq!(wheel_target(&st, 250.0, None), Wheel::None);
    }

    #[test]
    fn pages_follow_the_blocks_and_the_foot_names_the_next_ones() {
        let mut st = state();
        show(&mut st, 301);
        // 23 files, 5 entries of discussion, 3 commits: description and the first ten
        // files · files 11–23 · the discussion (2, then 3) · commits.
        load(&mut st, 301, detail(23, 5, 3));
        assert_eq!(
            main_foot(&st),
            "Evidence page 1 of 5 · PgDn files 11–23, discussion, commits"
        );
        // The discussion's two pages are one name in the foot.
        let d = detail(23, 2, 3);
        load(&mut st, 301, d);
        assert_eq!(
            main_foot(&st),
            "Evidence page 1 of 4 · PgDn files 11–23, discussion, commits"
        );
        st.stage_vm.pane_mut().unwrap().pr.page = 2;
        let PrMain::Evidence { blocks, .. } = vm(&st).unwrap().main else {
            panic!()
        };
        assert_eq!(blocks[0].title, "Discussion · 2");
        assert_eq!(blocks[0].rows.len(), 2);
    }

    #[test]
    fn the_discussion_yields_first() {
        let mut st = state();
        show(&mut st, 301);
        load(&mut st, 301, detail(3, 5, 1));
        // page 1 first, then the discussion.
        st.stage_vm.pane_mut().unwrap().pr.page = 1;
        let PrMain::Evidence { blocks, .. } = vm(&st).unwrap().main else {
            panic!()
        };
        let rows = &blocks[0].rows;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2], EvRow::More("3 more · PgDn".into()));
        st.stage_vm.pane_mut().unwrap().pr.page = 2;
        let PrMain::Evidence { blocks, .. } = vm(&st).unwrap().main else {
            panic!()
        };
        assert_eq!(blocks[0].rows.len(), 3);
    }

    #[test]
    fn loading_and_failed_states_say_what_and_one_key() {
        let mut st = state();
        show(&mut st, 301);
        assert_eq!(main_foot(&st), "Loading the pull request…");
        st.stage_vm
            .pr
            .finish("acme/api#301", Err("HTTP 502".into()), 100);
        assert_eq!(
            main_foot(&st),
            "Could not load the pull request — HTTP 502. It is read again at the next check. Down moves on."
        );
        // A failure after a good read keeps the detail and says why.
        load(&mut st, 301, detail(3, 0, 1));
        st.stage_vm
            .pr
            .finish("acme/api#301", Err("HTTP 502".into()), 101);
        let PrMain::Evidence { note, .. } = vm(&st).unwrap().main else {
            panic!()
        };
        assert_eq!(
            note.as_deref(),
            Some("Could not load the pull request — HTTP 502. Shown: last known.")
        );
    }

    #[test]
    fn wants_loads_the_stage_item_and_the_next_one_once_per_poll() {
        let mut st = state();
        show(&mut st, 301);
        let none = BTreeSet::new();
        assert_eq!(wants(&st, &none), vec!["acme/api#301".to_string()]);
        let asked = BTreeSet::from(["acme/api#301".to_string()]);
        assert!(wants(&st, &asked).is_empty());
        load(&mut st, 301, detail(3, 0, 1));
        assert!(wants(&st, &none).is_empty());
        // A failed read is asked again at the next poll, not before.
        st.stage_vm
            .pr
            .finish("acme/api#301", Err("HTTP 502".into()), 100);
        assert!(wants(&st, &none).is_empty());
        st.hub.data.prs.now = 160;
        assert_eq!(wants(&st, &none), vec!["acme/api#301".to_string()]);
        // The head moved: read once under the new poll, then not again.
        load(&mut st, 301, detail(3, 0, 1));
        st.hub.data.prs.watched[0].head_sha = "d".repeat(40);
        st.hub.data.prs.now = 220;
        assert_eq!(wants(&st, &none), vec!["acme/api#301".to_string()]);
        st.stage_vm
            .pr
            .finish("acme/api#301", Ok(detail(3, 0, 1)), 220);
        assert!(wants(&st, &none).is_empty());
        // The next item of the queue is read too.
        let mut st = state();
        st.stage.queue = std::sync::Arc::new(queue::Queue {
            items: ["acme/api#301", "acme/api#303"]
                .iter()
                .map(|id| queue::QueueItem {
                    key: ItemKey::new(ItemKind::Pr, *id),
                    kind: ItemKind::Pr,
                    ask: None,
                    since: 0,
                    wait_at_least: false,
                    pinned: false,
                    skipped: false,
                    derived: false,
                    profile: "default".into(),
                    here: true,
                    watched: false,
                    title: String::new(),
                    repo: "acme/api".into(),
                    pr: Some(PrWhy::Review),
                    why: None,
                })
                .collect(),
            ..Default::default()
        });
        show(&mut st, 301);
        assert_eq!(
            wants(&st, &none),
            vec!["acme/api#301".to_string(), "acme/api#303".to_string()]
        );
    }

    fn diff_state() -> UiState {
        let mut st = state();
        show(&mut st, 301);
        load(&mut st, 301, detail(23, 5, 3));
        st
    }

    fn press(st: &mut UiState, a: &'static StageAction) -> Option<Vec<Cmd>> {
        let c: crate::KeyChord = "x".parse().unwrap();
        let k = Press {
            chord: &c,
            typed: None,
            class: crate::stage::PrevEvent::NonText,
            repeat: false,
            sel: None,
            now_ms: 0,
            dot_armed: false,
        };
        key(st, a, &k)
    }

    #[test]
    fn diff_pages_file_by_file_and_counts_the_files_opened() {
        let mut st = diff_state();
        press(&mut st, &act::DIFF);
        let PrMain::Diff {
            head, foot, lines, ..
        } = vm(&st).unwrap().main
        else {
            panic!()
        };
        assert_eq!(head, "file 1 of 23");
        assert!(foot.starts_with("File 1 of 23 · page 1 of "), "{foot}");
        assert!(lines.len() <= DIFF_PAGE_LINES);
        let head_sha = "a".repeat(40);
        assert_eq!(st.stage_vm.pr.opened("acme/api#301", &head_sha), 1);
        // Page down through the first file to the second.
        let pages = diff_pages(detail_of(&st, "acme/api#301").unwrap().files.first());
        for _ in 0..pages {
            press(&mut st, &act::PAGE_DOWN);
        }
        let PrMain::Diff { head, .. } = vm(&st).unwrap().main else {
            panic!()
        };
        assert_eq!(head, "file 2 of 23");
        assert_eq!(st.stage_vm.pr.opened("acme/api#301", &head_sha), 2);
        assert_eq!(
            opened_words(&st, "acme/api#301"),
            "You opened 2 of 23 files."
        );
        // The same file again counts once; going back does not unopen.
        press(&mut st, &act::PAGE_UP);
        assert_eq!(st.stage_vm.pr.opened("acme/api#301", &head_sha), 2);
        assert_eq!(vm(&st).unwrap().card.opened, "You opened 2 of 23 files.");
    }

    #[test]
    fn the_count_starts_again_when_the_head_moves() {
        let mut st = diff_state();
        press(&mut st, &act::DIFF);
        assert_eq!(
            opened_words(&st, "acme/api#301"),
            "You opened 1 of 23 files."
        );
        // A push: the board has another head; the detail of the old one is still shown.
        st.hub.data.prs.watched[0].head_sha = "e".repeat(40);
        assert_eq!(
            opened_words(&st, "acme/api#301"),
            "You opened 0 of 23 files."
        );
        // The detail of the new head arrives; the diff view counts its first file there.
        let mut d = detail(23, 5, 3);
        d.head_sha = "e".repeat(40);
        load(&mut st, 301, d);
        arrived(&mut st);
        assert_eq!(
            opened_words(&st, "acme/api#301"),
            "You opened 1 of 23 files."
        );
        assert_eq!(st.stage_vm.pr.opened("acme/api#301", &"a".repeat(40)), 1);
    }

    #[test]
    fn search_jumps_to_the_first_page_with_a_match() {
        let mut st = diff_state();
        let d = detail_of(&st, "acme/api#301").unwrap().clone();
        // `keep_5();` is on the second file's patch (it has more than 5 lines).
        assert!(find_from(&d, "no such text", (0, 0)).is_none());
        let at = find_from(&d, "KEEP_3()", (1, 0));
        assert_eq!(at.map(|a| a.0), Some(1));
        press(&mut st, &act::DIFF);
        assert!(on_find(&mut st, &act::FIND_IN_PANE));
        assert_eq!(st.stage_vm.layer, Some(Layer::Find));
        let c: crate::KeyChord = "k".parse().unwrap();
        for t in ["c", "u", "r", "s", "o", "r", "_", "1", "0"] {
            let c2: crate::KeyChord = t.parse().unwrap_or_else(|_| c.clone());
            let k = Press {
                chord: &c2,
                typed: Some(t),
                class: crate::stage::PrevEvent::Text,
                repeat: false,
                sel: None,
                now_ms: 0,
                dot_armed: false,
            };
            assert!(find_key(&mut st, None, &k));
        }
        assert_eq!(st.stage_vm.pane().unwrap().pr.find, "cursor_10");
        let foot = main_foot(&st);
        assert!(foot.contains("“cursor_10”"), "{foot}");
        // Esc peels the diff view back to the evidence.
        st.stage_vm.layer = None;
        assert!(peel(&mut st));
        assert!(!peel(&mut st));
    }

    #[test]
    fn approve_gate_is_the_prs_gate_with_words() {
        let st = state();
        let d = &st.hub.data.prs;
        let t = approve_gate(d, "acme/api", 301).unwrap();
        assert_eq!((t.number, t.head.as_str()), (301, "a".repeat(40).as_str()));
        assert_eq!(
            approve_gate(d, "acme/api", 302).unwrap_err(),
            "Your own pull request: approve is never offered here."
        );
        assert_eq!(
            approve_gate(d, "acme/api", 303).unwrap_err(),
            "Not ready: behind base."
        );
        assert_eq!(
            approve_gate(d, "acme/api", 305).unwrap_err(),
            "The head commit is unknown, so an approval cannot be pinned to it."
        );
        assert_eq!(
            approve_gate(d, "acme/api", 999).unwrap_err(),
            "It is no longer listed."
        );
        let mut off = d.clone();
        off.policies[0].approve_allowed = false;
        assert_eq!(
            approve_gate(&off, "acme/api", 301).unwrap_err(),
            "Policy: approve is off for acme/api."
        );
        // Auto-merge: mine only, with the policy and a head.
        assert!(auto_merge_gate(d, "acme/api", 302).is_ok());
        assert_eq!(
            auto_merge_gate(d, "acme/api", 301).unwrap_err(),
            "Auto-merge is only for your own pull requests."
        );
    }

    #[test]
    fn shift_a_opens_the_confirm_only_when_the_gate_passes() {
        let mut st = state();
        show(&mut st, 301);
        assert!(matches!(press(&mut st, &act::APPROVE).as_deref(), Some([])));
        let p = st.stage_vm.pane().unwrap();
        match &p.input.confirm {
            Some(Confirm::ApprovePrs(items, skipped)) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].head, "a".repeat(40));
                assert!(skipped.is_empty());
            }
            c => panic!("{c:?}"),
        }
        // Own, not ready, no head: the refused card, no confirm.
        for (n, why) in [
            (302, "Your own pull request: approve is never offered here."),
            (303, "Not ready: behind base."),
            (
                305,
                "The head commit is unknown, so an approval cannot be pinned to it.",
            ),
        ] {
            let mut st = state();
            show(&mut st, n);
            assert!(matches!(press(&mut st, &act::APPROVE).as_deref(), Some([])));
            let p = st.stage_vm.pane().unwrap();
            assert!(p.input.confirm.is_none(), "#{n}");
            assert_eq!(p.input.note, Some(CardNote::ApproveRefused));
            let r = vm(&st).unwrap().refused.unwrap();
            assert_eq!((r.head.as_str(), r.reason.as_str()), ("Not approved", why));
            assert_eq!(r.note, "Nothing was sent.");
            // Any next key of the pane ends the card.
            press(&mut st, &act::DIFF);
            assert!(vm(&st).unwrap().refused.is_none());
        }
    }

    #[test]
    fn the_head_is_pinned_when_the_confirm_opens() {
        let mut st = state();
        show(&mut st, 301);
        press(&mut st, &act::APPROVE);
        // A push under the open confirm: the board's head moves.
        st.hub.data.prs.watched[0].head_sha = "f".repeat(40);
        let c = st
            .stage_vm
            .pane_mut()
            .unwrap()
            .input
            .confirm
            .take()
            .unwrap();
        let out = super::super::hub_lens::accept(&mut st, c);
        match out.as_slice() {
            [Cmd::ApprovePrs(items, _)] => assert_eq!(items[0].head, "a".repeat(40)),
            o => panic!("{o:?}"),
        }
        // The same with the gate gone (now mine): nothing leaves.
        let mut st = state();
        show(&mut st, 301);
        press(&mut st, &act::APPROVE);
        st.hub.data.prs.watched[0].mine = true;
        let c = st
            .stage_vm
            .pane_mut()
            .unwrap()
            .input
            .confirm
            .take()
            .unwrap();
        assert!(super::super::hub_lens::accept(&mut st, c).is_empty());
    }

    #[test]
    fn shift_m_is_auto_merge_of_my_ready_pull_request() {
        let mut st = state();
        show(&mut st, 302);
        press(&mut st, &act::AUTO_MERGE);
        assert!(matches!(
            st.stage_vm.pane().unwrap().input.confirm,
            Some(Confirm::AutoMergePr(_))
        ));
        let mut st = state();
        show(&mut st, 301);
        press(&mut st, &act::AUTO_MERGE);
        let p = st.stage_vm.pane().unwrap();
        assert!(p.input.confirm.is_none());
        assert_eq!(p.input.note, Some(CardNote::AutoMergeRefused));
        assert_eq!(
            vm(&st).unwrap().refused.unwrap().reason,
            "Auto-merge is only for your own pull requests."
        );
    }

    #[test]
    fn a_repeat_event_opens_nothing() {
        let mut st = state();
        show(&mut st, 301);
        let c: crate::KeyChord = "A".parse().unwrap();
        let k = Press {
            chord: &c,
            typed: None,
            class: crate::stage::PrevEvent::NonText,
            repeat: true,
            sel: None,
            now_ms: 0,
            dot_armed: false,
        };
        assert!(matches!(
            key(&mut st, &act::APPROVE, &k).as_deref(),
            Some([])
        ));
        assert!(st.stage_vm.pane().unwrap().input.confirm.is_none());
    }

    #[test]
    fn keys_are_drawn_by_the_rows_of_the_spec() {
        let st = state();
        let o = |n: u64| ObjectRef::Pr(format!("acme/api#{n}"));
        // To approve and to review: approve; mine: auto-merge, never approve.
        assert_eq!(can_act(&st, &act::APPROVE, &o(301)), Some(true));
        assert_eq!(can_act(&st, &act::APPROVE, &o(303)), Some(true));
        assert_eq!(can_act(&st, &act::APPROVE, &o(302)), Some(false));
        assert_eq!(can_act(&st, &act::AUTO_MERGE, &o(302)), Some(true));
        assert_eq!(can_act(&st, &act::AUTO_MERGE, &o(301)), Some(false));
        // Shift+O: only with a session of Neil on it, and a pane beside (PLAN 12.2).
        assert_eq!(can_act(&st, &act::RELATED, &o(301)), Some(false));
        assert_eq!(can_act(&st, &act::DIFF, &o(301)), None);
    }

    #[test]
    fn the_confirm_says_how_many_files_were_opened() {
        let mut st = diff_state();
        press(&mut st, &act::DIFF);
        press(&mut st, &act::APPROVE);
        let p = st.stage_vm.pane().unwrap();
        let c = p.input.confirm.clone().unwrap();
        assert_eq!(
            confirm_note(&st, &c).as_deref(),
            Some("You opened 1 of 23 files.")
        );
        assert_eq!(confirm_note(&st, &Confirm::Archive), None);
    }

    #[test]
    fn open_gives_the_pull_request_page() {
        let mut st = state();
        show(&mut st, 301);
        let out = press(&mut st, &act::OPEN_PAGE).unwrap();
        assert!(
            matches!(out.as_slice(), [Cmd::OpenPr(l)] if *l == PrLink::new("acme/api", 301).unwrap())
        );
    }

    #[test]
    fn the_card_names_the_head_and_the_policy() {
        let mut st = state();
        show(&mut st, 301);
        let v = vm(&st).unwrap();
        assert_eq!(v.card.head, "Ready to approve");
        assert_eq!(v.card.lines[0], format!("head {}", "a".repeat(7)));
        assert_eq!(v.policy, ["approve on", "auto-merge on"]);
        show(&mut st, 303);
        let v = vm(&st).unwrap();
        assert_eq!(v.card.head, "To review");
        assert_eq!(v.card.tone, CardTone::Warn);
        assert!(
            v.card.lines.iter().any(|l| l == "Not ready: behind base."),
            "{:?}",
            v.card.lines
        );
        show(&mut st, 302);
        assert_eq!(vm(&st).unwrap().card.head, "Yours, ready to merge");
    }

    #[test]
    fn the_demo_detail_is_deterministic_and_has_the_head_of_the_demo_rows() {
        let a = demo_detail("acme/api", 301);
        assert_eq!(a, demo_detail("acme/api", 301));
        assert_eq!(a.files.len(), 23);
        assert_eq!(a.head_sha, format!("{:07x}{:033x}", 301 * 7919 + 4242, 301));
        assert!(a.files.iter().all(|f| !f.patch.is_empty()));
        assert_eq!(a.comments.len(), 5);
    }

    // B51: the detail of the watched pull request selected in the PR lens.

    /// Shot 282 (`ONLY=watch`): the demo's watched #88 has checks of every kind, two
    /// reviewers and its files, with no network.
    #[test]
    fn the_demo_gives_the_watched_prs_checks_reviewers_and_files() {
        let d = demo_detail("acme/web", 88);
        let has = |b: &str| d.checks.iter().any(|c| c.bucket == b);
        assert!(has("fail") && has("pending") && has("pass") && has("skipping"));
        assert_eq!(d.reviewers.len(), 2);
        assert_eq!(d.files[0].path, "src/settings.rs");
        let r = demo_detail("acme/api", 303).reviewers;
        assert_eq!(r[0].state, "CHANGES_REQUESTED");
    }

    /// The PR lens in focus with the row of `acme/api#n` selected.
    fn lens_on(st: &mut UiState, n: u64) {
        use crate::views::list;
        let p = Pane::new(
            ObjectRef::Lens(super::super::LensId::PullRequests),
            StageKind::Focus,
        );
        st.stage_vm.panes = vec![p];
        st.stage_vm.focus = 0;
        let key = format!("acme/api#{n}");
        let vis = list::visible(&prs::rows(st), &st.hub.prs.list);
        st.hub.prs.list.sel = vis.iter().position(|r| r.key == key).expect("row");
    }

    fn plain(st: &UiState) -> Vec<String> {
        prs::detail(st)
    }

    #[test]
    fn the_lens_asks_for_its_selected_watched_pr_once_and_keeps_it_by_head() {
        let mut st = state();
        let none = BTreeSet::new();
        // No lens: nothing is asked.
        assert_eq!(lens_wants(&st, &none), None);
        lens_on(&mut st, 303);
        let id = "acme/api#303".to_string();
        assert_eq!(lens_wants(&st, &none), Some(id.clone()));
        assert!(lens_still_wants(&st, &id));
        // In flight: not asked again.
        let asked = BTreeSet::from([id.clone()]);
        assert_eq!(lens_wants(&st, &asked), None);
        // The selection moved on before the wait ended: the read is dropped.
        lens_on(&mut st, 301);
        assert!(!lens_still_wants(&st, &id));
        lens_on(&mut st, 303);
        // Read at the head shown: kept; a poll that did not move the head reads nothing.
        let mut d = demo_detail("acme/api", 303);
        d.head_sha = "c".repeat(40);
        st.stage_vm.pr.finish(&id, Ok(d.clone()), 100);
        assert_eq!(lens_wants(&st, &none), None);
        st.hub.data.prs.now = 160;
        assert_eq!(lens_wants(&st, &none), None);
        // The head moved: read once more under the new poll.
        st.hub.data.prs.watched[2].head_sha = "e".repeat(40);
        assert_eq!(lens_wants(&st, &none), Some(id.clone()));
        d.head_sha = "e".repeat(40);
        st.stage_vm.pr.finish(&id, Ok(d), 160);
        assert_eq!(lens_wants(&st, &none), None);
        // A Neil row or a group head is not a watched PR: nothing is asked.
        st.hub.prs.list.sel = 0;
        assert_eq!(lens_wants(&st, &none), None);
    }

    #[test]
    fn the_lens_detail_says_reading_then_the_reason_of_a_failed_read() {
        let mut st = state();
        lens_on(&mut st, 303);
        assert!(
            plain(&st).iter().any(|l| l == "reading checks…"),
            "{:?}",
            plain(&st)
        );
        st.stage_vm.pr.finish(
            "acme/api#303",
            Err("gh: HTTP 502\n  bad gateway".into()),
            100,
        );
        let v = plain(&st);
        assert!(!v.iter().any(|l| l == "reading checks…"));
        assert!(
            v.iter()
                .any(|l| l == "Checks, reviewers and files not read: gh: HTTP 502 bad gateway"),
            "{v:?}"
        );
    }

    #[test]
    fn the_lens_detail_shows_checks_failed_first_reviewers_and_top_files() {
        let mut st = state();
        lens_on(&mut st, 303);
        let mut d = demo_detail("acme/api", 303);
        d.head_sha = "c".repeat(40);
        d.checks = [
            ("lint", "pass"),
            ("e2e", "fail"),
            ("build", "pending"),
            ("a-docs", "skipping"),
        ]
        .iter()
        .map(|(n, b)| PrCheck {
            name: (*n).into(),
            bucket: (*b).into(),
        })
        .collect();
        d.reviewers = vec![
            PrReviewer {
                author: "carol".into(),
                state: "APPROVED".into(),
            },
            PrReviewer {
                author: "dan".into(),
                state: "CHANGES_REQUESTED".into(),
            },
        ];
        d.files = (0..7u64)
            .map(|i| PrFile {
                path: format!("src/f{i}.rs"),
                additions: i * 2,
                deletions: 1,
                patch: vec![],
            })
            .collect();
        st.stage_vm.pr.finish("acme/api#303", Ok(d), 100);
        let v = plain(&st);
        let at = |s: &str| {
            v.iter()
                .position(|l| l == s)
                .unwrap_or_else(|| panic!("{s}: {v:?}"))
        };
        assert!(!v.iter().any(|l| l == "reading checks…"));
        let head = at("Checks · 1 failing · 1 running · 1 passing · 1 skipped");
        assert_eq!(
            v[head + 1..head + 5],
            [
                "failing  e2e",
                "running  build",
                "passing  lint",
                "skipped  a-docs"
            ]
        );
        assert!(at("Reviewers") < at("dan  changes requested"));
        assert!(at("dan  changes requested") < at("carol  approved"));
        let files = at("Files · 7 · +42 −7");
        assert_eq!(v[files + 1], "+12 −1  src/f6.rs");
        assert_eq!(v[files + 5], "+4 −1  src/f2.rs");
        assert_eq!(v[files + 6], "2 more files");
        // Before the checklist of 282.
        assert!(files < at("Ready to approve when:"));
        // A head that moved since the read is not shown as the head's checks.
        st.hub.data.prs.watched[2].head_sha = "e".repeat(40);
        let v = plain(&st);
        assert!(v.iter().any(|l| l == "reading checks…"), "{v:?}");
        assert!(!v.iter().any(|l| l == "failing  e2e"));
    }
}
