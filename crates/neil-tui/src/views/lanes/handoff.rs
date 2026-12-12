//! The handoff card `H` (docs/design/tui/11-strategy-r2.md S4; `docs/CLOUD_FOLLOW.md`).
//!
//! * A local session: "Continue in cloud". Read-only checks (repository allowed, tree clean,
//!   branch pushed, not behind), each a `✓`/`✗`/`?` line with its fix. Fixes: `p` asks the
//!   session to commit and push (a line the user sees in its pane), `c` copies the brief,
//!   `r` checks again. Neil never pushes. When every check passes the brief (assembled
//!   without a model) is an editable field; `Ctrl+S` starts the cloud session on the branch.
//! * A cloud session: "Work on it here". Where the work lands, in words (this folder, or a
//!   separate worktree and why); `←/→` picks teleport or a new session alongside; `Ctrl+S`.
//!
//! Linked rows carry `→` (continued in the cloud) or `←` (came from a local session); `o` on
//! either jumps to the other. Every store call runs on a [`Job`].
use super::Msg as Lanes;
use super::rows::ARow;
use crate::rt::Fx;
use crate::ui::textarea::{Edit, TextArea};
use crate::ui::{Node, col, modal, text};
use crate::views::status::{Badge, HANDOFF_IN, HANDOFF_OUT};
use crate::{App, Msg as Root};
use neil_core::{SessionId, project::ActivityId, project::ActivityKind};
use neil_orchestrator::branch_here::LocalRoute;
use neil_orchestrator::handoff::{Check, FixAction, Link, all_pass};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Hit id of the brief field.
pub const BRIEF_ID: &str = "lanes.handoff.brief";

/// Work off the loop.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Links,
    Checks(SessionId),
    AskPush(SessionId),
    Cloud(SessionId, String),
    Route(SessionId),
    /// `true`: teleport; `false`: a new local session alongside.
    Local(SessionId, bool),
}

/// The checks and the assembled brief of a local session.
pub type Checked = Result<(Vec<Check>, String), String>;

#[derive(Debug)]
pub enum Side {
    /// `None`: reading.
    ToCloud {
        checks: Option<Checked>,
        brief: Option<TextArea>,
    },
    ToLocal {
        route: Option<Result<LocalRoute, String>>,
        /// 0: teleport, 1: alongside.
        choice: usize,
    },
}

#[derive(Debug)]
pub struct Card {
    pub session: SessionId,
    pub title: String,
    pub side: Side,
    pub error: Option<String>,
    pub busy: bool,
}

impl Card {
    /// The brief as the user left it (the field), else as assembled.
    pub fn brief(&self) -> Option<String> {
        match &self.side {
            Side::ToCloud { brief: Some(b), .. } => Some(b.text()),
            Side::ToCloud {
                checks: Some(Ok((_, b))),
                ..
            } => Some(b.clone()),
            _ => None,
        }
    }
    fn typing(&self) -> bool {
        matches!(self.side, Side::ToCloud { brief: Some(_), .. })
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub links: Vec<Link>,
    pub card: Option<Card>,
    pub pending: Vec<Job>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// `H` on the selected activity.
    Open,
    Links(Result<Vec<Link>, String>),
    Checked(Checked),
    Route(Result<LocalRoute, String>),
    AskPush,
    CopyBrief,
    Recheck,
    /// `←/→` on the route choice.
    Choose(i32),
    Start,
    /// A key of the brief field.
    Key(KeyEvent),
    Paste(String),
    /// A start or a fix finished: the status line, or why not.
    Done(Result<String, String>),
    Back,
    /// `o` on a linked row: select the other one.
    Jump(ActivityId),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Handoff(m))
}

/// Asks for the links again (a lanes reload).
pub fn want(app: &mut App) {
    if !app.lanes.handoff.pending.contains(&Job::Links) {
        app.lanes.handoff.pending.push(Job::Links);
    }
    run_pending(app);
}

fn run_pending(app: &mut App) {
    let Some(s) = app.home.store.clone() else {
        app.lanes.handoff.pending.clear();
        return;
    };
    let Some(j) = app.jobs.as_ref() else {
        return;
    };
    for job in std::mem::take(&mut app.lanes.handoff.pending) {
        let s = s.clone();
        j.run(move |send| run(job, s.as_ref(), &|m| send(wrap(m))));
    }
}

