//! Updates drawer: the newest workflow results, subscription events and routine runs in one
//! list, newest first, with an unread count. Phase 4 (4.6). Read-only: nothing here starts
//! anything; `r` only moves the read marks. The rows are `neil_ui::updates` (all text came
//! from outside and is redacted there); what `neil-update` offers is the Update card of the
//! Integrations hub.

use super::slack::kit;
use super::{frame_hits, line, room};
use crate::app::App;
use crate::rt::Fx;
use crate::ui::{Kind as Tk, Node};
use crate::{Msg as RootMsg, views::dialogs};
use neil_ui::handle::{HubLoadFn, OpenFn, SetKvFn};
use neil_ui::registry::ViewId;
use neil_ui::updates as up;
use neil_ui::views::{ViewData, feed};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::sync::Arc;

/// The hub's loader and the read-mark writer (cloned out of the handle, or set by a test).
#[derive(Clone)]
pub struct Hooks {
    pub load: Arc<HubLoadFn>,
    pub set_kv: Arc<SetKvFn>,
}

#[derive(Default)]
pub struct State {
    /// The drawer's model state (`updates.{filter, choice}`, the loaded data).
    st: Option<Box<neil_ui::UiState>>,
    /// Unix seconds of the load (the data's own clock: no wall clock in the view).
    now: i64,
    loading: bool,
    pub hooks: Option<Hooks>,
    /// Hands a link to the browser (a test puts a fake; else the handle's).
    pub open: Option<Arc<OpenFn>>,
}

impl State {
    /// The row that has the cursor.
    pub fn choice(&self) -> usize {
        self.st.as_ref().map_or(0, |s| s.updates.choice)
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The feed data (`None`: the app has no hub).
    Loaded(Option<Box<feed::Data>>),
    Move(i32),
    Filter,
    MarkRead,
    /// `Enter`: the session of the row on the Stage.
    Enter,
    /// `o`: the row's routine or run on claude.ai.
    Open,
    /// The browser was asked (off the loop): how it ended.
    Opened(Result<(), String>),
    Close,
}

fn hooks(app: &App) -> Option<Hooks> {
    app.dialogs.updates.hooks.clone().or_else(|| {
        let h = app.jobs.as_ref()?.handle().hub.as_ref()?;
        Some(Hooks {
            load: h.load.clone(),
            set_kv: h.set_kv.clone(),
        })
    })
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(dialogs::Msg::Updates(m))
}

pub fn opened(app: &mut App, k: dialogs::Kind) {
    if k != dialogs::Kind::Updates {
        return;
    }
    let mut st = Box::<neil_ui::UiState>::default();
    st.updates.open = true;
    app.dialogs.updates.st = Some(st);
    let h = hooks(app);
    app.dialogs.updates.loading = h.is_some();
    app.dialogs.updates.hooks = h.clone();
    let out = app.spawn(move |out| {
        out(msg(Msg::Loaded(h.and_then(|h| {
            match (h.load)(ViewId::Feed) {
                Some(ViewData::Feed(d)) => Some(Box::new(d)),
                _ => None,
            }
        }))))
    });
    let mut fx = Fx::default();
    for m in out {
        crate::views::update(app, m, &mut fx);
    }
}

/// A click on entry `i`.
pub fn pick(app: &mut App, i: usize) {
    let s = &mut app.dialogs.updates;
    if let Some(st) = s.st.as_mut() {
        let n = up::entries(st, s.now).len();
        st.updates.choice = i.min(n.saturating_sub(1));
    }
}

fn entry(app: &App) -> Option<up::Entry> {
    let s = &app.dialogs.updates;
    let st = s.st.as_ref()?;
    up::entries(st, s.now).into_iter().nth(st.updates.choice)
}

fn toast(app: &mut App, kind: Tk, t: &str) {
    crate::views::toasts::toast(app, kind, t);
}

/// `Enter`: a run that started a session of the board puts it on the Stage; else it says why.
fn enter(app: &mut App, fx: &mut Fx) {
    let Some(e) = entry(app) else { return };
    let sid = (e.session.as_deref())
        .and_then(|x| x.parse::<neil_core::SessionId>().ok())
        .filter(|x| app.host.st.all.find(x).is_some());
    if let Some(sid) = sid {
        update(app, Msg::Close, fx);
        let c = crate::views::stage::drive::In::Click(neil_ui::stage::Click::Row(sid));
        let m = RootMsg::Stage(crate::views::stage::Msg::In(c, app.now_ms()));
        return crate::views::update(app, m, fx);
    }
    let why = match e.source {
        up::Source::Subscription => "A subscription event has no session to open",
        _ => "This run started no session on the board",
    };
    toast(app, Tk::Warning, why);
}

/// `o`: the page of the row's routine, else of its cloud session, as a claude.ai link (D4:
/// the browser is the user's; Neil only hands it the link), asked off the loop.
fn open_link(app: &mut App, fx: &mut Fx) {
    let Some(e) = entry(app) else { return };
    let link = (e.trigger.as_deref().and_then(neil_ui::ClaudeLink::routine))
        .or_else(|| e.cloud.as_deref().and_then(neil_ui::ClaudeLink::session));
    let Some(link) = link else {
        return toast(
            app,
            Tk::Warning,
            "Nothing to open on claude.ai for this row",
        );
    };
    let f = (app.dialogs.updates.open.clone())
        .or_else(|| app.jobs.as_ref().map(|j| j.handle().open.clone()));
    let Some(f) = f else {
        return toast(app, Tk::Warning, "Opening links is not available here");
    };
    let work = move || f(&neil_ui::BrowserLink::Claude(link), None);
    kit::run(app, fx, work, |r| msg(Msg::Opened(r)));
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Enter => return enter(app, fx),
        Msg::Open => return open_link(app, fx),
        Msg::Opened(Ok(())) => return toast(app, Tk::Success, "Opened on claude.ai"),
        Msg::Opened(Err(e)) => return toast(app, Tk::Warning, &format!("Not opened: {e}")),
        _ => {}
    }
    let s = &mut app.dialogs.updates;
    let Some(st) = s.st.as_mut() else { return };
    match m {
        Msg::Loaded(d) => {
            s.loading = false;
            if let Some(d) = d {
                s.now = d.now;
                st.hub.data.feed = *d;
            }
        }
        Msg::Move(d) => {
            let n = up::entries(st, s.now).len();
            st.updates.choice = (st.updates.choice.min(n.saturating_sub(1)) as i64 + i64::from(d))
                .clamp(0, n.saturating_sub(1) as i64) as usize;
        }
        Msg::Filter => {
            st.updates.filter = st.updates.filter.next();
            st.updates.choice = 0;
        }
        Msg::MarkRead => {
            let kv = up::mark_all_read(st);
            if let Some(h) = s.hooks.clone() {
                app.spawn(move |_| {
                    for (k, v) in kv {
                        (h.set_kv)(&k, &v);
                    }
                });
            }
        }
        Msg::Close => {
            s.st = None;
            app.dialogs.open = None;
        }
        Msg::Enter | Msg::Open | Msg::Opened(_) => {}
    }
}

