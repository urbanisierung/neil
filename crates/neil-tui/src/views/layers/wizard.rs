//! New session (plan 4.3; lane S4a): the wizard of `neil_ui::wizard`, one step at a time.
//!
//! The logic is the GUI's: [`WizardRun`] (`check`, `submit`, `back`, `repo_rows`,
//! `dir_rows`) over `neil_core` wizard definitions; this module is the terminal shell around
//! it. Enter submits a step, Esc / Backspace on an empty field goes back (Esc on the first
//! step closes), Up/Down choose a row, Tab completes a folder, Alt+P picks the profile and
//! Alt+G a group (both over [`crate::ui::select`]). Legacy-terminal keys only (H7).
//!
//! No I/O on the loop thread (H3): the repository search and folder listing run through
//! [`Hooks`] (the app's runtime) and answer with a [`Msg`]; stale answers are dropped.
//!
//! Seams until the app wires them (not this lane's files): `lu.wizard.cfg` (the config; the
//! app sets it from its handle), `lu.wizard.hooks` (runtime + waker + `find_repos`), and
//! `lu.wizard.started` (finished requests as `Cmd::Spawn`, what the GUI reducer emits, for the action
//! dispatcher to run; `Action` has no variant that carries a whole request). `neil_ui` has no
//! `Action` for it, so nothing is pushed to `lu.pending`.
use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use crate::rt::wake::Waker;
use crate::rt::{Fx, RtMsg};
use crate::rt::{MouseAct, MouseIn};
use crate::ui::select::{Item, Pick, Select};
use crate::ui::vlist::{ListState, RowFn, VList};
use crate::ui::{Node, RenderCx, Role, Widget};
use crate::{App, Msg as RootMsg};
use neil_core::config::{Config, Wizard};
use neil_core::onboard::pick::{Found, Source};
use neil_ui::actions::Cmd;
use neil_ui::handle::FindReposFn;
use neil_ui::wizard::{
    FOUND_MAX, InputCheck, ROWS_SHOWN, RepoTag, SEARCH_DEBOUNCE_MS, SEARCH_MIN_CHARS,
    WizardProgress, WizardRun, field_label, is_dir_step, is_repo_step,
};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Position, Rect};
use ratatui::style::Modifier;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Where blocking work runs and how its answer gets back (the app's `Jobs`, in pieces).
#[derive(Clone)]
pub struct Hooks {
    pub rt: tokio::runtime::Handle,
    pub wake: Waker<RootMsg>,
    /// `AppHandle::find_repos` (`None`: configured repositories only).
    pub find: Option<Arc<FindReposFn>>,
    /// Quiet time after the last key before the search runs.
    pub debounce: Duration,
}

impl Hooks {
    pub fn new(rt: tokio::runtime::Handle, wake: Waker<RootMsg>) -> Self {
        Self {
            rt,
            wake,
            find: None,
            debounce: Duration::from_millis(SEARCH_DEBOUNCE_MS),
        }
    }
    fn after(&self, m: Msg) {
        let (w, d) = (self.wake.clone(), self.debounce);
        self.rt.spawn(neil_core::task::boxed(async move {
            tokio::time::sleep(d).await;
            w.send(wrap(m));
        }));
    }
    fn blocking(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let w = self.wake.clone();
        self.rt.spawn_blocking(neil_core::task::blocking(move || {
            w.send(wrap(f()));
        }));
    }
}

fn wrap(m: Msg) -> RootMsg {
    RootMsg::Layer(super::Msg::Wizard(m))
}

enum Picker {
    Profile(Select, Vec<String>),
    Group(Select),
}

#[derive(Default)]
pub struct State {
    /// The config the wizard reads (seam: the app sets it).
    pub cfg: Arc<Config>,
    pub hooks: Option<Hooks>,
    /// Wizard to open (`None`: the first `spawn` wizard).
    pub wizard_id: Option<String>,
    /// The active profile new sessions run as (`""`: the orchestrator's).
    pub profile: String,
    pub recent_repos: neil_ui::recents::Recents,
    pub recent_dirs: Vec<String>,
    /// Finished requests the dispatcher has not taken yet.
    pub started: Vec<Cmd>,
    run: Option<WizardRun>,
    input: String,
    /// Rows of the picker under the field (repositories, folders or choices) and the
    /// highlight in them.
    rows: Vec<(String, RepoTag)>,
    choice: usize,
    list: Rc<ListState>,
    check: Option<InputCheck>,
    /// Text of the last refusal (`submit` / spawn path words).
    refused: Option<String>,
    seq: u64,
    picker: Option<Picker>,
}

impl State {
    /// The step being asked (0-based); `None` when nothing is open.
    pub fn step(&self) -> Option<usize> {
        self.run.as_ref().map(|r| r.step)
    }
    pub fn input(&self) -> &str {
        &self.input
    }
    /// Labels of the rows under the field.
    pub fn row_labels(&self) -> Vec<&str> {
        self.rows.iter().map(|(s, _)| s.as_str()).collect()
    }
    pub fn highlight(&self) -> usize {
        self.choice
    }
    pub fn run(&self) -> Option<&WizardRun> {
        self.run.as_ref()
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    /// The quiet time after typing `seq` is over: start the repository search.
    Debounced(u64),
    /// Search results for a query.
    Found(String, Vec<Found>),
    /// A click on row `i` of the list under the field.
    Row(usize),
    /// A click on row `i` of the open picker.
    PickRow(usize),
    /// Wheel notches (positive down): `Down` / `Up` keys.
    Wheel(i32),
    /// Folder rows and check for the text of `seq` (made off the loop).
    Rows {
        seq: u64,
        rows: Vec<(String, RepoTag)>,
        check: InputCheck,
    },
}

fn wiz<'a>(cfg: &'a Config, run: &WizardRun) -> Option<&'a Wizard> {
    cfg.wizard.iter().find(|w| w.id == run.id)
}

