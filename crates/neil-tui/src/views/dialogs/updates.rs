//! Updates drawer: the newest workflow results, subscription events and routine runs in one
//! list, newest first, with an unread count. Phase 4 (4.6). Read-only: nothing here starts
//! anything; `r` only moves the read marks. The rows are `neil_ui::updates` (all text came
//! from outside and is redacted there); what `neil-update` offers is the Update card of the
//! Integrations hub.

use super::{frame, line, room};
use crate::app::App;
use crate::rt::Fx;
use crate::ui::Node;
use crate::{Msg as RootMsg, views::dialogs};
use neil_ui::handle::{HubLoadFn, SetKvFn};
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
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The feed data (`None`: the app has no hub).
    Loaded(Option<Box<feed::Data>>),
    Move(i32),
    Filter,
    MarkRead,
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

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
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
    let hints = "j/k move · f filter · r mark all read · Esc close";
    let Some(st) = s.st.as_ref() else {
        return frame(app, "Updates", vec![], hints);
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
    for (i, e) in all.iter().enumerate().skip(start) {
        if left == 0 {
            break;
        }
        let mark = if i == at { ">" } else { " " };
        let dot = if e.unread { "*" } else { " " };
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
    frame(app, "Updates", rows, hints)
}
