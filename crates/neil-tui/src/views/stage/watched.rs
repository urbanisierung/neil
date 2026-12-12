//! The watched cloud pane (plan 3.3): a session that runs on claude.ai, opened on a Focus
//! stage. Everything it says is `neil-ui`'s (`stage::pane::screen_with`, which builds the
//! watch pane from `stage::{watch_pane, cloud_pane, watched, handoff}`): the head, the
//! strip, the state block, the away card (Neil cannot send to a session it only watches;
//! `Enter` opens it on claude.ai and `handoff` sets it aside), the no-link and stuck
//! cards, What it did, Its last message, Activity, Checks, Commits, Facts, State today,
//! To type into it, Set aside. This file only paints that view-model in cells.
//!
//! Keys go to the stage reducer ([`Host::key`]); the pane has no answer key (I19), and a
//! click never answers (H7): a click places the caret in the reply field and does nothing
//! else.
//!
//! The reply field: where the reducer opens its field for a message to the cloud session
//! (`Shift+D`, attach, then `claude -p … --cloud <id>`: `text_field::TextUse::CloudSend`),
//! the TUI draws a multi-line [`TextArea`]. `Enter` adds a line, `Alt+Enter` (and
//! `Ctrl+Enter` in a kitty terminal) sends: the text goes into the reducer's draft and the
//! reducer's own save makes `Cmd::SendCloud` (empty text refused there). A paste only
//! inserts text. The cancel window of `send_delay` is for answers to hosted sessions only;
//! the reducer has none for this message.
//!
//! I/O (H3): the session's detail (`AppHandle::detail`), the send (`send_cloud`) and the
//! page open (`AppHandle::open`) run on the app's runtime ([`Jobs`]) and answer with a
//! [`Msg`]. Without jobs (tests) the Cmds are kept in `Host::unrun`.

use crate::app::Jobs;
use crate::rt::{Fx, MouseAct, MouseIn};
use crate::ui::textarea::{self, Edit, TextArea};
use crate::ui::{Node, RenderCx, Role, Widget, col, row, text};
use crate::views::lens::host;
use crate::{App, Msg as RootMsg};
use neil_core::SessionId;
use neil_ui::model::SessionDetail;
use neil_ui::stage::pane::{self, Block, Chip, Col, PaneSrc, PaneVm, StageScreen};
use neil_ui::stage::text_field::{self, TextUse};
use neil_ui::stage::{self, Layer, ObjectRef};
use neil_ui::{Cmd, Toast};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;
use std::rc::Rc;
use std::sync::Arc;

/// The hit id of the reply field.
pub const REPLY_ID: &str = "stage.reply";
/// Logical px per terminal cell, for the widths of the pane model.
const CELL_PX: f32 = 9.0;

/// What the pane keeps between messages.
#[derive(Default)]
pub struct State {
    /// The detail of the session shown (events and pull requests), loaded off the loop.
    pub detail: Option<(SessionId, Arc<SessionDetail>)>,
    /// The session whose detail was asked for last.
    asked: Option<SessionId>,
    /// The reply field, while the reducer's field for a cloud message is open.
    pub reply: Option<TextArea>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Show this session in the pane in focus (as `Enter` on its row of a lens does).
    Open(SessionId),
    Key(KeyEvent),
    Paste(String),
    /// A click on the reply field at a screen cell.
    Click(u16, u16),
    /// The detail of a session, read off the loop.
    Detail(SessionId, Arc<SessionDetail>),
    /// The reply of the cloud session to a message sent from here.
    Sent(SessionId, Result<String, String>),
}

/// The session the watch pane shows now: a watched session on a Focus stage, no lens.
pub fn shown(app: &App) -> Option<SessionId> {
    let h = &app.host;
    if h.lens().is_some() {
        return None;
    }
    let p = h.st.stage_vm.pane()?;
    let ObjectRef::Session(id) = &p.object else {
        return None;
    };
    let v = h.views.iter().find(|v| &v.facts.id == id);
    stage::watch_pane::applies(&h.st, p, v).then(|| id.clone())
}

fn cloud_field_open(app: &App) -> bool {
    let vm = &app.host.st.stage_vm;
    vm.layer == Some(Layer::Text)
        && matches!(
            vm.text.as_ref().map(|t| &t.what),
            Some(TextUse::CloudSend(_))
        )
}