fn fresh(st: &State, w: &Wizard, profile: Option<String>) -> WizardRun {
    let mut run = WizardRun::start(w);
    let p = profile.unwrap_or_else(|| st.profile.clone());
    run.profile = Some(p.clone()).filter(|p| !p.is_empty());
    run.recent = neil_ui::recents::for_profile(&st.recent_repos, &p);
    run.checkouts = st
        .cfg
        .repos
        .iter()
        .filter_map(|r| Some((r.slug.to_string(), r.path.clone()?.into())))
        .collect();
    run.recent_dirs = st.recent_dirs.clone();
    run.skip_hidden(w, &st.cfg);
    run
}

pub fn opened(app: &mut App, _fx: &mut Fx) {
    let st = &mut app.lu.wizard;
    st.input.clear();
    st.picker = None;
    st.refused = None;
    st.run = None;
    let cfg = st.cfg.clone();
    let w = match &st.wizard_id {
        Some(id) => cfg.wizard.iter().find(|w| w.id == *id),
        None => cfg.wizard.iter().find(|w| w.run == "spawn"),
    };
    if let Some(w) = w {
        st.run = Some(fresh(st, w, None));
    }
    refresh(app);
}

/// Recomputes rows and the check for the text as it is; asks for off-loop work.
fn refresh(app: &mut App) {
    let st = &mut app.lu.wizard;
    let cfg = st.cfg.clone();
    st.seq += 1;
    st.refused = None;
    let seq = st.seq;
    let Some(run) = st.run.as_ref() else {
        st.rows.clear();
        return;
    };
    let Some(w) = wiz(&cfg, run) else {
        st.rows.clear();
        return;
    };
    let typed = st.input.clone();
    let t = typed.trim();
    if is_dir_step(w, run.step) {
        // Listing folders and `is_dir` touch the disk: off the loop.
        if t.is_empty() {
            st.rows = run.dir_rows("");
            st.check = Some(run.check(w, &cfg, ""));
        } else {
            st.rows.clear();
            st.check = None;
            if let Some(h) = &st.hooks {
                let run = run.clone();
                let cfg = cfg.clone();
                let typed = typed.clone();
                h.blocking(move || {
                    let (rows, check) = match wiz(&cfg, &run) {
                        Some(w) => (run.dir_rows(&typed), run.check(w, &cfg, &typed)),
                        None => (vec![], InputCheck::Ok),
                    };
                    Msg::Rows { seq, rows, check }
                });
            }
        }
    } else if is_repo_step(w, run.step) {
        st.rows = run.repo_rows(w, &cfg, &typed);
        st.check = Some(run.check(w, &cfg, &typed));
        let wants = t.chars().count() >= SEARCH_MIN_CHARS
            && run.found_for != t
            && run.searching.as_deref() != Some(t);
        if let (true, Some(h)) = (wants, &st.hooks)
            && h.find.is_some()
        {
            h.after(Msg::Debounced(seq));
        }
    } else {
        st.rows = run
            .matches(w, &cfg, &typed)
            .into_iter()
            .map(|s| (s, RepoTag::Configured))
            .filter(|_| run.current(w, &cfg).is_some_and(|v| v.kind == "choice"))
            .collect();
        st.check = Some(run.check(w, &cfg, &typed));
    }
    st.choice = st.choice.min(st.rows.len().saturating_sub(1));
    st.list.follow();
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Key(k) => on_key(app, &k, fx),
        Msg::Paste(s) => {
            let st = &mut app.lu.wizard;
            if st.picker.is_none() && st.run.is_some() {
                st.input.push_str(&s);
                st.choice = 0;
                refresh(app);
            }
        }
        Msg::Debounced(g) => {
            let st = &mut app.lu.wizard;
            if g != st.seq {
                return;
            }
            let (Some(h), Some(run)) = (st.hooks.clone(), st.run.as_mut()) else {
                return;
            };
            let Some(find) = h.find.clone() else { return };
            let q = st.input.trim().to_string();
            if run.found_for == q || run.searching.as_deref() == Some(q.as_str()) {
                return;
            }
            run.searching = Some(q.clone());
            h.blocking(move || {
                let hits = find(&q);
                Msg::Found(q, hits)
            });
        }
        Msg::Found(q, hits) => {
            let st = &mut app.lu.wizard;
            let typed = st.input.trim().to_string();
            let Some(run) = st.run.as_mut() else { return };
            if run.searching.as_deref() == Some(q.as_str()) {
                run.searching = None;
            }
            if typed != q {
                return;
            }
            run.found_for = q;
            for f in &hits {
                if let Some(p) = &f.path {
                    run.checkouts.insert(f.slug.to_string(), p.clone());
                }
            }
            run.found = hits
                .into_iter()
                .take(FOUND_MAX)
                .map(|f| {
                    let tag = match f.source {
                        Source::Local => RepoTag::Local,
                        Source::GitHub => RepoTag::GitHub,
                    };
                    (f.slug.to_string(), tag)
                })
                .collect();
            // Same text: rows change, the highlight does not move.
            let (choice, seq) = (st.choice, st.seq);
            refresh(app);
            let st = &mut app.lu.wizard;
            st.seq = seq;
            st.choice = choice.min(st.rows.len().saturating_sub(1));
        }
        Msg::Row(i) => click_row(app, i, fx),
        Msg::PickRow(i) => {
            if let Some(Picker::Profile(s, _) | Picker::Group(s)) = app.lu.wizard.picker.as_mut() {
                s.highlight_row(i);
                picker_key(app, &KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
        }
        Msg::Wheel(n) => {
            let code = if n < 0 { KeyCode::Up } else { KeyCode::Down };
            for _ in 0..n.unsigned_abs() {
                on_key(app, &KeyEvent::new(code, KeyModifiers::NONE), fx);
            }
        }
        Msg::Rows { seq, rows, check } => {
            let st = &mut app.lu.wizard;
            if seq == st.seq {
                st.rows = rows;
                st.check = Some(check);
                st.choice = st.choice.min(st.rows.len().saturating_sub(1));
            }
        }
    }
}

/// A click on a row: the highlight moves there, then what `Enter` does (`Right` on the
/// folder step, whose Enter takes the typed path). The last step only highlights: starting
/// the session stays on `Enter`.
fn click_row(app: &mut App, i: usize, fx: &mut Fx) {
    let st = &mut app.lu.wizard;
    if st.picker.is_some() || i >= st.rows.len() {
        return;
    }
    st.choice = i;
    st.list.follow();
    let cfg = st.cfg.clone();
    let Some(run) = st.run.as_ref() else { return };
    let Some(w) = wiz(&cfg, run) else { return };
    if run.step + 1 >= w.steps.len() {
        return;
    }
    if is_dir_step(w, run.step) {
        complete(app, true);
    } else {
        submit(app, fx);
    }
}

fn close(app: &mut App, fx: &mut Fx) {
    app.rt(RtMsg::CloseLayer, fx);
}

fn on_key(app: &mut App, k: &KeyEvent, fx: &mut Fx) {
    if app.lu.wizard.picker.is_some() {
        return picker_key(app, k);
    }
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    match k.code {
        KeyCode::Esc => back(app, fx, true),
        KeyCode::Backspace => {
            let st = &mut app.lu.wizard;
            if st.input.pop().is_some() {
                st.choice = 0;
                refresh(app);
            } else {
                back(app, fx, false);
            }
        }
        KeyCode::Enter => submit(app, fx),
        KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
            let st = &mut app.lu.wizard;
            let last = st.rows.len().saturating_sub(1);
            st.choice = match k.code {
                KeyCode::Up => st.choice.saturating_sub(1),
                KeyCode::Down => (st.choice + 1).min(last),
                KeyCode::PageUp => st.choice.saturating_sub(ROWS_SHOWN),
                _ => (st.choice + ROWS_SHOWN).min(last),
            };
            st.list.follow();
        }
        KeyCode::Tab => complete(app, false),
        KeyCode::Right => complete(app, true),
        KeyCode::Char('p') if alt => open_profiles(app),
        KeyCode::Char('g') if alt => open_groups(app),
        KeyCode::Char(c)
            if !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            let st = &mut app.lu.wizard;
            if st.run.is_some() && st.input.chars().count() < neil_ui::wizard::MAX_TEXT + 1 {
                st.input.push(c);
                st.choice = 0;
                refresh(app);
            }
        }
        _ => {}
    }
}

