//! Subscriptions (docs/design/tui/05-lanes.md L13): list, create, edit, pause and remove
//! subscriptions. Opened with `S` in the lanes, Ctrl+K "lanes: subscriptions" and a
//! project's context menu.
//!
//! A PR subscription follows the open PRs of one repository that pass its filters (label,
//! author, drafts, base branch); with the condition "ready to merge" (approved, required
//! checks green, mergeable, not a draft) each PR that becomes ready is filed as a watched-PR
//! activity in the project and announced once. The guided form: the repository (the same
//! suggestions as the local-session flow: checked out first, then preferences, then
//! GitHub), then one of its labels (`gh label list`), then the filters.
//!
//! Two more conditions file other rows: "review requested from me" (watched PRs that need
//! the user until the review is on them) and "issues assigned to me" (issue rows).
//!
//! The config's `[[subscription]]` entries are listed too (read-only: Settings edits them).
//! Every read and write runs off the loop ([`Job`]); polling is the desktop's, never here.
use super::Msg as Lanes;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::{ConfigSubLine, RepoCand, Store};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::onboard::pick::fuzzy_score;
use neil_core::project::ProjectId;
use neil_storage::{CONDITIONS, DRAFT_MODES, PrSubRow};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;

pub const ID: &str = "lanes.subs";

/// Poll intervals offered, in minutes.
const EVERY_MIN: [u64; 7] = [1, 2, 5, 10, 15, 30, 60];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    List,
    Load(ProjectId),
    Gh,
    Labels(String),
    Save(Box<PrSubRow>),
    Remove(i64),
    Pause(i64, bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Repo,
    Label,
    Fields,
}

/// Rows of the [`Step::Fields`] page, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Repo,
    Label,
    Author,
    Draft,
    Base,
    Condition,
    Every,
    Notify,
}

pub const FIELDS: [Field; 8] = [
    Field::Repo,
    Field::Label,
    Field::Author,
    Field::Draft,
    Field::Base,
    Field::Condition,
    Field::Every,
    Field::Notify,
];

/// The new/edit form.
#[derive(Debug, Default)]
pub struct Form {
    pub row: PrSubRow,
    pub step: Step,
    pub filter: String,
    pub cands: Vec<RepoCand>,
    pub loading_local: bool,
    pub loading_gh: bool,
    /// The repository's labels (`None`: loading; `Err`: type it).
    pub labels: Option<Result<Vec<String>, String>>,
    pub sel: usize,
    pub field: usize,
}

#[derive(Debug, Default)]
pub struct State {
    /// The project a new subscription files into (the selected one when opened).
    pub project: Option<ProjectId>,
    /// `None`: loading.
    pub subs: Option<Result<Vec<PrSubRow>, String>>,
    pub config: Vec<ConfigSubLine>,
    pub sel: usize,
    /// Asking `y` before removing this one.
    pub confirm: Option<i64>,
    pub form: Option<Form>,
    pub note: String,
    pub error: Option<String>,
    /// Jobs not yet handed to a runner (tests drain them).
    pub pending: Vec<Job>,
    pub list: Rc<ListState>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Open the view; a new subscription files into this project.
    Open(Option<ProjectId>),
    Listed(Result<Vec<PrSubRow>, String>, Vec<ConfigSubLine>),
    Loaded(Vec<RepoCand>),
    Gh(Option<Vec<String>>),
    Labels(String, Result<Vec<String>, String>),
    /// A save, remove or pause finished.
    Wrote(Result<String, String>),
    Sel(usize),
    New,
    Edit,
    Pause,
    Delete,
    Confirm(bool),
    Enter,
    /// `→`/`←`/Space on a field: the next (`true`) or previous choice.
    Cycle(bool),
    Back,
    Type(Option<char>),
    Paste(String),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Subs(m))
}

fn fuzzy(f: &str, items: &[String]) -> Vec<String> {
    if f.trim().is_empty() {
        return items.to_vec();
    }
    let mut v: Vec<(i64, usize, &String)> = (items.iter().enumerate())
        .filter_map(|(i, x)| fuzzy_score(f, x).map(|s| (s, i, x)))
        .collect();
    v.sort_by_key(|(s, i, _)| (std::cmp::Reverse(*s), *i));
    v.into_iter().map(|(_, _, x)| x.clone()).collect()
}

