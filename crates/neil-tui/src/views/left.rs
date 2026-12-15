//! The Left column (plan 1.3): the board's groups (repos and the person's own groups) with
//! their sessions under them, as a collapsible tree. Counts, a red needs-me mark, the light
//! of each session and a star on pinned ones. Folding a group or a session with children,
//! by key or click; a click on a session row puts it on the stage.
//!
//! What it reads: `app.host.st.all` (the board the stage reducer holds) and the fold state of
//! the reducer (`ui.collapsed`, `ui.folded`). The rows are flattened once per board read
//! (when `app.fleet` is replaced), never per frame (H4); a frame only paints the window.
//!
//! Folding is the column's own state ([`Local`]): the stage reducer has no message that
//! folds a group from a pointer or from this column's keys, and the root message is frozen,
//! so a fold is kept here as a set of keys toggled against the reducer's own fold state.
//! When the reducer gets a message for it, [`fold_msg`] is the one place that changes.
//!
//! Without a board (the demo fleet of the shell tests) the column lists `app.fleet.groups`
//! as a flat list.

use crate::app::Fleet;
use crate::ui::tree::{Act, Fold, Row, Tree, TreeData};
use crate::ui::vlist::ListState;
use crate::ui::{Node, Role, col, heading, modal};
use crate::views::home::{self, Page, store::Snapshot};
use crate::views::stage::drive::{Clock, In};
use crate::{App, Msg, rt::RtMsg, views::stage};
use neil_core::{Light, SessionId};
use neil_ui::stage::Click;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Weak as ArcWeak;

/// The focus and hit id of the group tree.
pub const ID: &str = "left";

// ---------------------------------------------------------------------------- the model

enum Kind {
    Group {
        key: String,
        title: String,
        own: bool,
        sessions: usize,
        needs: usize,
    },
    Session {
        id: SessionId,
        title: String,
        light: Light,
        pinned: bool,
        silenced: bool,
    },
    /// The Projects heading, a project or Unsorted (plan 6.8). `open`: the page a click or
    /// `Enter` opens; `head`: the heading that folds.
    Proj {
        key: String,
        title: String,
        n: usize,
        open: Option<Page>,
        head: bool,
        /// Activities that need the person ([`home::projects::needs`]).
        needs: usize,
    },
    /// A declared Claude Code project (`[[project]]`): its sessions, whatever group they
    /// would be in. Folds like a group; the palette opens its page.
    Claude {
        key: String,
        title: String,
        sessions: usize,
        needs: usize,
    },
    /// Sessions of one group whose titles share their first words (3 or more, S2): a fold
    /// row `fix flaky test in … (4)` over its members, which show only their own rest.
    Title { key: String, label: String },
}

struct Entry {
    depth: u8,
    kind: Kind,
    /// Index after its last descendant.
    end: u32,
    has_kids: bool,
}

/// All rows of the board in tree order, folds not applied.
struct Model {
    entries: Vec<Entry>,
    /// A flat list of groups from `Fleet` (no board yet): no fold column.
    flat: bool,
    /// Rows before the groups (the Projects section).
    lead: usize,
}

/// The Projects section from the Home snapshot: nothing until there is a project or an
/// Unsorted activity (so a column without Home is as it was).
fn projects(app: &App) -> Vec<Entry> {
    let s = &app.home.snap;
    let un = s.unsorted().count();
    if s.projects.is_empty() && un == 0 {
        return vec![];
    }
    let e = |depth, kind| Entry {
        depth,
        kind,
        end: 0,
        has_kids: false,
    };
    let nm = &app.host.st.all.needs_me;
    use home::projects::Scope as S;
    let p = |key: &str, title: &str, n, open, head, sc| Kind::Proj {
        key: key.into(),
        title: title.into(),
        n,
        open,
        head,
        needs: home::projects::needs(s, nm, sc),
    };
    let mut v = vec![e(
        0,
        p(
            "\0projects",
            "Projects",
            s.projects.len(),
            Some(Page::Projects),
            true,
            S::Filed,
        ),
    )];
    for x in &s.projects {
        let k = p(
            &format!("\0p{}", x.id),
            &x.name,
            s.in_project(x.id).count(),
            Some(Page::Project(x.id)),
            false,
            S::Project(x.id),
        );
        v.push(e(1, k));
    }
    if un > 0 {
        v.push(e(
            1,
            p(
                "\0unsorted",
                "Unsorted",
                un,
                Some(Page::Projects),
                false,
                S::Unsorted,
            ),
        ));
    }
    v[0].end = v.len() as u32;
    v[0].has_kids = v.len() > 1;
    v
}

