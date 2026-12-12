//! Find across all projects (`/`, docs/FIND.md, decision E3 of
//! docs/design/tui/10-eval-r2.md) and the needs-you jump (`g`, V1).
//!
//! The index is one lowercase string per row, built off the loop with the snapshot
//! ([`Index::build`], `Snapshot::find`); the loop only scans it. While the bar is open the
//! Activities lane lists the hits; Enter jumps (selects the project, unfolds what hides the
//! row, selects the row), Esc clears the text, then closes and restores the selection.

use super::rows::{self, ASel, LOOSE};
use super::{Lane, Msg as LMsg};
use crate::rt::Fx;
use crate::ui::Role;
use crate::ui::tree::{Act, Fold, Row, Tree, TreeData};
use crate::ui::{Node, text};
use crate::views::status::Badge;
use crate::{App, Msg as Root};
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use neil_storage::{ActivityRow, ProjectRow};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Hit id of the result list.
pub const ID: &str = "lanes.find";
/// Hits shown at most; the rest is counted ("n more").
pub const SHOWN: usize = 50;
/// Characters the find field keeps.
pub const MAX: usize = 200;
/// From this many columns a hit shows its whole project path first.
const WIDE: u16 = 160;
/// Between the fields of one indexed row (never typed).
const SEP: char = '\u{1}';

/// What a hit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Project(ProjectId),
    Act(ActivityId),
    /// Branch `b` of a session activity (an index into its read refs).
    Branch(ActivityId, usize),
    /// PR `p` of branch `b`.
    Pr(ActivityId, usize, usize),
}

/// One indexed row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub target: Target,
    /// The project it is listed in ([`LOOSE`] for a loose session); a project's own id.
    pub proj: ProjectId,
    /// In an archived project (not listed in the lanes).
    pub archived: bool,
    /// Newest first among equals.
    pub at: i64,
    /// The field names, in the order of the fields in `hay`.
    pub fields: &'static [&'static str],
    /// Lowercase fields joined by an unprintable separator.
    pub hay: Box<str>,
}

/// The find index of a snapshot (an `Arc` in `Snapshot::find`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub rows: Vec<Entry>,
}

const P_FIELDS: &[&str] = &["name", "note", "repo"];
const A_FIELDS: &[&str] = &["title", "id", "repo", "account", "kind"];
const NOTE_FIELDS: &[&str] = &["title", "id", "repo", "account", "kind", "text"];
const APR_FIELDS: &[&str] = &["title", "PR", "repo", "account", "kind"];
const B_FIELDS: &[&str] = &["branch", "repo"];
const PR_FIELDS: &[&str] = &["PR", "title", "branch", "repo"];

fn hay(parts: &[&str]) -> Box<str> {
    let mut s = String::with_capacity(parts.iter().map(|p| p.len() + 1).sum());
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            s.push(SEP);
        }
        s.extend(p.chars().filter(|c| *c != SEP).flat_map(char::to_lowercase));
    }
    s.into()
}

impl Index {
    /// BLOCKS nothing, but costs O(rows): built on the job that reads the snapshot.
    /// `projects` are all of them (archived ones too); `loose` as `Snapshot::loose`.
    pub fn build(projects: &[ProjectRow], acts: &[ActivityRow], loose: &[ActivityId]) -> Self {
        Self::build_with(projects, acts, loose, &[])
    }

