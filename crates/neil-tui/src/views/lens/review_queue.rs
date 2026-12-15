//! Review queue lens (plan §2.5): the PRs that wait for a review step, by section: needs my
//! review, returned to me (findings), waiting (bot / human), clean, done today. A PR under a
//! review loop shows its state, `round 2/3`, `looks 5/24` and the H23 warning.
//!
//! Built on the ports of `neil_core::review_loop` and the small [`LoopPort`] only: no `gh`
//! call here. A write key opens a preview; `Enter` sends it as a [`Job`] (never on the UI
//! thread; [`run`] is the job body), `Esc` cancels. All keys are plain characters.

use crate::rt::MouseIn;
use crate::ui::vlist::ListState;
use crate::ui::{Node, Role, tone};
use crate::{App, Msg as Root};
use neil_core::review_loop::PortError;
pub use neil_ui::review_queue::{Item, LoopPort, LoopRow, MockLoop, Ports, Section};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;
use std::sync::Arc;

use super::artifacts::{self as a, Frame};

pub const ID: &str = "lens.review_queue";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Brief,
    Copilot,
    Slack,
    Fixed,
    Look,
    Done,
    Snooze,
    /// Start a review loop on a PR without one.
    Start,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Action::Brief => "Send brief to the session",
            Action::Copilot => "Re-request Copilot review",
            Action::Slack => "Post to Slack",
            Action::Fixed => "Reply \"fixed\" in the thread",
            Action::Look => "Look at the Slack thread now",
            Action::Done => "Mark done",
            Action::Snooze => "Snooze",
            Action::Start => "Start review loop",
        }
    }
}

/// A write, ready to run on a job thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub action: Action,
    pub item: Item,
    pub text: String,
    pub channel: String,
    pub until: i64,
    /// `b` runs the loop's keyed brief step ([`LoopPort::brief`]), not `SessionPort`.
    pub by_loop: bool,
}

#[derive(Clone, Default)]
pub struct Io(pub Option<Arc<dyn Fn(Job) + Send + Sync>>);

impl std::fmt::Debug for Io {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Io({})", if self.0.is_some() { "wired" } else { "none" })
    }
}

/// Asks the wiring to load the items again (a job that answers [`Msg::Loaded`]).
#[derive(Clone, Default)]
pub struct Load(pub Option<Arc<dyn Fn() + Send + Sync>>);

impl std::fmt::Debug for Load {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Load({})",
            if self.0.is_some() { "wired" } else { "none" }
        )
    }
}

/// Removes control characters and caps the length: finding text is data (H26).
pub fn clean(s: &str, max: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect()
}

/// The brief for a session, filled by Neil from the findings (H27).
pub fn brief(it: &Item) -> String {
    let mut s = format!("Fix these review findings on {}:", it.key());
    for f in it.lp.iter().flat_map(|l| &l.findings) {
        let at = if f.path.is_empty() {
            String::new()
        } else {
            format!(" {}:{}", clean(&f.path, 80), f.line)
        };
        s += &format!("\n-{at} {}", clean(&f.text, 300));
    }
    s
}

/// The lens's own root text: only when the loader gave no template (the mock path).
fn slack_root(it: &Item) -> String {
    format!("Review requested: {} {}", it.key(), clean(&it.title, 80))
}

/// The lens's own reply text: only when the loader gave no template (the mock path).
fn slack_fixed(it: &Item) -> String {
    format!("Fixed: the findings on {} are addressed.", it.key())
}