fn light_mark(l: Light) -> (&'static str, Role) {
    match l {
        Light::Red => ("●", Role::Danger),
        Light::Green => ("▶", Role::Success),
        Light::Pending => ("◌", Role::Info),
        _ => ("○", Role::Muted),
    }
}

impl Model {
    fn build(app: &App) -> Self {
        let board = &app.host.st.all;
        let mut head = projects(app);
        let lead = head.len();
        if board.groups.is_empty() {
            let mut m = Self::flat(&app.fleet);
            m.lead = lead;
            for e in &mut m.entries {
                e.end += lead as u32;
            }
            head.append(&mut m.entries);
            m.entries = head;
            return m;
        }
        let mut entries = head;
        let cfg = &app.host.cfg;
        let filter = app.host.st.project_filter.as_deref();
        let split = split_projects(cfg, &board.groups, filter);
        let groups: &[neil_board::GroupNode] = split.as_ref().map_or(&board.groups, |s| &s.rest);
        entries.reserve(groups.iter().map(|g| 1 + g.stats.sessions).sum());
        // The declared Claude Code projects first: their sessions, whatever group they were in.
        for (name, roots) in split.iter().flat_map(|s| &s.projects) {
            let at = entries.len();
            let stats = neil_board::board::GroupStats::of(roots);
            entries.push(Entry {
                depth: 0,
                kind: Kind::Claude {
                    key: format!("\0cp:{name}"),
                    title: name.clone(),
                    sessions: stats.sessions,
                    needs: stats.needs,
                },
                end: 0,
                has_kids: true,
            });
            titled_roots(
                &format!("cp:{name}"),
                roots,
                &mut entries,
                &mut |r, d, out| push_node(r, d, out),
            );
            entries[at].end = entries.len() as u32;
        }
        for g in groups {
            let at = entries.len();
            entries.push(Entry {
                depth: 0,
                kind: Kind::Group {
                    key: g.key.clone(),
                    title: g.title.clone(),
                    own: g.user.is_some(),
                    sessions: g.stats.sessions,
                    needs: g.stats.needs,
                },
                end: 0,
                has_kids: !g.roots.is_empty(),
            });
            titled_roots(&g.key, &g.roots, &mut entries, &mut |r, depth, out| {
                push_node(r, depth, out)
            });
            entries[at].end = entries.len() as u32;
        }
        Self {
            entries,
            flat: false,
            lead,
        }
    }

    fn flat(f: &Fleet) -> Self {
        let entries = (f.groups.iter())
            .enumerate()
            .map(|(i, g)| Entry {
                depth: 0,
                kind: Kind::Group {
                    key: g.title.clone(),
                    title: g.title.clone(),
                    own: false,
                    sessions: g.sessions,
                    needs: g.needs,
                },
                end: i as u32 + 1,
                has_kids: false,
            })
            .collect();
        Self {
            entries,
            flat: true,
            lead: 0,
        }
    }
}

/// The board's groups with the declared Claude Code projects taken out of them.
struct Split {
    /// Per project with sessions, in config order: its root sessions.
    projects: Vec<(String, Vec<neil_board::TreeNode>)>,
    /// The groups without those sessions (and without the other projects' under a filter).
    rest: Vec<neil_board::GroupNode>,
}