    /// [`Index::build`] with the text of note rows (`Snapshot::notes`).
    pub fn build_with(
        projects: &[ProjectRow],
        acts: &[ActivityRow],
        loose: &[ActivityId],
        notes: &[(ActivityId, String)],
    ) -> Self {
        let mut rows = Vec::with_capacity(projects.len() + acts.len());
        let archived = |p: ProjectId| {
            projects
                .iter()
                .find(|x| x.id == p)
                .is_none_or(|x| x.archived_at.is_some())
        };
        for p in projects {
            rows.push(Entry {
                target: Target::Project(p.id),
                proj: p.id,
                archived: p.archived_at.is_some(),
                at: p.created_at,
                fields: P_FIELDS,
                hay: hay(&[&p.name, &p.note, &p.repos.join(" ")]),
            });
        }
        let is_loose = |a: &ActivityRow| {
            a.project_id.is_none()
                && (loose.contains(&a.id) || a.parent_id.is_some_and(|q| loose.contains(&q)))
        };
        for a in acts {
            let proj = match a.project_id {
                Some(p) => p,
                None if is_loose(a) => LOOSE,
                // Unsorted: not in the lanes (the add-activity picker lists it).
                None => continue,
            };
            // A row whose key is a pull request (`owner/name#12`) gets the PR fields.
            let pr = a.kind == ActivityKind::Pr || a.kind == ActivityKind::WatchPr;
            rows.push(Entry {
                target: Target::Act(a.id),
                proj,
                archived: proj != LOOSE && archived(proj),
                at: a.updated_at,
                fields: if pr { APR_FIELDS } else { A_FIELDS },
                hay: hay(&[
                    &a.title,
                    &a.key,
                    a.repo.as_deref().unwrap_or(""),
                    a.account.as_deref().unwrap_or(""),
                    a.kind.label(),
                ]),
            });
            if let Some((_, t)) = notes.iter().find(|(x, _)| *x == a.id)
                && let Some(e) = rows.last_mut()
            {
                e.fields = NOTE_FIELDS;
                e.hay = hay(&[
                    &a.title,
                    &a.key,
                    a.repo.as_deref().unwrap_or(""),
                    a.account.as_deref().unwrap_or(""),
                    a.kind.label(),
                    t,
                ]);
            }
        }
        Index { rows }
    }
}

/// The entries of the read branches and PRs (few; built per scan, from the lanes' refs).
pub fn ref_entries(app: &App) -> Vec<Entry> {
    let snap = &app.home.snap;
    let mut out = Vec::new();
    for (a, r) in &app.lanes.refs {
        let Some(e) = snap.find.rows.iter().find(|e| e.target == Target::Act(*a)) else {
            continue;
        };
        for (b, br) in r.rows.iter().enumerate() {
            let repo = br.repo.as_deref().unwrap_or("");
            out.push(Entry {
                target: Target::Branch(*a, b),
                fields: B_FIELDS,
                hay: hay(&[&br.name, repo]),
                ..e.clone()
            });
            for (p, pr) in br.prs.iter().enumerate() {
                out.push(Entry {
                    target: Target::Pr(*a, b, p),
                    fields: PR_FIELDS,
                    hay: hay(&[&format!("#{}", pr.pr.number), &pr.pr.title, &br.name, repo]),
                    ..e.clone()
                });
            }
        }
    }
    out
}

/// The words of a query (lowercase).
pub fn words(q: &str) -> Vec<String> {
    q.split_whitespace().map(str::to_lowercase).collect()
}

/// The score of `w` in `hay`: the substring arm of `neil_ui::palette::score` (a word start
/// counts more, an early hit counts more), on bytes; `None` when it does not occur.
fn word_score(w: &memchr::memmem::Finder<'_>, hay: &[u8]) -> Option<i32> {
    let n = w.needle().len() as i32;
    w.find_iter(hay)
        .map(|i| {
            let start = i == 0 || !hay[i - 1].is_ascii_alphanumeric() && hay[i - 1] < 0x80;
            200 + if start { 40 } else { 0 } + n * 4 - (i as i32).min(30)
        })
        .max()
}

fn finders(words: &[String]) -> Vec<memchr::memmem::Finder<'_>> {
    (words.iter())
        .map(|w| memchr::memmem::Finder::new(w.as_bytes()))
        .collect()
}

fn score_with(f: &[memchr::memmem::Finder<'_>], hay: &str) -> Option<i32> {
    let b = hay.as_bytes();
    // Every word first (cheap), the score only for a row that matches.
    if !f.iter().all(|w| w.find(b).is_some()) {
        return None;
    }
    let mut t = 0;
    for w in f {
        t += word_score(w, b)?;
    }
    Some(t)
}

/// Every word occurs (in any order): the summed score.
pub fn score(words: &[String], hay: &str) -> Option<i32> {
    score_with(&finders(words), hay)
}

/// What a scan keeps.
pub struct Filter<'a> {
    /// `None`: all projects; else the projects in scope.
    pub scope: Option<&'a BTreeSet<ProjectId>>,
    pub archived: bool,
    pub needs: &'a dyn Fn(Target) -> bool,
}

