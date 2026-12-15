//! Feedback (4.7): "Send feedback to Neil" as a modal. `neil_ui::feedback` decides; the
//! dialog shows the exact issue that will open on GitHub. Neil sends nothing and holds no
//! token: the commit key `Ctrl+S` (or Enter on the button) hands a prefilled link to the browser. The
//! hooks block (environment facts, the AI draft, the browser), so they run off the loop (H3).

use super::slack::kit::{self, In, Ln};
use crate::rt::Fx;
use crate::ui::{Node, Role};
use crate::views::dialogs::{Kind as DlgKind, Msg as DlgMsg};
use crate::{App, Msg as RootMsg};
use neil_runner::feedback::{AgentDraft, EnvFacts, Kind};
use neil_ui::feedback::{FeedbackEvent, FeedbackUi, Field};
use neil_ui::handle::{FeedbackDrafted, FeedbackHooks};
use neil_ui::keymap::KeyChord;
use ratatui::crossterm::event::KeyEvent;

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {
    pub ui: Option<FeedbackUi>,
    /// Cloned out of the app handle when the dialog opens (tests put fakes here).
    pub hooks: Option<FeedbackHooks>,
    /// The environment is being read.
    pub loading: bool,
    /// First preview line shown (`PageUp` / `PageDown`).
    pub pv: usize,
}

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    /// Open the dialog on this agent draft (its id), ready to review.
    OpenDraft(String),
    /// The environment facts, and the agent draft asked for (if it still exists).
    Ready(Box<(EnvFacts, Option<AgentDraft>)>),
    Drafted(FeedbackDrafted),
    /// The browser hand-off ended.
    Opened(Result<(), String>),
    /// An agent draft was forgotten.
    Forgot,
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(DlgMsg::Feedback(m))
}

fn hooks_from(app: &mut App) {
    if let Some(j) = &app.jobs {
        app.dialogs.feedback.hooks = j.handle().feedback.as_ref().map(|h| FeedbackHooks {
            env: h.env.clone(),
            open: h.open.clone(),
            draft: h.draft.clone(),
            drafts: h.drafts.clone(),
            remove: h.remove.clone(),
        });
    }
}

/// `Msg::Open(Kind::Feedback)`.
pub fn open(app: &mut App, fx: &mut Fx) {
    start(app, fx, None);
}

fn start(app: &mut App, fx: &mut Fx, draft: Option<String>) {
    hooks_from(app);
    app.dialogs.feedback.ui = None;
    app.dialogs.feedback.pv = 0;
    let Some(h) = &app.dialogs.feedback.hooks else {
        return;
    };
    let (env, drafts) = (h.env.clone(), h.drafts.clone());
    app.dialogs.feedback.loading = true;
    kit::run(
        app,
        fx,
        move || {
            let facts = env();
            let d = draft.and_then(|id| drafts().into_iter().find(|d| d.id == id));
            (facts, d)
        },
        |fd| msg(Msg::Ready(Box::new(fd))),
    );
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::OpenDraft(id) => {
            app.dialogs.open = Some(DlgKind::Feedback);
            start(app, fx, Some(id));
        }
        Msg::Ready(fd) => {
            let (facts, draft) = *fd;
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .ok();
            let s = &mut app.dialogs.feedback;
            s.loading = false;
            s.ui = Some(match draft {
                Some(d) => FeedbackUi::from_agent(&d, facts, home),
                None => FeedbackUi::new(Kind::Bug, facts, home),
            });
        }
        Msg::Forgot => {}
        Msg::Drafted(d) => {
            if let Some(u) = app.dialogs.feedback.ui.as_mut() {
                u.apply_draft(d.title, d.body, d.note);
            }
        }
        Msg::Opened(r) => match r {
            Ok(()) => {
                app.dialogs.feedback.ui = None;
                kit::close(app);
            }
            Err(e) => {
                if let Some(u) = app.dialogs.feedback.ui.as_mut() {
                    u.note = Some(format!("Not opened: {e}"));
                }
            }
        },
        Msg::Paste(t) => {
            if let Some(u) = app.dialogs.feedback.ui.as_mut() {
                match u.focus {
                    Field::Title => u.title.push_str(&t.replace('\n', " ")),
                    Field::Text => u.text.push_str(&t),
                    _ => {}
                }
            }
        }
        Msg::Key(k) => {
            let (c, typed) = match kit::input(&k, true) {
                Some(In::Chord(c)) => (c, None),
                Some(In::Text(t)) => (KeyChord::plain(&t), Some(t)),
                None => return,
            };
            key(app, fx, &c, typed.as_deref());
        }
    }
}

