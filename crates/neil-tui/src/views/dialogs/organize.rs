//! Organize sessions (4.7): the grouping suggestions as a modal list. `neil_ui::organize`
//! decides what a key does (Enter accepts, `a` all, `d` dismisses, `r` asks the model); the
//! hooks block, so they run off the loop (H3) and answer with a message.

use super::slack::kit::{self, In, Ln};
use crate::rt::Fx;
use crate::ui::{Node, Role};
use crate::views::dialogs::Msg as DlgMsg;
use crate::{App, Msg as RootMsg};
use neil_ui::handle::{OrganizeHooks, OrganizeList};
use neil_ui::organize::{self as org, OrgCmd, OrgEvent, OrganizeUi};
use ratatui::crossterm::event::KeyEvent;

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {
    pub ui: Option<OrganizeUi>,
    /// Cloned out of the app handle when the dialog opens (tests put fakes here).
    pub hooks: Option<OrganizeHooks>,
}

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {
    Key(KeyEvent),
    /// The list the hook read.
    Loaded(OrganizeList),
    /// The answer to an accept or a dismiss (a line to show).
    Done(Result<String, String>),
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(DlgMsg::Organize(m))
}

/// `Msg::Open(Kind::Organize)`: starts reading the suggestions.
pub fn open(app: &mut App, fx: &mut Fx) {
    if let Some(j) = &app.jobs {
        app.dialogs.organize.hooks = j.handle().organize.as_ref().map(|h| OrganizeHooks {
            list: h.list.clone(),
            apply: h.apply.clone(),
            dismiss: h.dismiss.clone(),
        });
    }
    app.dialogs.organize.ui = None;
    if app.dialogs.organize.hooks.is_none() {
        return;
    }
    let (u, cmds) = OrganizeUi::open();
    app.dialogs.organize.ui = Some(u);
    for c in cmds {
        exec(app, fx, c);
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let ev = match m {
        Msg::Key(k) => match kit::input(&k, false) {
            Some(In::Chord(c)) => OrgEvent::Key(c),
            _ => return,
        },
        Msg::Loaded(r) => OrgEvent::Loaded(r),
        Msg::Done(r) => OrgEvent::Done(r),
    };
    let Some(u) = app.dialogs.organize.ui.as_mut() else {
        if matches!(ev, OrgEvent::Key(_)) {
            kit::close(app);
        }
        return;
    };
    let cmds = org::reduce(u, ev);
    if u.closed {
        app.dialogs.organize.ui = None;
        kit::close(app);
    }
    for c in cmds {
        exec(app, fx, c);
    }
}

fn exec(app: &mut App, fx: &mut Fx, c: OrgCmd) {
    let Some(h) = &app.dialogs.organize.hooks else {
        return;
    };
    match c {
        OrgCmd::Load { refresh } => {
            let f = h.list.clone();
            kit::run(app, fx, move || f(refresh), |r| msg(Msg::Loaded(r)));
        }
        OrgCmd::Apply(id) => {
            let f = h.apply.clone();
            kit::run(app, fx, move || f(id), |r| msg(Msg::Done(r)));
        }
        OrgCmd::Dismiss(id) => {
            let f = h.dismiss.clone();
            kit::run(app, fx, move || f(id), |r| msg(Msg::Done(r)));
        }
    }
}

/// A click on suggestion `i` moves the cursor; a double click accepts it (as `Enter`).
pub fn click(app: &mut App, i: usize, act: bool, fx: &mut Fx) {
    let Some(u) = app.dialogs.organize.ui.as_mut().filter(|u| !u.busy) else {
        return;
    };
    u.cursor = i.min(u.items.len().saturating_sub(1));
    if act {
        let k = kit::press(ratatui::crossterm::event::KeyCode::Enter);
        update(app, Msg::Key(k), fx);
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let w = kit::inner_w(app);
    let key = |k| msg(Msg::Key(k));
    let Some(u) = &app.dialogs.organize.ui else {
        let l = vec![Ln::plain("Organize sessions is not available here.")];
        return kit::frame(
            app,
            "Organize sessions",
            l,
            (0, 0),
            &[kit::hint("Esc", "close")],
            key,
        );
    };
    let v = org::view(u);
    let mut lines = vec![Ln::muted(v.count.clone()), Ln::blank()];
    let mut focus = (0, 0);
    for (n, r) in v.rows.iter().enumerate() {
        let at = lines.len();
        let mark = if r.cursor { "> " } else { "  " };
        let head = format!("{mark}{}  {}", r.item.title, r.item.reason);
        let head = Ln::plain(kit::clip(&head, w)).bold().sel(r.cursor).hit(n);
        lines.push(head);
        lines.push(
            Ln::muted(kit::clip(&format!("    {}", r.item.sessions), w))
                .sel(r.cursor)
                .hit(n),
        );
        if r.cursor {
            focus = (at, at + 1);
        }
    }
    if let Some(n) = &v.note {
        lines.push(Ln::blank());
        lines.extend(kit::wrap(n, w).into_iter().map(|s| Ln::new(s, Role::Info)));
    }
    kit::frame(app, "Organize sessions", lines, focus, &v.hints, key)
}