/// The best [`SHOWN`] hits of `words` over `rows` (best first: score, needs you, newest),
/// and how many matched in all. Pure, no allocation per row that does not match.
pub fn scan<'a>(
    rows: impl Iterator<Item = &'a Entry>,
    words: &[String],
    f: &Filter<'_>,
) -> (Vec<Target>, usize) {
    if words.is_empty() {
        return (vec![], 0);
    }
    let fs = finders(words);
    let mut hits: Vec<(i32, bool, i64, Target)> = Vec::new();
    for e in rows {
        if (e.archived && !f.archived) || f.scope.is_some_and(|s| !s.contains(&e.proj)) {
            continue;
        }
        if let Some(s) = score_with(&fs, &e.hay) {
            hits.push((s, false, e.at, e.target));
        }
    }
    let total = hits.len();
    for h in &mut hits {
        h.1 = (f.needs)(h.3);
    }
    let key =
        |h: &(i32, bool, i64, Target)| (std::cmp::Reverse(h.0), !h.1, std::cmp::Reverse(h.2), h.3);
    if hits.len() > SHOWN {
        hits.select_nth_unstable_by_key(SHOWN - 1, key);
        hits.truncate(SHOWN);
    }
    hits.sort_unstable_by_key(key);
    (hits.into_iter().map(|h| h.3).collect(), total)
}

/// The selection and folds held when the bar opened (Esc puts them back).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub focus: Lane,
    pub proj: Option<ProjectId>,
    pub act: Option<ASel>,
    pub folded: BTreeSet<ProjectId>,
    pub folded_groups: BTreeSet<ProjectId>,
    pub folded_acts: BTreeSet<ActivityId>,
}

/// The open find bar.
#[derive(Debug, Default)]
pub struct State {
    pub text: String,
    /// Only the selected project and its sub-projects (Tab).
    pub this_project: bool,
    /// Archived projects too (Alt+A).
    pub archived: bool,
    pub sel: usize,
    pub hits: Vec<Target>,
    pub total: usize,
    pub saved: Saved,
    /// Activities that needed the user when the bar opened.
    pub needs: BTreeSet<ActivityId>,
    pub list: Rc<crate::ui::vlist::ListState>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open,
    Type(char),
    Back,
    Paste(String),
    Move(i32),
    /// Tab: all projects / this project.
    Scope,
    /// Alt+A: archived projects in or out.
    Archived,
    /// Enter on the selected hit, or a click on hit `i`.
    Go(Option<usize>),
    Esc,
    /// `g`: the next row that needs the user, across all projects.
    Next,
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(LMsg::Find(m))
}

fn needs_set(app: &App) -> BTreeSet<ActivityId> {
    (app.home.snap.acts.iter())
        .filter(|a| a.kind.spec().can_need)
        .filter(|a| super::status::needs(app, a))
        .map(|a| a.id)
        .collect()
}

/// The selected project and its sub-projects.
fn subtree(app: &App) -> BTreeSet<ProjectId> {
    let Some(p) = super::project(app) else {
        return BTreeSet::new();
    };
    if p == LOOSE {
        return [LOOSE].into();
    }
    let parents: Vec<_> = (app.home.snap.projects.iter())
        .map(|x| (x.id, x.parent_id))
        .collect();
    neil_core::project::subtree(&parents, p)
        .into_iter()
        .collect()
}