/// Tab completes (folders: the common prefix of the rows; else the highlighted row); Right
/// descends into the highlighted folder (directory step only).
fn complete(app: &mut App, descend: bool) {
    let st = &mut app.lu.wizard;
    let cfg = st.cfg.clone();
    let Some(run) = st.run.as_ref() else { return };
    let Some(w) = wiz(&cfg, run) else { return };
    let dir = is_dir_step(w, run.step);
    if descend && !dir {
        return;
    }
    let Some((hit, _)) = st.rows.get(st.choice).cloned() else {
        return;
    };
    let new = if dir && descend {
        format!("{}/", hit.trim_end_matches('/'))
    } else if dir {
        let first = &st.rows[0].0;
        let lcp = st.rows.iter().fold(first.clone(), |acc, (r, _)| {
            let n = acc
                .chars()
                .zip(r.chars())
                .take_while(|(a, b)| a == b)
                .count();
            acc.chars().take(n).collect()
        });
        if st.rows.len() == 1 {
            format!("{}/", hit.trim_end_matches('/'))
        } else if lcp.chars().count() > st.input.trim().chars().count() {
            lcp
        } else {
            hit
        }
    } else {
        hit
    };
    st.input = new;
    st.choice = 0;
    refresh(app);
}

/// Back one step; at the first step Esc closes (`esc`), Backspace does nothing.
fn back(app: &mut App, fx: &mut Fx, esc: bool) {
    let st = &mut app.lu.wizard;
    let cfg = st.cfg.clone();
    let Some(run) = st.run.as_mut() else {
        return close(app, fx);
    };
    let Some(w) = wiz(&cfg, run) else {
        return close(app, fx);
    };
    if run.step == 0 {
        if esc {
            close(app, fx);
        }
        return;
    }
    let prev = run.back(w).unwrap_or_default();
    st.input.clear();
    st.choice = 0;
    refresh(app);
    // A pick comes back highlighted; text comes back as typed.
    let st = &mut app.lu.wizard;
    match st.rows.iter().position(|(r, _)| *r == prev) {
        Some(i) => st.choice = i,
        None => {
            st.input = prev;
            refresh(app);
        }
    }
}

