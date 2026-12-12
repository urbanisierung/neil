//! "Config sync..." (09-config-sync): keep `neil.toml`, `prompts/` and `profiles/` in a
//! private git repository of the person's. Opened from Settings, Ctrl+K and, once, after
//! the first-run repository wizard (onboarding; skippable).
//!
//! Stages: Home (status + actions), Pick (type `owner/name`, a URL or a path; or pick one
//! of the person's GitHub repositories), Create (a name), Confirm (create it on GitHub:
//! only after `y`), Busy. Every git/gh call runs off the loop ([`App::spawn`]); the
//! background worker (`neil_core::config_sync::worker`) does the periodic rounds.

use super::Layer;
use super::help::{Doc, Row as Line, blank, clip, row, seg};
use crate::rt::Fx;
use crate::ui::form::{Ed, Line as Input};
use crate::ui::{Node, Placement, Role, col};
use crate::{App, Msg as RootMsg};
use neil_core::config_sync::{self as cs, Cmd, Keep, Problem, Report, Status};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::path::{Path, PathBuf};
use std::sync::Arc;

type ReposFn = dyn Fn() -> Result<Vec<String>, String> + Send + Sync;
type CreateFn = dyn Fn(&str) -> Result<String, String> + Send + Sync;
type EnableFn = dyn Fn(&Path, &str) -> Report + Send + Sync;
type ResolveFn = dyn Fn(&Path, Keep) -> Report + Send + Sync;
type OffFn = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