/// Scans again for the current text (one pass over the index; no I/O).
fn rescan(app: &mut App) {
    let Some(st) = app.lanes.find.as_ref() else {
        return;
    };
    let w = words(&st.text);
    let scope = st.this_project.then(|| subtree(app));
    let needs = |t: Target| match t {
        Target::Act(a) => st.needs.contains(&a),
        _ => false,
    };
    let refs = ref_entries(app);
    let f = Filter {
        scope: scope.as_ref(),
        archived: st.archived,
        needs: &needs,
    };
    let (hits, total) = scan(app.home.snap.find.rows.iter().chain(refs.iter()), &w, &f);
    let st = app.lanes.find.as_mut().expect("open");
    st.hits = hits;
    st.total = total;
    st.sel = 0;
    st.list.follow();
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open => {
            let l = &app.lanes;
            let saved = Saved {
                focus: l.focus,
                proj: l.proj,
                act: l.act,
                folded: l.folded.clone(),
                folded_groups: l.folded_groups.clone(),
                folded_acts: l.folded_acts.clone(),
            };
            app.lanes.mode = super::Mode::Normal;
            app.lanes.find = Some(State {
                saved,
                needs: needs_set(app),
                ..State::default()
            });
            // The hits are the Activities lane while the bar is open.
            super::focus(app, Lane::Activities, fx);
        }
        Msg::Next => next(app, fx),
        m => {
            let Some(st) = app.lanes.find.as_mut() else {
                return;
            };
            match m {
                Msg::Type(c) => {
                    if st.text.chars().count() < MAX {
                        st.text.push(c);
                    }
                    rescan(app);
                }
                Msg::Back => {
                    st.text.pop();
                    rescan(app);
                }
                Msg::Paste(t) => {
                    let room = MAX.saturating_sub(st.text.chars().count());
                    let t: String = (t.chars())
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect();
                    st.text.extend(t.chars().take(room));
                    rescan(app);
                }
                Msg::Move(d) => {
                    let n = st.hits.len();
                    if n > 0 {
                        st.sel = (st.sel as i64 + i64::from(d)).clamp(0, n as i64 - 1) as usize;
                        st.list.follow();
                    }
                }
                Msg::Scope => {
                    st.this_project = !st.this_project;
                    rescan(app);
                }
                Msg::Archived => {
                    st.archived = !st.archived;
                    rescan(app);
                }
                Msg::Esc if !st.text.is_empty() => {
                    st.text.clear();
                    rescan(app);
                }
                Msg::Esc => {
                    let s = app.lanes.find.take().expect("open").saved;
                    let l = &mut app.lanes;
                    (l.proj, l.act) = (s.proj, s.act);
                    (l.folded, l.folded_groups, l.folded_acts) =
                        (s.folded, s.folded_groups, s.folded_acts);
                    super::focus(app, s.focus, fx);
                }
                Msg::Go(i) => {
                    let i = i.unwrap_or(st.sel);
                    let Some(t) = st.hits.get(i).copied() else {
                        return;
                    };
                    let archived = match t {
                        Target::Project(p) => (app.home.snap.find.rows.iter())
                            .any(|e| e.target == t && e.archived && e.proj == p),
                        _ => false,
                    };
                    if archived {
                        app.lanes.status =
                            "That project is archived: it is not in the lanes".into();
                        return;
                    }
                    app.lanes.find = None;
                    jump(app, t, fx);
                }
                Msg::Open | Msg::Next => {}
            }
        }
    }
}

/// Unfolds the ancestors of project `p` in Projects.
fn unfold_project(app: &mut App, p: ProjectId) {
    let mut up = Some(p);
    let mut guard = 0;
    while let Some(q) = up {
        up = (app.home.snap.projects.iter())
            .find(|x| x.id == q)
            .and_then(|x| x.parent_id);
        if let Some(u) = up {
            app.lanes.folded.remove(&u);
        }
        guard += 1;
        if guard > 64 {
            break;
        }
    }
}

