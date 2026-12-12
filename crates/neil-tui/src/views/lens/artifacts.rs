//! Artifacts lens (plan 3.6), and the pieces the Notices and Allow lenses share: the job
//! seam ([`Io`], [`Job`], [`run`]), the keyed list leaf, the filter line and the frame.
//!
//! Data: `neil_ui::artifacts::{Artifact, Loaded}` (pure). Reads and the quick look file run
//! as [`Job`]s off the loop thread (H3); the wiring gives each lens `State::io` (a spawner
//! that calls [`run`] on the app runtime and sends the returned message to the loop). With no
//! `io` the lens says it is unavailable. Nothing here writes. Keys: `j k` rows, `Enter`
//! quick look (else the page in the browser), `v` kind, `r` reload, `/` filter, `Esc`.

use super::Msg as LensMsg;
use crate::rt::{Fx, MouseAct, MouseIn, hits};
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, RenderCx, Role, Widget, col, row, text};
use crate::{App, Msg as Root};
use neil_ui::artifacts::{Artifact, Loaded, Quick, QuickText};
use neil_ui::handle::{AppHandle, ArtifactsFn};
use neil_ui::registry::ViewId;
use neil_ui::views::{ViewData, diary::DiaryCmd};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::rc::Rc;
use std::sync::Arc;

pub const ID: &str = "lens.artifacts";

/// Work for the app runtime.
#[derive(Clone, Debug)]
pub enum Job {
    Artifacts,
    Quick(Box<Artifact>),
    Open(String),
    Notices,
    AllowFetch,
    AllowSet {
        rule: neil_core::config::AllowRule,
        accept: bool,
    },
    /// Load a hub view (Feed, Ledger, Diary) through `HubHooks::load`.
    Hub(ViewId),
    Workflows,
    /// Hub writes; the view named is loaded again after (the writes' toasts are not shown).
    Kv(String, String),
    SubPause(String, bool),
    Diary(DiaryCmd, ViewId),
    OpenPr(neil_ui::PrLink),
    Copy(String),
}

/// Sends a [`Job`] to the app runtime (the wiring owns it).
#[derive(Clone, Default)]
pub struct Io(pub Option<Arc<dyn Fn(Job) + Send + Sync>>);

impl std::fmt::Debug for Io {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Io({})", if self.0.is_some() { "wired" } else { "none" })
    }
}