fn key(app: &mut App, fx: &mut Fx, c: &KeyChord, typed: Option<&str>) {
    let s = &mut app.dialogs.feedback;
    let Some(u) = s.ui.as_mut() else {
        // Not available, or still reading: Esc closes.
        if c.key == "esc" {
            kit::close(app);
        }
        return;
    };
    match c.key.as_str() {
        "pagedown" => return s.pv = s.pv.saturating_add(4),
        "pageup" => return s.pv = s.pv.saturating_sub(4),
        _ => {}
    }
    let draft_id = u.draft_id.clone();
    let env = u.include_env.then(|| u.env.clone());
    match u.key(c, typed) {
        FeedbackEvent::None => {}
        FeedbackEvent::Close => {
            s.ui = None;
            kit::close(app);
        }
        FeedbackEvent::Invalid(m) => u.note = Some(m.into()),
        FeedbackEvent::Open(url) => {
            u.note = Some("Opening GitHub…".into());
            let Some(h) = &s.hooks else { return };
            let (open, remove) = (h.open.clone(), h.remove.clone());
            kit::run(
                app,
                fx,
                move || {
                    let r = open(&url);
                    // The draft has done its job once the issue opened.
                    if let (Ok(()), Some(id)) = (&r, draft_id) {
                        remove(&id);
                    }
                    r
                },
                |r| msg(Msg::Opened(r)),
            );
        }
        FeedbackEvent::Draft { kind, note } => {
            let Some(h) = &s.hooks else { return };
            let f = h.draft.clone();
            kit::run(
                app,
                fx,
                move || f(kind, note, env),
                |d| msg(Msg::Drafted(d)),
            );
        }
        FeedbackEvent::Discard(id) => {
            s.ui = None;
            let remove = s.hooks.as_ref().map(|h| h.remove.clone());
            kit::close(app);
            kit::run(
                app,
                fx,
                move || {
                    if let Some(r) = remove {
                        r(&id);
                    }
                },
                |()| msg(Msg::Forgot),
            );
        }
    }
}

/// The wrapped text of a field: caret at its end, at most `rows` lines (the last ones).
fn field(text: &str, placeholder: &str, w: usize, rows: usize, focus: bool) -> Vec<Ln> {
    if text.is_empty() {
        let mut l = Ln::muted(format!("> {placeholder}"));
        if focus {
            l.caret = Some(2);
        }
        return vec![l];
    }
    let all = kit::wrap(text, w.saturating_sub(2));
    let from = all.len().saturating_sub(rows);
    let n = all.len();
    all.into_iter()
        .enumerate()
        .skip(from)
        .map(|(i, t)| {
            let mut l = Ln::plain(format!("{} {t}", if i == 0 { ">" } else { " " }));
            if focus && i + 1 == n {
                l.caret = Some(2 + kit::width(&t));
            }
            l
        })
        .collect()
}