/// Selects `t`: its project in Projects (parents unfolded), then the row in Activities
/// (parent activities unfolded).
pub fn jump(app: &mut App, t: Target, fx: &mut Fx) {
    let a = match t {
        Target::Project(p) => {
            unfold_project(app, p);
            app.lanes.proj = Some(p);
            app.lanes.act = None;
            app.lanes.plist.follow();
            super::want_refs(app);
            super::focus(app, Lane::Projects, fx);
            return;
        }
        Target::Act(a) | Target::Branch(a, _) | Target::Pr(a, ..) => a,
    };
    let snap = app.home.snap.clone();
    let Some(x) = snap.acts.iter().find(|x| x.id == a) else {
        app.lanes.status = "Gone".into();
        return;
    };
    let proj = match snap.find.rows.iter().find(|e| e.target == Target::Act(a)) {
        Some(e) => e.proj,
        None => x.project_id.unwrap_or(LOOSE),
    };
    unfold_project(app, proj);
    // The parent activities (and the activity itself for a branch or PR row) open.
    let mut up = if matches!(t, Target::Act(_)) {
        x.parent_id
    } else {
        Some(a)
    };
    let mut guard = 0;
    while let Some(q) = up {
        app.lanes.folded_acts.remove(&q);
        up = snap
            .acts
            .iter()
            .find(|y| y.id == q)
            .and_then(|y| y.parent_id);
        guard += 1;
        if guard > 64 {
            break;
        }
    }
    // A member of a closed title group: the group opens.
    super::catchup::reveal(app, proj, a);
    app.lanes.proj = Some(proj);
    app.lanes.act = Some(match t {
        Target::Branch(a, b) => ASel::Branch(a, b),
        Target::Pr(a, b, p) => ASel::Pr(a, b, p),
        _ => ASel::Act(a),
    });
    app.lanes.plist.follow();
    app.lanes.alist.follow();
    super::want_refs(app);
    super::focus(app, Lane::Activities, fx);
    super::status::mark_seen(app);
    super::status::refresh(app);
}

/// The rows that need the user, in screen order across all projects: (project, activity).
pub fn needs_order(app: &App) -> Vec<(ProjectId, ActivityId)> {
    let snap = &app.home.snap;
    let none = BTreeSet::new();
    let mut out = Vec::new();
    for p in rows::projects(snap, &none) {
        let acts = rows::activities(
            snap,
            p.id,
            &none,
            &none,
            &BTreeSet::new(),
            &|x| super::status::needs(app, x),
            &Default::default(),
        );
        for r in acts {
            if let rows::ARow::Act { idx, id, .. } = r {
                let x = &snap.acts[idx];
                // Sub-project groups list their own again: count each under its own project.
                let own = p.id == LOOSE || x.project_id == Some(p.id);
                if own && super::status::needs(app, x) {
                    out.push((p.id, id));
                }
            }
        }
    }
    out
}

/// `g`: the next row that needs the user after the selection, across all projects (wraps).
fn next(app: &mut App, fx: &mut Fx) {
    let order = needs_order(app);
    if order.is_empty() {
        app.lanes.status = "Nothing needs you".into();
        return;
    }
    let cur_p = super::project(app);
    let cur_a = super::selected(app).and_then(ASel::act);
    let pos = |p| {
        rows::projects(&app.home.snap, &BTreeSet::new())
            .iter()
            .position(|r| Some(r.id) == p)
    };
    let here = order
        .iter()
        .position(|(p, a)| Some(*p) == cur_p && Some(*a) == cur_a);
    let i = match here {
        Some(i) => (i + 1) % order.len(),
        None => {
            let me = pos(cur_p);
            (order.iter())
                .position(|(p, _)| pos(Some(*p)) >= me && Some(*p) != cur_p)
                .or_else(|| order.iter().position(|(p, _)| Some(*p) == cur_p))
                .unwrap_or(0)
        }
    };
    let (_, a) = order[i];
    jump(app, Target::Act(a), fx);
}

/// Keys while the bar is open: printable keys type (`/` too), Backspace deletes, ↑↓ move,
/// Enter jumps, Tab switches scope, Alt+A archived, Esc clears then closes. Other chords
/// (Ctrl+K, Ctrl+Q) go on to the shell.
pub fn key(_app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let ctrl = k
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
    if alt && !ctrl && matches!(k.code, KeyCode::Char('a' | 'A')) {
        return Some(Some(wrap(Msg::Archived)));
    }
    if alt || ctrl {
        return None;
    }
    let m = match k.code {
        KeyCode::Char(c) => Msg::Type(c),
        KeyCode::Backspace => Msg::Back,
        KeyCode::Up => Msg::Move(-1),
        KeyCode::Down => Msg::Move(1),
        KeyCode::PageUp => Msg::Move(-10),
        KeyCode::PageDown => Msg::Move(10),
        KeyCode::Enter => Msg::Go(None),
        KeyCode::Tab | KeyCode::BackTab => Msg::Scope,
        KeyCode::Esc => Msg::Esc,
        KeyCode::F(_) => return None,
        _ => return Some(None),
    };
    Some(Some(wrap(m)))
}