fn typed_slug(t: &str) -> Option<String> {
    let t = t.trim();
    let (o, n) = t.split_once('/')?;
    neil_core::checkout::parse_remote(&format!("https://github.com/{o}/{n}")).map(|_| t.to_string())
}

/// `every_secs` as words.
pub fn every_words(secs: u64) -> String {
    match secs {
        s if s % 3600 == 0 => format!("{} h", s / 3600),
        s if s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// What the filters keep, one line: `label merge-ready · by alice · into main · no drafts`.
pub fn filters_line(r: &PrSubRow) -> String {
    let mut v = vec![];
    if !r.label.is_empty() {
        v.push(format!("label {}", r.label));
    }
    if !r.author.is_empty() {
        v.push(format!("by {}", r.author));
    }
    if !r.base.is_empty() {
        v.push(format!("into {}", r.base));
    }
    v.push(draft_words(&r.draft).into());
    v.join(" · ")
}

fn draft_words(d: &str) -> &'static str {
    match d {
        "any" => "drafts too",
        "only" => "drafts only",
        _ => "no drafts",
    }
}

fn condition_words(c: &str) -> &'static str {
    match c {
        "open" => "every open PR",
        "review" => "review requested from me",
        "assigned" => "issues assigned to me",
        _ => "ready to merge",
    }
}

impl Form {
    fn new(row: PrSubRow) -> Self {
        Self {
            row,
            loading_local: true,
            loading_gh: true,
            ..Default::default()
        }
    }

    /// Repository rows: the suggestions that match, then the typed `owner/name`.
    pub fn repo_rows(&self) -> Vec<String> {
        let all: Vec<String> = self.cands.iter().map(|c| c.slug.clone()).collect();
        let mut v = fuzzy(&self.filter, &all);
        if let Some(t) = typed_slug(&self.filter)
            && !v.iter().any(|x| x.eq_ignore_ascii_case(&t))
        {
            v.push(t);
        }
        v
    }

    /// Label rows: "any label" first, the labels that match, then the typed one.
    pub fn label_rows(&self) -> Vec<String> {
        let all = match &self.labels {
            Some(Ok(v)) => v.clone(),
            _ => vec![],
        };
        let mut v = vec![String::new()];
        v.extend(fuzzy(&self.filter, &all));
        let t = self.filter.trim();
        // A typed label is offered when GitHub's list cannot help (unreadable or no match).
        let known = matches!(self.labels, Some(Ok(_))) && v.len() > 1;
        if !t.is_empty() && !known && !v.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            v.push(t.to_string());
        }
        v
    }

    fn rows_len(&self) -> usize {
        match self.step {
            Step::Repo => self.repo_rows().len(),
            Step::Label => self.label_rows().len(),
            Step::Fields => FIELDS.len(),
        }
    }

    fn add(&mut self, v: impl IntoIterator<Item = RepoCand>) {
        for c in v {
            let slug = c.slug.trim().to_string();
            if slug.is_empty() {
                continue;
            }
            match (self.cands.iter_mut()).find(|x| x.slug.eq_ignore_ascii_case(&slug)) {
                Some(x) => x.kind = x.kind.min(c.kind),
                None => self.cands.push(RepoCand::new(slug, c.kind)),
            }
        }
        self.cands.sort_by_key(|c| c.kind);
    }

    fn text_field(&mut self) -> Option<&mut String> {
        match FIELDS.get(self.field)? {
            Field::Author => Some(&mut self.row.author),
            Field::Base => Some(&mut self.row.base),
            Field::Label => Some(&mut self.row.label),
            _ => None,
        }
    }

    fn cycle(&mut self, fwd: bool) {
        let next = |all: &[&str], cur: &str| -> String {
            let i = all.iter().position(|x| *x == cur).unwrap_or(0);
            let n = all.len();
            all[if fwd { (i + 1) % n } else { (i + n - 1) % n }].to_string()
        };
        match FIELDS.get(self.field) {
            Some(Field::Draft) => self.row.draft = next(&DRAFT_MODES, &self.row.draft),
            Some(Field::Condition) => self.row.condition = next(&CONDITIONS, &self.row.condition),
            Some(Field::Every) => {
                let m = self.row.every_secs / 60;
                let i = EVERY_MIN.iter().position(|x| *x >= m).unwrap_or(2);
                let n = EVERY_MIN.len();
                let j = if fwd {
                    (i + 1).min(n - 1)
                } else {
                    i.saturating_sub(1)
                };
                self.row.every_secs = EVERY_MIN[j] * 60;
            }
            Some(Field::Notify) => self.row.notify = !self.row.notify,
            _ => {}
        }
    }
}