/// After every change of the stage: the reply field follows the reducer's field, and the
/// detail of a newly shown session is asked for.
pub fn after(app: &mut App) {
    let open = cloud_field_open(app) && shown(app).is_some();
    match (open, app.watched.reply.is_some()) {
        (true, false) => {
            let t = (app.host.st.stage_vm.text.as_ref()).map_or("", |t| t.edit.as_str());
            app.watched.reply = Some(TextArea::with_text(t));
        }
        (false, true) => app.watched.reply = None,
        _ => {}
    }
    let id = shown(app);
    if id.is_some() && id != app.watched.asked {
        app.watched.asked = id.clone();
        if let (Some(j), Some(id)) = (&app.jobs, id) {
            j.read_detail(id);
        }
    }
}

/// A board read came: the detail of the shown session is read again.
pub fn reread(app: &mut App) {
    app.watched.asked = None;
    after(app);
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let cmds = match m {
        Msg::Open(id) => {
            stage::open(&mut app.host.st, ObjectRef::Session(id));
            app.host.remake();
            vec![]
        }
        Msg::Key(k) => key_in(app, &k),
        Msg::Paste(s) => {
            // A paste inserts text into the field and never sends; outside it, nothing.
            if let Some(r) = app.watched.reply.as_mut() {
                r.paste(&s);
            }
            vec![]
        }
        Msg::Click(x, y) => {
            if let Some(r) = app.watched.reply.as_mut() {
                r.click(x, y);
            }
            vec![]
        }
        Msg::Detail(id, d) => {
            if shown(app).as_ref() == Some(&id) {
                app.watched.detail = Some((id, d));
            }
            vec![]
        }
        Msg::Sent(id, res) => {
            let st = &mut app.host.st;
            if let Err(why) = &res {
                stage::commit::attach_failed(st, why);
            }
            st.toast = Some(neil_ui::view::cloud_reply_toast(&res));
            if let Ok(reply) = res {
                st.cloud_reply = Some((id, reply));
            }
            vec![Cmd::Refresh]
        }
    };
    after(app);
    run(app, cmds);
}

fn key_in(app: &mut App, k: &KeyEvent) -> Vec<Cmd> {
    let Some(r) = app.watched.reply.as_mut() else {
        return app.host.key(k);
    };
    match r.key(k) {
        Edit::Send => send(app),
        Edit::Cancel => app.host.key(k),
        Edit::Edited => {
            app.host.st.toast = None;
            if let Some(t) = app.host.st.stage_vm.text.as_mut() {
                t.error = None;
            }
            vec![]
        }
        Edit::Moved | Edit::Ignored => vec![],
    }
}

/// `Alt+Enter`: the text goes into the reducer's draft and the reducer's save sends it.
fn send(app: &mut App) -> Vec<Cmd> {
    let Some(text) = app.watched.reply.as_ref().map(TextArea::text) else {
        return vec![];
    };
    let Some(t) = app.host.st.stage_vm.text.as_mut() else {
        return vec![];
    };
    t.edit.set_text(&text);
    app.host
        .key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
}

/// Runs the Cmds of the pane: the message to the cloud session and the page open here,
/// the rest through the lens host ([`host::run`]); never on the loop thread.
pub fn run(app: &mut App, cmds: Vec<Cmd>) {
    let mut rest = Vec::with_capacity(cmds.len());
    for c in cmds {
        match (c, app.jobs.as_ref()) {
            (Cmd::SendCloud { id, message }, Some(j)) => {
                j.send_cloud(id, message);
                app.host.st.toast = Some(Toast::ok(
                    "Sent to the cloud session; waiting for its reply…",
                ));
            }
            (Cmd::OpenClaude { link, profile, by }, Some(j)) => j.open_claude(link, profile, by),
            (c, _) => rest.push(c),
        }
    }
    host::run(app, rest);
}