/// Which sessions group under which declared project (`TreeNode::project`, set by the board
/// from the session's repository or folder), and the project filter. `None`: no project is
/// declared and no filter is on, so the board's groups are shown as they are (no copy). A
/// session of an own group (one you made) stays there; the filter still applies to it.
/// With a filter only that project's sessions remain, and the groups left empty go.
fn split_projects(
    cfg: &neil_core::config::Config,
    groups: &[neil_board::GroupNode],
    filter: Option<&str>,
) -> Option<Split> {
    if cfg.project.is_empty() && filter.is_none() {
        return None;
    }
    let keep = |n: &neil_board::TreeNode| match filter {
        Some(f) => n
            .project
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(f)),
        None => true,
    };
    let mut by: Vec<(String, Vec<neil_board::TreeNode>)> = neil_core::claude_projects::all(cfg)
        .map(|p| (p.name.clone(), vec![]))
        .collect();
    let mut rest = Vec::with_capacity(groups.len());
    for g in groups {
        let mut g = g.clone();
        g.roots.retain(|r| keep(r));
        if g.user.is_none() {
            let mut stay = Vec::with_capacity(g.roots.len());
            for r in std::mem::take(&mut g.roots) {
                match r
                    .project
                    .as_deref()
                    .and_then(|p| by.iter_mut().find(|(n, _)| n == p))
                {
                    Some((_, v)) => v.push(r),
                    None => stay.push(r),
                }
            }
            g.roots = stay;
        }
        if g.roots.is_empty() && (filter.is_some() || g.user.is_none()) {
            continue;
        }
        g.stats = neil_board::board::GroupStats::of(&g.roots);
        rest.push(g);
    }
    by.retain(|(_, v)| !v.is_empty());
    Some(Split { projects: by, rest })
}

/// The roots of one group in order; sessions without children whose titles share their first
/// words fold under one [`Kind::Title`] row at the place of the first of them, and show only
/// their own rest. `node` pushes one root (and its subtree) at a depth.
fn titled_roots(
    group: &str,
    roots: &[neil_board::TreeNode],
    out: &mut Vec<Entry>,
    node: &mut dyn FnMut(&neil_board::TreeNode, u8, &mut Vec<Entry>),
) {
    use neil_ui::title_group as tg;
    let flat: Vec<usize> = (0..roots.len())
        .filter(|&i| roots[i].children.is_empty())
        .collect();
    let titles: Vec<&str> = flat.iter().map(|&i| roots[i].title.as_str()).collect();
    let groups = tg::group(&titles);
    // Root index -> (group, is first member).
    let mut of: Vec<Option<(usize, bool)>> = vec![None; roots.len()];
    for (g, x) in groups.iter().enumerate() {
        for (j, &m) in x.members.iter().enumerate() {
            of[flat[m]] = Some((g, j == 0));
        }
    }
    for (i, r) in roots.iter().enumerate() {
        match of[i] {
            None => node(r, 1, out),
            Some((_, false)) => {}
            Some((g, true)) => {
                let x = &groups[g];
                let at = out.len();
                out.push(Entry {
                    depth: 1,
                    kind: Kind::Title {
                        key: format!("title:{group}:{:016x}", x.key),
                        label: tg::label(&r.title, x.words, x.members.len()),
                    },
                    end: 0,
                    has_kids: true,
                });
                for &m in &x.members {
                    let from = out.len();
                    node(&roots[flat[m]], 2, out);
                    if let Some(Entry {
                        kind: Kind::Session { title, .. },
                        ..
                    }) = out.get_mut(from)
                    {
                        *title = tg::rest(title, x.words).to_string();
                    }
                }
                out[at].end = out.len() as u32;
            }
        }
    }
}

/// One session (and its subtree) as entries at `depth`.
fn push_node(n: &neil_board::TreeNode, depth: u8, out: &mut Vec<Entry>) {
    let at = out.len();
    out.push(Entry {
        depth,
        kind: Kind::Session {
            id: n.id.clone(),
            title: n.title.clone(),
            light: n.own_light,
            pinned: n.pinned,
            silenced: n.silenced,
        },
        end: 0,
        has_kids: !n.children.is_empty(),
    });
    for c in &n.children {
        push_node(c, depth.saturating_add(1), out);
    }
    out[at].end = out.len() as u32;
}

/// The key a fold is kept under: a group's key, `s:<id>` for a session.
fn fold_key(e: &Entry) -> String {
    match &e.kind {
        Kind::Group { key, .. } => key.clone(),
        Kind::Session { id, .. } => format!("s:{}", id.as_str()),
        Kind::Proj { key, .. } => key.clone(),
        Kind::Claude { key, .. } => key.clone(),
        Kind::Title { key, .. } => key.clone(),
    }
}

/// Which row the cursor is on: by identity, so it survives folds and board reads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cursor {
    Group(String),
    Session(SessionId),
}

fn ident(e: &Entry) -> Cursor {
    match &e.kind {
        Kind::Group { key, .. } => Cursor::Group(key.clone()),
        Kind::Session { id, .. } => Cursor::Session(id.clone()),
        Kind::Proj { key, .. } => Cursor::Group(key.clone()),
        Kind::Claude { key, .. } => Cursor::Group(key.clone()),
        Kind::Title { key, .. } => Cursor::Group(key.clone()),
    }
}

