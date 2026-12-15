//! First-run scope wizard (06-setup): which repositories Neil may touch.
//!
//! The model is [`model::Model`] (pure, unit-tested); this layer feeds it keys and loaded
//! candidates and runs its effects off the loop thread through the setup layer's [`Env`]
//! (H3): local checkouts (`detect`), GitHub (`gh_repos`: the gh CLI, Neil reads no token,
//! H2), and the write (`read_config` -> `onboard::write::render` -> `write_config`). The
//! candidate list fills as the answers come back.
//!
//! It opens by itself before the main view on a first run ([`should_open`]); the first-start
//! plan of the setup layer waits behind it (`hold_plan`, `release`).

pub mod model;

use super::Layer;
use super::help::{Doc, Row as Line, blank, clip, row, seg};
use super::setup;
use crate::rt::{Fx, RtMsg};
use crate::ui::{Node, Placement, Role, col};
use crate::{App, Msg as RootMsg};
use model::{Key, Model, Out, Source, Step};
use neil_core::config::{Config, DEFAULT_PROFILE, active_profile_name, load_str};
use neil_core::onboard::{Probe, State as Saved, write};
use neil_ui::handle::AppHandle;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// "No sessions at all", read off the loop (a database read).
pub type EmptyFn = dyn Fn() -> bool + Send + Sync;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    /// The start-up decision is on its way: the first-start plan waits.
    Awaiting,
    /// Opened by itself: the plan waits until it closes.
    Open,
}

#[derive(Default)]
pub struct State {
    pub model: Model,
    phase: Phase,
    /// The file the write goes to, as shown.
    target: Option<String>,
    /// There is no setup environment: nothing can load or write.
    unavailable: bool,
}