impl Jobs {
    /// Reads the detail of one session on a blocking thread ([`Msg::Detail`]).
    pub fn read_detail(&self, id: SessionId) {
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            let d = (h.detail)(&id);
            w.send(RootMsg::Stage(super::Msg::Watched(Msg::Detail(
                id,
                Arc::new(d),
            ))));
        }));
    }

    /// One message to a cloud session (`claude -p … --cloud <id>`); the reply comes as
    /// [`Msg::Sent`].
    pub fn send_cloud(&self, id: SessionId, message: String) {
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h.rt.spawn(neil_core::task::boxed(async move {
            let r = h.orch.send_cloud(&id, &message).await;
            let r = r.map_err(|e| neil_orchestrator_chain(&e));
            w.send(RootMsg::Stage(super::Msg::Watched(Msg::Sent(id, r))));
        }));
    }

    /// Opens a claude.ai page in the profile's browser (a process spawn: off the loop);
    /// only a page that did not open is told. A board read follows (the item is set aside).
    pub fn open_claude(&self, link: neil_ui::model::ClaudeLink, profile: String, by: String) {
        let (h, w, j) = (self.h.clone(), self.wake.clone(), self.clone());
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            let res = (h.open)(&neil_ui::BrowserLink::Claude(link.clone()), Some(&by));
            let toast = res
                .is_err()
                .then(|| neil_ui::profiles::opened(&link, &profile, res));
            w.send(RootMsg::Lens(crate::views::lens::Msg::Done(toast)));
            j.read_board();
        }));
    }
}

fn neil_orchestrator_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut s = e.to_string();
    let mut src = e.source();
    while let Some(c) = src {
        s.push_str(": ");
        s.push_str(&c.to_string());
        src = c.source();
    }
    s
}

/// The key of the app while the watch pane is shown: the reply field takes every key but
/// `Ctrl+Q`; else the keys the stage scope has go to the reducer.
pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    shown(app)?;
    let quit = k.code == KeyCode::Char('q') && k.modifiers.contains(KeyModifiers::CONTROL);
    let take = if app.watched.reply.is_some() {
        !quit
    } else {
        app.host.takes(k)
    };
    take.then_some(RootMsg::Stage(super::Msg::Watched(Msg::Key(*k))))
}

/// A paste while the reply field is open.
pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    app.watched.reply.as_ref()?;
    shown(app)?;
    Some(RootMsg::Stage(super::Msg::Watched(Msg::Paste(s))))
}

/// A click on the reply field places the caret. Any other click on the pane does nothing
/// (it never answers, and it does not open the page).
pub fn mouse(app: &App, ev: &MouseIn) -> Option<RootMsg> {
    shown(app)?;
    let on_reply = ev.target.as_ref().is_some_and(|t| t.id == REPLY_ID);
    match ev.act {
        MouseAct::Click { .. } if on_reply && app.watched.reply.is_some() => {
            Some(RootMsg::Stage(super::Msg::Watched(Msg::Click(ev.x, ev.y))))
        }
        _ => None,
    }
}

// -------------------------------------------------------------------------------------
// Painting
// -------------------------------------------------------------------------------------

/// The pane model for the shown session (made per state change, never per frame).
pub fn pane_vm(app: &App) -> Option<PaneVm> {
    let id = shown(app)?;
    let det = (app.watched.detail.as_ref())
        .filter(|(d, _)| *d == id)
        .map(|(_, d)| d.as_ref());
    let src = PaneSrc {
        detail: det,
        lists: None,
        snaps: None,
    };
    let px = f32::from(app.cols) * CELL_PX;
    let now = app.host.now;
    match app
        .host
        .read(|st, ctx| pane::screen_with(st, ctx, &src, px, now))
    {
        Some(StageScreen::Pane(vm)) => Some(*vm),
        _ => None,
    }
}

/// One painted line.
#[derive(Clone, Debug)]
struct Ln {
    text: String,
    role: Role,
    bold: bool,
    /// Wrapped at words to the width (else cut).
    wrap: bool,
}

fn ln(text: impl Into<String>, role: Role) -> Ln {
    Ln {
        text: text.into(),
        role,
        bold: false,
        wrap: false,
    }
}

fn para(text: impl Into<String>, role: Role) -> Ln {
    Ln {
        wrap: true,
        ..ln(text, role)
    }
}

fn head(text: impl Into<String>, role: Role) -> Ln {
    Ln {
        bold: true,
        ..ln(text, role)
    }
}

fn caps(c: &Chip) -> String {
    if c.cap.is_empty() {
        c.label.clone()
    } else {
        format!("[{}] {}", c.cap, c.label)
    }
}

fn mark(m: Option<neil_ui::rail::Mark>) -> (&'static str, Role) {
    use neil_ui::rail::Mark as M;
    match m {
        Some(M::Blocked) => ("■", Role::Danger),
        Some(M::Stuck) => ("■", Role::Warning),
        Some(M::Ready) => ("●", Role::Info),
        Some(M::Flowing) => ("●", Role::Success),
        Some(M::Rest) => ("○", Role::Muted),
        None => (" ", Role::Muted),
    }
}

