//! Instances that know each other (`tui9-instances`, docs/PROFILES.md): the `I` card, the
//! `⧉` row glyph of a session open in another instance, its "live in <name>" line, the ask
//! before this window takes its keyboard, and the `schedules: run by …` /
//! `instances: unknown` line under Projects.
//!
//! Everything here reads the snapshot the heartbeat job published
//! ([`neil_core::instance::current`]); [`watch`] passes it in as a message, so a view never
//! touches the registry file.

use super::rows::ARow;
use super::{Msg as Lanes, root};
use crate::rt::Fx;
use crate::ui::{Node, col, modal, text};
use crate::views::status::{Badge, ELSEWHERE};
use crate::{App, Msg as Root};
use neil_core::instance::Snapshot;
use neil_core::project::ActivityKind;
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::sync::Arc;

/// The row glyph of a session open in another instance.
pub const GLYPH: &str = ELSEWHERE.0;

#[derive(Debug, Default)]
pub struct State {
    /// The last heartbeat's snapshot (`None`: no registry, e.g. tests and the demo).
    pub snap: Option<Arc<Snapshot>>,
    /// The `I` card is open.
    pub card: bool,
    /// `Enter`/`i` on a session live in that instance: `y` takes the keyboard here.
    pub ask: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Snap(Arc<Snapshot>),
    Open,
    Close,
    /// `y` on the ask: this window takes the keyboard.
    Take,
    /// Any other key on the ask.
    Keep,
}

pub fn wrap(m: Msg) -> Root {
    root(Lanes::Instances(m))
}

fn now(app: &App) -> i64 {
    (app.clock)()
}

/// The name of the other instance where session `key` is live.
pub fn live_in<'a>(app: &'a App, key: &str) -> Option<&'a str> {
    app.lanes.instances.snap.as_ref()?.live_in(key, now(app))
}

fn session_row(x: &neil_storage::ActivityRow) -> bool {
    matches!(x.kind, ActivityKind::Local | ActivityKind::Cloud)
}

/// The selected session activity's other instance, if it is live there.
fn selected_elsewhere(app: &App) -> Option<(String, bool)> {
    let Some(super::rows::ASel::Act(a)) = super::selected(app) else {
        return None;
    };
    let x = app.home.snap.acts.iter().find(|x| x.id == a)?;
    if !session_row(x) {
        return None;
    }
    let name = live_in(app, &x.key)?.to_string();
    Some((name, x.kind == ActivityKind::Local))
}

/// The selected session is live in another instance (its Details stay read-only).
pub fn elsewhere(app: &App) -> bool {
    selected_elsewhere(app).is_some()
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let st = &mut app.lanes.instances;
    match m {
        Msg::Snap(s) => st.snap = Some(s),
        Msg::Open => st.card = true,
        Msg::Close => st.card = false,
        Msg::Take => {
            if let Some(name) = st.ask.take() {
                app.lanes.status =
                    format!("Typing here; {name} still shows the session and can type too");
                super::enter_term(app, fx);
            }
        }
        Msg::Keep => {
            if let Some(name) = st.ask.take() {
                app.lanes.status = format!("Not taken: the keyboard stays in {name}");
            }
        }
    }
}

/// `Enter`/`i` in Details: `true` when this module took it (asked, or said why not).
pub fn asks(app: &mut App) -> bool {
    let Some((name, local)) = selected_elsewhere(app) else {
        return false;
    };
    let hosted = match super::selected(app) {
        Some(super::rows::ASel::Act(a)) => {
            let id = super::session_of(app, a);
            id.is_some() && app.lanes.opened == id
        }
        _ => false,
    };
    if !local || !hosted {
        app.lanes.status = format!(
            "Live in {name}: its terminal is there, type in that window (this Neil does not host it)"
        );
        return true;
    }
    app.lanes.status = format!("Live in {name}: y takes the keyboard here, any other key keeps it");
    app.lanes.instances.ask = Some(name);
    true
}

/// Keys of the card and the ask; `None` when neither is open.
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    let st = &app.lanes.instances;
    let chord = k
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    if st.ask.is_some() {
        if chord {
            return None;
        }
        return Some(Some(wrap(if k.code == KeyCode::Char('y') {
            Msg::Take
        } else {
            Msg::Keep
        })));
    }
    if !st.card || chord {
        return None;
    }
    Some(match k.code {
        KeyCode::Esc | KeyCode::Enter | KeyCode::Char('I' | 'q') => Some(wrap(Msg::Close)),
        _ => None,
    })
}