fn submit(app: &mut App, fx: &mut Fx) {
    let st = &mut app.lu.wizard;
    let cfg = st.cfg.clone();
    let Some(run) = st.run.as_mut() else { return };
    let Some(w) = wiz(&cfg, run) else { return };
    if let Some(msg) = st.check.as_ref().and_then(InputCheck::message) {
        st.refused = Some(msg);
        return;
    }
    let on_dir = is_dir_step(w, run.step);
    // A highlighted row is the answer, except on the directory step (the typed path is).
    let input = match st.rows.get(st.choice) {
        Some((r, _)) if !on_dir => r.clone(),
        _ => st.input.clone(),
    };
    match run.submit(w, &cfg, &input) {
        Ok(WizardProgress::Next) => {
            st.input.clear();
            st.choice = 0;
            refresh(app);
        }
        Ok(WizardProgress::Done(r)) => {
            if let Some(d) = r.dir.as_ref().map(|d| d.display().to_string()) {
                st.recent_dirs.retain(|x| *x != d);
                st.recent_dirs.insert(0, d);
                st.recent_dirs.truncate(neil_ui::wizard::RECENT_SHOWN);
            }
            if let Some(repo) = &r.repo {
                let p = r.profile.clone().unwrap_or_else(|| st.profile.clone());
                neil_ui::recents::note(&mut st.recent_repos, &p, repo.as_str());
            }
            st.started.push(Cmd::Spawn(*r));
            st.run = None;
            close(app, fx);
        }
        Err(e) => st.refused = Some(e),
    }
}

