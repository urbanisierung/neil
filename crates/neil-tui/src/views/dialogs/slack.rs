//! Slack thread (4.7): the GUI's "Post to Slack thread" as a modal. `neil_ui::slack_thread`
//! decides; this file turns keys and paste into its events, runs the post hooks off the loop
//! (H3) and paints its view. Nothing is posted without Enter on the thread field (or
//! the commit key `Ctrl+S`); when only the thread reply failed, `r` retries it.

#[path = "dlg_kit.rs"]
pub(super) mod kit;

use crate::rt::Fx;
use crate::ui::{Node, Role};
use crate::views::dialogs::Msg as DlgMsg;
use crate::{App, Msg as RootMsg};
use kit::{In, Ln};
use neil_ui::handle::SlackHooks;
use neil_ui::keymap::KeyChord;
use neil_ui::slack_thread::{
    self as st, Phase, Prefill, SlackCmd, SlackEvent, SlackOutcome, SlackThreadUi,
};
use ratatui::crossterm::event::KeyEvent;

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {
    pub ui: Option<SlackThreadUi>,
    /// Cloned out of the app handle when the dialog opens (tests put fakes here).
    pub hooks: Option<SlackHooks>,
    /// The form the command that opens the dialog carries (`Cmd::OpenSlackThread`); the next
    /// open takes it instead of the selected row's title.
    pub prefill: Option<Prefill>,
}

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    /// How a background post ended.
    Result(SlackOutcome),
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(DlgMsg::Slack(m))
}

/// Rows the thread field shows: what the frame has left after the other fields.
fn thread_rows(app: &App) -> usize {
    kit::inner_h(app).saturating_sub(12).clamp(3, 12)
}

fn layout(app: &App, u: &mut SlackThreadUi) {
    let w = kit::inner_w(app).saturating_sub(2);
    u.channel.set_layout(w, 1);
    u.root.set_layout(w, 1);
    u.thread.set_layout(w, thread_rows(app));
}

/// `Msg::Open(Kind::Slack)`: the form, prefilled from the selected session (its title only,
/// never a path), unless the app has no Slack hooks.
pub fn open(app: &mut App, _fx: &mut Fx) {
    if let Some(j) = &app.jobs {
        app.dialogs.slack.hooks = j.handle().slack.as_ref().map(|h| SlackHooks {
            post: h.post.clone(),
            retry: h.retry.clone(),
        });
    }
    app.dialogs.slack.ui = None;
    if app.dialogs.slack.hooks.is_none() {
        return;
    }
    let given = app.dialogs.slack.prefill.take();
    let title: String = app
        .fleet
        .rows
        .get(app.selected)
        .map(|r| {
            r.title
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect()
        })
        .unwrap_or_default();
    let p = if let Some(p) = given {
        p
    } else if title.is_empty() {
        Prefill::default()
    } else {
        Prefill {
            channel: String::new(),
            root: format!("@Claude {title}"),
            thread: format!("Session: {title}"),
        }
    };
    let mut u = SlackThreadUi::open(p);
    layout(app, &mut u);
    app.dialogs.slack.ui = Some(u);
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let ev = match m {
        Msg::Key(k) => match kit::input(&k, true) {
            Some(In::Chord(c)) => SlackEvent::Key(c, None),
            Some(In::Text(t)) => SlackEvent::Key(KeyChord::plain(&t), Some(t)),
            None => return,
        },
        Msg::Paste(t) => SlackEvent::Paste(t),
        Msg::Result(o) => SlackEvent::Result(o),
    };
    let mut u = app.dialogs.slack.ui.take();
    let Some(ui) = u.as_mut() else {
        // No hooks: the dialog only says so; any key closes it.
        if matches!(ev, SlackEvent::Key(..)) {
            kit::close(app);
        }
        return;
    };
    layout(app, ui);
    let cmds = st::reduce(ui, ev);
    if ui.closed {
        kit::close(app);
        u = None;
    }
    app.dialogs.slack.ui = u;
    for c in cmds {
        exec(app, fx, c);
    }
}

fn exec(app: &mut App, fx: &mut Fx, c: SlackCmd) {
    let Some(h) = &app.dialogs.slack.hooks else {
        return;
    };
    let (f, a, b, d) = match c {
        SlackCmd::Post {
            channel,
            root,
            thread,
        } => (h.post.clone(), channel, root, thread),
        SlackCmd::RetryThread {
            channel,
            ts,
            thread,
        } => (h.retry.clone(), channel, ts, thread),
    };
    kit::run(app, fx, move || f(a, b, d), |o| msg(Msg::Result(o)));
}

/// A click on field `i` (channel, root, thread): it gets the focus, as Tab would.
pub fn click(app: &mut App, i: usize, fx: &mut Fx) {
    let to = [st::Field::Channel, st::Field::Root, st::Field::Thread].get(i);
    for _ in 0..3 {
        match &app.dialogs.slack.ui {
            Some(u) if Some(&u.focus) != to && to.is_some() => {}
            _ => return,
        }
        update(
            app,
            Msg::Key(kit::press(ratatui::crossterm::event::KeyCode::Tab)),
            fx,
        );
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let w = kit::inner_w(app);
    let Some(u) = &app.dialogs.slack.ui else {
        let l = vec![
            Ln::plain("Posting to Slack is not available here."),
            Ln::muted("It goes through Claude's Slack connector."),
        ];
        let h = [kit::hint("Esc", "close")];
        return kit::frame(app, "Post to Slack thread", l, (0, 0), &h, |k| {
            msg(Msg::Key(k))
        });
    };
    let v = st::view(u);
    let mut lines = vec![Ln::muted("Slack via Claude"), Ln::blank()];
    let mut focus = (0, 0);
    for (n, f) in v.fields.iter().enumerate() {
        let head = format!("{}  {}", f.label, f.chars);
        let mut l = Ln::new(head, if f.focus { Role::Accent } else { Role::Muted }).hit(n);
        l.bold = f.focus;
        lines.push(l);
        let first = lines.len();
        for vl in &f.lines {
            let mut l = Ln::plain(format!("  {}", kit::clip(&vl.text, w - 2))).hit(n);
            if f.focus {
                l.caret = vl
                    .caret
                    .map(|b| 2 + kit::width(&vl.text[..b.min(vl.text.len())]));
            }
            lines.push(l);
        }
        if f.focus {
            let at = f.lines.iter().position(|l| l.caret.is_some()).unwrap_or(0);
            focus = (first.saturating_sub(1), first + at);
        }
        lines.push(Ln::blank());
    }
    for (t, role) in [(&v.status, Role::Info), (&v.note, Role::Warning)] {
        if let Some(t) = t {
            lines.extend(kit::wrap(t, w).into_iter().map(|s| Ln::new(s, role)));
        }
    }
    // `Alt+Enter` is `Shift+Enter` for a terminal without the kitty protocol.
    let mut hints = v.hints.clone();
    if matches!(u.phase, Phase::Editing) {
        hints[2] = kit::hint("Alt+Enter", "new line");
        hints[1].label = "post".into();
    }
    kit::frame(app, &v.title, lines, focus, &hints, |k| msg(Msg::Key(k)))
}
