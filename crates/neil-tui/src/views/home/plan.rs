//! New project from a prompt (plan 6.9). The prompt is a multi-line field; `Alt+Enter` asks
//! the planner (`Store::plan`, a child process, off the loop); the answer is a checklist of
//! the closed step set. NOTHING is created, started or written before `Create`: until then
//! the only store call is `plan`. `E` creates an empty project (no AI).

use super::{Msg as Home, Page};
use crate::rt::hits::{self, MouseAct, Target};
use crate::rt::{Fx, MouseIn};
use crate::ui::textarea::{Edit, TextArea};
use crate::ui::{Node, RenderCx, Role, Widget, col, text};
use crate::{App, Msg as Root};
use neil_core::plan::{MAX_NAME, Plan};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::sync::Arc;

/// Hit id of the prompt field.
pub const FIELD: &str = "home.plan.field";
/// Hit id of the action bar (item: the action).
pub const BAR: &str = "home.plan.bar";

#[derive(Clone, Debug, Default)]
pub enum Phase {
    /// Typing the prompt.
    #[default]
    Edit,
    /// The planner runs (`seq` names the call; an older answer is dropped).
    Planning,
    /// The checklist, waiting for Create.
    Review(Arc<Plan>),
    Creating,
    /// What was done, one line per step.
    Done(Vec<String>),
}

#[derive(Debug, Default)]
pub struct State {
    pub field: TextArea,
    pub phase: Phase,
    pub seq: u64,
    pub error: String,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Snapshot,
    Key(KeyEvent),
    Paste(String),
    Click(u16, u16),
    Submit,
    Planned(u64, Result<Plan, String>),
    Create,
    CreateEmpty,
    /// Back to the prompt (keeps its text).
    EditAgain,
    /// The planner call is given up (its answer is dropped).
    Abort,
    /// Create or Create empty ended: lines to show, or the reason it stopped.
    Created(Result<Vec<String>, String>),
}

fn w(m: Msg) -> Root {
    Root::Home(Home::Plan(m))
}

/// The name of an empty project: the first non-empty line of the prompt.
pub fn name_of(prompt: &str) -> String {
    let l = prompt.lines().map(str::trim).find(|l| !l.is_empty());
    l.unwrap_or_default().chars().take(MAX_NAME).collect()
}

/// The one-line outcome of `add_activity` for the toast of the project page.
pub fn add_activity_msg(r: Result<String, String>) -> Home {
    Home::Done(r.map(|l| format!("Added: {l}")))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let s = &mut app.home.plan;
    match m {
        Msg::Opened => {
            s.error.clear();
            if matches!(s.phase, Phase::Done(_) | Phase::Creating) {
                s.phase = Phase::Edit;
            }
        }
        Msg::Snapshot => {}
        Msg::Paste(t) => {
            if matches!(s.phase, Phase::Edit) {
                s.field.paste(&t);
            }
        }
        Msg::Click(x, y) => {
            if matches!(s.phase, Phase::Edit) {
                s.field.click(x, y);
            }
        }
        Msg::Key(k) => key_in(app, &k, fx),
        Msg::Submit => submit(app),
        Msg::Planned(seq, r) => {
            if seq != s.seq || !matches!(s.phase, Phase::Planning) {
                return;
            }
            match r {
                Ok(p) => s.phase = Phase::Review(Arc::new(p)),
                Err(e) => {
                    s.error = e;
                    s.phase = Phase::Edit;
                }
            }
        }
        Msg::Create => {
            let Phase::Review(p) = &s.phase else { return };
            let p = p.clone();
            s.phase = Phase::Creating;
            super::job(app, move |st| Home::Plan(Msg::Created(st.apply(&p))));
        }
        Msg::CreateEmpty => {
            let name = name_of(&s.field.text());
            if name.is_empty() {
                s.error = "Type a name (or what you want) first".into();
                s.phase = Phase::Edit;
                return;
            }
            s.phase = Phase::Creating;
            super::job(app, move |st| {
                Home::Plan(Msg::Created(
                    st.create_project(&name, "", &[])
                        .map(|_| vec![format!("project {name:?} created")]),
                ))
            });
        }
        Msg::EditAgain => s.phase = Phase::Edit,
        Msg::Abort => {
            s.seq += 1;
            s.phase = Phase::Edit;
            // Kills the planner child (a flag read by the running job).
            super::job(app, |st| {
                st.plan_cancel();
                Home::Plan(Msg::Snapshot)
            });
        }
        Msg::Created(r) => {
            match r {
                Ok(lines) => {
                    s.field = TextArea::default();
                    s.error.clear();
                    s.phase = Phase::Done(lines);
                }
                Err(e) => {
                    s.error = e;
                    s.phase = Phase::Edit;
                }
            }
            super::update(app, Home::Reload, fx);
        }
    }
}