/// One visible row: an index into the model and its fold state.
#[derive(Clone, Copy)]
struct Vis {
    entry: u32,
    fold: Fold,
}

/// The fold state the visible rows were made from.
#[derive(PartialEq, Eq)]
struct Sig {
    collapsed: BTreeSet<String>,
    folded: BTreeSet<SessionId>,
    toggled: BTreeSet<String>,
    titles: BTreeSet<u64>,
}

struct Cache {
    /// The project filter the model was made with.
    filter: Option<String>,
    fleet: ArcWeak<Fleet>,
    snap: ArcWeak<Snapshot>,
    model: Rc<Model>,
    /// What `vis` was made from; `None` until the first frame.
    sig: Option<Sig>,
    vis: Rc<Vec<Vis>>,
}

/// The column's state (`App::left_local`): view state the reducer does not hold.
#[derive(Default)]
pub struct Local {
    cursor: RefCell<Option<Cursor>>,
    /// Keys whose fold is the opposite of the reducer's.
    toggled: RefCell<BTreeSet<String>>,
    /// Folded title groups, by [`neil_ui::title_group::key_hash`] of their key: kept across
    /// runs (`ui-left.toml` in the prefs dir, read and written on a job).
    titles: RefCell<BTreeSet<u64>>,
    cache: RefCell<Option<Cache>>,
}

