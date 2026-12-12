//! Session profiles (docs/design/tui/05-lanes.md L14): the list, and a quick session from
//! one. Opened with `Q` in the lanes and Ctrl+K "lanes: quick session from profile" /
//! "lanes: session profiles". `Enter` starts a loose session (no project) from the selected
//! profile, so a quick session is two keys: `Q`, `Enter` (the last used profile is first).
//! `e` edits the profile file in `$EDITOR`, `n` names a new one (then edits it), `r`
//! renames, `d` deletes (`y`). Every file access runs off the loop ([`Job`]); only the
//! editor itself holds the loop (the terminal is handed to it).

use super::Msg as Lanes;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::dialogs::memory::Editor;
use crate::views::home::store::{SessionProfile, Store};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::PathBuf;
use std::rc::Rc;

pub const ID: &str = "lanes.profiles";

/// Longest text the name field takes (a valid name is shorter; Enter says so).
const MAX_NAME: usize = 200;

/// Work off the loop; the test driver runs [`State::pending`] itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Load,
    /// The file of a profile to edit (`true`: create it first).
    File(String, bool),
    Rename(String, String),
    Remove(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    List,
    /// Typing a name: a new profile, or a new name for `rename`.
    Name {
        rename: Option<String>,
        text: String,
    },
    /// `y` deletes this profile.
    Delete(String),
}

#[derive(Default)]
pub struct State {
    /// `None`: loading.
    pub rows: Option<Vec<SessionProfile>>,
    pub sel: usize,
    pub mode: Mode,
    pub error: Option<String>,
    pub pending: Vec<Job>,
    pub list: Rc<ListState>,
    pub editor: Editor,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("rows", &self.rows)
            .field("sel", &self.sel)
            .field("mode", &self.mode)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open,
    Loaded(Result<Vec<SessionProfile>, String>),
    Sel(usize),
    /// `Enter`: start a quick session, or submit the name / the delete.
    Enter,
    Edit,
    New,
    Rename,
    Delete,
    Type(Option<char>),
    Paste(String),
    /// `Esc`: leave the edit, or close.
    Back,
    /// The file to open in the editor (read off the loop).
    EditFile(Result<PathBuf, String>),
    /// A rename or delete finished.
    Done(Result<(), String>),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Profiles(m))
}

impl State {
    pub fn new() -> Self {
        Self {
            pending: vec![Job::Load],
            ..Default::default()
        }
    }

    fn selected(&self) -> Option<&SessionProfile> {
        self.rows.as_ref()?.get(self.sel)
    }

    fn len(&self) -> usize {
        self.rows.as_ref().map_or(0, Vec::len)
    }

