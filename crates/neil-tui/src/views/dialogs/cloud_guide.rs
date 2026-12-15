//! Cloud guide (4.7): "Try cloud discovery" as a modal list of six self-checking steps.
//! `neil_ui::cloud_guide` decides; this file turns keys into its events, carries out the
//! commands it returns through the app's hooks off the loop (H3) and paints its view. The
//! raw `gh` replies are reduced by the model at once; nothing secret is held or shown.

use super::slack::kit::{self, In, Ln};
use crate::rt::Fx;
use crate::ui::{Kind, Node, Role};
use crate::views::dialogs::Msg as DlgMsg;
use crate::{App, Msg as RootMsg};
use neil_ui::cloud_guide::{self as cg, CloudGuide, GuideCmd, GuideEvent, RootRow, Write};
use neil_ui::handle::{CloudGuideHooks, ViewsFn};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Numbers the config writes (the undo window expires per write).
static SEQ: AtomicU32 = AtomicU32::new(1);

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {
    pub guide: Option<CloudGuide>,
    /// Cloned out of the app handle when the dialog opens (tests put fakes here).
    pub hooks: Option<CloudGuideHooks>,
    /// The session rows the "root row" check reads.
    pub views: Option<Arc<ViewsFn>>,
    /// The test prompt the guide asked a new session for; the new-session wizard takes it.
    pub new_session: Option<String>,
    /// Starts a cloud session (a test puts a fake; live it is the app's spawn, see
    /// [`new_session`]).
    pub spawner: Option<Arc<SpawnFn>>,
}

/// Starts a session; the id, or why not.
pub type SpawnFn = dyn Fn(neil_orchestrator::SpawnRequest) -> Result<String, String> + Send + Sync;

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {
    Key(KeyEvent),
    /// A result from a hook, or the undo window closing.
    Event(Box<GuideEvent>),
    /// The session the guide asked for was started, or not (off the loop).
    Spawned(Result<String, String>),
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(DlgMsg::CloudGuide(m))
}

fn dup(h: &CloudGuideHooks) -> CloudGuideHooks {
    CloudGuideHooks {
        gh_user: h.gh_user.clone(),
        gh_events: h.gh_events.clone(),
        gh_refs: h.gh_refs.clone(),
        config: h.config.clone(),
        doctor: h.doctor.clone(),
        add_source: h.add_source.clone(),
        set_status_ref: h.set_status_ref.clone(),
        undo: h.undo.clone(),
        start: h.start,
    }
}