thread_local! {
    /// Models built on this thread (a test reads it: one per board read, not per frame).
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The state of this app's column.
fn local(app: &App) -> Rc<Local> {
    app.left_local.clone()
}

/// The kept folded title groups (what the job writes).
pub fn folded_titles(app: &App) -> BTreeSet<u64> {
    app.left_local.titles.borrow().clone()
}

/// The folded title groups read at start (the cache is rebuilt on the next frame).
pub fn set_folded_titles(app: &App, set: BTreeSet<u64>) {
    *app.left_local.titles.borrow_mut() = set;
}

fn closed(e: &Entry, app: &App, toggled: &BTreeSet<String>, titles: &BTreeSet<u64>) -> bool {
    if let Kind::Title { key, .. } = &e.kind {
        // Open until the person folds it; the fold is kept.
        return titles.contains(&neil_ui::title_group::key_hash(key));
    }
    closed_by(e, &app.host.st.collapsed, &app.host.st.folded, toggled)
}

fn closed_by(
    e: &Entry,
    collapsed: &BTreeSet<String>,
    folded: &BTreeSet<SessionId>,
    toggled: &BTreeSet<String>,
) -> bool {
    let (base, key) = match &e.kind {
        Kind::Group { key, .. } => (collapsed.contains(key), key.clone()),
        Kind::Session { id, .. } => (folded.contains(id), fold_key(e)),
        Kind::Proj { key, .. } => (false, key.clone()),
        Kind::Claude { key, .. } => (false, key.clone()),
        Kind::Title { key, .. } => (false, key.clone()),
    };
    base != toggled.contains(&key)
}

/// Everything the column needs for this frame, from the cache (rebuilt when the board read
/// or a fold changed).
struct Ctx {
    local: Rc<Local>,
    model: Rc<Model>,
    vis: Rc<Vec<Vis>>,
    scroll: Rc<ListState>,
    clock: Clock,
    /// The group selected in the stage, for the flat list.
    group_sel: usize,
    selected: Option<SessionId>,
}

fn ctx(app: &App) -> Ctx {
    let local = local(app);
    let now = std::sync::Arc::downgrade(&app.fleet);
    let snap = std::sync::Arc::downgrade(&app.home.snap);
    let toggled = local.toggled.borrow().clone();
    let titles = local.titles.borrow().clone();
    let mut cache = local.cache.borrow_mut();
    let fresh = match cache.as_ref() {
        Some(c) => {
            c.fleet.ptr_eq(&now) && c.snap.ptr_eq(&snap) && c.filter == app.host.st.project_filter
        }
        None => false,
    };
    if !fresh {
        *cache = Some(Cache {
            filter: app.host.st.project_filter.clone(),
            fleet: now,
            snap,
            model: {
                BUILDS.with(|b| b.set(b.get() + 1));
                Rc::new(Model::build(app))
            },
            sig: None,
            vis: Rc::new(Vec::new()),
        });
    }
    let c = cache.as_mut().expect("cache");
    let same = c.sig.as_ref().is_some_and(|s| {
        s.collapsed == app.host.st.collapsed
            && s.folded == app.host.st.folded
            && s.toggled == toggled
            && s.titles == titles
    });
    if !same {
        c.vis = Rc::new(visible(&c.model, app, &toggled, &titles));
        c.sig = Some(Sig {
            collapsed: app.host.st.collapsed.clone(),
            folded: app.host.st.folded.clone(),
            toggled,
            titles,
        });
    }
    Ctx {
        local: local.clone(),
        model: c.model.clone(),
        vis: c.vis.clone(),
        scroll: app.groups.clone(),
        clock: app.clock.clone(),
        group_sel: app.group_sel + c.model.lead,
        selected: app.host.st.selected.clone(),
    }
}

fn visible(m: &Model, app: &App, toggled: &BTreeSet<String>, titles: &BTreeSet<u64>) -> Vec<Vis> {
    let mut out = Vec::with_capacity(m.entries.len());
    let mut i = 0;
    while i < m.entries.len() {
        let e = &m.entries[i];
        let fold = if m.flat || !e.has_kids {
            if m.flat { Fold::None } else { Fold::Leaf }
        } else if closed(e, app, toggled, titles) {
            Fold::Closed
        } else {
            Fold::Open
        };
        out.push(Vis {
            entry: i as u32,
            fold,
        });
        i = if fold == Fold::Closed {
            e.end as usize
        } else {
            i + 1
        };
    }
    out
}

impl Ctx {
    fn entry(&self, i: usize) -> Option<&Entry> {
        self.vis
            .get(i)
            .map(|v| &self.model.entries[v.entry as usize])
    }

    /// The highlighted row: the cursor, else the session on the stage, else the first.
    fn selected(&self) -> usize {
        if self.model.flat {
            return self.group_sel;
        }
        let at = |c: &Cursor| {
            self.vis
                .iter()
                .position(|v| ident(&self.model.entries[v.entry as usize]) == *c)
        };
        let cur = self.local.cursor.borrow().clone();
        cur.as_ref()
            .and_then(at)
            .or_else(|| {
                self.selected
                    .clone()
                    .and_then(|id| at(&Cursor::Session(id)))
            })
            .unwrap_or(0)
    }
}

impl TreeData for Ctx {
    fn len(&self) -> usize {
        self.vis.len()
    }
    fn row(&self, i: usize) -> Row<'_> {
        let v = self.vis[i];
        let e = &self.model.entries[v.entry as usize];
        let mut r = match &e.kind {
            Kind::Proj {
                title,
                n,
                head,
                key,
                needs,
                ..
            } => {
                let mut r = Row::new(title);
                r.head = *head;
                r.count = Some(*n);
                r.alert = *needs;
                r.lead = match (*head, key.as_str()) {
                    (true, _) => None,
                    (_, "\0unsorted") => Some(("○", Role::Muted)),
                    _ => Some(("◆", Role::Accent)),
                };
                r
            }
            Kind::Group {
                title,
                own,
                sessions,
                needs,
                ..
            } => {
                let mut r = Row::new(title);
                r.head = true;
                r.count = Some(*sessions);
                r.alert = *needs;
                if *own {
                    r.lead = Some(("◆", Role::Accent));
                }
                r
            }
            Kind::Claude {
                title,
                sessions,
                needs,
                ..
            } => {
                let mut r = Row::new(title);
                r.head = true;
                r.count = Some(*sessions);
                r.alert = *needs;
                r.lead = Some(("◈", Role::Info));
                r
            }
            Kind::Title { label, .. } => {
                let mut r = Row::new(label);
                r.tone = Some(Role::Muted);
                r
            }
            Kind::Session {
                title,
                light,
                pinned,
                silenced,
                ..
            } => {
                let mut r = Row::new(title);
                r.lead = Some(light_mark(*light));
                if *pinned {
                    r.flag = Some(("★", Role::Warning));
                }
                if *silenced {
                    r.tone = Some(Role::Muted);
                }
                r
            }
        };
        r.depth = e.depth;
        r.fold = v.fold;
        r
    }
}