    /// One reduction step (no I/O). Returns the profile to start a quick session from.
    pub fn apply(&mut self, m: Msg) -> Option<String> {
        match m {
            Msg::Open | Msg::EditFile(_) => {}
            Msg::Loaded(r) => match r {
                Ok(v) => {
                    self.sel = self.sel.min(v.len().saturating_sub(1));
                    self.rows = Some(v);
                }
                Err(e) => {
                    self.rows = Some(vec![]);
                    self.error = Some(e);
                }
            },
            Msg::Sel(i) => {
                self.sel = i.min(self.len().saturating_sub(1));
                self.list.follow();
            }
            Msg::Enter => match std::mem::take(&mut self.mode) {
                Mode::List => match self.selected() {
                    Some(p) => return Some(p.name.clone()),
                    None => self.error = Some("No profile yet: press n to create one".into()),
                },
                Mode::Name { rename, text } => {
                    let t = text.trim().to_string();
                    if !neil_core::session_profile::valid_name(&t) {
                        self.error =
                            Some("A name is 1-64 of a-z 0-9 _ - (a letter or digit first)".into());
                        self.mode = Mode::Name { rename, text };
                        return None;
                    }
                    self.error = None;
                    self.pending.push(match rename {
                        Some(from) => Job::Rename(from, t),
                        None => Job::File(t, true),
                    });
                }
                Mode::Delete(n) => {
                    self.error = None;
                    self.pending.push(Job::Remove(n));
                }
            },
            Msg::Edit => {
                if let Some(p) = self.selected() {
                    self.pending.push(Job::File(p.name.clone(), false));
                }
            }
            Msg::New => {
                self.error = None;
                self.mode = Mode::Name {
                    rename: None,
                    text: String::new(),
                };
            }
            Msg::Rename => {
                if let Some(n) = self.selected().map(|p| p.name.clone()) {
                    self.error = None;
                    self.mode = Mode::Name {
                        rename: Some(n.clone()),
                        text: n,
                    };
                }
            }
            Msg::Delete => {
                if let Some(p) = self.selected() {
                    self.mode = Mode::Delete(p.name.clone());
                }
            }
            Msg::Type(c) => {
                if let Mode::Name { text, .. } = &mut self.mode {
                    match c {
                        Some(c) if text.chars().count() < MAX_NAME => text.push(c),
                        Some(_) => {}
                        None => {
                            text.pop();
                        }
                    }
                }
            }
            Msg::Paste(t) => {
                if let Mode::Name { text, .. } = &mut self.mode {
                    let room = MAX_NAME.saturating_sub(text.chars().count());
                    text.extend(t.chars().filter(|c| !c.is_control()).take(room));
                }
            }
            Msg::Back => {
                self.mode = Mode::List;
                self.error = None;
            }
            Msg::Done(r) => {
                if let Err(e) = r {
                    self.error = Some(e);
                }
                self.pending.push(Job::Load);
            }
        }
        None
    }
}

/// Opens the view and reads the profiles.
pub fn open(app: &mut App) {
    app.lanes.local = None;
    app.lanes.picker = None;
    app.lanes.profiles = Some(State::new());
    run_pending(app);
}

/// Hands the pending jobs to the job runner (none in tests: they stay for the driver).
fn run_pending(app: &mut App) {
    let Some(st) = app.lanes.profiles.as_mut() else {
        return;
    };
    let Some(s) = app.home.store.clone() else {
        st.pending.clear();
        st.apply(Msg::Loaded(Err(
            "Session profiles are not available in this session".into(),
        )));
        return;
    };
    let Some(j) = app.jobs.as_ref() else {
        return;
    };
    for job in std::mem::take(&mut st.pending) {
        let s = s.clone();
        j.run(move |send| run(job, s.as_ref(), &|m| send(wrap(m))));
    }
}

/// Runs one job against the store. BLOCKS: a job thread only.
pub fn run(job: Job, s: &dyn Store, send: &dyn Fn(Msg)) {
    match job {
        Job::Load => send(Msg::Loaded(s.session_profiles())),
        Job::File(n, create) => send(Msg::EditFile(s.session_profile_file(&n, create))),
        Job::Rename(a, b) => send(Msg::Done(s.session_profile_rename(&a, &b))),
        Job::Remove(n) => send(Msg::Done(s.session_profile_remove(&n))),
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Open => return open(app),
        Msg::Back if (app.lanes.profiles.as_ref()).is_some_and(|s| s.mode == Mode::List) => {
            app.lanes.profiles = None;
            return;
        }
        Msg::EditFile(Ok(p)) => {
            // The terminal is the editor's until it exits (the loop waits, as for CLAUDE.md).
            let Some(st) = app.lanes.profiles.as_mut() else {
                return;
            };
            let r = (st.editor.0)(&p);
            st.apply(Msg::Done(r));
            app.lanes.status = format!("Saved in {}", p.display());
        }
        Msg::EditFile(Err(e)) => {
            if let Some(st) = app.lanes.profiles.as_mut() {
                st.apply(Msg::Done(Err(e)));
            }
        }
        m => {
            let Some(st) = app.lanes.profiles.as_mut() else {
                return;
            };
            if let Some(name) = st.apply(m) {
                app.lanes.profiles = None;
                super::update(app, Lanes::Run(super::Op::Quick(name)), fx);
                return;
            }
        }
    }
    run_pending(app);
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.profiles.as_ref()?;
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let len = s.len();
    let m = match (&s.mode, k.code) {
        (_, KeyCode::Esc) => Msg::Back,
        (_, KeyCode::Enter) => Msg::Enter,
        (Mode::Name { .. }, KeyCode::Backspace) => Msg::Type(None),
        (Mode::Name { .. }, KeyCode::Char(c)) => Msg::Type(Some(c)),
        (Mode::Name { .. }, _) => return None,
        (Mode::Delete(_), _) if super::confirms(k) => Msg::Enter,
        (Mode::Delete(_), _) => Msg::Back,
        (Mode::List, KeyCode::Up | KeyCode::Char('k')) => Msg::Sel(s.sel.saturating_sub(1)),
        (Mode::List, KeyCode::Down | KeyCode::Char('j')) => {
            Msg::Sel((s.sel + 1).min(len.saturating_sub(1)))
        }
        (Mode::List, KeyCode::Char('e')) => Msg::Edit,
        (Mode::List, KeyCode::Char('n')) => Msg::New,
        (Mode::List, KeyCode::Char('r')) => Msg::Rename,
        (Mode::List, KeyCode::Char('d') | KeyCode::Delete) => Msg::Delete,
        _ => return None,
    };
    Some(wrap(m))
}