impl State {
    pub fn new(project: Option<ProjectId>) -> Self {
        Self {
            project,
            pending: vec![Job::List],
            ..Default::default()
        }
    }

    pub fn selected(&self) -> Option<&PrSubRow> {
        match &self.subs {
            Some(Ok(v)) => v.get(self.sel),
            _ => None,
        }
    }

    fn list_len(&self) -> usize {
        let n = match &self.subs {
            Some(Ok(v)) => v.len(),
            _ => 0,
        };
        n + self.config.len()
    }

    fn open_form(&mut self, row: PrSubRow) {
        let editing = row.id != 0;
        let project = row.project_id;
        let mut f = Form::new(row);
        if editing {
            f.step = Step::Fields;
            f.loading_local = false;
            f.loading_gh = false;
        } else {
            self.pending.extend([Job::Load(project), Job::Gh]);
        }
        self.form = Some(f);
        self.error = None;
        self.list.follow();
    }

    /// One message on the state (no app needed: the tests drive it directly).
    pub fn apply(&mut self, m: Msg) {
        match m {
            Msg::Open(_) => {}
            Msg::Listed(r, config) => {
                self.subs = Some(r);
                self.config = config;
                self.sel = self.sel.min(self.list_len().saturating_sub(1));
            }
            Msg::Loaded(v) => {
                if let Some(f) = self.form.as_mut() {
                    f.loading_local = false;
                    f.add(v);
                }
            }
            Msg::Gh(v) => {
                if let Some(f) = self.form.as_mut() {
                    f.loading_gh = false;
                    f.add(
                        v.unwrap_or_default()
                            .into_iter()
                            .map(|s| RepoCand::new(s, crate::views::home::store::RepoKind::Other)),
                    );
                }
            }
            Msg::Labels(repo, r) => {
                if let Some(f) = self.form.as_mut()
                    && f.row.repo == repo
                {
                    f.labels = Some(r);
                }
            }
            Msg::Wrote(r) => match r {
                Ok(line) => {
                    self.note = line;
                    self.error = None;
                    self.form = None;
                    self.confirm = None;
                    self.pending.push(Job::List);
                }
                Err(e) => self.error = Some(e),
            },
            Msg::Sel(i) => match self.form.as_mut() {
                Some(f) if f.step == Step::Fields => f.field = i.min(FIELDS.len() - 1),
                Some(f) => f.sel = i.min(f.rows_len().saturating_sub(1)),
                None => self.sel = i.min(self.list_len().saturating_sub(1)),
            },
            Msg::New => match self.project {
                Some(p) => self.open_form(PrSubRow {
                    project_id: p,
                    ..Default::default()
                }),
                None => self.error = Some("Create a project first: press n in the lanes".into()),
            },
            Msg::Edit => match self.selected().cloned() {
                Some(r) => self.open_form(r),
                None if self.sel < self.list_len() => {
                    self.note = "Config subscriptions are edited in Settings (Ctrl+K settings, Subscriptions).".into();
                }
                None => {}
            },
            Msg::Pause => {
                if let Some(r) = self.selected() {
                    self.pending.push(Job::Pause(r.id, !r.paused));
                }
            }
            Msg::Delete => self.confirm = self.selected().map(|r| r.id),
            Msg::Confirm(yes) => {
                if let Some(id) = self.confirm.take()
                    && yes
                {
                    self.pending.push(Job::Remove(id));
                }
            }
            Msg::Enter => self.enter(),
            Msg::Cycle(fwd) => {
                if let Some(f) = self.form.as_mut()
                    && f.step == Step::Fields
                {
                    match FIELDS[f.field] {
                        Field::Repo if fwd => {
                            f.step = Step::Repo;
                            f.filter.clear();
                            f.sel = 0;
                            if f.cands.is_empty() {
                                f.loading_local = true;
                                f.loading_gh = true;
                                self.pending.extend([Job::Load(f.row.project_id), Job::Gh]);
                            }
                        }
                        Field::Label if fwd => {
                            f.step = Step::Label;
                            f.filter.clear();
                            f.sel = 0;
                            if f.labels.is_none() {
                                self.pending.push(Job::Labels(f.row.repo.clone()));
                            }
                        }
                        _ => f.cycle(fwd),
                    }
                }
            }
            Msg::Back => self.back(),
            Msg::Type(c) => {
                let Some(f) = self.form.as_mut() else { return };
                let t = match f.step {
                    Step::Fields => match f.text_field() {
                        Some(t) => t,
                        None => return,
                    },
                    _ => &mut f.filter,
                };
                match c {
                    Some(' ') => {}
                    Some(c) if t.len() < 100 => t.push(c),
                    Some(_) => {}
                    None => {
                        t.pop();
                    }
                }
                if f.step != Step::Fields {
                    f.sel = 0;
                }
            }
            Msg::Paste(p) => {
                for c in p.chars().filter(|c| !c.is_control() && !c.is_whitespace()) {
                    self.apply(Msg::Type(Some(c)));
                }
            }
        }
    }