/// `Msg::Open(Kind::CloudGuide)`: starts the checks (the demo's fixture runs none).
pub fn open(app: &mut App, fx: &mut Fx) {
    if let Some(j) = &app.jobs {
        let h = j.handle();
        app.dialogs.cloud_guide.hooks = h.cloud_guide.as_ref().map(dup);
        app.dialogs.cloud_guide.views = Some(h.views.clone());
    }
    let s = &mut app.dialogs.cloud_guide;
    s.guide = None;
    let Some(h) = &s.hooks else { return };
    if let Some(k) = h.start {
        s.guide = Some(cg::demo_state(k));
        return;
    }
    let (g, cmds) = CloudGuide::open();
    s.guide = Some(g);
    for c in cmds {
        exec(app, fx, c);
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let ev = match m {
        Msg::Key(k) => match kit::input(&k, false) {
            Some(In::Chord(c)) => GuideEvent::Key(c),
            _ => return,
        },
        Msg::Event(e) => *e,
        Msg::Spawned(Ok(_)) => {
            app.dialogs.cloud_guide.guide = None;
            kit::close(app);
            return toast(app, Kind::Success, "Started the cloud test session");
        }
        Msg::Spawned(Err(e)) => {
            return toast(app, Kind::Warning, &format!("Session not started: {e}"));
        }
    };
    let s = &mut app.dialogs.cloud_guide;
    let Some(g) = s.guide.as_mut() else {
        if matches!(ev, GuideEvent::Key(_)) {
            kit::close(app);
        }
        return;
    };
    let cmds = cg::reduce(g, ev);
    if g.closed {
        s.guide = None;
        kit::close(app);
    }
    for c in cmds {
        exec(app, fx, c);
    }
}

fn ev(e: GuideEvent) -> RootMsg {
    msg(Msg::Event(Box::new(e)))
}

fn exec(app: &mut App, fx: &mut Fx, c: GuideCmd) {
    let s = &app.dialogs.cloud_guide;
    let Some(h) = &s.hooks else { return };
    match c {
        GuideCmd::Close => {}
        GuideCmd::RunAuth => {
            let f = h.gh_user.clone();
            kit::run(app, fx, move || f(), |r| ev(GuideEvent::Auth(r)));
        }
        GuideCmd::RunConfig => {
            let f = h.config.clone();
            kit::run(app, fx, move || f(), |r| ev(GuideEvent::Config(r)));
        }
        GuideCmd::RunDoctor => {
            let f = h.doctor.clone();
            kit::run(app, fx, move || f(), |r| ev(GuideEvent::Doctor(r)));
        }
        GuideCmd::RunEvents { login } => {
            let f = h.gh_events.clone();
            kit::run(app, fx, move || f(&login), |r| ev(GuideEvent::Events(r)));
        }
        GuideCmd::RunRefs { repos } => {
            let f = h.gh_refs.clone();
            let work = move || {
                repos
                    .into_iter()
                    .take(10)
                    .map(|r| {
                        let res = f(&r);
                        (r, res)
                    })
                    .collect::<Vec<_>>()
            };
            kit::run(app, fx, work, |v| ev(GuideEvent::Refs(v)));
        }
        GuideCmd::CheckRows => {
            let views = s.views.clone();
            let work = move || rows(views.as_deref());
            kit::run(app, fx, work, |r| ev(GuideEvent::Rows(r)));
        }
        GuideCmd::AddSource => {
            let f = h.add_source.clone();
            write(app, fx, Write::AddSource, f);
        }
        GuideCmd::SetStatusRef(on) => {
            let f = h.set_status_ref.clone();
            write(app, fx, Write::StatusRef(on), Arc::new(move || f(on)));
        }
        GuideCmd::Undo => {
            let f = h.undo.clone();
            kit::run(app, fx, move || f(), |r| ev(GuideEvent::Undone(r)));
        }
        // The test prompt, the setup script or the login command: no secret in any.
        GuideCmd::Copy(text) => {
            let work = move || neil_ui::clip::copy(&text);
            kit::run(app, fx, work, |r| ev(GuideEvent::Copied(r)));
        }
        GuideCmd::NewSession(t) => new_session(app, fx, t),
    }
}

/// The test prompt goes to a new cloud session through the app's spawn (off the loop); the
/// guide closes when it started. Without a way to spawn (no handle) the prompt is kept and
/// the guide says to copy it.
fn new_session(app: &mut App, fx: &mut Fx, task: String) {
    use neil_orchestrator::SpawnRequest;
    app.dialogs.cloud_guide.new_session = Some(task.clone());
    let req = SpawnRequest {
        task,
        title: Some("Cloud discovery test".into()),
        location: Some(neil_core::Location::Cloud),
        ..Default::default()
    };
    if let Some(f) = app.dialogs.cloud_guide.spawner.clone() {
        return kit::run(app, fx, move || f(req), |r| msg(Msg::Spawned(r)));
    }
    if let Some(j) = app.jobs.clone() {
        // Jobs tells the outcome as a toast and reads the board.
        j.run_more(neil_ui::Cmd::Spawn(req));
        app.dialogs.cloud_guide.guide = None;
        return kit::close(app);
    }
    if let Some(g) = app.dialogs.cloud_guide.guide.as_mut() {
        g.notice =
            Some("Press c to copy the test prompt, then start a new session with it.".into());
    }
}

fn toast(app: &mut App, kind: Kind, t: &str) {
    crate::views::toasts::toast(app, kind, t);
}

/// The cloud session rows the "root row" check counts (a read of the board's views).
fn rows(views: Option<&ViewsFn>) -> Vec<RootRow> {
    views
        .map(|v| v())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| {
            v.location == neil_core::Location::Cloud
                && (v.facts.state == "discovered" || v.facts.state.starts_with("cloud_"))
        })
        .map(|v| RootRow {
            repo: v.facts.repo.unwrap_or_default(),
            state: v.facts.state,
        })
        .collect()
}