impl State {
    /// Whether the wizard is waiting for its start-up decision, or is open on its own.
    pub fn holds_plan(&self, open: bool) -> bool {
        match self.phase {
            Phase::Idle => false,
            Phase::Awaiting => true,
            Phase::Open => open,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The start-up decision: open by itself or not.
    Decided(bool),
    /// Local checkouts and work folders found on this machine.
    Local {
        repos: Vec<String>,
        dirs: Vec<String>,
    },
    /// The user's GitHub repositories; `None`: `gh` is missing or not signed in.
    Gh(Option<Vec<String>>),
    Key(Key),
    Paste(String),
    Esc,
    /// The file was written (its shown path).
    Written(String),
    WriteFailed(String),
}

/// A layer message as the app routes it (through the setup layer's job runner).
pub fn wrap(m: Msg) -> RootMsg {
    setup::wrap(setup::Msg::Scope(Box::new(m)))
}

// ---------------------------------------------------------------------------------------
// Start

/// Whether the wizard opens by itself at start: not with `NEIL_NO_SETUP=1`, not after
/// "for now", not when any profile or `[[repos]]` already names repositories, and only on an
/// empty database (a first run).
pub fn should_open(cfg: &Config, state: &Saved, db_empty: bool, env: &dyn Probe) -> bool {
    env.env("NEIL_NO_SETUP").as_deref() != Some("1")
        && !state.scope_skipped
        && db_empty
        && cfg.repos.is_empty()
        && !cfg
            .profiles
            .values()
            .any(|p| p.repos.is_some() || p.cloud_scope.is_some())
}

/// Decides at start whether the wizard opens (call once after [`setup::attach`]). The
/// cheapest "no sessions at all" read on the handle is its `views` hook (a database read),
/// run on the blocking pool.
pub fn attach(app: &mut App, h: &Arc<AppHandle>) {
    let views = h.views.clone();
    boot_with(app, h.cfg.clone(), Arc::new(move || views().is_empty()));
}

/// [`attach`] with the config and the emptiness read given (tests).
pub fn boot_with(app: &mut App, cfg: Arc<Config>, db_empty: Arc<EmptyFn>) {
    let Some(env) = setup::env_of(app) else {
        return;
    };
    let h = env.hooks();
    if h.no_setup {
        return;
    }
    app.lu.scope.phase = Phase::Awaiting;
    let (dir, probe, status) = (h.state_dir.clone(), h.probe.clone(), h.status.clone());
    env.spawn(Box::new(move || {
        let state = dir.as_deref().map(Saved::load).unwrap_or_default();
        let open = !status().safe && should_open(&cfg, &state, db_empty(), &*probe);
        Some(setup::Msg::Scope(Box::new(Msg::Decided(open))))
    }));
}

/// The setup layer asks before it opens the first-start plan by itself.
pub fn hold_plan(app: &App) -> bool {
    app.lu.scope.holds_plan(app.layers.contains(&Layer::Scope))
}

fn release(app: &mut App, fx: &mut Fx) {
    let was = std::mem::take(&mut app.lu.scope.phase);
    if was != Phase::Idle {
        setup::open_held(app, fx);
    }
    // The wizard opened by itself (first run): offer config sync next, once.
    if was == Phase::Open {
        super::sync::offer(app, fx);
    }
}

fn close(app: &mut App, fx: &mut Fx) {
    app.layers.retain(|l| *l != Layer::Scope);
    release(app, fx);
}

// ---------------------------------------------------------------------------------------
// Update

pub fn opened(app: &mut App, _fx: &mut Fx) {
    let env = setup::env_of(app);
    let st = &mut app.lu.scope;
    st.unavailable = env.is_none();
    st.target = None;
    let Some(env) = env else {
        st.model = Model::default();
        return;
    };
    st.model = Model::loading();
    let h = env.hooks();
    st.target = h.target.as_deref().map(|p| tilde(p, h.home.as_deref()));
    let home = h.home.clone();
    let hk = env.hooks_arc();
    env.spawn(Box::new(move || {
        let det = (hk.detect)();
        let mut repos: Vec<String> = det.local_repos.iter().map(|r| r.slug.to_string()).collect();
        for r in &det.repos {
            if !repos.iter().any(|x| x == r.as_str()) {
                repos.push(r.to_string());
            }
        }
        let dirs = det
            .work_dirs
            .iter()
            .map(|d| tilde(&d.path, home.as_deref()))
            .collect();
        Some(setup::Msg::Scope(Box::new(Msg::Local { repos, dirs })))
    }));
    let hk = env.hooks_arc();
    env.spawn(Box::new(move || {
        Some(setup::Msg::Scope(Box::new(Msg::Gh((hk.gh_repos)()))))
    }));
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Decided(open) => {
            if open {
                app.lu.scope.phase = Phase::Open;
                app.rt(RtMsg::OpenLayer(Layer::Scope), fx);
            } else {
                release(app, fx);
            }
        }
        Msg::Local { repos, dirs } => {
            let md = &mut app.lu.scope.model;
            md.loading_local = false;
            md.add_cands(repos, Source::Local);
            md.add_dirs(dirs);
        }
        Msg::Gh(r) => {
            let md = &mut app.lu.scope.model;
            md.loading_gh = false;
            match r {
                Some(v) => md.add_cands(
                    v.into_iter().filter(|s| {
                        neil_core::cloud_discovery::valid_scope(s) && !s.ends_with('*')
                    }),
                    Source::Gh,
                ),
                None => md.gh_missing = true,
            }
        }
        Msg::Key(k) => {
            let out = app.lu.scope.model.key(k);
            act(app, out, fx);
        }
        Msg::Paste(t) => app.lu.scope.model.paste(&t),
        Msg::Esc => update(app, Msg::Key(Key::Esc), fx),
        Msg::Written(path) => {
            app.host.st.toast = Some(neil_ui::Toast::ok(format!("Saved: {path}")));
            close(app, fx);
        }
        Msg::WriteFailed(e) => {
            let md = &mut app.lu.scope.model;
            md.writing = false;
            md.write_error = Some(e);
            md.step = Step::Review;
        }
    }
}

fn act(app: &mut App, out: Out, fx: &mut Fx) {
    match out {
        Out::Nothing => {}
        Out::Skip => {
            if let Some(env) = setup::env_of(app)
                && let Some(dir) = env.hooks().state_dir.clone()
            {
                env.spawn(Box::new(move || {
                    let mut s = Saved::load(&dir);
                    s.scope_skipped = true;
                    s.save(&dir)
                        .err()
                        .map(|e| setup::Msg::Toast(format!("Choice not saved ({:?})", e.kind())))
                }));
            }
            close(app, fx);
        }
        Out::Write => {
            let Some(env) = setup::env_of(app) else {
                return;
            };
            let edits_of = app.lu.scope.model.clone();
            app.lu.scope.model.writing = true;
            app.lu.scope.model.write_error = None;
            let hk = env.hooks_arc();
            env.spawn(Box::new(move || {
                let m = match write_job(&hk, &edits_of) {
                    Ok(path) => Msg::Written(path),
                    Err(e) => Msg::WriteFailed(e),
                };
                Some(setup::Msg::Scope(Box::new(m)))
            }));
        }
    }
}

/// The profile the lists go to: the one the config names as active, else `default`.
pub fn profile_of(text: Option<&str>) -> String {
    text.and_then(|t| load_str(t).ok())
        .and_then(|c| active_profile_name(&c, None, None).ok())
        .unwrap_or_else(|| DEFAULT_PROFILE.into())
}

/// Reads the file now, renders the new text with the app's validator and writes it. Returns
/// the shown path.
fn write_job(h: &neil_ui::handle::SetupHooks, m: &Model) -> Result<String, String> {
    let existing = (h.read_config)();
    let text = existing.as_ref().map(|(_, t)| t.as_str());
    let edits = m.edits(&profile_of(text));
    let mode = if text.is_some() {
        write::Mode::Edit
    } else {
        write::Mode::New
    };
    let out =
        write::render(text, &edits, mode, &|c| h.validator.check(c)).map_err(|e| e.to_string())?;
    let path: PathBuf = existing
        .as_ref()
        .map(|(p, _)| p.clone())
        .or_else(|| h.target.clone())
        .ok_or_else(|| {
            "There is no place for the config file (HOME is not set). Run: neil init --config PATH"
                .to_string()
        })?;
    (h.write_config)(&out).map_err(|e| e.to_string())?;
    Ok(tilde(&path, h.home.as_deref()))
}

/// `~/...` when under home.
fn tilde(p: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

// ---------------------------------------------------------------------------------------
// Keys

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    if app.lu.scope.unavailable || k.kind == KeyEventKind::Release {
        return None;
    }
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let other = k
        .modifiers
        .intersects(KeyModifiers::ALT | KeyModifiers::SUPER);
    let key = match k.code {
        KeyCode::Char('s') if ctrl && !other => Key::Save,
        _ if ctrl || other => return None,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) => Key::Char(c),
        _ => return None,
    };
    Some(wrap(Msg::Key(key)))
}

pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    (!app.lu.scope.unavailable).then(|| wrap(Msg::Paste(s)))
}

// ---------------------------------------------------------------------------------------
// View

fn window(cursor: usize, n: usize, room: usize) -> usize {
    if n <= room || cursor < room / 2 {
        0
    } else {
        (cursor - room / 2).min(n - room)
    }
}

fn hint(m: &Model) -> &'static str {
    if m.typing {
        return "Enter add  Esc cancel typing  Backspace erase";
    }
    match m.step {
        Step::Review => "Enter write  Ctrl+S write  Backspace back  s later  Esc later",
        Step::Allow => "Up/Down move  Space tick  type or / add pattern  Enter next  s later",
        Step::Deny => "Up/Down move  Space tick  type or / add !pattern  Enter next  s later",
        Step::WorkDirs => "Up/Down move  Space tick  type or / add folder  Enter next  s later",
    }
}

fn intro(step: Step) -> &'static str {
    match step {
        Step::Allow => "Pick the repositories Neil may use. A pattern is owner/* or owner/name.",
        Step::Deny => "Never touch these (they win over the allow list). Leave empty to skip.",
        Step::WorkDirs => "Folders Neil looks in for local checkouts. Leave empty to skip.",
        Step::Review => "Neil will write this to the config file. Nothing is written before.",
    }
}

fn lines(app: &App, w: usize, h: usize) -> Vec<Line> {
    let st = &app.lu.scope;
    let m = &st.model;
    let mut v: Vec<Line> = vec![];
    if st.unavailable {
        v.push(row(vec![seg("Setup is not available here.", Role::Muted)]));
        return v;
    }
    // Step strip.
    let mut strip = vec![];
    for (i, s) in Step::ALL.iter().enumerate() {
        let (t, r) = if *s == m.step {
            (format!("[{}]", s.title()), Role::Accent)
        } else {
            (format!(" {} ", s.title()), Role::Muted)
        };
        strip.push(seg(format!("{}.{t}", i + 1), r));
        strip.push(seg(" ", Role::Fg));
    }
    v.push(row(strip));
    v.push(row(vec![seg(clip(intro(m.step), w), Role::Muted)]));
    v.push(blank());
    if m.step == Step::Review {
        review(m, st.target.as_deref(), w, &mut v);
    } else {
        list(m, w, h.saturating_sub(v.len() + 5), &mut v);
    }
    if m.typing {
        v.push(blank());
        let label = if m.step == Step::WorkDirs {
            "Folder"
        } else {
            "Pattern"
        };
        v.push(row(vec![
            seg(format!("{label}: "), Role::Accent),
            seg(format!("{}_", m.input), Role::Fg),
        ]));
        match &m.error {
            Some(e) => v.push(row(vec![seg(clip(e, w), Role::Danger)])),
            None if m.step != Step::WorkDirs => v.push(row(vec![seg(
                "e.g. acme/*   acme/api   !acme/old",
                Role::Muted,
            )])),
            None => v.push(row(vec![seg("e.g. ~/src   /work/code", Role::Muted)])),
        }
    }
    v
}

