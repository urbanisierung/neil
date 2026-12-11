//! New local Claude session (docs/design/tui/08-local-repos.md): pick the repositories
//! (filter as you type, `Space` marks several), then the one the session runs in when there
//! are several (the others go to `claude --add-dir`), then the prompt. Opened from the
//! add-activity picker, `L` in the lanes and Ctrl+K "lanes: new local session".
//!
//! Every read and the start run off the loop ([`Job`]): the list fills in two answers
//! (config and this machine, then GitHub); a clone sends git's progress lines.

use super::Msg as Lanes;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::{LocalStart, Store};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::project::ProjectId;
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;

pub const ID: &str = "lanes.local";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Repos,
    /// Which picked repository is the working folder (only with two or more).
    Cwd,
    Prompt,
    /// The checkouts and the start run; progress lines arrive.
    Starting,
}

/// Work off the loop; the test driver runs [`State::pending`] itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Load(ProjectId),
    Gh,
    Start(LocalStart),
}

#[derive(Debug, Default)]
pub struct State {
    pub project: ProjectId,
    pub step: Step,
    /// Every candidate, sorted, unique (case-insensitive).
    pub cands: Vec<String>,
    pub filter: String,
    /// Picked, in the order marked.
    pub marked: Vec<String>,
    /// Row in [`State::rows`] (Repos) or in `marked` (Cwd).
    pub sel: usize,
    /// The working folder: an index into `marked`.
    pub cwd: usize,
    pub prompt: String,
    pub loading_local: bool,
    pub loading_gh: bool,
    pub gh_missing: bool,
    pub progress: String,
    pub error: Option<String>,
    /// Jobs not yet handed to a runner (tests drain them).
    pub pending: Vec<Job>,
    pub list: Rc<ListState>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open(ProjectId),
    /// Candidates from config and this machine.
    Loaded(Vec<String>),
    /// GitHub's; `None`: gh missing or signed out.
    Gh(Option<Vec<String>>),
    Sel(usize),
    Mark,
    Enter,
    /// `Esc`: clear the filter, a step back, or close.
    Back,
    Type(Option<char>),
    Paste(String),
    Progress(String),
    Done(Result<String, String>),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Local(m))
}

