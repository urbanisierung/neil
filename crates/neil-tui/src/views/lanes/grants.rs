//! Session grants in the lanes (TUI round 3, E9; `docs/GRANTS.md`).
//!
//! `G` on a local session that waits on an MCP tool prompt opens the dialog: the tool, each
//! scalar argument as a pin row (identifier-like ones pre-checked, values the redactor flags
//! or long text cannot be pinned), the duration and the use limit (chosen with `←/→`, no
//! text field), the sentence that will be true, `Ctrl+S` to create. Creating also answers
//! the waiting prompt "Yes" once. The same dialog lists the session's live grants; `d`
//! revokes one at once (revoking only narrows). Ctrl+K "grants: revoke all". A session row
//! with a live grant shows [`GLYPH`]; Details lists its grants in words.
//!
//! Every store call runs on a job ([`Job`]); the test driver runs [`State::pending`].
use super::Msg as Lanes;
use super::rows::ARow;
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::Store;
use crate::views::status::Badge;
use crate::{App, Msg as Root};
use neil_core::{SessionId, project::ActivityKind};
use neil_orchestrator::grants::{self as g, Grant, Pending, Spec};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The mark of a session with a live grant (E4 table: `⚿`, yellow).
pub const GLYPH: &str = "⚿";
/// The use-limit choices; `None` is "no limit" (the expiry still ends it).
pub const USES: [Option<u32>; 4] = [None, Some(1), Some(5), Some(20)];
/// Index of the default duration (60 min) in [`g::DURATIONS`].
const DEFAULT_DUR: usize = 1;

/// Work off the loop.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Every live grant.
    Load,
    /// The call a session waits on.
    Call(SessionId),
    Create(Spec),
    /// One grant, or all (`None`).
    Revoke(Option<String>),
}

#[derive(Debug)]
pub struct Dialog {
    pub session: SessionId,
    pub title: String,
    /// `None`: reading. `Err`: why no grant can be made now.
    pub call: Option<Result<Pending, String>>,
    /// Pinned, per argument of the call.
    pub pins: Vec<bool>,
    pub dur: usize,
    pub uses: usize,
    /// Selected row: the arguments, then duration, use limit, then this session's grants.
    pub sel: usize,
    pub error: Option<String>,
    pub busy: bool,
}

#[derive(Debug, Default)]
pub struct State {
    /// Live grants, as last read.
    pub live: Vec<Grant>,
    pub dialog: Option<Dialog>,
    pub pending: Vec<Job>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// `G` on the selected activity.
    Open,
    Loaded(Result<Vec<Grant>, String>),
    Call(Result<Pending, String>),
    /// Move the selection by this many rows.
    Move(i32),
    Toggle,
    /// `←/→` on the duration or use-limit row.
    Adjust(i32),
    Create,
    Revoke,
    RevokeAll,
    /// A create or revoke finished: the status line, or why not.
    Done(Result<String, String>),
    Back,
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Grants(m))
}

impl Dialog {
    fn new(session: SessionId, title: String) -> Self {
        Self {
            session,
            title,
            call: None,
            pins: vec![],
            dur: DEFAULT_DUR,
            uses: 0,
            sel: 0,
            error: None,
            busy: false,
        }
    }

    fn args(&self) -> &[g::Arg] {
        match &self.call {
            Some(Ok(p)) => &p.args,
            _ => &[],
        }
    }

    /// Rows before the grant list: the arguments, duration, use limit (only with a call).
    fn form_rows(&self) -> usize {
        match &self.call {
            Some(Ok(p)) => p.args.len() + 2,
            _ => 0,
        }
    }

    /// The spec the form describes (`None` without a call).
    pub fn spec(&self) -> Option<Spec> {
        let Some(Ok(p)) = &self.call else {
            return None;
        };
        Some(Spec {
            session: self.session.clone(),
            tool: p.tool.clone(),
            pins: (p.args.iter().zip(&self.pins))
                .filter(|(a, on)| **on && a.ok)
                .map(|(a, _)| a.pin.clone())
                .collect(),
            minutes: g::DURATIONS[self.dur],
            max_uses: USES[self.uses],
        })
    }
}

/// The duration choice in words.
fn dur_words(d: Option<u32>) -> String {
    match d {
        Some(m) if m % 60 == 0 => format!("{} h", m / 60),
        Some(m) => format!("{m} min"),
        None => "until the session ends (capped)".into(),
    }
}

fn uses_words(u: Option<u32>) -> String {
    match u {
        None => "no limit".into(),
        Some(1) => "1 use".into(),
        Some(n) => format!("{n} uses"),
    }
}