impl Io {
    /// Whether a spawner is there (false: the lens shows itself unavailable).
    pub fn send(&self, j: Job) -> bool {
        self.0.as_ref().map(|f| f(j)).is_some()
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Runs a job; BLOCKING, call it on the app runtime only. `art` is the artifacts hook.
pub fn run(h: &AppHandle, art: Option<&ArtifactsFn>, job: Job) -> Root {
    use super::{allow, notices, workflows};
    let l = |m| Root::Lens(m);
    match job {
        Job::Artifacts => match art {
            Some(f) => l(LensMsg::Artifacts(Msg::Loaded(
                f(&h.orch.active_profile()),
                now(),
            ))),
            None => l(LensMsg::Artifacts(Msg::Status(
                "Artifacts are not available".into(),
            ))),
        },
        Job::Quick(a) => {
            let r = neil_ui::artifacts::read_quick_look(&a);
            l(LensMsg::Artifacts(Msg::Quick(a.id, r)))
        }
        Job::Open(url) => {
            let r = neil_ui::artifacts::ArtifactLink::new(&url)
                .ok_or_else(|| "Not an artifact link".to_string())
                .and_then(|k| (h.open)(&neil_ui::BrowserLink::Artifact(k), None));
            l(LensMsg::Artifacts(Msg::Status(match r {
                Ok(()) => "Opened in the browser".into(),
                Err(e) => e,
            })))
        }
        Job::Hub(v) => hub(h, v),
        Job::Workflows => l(LensMsg::Workflows(workflows::Msg::Loaded(Arc::new(
            h.hub
                .as_ref()
                .and_then(|x| x.workflows.clone())
                .map(|f| f())
                .unwrap_or_default(),
        )))),
        Job::Kv(k, v) => {
            if let Some(x) = &h.hub {
                (x.set_kv)(&k, &v);
            }
            l(LensMsg::Noop)
        }
        Job::SubPause(id, p) => {
            let _ = (h.sub_pause)(&id, p);
            hub(h, ViewId::Feed)
        }
        Job::Diary(c, v) => {
            if let Some(x) = &h.hub {
                let _ = (x.diary)(c);
            }
            hub(h, v)
        }
        Job::OpenPr(p) => {
            let _ = (h.open)(&neil_ui::BrowserLink::Pr(p), None);
            l(LensMsg::Noop)
        }
        Job::Copy(t) => {
            let _ = neil_ui::clip::copy_wait(&t);
            l(LensMsg::Noop)
        }
        Job::Notices => l(LensMsg::Notices(notices::Msg::Loaded(
            (h.notices)()
                .into_iter()
                .map(|n| notices::Item {
                    session: n.session.to_string(),
                    reason: n.reason,
                    bridge: n.bridge,
                    at: n.at,
                })
                .collect(),
            now(),
        ))),
        Job::AllowFetch => {
            let sug = futures_block(h.orch.allow_suggestions())
                .into_iter()
                .map(|s| allow::Suggestion {
                    rule: s.rule,
                    asks: s.asks,
                    sessions: s.sessions,
                    days: s.days,
                })
                .collect();
            l(LensMsg::AllowRules(allow::Msg::Loaded {
                suggestions: sug,
                active: h.cfg.allow_rules.rule.clone(),
            }))
        }
        Job::AllowSet { rule, accept } => {
            let env = |k: &str| std::env::var_os(k);
            let result = match neil_core::config::user_config_path(&env) {
                Some(p) => neil_core::config::allow::edit_file(&p, &rule, accept),
                None => Err("Neil has no user config file to write".into()),
            };
            l(LensMsg::AllowRules(allow::Msg::Done {
                rule,
                accept,
                result,
            }))
        }
    }
}

/// Loads one hub view; no hook, no data: nothing changes.
fn hub(h: &AppHandle, v: ViewId) -> Root {
    use super::{diary, feed, ledger};
    let d = h.hub.as_ref().and_then(|x| (x.load)(v));
    Root::Lens(match d {
        Some(ViewData::Feed(d)) => LensMsg::Feed(feed::Msg::Loaded(Arc::new(d))),
        Some(ViewData::Ledger(d)) => LensMsg::Ledger(ledger::Msg::Loaded(Arc::new(d))),
        Some(ViewData::Diary(d)) => LensMsg::Diary(diary::Msg::Loaded(Arc::new(d))),
        _ => LensMsg::Noop,
    })
}

fn futures_block<T>(f: impl std::future::Future<Output = T>) -> T {
    // `run` is called inside `spawn_blocking`: the runtime handle is current there.
    tokio::runtime::Handle::current().block_on(f)
}

// ---- shared: filter line, keyed list, frame -------------------------------------------

/// An edit of a lens's filter line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fk {
    Start,
    Char(char),
    Back,
    End,
    Clear,
}

pub fn fk(editing: bool, has: bool, k: &KeyEvent) -> Option<Fk> {
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    match (editing, k.code) {
        (false, KeyCode::Char('/')) => Some(Fk::Start),
        (false, KeyCode::Esc) if has => Some(Fk::Clear),
        (true, KeyCode::Char(c)) => Some(Fk::Char(c)),
        (true, KeyCode::Backspace) => Some(Fk::Back),
        (true, KeyCode::Enter) => Some(Fk::End),
        (true, KeyCode::Esc) => Some(Fk::Clear),
        _ => None,
    }
}

pub fn apply(f: Fk, s: &mut String, editing: &mut bool) {
    match f {
        Fk::Start => *editing = true,
        Fk::Char(c) => s.push(c),
        Fk::Back => {
            s.pop();
        }
        Fk::End => *editing = false,
        Fk::Clear => {
            s.clear();
            *editing = false;
        }
    }
}

pub fn matches(filter: &str, hay: &str) -> bool {
    filter.is_empty() || hay.to_lowercase().contains(&filter.to_lowercase())
}

/// A key handler of a lens list.
pub type KeyFn = Rc<dyn Fn(&KeyEvent) -> Option<Root>>;

/// A [`VList`] that offers a key to `keys` first (all of them while a filter is typed).
pub struct Keyed {
    pub list: VList<Root>,
    /// Title and body shown while the list is empty.
    pub note: (String, String),
    pub keys: KeyFn,
}

impl Widget<Root> for Keyed {
    fn render(&self, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
        if self.list.len == 0 {
            hits::push(a, hits::Target::new(self.list.id.clone()));
            let st = cx.style();
            b.set_stringn(
                a.x + 1,
                a.y,
                &self.note.0,
                usize::from(a.width),
                st.add_modifier(ratatui::style::Modifier::BOLD),
            );
            b.set_stringn(
                a.x + 1,
                a.y + 1,
                &self.note.1,
                usize::from(a.width),
                st.fg(cx.theme.color(Role::Muted)),
            );
        } else {
            self.list.render(a, b, cx)
        }
    }
    fn intrinsic(&self, d: Direction) -> u16 {
        self.list.intrinsic(d)
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, k: &KeyEvent) -> Option<Root> {
        (self.keys)(k).or_else(|| self.list.on_key(k))
    }
}

/// Paints one list row: `mark`, `title`, the detail at the right edge.
pub fn paint(
    a: Rect,
    b: &mut Buffer,
    cx: &RenderCx<'_>,
    sel: bool,
    mark: (&str, Role),
    title: &str,
    detail: &str,
) {
    let st = cx.style();
    let dim = if sel {
        st
    } else {
        st.fg(cx.theme.color(Role::Muted))
    };
    let mst = if sel {
        st
    } else {
        st.fg(cx.theme.color(mark.1))
    };
    let w = usize::from(a.width);
    let mw = mark.0.chars().count().max(1);
    b.set_stringn(a.x, a.y, mark.0, mw, mst);
    let dw = detail.chars().count().min(w / 2);
    let tx = (mw + 1).min(w) as u16;
    b.set_stringn(a.x + tx, a.y, title, w.saturating_sub(dw + mw + 3), st);
    b.set_stringn(a.x + (w - dw) as u16, a.y, detail, dw, dim);
}

pub fn field(k: &str, v: &str) -> String {
    format!("{k:<9}{v}")
}

/// What a lens shows: the list node (or an empty note), a detail pane and one hint line.
pub struct Frame {
    pub title: String,
    pub sub: String,
    pub body: Node<Root>,
    pub detail_title: String,
    pub detail: Vec<String>,
    pub hints: String,
}

pub fn frame(app: &App, f: Frame) -> Node<Root> {
    let t = |s: String, c: &str| -> Node<Root> { text(s).class(c).into() };
    let detail = col(
        if app.cols >= 140 {
            "w-56 border shrink-0 px-1"
        } else {
            "shrink-0 px-1"
        },
        std::iter::once(t(f.detail_title, "bold truncate"))
            .chain(f.detail.into_iter().map(|l| t(l, "")))
            .collect::<Vec<_>>(),
    );
    let main = if app.cols >= 140 {
        row("grow", [f.body, detail])
    } else {
        col("grow", [f.body, detail])
    };
    col(
        "grow border",
        [
            t(f.sub, "text-muted truncate shrink-0"),
            main,
            t(f.hints, "text-muted truncate shrink-0"),
        ],
    )
    .title(&f.title)
}

/// Wheel and click on a lens list: `(select, scroll)` messages by id.
pub fn pointer(
    ev: &MouseIn,
    id: &str,
    sel: fn(usize) -> Root,
    scroll: fn(i32) -> Root,
) -> Option<Root> {
    let t = ev.target.as_ref().filter(|t| t.id == id)?;
    match (&ev.act, t.item) {
        (MouseAct::Click { .. }, Some(i)) => Some(sel(i)),
        (MouseAct::Wheel(n), _) => Some(scroll(i32::from(*n) * 3)),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
/// A keyed list leaf node over `len` rows.
pub fn list(
    id: &'static str,
    len: usize,
    selected: usize,
    state: Rc<ListState>,
    rowfn: Rc<crate::ui::vlist::RowFn>,
    select: fn(usize) -> Root,
    keys: KeyFn,
    note: (&str, &str),
) -> Node<Root> {
    Node::leaf(
        "grow",
        Keyed {
            note: (note.0.into(), note.1.into()),
            list: VList::new(id, len, selected, state, rowfn, Rc::new(select)),
            keys,
        },
    )
    .id(id)
}

// ---- the Artifacts lens -----------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Item {
    pub art: Artifact,
    pub title: String,
    pub detail: String,
    pub quick: bool,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The lens was opened (the shell sends it): read the artifacts.
    Opened,
    Reload,
    Loaded(Loaded, i64),
    Status(String),
    Select(usize),
    Scroll(i32),
    Kind,
    Filter(Fk),
    /// `Enter`: the quick look of a text file, else the page in the browser.
    Open,
    Quick(String, Result<String, String>),
    QuickScroll(i32),
    /// `Esc` in a quick look.
    Back,
}

#[derive(Debug)]
pub struct State {
    pub io: Io,
    pub items: Arc<Vec<Item>>,
    /// Indexes into `items` that the kind and the filter keep.
    pub shown: Arc<Vec<usize>>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub kind: neil_ui::artifacts::Filter,
    pub filter: String,
    pub editing: bool,
    pub quick: Option<Quick>,
    pub status: String,
    pub loaded: bool,
    pub scanned_at: Option<i64>,
    pub now: i64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            io: Io::default(),
            items: Default::default(),
            shown: Default::default(),
            sel: 0,
            list: ListState::new(),
            kind: Default::default(),
            filter: String::new(),
            editing: false,
            quick: None,
            status: String::new(),
            loaded: false,
            scanned_at: None,
            now: 0,
        }
    }
}