fn key_of(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// A typed `owner/name` that can be taken as is.
fn typed_slug(t: &str) -> Option<String> {
    let t = t.trim();
    let (o, n) = t.split_once('/')?;
    neil_core::checkout::parse_remote(&format!("https://github.com/{o}/{n}")).map(|_| t.to_string())
}

impl State {
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            loading_local: true,
            loading_gh: true,
            pending: vec![Job::Load(project), Job::Gh],
            ..Default::default()
        }
    }

    /// Adds candidates (deduplicated, sorted).
    pub fn add(&mut self, v: impl IntoIterator<Item = String>) {
        for s in v {
            let s = s.trim().to_string();
            if !s.is_empty() && !self.cands.iter().any(|c| key_of(c) == key_of(&s)) {
                self.cands.push(s);
            }
        }
        self.cands.sort_by_key(|c| key_of(c));
    }

    /// The Repos rows: candidates matching the filter, then the typed `owner/name` when it
    /// is not among them.
    pub fn rows(&self) -> Vec<String> {
        let f = key_of(&self.filter);
        let mut v: Vec<String> = (self.cands.iter())
            .filter(|c| f.is_empty() || key_of(c).contains(&f))
            .cloned()
            .collect();
        if let Some(t) = typed_slug(&self.filter)
            && !v.iter().any(|c| key_of(c) == key_of(&t))
        {
            v.push(t);
        }
        v
    }

    pub fn is_marked(&self, s: &str) -> bool {
        self.marked.iter().any(|m| key_of(m) == key_of(s))
    }

    /// The start request, once a prompt is typed.
    pub fn request(&self) -> Result<LocalStart, String> {
        let cwd = (self.marked.get(self.cwd))
            .ok_or("Pick a repository first")?
            .clone();
        let prompt = self.prompt.trim();
        if prompt.is_empty() {
            return Err("Type a prompt first".into());
        }
        Ok(LocalStart {
            project: self.project,
            repos: self.marked.clone(),
            cwd,
            prompt: prompt.into(),
        })
    }

    /// One reduction step of the model (no I/O): what [`update`] does to the state.
    pub fn apply(&mut self, m: Msg) {
        let len = match self.step {
            Step::Repos => self.rows().len(),
            Step::Cwd => self.marked.len(),
            _ => 0,
        };
        match m {
            Msg::Open(_) | Msg::Done(_) => {}
            Msg::Loaded(v) => {
                self.loading_local = false;
                self.add(v);
            }
            Msg::Gh(v) => {
                self.loading_gh = false;
                match v {
                    Some(v) => self.add(v),
                    None => self.gh_missing = true,
                }
            }
            Msg::Sel(i) => {
                let i = i.min(len.saturating_sub(1));
                match self.step {
                    Step::Cwd => self.cwd = i,
                    _ => self.sel = i,
                }
                self.list.follow();
            }
            Msg::Mark => {
                if self.step == Step::Repos
                    && let Some(r) = self.rows().get(self.sel).cloned()
                {
                    match self.marked.iter().position(|m| key_of(m) == key_of(&r)) {
                        Some(i) => {
                            self.marked.remove(i);
                        }
                        None => self.marked.push(r),
                    }
                }
            }
            Msg::Enter => match self.step {
                Step::Repos => {
                    if self.marked.is_empty() {
                        match self.rows().get(self.sel) {
                            Some(r) => self.marked.push(r.clone()),
                            None => {
                                self.error = Some("No repository matches".into());
                                return;
                            }
                        }
                    }
                    self.error = None;
                    self.cwd = 0;
                    self.step = if self.marked.len() > 1 {
                        Step::Cwd
                    } else {
                        Step::Prompt
                    };
                }
                Step::Cwd => self.step = Step::Prompt,
                Step::Prompt => match self.request() {
                    Ok(r) => {
                        self.error = None;
                        self.progress = "Getting the repositories…".into();
                        self.step = Step::Starting;
                        self.pending.push(Job::Start(r));
                    }
                    Err(e) => self.error = Some(e),
                },
                Step::Starting => {}
            },
            Msg::Back => {
                self.error = None;
                match self.step {
                    Step::Repos => self.filter.clear(),
                    Step::Cwd => self.step = Step::Repos,
                    Step::Prompt if self.marked.len() > 1 => self.step = Step::Cwd,
                    Step::Prompt => {
                        self.step = Step::Repos;
                        // A single repository taken from the selection is not kept marked.
                        self.marked.clear();
                    }
                    Step::Starting => {}
                }
            }
            // A repository name has no spaces: in the list, Space is always the mark.
            Msg::Type(Some(c)) if self.step == Step::Repos && c.is_whitespace() => {
                self.apply(Msg::Mark);
            }
            Msg::Type(c) => {
                let t = match self.step {
                    Step::Repos => &mut self.filter,
                    Step::Prompt => &mut self.prompt,
                    _ => return,
                };
                match c {
                    Some(c) if t.len() < 4096 => t.push(c),
                    Some(_) => {}
                    None => {
                        t.pop();
                    }
                }
                if self.step == Step::Repos {
                    self.sel = 0;
                    self.list.follow();
                }
            }
            Msg::Paste(p) => {
                let t = match self.step {
                    Step::Repos => &mut self.filter,
                    Step::Prompt => &mut self.prompt,
                    _ => return,
                };
                let repos = self.step == Step::Repos;
                t.extend(
                    (p.chars())
                        .filter(|c| !c.is_control() && !(repos && c.is_whitespace()))
                        .take(4096),
                );
                if repos {
                    self.sel = 0;
                    self.list.follow();
                }
            }
            Msg::Progress(l) => self.progress = l,
        }
    }
}