fn open_profiles(app: &mut App) {
    let st = &mut app.lu.wizard;
    let tags = neil_ui::profiles::tags(&st.cfg);
    if tags.len() < 2 || st.run.is_none() {
        st.refused = Some("Only one profile is configured".into());
        return;
    }
    let cur = st.run.as_ref().and_then(|r| r.profile.clone());
    let items = tags
        .iter()
        .map(|t| {
            Item::new(
                t.label.clone(),
                if Some(&t.name) == cur.as_ref() {
                    "current"
                } else {
                    ""
                },
            )
        })
        .collect();
    let mut sel = Select::new(items);
    if let Some(i) = tags.iter().position(|t| Some(&t.name) == cur.as_ref()) {
        sel.highlight_row(i);
    }
    st.picker = Some(Picker::Profile(
        sel,
        tags.into_iter().map(|t| t.name).collect(),
    ));
}

fn open_groups(app: &mut App) {
    let items: Vec<Item> = app
        .fleet
        .groups
        .iter()
        .map(|g| Item::new(g.title.clone(), format!("{} sessions", g.sessions)))
        .collect();
    let st = &mut app.lu.wizard;
    if items.is_empty() {
        st.refused = Some("No groups yet".into());
        return;
    }
    st.picker = Some(Picker::Group(Select::new(items)));
}

fn picker_key(app: &mut App, k: &KeyEvent) {
    let groups: Vec<String> = app.fleet.groups.iter().map(|g| g.title.clone()).collect();
    let st = &mut app.lu.wizard;
    let res = match st.picker.as_mut() {
        Some(Picker::Profile(s, _) | Picker::Group(s)) => s.key(k),
        None => return,
    };
    match res {
        Pick::Cancel => st.picker = None,
        Pick::Chosen(i) => match st.picker.take() {
            Some(Picker::Profile(_, names)) => {
                // What a profile allows differs: the answers start over under the new one.
                let cfg = st.cfg.clone();
                let w = st.run.as_ref().and_then(|r| wiz(&cfg, r));
                if let (Some(w), Some(n)) = (w, names.get(i)) {
                    st.run = Some(fresh(st, w, Some(n.clone())));
                    st.input.clear();
                    st.choice = 0;
                    refresh(app);
                }
            }
            Some(Picker::Group(_)) => {
                if let Some(g) = groups.get(i) {
                    st.input.clone_from(g);
                    st.choice = 0;
                    refresh(app);
                }
            }
            None => {}
        },
        Pick::Moved | Pick::Filtered | Pick::Ignored => {}
    }
}

/// Whether the wizard takes this key (the rest, `Ctrl+Q` among them, fall to the shell).
fn accepts(k: &KeyEvent) -> bool {
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    match k.code {
        KeyCode::Esc
        | KeyCode::Backspace
        | KeyCode::Enter
        | KeyCode::Up
        | KeyCode::Down
        | KeyCode::PageUp
        | KeyCode::PageDown
        | KeyCode::Tab
        | KeyCode::Right
        | KeyCode::Char(_) => !ctrl && (!alt || matches!(k.code, KeyCode::Char('p' | 'g'))),
        _ => false,
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    app.lu.wizard.run.as_ref()?;
    accepts(k).then(|| wrap(Msg::Key(*k)))
}

pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    app.lu.wizard.run.as_ref()?;
    // The field is one line.
    Some(wrap(Msg::Paste(s.replace(['\r', '\n'], " "))))
}

/// What a hint chip of the footer presses, by its item (`HINT_KEYS`).
const HINT_KEYS: [(&str, KeyCode, KeyModifiers); 5] = [
    ("Enter ", KeyCode::Enter, KeyModifiers::NONE),
    ("Esc ", KeyCode::Esc, KeyModifiers::NONE),
    ("Tab ", KeyCode::Tab, KeyModifiers::NONE),
    ("→ ", KeyCode::Right, KeyModifiers::NONE),
    ("Alt+P ", KeyCode::Char('p'), KeyModifiers::ALT),
];