/// Runs one job against the store. BLOCKS: a job thread only.
pub fn run(job: Job, s: &dyn crate::views::home::store::Store, send: &dyn Fn(Msg)) {
    match job {
        Job::Links => send(Msg::Links(s.handoff_links())),
        Job::Checks(id) => send(Msg::Checked(s.handoff_checks(&id))),
        Job::Route(id) => send(Msg::Route(s.handoff_route(&id))),
        Job::AskPush(id) => send(Msg::Done(s.handoff_ask_push(&id))),
        Job::Cloud(id, brief) => send(Msg::Done(s.handoff_cloud(&id, &brief))),
        Job::Local(id, teleport) => send(Msg::Done(s.handoff_local(&id, teleport))),
    }
}

fn session_of(x: &neil_storage::ActivityRow) -> Option<SessionId> {
    x.kind.is_session().then(|| x.key.parse().ok()).flatten()
}

fn open(app: &mut App) {
    let x = match super::selected(app) {
        Some(super::ASel::Act(a)) => app.home.snap.acts.iter().find(|x| x.id == a).cloned(),
        _ => None,
    };
    let Some((x, id)) = x.and_then(|x| session_of(&x).map(|id| (x, id))) else {
        app.lanes.status = "Handoff is for sessions: select a local or a cloud session".into();
        return;
    };
    let st = &mut app.lanes.handoff;
    let side = if x.kind == ActivityKind::Local {
        st.pending.push(Job::Checks(id.clone()));
        Side::ToCloud {
            checks: None,
            brief: None,
        }
    } else {
        st.pending.push(Job::Route(id.clone()));
        Side::ToLocal {
            route: None,
            choice: 0,
        }
    };
    st.card = Some(Card {
        session: id,
        title: x.title.clone(),
        side,
        error: None,
        busy: false,
    });
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let st = &mut app.lanes.handoff;
    match m {
        Msg::Open => open(app),
        Msg::Links(r) => match r {
            Ok(v) => st.links = v,
            Err(e) => app.lanes.status = e,
        },
        Msg::Back => st.card = None,
        Msg::Jump(a) => {
            super::find::jump(app, super::find::Target::Act(a), fx);
            return;
        }
        Msg::Done(r) => {
            st.pending.push(Job::Links);
            let starting = st.card.as_ref().is_some_and(|c| c.busy);
            match r {
                Ok(line) => {
                    app.lanes.status = line;
                    if starting {
                        app.lanes.handoff.card = None;
                        crate::views::home::update(app, crate::views::home::Msg::Reload, fx);
                    }
                }
                Err(e) => match st.card.as_mut() {
                    Some(c) => {
                        c.busy = false;
                        c.error = Some(e);
                    }
                    None => app.lanes.fail(e),
                },
            }
        }
        m => {
            let Some(c) = st.card.as_mut() else {
                return;
            };
            c.error = None;
            let id = c.session.clone();
            match (m, &mut c.side) {
                (Msg::Checked(r), Side::ToCloud { checks, brief }) => {
                    *brief = match &r {
                        Ok((v, b)) if all_pass(v) => Some(TextArea::with_text(b)),
                        _ => None,
                    };
                    *checks = Some(r);
                }
                (Msg::Route(r), Side::ToLocal { route, choice }) => {
                    *choice = 0;
                    *route = Some(r);
                }
                (Msg::Recheck, Side::ToCloud { checks, brief }) => {
                    *checks = None;
                    *brief = None;
                    st.pending.push(Job::Checks(id));
                }
                (Msg::AskPush, Side::ToCloud { checks, .. }) => {
                    let can = matches!(checks, Some(Ok((v, _)))
                        if v.iter().any(|c| !c.ok() && c.action == FixAction::AskPush));
                    if can {
                        st.pending.push(Job::AskPush(id));
                    } else {
                        c.error = Some("No check asks the session to push".into());
                    }
                }
                (Msg::CopyBrief, Side::ToCloud { .. }) => {
                    if let Some(b) = c.brief() {
                        app.lanes.status = "Brief copied".into();
                        super::update(app, Lanes::Copy(b), fx);
                    }
                    return;
                }
                (Msg::Choose(by), Side::ToLocal { choice, .. }) => {
                    *choice = (*choice as i64 + i64::from(by)).rem_euclid(2) as usize;
                }
                (Msg::Key(k), Side::ToCloud { brief: Some(b), .. }) => match b.key(&k) {
                    Edit::Send => start(c, &mut st.pending),
                    Edit::Cancel => st.card = None,
                    _ => {}
                },
                (Msg::Paste(t), Side::ToCloud { brief: Some(b), .. }) => {
                    b.paste(&t);
                }
                (Msg::Start, _) => start(c, &mut st.pending),
                _ => {}
            }
        }
    }
    run_pending(app);
}