/// Runs a write against the ports; BLOCKING, call it on a job thread. The answer is the
/// message for the lens.
pub fn run(p: &Ports, j: Job) -> Root {
    let (repo, pr) = (j.item.repo.as_str(), j.item.pr);
    let lp = j.item.lp.as_ref();
    let r: Result<String, PortError> = match j.action {
        Action::Brief if j.by_loop => p.lp.brief(repo, pr).map(|()| "Brief sent".into()),
        Action::Brief => match lp.and_then(|l| l.session.as_deref()) {
            None => Err(PortError::Failed("no session for this PR".into())),
            Some(s) => match p.session.is_idle(s) {
                Some(true) => p
                    .session
                    .send_brief(s, &j.text)
                    .map(|()| "Brief sent".into()),
                Some(false) => Err(PortError::Failed("the session is busy".into())),
                None => Err(PortError::Failed(
                    "cannot tell if the session is idle".into(),
                )),
            },
        },
        Action::Copilot => {
            p.lp.request_copilot(repo, pr)
                .map(|()| "Copilot review requested".into())
        }
        Action::Slack if j.by_loop => p.lp.post_root(repo, pr, &j.channel).map(|new| {
            if new {
                "Posted to Slack".into()
            } else {
                "Already posted to Slack for this commit: nothing sent".into()
            }
        }),
        Action::Fixed if j.by_loop => p.lp.reply_fixed(repo, pr).map(|new| {
            if new {
                "Reply posted".into()
            } else {
                "Already replied for this commit: nothing sent".into()
            }
        }),
        Action::Slack => p.thread.post_root(&j.channel, &j.text).and_then(|t| {
            p.lp.set_thread(repo, pr, &t)?;
            Ok("Posted to Slack".into())
        }),
        Action::Fixed => match lp.and_then(|l| l.thread.as_ref()) {
            None => Err(PortError::Failed("no Slack thread yet".into())),
            Some(t) => p.thread.reply(t, &j.text).map(|()| "Reply posted".into()),
        },
        Action::Look => match lp.and_then(|l| l.thread.as_ref().map(|t| (t, &l.cursor))) {
            None => Err(PortError::Failed("no Slack thread yet".into())),
            Some((t, c)) => p
                .thread
                .look(t, c)
                .map(|l| format!("Looked: {} new finding(s)", l.findings.len())),
        },
        Action::Done => p.lp.mark_done(repo, pr).map(|()| "Marked done".into()),
        Action::Snooze => p.lp.snooze(repo, pr, j.until).map(|()| "Snoozed".into()),
        Action::Start => p.lp.start(repo, pr).map(|()| "Review loop started".into()),
    };
    Root::Lens(super::Msg::ReviewQueue(Msg::Done {
        key: j.item.key(),
        action: j.action,
        result: r.map_err(|e| match e {
            PortError::Capped(m) => format!("capped: {m}"),
            PortError::Failed(m) => m,
        }),
    }))
}

#[derive(Clone, Debug)]
pub enum Msg {
    Loaded(Vec<Item>, i64),
    Select(usize),
    Scroll(i32),
    /// A write key.
    Act(Action),
    /// A key inside the preview.
    Pv(Pv),
    Done {
        key: String,
        action: Action,
        result: Result<String, String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pv {
    Char(char),
    Back,
    Confirm,
    Cancel,
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub action: Action,
    pub text: String,
    pub editable: bool,
}

#[derive(Debug)]
pub struct State {
    pub io: Io,
    /// Reloads the items after a write (set by the wiring).
    pub load: Load,
    /// See [`Job::by_loop`] (set by the wiring).
    pub by_loop: bool,
    pub items: Vec<Item>,
    /// Flat rows: `Err(section)` is a header, `Ok(i)` is `items[i]`.
    pub rows: Vec<Result<usize, Section>>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub preview: Option<Preview>,
    pub status: String,
    pub now: i64,
    pub loaded: bool,
    pub stale_hours: i64,
    pub snooze_secs: i64,
    /// Slack channel of the loop (user config `review_loop.channel`).
    pub channel: Option<String>,
    /// Keys of writes that run now (one at a time per PR and action).
    pub busy: Vec<(String, Action)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            io: Io::default(),
            load: Load::default(),
            by_loop: false,
            items: vec![],
            rows: vec![],
            sel: 0,
            list: ListState::new(),
            preview: None,
            status: String::new(),
            now: 0,
            loaded: false,
            stale_hours: 24,
            snooze_secs: 4 * 3600,
            channel: None,
            busy: vec![],
        }
    }
}