/// A pointer event on the wizard (`layer.wizard*` ids). A click is the key it stands for:
/// a row is the highlight and `Enter` (see [`click_row`]), a footer chip is its own key;
/// the wheel is `Up` / `Down`.
pub fn mouse(app: &App, ev: &MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref()?;
    app.lu.wizard.run.as_ref()?;
    if let MouseAct::Wheel(n) = ev.act {
        return Some(wrap(Msg::Wheel(i32::from(n))));
    }
    let MouseAct::Click { .. } = ev.act else {
        return None;
    };
    let i = t.item?;
    match t.id.as_ref() {
        LIST => Some(wrap(Msg::Row(i))),
        PICK => Some(wrap(Msg::PickRow(i))),
        HINT => {
            let (_, code, mods) = HINT_KEYS.get(i)?;
            Some(wrap(Msg::Key(KeyEvent::new(*code, *mods))))
        }
        _ => None,
    }
}

const LIST: &str = "layer.wizard";
const PICK: &str = "layer.wizard.pick";
const HINT: &str = "layer.wizard.hint";
/// The hit layer of the wizard (over the stage and its layers).
const LAYER: u8 = 7;

/// The footer: chips split at ` · `, each a click for its key. "Enter start" is not one:
/// starting the session stays on the key.
fn hint_row(buf: &mut Buffer, area: Rect, y: u16, text: &str, st: ratatui::style::Style) {
    let mut x = area.x;
    // Whole hints drop from the end when narrow (the Esc one stays).
    let text = neil_ui::stage::keys::lanes::fit_str(text, usize::from(area.width));
    for (n, piece) in text.split(" · ").enumerate() {
        if n > 0 {
            x = put(buf, x, y, " · ", area.right().saturating_sub(x), st);
        }
        let nx = put(buf, x, y, piece, area.right().saturating_sub(x), st);
        let key = HINT_KEYS
            .iter()
            .position(|(p, ..)| piece.starts_with(p))
            .filter(|_| piece != "Enter start");
        if let Some(k) = key {
            hits::push(Rect::new(x, y, nx - x, 1), Target::new(HINT).item(k));
        }
        x = nx;
    }
}

// ---------------------------------------------------------------- view

enum Mark {
    Done,
    Auto,
    Active,
    Todo,
}

struct FormLine {
    label: String,
    value: String,
    mark: Mark,
}

struct Body {
    /// `Some`: a picker is open over the form.
    picker: Option<(String, Select)>,
    profile: Option<String>,
    lines: Vec<FormLine>,
    placeholder: &'static str,
    problem: Option<String>,
    note: Option<&'static str>,
    rows: Rc<Vec<(String, RepoTag)>>,
    choice: usize,
    list: Rc<ListState>,
    list_h: u16,
    hints: String,
}

fn put(buf: &mut Buffer, x: u16, y: u16, s: &str, w: u16, st: ratatui::style::Style) -> u16 {
    let (nx, _) = buf.set_stringn(x, y, s, usize::from(w), st);
    nx
}