/// The path of project `p` (`Parent › Child`).
fn path(app: &App, p: ProjectId) -> String {
    if p == LOOSE {
        return rows::LOOSE_LABEL.into();
    }
    let snap = &app.home.snap;
    let mut names = vec![];
    let mut up = Some(p);
    while let Some(q) = up {
        let Some(x) = snap.projects.iter().find(|x| x.id == q) else {
            break;
        };
        names.push(x.name.as_str());
        up = x.parent_id;
        if names.len() > 16 {
            break;
        }
    }
    // Narrow: only the project itself.
    if app.cols < WIDE {
        names.truncate(1);
    }
    names.reverse();
    names.join(" › ")
}

/// The field a hit matched, in words (`branch`, `PR #41`, `repo`…): the field holding the
/// most words, the first of equals.
fn field(e: &Entry, words: &[String]) -> String {
    let parts: Vec<&str> = e.hay.split(SEP).collect();
    let best = (0..parts.len())
        .max_by_key(|&i| {
            let n = words
                .iter()
                .filter(|w| parts[i].contains(w.as_str()))
                .count();
            (n, std::cmp::Reverse(i))
        })
        .unwrap_or(0);
    let name = e.fields.get(best).copied().unwrap_or("");
    if name == "PR" {
        let n = parts[best].rsplit('#').next().unwrap_or("");
        return format!("PR #{n}");
    }
    name.to_string()
}

/// One shown hit: label, lead mark, status.
struct Line {
    label: String,
    lead: (&'static str, Role),
    badge: Badge,
}

fn line(app: &App, t: Target, words: &[String], refs: &[Entry]) -> Line {
    let snap = &app.home.snap;
    let e = (snap.find.rows.iter().chain(refs.iter())).find(|e| e.target == t);
    let what = e.map(|e| field(e, words)).unwrap_or_default();
    let arch = if e.is_some_and(|e| e.archived) {
        " · archived"
    } else {
        ""
    };
    let wide = app.cols >= WIDE;
    // (what it is, where it is): the project path; for a branch or PR its session too.
    let (name, lead, badge, place) = match t {
        Target::Project(p) => (path(app, p), ("▣", Role::Muted), Badge::default(), None),
        Target::Act(a) => match snap.acts.iter().find(|x| x.id == a) {
            Some(x) => (
                x.title.clone(),
                rows::mark(x.kind),
                super::status::badge(app, x),
                e.map(|e| path(app, e.proj)),
            ),
            None => ("?".into(), ("?", Role::Muted), Badge::default(), None),
        },
        Target::Branch(..) | Target::Pr(..) => {
            let sel = match t {
                Target::Branch(a, b) => ASel::Branch(a, b),
                Target::Pr(a, b, p) => ASel::Pr(a, b, p),
                _ => unreachable!(),
            };
            let session = (sel.act())
                .and_then(|a| snap.acts.iter().find(|x| x.id == a))
                .map_or(String::new(), |x| x.title.clone());
            let place = match e {
                Some(e) if wide => format!("{} › {session}", path(app, e.proj)),
                _ => session,
            };
            match rows::ref_of(&app.lanes.refs, sel) {
                Some((b, None)) => (
                    b.name.clone(),
                    ("⎇", Role::Muted),
                    Badge::default(),
                    Some(place),
                ),
                Some((_, Some(p))) => (
                    format!("#{} {}", p.pr.number, p.pr.title),
                    ("#", rows::pr_role(&p.state)),
                    Badge::default(),
                    Some(place),
                ),
                None => ("?".into(), ("?", Role::Muted), Badge::default(), None),
            }
        }
    };
    // The field in words, unless it is the name everyone reads first (or says itself).
    let what = match what.as_str() {
        "" | "title" | "name" | "branch" => String::new(),
        w if w.starts_with("PR") && matches!(t, Target::Pr(..)) => String::new(),
        w => format!(" · {w}"),
    };
    // Wide: `place › name`; narrow: the name first, the place after (cut first).
    let label = match place {
        Some(p) if wide => format!("{p} › {name}{what}{arch}"),
        Some(p) => format!("{name}{what}{arch} · {p}"),
        None => format!("{name}{what}{arch}"),
    };
    Line { label, lead, badge }
}

struct FData(Vec<Line>);

impl TreeData for FData {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn row(&self, i: usize) -> Row<'_> {
        let l = &self.0[i];
        let mut x = Row::new(&l.label);
        x.fold = Fold::None;
        x.lead = Some(l.lead);
        x.cells = &l.badge.cells;
        if l.badge.needs {
            x.tone = Some(Role::Warning);
            x.head = true;
        }
        x
    }
}