/// How many times the rows were flattened on this thread (tests: once per board read).
#[doc(hidden)]
pub fn model_builds() -> usize {
    BUILDS.with(std::cell::Cell::get)
}

/// The rows the column shows now (folds applied).
#[doc(hidden)]
pub fn visible_len(app: &App) -> usize {
    ctx(app).vis.len()
}

// ---------------------------------------------------------------------------- acts

/// The one message that asks the stage reducer for a repaint; the column's own state is
/// already changed when it is sent.
fn redraw() -> Msg {
    Msg::Stage(stage::Msg::ScrollGroups(0))
}

/// What the reducer is asked when a group folds. Today the reducer has no such message
/// (see the module doc), so only the column's state changes and the loop repaints.
fn fold_msg() -> Msg {
    redraw()
}

fn apply(c: &Ctx, a: Act) -> Option<Msg> {
    match a {
        Act::Move(i) => {
            let e = c.entry(i)?;
            *c.local.cursor.borrow_mut() = Some(ident(e));
            c.scroll.follow();
            Some(redraw())
        }
        Act::Fold(i, open) => {
            let v = *c.vis.get(i)?;
            if !v.fold.foldable() || (v.fold == Fold::Open) == open {
                return None;
            }
            let e = &c.model.entries[v.entry as usize];
            let key = fold_key(e);
            *c.local.cursor.borrow_mut() = Some(ident(e));
            c.scroll.follow();
            if matches!(e.kind, Kind::Title { .. }) {
                let h = neil_ui::title_group::key_hash(&key);
                let mut t = c.local.titles.borrow_mut();
                if !t.remove(&h) {
                    t.insert(h);
                }
                return Some(crate::views::lanes::catchup::left_save());
            }
            let mut t = c.local.toggled.borrow_mut();
            if !t.remove(&key) {
                t.insert(key);
            }
            Some(fold_msg())
        }
        Act::Activate(i) => {
            let v = *c.vis.get(i)?;
            let e = &c.model.entries[v.entry as usize];
            match &e.kind {
                Kind::Session { id, .. } => {
                    *c.local.cursor.borrow_mut() = Some(ident(e));
                    let ev = In::Click(Click::Row(id.clone()));
                    Some(Msg::Stage(stage::Msg::In(ev, (c.clock)())))
                }
                Kind::Proj { head: true, .. } if v.fold.foldable() => {
                    apply(c, Act::Fold(i, v.fold == Fold::Closed))
                }
                Kind::Proj { open, .. } => {
                    *c.local.cursor.borrow_mut() = Some(ident(e));
                    Some(Msg::Home(home::Msg::Open((*open)?)))
                }
                Kind::Title { .. } | Kind::Claude { .. } => {
                    apply(c, Act::Fold(i, v.fold == Fold::Closed))
                }
                Kind::Group { .. } if v.fold.foldable() => {
                    apply(c, Act::Fold(i, v.fold == Fold::Closed))
                }
                Kind::Group { .. } => Some(Msg::Stage(stage::Msg::Group(i - c.model.lead))),
            }
        }
    }
}

// ---------------------------------------------------------------------------- view

fn list(app: &App) -> Node<Msg> {
    let c = Rc::new(ctx(app));
    let sel = c.selected();
    let d = c.clone();
    Node::leaf(
        "grow",
        Tree::new(
            ID,
            c.clone(),
            sel,
            c.scroll.clone(),
            Rc::new(move |a| apply(&d, a)),
        ),
    )
    .id(ID)
}

/// `Groups`, or `Groups · <project>` while the palette's project filter is on.
fn heading_text(app: &App) -> String {
    match app.host.st.project_filter.as_deref() {
        Some(p) => format!("Groups · {p}"),
        None => "Groups".into(),
    }
}

pub fn view(app: &App, width: u16) -> Node<Msg> {
    col(
        &format!("w-{width} border shrink-0"),
        [heading(heading_text(app)), list(app)],
    )
}

/// Compact: the column as an overlay (`0` toggles, `Esc` closes).
pub fn overlay(app: &App) -> Node<Msg> {
    modal(
        "Groups",
        col("w-40 h-16", [list(app)]),
        Msg::Rt(RtMsg::CloseLayer),
    )
}