fn submit(app: &mut App) {
    let s = &mut app.home.plan;
    let prompt = s.field.text();
    if prompt.trim().is_empty() {
        s.error = "Say what you want to do first".into();
        return;
    }
    if app.home.store.is_none() {
        s.error = "Planning is not available in this session".into();
        return;
    }
    s.error.clear();
    s.seq += 1;
    s.phase = Phase::Planning;
    let seq = s.seq;
    // The prompt is the planner's input only; it is not logged.
    super::job(app, move |st| {
        Home::Plan(Msg::Planned(seq, st.plan(&prompt)))
    });
}

fn key_in(app: &mut App, k: &KeyEvent, fx: &mut Fx) {
    let s = &mut app.home.plan;
    if !matches!(s.phase, Phase::Edit) {
        return;
    }
    match s.field.key(k) {
        Edit::Send => submit(app),
        Edit::Cancel => super::update(app, Home::Close, fx),
        Edit::Edited => s.error.clear(),
        Edit::Moved | Edit::Ignored => {}
    }
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let msg = |m| Some(w(m));
    match &app.home.plan.phase {
        Phase::Edit => {
            if k.code == KeyCode::Char('e') && k.modifiers == KeyModifiers::ALT {
                return msg(Msg::CreateEmpty);
            }
            msg(Msg::Key(*k))
        }
        Phase::Planning => (k.code == KeyCode::Esc).then(|| w(Msg::Abort)),
        Phase::Review(_) if plain(k) => match k.code {
            KeyCode::Enter | KeyCode::Char('c') => msg(Msg::Create),
            KeyCode::Char('E') => msg(Msg::CreateEmpty),
            KeyCode::Char('e') if k.modifiers.contains(KeyModifiers::SHIFT) => {
                msg(Msg::CreateEmpty)
            }
            KeyCode::Char('e') => msg(Msg::EditAgain),
            KeyCode::Esc | KeyCode::Char('x') => Some(Root::Home(Home::Close)),
            _ => None,
        },
        Phase::Done(_) => matches!(k.code, KeyCode::Enter | KeyCode::Esc)
            .then(|| Root::Home(Home::Open(Page::Projects))),
        _ => None,
    }
}

pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    let t = ev.target.as_ref()?;
    let MouseAct::Click { .. } = ev.act else {
        return None;
    };
    match (t.id.as_ref(), t.item, &app.home.plan.phase) {
        (FIELD, _, Phase::Edit) => Some(w(Msg::Click(ev.x, ev.y))),
        (BAR, Some(i), Phase::Edit) => match i {
            0 => Some(w(Msg::Submit)),
            1 => Some(w(Msg::CreateEmpty)),
            _ => Some(Root::Home(Home::Close)),
        },
        (BAR, Some(i), Phase::Planning) => (i == 0).then(|| w(Msg::Abort)),
        (BAR, Some(i), Phase::Review(_)) => Some(match i {
            0 => w(Msg::Create),
            1 => w(Msg::EditAgain),
            2 => w(Msg::CreateEmpty),
            _ => Root::Home(Home::Close),
        }),
        (BAR, Some(_), Phase::Done(_)) => Some(Root::Home(Home::Open(Page::Projects))),
        _ => None,
    }
}