/// The sentence that becomes true when the grant is made.
pub fn sentence(s: &Spec) -> String {
    let pins: Vec<String> = s.pins.iter().map(g::pin_words).collect();
    let what = if pins.is_empty() {
        "(pin at least one argument)".to_string()
    } else {
        pins.join(", ")
    };
    let limit = match s.max_uses {
        None => String::new(),
        Some(1) => ", once".into(),
        Some(n) => format!(", at most {n} times"),
    };
    let time = match s.minutes {
        Some(_) => format!("for {}", dur_words(s.minutes)),
        None => dur_words(None),
    };
    format!(
        "Allow {} with {what}, in this session, {time}{limit}",
        g::tool_words(&s.tool)
    )
}

/// The session of activity row `x` when it is a local session.
fn local_session(x: &neil_storage::ActivityRow) -> Option<SessionId> {
    (x.kind == ActivityKind::Local)
        .then(|| x.key.parse().ok())
        .flatten()
}

/// Live grants of session `id`.
fn of_session<'a>(app: &'a App, id: &'a SessionId) -> impl Iterator<Item = &'a Grant> + 'a {
    app.lanes
        .grants
        .live
        .iter()
        .filter(move |g| &g.session == id)
}

/// Asks for the live grants again (a lanes reload).
pub fn want(app: &mut App) {
    if !app.lanes.grants.pending.contains(&Job::Load) {
        app.lanes.grants.pending.push(Job::Load);
    }
    run_pending(app);
}

fn open(app: &mut App) {
    let x = match super::selected(app) {
        Some(super::ASel::Act(a)) => app.home.snap.acts.iter().find(|x| x.id == a).cloned(),
        _ => None,
    };
    let Some(x) = x else {
        app.lanes.status = "Select a waiting local session first".into();
        return;
    };
    let why = if x.kind == ActivityKind::Local {
        None
    } else if x.kind == ActivityKind::Cloud {
        Some(
            "Grants are for local claude sessions: answer a cloud session's prompts on claude.ai (o)",
        )
    } else {
        Some("Grants are for local claude sessions: select one that waits on a prompt")
    };
    let id = local_session(&x);
    match (why, id) {
        (None, Some(id)) => {
            let st = &mut app.lanes.grants;
            st.dialog = Some(Dialog::new(id.clone(), x.title.clone()));
            st.pending.push(Job::Call(id));
            if !st.pending.contains(&Job::Load) {
                st.pending.push(Job::Load);
            }
        }
        (why, _) => {
            app.lanes.status = why
                .unwrap_or("This session is not running in this Neil")
                .into();
        }
    }
}

fn run_pending(app: &mut App) {
    let Some(s) = app.home.store.clone() else {
        app.lanes.grants.pending.clear();
        return;
    };
    let Some(j) = app.jobs.as_ref() else {
        return;
    };
    for job in std::mem::take(&mut app.lanes.grants.pending) {
        let s = s.clone();
        j.run(move |send| run(job, s.as_ref(), &|m| send(wrap(m))));
    }
}

/// Runs one job against the store. BLOCKS: a job thread only.
pub fn run(job: Job, s: &dyn Store, send: &dyn Fn(Msg)) {
    match job {
        Job::Load => send(Msg::Loaded(s.grants())),
        Job::Call(id) => send(Msg::Call(s.grant_call(&id))),
        Job::Create(spec) => send(Msg::Done(s.grant_create(spec))),
        Job::Revoke(id) => send(Msg::Done(s.grant_revoke(id.as_deref()).map(|n| match n {
            0 => "No grant to revoke".to_string(),
            1 => "Revoked 1 grant".to_string(),
            n => format!("Revoked {n} grants"),
        }))),
    }
}

/// Pre-checks the identifier-like arguments of a fresh call.
fn checked(p: &Pending) -> Vec<bool> {
    p.args.iter().map(|a| a.suggested).collect()
}