impl<M> Widget<M> for Body {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let old = hits::set_layer(LAYER);
        hits::push(area, Target::new("layer.wizard.body"));
        self.paint(area, buf, cx);
        hits::set_layer(old);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

impl Body {
    fn paint(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let hint_y = area.bottom().saturating_sub(1);
        let base = cx.style();
        let fg = |r| base.fg(cx.theme.color(r));
        let (muted, accent, warn) = (fg(Role::Muted), fg(Role::Accent), fg(Role::Warning));
        let mut y = area.y;
        let w = area.width;
        if let Some((title, sel)) = &self.picker {
            put(
                buf,
                area.x,
                y,
                title,
                w,
                accent.add_modifier(Modifier::BOLD),
            );
            y += 1;
            let x = put(buf, area.x, y, "> ", w, muted);
            let x = put(buf, x, y, sel.filter(), w.saturating_sub(x - area.x), base);
            cursor::request(Position::new(x, y), Shape::Bar);
            y += 1;
            if sel.is_empty() {
                put(buf, area.x, y, "  nothing matches", w, muted);
            } else if hint_y > y {
                sel.paint(PICK, Rect::new(area.x, y, w, hint_y - y), buf, cx);
            }
            hint_row(buf, area, hint_y, &self.hints, muted);
            return;
        }
        if let Some(p) = &self.profile {
            put(buf, area.x, y, &format!("Runs as {p}"), w, muted);
            y += 1;
        }
        let lw = self
            .lines
            .iter()
            .map(|l| l.label.chars().count())
            .max()
            .unwrap_or(0);
        for l in &self.lines {
            let (mark, mst, vst) = match l.mark {
                Mark::Done => ("✓", fg(Role::Success), base),
                Mark::Auto => ("·", muted, muted),
                Mark::Active => ("›", accent, base),
                Mark::Todo => (" ", muted, muted),
            };
            let lst = if matches!(l.mark, Mark::Active) {
                accent.add_modifier(Modifier::BOLD)
            } else {
                muted
            };
            put(buf, area.x, y, mark, w, mst);
            let label = format!("{:<lw$}", l.label);
            let x = put(buf, area.x + 2, y, &label, w.saturating_sub(2), lst);
            let x = x + 2;
            let room = w.saturating_sub(x - area.x);
            if matches!(l.mark, Mark::Active) {
                if l.value.is_empty() {
                    put(buf, x, y, self.placeholder, room, muted);
                    cursor::request(Position::new(x, y), Shape::Bar);
                } else {
                    // The tail of a long text stays visible, with the cursor after it.
                    let tail = tail_fit(&l.value, usize::from(room.saturating_sub(1)));
                    let nx = put(buf, x, y, &tail, room, vst);
                    cursor::request(
                        Position::new(nx.min(area.right().saturating_sub(1)), y),
                        Shape::Bar,
                    );
                }
            } else {
                put(buf, x, y, &l.value, room, vst);
            }
            y += 1;
        }
        if let Some(p) = &self.problem {
            put(buf, area.x, y, &format!("! {p}"), w, warn);
        } else if let Some(n) = self.note {
            put(buf, area.x, y, n, w, muted);
        }
        y += 1;
        if self.list_h > 0 && y < hint_y {
            let h = self.list_h.min(hint_y - y);
            let r = self.rows.clone();
            let row: Rc<RowFn> =
                Rc::new(move |i, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel| {
                    let (label, tag) = &r[i];
                    let st = cx.style();
                    let st = if sel {
                        st.bg(cx.theme.color(Role::Selection))
                    } else {
                        st
                    };
                    let x = put(b, a.x, a.y, if sel { "› " } else { "  " }, a.width, st);
                    let x = put(b, x, a.y, label, a.width.saturating_sub(x - a.x), st);
                    let t = tag.label();
                    if !t.is_empty() {
                        let used = x - a.x + 2;
                        put(
                            b,
                            x + 2,
                            a.y,
                            t,
                            a.width.saturating_sub(used),
                            st.fg(cx.theme.color(Role::Muted)),
                        );
                    }
                });
            let list: VList<usize> = VList::new(
                LIST,
                self.rows.len(),
                self.choice,
                self.list.clone(),
                row,
                Rc::new(|i| i),
            );
            Widget::<usize>::render(&list, Rect::new(area.x, y, w, h), buf, cx);
        }
        hint_row(buf, area, hint_y, &self.hints, muted);
    }
}

/// The last `max` display columns of `s`.
fn tail_fit(s: &str, max: usize) -> String {
    let w = |c: char| ratatui::text::Span::raw(c.to_string()).width();
    let mut out: Vec<char> = Vec::new();
    let mut used = 0;
    for c in s.chars().rev() {
        let cw = w(c);
        if used + cw > max {
            break;
        }
        used += cw;
        out.push(c);
    }
    out.into_iter().rev().collect()
}

fn placeholder(w: &Wizard, run: &WizardRun, kind: &str) -> &'static str {
    if is_repo_step(w, run.step) {
        "type to search"
    } else if is_dir_step(w, run.step) {
        "empty: the repository's checkout, or a path"
    } else if kind == "choice" {
        "Enter takes the highlighted one"
    } else {
        "type here"
    }
}

/// The modal frame. Its key trap takes every wizard key (Esc, Tab, Enter included) ahead of
/// the focus ring and the shell, so the wizard owns them (`key` is the same filter).
fn shell(title: &str, body: Node<RootMsg>) -> Node<RootMsg> {
    crate::ui::col("border rounded bg-surface2 px-1", [body])
        .title(title)
        .overlay(crate::ui::Placement::Center)
        .trap(|k| accepts(k).then(|| wrap(Msg::Key(*k))))
}