pub fn key(_app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let (ctrl, alt) = (
        k.modifiers.contains(KeyModifiers::CONTROL),
        k.modifiers.contains(KeyModifiers::ALT),
    );
    if ctrl || alt {
        return None;
    }
    Some(msg(match k.code {
        KeyCode::Esc | KeyCode::Char('q' | 'U') => Msg::Close,
        KeyCode::Char('j') | KeyCode::Down => Msg::Move(1),
        KeyCode::Char('k') | KeyCode::Up => Msg::Move(-1),
        KeyCode::PageDown => Msg::Move(5),
        KeyCode::PageUp => Msg::Move(-5),
        KeyCode::Char('f') => Msg::Filter,
        KeyCode::Char('r') => Msg::MarkRead,
        KeyCode::Enter => Msg::Enter,
        KeyCode::Char('o') => Msg::Open,
        _ => return None,
    }))
}

fn tone(t: neil_ui::view::Tone) -> &'static str {
    use neil_ui::view::Tone as T;
    match t {
        T::Good => "text-success",
        T::Attention => "text-warning",
        T::Warn => "text-danger",
        T::You => "text-accent",
        T::Neutral => "text-muted",
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let s = &app.dialogs.updates;
    let hints = "j/k move · Enter select · o open · f filter · Esc close";
    let Some(st) = s.st.as_ref() else {
        return frame_hits(app, "Updates", vec![], hints, vec![]);
    };
    let all = up::entries(st, s.now);
    let at = st.updates.choice.min(all.len().saturating_sub(1));
    let unread = if s.loading {
        "loading...".into()
    } else if up::unread(st) > 0 {
        format!("{} unread", up::unread(st))
    } else {
        "all read".into()
    };
    let mut rows = vec![line(
        "text-muted",
        format!("filter: {} · {unread}", st.updates.filter.label()),
    )];
    let note = up::drawer(st, s.now).map(|d| d.note).unwrap_or_default();
    if !note.is_empty() {
        rows.push(line("text-muted", note));
    }
    if all.is_empty() && !s.loading {
        let none = if app.dialogs.updates.hooks.is_none() {
            "Updates are not available here."
        } else {
            "Nothing here yet. Workflow results, what your subscriptions see and the runs of your cloud routines are listed here, newest first."
        };
        rows.push(line("text-muted", none));
    }
    // The picked row is open (origin and detail); the rest take one line each.
    let n = room(app).saturating_sub(rows.len());
    let start = at.saturating_sub(n.saturating_sub(7));
    let mut left = n;
    let mut hit: Vec<Option<usize>> = vec![];
    for (i, e) in all.iter().enumerate().skip(start) {
        if left == 0 {
            break;
        }
        let mark = if i == at { ">" } else { " " };
        let dot = if e.unread { "*" } else { " " };
        hit.resize(rows.len(), None);
        hit.push(Some(i));
        rows.push(line(
            tone(e.tone),
            format!("{mark}{dot} {:<44} {:<10} {}", e.title, e.verdict, e.ago),
        ));
        left -= 1;
        if i == at {
            let origin = if e.source == up::Source::Subscription {
                format!("subscription · {}", e.origin)
            } else {
                e.origin.clone()
            };
            rows.push(line("text-muted", format!("     {origin}")));
            left = left.saturating_sub(1);
            for l in e.detail.lines() {
                if left == 0 {
                    break;
                }
                rows.push(line("", format!("     {l}")));
                left -= 1;
            }
        }
    }
    if start + n < all.len() {
        rows.push(line(
            "text-muted",
            format!(
                "  ... {} more",
                all.len() - start - n.min(all.len() - start)
            ),
        ));
    }
    frame_hits(app, "Updates", rows, hints, hit)
}