/// Appends [`ELSEWHERE`] to the status of every session row live in another instance.
pub fn mark_rows(app: &App, rows: &[ARow], badges: &mut [Badge]) {
    if app.lanes.instances.snap.is_none() {
        return;
    }
    for (r, b) in rows.iter().zip(badges.iter_mut()) {
        let ARow::Act { idx, .. } = r else { continue };
        let Some(x) = app.home.snap.acts.get(*idx) else {
            continue;
        };
        if session_row(x) && live_in(app, &x.key).is_some() {
            b.cells.push(ELSEWHERE);
        }
    }
}

fn warn(s: String) -> Node<Root> {
    text(s).class("text-info truncate shrink-0").into()
}

fn muted(s: String) -> Node<Root> {
    text(s).class("text-muted wrap shrink-0").into()
}

/// Details lines of activity `x` when it is live in another instance.
pub fn details(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    if !session_row(x) {
        return vec![];
    }
    let Some(name) = live_in(app, &x.key) else {
        return vec![];
    };
    vec![
        warn(format!("{GLYPH} live in {name}")),
        muted("Enter/i asks before this window takes the keyboard".into()),
        text(String::new()).class("h-1 shrink-0").into(),
    ]
}

/// The line over a session pane that is live in another instance (read-only here).
pub fn banner(app: &App, id: &neil_core::SessionId) -> Option<Node<Root>> {
    let name = live_in(app, id.as_str())?;
    Some(warn(format!(
        "{GLYPH} live in {name} · read-only here, Enter/i asks to type"
    )))
}

/// `instances: unknown`, or `schedules: run by <name>` when another instance leads this
/// one's profile; nothing for a single instance.
pub fn status_line(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.instances.snap.as_ref()?;
    let t = now(app);
    let line = match s.trouble(t) {
        Some(w) => w.to_string(),
        None => format!("schedules: run by {}", s.run_by(&s.mine()?.profile, t)?),
    };
    Some(text(line).class("text-muted truncate shrink-0").into())
}

/// The `I` card: one line per live instance, oldest (the leader) first.
pub fn view(app: &App) -> Option<Node<Root>> {
    let st = &app.lanes.instances;
    if !st.card {
        return None;
    }
    let t = now(app);
    let mut body: Vec<Node<Root>> = vec![];
    match &st.snap {
        None => body.push(muted(
            "No registry here: this Neil runs alone (demo, or the registry was never read).".into(),
        )),
        Some(s) => {
            if let Some(w) = s.trouble(t) {
                body.push(
                    text(format!(
                        "{w}: the registry could not be read; the last rows are shown"
                    ))
                    .class("text-warning wrap shrink-0")
                    .into(),
                );
            }
            let mut peers: Vec<_> = (s.peers.iter())
                .filter(|p| p.nonce == s.me || p.alive(t))
                .collect();
            peers.sort_by_key(|p| (p.started_ms, p.nonce.clone()));
            let w = peers
                .iter()
                .map(|p| p.name.chars().count())
                .max()
                .unwrap_or(4);
            for p in peers {
                let me = if p.nonce == s.me { " (this)" } else { "" };
                let leads = s.leads(p, t);
                let leads = if leads.is_empty() {
                    "—".to_string()
                } else {
                    leads.join(", ")
                };
                body.push(
                    text(format!("{:<w$}  {}{me}", p.name, p.profile))
                        .class(if me.is_empty() {
                            "truncate shrink-0"
                        } else {
                            "text-accent truncate shrink-0"
                        })
                        .into(),
                );
                body.push(muted(format!(
                    "{:<w$}  schedules: {leads} · sessions open: {}",
                    "",
                    p.sessions.len()
                )));
            }
        }
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    body.push(muted(hints::fit(
        &[hints::INSTANCES],
        usize::from(wd.saturating_sub(4)),
    )));
    let h = app.rows.saturating_sub(4).clamp(8, 20);
    Some(modal(
        "Instances",
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Close),
    ))
}

/// Passes each new heartbeat snapshot to the loop (checked every heartbeat; a message only
/// when it changed). Live app only; tests send [`Msg::Snap`].
pub fn watch(jobs: &crate::app::Jobs) {
    let w = jobs.wake().clone();
    jobs.handle().rt.spawn(neil_core::task::boxed(async move {
        let mut last: Option<Arc<Snapshot>> = None;
        loop {
            // The heartbeat's own cadence: a faster check finds nothing new and costs idle
            // wake-ups (the probe's context-switch budget).
            tokio::time::sleep(std::time::Duration::from_millis(
                neil_core::instance::BEAT_MS as u64,
            ))
            .await;
            let Some(s) = neil_core::instance::current() else {
                continue;
            };
            if last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &s)) {
                continue;
            }
            last = Some(s.clone());
            w.send(Root::Lanes(Lanes::Instances(Msg::Snap(s))));
        }
    }));
}