fn titled(out: &mut Vec<Ln>, title: &str, right: &str, role: Role) {
    let t = if right.is_empty() {
        title.to_string()
    } else {
        format!("{title}  ·  {right}")
    };
    out.push(Ln {
        wrap: true,
        ..head(t, role)
    });
}

/// Key lines: one chip a line, so none is cut.
fn keys(out: &mut Vec<Ln>, chips: impl IntoIterator<Item = String>) {
    out.extend(chips.into_iter().map(|c| para(c, Role::Accent)));
}

fn block(b: &Block, out: &mut Vec<Ln>) {
    match b {
        Block::Away(c) => {
            titled(out, c.head, &c.wait, Role::Danger);
            out.push(Ln {
                bold: true,
                ..para(&c.title, Role::Fg)
            });
            out.push(para(&c.note, Role::Muted));
            keys(out, std::iter::once(&c.open).chain(&c.attach).map(caps));
            if let Some(off) = c.attach_off {
                out.push(para(off, Role::Muted));
            }
            out.push(para(c.foot, Role::Muted));
        }
        Block::NoLink(c) => {
            titled(out, c.head, &c.wait, Role::Warning);
            out.push(Ln {
                bold: true,
                ..para(c.title, Role::Fg)
            });
            out.push(para(c.note, Role::Muted));
            keys(out, c.pr.iter().map(caps));
            out.push(para(c.foot, Role::Muted));
        }
        Block::Stuck(c) => {
            let role = if c.warn { Role::Warning } else { Role::Info };
            titled(out, c.head, &c.wait, role);
            out.push(Ln {
                bold: true,
                ..para(&c.title, Role::Fg)
            });
            out.push(para(&c.lead, Role::Muted));
            if let Some(r) = &c.reason {
                out.push(para(format!("│ {r}"), Role::Fg));
            }
            keys(
                out,
                (c.buttons.iter()).map(|b| format!("[{}] {}", b.chip.cap, b.words)),
            );
            out.push(para(&c.foot, Role::Muted));
        }
        Block::Said(s) => {
            titled(out, s.title, &s.head, Role::Fg);
            for (i, p) in s.paras.iter().enumerate() {
                out.push(para(p, if i == 0 { Role::Fg } else { Role::Muted }));
            }
        }
        Block::Recap(lines) => {
            out.push(head("What it did", Role::Fg));
            out.extend(lines.iter().map(|l| para(l, Role::Fg)));
        }
        Block::Activity(a) => {
            titled(out, "Activity", &a.head, Role::Fg);
            if let Some(e) = &a.empty {
                out.push(para(e, Role::Muted));
            }
            for r in &a.rows {
                let times = r.times.as_deref().unwrap_or("");
                out.push(ln(
                    format!("{:>9}  {:<6} {} {times}", r.time, r.source.tag(), r.text),
                    Role::Fg,
                ));
            }
            if let Some(x) = &a.archived {
                out.push(para(x, Role::Muted));
            }
            let mut foot = a.foot.clone();
            for k in &a.keys {
                foot.push_str("  ");
                foot.push_str(&caps(k));
            }
            if !foot.is_empty() {
                out.push(para(foot, Role::Muted));
            }
        }
        Block::Checks(c) => {
            titled(out, "Checks", &c.head, Role::Fg);
            for r in &c.rows {
                use stage::activity::CheckResult as R;
                let (g, role) = match r.result {
                    R::Passed => ("✓", Role::Success),
                    R::Failed => ("✗", Role::Danger),
                    R::Running => ("◌", Role::Info),
                    _ => ("·", Role::Muted),
                };
                out.push(ln(
                    format!("{g} {:<9} {}  {}", r.result.word(), r.name, r.meta),
                    role,
                ));
            }
        }
        Block::Commits(c) => {
            titled(out, "Commits", &c.head, Role::Fg);
            for r in &c.rows {
                out.push(ln(
                    format!("{}  {}  {}", r.sha, r.subject, r.time),
                    Role::Fg,
                ));
            }
        }
        Block::Changed {
            rows,
            total,
            add,
            del,
            head: h,
            ..
        } => {
            titled(
                out,
                &format!("Changed  {total} files  +{add} −{del}"),
                h,
                Role::Fg,
            );
            for (p, a, d) in rows {
                out.push(ln(format!("+{a:<4} −{d:<4} {p}"), Role::Fg));
            }
        }
        Block::Facts {
            rows,
            head: h,
            note,
            page,
            pages,
            ..
        } => {
            let pg = if *pages > 1 {
                format!("{}/{pages}", page + 1)
            } else {
                String::new()
            };
            titled(out, "Facts", [h.as_str(), &pg].join(" ").trim(), Role::Fg);
            for (k, v) in rows {
                out.push(ln(format!("{k:<10} {}", v.replace('\n', " ")), Role::Fg));
            }
            if let Some(n) = note {
                out.push(para(n, Role::Muted));
            }
        }
        Block::UpNext(rows) => {
            out.push(head("Up next", Role::Fg));
            for r in rows {
                let (g, role) = mark(r.mark);
                out.push(ln(
                    format!("{g} {:<6} {}  {}", r.tag, r.title, r.wait),
                    role,
                ));
            }
        }
        Block::Aside(rows) => {
            titled(out, "Set aside", stage::cloud_pane::ASIDE_HEAD, Role::Fg);
            for r in rows {
                let role = if r.moving { Role::Success } else { Role::Muted };
                out.push(ln(format!("{}  ·  {}", r.title, r.said), role));
            }
        }
        Block::NoPr(s) => out.push(para(s, Role::Muted)),
        Block::StateToday(t) => {
            titled(out, "State today", &t.head, Role::Fg);
            if let Some(e) = t.empty {
                out.push(para(e, Role::Muted));
            }
            for r in &t.rows {
                out.push(ln(format!("{:<16} {}", r.word, r.time), Role::Fg));
            }
        }
        Block::TypeInto(t) => {
            out.push(head(stage::watch_pane::TYPE_INTO_HEAD, Role::Fg));
            keys(out, std::iter::once(&t.open).chain(&t.attach).map(caps));
            if let Some(n) = t.note {
                out.push(para(n, Role::Muted));
            }
        }
        // A watched pane has no decision, terminal or handled card (I19).
        _ => {}
    }
}