/// A click on part `i` (kind, title, details, environment, button): it gets the focus, as
/// Tab would; the checkbox and the button also press, as `Enter` does there.
pub fn click(app: &mut App, i: usize, fx: &mut Fx) {
    use ratatui::crossterm::event::KeyCode;
    let all = [
        Field::Kind,
        Field::Title,
        Field::Text,
        Field::Env,
        Field::Send,
    ];
    let Some(to) = all.get(i) else { return };
    for _ in 0..all.len() {
        match &app.dialogs.feedback.ui {
            Some(u) if u.view().focus != *to => {}
            _ => break,
        }
        update(app, Msg::Key(kit::press(KeyCode::Tab)), fx);
    }
    if i >= 3 && app.dialogs.feedback.ui.is_some() {
        update(app, Msg::Key(kit::press(KeyCode::Enter)), fx);
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let w = kit::inner_w(app);
    let s = &app.dialogs.feedback;
    let key = |k| msg(Msg::Key(k));
    let esc = [kit::hint("Esc", "close")];
    let Some(u) = &s.ui else {
        let t = if s.loading {
            "Reading the environment…"
        } else {
            "Feedback is not available here."
        };
        return kit::frame(
            app,
            "Send feedback to Neil",
            vec![Ln::plain(t)],
            (0, 0),
            &esc,
            key,
        );
    };
    let v = u.view();
    let on = |f: Field| {
        if v.focus == f {
            Role::Accent
        } else {
            Role::Muted
        }
    };
    let mut lines: Vec<Ln> = kit::wrap(
        "Opens a prefilled issue on GitHub. You review it and press Submit there; Neil sends nothing and uses no token.",
        w,
    )
    .into_iter()
    .map(Ln::muted)
    .collect();
    lines.push(Ln::blank());
    lines.push(Ln::new("What is it?", on(Field::Kind)).bold().hit(0));
    let kinds: Vec<String> = Kind::ALL
        .iter()
        .map(|k| {
            if *k == v.kind {
                format!("[{}]", k.label())
            } else {
                format!(" {} ", k.label())
            }
        })
        .collect();
    lines.push(Ln::plain(kinds.join(" ")).hit(0));
    lines.push(Ln::new("Title", on(Field::Title)).bold().hit(1));
    let at = lines.len();
    lines.extend(
        field(&v.title, "one line", w, 1, v.focus == Field::Title)
            .into_iter()
            .map(|l| l.hit(1)),
    );
    lines.push(Ln::new("Details", on(Field::Text)).bold().hit(2));
    let rows = (kit::inner_h(app) / 5).clamp(2, 6);
    let t0 = lines.len();
    lines.extend(
        field(
            &v.text,
            "what happened, or what would help",
            w,
            rows,
            v.focus == Field::Text,
        )
        .into_iter()
        .map(|l| l.hit(2)),
    );
    let mut focus = match v.focus {
        Field::Title => (at, at),
        Field::Text => (t0, lines.len() - 1),
        _ => (0, 0),
    };
    let check = format!(
        "[{}] Include environment (version, OS, claude version)",
        if v.include_env { "x" } else { " " }
    );
    lines.push(
        Ln::new(check, on(Field::Env))
            .sel(v.focus == Field::Env)
            .hit(3),
    );
    let commit = neil_ui::stage::keys::commit::words();
    let send = if v.can_send {
        format!("[ Open on GitHub ]  Enter here, {commit} anywhere")
    } else {
        "[ Open on GitHub ]  add a title and details first".to_string()
    };
    lines.push(
        Ln::new(send, on(Field::Send))
            .bold()
            .sel(v.focus == Field::Send)
            .hit(4),
    );
    if matches!(v.focus, Field::Env | Field::Send) {
        let i = lines.len() - 1 - usize::from(v.focus == Field::Env);
        focus = (i, i);
    }
    lines.push(Ln::blank());
    lines.push(Ln::new("Exactly what will be sent", Role::Muted).bold());
    let tail = [
        v.note.clone(),
        (!v.hidden.is_empty()).then(|| v.hidden.clone()),
        v.truncated.then(|| "Text cut to fit the link.".into()),
        Some(format!("link: {} bytes", v.url_len)),
    ];
    let tail: Vec<Ln> = tail
        .into_iter()
        .flatten()
        .flat_map(|t| kit::wrap(&t, w))
        .map(|t| Ln::new(t, Role::Info))
        .collect();
    let avail = kit::inner_h(app)
        .saturating_sub(lines.len() + tail.len())
        .max(3);
    let off = s.pv.min(v.preview.len().saturating_sub(avail));
    lines.extend(
        v.preview
            .iter()
            .skip(off)
            .take(avail)
            .map(|l| Ln::muted(kit::clip(l, w))),
    );
    lines.extend(tail);
    // Most important first: the narrowest frame drops the ones before `Esc`.
    let mut hints = v.hints.clone();
    hints.swap(0, 2);
    hints.insert(hints.len() - 1, kit::hint("PgUp/PgDn", "preview"));
    kit::frame(app, "Send feedback to Neil", lines, focus, &hints, key)
}
