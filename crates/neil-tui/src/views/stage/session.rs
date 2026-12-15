//! Session pane (plan 2.5): head, tabs (the agent's terminal and local shells), the strip,
//! the terminal; the full-screen terminal (`Ctrl+g z`).
//!
//! The pane kinds of the Stage (1.4) embed [`view`]; until then the Stage shows the pane of
//! the session opened with `Enter` on its list.

use crate::term::{self, HostRef, Msg, Tab, TermKey, input::Act};
use crate::ui::{Node, Text, col, row, text};
use crate::{App, Msg as RootMsg};
use neil_core::SessionId;

/// Hit id of the tab row (`item` = tab index).
pub const TABS: &str = "session.tabs";
/// Local shells one session may have open (as the GUI, D8).
pub const MAX_SHELLS: usize = 4;

/// The tabs of one session.
#[derive(Clone, Debug, Default)]
pub struct Tabs {
    pub shells: Vec<u8>,
    pub tab: Tab,
    next: u8,
}

impl Tabs {
    fn all(&self) -> Vec<Tab> {
        std::iter::once(Tab::Agent)
            .chain(self.shells.iter().map(|n| Tab::Shell(*n)))
            .collect()
    }
}

/// The session pane's model (kept in [`term::Terms`]).
#[derive(Default)]
pub struct Sessions {
    /// The session whose pane the Stage shows.
    pub open: Option<SessionId>,
    pub tabs: term::Map<SessionId, Tabs>,
}

/// The session tab acts are for: the one whose terminal has the keyboard, else the open
/// one.
fn current(app: &App) -> Option<SessionId> {
    (app.term.focus.as_ref().map(|k| k.session.clone())).or_else(|| app.term.sessions.open.clone())
}

/// The terminal the open session's pane shows.
pub fn shown(app: &App) -> Option<TermKey> {
    let s = app.term.sessions.open.as_ref()?;
    Some(shown_of(app, s))
}

/// The terminal a pane of session `s` shows (its selected tab).
pub fn shown_of(app: &App, s: &SessionId) -> TermKey {
    let tab = match app.host.st.shells.selected(s) {
        neil_ui::shells::TermTab::Shell(n) => Tab::Shell(n),
        _ => app.term.sessions.tabs.get(s).map_or(Tab::Agent, |t| t.tab),
    };
    TermKey {
        session: s.clone(),
        tab,
    }
}

/// Session messages (part of [`term::Msg`]).
#[derive(Clone, Debug)]
pub enum SMsg {
    Open(SessionId),
    Close,
    Tab(Tab),
    /// Next (+1) or previous (-1) tab.
    Cycle(i8),
    NewShell,
    /// A shell started (made off the loop).
    ShellUp(TermKey, HostRef),
    ShellFailed(String),
    CloseShell(TermKey),
}