pub fn view(app: &App) -> Node<RootMsg> {
    let st = &app.lu.wizard;
    let width = app.cols.saturating_sub(8).clamp(40, 64);
    let (Some(run), cfg) = (st.run.as_ref(), &st.cfg) else {
        return shell(
            "New session",
            Node::leaf(
                &format!("w-{width} h-3"),
                Body {
                    picker: None,
                    profile: None,
                    lines: vec![FormLine {
                        label: "No wizard is configured".into(),
                        value: String::new(),
                        mark: Mark::Todo,
                    }],
                    placeholder: "",
                    problem: None,
                    note: None,
                    rows: Rc::default(),
                    choice: 0,
                    list: st.list.clone(),
                    list_h: 0,
                    hints: "Esc close".into(),
                },
            ),
        );
    };
    let w = wiz(cfg, run);
    let view = w.and_then(|w| run.current(w, cfg));
    let kind = view.as_ref().map_or("text", |v| v.kind.as_str());
    let steps = w.map_or(&[][..], |w| &w.steps[..]);
    let multi = neil_ui::profiles::tags(cfg).len() > 1;
    let lines: Vec<FormLine> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (value, mark) = if i == run.step {
                (st.input.clone(), Mark::Active)
            } else if let Some(a) = run.answers.get(&s.ask) {
                let shown = if a.is_empty() {
                    "— not used".into()
                } else {
                    a.clone()
                };
                (
                    shown,
                    if run.auto.contains(&s.ask) {
                        Mark::Auto
                    } else {
                        Mark::Done
                    },
                )
            } else {
                (String::new(), Mark::Todo)
            };
            FormLine {
                label: field_label(&s.ask),
                value,
                mark,
            }
        })
        .collect();
    let on_list = !matches!(kind, "text") || w.is_some_and(|w| is_dir_step(w, run.step));
    let last = run.step + 1 >= steps.len();
    let mut hints = format!("Enter {} · ↑↓ choose", if last { "start" } else { "next" });
    if w.is_some_and(|w| is_dir_step(w, run.step)) {
        hints.push_str(" · Tab complete · → open");
    }
    hints.push_str(if run.step > 0 {
        " · Esc back"
    } else {
        " · Esc cancel"
    });
    if multi {
        hints.push_str(" · Alt+P profile");
    }
    let profile = multi.then(|| run.profile.clone()).flatten().map(|p| {
        neil_ui::profiles::tags(cfg)
            .into_iter()
            .find(|t| t.name == p)
            .map_or(p, |t| t.label)
    });
    // Rows that fit: the frame less borders, form lines, note, hints and the Line / action row.
    let fixed = lines.len() as u16 + u16::from(profile.is_some()) + 6;
    let list_h = if on_list {
        (st.rows.len().clamp(1, ROWS_SHOWN) as u16).min(app.rows.saturating_sub(fixed + 2))
    } else {
        0
    };
    let picker = st.picker.as_ref().map(|p| match p {
        Picker::Profile(s, _) => ("Run new sessions as…".to_string(), s.clone()),
        Picker::Group(s) => ("Group — type to filter".to_string(), s.clone()),
    });
    let height = if picker.is_some() {
        let n = st.picker.as_ref().map_or(0, |p| match p {
            Picker::Profile(s, _) | Picker::Group(s) => s.len(),
        });
        (n.clamp(1, ROWS_SHOWN) as u16 + 3).min(app.rows.saturating_sub(4))
    } else {
        fixed - 4 + list_h
    };
    let problem = st
        .refused
        .clone()
        .or_else(|| st.check.as_ref().and_then(InputCheck::inline));
    let note = (st.rows.is_empty() && on_list && problem.is_none())
        .then_some("Nothing to pick yet: type to search");
    let step_tag = format!("{}/{}", run.step + 1, steps.len().max(1));
    shell(
        &format!("New session · {step_tag}"),
        Node::leaf(
            &format!("w-{width} h-{height}"),
            Body {
                picker,
                profile,
                lines,
                placeholder: w.map_or("", |w| placeholder(w, run, kind)),
                problem,
                note,
                rows: Rc::new(st.rows.clone()),
                choice: st.choice,
                list: st.list.clone(),
                list_h,
                hints: if st.picker.is_some() {
                    "Enter choose · ↑↓ move · Esc back".into()
                } else {
                    hints
                },
            },
        ),
    )
}