fn start(c: &mut Card, pending: &mut Vec<Job>) {
    if c.busy {
        return;
    }
    let job = match &c.side {
        Side::ToCloud { brief: Some(b), .. } if b.text().trim().is_empty() => {
            c.error = Some("The brief is empty".into());
            return;
        }
        Side::ToCloud { brief: Some(b), .. } => Job::Cloud(c.session.clone(), b.text()),
        Side::ToCloud { .. } => {
            c.error = Some("Every check must pass first (p asks the session to push)".into());
            return;
        }
        Side::ToLocal {
            route: Some(Ok(_)),
            choice,
        } => Job::Local(c.session.clone(), *choice == 0),
        Side::ToLocal { .. } => {
            c.error = Some("No route to this machine (see the reason above)".into());
            return;
        }
    };
    c.busy = true;
    pending.push(job);
}

/// Whether the brief field has the keyboard.
pub fn typing(app: &App) -> bool {
    app.lanes.handoff.card.as_ref().is_some_and(Card::typing)
}

/// Keys while the card is open.
pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let c = app.lanes.handoff.card.as_ref()?;
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && k.code == KeyCode::Char('s') {
        return Some(wrap(Msg::Start));
    }
    if c.typing() {
        return Some(wrap(Msg::Key(*k)));
    }
    if ctrl || k.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    let m = match (k.code, &c.side) {
        (KeyCode::Esc, _) => Msg::Back,
        (KeyCode::Char('p'), Side::ToCloud { .. }) => Msg::AskPush,
        (KeyCode::Char('c'), Side::ToCloud { .. }) => Msg::CopyBrief,
        (KeyCode::Char('r'), Side::ToCloud { .. }) => Msg::Recheck,
        (KeyCode::Left | KeyCode::Char('h'), Side::ToLocal { .. }) => Msg::Choose(-1),
        (KeyCode::Right | KeyCode::Char('l'), Side::ToLocal { .. }) => Msg::Choose(1),
        (KeyCode::Enter, Side::ToLocal { .. }) => Msg::Start,
        _ => return None,
    };
    Some(wrap(m))
}

/// A paste while the brief field is open.
pub fn paste(app: &App, t: String) -> Option<Root> {
    typing(app).then(|| wrap(Msg::Paste(t)))
}

/// The other end of activity `x`'s handoff link: (`true`: `x` is the local side, the other).
fn other_of(app: &App, x: &neil_storage::ActivityRow) -> Option<(bool, SessionId)> {
    let id = session_of(x)?;
    app.lanes.handoff.links.iter().find_map(|l| {
        if l.local == id {
            Some((true, l.cloud.clone()))
        } else if l.cloud == id {
            Some((false, l.local.clone()))
        } else {
            None
        }
    })
}

/// `o` on a linked row: the other row's activity (`None`: no link, or it is not listed).
pub fn jump_target(app: &App, a: ActivityId) -> Option<Msg> {
    let x = app.home.snap.acts.iter().find(|x| x.id == a)?;
    let (_, other) = other_of(app, x)?;
    let y = (app.home.snap.acts.iter()).find(|y| y.key == other.as_str())?;
    Some(Msg::Jump(y.id))
}