/// A pointer event on the Left column: a click on a group folds it, on a session puts it on
/// the stage; the wheel scrolls.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    use crate::rt::MouseAct;
    let t = ev.target.as_ref()?;
    match (&ev.act, t.item) {
        (MouseAct::Click { .. }, Some(i)) => apply(&ctx(app), Act::Activate(i)),
        (MouseAct::Wheel(n), _) => Some(Msg::Stage(stage::Msg::ScrollGroups(i32::from(*n) * 3))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(title: &str, kids: Vec<neil_board::TreeNode>) -> neil_board::TreeNode {
        neil_board::TreeNode {
            id: SessionId::new(),
            title: title.into(),
            repo: None,
            project: None,
            own_light: Light::Pending,
            light: Light::Pending,
            state: String::new(),
            unread: 0,
            pinned: false,
            silenced: false,
            location: Default::default(),
            agent: Default::default(),
            discovered: false,
            subagents: vec![],
            status_child: false,
            children: kids,
        }
    }

    fn put(r: &neil_board::TreeNode, depth: u8, out: &mut Vec<Entry>) {
        out.push(Entry {
            depth,
            kind: Kind::Session {
                id: r.id.clone(),
                title: r.title.clone(),
                light: r.own_light,
                pinned: false,
                silenced: false,
            },
            end: 0,
            has_kids: !r.children.is_empty(),
        });
    }

    /// Similar titles fold under one row (members show only their rest, one level deeper);
    /// a parent with children and the other titles stay as they are.
    #[test]
    fn similar_session_titles_fold_under_one_row() {
        let roots = vec![
            node("fix flaky test in parser", vec![]),
            node("Add retries", vec![]),
            node("fix flaky test in cache", vec![]),
            node("fix flaky test in lexer", vec![]),
            node("fix flaky test in router", vec![node("child", vec![])]),
        ];
        let mut out = vec![];
        titled_roots("g", &roots, &mut out, &mut |r, d, o| put(r, d, o));
        let v: Vec<(u8, String)> = out
            .iter()
            .map(|e| match &e.kind {
                Kind::Title { label, .. } => (e.depth, label.clone()),
                Kind::Session { title, .. } => (e.depth, title.clone()),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            v,
            [
                (1, "fix flaky test in … (3)".to_string()),
                (2, "parser".into()),
                (2, "cache".into()),
                (2, "lexer".into()),
                (1, "Add retries".into()),
                (1, "fix flaky test in router".into()),
            ]
        );
        assert_eq!(out[0].end, 4);
        assert!(out[0].has_kids);
    }

    /// A folded title group is kept across runs (a new `Local` that reads the file); a group
    /// that was never folded stays open.
    #[test]
    fn folded_title_group_is_kept_across_restarts() {
        use neil_ui::title_group as tg;
        let roots = vec![
            node("fix flaky test in parser", vec![]),
            node("fix flaky test in cache", vec![]),
            node("fix flaky test in lexer", vec![]),
            node("update widgets docs now", vec![]),
            node("update widgets docs later", vec![]),
            node("update widgets docs again", vec![]),
        ];
        let mut out = vec![];
        titled_roots("acme/widgets", &roots, &mut out, &mut |r, d, o| {
            put(r, d, o)
        });
        let keys: Vec<String> = out
            .iter()
            .filter_map(|e| match &e.kind {
                Kind::Title { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(keys.len(), 2);
        let dir = std::env::temp_dir().join(format!("neil-left-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Fold the first group, as `apply` does, and write it as the job does.
        let run1 = Local::default();
        run1.titles.borrow_mut().insert(tg::key_hash(&keys[0]));
        tg::save_left(&dir, &run1.titles.borrow()).unwrap();
        // A new run: nothing folded until the file is read.
        let run2 = Local::default();
        assert!(run2.titles.borrow().is_empty());
        *run2.titles.borrow_mut() = tg::load_left(&dir);
        let t = run2.titles.borrow();
        assert!(t.contains(&tg::key_hash(&keys[0])), "kept fold");
        assert!(!t.contains(&tg::key_hash(&keys[1])), "unfolded stays open");
        // The file holds numbers only.
        let text = std::fs::read_to_string(dir.join(tg::LEFT_FILE)).unwrap();
        assert!(text.starts_with("folded_titles = ["), "{text}");
        assert!(!text.contains("acme"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn with_project(mut n: neil_board::TreeNode, p: Option<&str>) -> neil_board::TreeNode {
        n.project = p.map(str::to_string);
        n
    }

    fn group(
        key: &str,
        user: Option<i64>,
        roots: Vec<neil_board::TreeNode>,
    ) -> neil_board::GroupNode {
        neil_board::GroupNode {
            by: String::new(),
            key: key.into(),
            title: key.into(),
            light: Light::Pending,
            stats: neil_board::board::GroupStats::of(&roots),
            roots,
            user,
            collapsed: false,
        }
    }

    fn cfg_with(names: &[&str]) -> neil_core::config::Config {
        neil_core::config::Config {
            project: names
                .iter()
                .map(|n| neil_core::config::ProjectEntry {
                    name: (*n).into(),
                    url: "https://claude.ai/code/proj_acme".into(),
                    repos: vec!["acme/widgets".into()],
                    dirs: vec![],
                })
                .collect(),
            ..Default::default()
        }
    }

    fn titles(v: &[neil_board::TreeNode]) -> Vec<&str> {
        v.iter().map(|n| n.title.as_str()).collect()
    }

    /// Sessions of a declared project leave their group and sit under the project, in
    /// config order; the others stay, with their group's count made right again.
    #[test]
    fn sessions_of_a_declared_project_group_under_it() {
        let w = |t| with_project(node(t, vec![]), Some("Widgets"));
        let g = |t| with_project(node(t, vec![]), Some("Gadgets"));
        let groups = vec![group(
            "all",
            None,
            vec![w("one"), node("loose", vec![]), g("two"), w("three")],
        )];
        let cfg = cfg_with(&["Gadgets", "Widgets"]);
        let s = split_projects(&cfg, &groups, None).expect("split");
        let names: Vec<&str> = s.projects.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Gadgets", "Widgets"]);
        assert_eq!(titles(&s.projects[1].1), ["one", "three"]);
        assert_eq!(titles(&s.rest[0].roots), ["loose"]);
        assert_eq!(s.rest[0].stats.sessions, 1);
        // The input is untouched (the board is shared).
        assert_eq!(groups[0].roots.len(), 4);
    }

    /// A project with no session shows no row; a group left empty goes; an own group keeps
    /// its sessions and stays even when empty.
    #[test]
    fn empty_projects_and_groups_are_not_shown_but_own_groups_stay() {
        let w = with_project(node("one", vec![]), Some("Widgets"));
        let groups = vec![
            group("all", None, vec![w.clone()]),
            group("u:1", Some(1), vec![w]),
            group("u:2", Some(2), vec![]),
        ];
        let s = split_projects(&cfg_with(&["Widgets", "Gadgets"]), &groups, None).unwrap();
        assert_eq!(s.projects.len(), 1, "only the project that has sessions");
        let keys: Vec<&str> = s.rest.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["u:1", "u:2"]);
        assert_eq!(s.rest[0].roots.len(), 1, "own group keeps its session");
    }

    /// The filter keeps only that project's sessions, in own groups too; empty groups go.
    #[test]
    fn project_filter_keeps_only_that_project() {
        let w = with_project(node("one", vec![]), Some("Widgets"));
        let g = with_project(node("two", vec![]), Some("Gadgets"));
        let groups = vec![
            group(
                "all",
                None,
                vec![w.clone(), g.clone(), node("loose", vec![])],
            ),
            group("u:1", Some(1), vec![g.clone()]),
            group("u:2", Some(2), vec![]),
        ];
        let cfg = cfg_with(&["Widgets", "Gadgets"]);
        let s = split_projects(&cfg, &groups, Some("gadgets")).unwrap();
        assert_eq!(s.projects.len(), 1);
        assert_eq!(s.projects[0].0, "Gadgets");
        assert_eq!(titles(&s.projects[0].1), ["two"]);
        let keys: Vec<&str> = s.rest.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["u:1"], "empty groups are dropped under a filter");
    }

    /// No project and no filter: the board's groups are used as they are.
    #[test]
    fn nothing_declared_means_no_split() {
        let groups = vec![group("all", None, vec![node("a", vec![])])];
        assert!(split_projects(&cfg_with(&[]), &groups, None).is_none());
        // A filter without projects empties the list (nothing matches), never panics.
        let s = split_projects(&cfg_with(&[]), &groups, Some("x")).unwrap();
        assert!(s.rest.is_empty() && s.projects.is_empty());
    }
}