/// Opens the flow for `project` and starts the reads.
pub fn open(app: &mut App, project: ProjectId) {
    app.lanes.local = Some(State::new(project));
    run_pending(app);
}

/// Hands the pending jobs to the job runner (none in tests: they stay for the driver).
fn run_pending(app: &mut App) {
    let Some(st) = app.lanes.local.as_mut() else {
        return;
    };
    let Some(s) = app.home.store.clone() else {
        // Nothing to ask: say so instead of loading for ever.
        st.pending.clear();
        st.apply(Msg::Loaded(vec![]));
        st.apply(Msg::Gh(None));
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
        Job::Load(p) => send(Msg::Loaded(s.local_repos(p))),
        Job::Gh => send(Msg::Gh(s.gh_repos())),
        Job::Start(req) => {
            // The clone reports from its own threads: lines go through a channel.
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            let r = std::thread::scope(|sc| {
                let h = sc.spawn(move || {
                    let tx = std::sync::Mutex::new(tx);
                    let progress = |l: String| {
                        let _ = tx.lock().map(|t| t.send(l));
                    };
                    s.start_local(&req, &progress)
                });
                for l in rx {
                    send(Msg::Progress(l));
                }
                h.join()
                    .unwrap_or_else(|_| Err("the start failed unexpectedly".into()))
            });
            send(Msg::Done(r));
        }
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Open(p) => {
            app.lanes.picker = None;
            open(app, p);
            return;
        }
        Msg::Back
            if app.lanes.local.as_ref().is_some_and(|s| {
                s.step == Step::Starting || (s.step == Step::Repos && s.filter.is_empty())
            }) =>
        {
            // Closing while starting only hides the flow: the result lands in the status line.
            app.lanes.local = None;
            return;
        }
        Msg::Progress(ref l) => app.lanes.status = l.clone(),
        Msg::Done(r) => {
            let project = app.lanes.local.as_ref().map(|s| s.project);
            match (&r, app.lanes.local.as_mut()) {
                (Err(e), Some(s)) => {
                    s.step = Step::Prompt;
                    s.error = Some(e.clone());
                }
                (Ok(_), Some(_)) => app.lanes.local = None,
                _ => {}
            }
            let r = r.map(|line| super::Outcome {
                line,
                select: project,
            });
            super::update(app, Lanes::Ran(r), fx);
            return;
        }
        _ => {}
    }
    if let Some(s) = app.lanes.local.as_mut() {
        s.apply(m);
    }
    run_pending(app);
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.local.as_ref()?;
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let len = match s.step {
        Step::Repos => s.rows().len(),
        Step::Cwd => s.marked.len(),
        _ => 0,
    };
    let cur = if s.step == Step::Cwd { s.cwd } else { s.sel };
    let m = match (k.code, s.step) {
        (KeyCode::Esc, _) => Msg::Back,
        (KeyCode::Enter, _) => Msg::Enter,
        (KeyCode::Up, Step::Repos | Step::Cwd) => Msg::Sel(cur.saturating_sub(1)),
        (KeyCode::Down, Step::Repos | Step::Cwd) => Msg::Sel((cur + 1).min(len.saturating_sub(1))),
        (KeyCode::PageUp, Step::Repos) => Msg::Sel(cur.saturating_sub(10)),
        (KeyCode::PageDown, Step::Repos) => Msg::Sel((cur + 10).min(len.saturating_sub(1))),
        (KeyCode::Char(' '), Step::Repos) => Msg::Mark,
        (KeyCode::Char('j'), Step::Cwd) => Msg::Sel((cur + 1).min(len.saturating_sub(1))),
        (KeyCode::Char('k'), Step::Cwd) => Msg::Sel(cur.saturating_sub(1)),
        (KeyCode::Backspace, Step::Repos | Step::Prompt) => Msg::Type(None),
        (KeyCode::Char(c), Step::Repos | Step::Prompt) => Msg::Type(Some(c)),
        _ => return None,
    };
    Some(wrap(m))
}