pub fn update(app: &mut App, m: Msg, _fx: &mut crate::rt::Fx) {
    let st = &mut app.lanes.grants;
    match m {
        Msg::Open => open(app),
        Msg::Loaded(r) => match r {
            Ok(v) => st.live = v,
            Err(e) => app.lanes.status = e,
        },
        Msg::Call(r) => {
            if let Some(d) = st.dialog.as_mut() {
                d.pins = r.as_ref().map(checked).unwrap_or_default();
                d.sel = 0;
                d.call = Some(r);
            }
        }
        Msg::Back => st.dialog = None,
        Msg::RevokeAll => st.pending.push(Job::Revoke(None)),
        Msg::Done(r) => {
            st.pending.push(Job::Load);
            match r {
                Ok(line) => {
                    let created = st.dialog.as_ref().is_some_and(|d| d.busy);
                    if created {
                        st.dialog = None;
                    }
                    app.lanes.status = line;
                }
                Err(e) => match st.dialog.as_mut() {
                    Some(d) => {
                        d.busy = false;
                        d.error = Some(e);
                    }
                    None => app.lanes.status = e,
                },
            }
        }
        m => {
            let live: Vec<String> = match st.dialog.as_ref() {
                Some(d) => st
                    .live
                    .iter()
                    .filter(|g| g.session == d.session)
                    .map(|g| g.id.clone())
                    .collect(),
                None => return,
            };
            let Some(d) = st.dialog.as_mut() else {
                return;
            };
            let form = d.form_rows();
            let n = d.args().len();
            let rows = form + live.len();
            d.error = None;
            match m {
                Msg::Move(by) => {
                    let to = (d.sel as i64 + i64::from(by)).clamp(0, rows.saturating_sub(1) as i64);
                    d.sel = to as usize;
                }
                Msg::Toggle if d.sel < n => {
                    if d.args()[d.sel].ok {
                        d.pins[d.sel] = !d.pins[d.sel];
                    } else {
                        d.error =
                            Some("This value cannot be pinned (long text or secret-like)".into());
                    }
                }
                Msg::Adjust(by) if form > 0 && d.sel == n => {
                    d.dur = step(d.dur, by, g::DURATIONS.len());
                }
                Msg::Adjust(by) if form > 0 && d.sel == n + 1 => {
                    d.uses = step(d.uses, by, USES.len());
                }
                Msg::Create if !d.busy => match d.spec() {
                    Some(s) if s.pins.is_empty() => {
                        d.error = Some("Pin at least one argument (Space)".into());
                    }
                    Some(s) => {
                        d.busy = true;
                        st.pending.push(Job::Create(s));
                    }
                    None => d.error = Some("No MCP tool prompt is waiting in this session".into()),
                },
                Msg::Revoke if d.sel >= form => {
                    if let Some(id) = live.get(d.sel - form) {
                        st.pending.push(Job::Revoke(Some(id.clone())));
                        d.sel = d.sel.saturating_sub(1);
                    }
                }
                _ => {}
            }
        }
    }
    run_pending(app);
}

fn step(i: usize, by: i32, len: usize) -> usize {
    (i as i64 + i64::from(by)).rem_euclid(len as i64) as usize
}

/// Keys while the dialog is open (it has no text field: every key is a command).
pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    app.lanes.grants.dialog.as_ref()?;
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl {
        return matches!(k.code, KeyCode::Char('s')).then(|| wrap(Msg::Create));
    }
    if k.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    let m = match k.code {
        KeyCode::Esc => Msg::Back,
        KeyCode::Up | KeyCode::Char('k') => Msg::Move(-1),
        KeyCode::Down | KeyCode::Char('j') => Msg::Move(1),
        KeyCode::Left | KeyCode::Char('h') => Msg::Adjust(-1),
        KeyCode::Right | KeyCode::Char('l') => Msg::Adjust(1),
        KeyCode::Char(' ') | KeyCode::Enter => Msg::Toggle,
        KeyCode::Char('d') | KeyCode::Delete => Msg::Revoke,
        _ => return None,
    };
    Some(wrap(m))
}

/// Appends [`GLYPH`] to the status of every local session row that holds a live grant.
pub fn mark_rows(app: &App, rows: &[ARow], badges: &mut [Badge]) {
    if app.lanes.grants.live.is_empty() {
        return;
    }
    for (r, b) in rows.iter().zip(badges.iter_mut()) {
        let ARow::Act { idx, .. } = r else { continue };
        let Some(id) = app.home.snap.acts.get(*idx).and_then(local_session) else {
            continue;
        };
        if of_session(app, &id).next().is_some() {
            b.cells
                .push((GLYPH, crate::ui::theme::Tone::Role(Role::Warning)));
        }
    }
}

/// Details lines of activity `x`: its live grants in words, and the key that manages them.
pub fn details(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    let Some(id) = local_session(x) else {
        return vec![];
    };
    let now = now_ms(app);
    let mut v: Vec<Node<Root>> = of_session(app, &id)
        .map(|g| {
            text(format!("{GLYPH} {}", g.sentence(now)))
                .class("text-warning truncate shrink-0")
                .into()
        })
        .collect();
    if !v.is_empty() {
        v.push(
            text("G grants (d revokes)")
                .class("text-muted truncate shrink-0")
                .into(),
        );
    }
    v
}