pub fn paste(app: &App, t: String) -> Option<Root> {
    matches!(app.home.plan.phase, Phase::Edit).then(|| w(Msg::Paste(t)))
}

/// A row of clickable actions: `labels` painted in a line, each a hit of `id` with its index.
pub struct Bar {
    pub id: &'static str,
    pub labels: Vec<String>,
}

impl<M> Widget<M> for Bar {
    fn render(&self, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
        let st = cx.style().fg(cx.theme.color(Role::Accent));
        let mut x = a.x;
        for (i, l) in self.labels.iter().enumerate() {
            let t = format!("[{l}]");
            let wd = (t.chars().count() as u16).min(a.x + a.width - x.min(a.x + a.width));
            if wd == 0 {
                break;
            }
            b.set_stringn(x, a.y, &t, usize::from(wd), st);
            hits::push(Rect::new(x, a.y, wd, 1), Target::new(self.id).item(i));
            x += wd + 1;
        }
    }
    fn intrinsic(&self, _: ratatui::layout::Direction) -> u16 {
        1
    }
}

fn line(s: impl Into<String>, class: &str) -> Node<Root> {
    Node::from(text(s.into()).class(class))
}

/// The busy mark (the page is drawn on change, not on a clock, so it does not turn).
pub fn spinner(_app: &App) -> char {
    '⠶'
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.home.plan;
    let mut kids: Vec<Node<Root>> = vec![];
    let bar = |labels: &[&str]| {
        Node::leaf(
            "shrink-0 h-1",
            Bar {
                id: BAR,
                labels: labels.iter().map(|l| (*l).to_string()).collect(),
            },
        )
    };
    match &s.phase {
        Phase::Edit => {
            kids.push(line(
                "What do you want to do? Neil proposes a checklist; nothing is created until you confirm.",
                "text-muted shrink-0",
            ));
            kids.push(
                col(
                    "grow border",
                    [Node::leaf(
                        "grow",
                        s.field.view(
                            FIELD,
                            "e.g. Add invoices to acme/api and watch its CI",
                            true,
                        ),
                    )],
                )
                .title("Prompt"),
            );
            kids.push(bar(&["Alt+Enter Plan", "Alt+E Create empty", "Esc Back"]));
        }
        Phase::Planning => {
            kids.push(line(format!("{} Planning…", spinner(app)), "bold shrink-0"));
            let p = s.field.text();
            for l in p.lines().take(6) {
                kids.push(line(format!("  {l}"), "text-muted truncate shrink-0"));
            }
            kids.push(bar(&["Esc Cancel"]));
        }
        Phase::Review(p) => {
            kids.push(line(p.title.clone(), "bold truncate shrink-0"));
            if !p.summary.trim().is_empty() {
                kids.push(line(p.summary.trim(), "text-muted truncate shrink-0"));
            }
            kids.push(line("", "shrink-0"));
            for l in p.checklist() {
                kids.push(line(l, "truncate shrink-0"));
            }
            kids.push(line("", "grow"));
            kids.push(line("Nothing has been created yet.", "text-muted shrink-0"));
            kids.push(bar(&[
                "Enter Create",
                "e Edit prompt",
                "E Create empty",
                "x Cancel",
            ]));
        }
        Phase::Creating => kids.push(line(format!("{} Creating…", spinner(app)), "bold shrink-0")),
        Phase::Done(lines) => {
            kids.push(line("Done", "bold shrink-0"));
            for l in lines {
                kids.push(line(format!(" ✓ {l}"), "truncate shrink-0"));
            }
            kids.push(line("", "grow"));
            kids.push(bar(&["Enter Open projects"]));
        }
    }
    if !s.error.is_empty() {
        kids.insert(0, line(s.error.clone(), "text-danger truncate shrink-0"));
    }
    col("grow px-1", kids).title("New project").id(super::ID)
}