/// Whether typed or pasted text goes to the flow.
pub fn takes_text(app: &App) -> bool {
    (app.lanes.local.as_ref()).is_some_and(|s| matches!(s.step, Step::Repos | Step::Prompt))
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.local.as_ref()?;
    let name = (app.home.snap.projects.iter())
        .find(|x| x.id == s.project)
        .map_or("project", |x| x.name.as_str())
        .to_string();
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let line = |t: String| -> Node<Root> { text(t).class("truncate shrink-0").into() };
    let mut body: Vec<Node<Root>> = vec![];
    let list = |rows: Vec<(String, (&'static str, Role), String)>, sel: usize| -> Node<Root> {
        let rows = Rc::new(rows);
        let r2 = rows.clone();
        let typing = s.step == Step::Repos;
        let v = VList::new(
            ID,
            rows.len(),
            sel,
            s.list.clone(),
            Rc::new(move |i, a, b, cx, sel| {
                let (t, m, d) = &r2[i];
                paint(a, b, cx, sel, *m, t, d);
            }),
            Rc::new(|i| wrap(Msg::Sel(i))),
        );
        // The filter types every letter: the list keeps only arrows and pages.
        Node::leaf("grow", if typing { v.arrows_only() } else { v }).id(ID)
    };
    let keys = match s.step {
        Step::Repos => {
            body.push(line(format!("Filter or owner/name: {}▏", s.filter)));
            let rows: Vec<_> = (s.rows().into_iter())
                .map(|r| {
                    let m = if s.is_marked(&r) {
                        ("[x]", Role::Success)
                    } else {
                        ("[ ]", Role::Muted)
                    };
                    let d = if s.cands.iter().any(|c| key_of(c) == key_of(&r)) {
                        ""
                    } else {
                        "typed"
                    };
                    (r, m, d.to_string())
                })
                .collect();
            let loading = s.loading_local || s.loading_gh;
            if rows.is_empty() {
                // The empty list says what to do, in the list's place (not a cut-off status).
                let say = if loading {
                    "Loading repositories…"
                } else if s.filter.is_empty() {
                    "No repositories found — type owner/name to add one, or run Setup (Ctrl+K)"
                } else {
                    "No match — type the full owner/name to add it"
                };
                body.push(text(say).class("text-muted grow").into());
            } else {
                body.push(list(rows, s.sel));
            }
            let mut st = vec![];
            if loading {
                st.push("loading…");
            }
            if s.gh_missing {
                st.push("gh not signed in: GitHub repositories not listed");
            }
            if !st.is_empty() {
                body.push(muted(st.join(" · ")));
            }
            hints::LOCAL_REPOS
        }
        Step::Cwd => {
            body.push(muted(
                "Which one is the working folder? The others are added.".into(),
            ));
            let rows = (s.marked.iter().enumerate())
                .map(|(i, r)| {
                    let m = if i == s.cwd {
                        ("▸", Role::Accent)
                    } else {
                        ("+", Role::Muted)
                    };
                    let d = if i == s.cwd {
                        "working folder"
                    } else {
                        "added"
                    };
                    (r.clone(), m, d.to_string())
                })
                .collect();
            body.push(list(rows, s.cwd));
            hints::LOCAL_CWD
        }
        Step::Prompt | Step::Starting => {
            let cwd = s.marked.get(s.cwd).cloned().unwrap_or_default();
            body.push(line(format!("Working folder: {cwd}")));
            let rest: Vec<&str> = (s.marked.iter().enumerate())
                .filter(|(i, _)| *i != s.cwd)
                .map(|(_, r)| r.as_str())
                .collect();
            if !rest.is_empty() {
                body.push(line(format!("Added: {}", rest.join(", "))));
            }
            if s.step == Step::Prompt {
                body.push(line(format!("Prompt: {}▏", s.prompt)));
            } else {
                body.push(line(format!("Prompt: {}", s.prompt)));
                body.push(muted(s.progress.clone()));
            }
            body.push(text("").class("grow").into());
            if s.step == Step::Prompt {
                hints::LOCAL_PROMPT
            } else {
                hints::LOCAL_STARTING
            }
        }
    };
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
    let h = app.rows.saturating_sub(6).clamp(8, 20);
    let title = match s.step {
        Step::Repos if s.marked.is_empty() => format!("Choose repositories · {name}"),
        Step::Repos => format!("Choose repositories · {name} · {} marked", s.marked.len()),
        Step::Cwd => format!("Choose the working folder · {name}"),
        Step::Prompt | Step::Starting => format!("New local session in {name}"),
    };
    Some(modal(
        &title,
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> State {
        let mut s = State::new(7);
        s.pending.clear();
        s.apply(Msg::Loaded(vec!["acme/widgets".into(), "acme/api".into()]));
        s.apply(Msg::Gh(Some(vec!["Acme/API".into(), "acme/docs".into()])));
        s
    }

    fn typed(s: &mut State, t: &str) {
        for c in t.chars() {
            s.apply(Msg::Type(Some(c)));
        }
    }

    #[test]
    fn candidates_merge_and_filter() {
        let mut s = st();
        assert_eq!(s.rows(), ["acme/api", "acme/docs", "acme/widgets"]);
        typed(&mut s, "WID");
        assert_eq!(s.rows(), ["acme/widgets"]);
        s.apply(Msg::Back);
        assert!(s.filter.is_empty());
        // a typed exact owner/name that is not listed is offered as is
        typed(&mut s, "acme/new-thing");
        assert_eq!(s.rows(), ["acme/new-thing"]);
    }

    #[test]
    fn one_repo_goes_straight_to_the_prompt() {
        let mut s = st();
        s.apply(Msg::Sel(2));
        s.apply(Msg::Enter);
        assert_eq!(
            (s.step, s.marked.clone()),
            (Step::Prompt, vec!["acme/widgets".to_string()])
        );
        s.apply(Msg::Enter);
        assert_eq!(s.error.as_deref(), Some("Type a prompt first"));
        typed(&mut s, "fix it");
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Starting);
        assert_eq!(
            s.pending,
            [Job::Start(LocalStart {
                project: 7,
                repos: vec!["acme/widgets".into()],
                cwd: "acme/widgets".into(),
                prompt: "fix it".into(),
            })]
        );
    }

    #[test]
    fn several_repos_ask_for_the_working_folder() {
        let mut s = st();
        s.apply(Msg::Mark); // acme/api
        s.apply(Msg::Sel(2));
        s.apply(Msg::Mark); // acme/widgets
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Cwd);
        s.apply(Msg::Sel(1));
        s.apply(Msg::Enter);
        typed(&mut s, "go");
        let r = s.request().unwrap();
        assert_eq!(r.repos, ["acme/api", "acme/widgets"]);
        assert_eq!(r.cwd, "acme/widgets");
        // back walks the steps: prompt -> working folder -> repositories
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Cwd);
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Repos);
        assert_eq!(s.marked.len(), 2);
        // Space unmarks
        s.apply(Msg::Mark);
        assert_eq!(s.marked, ["acme/api"]);
    }

    #[test]
    fn a_space_marks_and_never_filters() {
        let mut s = st();
        s.apply(Msg::Type(Some(' ')));
        assert_eq!(
            (s.filter.as_str(), s.marked.clone()),
            ("", vec!["acme/api".to_string()])
        );
        s.apply(Msg::Paste(" acme/ docs ".into()));
        assert_eq!(s.filter, "acme/docs");
        // the prompt keeps its spaces
        s.step = Step::Prompt;
        typed(&mut s, "a b");
        assert_eq!(s.prompt, "a b");
    }

    #[test]
    fn gh_missing_is_said_not_fatal() {
        let mut s = State::new(1);
        s.apply(Msg::Gh(None));
        assert!(s.gh_missing && !s.loading_gh && s.loading_local);
    }
}