    fn enter(&mut self) {
        let Some(f) = self.form.as_mut() else {
            self.apply(Msg::Edit);
            return;
        };
        match f.step {
            Step::Repo => {
                let Some(r) = f.repo_rows().get(f.sel).cloned() else {
                    return;
                };
                if !r.eq_ignore_ascii_case(&f.row.repo) {
                    f.labels = None;
                    f.row.label.clear();
                }
                f.row.repo = r;
                f.step = Step::Label;
                f.filter.clear();
                f.sel = 0;
                if f.labels.is_none() {
                    self.pending.push(Job::Labels(f.row.repo.clone()));
                }
            }
            Step::Label => {
                f.row.label = f.label_rows().get(f.sel).cloned().unwrap_or_default();
                f.step = Step::Fields;
                f.filter.clear();
                f.field = FIELDS.iter().position(|x| *x == Field::Author).unwrap_or(0);
            }
            Step::Fields => {
                let mut row = f.row.clone();
                for t in [&mut row.label, &mut row.author, &mut row.base] {
                    *t = t.trim().to_string();
                }
                match row.validate() {
                    Ok(()) => self.pending.push(Job::Save(Box::new(row))),
                    Err(e) => self.error = Some(e),
                }
            }
        }
    }

    fn back(&mut self) {
        if self.confirm.take().is_some() {
            return;
        }
        let Some(f) = self.form.as_mut() else { return };
        if !f.filter.is_empty() && f.step != Step::Fields {
            f.filter.clear();
            f.sel = 0;
            return;
        }
        self.error = None;
        match (f.step, f.row.id != 0) {
            (Step::Fields, false) => f.step = Step::Label,
            (Step::Label, false) => f.step = Step::Repo,
            (Step::Repo | Step::Label, true) => f.step = Step::Fields,
            _ => self.form = None,
        }
    }

    /// Whether `Esc` closes the whole view (nothing inside to step back from).
    fn closes(&self) -> bool {
        self.form.is_none() && self.confirm.is_none()
    }
}

/// Opens the view; a new subscription files into `project`.
pub fn open(app: &mut App, project: Option<ProjectId>) {
    app.lanes.subs = Some(State::new(project));
    run_pending(app);
}