/// Whether typed or pasted text goes to the name field.
pub fn takes_text(app: &App) -> bool {
    (app.lanes.profiles.as_ref()).is_some_and(|s| matches!(s.mode, Mode::Name { .. }))
}

/// One line about a profile: model, permission mode, working folder, first line.
fn summary(p: &SessionProfile) -> String {
    let mut v = vec![];
    if let Some(m) = &p.model {
        v.push(m.clone());
    }
    if let Some(m) = p.permission_mode {
        v.push(m.as_arg().to_string());
    }
    v.push(
        p.work_dir
            .clone()
            .unwrap_or_else(|| "scratch folder".into()),
    );
    if let Some(l) = p.instructions.lines().find(|l| !l.trim().is_empty()) {
        v.push(l.trim().to_string());
    }
    v.join(" · ")
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.profiles.as_ref()?;
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let mut body: Vec<Node<Root>> = vec![];
    let keys = match &s.mode {
        Mode::Name { rename, text: t } => {
            body.push(muted(match rename {
                Some(n) => format!("New name for {n}:"),
                None => "Name of the new profile (then it opens in your editor):".into(),
            }));
            body.push(
                text(format!("{t}▏"))
                    .class("text-accent truncate shrink-0")
                    .into(),
            );
            hints::NAME
        }
        Mode::Delete(n) => {
            body.push(
                text(format!(
                    "Delete profile {n}? Sessions started from it keep running. {}",
                    hints::confirm_words("deletes")
                ))
                .class("text-warning bold wrap shrink-0")
                .into(),
            );
            hints::DELETE
        }
        Mode::List => hints::PROFILES,
    };
    match &s.rows {
        None => body.push(text("Loading profiles…").class("text-muted grow").into()),
        Some(v) if v.is_empty() => body.push(
            text("No profile yet — press n to create one")
                .class("text-muted grow")
                .into(),
        ),
        Some(v) => {
            let rows: Rc<Vec<(String, String)>> =
                Rc::new(v.iter().map(|p| (p.name.clone(), summary(p))).collect());
            let r2 = rows.clone();
            let list = VList::new(
                ID,
                rows.len(),
                s.sel,
                s.list.clone(),
                Rc::new(move |i, a, b, cx, sel| {
                    let (t, d) = &r2[i];
                    paint(a, b, cx, sel, ("›", Role::Accent), t, d);
                }),
                Rc::new(|i| wrap(Msg::Sel(i))),
            );
            body.push(Node::leaf("grow", list).id(ID));
        }
    }
    body.push(muted(
        "Enter starts it in Loose sessions (no project), instructions added.".into(),
    ));
    if let Some(e) = &s.error {
        body.push(
            text(e.clone())
                .class("text-danger truncate shrink-0")
                .into(),
        );
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    body.push(muted(hints::fit(
        &[keys],
        usize::from(wd.saturating_sub(4)),
    )));
    let h = app.rows.saturating_sub(6).clamp(8, 18);
    Some(modal(
        "Session profiles · quick session",
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}