fn muted(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("text-muted wrap shrink-0").into()
}

/// The Activities lane while the bar is open: the hits (`None`: the bar is closed).
pub fn results(app: &App) -> Option<Vec<Node<Root>>> {
    let st = app.lanes.find.as_ref()?;
    let w = words(&st.text);
    if w.is_empty() {
        return Some(vec![
            muted("Type to find a project, activity, branch or PR in every project."),
            muted("Words match in any order; #41 or 41 finds a PR."),
        ]);
    }
    if st.hits.is_empty() {
        let mut v = vec![muted("No match.")];
        if st.this_project {
            v.push(muted("Tab looks in all projects."));
        }
        return Some(v);
    }
    let refs = ref_entries(app);
    let lines: Vec<Line> = st.hits.iter().map(|t| line(app, *t, &w, &refs)).collect();
    let act: Rc<dyn Fn(Act) -> Option<Root>> = Rc::new(|a| match a {
        Act::Move(i) | Act::Activate(i) => Some(wrap(Msg::Go(Some(i)))),
        Act::Fold(..) => None,
    });
    let mut v = vec![
        Node::leaf(
            "grow",
            Tree::new(ID, Rc::new(FData(lines)), st.sel, st.list.clone(), act),
        )
        .id(ID),
    ];
    if st.total > st.hits.len() {
        v.push(muted(format!("{} more", st.total - st.hits.len())));
    }
    Some(v)
}

/// The Activities lane's title while the bar is open.
pub fn title(app: &App) -> Option<String> {
    let st = app.lanes.find.as_ref()?;
    let mark = if app.lanes.focus == Lane::Activities {
        "▶ "
    } else {
        ""
    };
    Some(match st.total {
        0 => format!("{mark}Find"),
        n => format!("{mark}Find ({n})"),
    })
}

/// The bar under the lanes (`None`: closed).
pub fn bar(app: &App) -> Option<Node<Root>> {
    let st = app.lanes.find.as_ref()?;
    let scope = if st.this_project {
        "this project"
    } else {
        "all projects"
    };
    let arch = if st.archived { " + archived" } else { "" };
    Some(
        text(format!(" / {}▏  ({scope}{arch})", st.text))
            .class("h-1 shrink-0 truncate text-accent")
            .into(),
    )
}

/// A click on hit `i` jumps there; the wheel scrolls the list.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Root> {
    use crate::rt::MouseAct;
    let st = app.lanes.find.as_ref()?;
    match (&ev.act, ev.target.as_ref()?.item) {
        (MouseAct::Click { .. }, Some(i)) => Some(wrap(Msg::Go(Some(i)))),
        (MouseAct::Wheel(n), _) => {
            st.list.scroll(i32::from(*n) * 3);
            None
        }
        _ => None,
    }
}

/// The total of rows that need the user, for the Projects title.
pub fn needs_total(app: &App) -> usize {
    (app.home.snap.acts.iter())
        .filter(|a| a.project_id.is_some() || app.home.snap.loose.contains(&a.id))
        .filter(|a| super::status::needs(app, a))
        .count()
}