/// A config write, then the timer that closes its undo window.
fn write(
    app: &mut App,
    fx: &mut Fx,
    what: Write,
    f: Arc<dyn Fn() -> Result<String, String> + Send + Sync>,
) {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let work = move || (what, f(), seq);
    kit::run(app, fx, work, |(what, res, seq)| {
        ev(GuideEvent::Written { what, res, seq })
    });
    kit::after(app, cg::UNDO_SECS, ev(GuideEvent::UndoExpired(seq)));
}

pub fn view(app: &App) -> Node<RootMsg> {
    let w = kit::inner_w(app);
    let key = |k| msg(Msg::Key(k));
    let title = "Try cloud discovery";
    let Some(g) = &app.dialogs.cloud_guide.guide else {
        let l = vec![Ln::plain("The cloud guide is not available here.")];
        return kit::frame(app, title, l, (0, 0), &[kit::hint("Esc", "close")], key);
    };
    let v = cg::view(g);
    let mut lines = vec![Ln::muted(if v.restart_note {
        "Six short steps. Each one checks itself.  Restart Neil to apply."
    } else {
        "Six short steps. Each one checks itself."
    })];
    let mut focus = (0, 0);
    for s in &v.steps {
        let at = lines.len();
        let mark = if s.selected { ">" } else { " " };
        let chip = s
            .chip
            .map(|(c, word)| format!("  {} {word}", c.glyph()))
            .unwrap_or_default();
        let role = s
            .chip
            .map_or(Role::Fg, |(c, _)| crate::ui::tone::timeline(c.tone()));
        let head = format!("{mark} {}. {}{chip}", s.n, s.title);
        let n = s.n.saturating_sub(1);
        lines.push(
            Ln::new(kit::clip(&head, w), role)
                .bold()
                .sel(s.selected)
                .hit(n),
        );
        if !s.selected {
            lines.push(Ln::muted(kit::clip(&format!("     {}", s.summary), w)).hit(n));
            continue;
        }
        for l in &s.lines {
            let role = crate::ui::tone::timeline(l.tone);
            lines.extend(
                kit::wrap(&l.text, w.saturating_sub(5))
                    .into_iter()
                    .map(|t| Ln::new(format!("     {t}"), role)),
            );
        }
        for r in &s.table {
            lines.push(Ln::plain(kit::clip(
                &format!("     {}  {}  {}", r[0], r[1], r[2]),
                w,
            )));
        }
        for (t, hl) in &s.trouble {
            let mark = if *hl { "\u{25B8} " } else { "  " };
            let role = if *hl { Role::Warning } else { Role::Muted };
            lines.extend(
                kit::wrap(t, w.saturating_sub(7))
                    .into_iter()
                    .map(|t| Ln::new(format!("     {mark}{t}"), role)),
            );
        }
        if !s.keys.is_empty() {
            let keys: Vec<String> = s.keys.iter().map(|(k, l)| format!("[{k}] {l}")).collect();
            lines.push(Ln::new(
                kit::clip(&format!("     {}", keys.join("  ")), w),
                Role::Accent,
            ));
        }
        focus = (at, lines.len() - 1);
    }
    if let Some(n) = &v.notice {
        lines.push(Ln::blank());
        lines.extend(kit::wrap(n, w).into_iter().map(|t| Ln::new(t, Role::Info)));
    }
    kit::frame(app, title, lines, focus, &v.hints, key)
}