impl State {
    fn rebuild(&mut self) {
        let mut idx: Vec<usize> = (0..self.items.len()).collect();
        idx.sort_by_key(|&i| (self.items[i].section, self.items[i].at));
        self.rows.clear();
        let mut last = None;
        for i in idx {
            let s = self.items[i].section;
            if last != Some(s) {
                self.rows.push(Err(s));
                last = Some(s);
            }
            self.rows.push(Ok(i));
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
        self.skip(true);
    }
    /// Moves the selection off a header.
    fn skip(&mut self, down: bool) {
        let n = self.rows.len();
        let hit = |i: usize| matches!(self.rows.get(i), Some(Ok(_)));
        let mut i = self.sel;
        while i < n && !hit(i) {
            i += 1;
        }
        if i >= n {
            i = self.sel;
            while i > 0 && !hit(i) {
                i -= 1;
            }
        }
        if !down && !hit(self.sel) {
            i = (0..self.sel).rev().find(|&k| hit(k)).unwrap_or(i);
        }
        self.sel = i;
    }
    /// Selects the row of PR `key` (`owner/name#12`), if it is listed.
    fn select_key(&mut self, key: &str) {
        let items = &self.items;
        if let Some(i) =
            (self.rows.iter()).position(|r| matches!(r, Ok(i) if items[*i].key() == key))
        {
            self.sel = i;
            self.list.follow();
        }
    }
    pub fn current(&self) -> Option<&Item> {
        match self.rows.get(self.sel)? {
            Ok(i) => self.items.get(*i),
            Err(_) => None,
        }
    }
    /// Why `act` is not possible on `it`, or `None`.
    fn refuse(&self, it: &Item, act: Action) -> Option<String> {
        let l = it.lp.as_ref();
        let need = |ok: bool, m: &str| (!ok).then(|| m.to_string());
        match act {
            Action::Brief => need(
                l.is_some_and(|l| !l.findings.is_empty() && l.session.is_some()),
                "no findings or no session to brief",
            ),
            Action::Start => match l {
                Some(_) => Some("this PR is already under a loop".into()),
                None if it.section == Section::Needs => {
                    Some("not your pull request: a loop runs on your own PRs only".into())
                }
                None => None,
            },
            Action::Copilot => match l {
                None => Some("this PR is not under a loop".into()),
                Some(l) if l.round >= l.max_rounds => Some(format!(
                    "capped: round {}/{}; Neil does not raise a cap",
                    l.round, l.max_rounds
                )),
                _ => None,
            },
            Action::Slack => match l {
                None => Some("this PR is not under a loop".into()),
                Some(l) if l.thread.is_some() => Some("already posted to Slack".into()),
                _ => None,
            }
            .or_else(|| need(self.channel.is_some(), "no Slack channel in [review_loop]")),
            Action::Fixed => need(l.is_some_and(|l| l.thread.is_some()), "no Slack thread yet"),
            Action::Look => match l {
                Some(l) if l.thread.is_none() => Some("no Slack thread yet".into()),
                Some(l) if l.looks >= l.max_looks => Some(format!(
                    "capped: looks {}/{}; Neil does not raise a cap",
                    l.looks, l.max_looks
                )),
                None => Some("this PR is not under a loop".into()),
                _ => None,
            },
            Action::Done | Action::Snooze => None,
        }
        .or_else(|| {
            self.busy
                .contains(&(it.key(), act))
                .then(|| "already running".to_string())
        })
    }
}

fn start(s: &mut State, act: Action) {
    let Some(it) = s.current().cloned() else {
        return;
    };
    if let Some(m) = s.refuse(&it, act) {
        s.status = format!("{}: {m}", act.label());
        return;
    }
    let by_loop = act == Action::Brief && s.by_loop;
    let text =
        match act {
            Action::Brief if by_loop => format!(
                "Neil reads the open review findings of {} from GitHub and sends them to the \
             PR's session. Once per head commit; the loop moves to fixing.",
                it.key()
            ),
            Action::Start => format!(
                "Start a review loop on {}. Neil checks that the PR is yours and open. Nothing is \
             written to GitHub until you press a key.",
                it.key()
            ),
            Action::Brief => brief(&it),
            Action::Slack => (it.lp.as_ref().and_then(|l| l.slack_root.clone()))
                .unwrap_or_else(|| slack_root(&it)),
            Action::Fixed => (it.lp.as_ref().and_then(|l| l.slack_reply.clone()))
                .unwrap_or_else(|| slack_fixed(&it)),
            _ => String::new(),
        };
    s.status.clear();
    s.preview = Some(Preview {
        action: act,
        text,
        editable: act == Action::Brief && !by_loop,
    });
}

pub fn update(app: &mut App, m: Msg, _fx: &mut crate::rt::Fx) {
    let s = &mut app.lenses.review_queue;
    match m {
        Msg::Loaded(v, now) => {
            let was = s.current().map(Item::key);
            (s.items, s.now, s.loaded) = (v, now, true);
            s.rebuild();
            // A reload keeps the selection on the same PR (its section may have changed).
            if let Some(k) = was {
                s.select_key(&k);
            }
        }
        Msg::Select(i) => {
            let down = i >= s.sel;
            s.sel = i.min(s.rows.len().saturating_sub(1));
            s.skip(down);
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Act(act) => start(s, act),
        Msg::Pv(k) => pv(s, k),
        Msg::Done {
            key,
            action,
            result,
        } => {
            s.busy.retain(|b| *b != (key.clone(), action));
            match result {
                Ok(t) => {
                    s.status = t;
                    // The loop row changed in storage: read it again (off the UI thread).
                    if let Some(f) = &s.load.0 {
                        f();
                    }
                    let to = match action {
                        Action::Done => Some(Section::Done),
                        _ => None,
                    };
                    if let Some(to) = to {
                        for it in s.items.iter_mut().filter(|i| i.key() == key) {
                            it.section = to;
                        }
                        s.rebuild();
                        s.select_key(&key);
                    }
                    if action == Action::Snooze {
                        s.items.retain(|i| i.key() != key);
                        s.rebuild();
                    }
                }
                Err(e) => s.status = format!("{}: {e}", action.label()),
            }
        }
    }
}

fn pv(s: &mut State, k: Pv) {
    let Some(p) = s.preview.as_mut() else {
        return;
    };
    match k {
        Pv::Char(c) if p.editable => p.text.push(c),
        Pv::Char(_) => {}
        Pv::Back if p.editable => {
            p.text.pop();
        }
        Pv::Back => {}
        Pv::Cancel => s.preview = None,
        Pv::Confirm => {
            let p = s.preview.take().expect("preview");
            let Some(it) = s.current().cloned() else {
                return;
            };
            if p.action == Action::Brief && p.text.trim().is_empty() {
                s.status = "The brief is empty".into();
                return;
            }
            let job = Job {
                action: p.action,
                item: it.clone(),
                text: p.text,
                channel: s.channel.clone().unwrap_or_default(),
                until: s.now + s.snooze_secs,
                by_loop: s.by_loop,
            };
            match &s.io.0 {
                Some(f) => {
                    s.busy.push((it.key(), p.action));
                    s.status = format!("{}…", p.action.label());
                    f(job);
                }
                None => s.status = "Unavailable: no job runner".into(),
            }
        }
    }
}

/// The lens opened: wires the jobs from `HubHooks::review_loop` and loads the items. Reads
/// the hooks only; the load and every write run on blocking jobs.
pub fn open(app: &mut App) {
    let hooks = (app.jobs.as_ref()).and_then(|j| j.handle().hub.as_ref()?.review_loop.clone());
    let s = &mut app.lenses.review_queue;
    s.status.clear();
    let (Some(j), Some(h)) = (app.jobs.clone(), hooks) else {
        s.loaded = true;
        s.status = "The review queue is not available in this build".into();
        return;
    };
    (s.channel, s.by_loop) = (h.channel.clone(), h.by_loop);
    let (jl, load) = (j.clone(), h.load.clone());
    s.load = Load(Some(Arc::new(move || {
        let load = load.clone();
        jl.spawn_blocking(move |_| {
            let now = a::now();
            w(Msg::Loaded(load(now), now))
        })
    })));
    let ports = h.ports.clone();
    s.io = Io(Some(Arc::new(move |job| {
        let p = ports.clone();
        j.spawn_blocking(move |_| run(&p, job))
    })));
    if let Some(f) = &s.load.0 {
        f();
    }
}

fn w(m: Msg) -> Root {
    Root::Lens(super::Msg::ReviewQueue(m))
}

pub fn mouse(ev: &MouseIn) -> Option<Root> {
    a::pointer(ev, ID, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

fn state_line(l: &LoopRow) -> String {
    format!(
        "{} · round {}/{} · looks {}/{}",
        l.state.as_str().replace('_', " "),
        l.round,
        l.max_rounds,
        l.looks,
        l.max_looks
    )
}

fn warn(l: &LoopRow) -> Option<&'static str> {
    match l.auto_fix {
        Some(true) => Some("⚠ Auto-fix is on: one driver per PR (H23)"),
        None => Some("⚠ Auto-fix state unknown"),
        Some(false) => None,
    }
}

fn row_detail(now: i64, stale_hours: i64, it: &Item) -> String {
    let age = neil_ui::stage::age::age_short(it.at, now);
    let mut d = match &it.lp {
        Some(l) => format!(
            "round {}/{} · looks {}/{} · {age}",
            l.round, l.max_rounds, l.looks, l.max_looks
        ),
        None => age,
    };
    if it.section.waiting() && now - it.at > stale_hours * 3600 {
        d += " · stale";
    }
    if it.lp.as_ref().and_then(warn).is_some() {
        d.insert_str(0, "⚠ ");
    }
    d
}

fn detail_lines(s: &State) -> (String, Vec<String>) {
    if let Some(p) = &s.preview {
        let mut v = vec![format!("Preview: {}", p.action.label())];
        v.extend(p.text.lines().map(|l| l.to_string()));
        if p.editable {
            v.push("▏".into());
        }
        v.push(
            if p.editable {
                "Type to edit · Enter send · Esc cancel"
            } else {
                "Enter confirm · Esc cancel"
            }
            .into(),
        );
        return ("Preview".into(), v);
    }
    let Some(it) = s.current() else {
        let v = (!s.status.is_empty()).then(|| s.status.clone());
        return ("Review queue".into(), v.into_iter().collect());
    };
    let mut v = vec![
        a::field("Section", it.section.title()),
        a::field("Title", &clean(&it.title, 80)),
    ];
    if let Some(l) = &it.lp {
        v.push(a::field("Loop", &state_line(l)));
        if let Some(w) = warn(l) {
            v.push(w.into());
        }
        for f in &l.findings {
            let at = if f.path.is_empty() {
                String::new()
            } else {
                format!("{}:{} ", clean(&f.path, 60), f.line)
            };
            v.push(format!("- {at}{}", clean(&f.text, 120)));
        }
    }
    if !s.status.is_empty() {
        v.push(s.status.clone());
    }
    (it.key(), v)
}

fn key(k: &KeyEvent, editing: bool) -> Option<Root> {
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    if editing {
        return Some(w(Msg::Pv(match k.code {
            KeyCode::Enter => Pv::Confirm,
            KeyCode::Esc => Pv::Cancel,
            KeyCode::Backspace => Pv::Back,
            KeyCode::Char(c) => Pv::Char(c),
            _ => return Some(w(Msg::Scroll(0))),
        })));
    }
    let act = match k.code {
        KeyCode::Char('b') => Action::Brief,
        KeyCode::Char('c') => Action::Copilot,
        KeyCode::Char('p') => Action::Slack,
        KeyCode::Char('f') => Action::Fixed,
        KeyCode::Char('l') => Action::Look,
        KeyCode::Char('d') => Action::Done,
        KeyCode::Char('z') => Action::Snooze,
        KeyCode::Char('s') => Action::Start,
        _ => return None,
    };
    Some(w(Msg::Act(act)))
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.lenses.review_queue;
    let n = s.items.iter().filter(|i| i.lp.is_some()).count();
    let sub = format!("{} PRs · {n} under a loop", s.items.len());
    let (dt, dl) = detail_lines(s);
    let (items, rows) = (s.items.clone(), s.rows.clone());
    let (now, stale_hours) = (s.now, s.stale_hours);
    let editing = s.preview.is_some();
    let note = if s.loaded {
        (
            "Nothing to review.",
            "PRs that wait for your review or a bot appear here.",
        )
    } else {
        ("Review queue", "Reading…")
    };
    let body = a::list(
        ID,
        rows.len(),
        s.sel,
        s.list.clone(),
        Rc::new(move |i, r, b, cx, sel| match rows[i] {
            Err(sec) => a::paint(r, b, cx, false, ("▸", Role::Muted), sec.title(), ""),
            Ok(k) => {
                let it = &items[k];
                let role = match it.section {
                    Section::Returned => tone::class("attention"),
                    Section::Needs => tone::class("warn"),
                    _ => Role::Muted,
                };
                let role = if role == Role::Fg { Role::Muted } else { role };
                a::paint(
                    r,
                    b,
                    cx,
                    sel,
                    ("●", role),
                    &match &it.lp {
                        Some(l) => format!("{} [{}]", it.key(), l.state.as_str().replace('_', " ")),
                        None => format!("{}  {}", it.key(), clean(&it.title, 60)),
                    },
                    &row_detail(now, stale_hours, it),
                );
            }
        }),
        |i| w(Msg::Select(i)),
        Rc::new(move |k| key(k, editing)),
        note,
    );
    a::frame(
        app,
        Frame {
            title: "Review queue".into(),
            sub,
            body,
            detail_title: dt,
            detail: dl,
            hints: if editing {
                "Enter send · Esc cancel".into()
            } else {
                "j/k move · s start · b brief · c Copilot · p Slack · f fixed · l look · d done · z snooze · Esc back"
                    .into()
            },
        },
    )
}