fn column(vm: &PaneVm, cols: &[Col]) -> Vec<Ln> {
    let mut out = Vec::new();
    for p in vm.blocks.iter().filter(|p| cols.contains(&p.col)) {
        if !out.is_empty() {
            out.push(ln("", Role::Fg));
        }
        block(&p.block, &mut out);
    }
    out
}

/// The lines of a column, wrapped and cut to its area.
struct Lines(Rc<Vec<Ln>>);

/// `s` broken at spaces into lines at most `w` cells wide (a longer word is cut).
fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let need = cur.chars().count() + usize::from(!cur.is_empty()) + word.chars().count();
        if !cur.is_empty() && need > w {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    lines.push(cur);
    lines
}

impl<M> Widget<M> for Lines {
    fn render(&self, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
        let w = usize::from(a.width.saturating_sub(1));
        let mut y = a.y;
        let end = a.y + a.height;
        for l in self.0.iter() {
            let mut st = cx.style().fg(cx.theme.color(l.role));
            if l.bold {
                st = st.add_modifier(Modifier::BOLD);
            }
            let parts = if l.wrap {
                wrap(&l.text, w.max(1))
            } else {
                vec![l.text.clone()]
            };
            for p in parts {
                if y >= end {
                    return;
                }
                b.set_stringn(a.x + 1, y, &p, w, st);
                y += 1;
            }
        }
    }
    fn intrinsic(&self, d: Direction) -> u16 {
        match d {
            Direction::Vertical => u16::try_from(self.0.len()).unwrap_or(u16::MAX),
            Direction::Horizontal => 0,
        }
    }
}

fn line(s: String, class: &str) -> Node<RootMsg> {
    Node::from(text(s).class(class))
}