pub fn update(app: &mut App, m: SMsg, fx: &mut crate::rt::Fx) {
    match m {
        SMsg::Open(id) => {
            let key = TermKey {
                session: id.clone(),
                tab: Tab::Agent,
            };
            let host = app.jobs.as_ref().map(|j| {
                let h = j.handle();
                HostRef(term::host::Session::new(
                    h.orch.clone(),
                    id.clone(),
                    h.rt.clone(),
                ))
            });
            app.term.sessions.tabs.entry_or_default(id.clone());
            app.term.sessions.open = Some(id);
            match host {
                Some(h) => term::update(app, Msg::Watch(key.clone(), h), fx),
                None => term::watch_only(app, key.clone()),
            }
            if let Some(v) = app.term.views.get(&key) {
                fx.focus = Some(v.hit.to_string());
            }
        }
        SMsg::Close => {
            if let Some(k) = shown(app) {
                if app.term.focus.as_ref() == Some(&k) {
                    term::update(app, Msg::Leave, fx);
                }
                if k.tab == Tab::Agent {
                    // Shells keep running (their tabs come back); the agent's view goes.
                    term::update(app, Msg::Unwatch(k), fx);
                }
            }
            app.term.sessions.open = None;
            app.term.full = None;
            fx.focus = Some(super::ID.into());
        }
        SMsg::Tab(t) => {
            let Some(s) = current(app) else {
                return;
            };
            let live = app.term.focus.is_some();
            if let Some(tabs) = app.term.sessions.tabs.get_mut(&s) {
                tabs.tab = t;
            }
            if t == Tab::Agent
                && !app.term.views.contains_key(&TermKey {
                    session: s.clone(),
                    tab: t,
                })
            {
                update(app, SMsg::Open(s.clone()), fx);
            }
            let k = TermKey { session: s, tab: t };
            if live {
                term::update(app, Msg::Enter(k), fx);
            } else if let Some(v) = app.term.views.get(&k) {
                fx.focus = Some(v.hit.to_string());
            }
        }
        SMsg::Cycle(d) => {
            let Some(s) = current(app) else {
                return;
            };
            let Some(t) = app.term.sessions.tabs.get(&s) else {
                return;
            };
            let all = t.all();
            let i = all.iter().position(|x| *x == t.tab).unwrap_or(0) as isize;
            let n = all.len() as isize;
            let next = all[((i + isize::from(d)).rem_euclid(n)) as usize];
            update(app, SMsg::Tab(next), fx);
        }
        SMsg::NewShell => {
            let Some(s) = current(app) else {
                return;
            };
            if let Some(v) = super::drive::view_of(app, &s).cloned() {
                // A session the reducer knows: its shells model numbers the tab (and keeps
                // its limits); `Cmd::Local` comes back to [`start_shell`].
                let out = neil_ui::shells::open(&mut app.host.st, &v, String::new());
                super::drive::run(app, out, fx);
                return;
            }
            let tabs = app.term.sessions.tabs.entry_or_default(s.clone());
            if tabs.shells.len() >= MAX_SHELLS {
                app.term.note = Some(format!("{MAX_SHELLS} shells are open already"));
                return;
            }
            tabs.next += 1;
            let n = tabs.next;
            start_shell(app, s, n, None, "", fx);
        }
        SMsg::ShellUp(k, h) => {
            let Tab::Shell(n) = k.tab else { return };
            let tabs = app.term.sessions.tabs.entry_or_default(k.session.clone());
            tabs.shells.push(n);
            app.term.shells.push(h.clone());
            term::update(app, Msg::Watch(k.clone(), h), fx);
            let reducer = matches!(&app.host.st.mode,
                neil_ui::Mode::Terminal { id } if *id == k.session);
            if reducer || current(app).as_ref() == Some(&k.session) {
                update(app, SMsg::Tab(k.tab), fx);
                term::update(app, Msg::Enter(k), fx);
            }
        }
        SMsg::ShellFailed(e) => app.term.note = Some(e),
        SMsg::CloseShell(k) => {
            let Tab::Shell(n) = k.tab else { return };
            if let Some(t) = app.term.sessions.tabs.get_mut(&k.session) {
                t.shells.retain(|x| *x != n);
                if t.tab == k.tab {
                    t.tab = Tab::Agent;
                }
            }
            term::stop(app, &k);
            term::update(app, Msg::Unwatch(k), fx);
        }
    }
}