/// The reducer's clock in unix ms (the grants' times are unix ms too).
fn now_ms(app: &App) -> u64 {
    u64::try_from((app.clock)()).unwrap_or(0)
}

/// All live grants as lines (the Allow lens section).
pub fn lines(app: &App) -> Vec<String> {
    let now = now_ms(app);
    app.lanes
        .grants
        .live
        .iter()
        .map(|g| {
            let who = (app.home.snap.acts.iter())
                .find(|a| a.key == g.session.as_str())
                .map_or_else(|| g.session.to_string(), |a| a.title.clone());
            format!("{GLYPH} {who}: {}", g.sentence(now))
        })
        .collect()
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let d = app.lanes.grants.dialog.as_ref()?;
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let row = |i: usize, t: String, class: &str| -> Node<Root> {
        let (lead, class) = if d.sel == i {
            ("› ", "text-accent truncate shrink-0".to_string())
        } else {
            ("  ", format!("{class} truncate shrink-0"))
        };
        text(format!("{lead}{t}")).class(&class).into()
    };
    let mut body: Vec<Node<Root>> = vec![];
    let n = d.args().len();
    match &d.call {
        None => body.push(muted("Reading the waiting prompt…".into())),
        Some(Err(e)) => body.push(
            text(format!("No new grant: {e}"))
                .class("text-warning wrap shrink-0")
                .into(),
        ),
        Some(Ok(p)) => {
            body.push(muted(format!("Tool  {}", g::tool_words(&p.tool))));
            for (i, a) in p.args.iter().enumerate() {
                let name = a.pin.pointer.trim_start_matches('/').replace('/', ".");
                let t = if a.ok {
                    let mark = if d.pins.get(i).copied().unwrap_or(false) {
                        "[x]"
                    } else {
                        "[ ]"
                    };
                    format!("{mark} {name} = {}", a.pin.shown())
                } else {
                    format!("[-] {name} (cannot be pinned)")
                };
                body.push(row(i, t, if a.ok { "" } else { "text-muted" }));
            }
            body.push(row(
                n,
                format!("Duration   ◂ {} ▸", dur_words(g::DURATIONS[d.dur])),
                "",
            ));
            body.push(row(
                n + 1,
                format!("Use limit  ◂ {} ▸", uses_words(USES[d.uses])),
                "",
            ));
            if let Some(s) = d.spec() {
                body.push(text(sentence(&s)).class("text-accent wrap shrink-0").into());
            }
        }
    }
    let form = d.form_rows();
    let now = now_ms(app);
    let live: Vec<&Grant> = of_session(app, &d.session).collect();
    body.push(muted(if live.is_empty() {
        "No live grant in this session.".into()
    } else {
        "Live grants in this session:".into()
    }));
    for (i, gr) in live.iter().enumerate() {
        body.push(row(
            form + i,
            format!("{GLYPH} {}", gr.sentence(now)),
            "text-warning",
        ));
    }
    if d.busy {
        body.push(muted("Creating…".into()));
    }
    if let Some(e) = &d.error {
        body.push(text(e.clone()).class("text-danger wrap shrink-0").into());
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    body.push(muted(hints::fit(
        &[hints::GRANTS],
        usize::from(wd.saturating_sub(4)),
    )));
    let h = app.rows.saturating_sub(4).clamp(8, 24);
    Some(modal(
        &format!("Session grant · {}", d.title),
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sentence_names_pins_time_and_limit() {
        let s = Spec {
            session: SessionId::new(),
            tool: "mcp__slack__post_message".into(),
            pins: vec![g::Pin {
                pointer: "/channel".into(),
                value: json!("C123"),
            }],
            minutes: Some(60),
            max_uses: Some(5),
        };
        assert_eq!(
            sentence(&s),
            "Allow slack · post_message with channel C123, in this session, for 1 h, at most 5 times"
        );
        let s = Spec {
            minutes: None,
            max_uses: None,
            pins: vec![],
            ..s
        };
        assert!(sentence(&s).contains("pin at least one"));
        assert!(sentence(&s).ends_with("until the session ends (capped)"));
    }

    #[test]
    fn steps_wrap() {
        assert_eq!(step(0, -1, 4), 3);
        assert_eq!(step(3, 1, 4), 0);
    }
}