/// What the layer calls (tests swap `repos` and `create`; git runs for real on a temp dir).
#[derive(Clone)]
pub struct Ops {
    /// The config folder (`None`: no HOME; the layer says so).
    pub dir: Option<PathBuf>,
    /// The worker's in-memory status (cheap; read by the Line every frame).
    pub live: Arc<dyn Fn() -> Status + Send + Sync>,
    pub repos: Arc<ReposFn>,
    pub create: Arc<CreateFn>,
    pub enable: Arc<EnableFn>,
    pub resolve: Arc<ResolveFn>,
    pub off: Arc<OffFn>,
    pub poke: Arc<dyn Fn(Cmd) + Send + Sync>,
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Default for Ops {
    fn default() -> Self {
        Self {
            dir: cs::config_dir(&|k| std::env::var_os(k)),
            live: Arc::new(cs::worker::status),
            repos: Arc::new(cs::gh_repos),
            create: Arc::new(cs::gh_create),
            enable: Arc::new(|d, u| cs::engine::enable(d, &cs::url_of(u), now_s())),
            resolve: Arc::new(|d, k| cs::engine::resolve(d, k, now_s())),
            off: Arc::new(cs::engine::disable),
            poke: Arc::new(|c| {
                cs::worker::poke(c);
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Home,
    Pick,
    Create,
    Confirm,
    Busy,
}

/// One action of the Home stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Choose,
    Create,
    Now,
    Mine,
    Theirs,
    Off,
    Skip,
    Close,
}

#[derive(Default)]
pub struct State {
    pub stage: Stage,
    /// The folder's status, read when the layer opened and after each action.
    pub status: Status,
    /// The status was read at least once.
    pub read: bool,
    pub sel: usize,
    /// The repository (Pick) or the name (Create).
    pub input: Input,
    /// The person's GitHub repositories (`None`: loading).
    pub repos: Option<Result<Vec<String>, String>>,
    /// The highlighted repository of the Pick list (`None`: the typed text).
    pub pick: Option<usize>,
    /// The result of the last action: (text, is a problem).
    pub msg: Option<(String, bool)>,
    /// Opened by onboarding: offers "Skip for now".
    pub onboarding: bool,
    /// Onboarding: where `onboarding.toml` lives (`sync_offered` is saved on close).
    pub state_dir: Option<PathBuf>,
    pub ops: Ops,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Status(Box<Status>),
    Repos(Result<Vec<String>, String>),
    /// An enable or resolve finished: the folder's status after it, and the round's report.
    Done(Box<Status>, Box<Report>),
    Created(Result<String, String>),
    Off(Result<(), String>),
    /// The worker's status changed (it wakes the loop).
    Changed,
    /// Onboarding: offer sync now (`true`) or not.
    Offer(bool),
    Key(KeyEvent),
    Paste(String),
    Close,
}

pub fn wrap(m: Msg) -> RootMsg {
    RootMsg::Layer(super::Msg::Sync(m))
}

fn run(app: &mut App, fx: &mut Fx, f: impl FnOnce() -> Msg + Send + 'static) {
    for m in app.spawn(move |send| send(wrap(f()))) {
        if let RootMsg::Layer(super::Msg::Sync(m)) = m {
            update(app, m, fx);
        }
    }
}

/// Reads the folder's status off the loop.
fn refresh(app: &mut App, fx: &mut Fx) {
    let Some(dir) = app.lu.sync.ops.dir.clone() else {
        return;
    };
    run(app, fx, move || Msg::Status(Box::new(Status::read(&dir))));
}

pub fn opened(app: &mut App, fx: &mut Fx) {
    let s = &mut app.lu.sync;
    s.stage = Stage::Home;
    s.sel = 0;
    s.msg = None;
    s.read = false;
    s.input = Input::default();
    refresh(app, fx);
}

/// Onboarding: after the first-run repository wizard, offer sync once (`sync_offered` in
/// `onboarding.toml`). No state folder (tests without a setup env): nothing.
pub fn offer(app: &mut App, fx: &mut Fx) {
    let Some(env) = super::setup::env_of(app) else {
        return;
    };
    let Some(dir) = env.hooks().state_dir.clone() else {
        return;
    };
    app.lu.sync.state_dir = Some(dir.clone());
    run(app, fx, move || {
        Msg::Offer(!neil_core::onboard::State::load(&dir).sync_offered)
    });
}

/// Closes the layer; after the onboarding offer, remembers that it was offered (saved at
/// close, well after the wizard's own save, so the two never race).
fn close(app: &mut App) {
    app.layers.retain(|l| *l != Layer::Sync);
    if !std::mem::take(&mut app.lu.sync.onboarding) {
        return;
    }
    let Some(dir) = app.lu.sync.state_dir.take() else {
        return;
    };
    let _ = app.spawn(move |_| {
        let mut s = neil_core::onboard::State::load(&dir);
        s.sync_offered = true;
        let _ = s.save(&dir);
    });
}

/// The Home actions for a status, in order: (key, label, action).
pub fn actions(st: &State) -> Vec<(char, &'static str, Act)> {
    let mut v = vec![];
    let s = &st.status;
    if matches!(s.problem, Some(Problem::Conflict(_))) && s.on {
        v.push(('m', "Keep mine (theirs stays as <file>.remote)", Act::Mine));
        v.push(('t', "Take theirs (mine stays as <file>.local)", Act::Theirs));
    } else if s.on {
        v.push(('y', "Sync now", Act::Now));
    }
    if s.on {
        v.push(('c', "Change repository…", Act::Choose));
        v.push(('x', "Turn sync off", Act::Off));
    } else {
        v.push(('c', "Choose a repository…", Act::Choose));
        v.push(('n', "Create a private GitHub repository…", Act::Create));
    }
    if st.onboarding {
        v.push((
            's',
            "Skip for now (Settings → Config sync later)",
            Act::Skip,
        ));
    } else {
        v.push(('q', "Close", Act::Close));
    }
    v
}

/// The Pick list: the person's repositories that contain the typed text.
pub fn matches(st: &State) -> Vec<String> {
    let q = st.input.text.trim().to_lowercase();
    match &st.repos {
        Some(Ok(v)) => v
            .iter()
            .filter(|r| q.is_empty() || r.to_lowercase().contains(&q))
            .take(8)
            .cloned()
            .collect(),
        _ => vec![],
    }
}

fn act(app: &mut App, a: Act, fx: &mut Fx) {
    let dir = app.lu.sync.ops.dir.clone();
    let s = &mut app.lu.sync;
    s.msg = None;
    match a {
        Act::Close => close(app),
        Act::Skip => {
            close(app);
            app.host.st.toast = Some(neil_ui::Toast::ok(
                "Config sync: later from Settings or Ctrl+K".to_string(),
            ));
        }
        Act::Choose => {
            s.stage = Stage::Pick;
            s.input = Input::default();
            s.pick = None;
            if s.repos.as_ref().is_none_or(|r| r.is_err()) {
                s.repos = None;
                let f = s.ops.repos.clone();
                run(app, fx, move || Msg::Repos(f()));
            }
        }
        Act::Create => {
            s.stage = Stage::Create;
            s.input = Input::new(cs::DEFAULT_REPO);
        }
        Act::Now => {
            (s.ops.poke)(Cmd::Now);
            s.msg = Some(("Syncing in the background…".into(), false));
        }
        Act::Off => {
            let Some(dir) = dir else { return };
            let f = s.ops.off.clone();
            s.stage = Stage::Busy;
            run(app, fx, move || Msg::Off(f(&dir)));
        }
        Act::Mine | Act::Theirs => {
            let Some(dir) = dir else { return };
            let keep = if a == Act::Mine {
                Keep::Mine
            } else {
                Keep::Theirs
            };
            let f = s.ops.resolve.clone();
            s.stage = Stage::Busy;
            run(app, fx, move || {
                let r = f(&dir, keep);
                Msg::Done(Box::new(Status::read(&dir)), Box::new(r))
            });
        }
    }
}

/// Turns sync on with `repo` (typed or picked), off the loop.
fn link(app: &mut App, repo: String, fx: &mut Fx) {
    let s = &mut app.lu.sync;
    let Some(dir) = s.ops.dir.clone() else {
        s.msg = Some(("No config folder (HOME is not set)".into(), true));
        return;
    };
    if repo.trim().is_empty() {
        s.msg = Some(("Type owner/name, a URL or a path".into(), true));
        return;
    }
    s.stage = Stage::Busy;
    let f = s.ops.enable.clone();
    run(app, fx, move || {
        let r = f(&dir, &repo);
        Msg::Done(Box::new(Status::read(&dir)), Box::new(r))
    });
}

/// The words for a report or a status problem.
pub fn problem_text(p: &Problem) -> String {
    match p {
        Problem::Offline(w) => format!("Offline, changes wait: {w}"),
        Problem::Conflict(f) => format!(
            "Paused: this machine and the repository both changed {}. Choose which wins.",
            f.join(", ")
        ),
        Problem::Error(w) => format!("Sync failed: {w}"),
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let s = &mut app.lu.sync;
    match m {
        Msg::Status(st) => {
            s.status = *st;
            s.read = true;
            s.sel = s.sel.min(actions(s).len().saturating_sub(1));
        }
        Msg::Repos(r) => s.repos = Some(r),
        Msg::Done(st, r) => {
            s.status = *st;
            s.status.ahead = r.ahead;
            s.status.behind = r.behind;
            s.status.problem = r.problem.clone();
            s.stage = Stage::Home;
            s.sel = 0;
            s.msg = Some(match &r.problem {
                None => ("Synced.".into(), false),
                Some(p) => (problem_text(p), true),
            });
            (s.ops.poke)(Cmd::Reload);
        }
        Msg::Created(Ok(url)) => link(app, url, fx),
        Msg::Created(Err(e)) => {
            s.stage = Stage::Create;
            s.msg = Some((format!("Not created: {e}"), true));
        }
        Msg::Off(r) => {
            s.stage = Stage::Home;
            s.sel = 0;
            s.msg = Some(match r {
                Ok(()) => (
                    "Sync is off. The repository and its history stay.".into(),
                    false,
                ),
                Err(e) => (format!("Not turned off: {e}"), true),
            });
            (s.ops.poke)(Cmd::Reload);
            refresh(app, fx);
        }
        Msg::Changed => {
            let live = (s.ops.live)();
            if live.dir.is_some() && s.stage == Stage::Home && s.read {
                s.status = live;
            }
        }
        Msg::Offer(open) => {
            if open {
                app.lu.sync.onboarding = true;
                app.rt(crate::rt::RtMsg::OpenLayer(Layer::Sync), fx);
            }
        }
        Msg::Close => match s.stage {
            Stage::Home => close(app),
            Stage::Busy => {}
            Stage::Confirm => s.stage = Stage::Create,
            _ => {
                s.stage = Stage::Home;
                s.msg = None;
            }
        },
        Msg::Paste(t) => {
            if matches!(s.stage, Stage::Pick | Stage::Create) {
                s.input.insert(&t);
                s.pick = None;
                s.msg = None;
            }
        }
        Msg::Key(k) => key_in(app, k, fx),
    }
}

fn key_in(app: &mut App, k: KeyEvent, fx: &mut Fx) {
    let s = &mut app.lu.sync;
    match s.stage {
        Stage::Busy => {}
        Stage::Home => {
            let acts = actions(s);
            match k.code {
                KeyCode::Up => s.sel = s.sel.saturating_sub(1),
                KeyCode::Down => s.sel = (s.sel + 1).min(acts.len().saturating_sub(1)),
                KeyCode::Enter => {
                    if let Some((_, _, a)) = acts.get(s.sel) {
                        act(app, *a, fx);
                    }
                }
                KeyCode::Char(c) => {
                    if let Some((_, _, a)) = acts.iter().find(|(k, _, _)| *k == c) {
                        act(app, *a, fx);
                    }
                }
                _ => {}
            }
        }
        Stage::Pick => {
            let list = matches(s);
            match k.code {
                KeyCode::Up => s.pick = s.pick.and_then(|i| i.checked_sub(1)),
                KeyCode::Down if !list.is_empty() => {
                    s.pick = Some(s.pick.map_or(0, |i| (i + 1).min(list.len() - 1)));
                }
                _ => match s.input.key(&k) {
                    Ed::Submit => {
                        let repo = s
                            .pick
                            .and_then(|i| list.get(i).cloned())
                            .unwrap_or_else(|| s.input.text.trim().to_string());
                        link(app, repo, fx);
                    }
                    Ed::Changed => {
                        s.pick = None;
                        s.msg = None;
                    }
                    _ => {}
                },
            }
        }
        Stage::Create => {
            if s.input.key(&k) == Ed::Submit {
                if cs::valid_name(&s.input.text) {
                    s.stage = Stage::Confirm;
                    s.msg = None;
                } else {
                    s.msg = Some(("Use letters, digits, - _ . only".into(), true));
                }
            }
        }
        Stage::Confirm => match k.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                s.stage = Stage::Busy;
                let (f, name) = (s.ops.create.clone(), s.input.text.trim().to_string());
                run(app, fx, move || Msg::Created(f(&name)));
            }
            KeyCode::Char('n') => s.stage = Stage::Create,
            _ => {}
        },
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let typing = matches!(app.lu.sync.stage, Stage::Pick | Stage::Create);
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if k.kind == KeyEventKind::Release
        || (ctrl && k.code == KeyCode::Char('q'))
        || (!typing
            && k.modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER))
    {
        return None;
    }
    if k.code == KeyCode::Esc {
        return Some(wrap(Msg::Close));
    }
    Some(wrap(Msg::Key(*k)))
}

pub fn paste(_app: &App, s: String) -> Option<RootMsg> {
    Some(wrap(Msg::Paste(s)))
}

/// "2 min ago" style age.
pub fn ago(at: i64, now: i64) -> String {
    let d = (now - at).max(0);
    match d {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", d / 60),
        3600..86400 => format!("{} h ago", d / 3600),
        _ => format!("{} d ago", d / 86400),
    }
}

/// One status line for a folder's status.
pub fn status_line(s: &Status, now: i64) -> (String, Role) {
    if !s.on {
        return ("Off".into(), Role::Muted);
    }
    let repo = s.remote.as_deref().map(cs::short).unwrap_or_default();
    if let Some(p) = &s.problem {
        let role = match p {
            Problem::Offline(_) => Role::Warning,
            _ => Role::Danger,
        };
        return (format!("On · {repo} · {}", problem_text(p)), role);
    }
    let when = s.last_ok.map_or_else(
        || "not synced yet".to_string(),
        |t| format!("synced {}", ago(t, now)),
    );
    let mut t = format!("On · {repo} · {when}");
    if s.busy {
        t.push_str(" · syncing…");
    } else if s.pending || s.ahead > 0 {
        t.push_str(" · changes wait");
    }
    (t, Role::Success)
}

/// The Line chip (status bar): only while sync is on in this process.
pub fn chip(app: &App) -> Option<(String, Role)> {
    let s = (app.lu.sync.ops.live)();
    if !s.on || s.dir.is_none() {
        return None;
    }
    Some(match &s.problem {
        Some(Problem::Conflict(_)) => ("⇅ sync paused".into(), Role::Danger),
        Some(Problem::Offline(_)) => ("⇅ offline".into(), Role::Warning),
        Some(Problem::Error(_)) => ("⇅ sync failed".into(), Role::Danger),
        None if s.busy => ("⇅ syncing".into(), Role::Muted),
        None if s.pending || s.ahead > 0 => ("⇅ waiting".into(), Role::Muted),
        None => match s.last_ok {
            Some(t) => (
                format!("⇅ {}", short_age(t, app.now_ms() / 1000)),
                Role::Muted,
            ),
            None => ("⇅ …".into(), Role::Muted),
        },
    })
}

/// "now", "7m", "3h", "2d".
pub fn short_age(at: i64, now: i64) -> String {
    let d = (now - at).max(0);
    match d {
        0..60 => "now".into(),
        60..3600 => format!("{}m", d / 60),
        3600..86400 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86400),
    }
}

fn para(t: &str, w: usize, role: Role, v: &mut Vec<Line>) {
    let mut cur = String::new();
    for word in t.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > w {
            v.push(row(vec![seg(std::mem::take(&mut cur), role)]));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        v.push(row(vec![seg(cur, role)]));
    }
}

fn field(label: &str, input: &Input, w: usize) -> Line {
    let text = format!("{}▏", input.text);
    let room = w.saturating_sub(label.chars().count());
    let n = text.chars().count();
    let shown: String = text.chars().skip(n.saturating_sub(room)).collect();
    row(vec![seg(label, Role::Muted), seg(shown, Role::Fg)])
}

pub fn view(app: &App) -> Node<RootMsg> {
    let s = &app.lu.sync;
    let w = usize::from(app.cols.saturating_sub(8).clamp(20, 64));
    let mut v: Vec<Line> = vec![];
    let hint = match s.stage {
        Stage::Home | Stage::Busy => {
            para(
                "Keep neil.toml, prompts/ and profiles/ in a private git repository of yours. \
                 Neil commits and pushes each change by itself and pulls on start and every \
                 5 min. Secrets, the database and caches never leave this machine.",
                w,
                Role::Fg,
                &mut v,
            );
            v.push(blank());
            let now = app.now_ms() / 1000;
            let (t, role) = if s.ops.dir.is_none() {
                (
                    "No config folder (HOME is not set)".to_string(),
                    Role::Danger,
                )
            } else if !s.read {
                ("Reading…".to_string(), Role::Muted)
            } else {
                status_line(&s.status, now)
            };
            let mut first = true;
            let mut lines = vec![];
            para(&t, w.saturating_sub(8), role, &mut lines);
            for mut l in lines {
                l.segs.insert(
                    0,
                    seg(if first { "Status  " } else { "        " }, Role::Muted),
                );
                first = false;
                v.push(l);
            }
            v.push(blank());
            if s.stage == Stage::Busy {
                v.push(row(vec![seg("Working…", Role::Accent)]));
                ""
            } else {
                for (i, (k, label, _)) in actions(s).iter().enumerate() {
                    let mut r = row(vec![
                        seg(format!(" {k}  "), Role::Accent),
                        seg(*label, Role::Fg),
                    ]);
                    r.sel = i == s.sel;
                    v.push(r);
                }
                "↑↓ Enter or a key  Esc close"
            }
        }
        Stage::Pick => {
            para(
                "Repository: owner/name on GitHub, a git URL or a path. Pick one of yours \
                 with ↓, or type a new one (create it first, private).",
                w,
                Role::Fg,
                &mut v,
            );
            v.push(blank());
            v.push(field("Repository  ", &s.input, w));
            v.push(blank());
            match &s.repos {
                None => v.push(row(vec![seg("Loading your repositories…", Role::Muted)])),
                Some(Err(e)) => para(
                    &format!("No list from gh ({e}). Type owner/name or a URL."),
                    w,
                    Role::Muted,
                    &mut v,
                ),
                Some(Ok(_)) => {
                    let list = matches(s);
                    if list.is_empty() {
                        v.push(row(vec![seg(
                            "No match: Enter takes the text",
                            Role::Muted,
                        )]));
                    }
                    for (i, r) in list.iter().enumerate() {
                        let mut l = row(vec![seg(format!("  {r}"), Role::Fg)]);
                        l.sel = s.pick == Some(i);
                        v.push(l);
                    }
                }
            }
            "Enter link  ↑↓ pick  Esc back"
        }
        Stage::Create => {
            para(
                "Name of the new private repository on your GitHub account (gh repo create \
                 --private).",
                w,
                Role::Fg,
                &mut v,
            );
            v.push(blank());
            v.push(field("Name  ", &s.input, w));
            "Enter next  Esc back"
        }
        Stage::Confirm => {
            para(
                &format!(
                    "Create the private repository \"{}\" on GitHub now and sync to it?",
                    s.input.text.trim()
                ),
                w,
                Role::Accent,
                &mut v,
            );
            "y create  n back  Esc back"
        }
    };
    if let Some((m, bad)) = &s.msg {
        v.push(blank());
        para(
            m,
            w,
            if *bad { Role::Danger } else { Role::Success },
            &mut v,
        );
    }
    let h = 16usize.min(usize::from(app.rows.saturating_sub(4)).max(8));
    v.truncate(h - 1);
    while v.len() < h - 1 {
        v.push(blank());
    }
    v.push(row(vec![seg(clip(hint, w), Role::Muted)]));
    col(
        "border rounded bg-surface2 px-1",
        [col(&format!("w-{w} h-{h}"), [Node::leaf("grow", Doc(v))])],
    )
    .title("Config sync")
    .overlay(Placement::Center)
    .trap(|k| (k.code == KeyCode::Esc && k.modifiers.is_empty()).then(|| wrap(Msg::Close)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages() {
        assert_eq!(ago(100, 110), "just now");
        assert_eq!(ago(0, 125), "2 min ago");
        assert_eq!(ago(0, 7200), "2 h ago");
    }

    #[test]
    fn actions_follow_the_status() {
        let mut st = State::default();
        let keys = |st: &State| actions(st).iter().map(|a| a.0).collect::<String>();
        assert_eq!(keys(&st), "cnq");
        st.onboarding = true;
        assert_eq!(keys(&st), "cns");
        st.onboarding = false;
        st.status.on = true;
        assert_eq!(keys(&st), "ycxq");
        st.status.problem = Some(Problem::Conflict(vec!["neil.toml".into()]));
        assert_eq!(keys(&st), "mtcxq");
    }
}