/// Starts local shell `n` of session `s` off the loop (in `work_dir` when it is a folder,
/// else home), with `command` pre-filled on its prompt line (bracketed: never run).
pub fn start_shell(
    app: &mut App,
    s: SessionId,
    n: u8,
    work_dir: Option<String>,
    command: &str,
    fx: &mut crate::rt::Fx,
) {
    let key = TermKey {
        session: s.clone(),
        tab: Tab::Shell(n),
    };
    let size = app
        .term
        .views
        .values()
        .map(|v| v.pane.area.get())
        .find(|a| a.width > 0)
        .map_or((24, 80), |a| (a.height, a.width));
    let paste = prefill(command);
    match app.jobs.as_ref() {
        Some(j) => {
            let (h, w) = (j.handle().clone(), j.wake().clone());
            let rt = h.rt.clone();
            h.rt.spawn_blocking(neil_core::task::blocking(move || {
                let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                let dir = work_dir
                    .map(std::path::PathBuf::from)
                    .filter(|d| d.is_dir())
                    .or(home)
                    .filter(|d| d.is_dir())
                    .unwrap_or_else(|| "/".into());
                let m = match term::host::Engine::shell(&rt, &s, &dir, size.0, size.1, paste) {
                    Ok(e) => SMsg::ShellUp(key, HostRef(e)),
                    Err(e) => SMsg::ShellFailed(e),
                };
                w.send(RootMsg::Term(Msg::Session(m)));
            }));
        }
        None => {
            let e = term::host::Engine::test(size.0, size.1);
            update(app, SMsg::ShellUp(key, HostRef(e)), fx);
        }
    }
}

/// The bytes that put `command` on a prompt line without running it: a bracketed paste of
/// its plain text (controls removed, so nothing ends the paste early), no newline.
fn prefill(command: &str) -> Option<Vec<u8>> {
    let c: String = command
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    let c = c.trim_end();
    if c.is_empty() {
        return None;
    }
    let mut v = b"\x1b[200~".to_vec();
    v.extend(c.replace('\n', "\r").bytes());
    v.extend_from_slice(b"\x1b[201~");
    Some(v)
}

/// A Neil act from terminal focus that the session pane handles (tabs, shells).
pub fn act(app: &mut App, k: TermKey, a: Act, fx: &mut crate::rt::Fx) -> bool {
    let m = match a {
        Act::NextTab => SMsg::Cycle(1),
        Act::PrevTab => SMsg::Cycle(-1),
        Act::NewShell => SMsg::NewShell,
        _ => return false,
    };
    if crate::views::lanes::is_term_id(&k.session) {
        // A terminal activity is one shell: another is another activity.
        app.term.note = Some("One shell per terminal: add another with a".into());
        return true;
    }
    let _ = k;
    update(app, m, fx);
    true
}

fn tab_label(t: Tab) -> String {
    match t {
        Tab::Agent => "agent".into(),
        Tab::Shell(n) => format!("sh {n}"),
    }
}

/// What the strip says about the shown terminal: one state at a time. `idle`: how to type
/// into it, shown outside terminal focus.
pub fn strip(app: &App, k: &TermKey, idle: &str) -> (String, &'static str) {
    let t = &app.term;
    let v = t.views.get(k);
    if t.prefix.armed {
        return (term::PREFIX_HINT.into(), "text-accent");
    }
    if let Some(f) = v.and_then(|v| v.find.as_ref()) {
        let n = f.hits.len();
        let at = if n == 0 { 0 } else { f.at + 1 };
        let tail = if f.editing {
            "Enter older · Shift+Enter newer · Esc clears"
        } else {
            "/ edits"
        };
        return (format!("/{}  {at}/{n}  {tail}", f.query), "text-info");
    }
    if let Some(n) = &t.note {
        return (n.clone(), "text-muted");
    }
    if v.and_then(|v| v.sel).is_some() {
        return (term::SEL_HINT.into(), "text-info");
    }
    let Some(v) = v else {
        return (idle.into(), "text-muted");
    };
    if v.frame.ended && v.frame.grid.rows.is_empty() {
        return ("Not running here".into(), "text-muted");
    }
    if v.frame.ended {
        return (
            "Ended · the last screen stays readable".into(),
            "text-muted",
        );
    }
    if v.back > 0 {
        return (
            format!(
                "Scrolled back {} of {} lines · End: live",
                v.back, v.frame.max_back
            ),
            "text-warning",
        );
    }
    if t.live(k) {
        (
            "Ctrl+g Esc leaves · Ctrl+g c copy · Ctrl+g l look · Ctrl+g n not now · right-click menu".into(),
            "text-muted",
        )
    } else {
        (format!("{idle} · wheel: history"), "text-muted")
    }
}