fn list(m: &Model, w: usize, room: usize, v: &mut Vec<Line>) {
    let rows = m.rows();
    let room = room.max(3);
    let top = window(m.cursor, rows.len(), room);
    if rows.is_empty() && !(m.loading_local || m.loading_gh) {
        v.push(row(vec![seg(
            "(nothing found: type / to add a pattern)",
            Role::Muted,
        )]));
    }
    for (i, r) in rows.iter().enumerate().skip(top).take(room) {
        let cur = if i == m.cursor && !m.typing { ">" } else { " " };
        let b = if r.checked { "[x]" } else { "[ ]" };
        let role = if r.checked { Role::Success } else { Role::Fg };
        let mut l = row(vec![
            seg(format!("{cur} {b} "), role),
            seg(clip(&r.label, w.saturating_sub(18)), role),
            seg(format!("  {}", r.tag), Role::Muted),
        ]);
        l.sel = i == m.cursor && !m.typing;
        v.push(l);
    }
    if rows.len() > room {
        v.push(row(vec![seg(
            format!(
                "  {}-{} of {}",
                top + 1,
                (top + room).min(rows.len()),
                rows.len()
            ),
            Role::Muted,
        )]));
    }
    if m.step != Step::WorkDirs {
        if m.loading_local {
            v.push(row(vec![seg("  loading local checkouts...", Role::Muted)]));
        }
        if m.loading_gh {
            v.push(row(vec![seg(
                "  loading GitHub repositories (gh)...",
                Role::Muted,
            )]));
        } else if m.gh_missing {
            v.push(row(vec![seg(
                "  GitHub: no list (gh is missing or not signed in)",
                Role::Muted,
            )]));
        }
    } else if m.loading_local {
        v.push(row(vec![seg("  loading folders...", Role::Muted)]));
    }
}

fn review(m: &Model, target: Option<&str>, w: usize, v: &mut Vec<Line>) {
    let (a, d) = (m.allows(), m.denies());
    let join = |x: &[String]| clip(&x.join(", "), w.saturating_sub(4));
    if m.is_empty() {
        v.push(row(vec![seg(
            "Nothing selected: Enter closes without writing.",
            Role::Warning,
        )]));
    }
    if !a.is_empty() {
        v.push(row(vec![seg("Neil may use", Role::Accent)]));
        v.push(row(vec![seg(format!("  {}", join(&a)), Role::Fg)]));
    } else if !d.is_empty() {
        v.push(row(vec![seg("Neil may use", Role::Accent)]));
        v.push(row(vec![seg(
            "  everything except the list below",
            Role::Fg,
        )]));
    }
    if !d.is_empty() {
        v.push(row(vec![seg("Never", Role::Accent)]));
        v.push(row(vec![seg(format!("  {}", join(&d)), Role::Fg)]));
    }
    if !m.work_dirs.is_empty() {
        v.push(row(vec![seg("Work folders", Role::Accent)]));
        v.push(row(vec![seg(
            format!("  {}", join(&m.work_dirs)),
            Role::Fg,
        )]));
    }
    v.push(blank());
    v.push(row(vec![seg(
        "Sets profiles.<profile>.repos and .cloud_scope",
        Role::Muted,
    )]));
    v.push(row(vec![seg(
        format!("Writes {}", target.unwrap_or("(no config path)")),
        Role::Muted,
    )]));
    if m.writing {
        v.push(row(vec![seg("Writing...", Role::Muted)]));
    }
    if let Some(e) = &m.write_error {
        v.push(blank());
        for l in wrap_text(e, w.saturating_sub(2)).into_iter().take(4) {
            v.push(row(vec![seg(l, Role::Danger)]));
        }
    }
}

fn wrap_text(t: &str, w: usize) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for word in t.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > w {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn view(app: &App) -> Node<RootMsg> {
    let w = usize::from(app.cols.saturating_sub(8).clamp(20, 64));
    let h = usize::from(app.rows.saturating_sub(6).clamp(8, 24));
    let st = &app.lu.scope;
    let mut rows = lines(app, w, h);
    rows.truncate(h.saturating_sub(1));
    while rows.len() < h.saturating_sub(1) {
        rows.push(blank());
    }
    rows.push(row(vec![seg(clip(hint(&st.model), w), Role::Muted)]));
    col(
        "border rounded bg-surface2 px-1",
        [col(
            &format!("w-{w} h-{h}"),
            [Node::leaf("grow", Doc(rows))],
        )],
    )
    .title("Repositories")
    .overlay(Placement::Center)
    .trap(|k| (k.code == KeyCode::Esc && k.modifiers.is_empty()).then(|| wrap(Msg::Esc)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_follows_the_cursor() {
        assert_eq!(window(0, 5, 10), 0);
        assert_eq!(window(9, 30, 10), 4);
        assert_eq!(window(29, 30, 10), 20);
    }

    #[test]
    fn profile_follows_the_config() {
        assert_eq!(profile_of(None), "default");
        let t = "[global]\ndefault_profile = \"work\"\n[profiles.work]\nlabel = \"W\"\n";
        assert_eq!(profile_of(Some(t)), "work");
    }
}