fn run_pending(app: &mut App) {
    let Some(st) = app.lanes.subs.as_mut() else {
        return;
    };
    let Some(s) = app.home.store.clone() else {
        for j in std::mem::take(&mut st.pending) {
            let m = match j {
                Job::List => Msg::Listed(Err("no store to list subscriptions".into()), vec![]),
                Job::Load(_) => Msg::Loaded(vec![]),
                Job::Gh => Msg::Gh(None),
                Job::Labels(r) => Msg::Labels(r, Err("no store to list labels".into())),
                _ => Msg::Wrote(Err("subscriptions are not available here".into())),
            };
            st.apply(m);
        }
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
        Job::List => send(Msg::Listed(s.pr_subs(), s.config_subs())),
        Job::Load(p) => send(Msg::Loaded(s.local_repos(p))),
        Job::Gh => send(Msg::Gh(s.gh_repos())),
        Job::Labels(r) => {
            let v = s.repo_labels(&r);
            send(Msg::Labels(r, v));
        }
        Job::Save(row) => {
            let new = row.id == 0;
            let r = s.pr_sub_save(&row).map(|_| {
                let what = format!("{} · {}", row.repo, condition_words(&row.condition));
                match new {
                    true => format!("Subscribed: {what} (first check within a minute)"),
                    false => format!("Saved: {what}"),
                }
            });
            send(Msg::Wrote(r));
        }
        Job::Remove(id) => send(Msg::Wrote(
            s.pr_sub_remove(id).map(|_| "Subscription removed".into()),
        )),
        Job::Pause(id, p) => send(Msg::Wrote(s.pr_sub_pause(id, p).map(|_| {
            match p {
                true => "Paused",
                false => "Resumed",
            }
            .into()
        }))),
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut crate::rt::Fx) {
    match m {
        Msg::Open(p) => {
            app.lanes.picker = None;
            app.lanes.menu = None;
            open(app, p);
            return;
        }
        Msg::Back if app.lanes.subs.as_ref().is_some_and(State::closes) => {
            app.lanes.subs = None;
            return;
        }
        _ => {}
    }
    if let Some(s) = app.lanes.subs.as_mut() {
        s.apply(m);
    }
    run_pending(app);
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.subs.as_ref()?;
    // V4: `y` or the commit key answers the confirm; any other key cancels it.
    if s.confirm.is_some() {
        return Some(wrap(Msg::Confirm(super::confirms(k))));
    }
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let m = match &s.form {
        None => {
            let len = s.list_len();
            match k.code {
                KeyCode::Esc => Msg::Back,
                KeyCode::Enter | KeyCode::Char('e') => Msg::Enter,
                KeyCode::Char('n') => Msg::New,
                KeyCode::Char('p') => Msg::Pause,
                KeyCode::Char('d') | KeyCode::Delete => Msg::Delete,
                KeyCode::Up | KeyCode::Char('k') => Msg::Sel(s.sel.saturating_sub(1)),
                KeyCode::Down | KeyCode::Char('j') => {
                    Msg::Sel((s.sel + 1).min(len.saturating_sub(1)))
                }
                _ => return None,
            }
        }
        Some(f) => {
            let len = f.rows_len();
            let cur = if f.step == Step::Fields {
                f.field
            } else {
                f.sel
            };
            match (k.code, f.step) {
                (KeyCode::Esc, _) => Msg::Back,
                (KeyCode::Enter, _) => Msg::Enter,
                (KeyCode::Up, _) => Msg::Sel(cur.saturating_sub(1)),
                (KeyCode::Down | KeyCode::Tab, _) => Msg::Sel((cur + 1).min(len.saturating_sub(1))),
                (KeyCode::BackTab, _) => Msg::Sel(cur.saturating_sub(1)),
                (KeyCode::Right, Step::Fields) => Msg::Cycle(true),
                (KeyCode::Left, Step::Fields) => Msg::Cycle(false),
                (KeyCode::Char(' '), Step::Fields)
                    if !matches!(FIELDS[f.field], Field::Author | Field::Base | Field::Label) =>
                {
                    Msg::Cycle(true)
                }
                (KeyCode::Backspace, _) => Msg::Type(None),
                (KeyCode::Char(c), _) => Msg::Type(Some(c)),
                _ => return None,
            }
        }
    };
    Some(wrap(m))
}

/// Whether typed or pasted text goes to the view.
pub fn takes_text(app: &App) -> bool {
    (app.lanes.subs.as_ref()).is_some_and(|s| s.form.is_some())
}

fn project_name(app: &App, p: ProjectId) -> String {
    (app.home.snap.projects.iter())
        .find(|x| x.id == p)
        .map_or_else(|| format!("project {p}"), |x| x.name.clone())
}

/// `● 2 ready` / `paused` / `! error` / `not checked yet`, and its role.
fn status_of(r: &PrSubRow) -> (String, (&'static str, Role)) {
    let ready = r.matches.iter().filter(|m| m.ready).count();
    if r.paused {
        return ("paused".into(), ("‖", Role::Muted));
    }
    if !r.last_error.is_empty() {
        return (r.last_error.clone(), ("!", Role::Danger));
    }
    if r.last_run.is_none() {
        return ("not checked yet".into(), ("○", Role::Muted));
    }
    let word = match r.condition.as_str() {
        "open" => "open",
        "review" => "to review",
        "assigned" => "assigned",
        _ => "ready",
    };
    match ready {
        0 => (format!("none {word}"), ("○", Role::Muted)),
        n => (format!("{n} {word}"), ("●", Role::Success)),
    }
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.subs.as_ref()?;
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let line = |t: String| -> Node<Root> { text(t).class("truncate shrink-0").into() };
    let list = |rows: Vec<(String, (&'static str, Role), String)>,
                sel: usize,
                typing: bool|
     -> Node<Root> {
        let rows = Rc::new(rows);
        let r2 = rows.clone();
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
        Node::leaf("grow", if typing { v.arrows_only() } else { v }).id(ID)
    };
    let mut body: Vec<Node<Root>> = vec![];
    let (title, keys) = match &s.form {
        None => {
            let mut rows = vec![];
            match &s.subs {
                None => body.push(muted("Loading subscriptions…".into())),
                Some(Err(e)) => body.push(
                    text(e.clone())
                        .class("text-danger truncate shrink-0")
                        .into(),
                ),
                Some(Ok(v)) => {
                    for r in v {
                        let (st, mark) = status_of(r);
                        let t = format!("{} · {}", r.repo, condition_words(&r.condition));
                        let d = format!("{} · {st}", project_name(app, r.project_id));
                        rows.push((t, mark, d));
                    }
                }
            }
            for c in &s.config {
                let mark = if c.enabled {
                    ("≡", Role::Muted)
                } else {
                    ("‖", Role::Muted)
                };
                let t = format!("{} · {} · {}", c.id, c.kind, c.what);
                rows.push((t, mark, "config: edit in Settings".into()));
            }
            if rows.is_empty() && s.subs.as_ref().is_some_and(Result::is_ok) {
                body.push(
                    text(
                        "No subscriptions yet. Press n to follow the PRs of a repository: \
                         pick it, pick a label, choose \"ready to merge\", and Neil files \
                         each ready PR in the project and tells you once.",
                    )
                    .class("text-muted grow")
                    .into(),
                );
            } else if !rows.is_empty() {
                body.push(list(rows, s.sel, false));
            }
            if let Some(r) = s.selected() {
                body.push(muted(format!(
                    "{} · every {}{}",
                    filters_line(r),
                    every_words(r.interval_secs()),
                    if r.notify { " · notifies" } else { "" }
                )));
                for m in r.matches.iter().take(3) {
                    let v = if m.ready {
                        "ready".to_string()
                    } else {
                        format!("not ready: {}", m.reasons)
                    };
                    body.push(muted(format!("  #{} {} — {v}", m.number, m.title)));
                }
            }
            if s.confirm.is_some() {
                body.push(
                    text(format!(
                        "Delete this subscription? Its activities stay. {}",
                        hints::confirm_words("deletes")
                    ))
                    .class("text-warning bold wrap shrink-0")
                    .into(),
                );
            }
            let keys = if s.confirm.is_some() {
                hints::SUBS_DELETE
            } else {
                hints::SUBS_LIST
            };
            ("Subscriptions".to_string(), keys)
        }
        Some(f) => {
            let pname = project_name(app, f.row.project_id);
            match f.step {
                Step::Repo => {
                    body.push(line(format!("Filter or owner/name: {}▏", f.filter)));
                    let rows: Vec<_> = (f.repo_rows().into_iter())
                        .map(|r| {
                            let d = match f.cands.iter().find(|c| c.slug == r).map(|c| c.kind) {
                                Some(crate::views::home::store::RepoKind::Checkout) => {
                                    "checked out"
                                }
                                Some(crate::views::home::store::RepoKind::Preferred) => "preferred",
                                Some(_) => "",
                                None => "typed",
                            };
                            (r, ("›", Role::Muted), d.to_string())
                        })
                        .collect();
                    if rows.is_empty() {
                        let say = if f.loading_local || f.loading_gh {
                            "Loading repositories…"
                        } else {
                            "No match — type the full owner/name"
                        };
                        body.push(text(say).class("text-muted grow").into());
                    } else {
                        body.push(list(rows, f.sel, true));
                    }
                    (
                        format!("New PR subscription · {pname} · repository"),
                        hints::SUBS_REPO,
                    )
                }
                Step::Label => {
                    body.push(line(format!("Filter or label: {}▏", f.filter)));
                    let rows: Vec<_> = (f.label_rows().into_iter())
                        .map(|l| {
                            if l.is_empty() {
                                ("(any label)".into(), ("›", Role::Muted), String::new())
                            } else {
                                (l, ("›", Role::Muted), String::new())
                            }
                        })
                        .collect();
                    body.push(list(rows, f.sel, true));
                    match &f.labels {
                        None => body.push(muted("Loading labels…".into())),
                        Some(Err(e)) => body.push(muted(e.clone())),
                        Some(Ok(_)) => {}
                    }
                    (
                        format!("PR subscription · {pname} · {} · label", f.row.repo),
                        hints::SUBS_LABEL,
                    )
                }
                Step::Fields => {
                    let r = &f.row;
                    let or_any = |t: &str, any: &str| {
                        if t.is_empty() {
                            any.to_string()
                        } else {
                            t.to_string()
                        }
                    };
                    let rows: Vec<_> = (FIELDS.iter().enumerate())
                        .map(|(i, fd)| {
                            let cursor = if i == f.field { "▏" } else { "" };
                            let (k, v, d) = match fd {
                                Field::Repo => ("Repository", r.repo.clone(), "→ change"),
                                Field::Label => (
                                    "Label",
                                    format!("{}{cursor}", or_any(&r.label, "any")),
                                    "→ pick",
                                ),
                                Field::Author => (
                                    "Author",
                                    format!("{}{cursor}", or_any(&r.author, "anyone")),
                                    "type a login",
                                ),
                                Field::Draft => {
                                    ("Drafts", draft_words(&r.draft).into(), "←→ change")
                                }
                                Field::Base => (
                                    "Base branch",
                                    format!("{}{cursor}", or_any(&r.base, "any")),
                                    "type a branch",
                                ),
                                Field::Condition => (
                                    "Condition",
                                    condition_words(&r.condition).into(),
                                    "←→ change",
                                ),
                                Field::Every => {
                                    ("Check every", every_words(r.every_secs), "←→ change")
                                }
                                Field::Notify => (
                                    "Notify",
                                    if r.notify { "once per PR" } else { "off" }.into(),
                                    "Space toggles",
                                ),
                            };
                            (format!("{k:<12} {v}"), ("›", Role::Muted), d.to_string())
                        })
                        .collect();
                    body.push(list(rows, f.field, true));
                    body.push(muted(
                        "Ready to merge = approved, required checks green, mergeable, not a draft."
                            .into(),
                    ));
                    let verb = if r.id == 0 { "New" } else { "Edit" };
                    (
                        format!("{verb} PR subscription · {pname} · {}", r.repo),
                        hints::SUBS_FORM,
                    )
                }
            }
        }
    };
    if let Some(e) = &s.error {
        body.push(
            text(e.clone())
                .class("text-danger truncate shrink-0")
                .into(),
        );
    } else if !s.note.is_empty() {
        body.push(muted(s.note.clone()));
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    body.push(muted(hints::fit(
        &[keys],
        usize::from(wd.saturating_sub(4)),
    )));
    let h = app.rows.saturating_sub(6).clamp(8, 20);
    Some(modal(
        &title,
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::home::store::RepoKind;

    fn st() -> State {
        let mut s = State::new(Some(3));
        s.pending.clear();
        s.apply(Msg::Listed(Ok(vec![]), vec![]));
        s
    }

    #[test]
    fn guided_create_picks_repo_label_and_saves() {
        let mut s = st();
        s.apply(Msg::New);
        assert_eq!(s.pending, [Job::Load(3), Job::Gh]);
        s.pending.clear();
        s.apply(Msg::Loaded(vec![RepoCand::new(
            "acme/widgets",
            RepoKind::Checkout,
        )]));
        s.apply(Msg::Gh(Some(vec!["acme/gears".into()])));
        assert_eq!(
            s.form.as_ref().unwrap().repo_rows(),
            ["acme/widgets", "acme/gears"]
        );
        s.apply(Msg::Enter);
        assert_eq!(s.pending, [Job::Labels("acme/widgets".into())]);
        s.pending.clear();
        s.apply(Msg::Labels(
            "acme/widgets".into(),
            Ok(vec!["bug".into(), "merge-ready".into()]),
        ));
        for c in "merge".chars() {
            s.apply(Msg::Type(Some(c)));
        }
        assert_eq!(s.form.as_ref().unwrap().label_rows(), ["", "merge-ready"]);
        s.apply(Msg::Sel(1));
        s.apply(Msg::Enter);
        let f = s.form.as_ref().unwrap();
        assert_eq!(
            (f.step, f.row.label.as_str()),
            (Step::Fields, "merge-ready")
        );
        assert_eq!(FIELDS[f.field], Field::Author);
        for c in "alice".chars() {
            s.apply(Msg::Type(Some(c)));
        }
        s.apply(Msg::Sel(3)); // Drafts
        s.apply(Msg::Cycle(true));
        s.apply(Msg::Sel(6)); // Check every: 5 -> 10 min
        s.apply(Msg::Cycle(true));
        s.apply(Msg::Enter);
        let Some(Job::Save(row)) = s.pending.first() else {
            panic!("{:?}", s.pending)
        };
        assert_eq!(
            (
                row.repo.as_str(),
                row.label.as_str(),
                row.author.as_str(),
                row.draft.as_str(),
                row.every_secs,
                row.project_id
            ),
            ("acme/widgets", "merge-ready", "alice", "any", 600, 3)
        );
        s.pending.clear();
        s.apply(Msg::Wrote(Ok("Subscribed".into())));
        assert!(s.form.is_none());
        assert_eq!(s.pending, [Job::List]);
    }

    #[test]
    fn typed_repo_and_back_steps() {
        let mut s = st();
        s.apply(Msg::New);
        s.apply(Msg::Loaded(vec![]));
        s.apply(Msg::Gh(None));
        for c in "acme/widgets".chars() {
            s.apply(Msg::Type(Some(c)));
        }
        assert_eq!(s.form.as_ref().unwrap().repo_rows(), ["acme/widgets"]);
        s.apply(Msg::Enter);
        assert_eq!(s.form.as_ref().unwrap().step, Step::Label);
        s.apply(Msg::Back);
        assert_eq!(s.form.as_ref().unwrap().step, Step::Repo);
        s.apply(Msg::Back);
        assert!(s.form.is_none());
        assert!(s.closes());
    }

    #[test]
    fn edit_pause_delete_and_no_project() {
        let mut s = st();
        let row = PrSubRow {
            id: 9,
            project_id: 3,
            repo: "acme/widgets".into(),
            ..Default::default()
        };
        s.apply(Msg::Listed(Ok(vec![row]), vec![]));
        s.apply(Msg::Enter);
        assert_eq!(s.form.as_ref().unwrap().step, Step::Fields);
        s.apply(Msg::Back);
        assert!(s.form.is_none());
        s.pending.clear();
        s.apply(Msg::Pause);
        assert_eq!(s.pending, [Job::Pause(9, true)]);
        s.pending.clear();
        s.apply(Msg::Delete);
        s.apply(Msg::Confirm(true));
        assert_eq!(s.pending, [Job::Remove(9)]);
        let mut n = State::new(None);
        n.apply(Msg::New);
        assert!(n.error.is_some() && n.form.is_none());
    }
}