/// Appends `→` / `←` to the status of every linked session row.
pub fn mark_rows(app: &App, rows: &[ARow], badges: &mut [Badge]) {
    if app.lanes.handoff.links.is_empty() {
        return;
    }
    for (r, b) in rows.iter().zip(badges.iter_mut()) {
        let ARow::Act { idx, .. } = r else { continue };
        let Some(x) = app.home.snap.acts.get(*idx) else {
            continue;
        };
        if let Some((local, _)) = other_of(app, x) {
            b.cells.push(if local { HANDOFF_OUT } else { HANDOFF_IN });
        }
    }
}

/// Details lines of activity `x`: where its work went or came from, and the keys.
pub fn details(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    let Some((local, other)) = other_of(app, x) else {
        return vec![];
    };
    let name = (app.home.snap.acts.iter())
        .find(|y| y.key == other.as_str())
        .map_or_else(|| other.to_string(), |y| y.title.clone());
    let line = if local {
        format!("{} cloud: continued as \"{name}\"", HANDOFF_OUT.0)
    } else {
        format!("{} local: continues \"{name}\"", HANDOFF_IN.0)
    };
    vec![
        text(line).class("text-info truncate shrink-0").into(),
        text("o jumps to the other session")
            .class("text-muted truncate shrink-0")
            .into(),
    ]
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let c = app.lanes.handoff.card.as_ref()?;
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let wrapped = |t: String, class: &str| -> Node<Root> {
        text(t).class(&format!("{class} wrap shrink-0")).into()
    };
    // Wide terminals get a wider card (the kit takes `w-N` up to 512); the brief reads better.
    let wd = app.cols.saturating_sub(6).clamp(30, 100);
    let h = app.rows.saturating_sub(4).clamp(8, 28);
    let mut body: Vec<Node<Root>> = vec![];
    let (title, keys): (&str, &[&[(&str, &str)]]) = match &c.side {
        Side::ToCloud { checks, brief } => {
            match checks {
                None => body.push(muted("Checking the branch (read-only, no fetch)…".into())),
                Some(Err(e)) => body.push(wrapped(format!("Cannot check: {e}"), "text-warning")),
                Some(Ok((v, _))) => {
                    for ch in v {
                        let class = match ch.state {
                            neil_orchestrator::handoff::CheckState::Pass => "text-success",
                            neil_orchestrator::handoff::CheckState::Fail => "text-danger",
                            neil_orchestrator::handoff::CheckState::Unknown => "text-warning",
                        };
                        body.push(
                            text(format!("{} {}", ch.glyph(), ch.line))
                                .class(&format!("{class} truncate shrink-0"))
                                .into(),
                        );
                        if !ch.fix.is_empty() {
                            body.push(muted(format!("  fix: {}", ch.fix)));
                        }
                    }
                }
            }
            match brief {
                Some(b) => {
                    body.push(muted("Brief (edit before the start):".into()));
                    let rows = h.saturating_sub(10).max(3);
                    body.push(Node::leaf(
                        &format!("h-{rows} shrink-0"),
                        b.view(BRIEF_ID, "What the cloud session should do", true),
                    ));
                    ("Continue in cloud", &[hints::HANDOFF_BRIEF])
                }
                None => ("Continue in cloud", &[hints::HANDOFF_CHECKS]),
            }
        }
        Side::ToLocal { route, choice } => {
            match route {
                None => body.push(muted("Looking at this machine's checkout…".into())),
                Some(Err(e)) => body.push(wrapped(format!("No route here: {e}"), "text-warning")),
                Some(Ok(r)) => {
                    let mark = |i: usize| if *choice == i { "(•)" } else { "( )" };
                    body.push(wrapped(format!("Where: {}", r.why()), "text-info"));
                    body.push(muted(format!(
                        "{} Teleport: continue this conversation here",
                        mark(0)
                    )));
                    body.push(muted(format!(
                        "{} Alongside: a new local session on its own branch",
                        mark(1)
                    )));
                }
            }
            ("Work on it here", &[hints::HANDOFF_LOCAL])
        }
    };
    if c.busy {
        body.push(muted("Starting…".into()));
    }
    if let Some(e) = &c.error {
        body.push(wrapped(e.clone(), "text-danger"));
    }
    body.push(muted(hints::fit(keys, usize::from(wd.saturating_sub(4)))));
    Some(modal(
        &format!("{title} · {}", c.title),
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}