impl State {
    fn refilter(&mut self) {
        let k = self.kind;
        let f = self.filter.clone();
        self.shown = Arc::new(
            (0..self.items.len())
                .filter(|&i| {
                    let it = &self.items[i];
                    (k == neil_ui::artifacts::Filter::All
                        || (k == neil_ui::artifacts::Filter::Published) == it.art.published)
                        && matches(&f, &format!("{} {}", it.title, it.detail))
                })
                .collect(),
        );
        self.sel = self.sel.min(self.shown.len().saturating_sub(1));
    }
    fn current(&self) -> Option<&Item> {
        self.items.get(*self.shown.get(self.sel)?)
    }
}

fn ago(t: i64, now: i64) -> String {
    neil_ui::stage::age::age_short(t, now)
}

fn item(a: Artifact, now: i64) -> Item {
    let red = neil_runner::Redactor::default();
    let title = a
        .title
        .as_deref()
        .map(|t| neil_ui::artifacts::one_line(&red, t, neil_ui::artifacts::TITLE_CHARS))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| neil_ui::artifacts::one_line(&red, &a.id, 80));
    let rel = if a.published { "published" } else { "linked" };
    let sess = a
        .session_id
        .as_deref()
        .map(|s| {
            format!(
                "session {} · ",
                neil_ui::artifacts::one_line(&red, &s.chars().take(8).collect::<String>(), 8)
            )
        })
        .unwrap_or_default();
    Item {
        detail: format!("{sess}{rel} · {}", ago(a.updated_at, now)),
        quick: neil_ui::artifacts::quick_ok(&a),
        title,
        art: a,
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let s = &mut app.lenses.artifacts;
    match m {
        Msg::Opened | Msg::Reload => {
            s.quick = None;
            s.status = if s.io.send(Job::Artifacts) {
                "Reading…".into()
            } else {
                "Unavailable: this session has no artifact reader".into()
            };
        }
        Msg::Loaded(l, now) => {
            s.items = Arc::new(l.rows.into_iter().map(|a| item(a, now)).collect());
            (s.loaded, s.scanned_at, s.now, s.status) = (true, l.scanned_at, now, String::new());
            s.refilter();
        }
        Msg::Status(t) => s.status = t,
        Msg::Select(i) => {
            s.sel = i.min(s.shown.len().saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Kind => {
            s.kind = s.kind.next();
            s.sel = 0;
            s.refilter();
        }
        Msg::Filter(f) => {
            apply(f, &mut s.filter, &mut s.editing);
            s.sel = 0;
            s.refilter();
        }
        Msg::Open => {
            if s.quick.is_some() {
                if let Some(it) = s.current() {
                    let url = it.art.url.clone();
                    s.io.send(Job::Open(url));
                }
            } else if let Some(it) = s.current() {
                let (a, q) = (it.art.clone(), it.quick);
                if q {
                    s.quick = Some(Quick {
                        id: a.id.clone(),
                        text: QuickText::Loading,
                        top: 0,
                    });
                    s.io.send(Job::Quick(Box::new(a)));
                } else if !s.io.send(Job::Open(a.url)) {
                    s.status = "Unavailable: cannot open the browser here".into();
                }
            }
        }
        Msg::Quick(id, r) => {
            if let Some(q) = s.quick.as_mut().filter(|q| q.id == id) {
                q.text = r.map_or_else(QuickText::Error, QuickText::Text);
            }
        }
        Msg::QuickScroll(d) => {
            if let Some(Quick {
                text: QuickText::Text(t),
                top,
                ..
            }) = s.quick.as_mut()
            {
                let last = t.lines().count().saturating_sub(1);
                *top = top.saturating_add_signed(d as isize).min(last);
            }
        }
        Msg::Back => s.quick = None,
    }
}

pub fn mouse(ev: &MouseIn) -> Option<Root> {
    pointer(ev, ID, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

fn w(m: Msg) -> Root {
    Root::Lens(LensMsg::Artifacts(m))
}

/// The text of an open quick look, windowed to the leaf's height while painting.
struct Pager {
    text: Rc<str>,
    top: usize,
}

impl Widget<Root> for Pager {
    fn render(&self, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(a, hits::Target::new(ID));
        for (y, l) in self
            .text
            .lines()
            .skip(self.top)
            .take(usize::from(a.height))
            .enumerate()
        {
            b.set_stringn(a.x, a.y + y as u16, l, usize::from(a.width), cx.style());
        }
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, k: &KeyEvent) -> Option<Root> {
        let d = match k.code {
            KeyCode::Char('j') | KeyCode::Down => 1,
            KeyCode::Char('k') | KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Char('g') | KeyCode::Home => i32::MIN / 2,
            KeyCode::Char('G') | KeyCode::End => i32::MAX / 2,
            KeyCode::Esc => return Some(w(Msg::Back)),
            KeyCode::Enter => return Some(w(Msg::Open)),
            _ => return None,
        };
        Some(w(Msg::QuickScroll(d)))
    }
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.lenses.artifacts;
    let (items, shown) = (s.items.clone(), s.shown.clone());
    let sub = format!(
        "{} of {} · kind: {}{}{}",
        shown.len(),
        items.len(),
        s.kind.label(),
        if s.filter.is_empty() && !s.editing {
            String::new()
        } else {
            format!(
                " · filter: {}{}",
                s.filter,
                if s.editing { "▏" } else { "" }
            )
        },
        if s.status.is_empty() {
            String::new()
        } else {
            format!(" · {}", s.status)
        }
    );
    let cur = s.current();
    let mut f = Frame {
        title: "Artifacts".into(),
        sub,
        body: Node::leaf(
            "grow",
            Pager {
                text: "".into(),
                top: 0,
            },
        ),
        detail_title: cur.map_or("Artifacts".into(), |c| c.title.clone()),
        detail: vec![],
        hints: "j/k move · Enter quick look · v kind · r reload · / filter · Esc back".into(),
    };
    if let Some(c) = cur {
        let a = &c.art;
        f.detail = vec![
            field("Kind", if a.published { "published" } else { "linked" }),
            field("Source", if a.cloud { "cloud" } else { "local" }),
            field("Updated", &format!("{} ago", ago(a.updated_at, s.now))),
            neil_ui::artifacts::NOTE.to_string(),
        ];
    }
    if let (Some(q), Some(c)) = (&s.quick, cur) {
        f.detail_title = format!("{} · quick look", c.title);
        f.hints = "j/k scroll · Enter page in browser · Esc back to the list".into();
        let body = match &q.text {
            QuickText::Loading => "Reading…".to_string(),
            QuickText::Error(e) => e.clone(),
            QuickText::Text(t) => t.clone(),
        };
        f.body = Node::leaf(
            "grow",
            Pager {
                text: body.into(),
                top: q.top,
            },
        )
        .id(ID);
        f.detail.clear();
        return frame(app, f);
    }
    let note = if !s.loaded {
        ("Artifacts", s.status.as_str())
    } else if items.is_empty() {
        (
            "Artifacts is empty.",
            "The claude.ai pages your sessions publish or link are listed here, newest first.",
        )
    } else {
        (
            "No match",
            "Nothing matches; v cycles the kind, Esc clears the filter.",
        )
    };
    let (it, sh) = (items, shown.clone());
    let editing = s.editing;
    let has = !s.filter.is_empty();
    f.body = list(
        ID,
        shown.len(),
        s.sel,
        s.list.clone(),
        Rc::new(move |i, a, b, cx, sel| {
            let c = &it[sh[i]];
            let mark = if c.art.published {
                ("◆", Role::Success)
            } else {
                ("◇", Role::Muted)
            };
            paint(a, b, cx, sel, mark, &c.title, &c.detail);
        }),
        |i| w(Msg::Select(i)),
        Rc::new(move |k| {
            if let Some(f) = fk(editing, has, k) {
                return Some(w(Msg::Filter(f)));
            }
            if editing {
                return None;
            }
            match k.code {
                KeyCode::Enter => Some(w(Msg::Open)),
                KeyCode::Char('v') => Some(w(Msg::Kind)),
                KeyCode::Char('r') => Some(w(Msg::Reload)),
                _ => None,
            }
        }),
        note,
    );
    frame(app, f)
}