fn head_line(vm: &PaneVm) -> String {
    let h = &vm.head;
    let (g, _) = mark(h.mark);
    let mut parts: Vec<String> = Vec::new();
    let boxed = if h.github_only {
        "GITHUB ONLY"
    } else if h.cloud {
        "CLOUD"
    } else {
        ""
    };
    let first = [g, boxed, h.boxed.unwrap_or(""), &h.title]
        .iter()
        .filter(|s| !s.trim().is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    parts.push(first);
    for p in [&h.repo, &h.profile] {
        if !p.is_empty() {
            parts.push(p.clone());
        }
    }
    if let Some(n) = h.pr {
        parts.push(format!("PR #{n}"));
    }
    if !h.runs_on.is_empty() {
        parts.push(h.runs_on.into());
    }
    parts.extend(h.notes.iter().cloned());
    format!(" {}", parts.join(" · "))
}

fn strip_line(vm: &PaneVm) -> Option<(String, &'static str)> {
    let s = vm.strip.as_ref()?;
    let mut t = String::new();
    if let Some(b) = s.boxed {
        t.push_str(&format!("[{b}] "));
    }
    for p in [&s.title, &s.text, &s.right] {
        if !p.is_empty() {
            if !t.is_empty() && !t.ends_with(' ') {
                t.push_str(" · ");
            }
            t.push_str(p);
        }
    }
    let keys: Vec<String> = s.chips.iter().map(caps).collect();
    if !keys.is_empty() {
        t.push_str("   ");
        t.push_str(&keys.join("  "));
    }
    use stage::strip::StripTone as T;
    let class = match s.tone {
        T::Ask => "truncate text-danger",
        T::Stuck | T::Stale => "truncate text-warning",
        _ => "truncate text-muted",
    };
    Some((format!(" {t}"), class))
}

fn state_line(vm: &PaneVm) -> Option<(String, &'static str)> {
    let s = vm.state.as_ref()?;
    let (g, _) = mark(s.mark);
    use stage::watch_pane::StateTone as T;
    let class = match s.tone {
        T::Moving => "truncate text-success",
        T::Asks => "truncate text-danger",
        T::Warn => "truncate text-warning",
        T::Plain => "truncate",
    };
    Some((format!(" {g} {} · {}", s.word, s.info), class))
}

fn row_line(vm: &PaneVm) -> String {
    if let Some(q) = vm.actions.quiet {
        return format!(" {q}");
    }
    let mut keys: Vec<String> = vm.actions.chips.iter().map(caps).collect();
    if vm.actions.dropped > 0 {
        keys.push(format!("(+{})", vm.actions.dropped));
    }
    format!(" {}", keys.join("  "))
}

/// The watch pane on the Stage; `None` when the stage shows no watched session.
pub fn view(app: &App) -> Option<Node<RootMsg>> {
    let vm = pane_vm(app)?;
    let mut kids: Vec<Node<RootMsg>> = vec![line(head_line(&vm), "truncate")];
    if let Some((s, c)) = strip_line(&vm) {
        kids.push(line(s, c));
    }
    if let Some((s, c)) = state_line(&vm) {
        kids.push(line(s, c));
    }
    if let Some(c) = &vm.confirm {
        kids.push(line(format!(" {c}"), "truncate text-warning"));
    }
    if let Some(l) = &vm.lock {
        kids.push(line(format!(" {}", l.text), "truncate text-warning"));
    }
    let main = column(&vm, &[Col::Main, Col::Main2]);
    let right = column(&vm, &[Col::Right]);
    let body = if vm.compact || right.is_empty() {
        let mut all = main;
        if !right.is_empty() {
            all.push(ln("", Role::Fg));
            all.extend(right);
        }
        Node::leaf("grow", Lines(Rc::new(all)))
    } else {
        let rw = (vm.right_px as f32 / CELL_PX).round() as u16;
        row(
            "grow",
            [
                Node::leaf("grow", Lines(Rc::new(main))),
                Node::leaf(&format!("w-{rw}"), Lines(Rc::new(right))),
            ],
        )
    };
    kids.push(body);
    let mut field_open = false;
    if let (Some(r), Some(t)) = (&app.watched.reply, &app.host.st.stage_vm.text) {
        field_open = true;
        let rows = (r.edit.borrow().visual_lines().len() as u16).clamp(1, 6);
        let mut parts = vec![Node::leaf(
            &format!("h-{rows}"),
            r.view(REPLY_ID, text_field::placeholder(t), true),
        )];
        // Why the reducer refused the last send (an empty message).
        if let Some(e) = &t.error {
            parts.push(line(format!(" {e}"), "truncate text-warning"));
        }
        let h = rows + 2 + u16::from(t.error.is_some());
        kids.push(col(&format!("border h-{h}"), parts).title(&text_field::title(&app.host.st, t)));
    }
    // The field's own keys replace the reducer's (`Enter` adds a line here).
    let foot = match (&app.host.st.toast, field_open) {
        (Some(t), _) => format!(" {}", t.text),
        (None, true) => format!(" {}", textarea::hint()),
        (None, false) => row_line(&vm),
    };
    kids.push(line(foot, "truncate text-muted"));
    Some(col("grow border", kids).title("Watched"))
}