/// How to type into a pane outside terminal focus: the lanes' Details takes `Enter`.
pub fn idle_hint(app: &App) -> &'static str {
    if crate::views::lanes::on(app) {
        "Enter or a click types into the terminal"
    } else {
        "Alt+T or a click types into the terminal"
    }
}

/// The pane of the open session, or `None` when no session is open.
pub fn view(app: &App) -> Option<Node<RootMsg>> {
    let s = app.term.sessions.open.as_ref()?;
    Some(pane(app, s, true))
}

/// The body of a session pane (S1's pane kinds embed it): tabs, strip, terminal. `border`:
/// a frame of its own with the session's title (the Stage draws its own heads).
pub fn pane(app: &App, s: &SessionId, border: bool) -> Node<RootMsg> {
    let k = shown_of(app, s);
    let tabs = app.term.sessions.tabs.get(&k.session);
    let title = super::drive::view_of(app, &k.session)
        .map_or_else(|| k.session.to_string(), |v| v.title.clone());
    let mut tab_nodes: Vec<Node<RootMsg>> = Vec::new();
    for (i, t) in tabs
        .map(Tabs::all)
        .unwrap_or_else(|| vec![Tab::Agent])
        .into_iter()
        .enumerate()
    {
        tab_nodes.push(Node::leaf(
            "shrink-0",
            TabHit(i, format!(" {} ", tab_label(t)), t == k.tab),
        ));
    }
    let plus: Text = text(" + shell (Ctrl+g s)").class("text-muted grow truncate");
    tab_nodes.push(Node::from(plus));
    let (s, class) = strip(app, &k, idle_hint(app));
    let strip: Text = text(s).class(class);
    let body = match term::view(app, &k) {
        Some(n) => n,
        None => Node::from(text("reading…").class("grow text-muted") as Text),
    };
    let rows = [
        row("h-1", tab_nodes),
        Node::from(strip.class("h-1 truncate")),
        body,
    ];
    if border {
        let on = app.term.focus.is_some();
        col(&format!("grow {}", crate::ui::theme::frame(on)), rows).title(&title)
    } else {
        col("grow", rows)
    }
}

/// The full-screen terminal (`Ctrl+g z`): the whole screen, nothing else.
pub fn full(app: &App) -> Option<Node<RootMsg>> {
    let k = app.term.full.as_ref()?;
    let n = term::view(app, k)?;
    Some(col("", [n]))
}

/// A tab label that reports clicks: index, label, shown.
struct TabHit(usize, String, bool);

impl crate::ui::Widget<RootMsg> for TabHit {
    fn render(
        &self,
        area: ratatui::layout::Rect,
        buf: &mut ratatui::buffer::Buffer,
        cx: &crate::ui::RenderCx<'_>,
    ) {
        crate::rt::hits::push(area, crate::rt::Target::new(TABS).item(self.0));
        let role = if self.2 {
            crate::ui::Role::Accent
        } else {
            crate::ui::Role::Muted
        };
        let mut st = cx.style().fg(cx.theme.color(role));
        if self.2 {
            st = st.add_modifier(ratatui::style::Modifier::BOLD);
        }
        buf.set_stringn(area.x, area.y, &self.1, usize::from(area.width), st);
    }
    fn intrinsic(&self, axis: ratatui::layout::Direction) -> u16 {
        match axis {
            ratatui::layout::Direction::Horizontal => self.1.len() as u16,
            ratatui::layout::Direction::Vertical => 1,
        }
    }
}

/// A click on a tab.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref()?;
    if t.id != TABS || !matches!(ev.act, crate::rt::MouseAct::Click { .. }) {
        return None;
    }
    let s = current(app)?;
    let tab = *app.term.sessions.tabs.get(&s)?.all().get(t.item?)?;
    Some(RootMsg::Term(Msg::Session(SMsg::Tab(tab))))
}
