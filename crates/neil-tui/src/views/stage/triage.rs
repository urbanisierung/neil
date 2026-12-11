//! Triage: the body of a pane on the stage, its head words, the answer card and the
//! answer-safety rules of the pointer (plan 1.2; UX.md "Keys that answer", "Triage and Focus").
//!
//! Mapping only: every word comes from the stage view-model (`neil_ui::stage::pane::PaneVm`,
//! built by `screens_with`), as `gui/stage_hosted.rs` maps it to the GUI. No stage rule is
//! written here: keys go to the reducer through the driver ([`super::drive`]), clicks are
//! the reducer's chips (`drive::In::Chip`).
//!
//! Contract with the pane frame (1.4, `views/stage/mod.rs`):
//! - [`view`] draws the BODY of pane `pane` of `app.host.st.stage_vm.panes` (blocks, the field,
//!   the why view, the lock bar). The frame draws the border and the head line.
//! - The head line is [`head`] (or [`head_line`] on a view-model the frame already has):
//!   `3 of 12 · ● Task 4 · acme/api · here because: oldest ask (2d)`. A frame that builds
//!   the view-model once calls [`pane_vm`], then [`head_line`] and [`body`].
//! - The confirm is drawn by `views/layers/confirm.rs` as a bar, not in the body.
//!
//! The pointer (H7): a click never answers. Only a chip whose key, in the scope that has
//! the keyboard now, is harmless or stays inside Neil and sends nothing gets a hit target
//! ([`click_safe`]); [`mouse`] checks again at the click. A click on an option is the
//! option's key as a chip: it selects, it never sends (`stage::chip`: "a click on an
//! option selects"). `Enter send`, `send now`, the field's `Ctrl+Enter` and the confirm's
//! accept are never clickable.

use crate::rt::hits::{self, Target};
use crate::rt::{MouseAct, cursor};
use crate::ui::{Node, RenderCx, Role, Text, Widget, col, text};
use crate::views::stage::drive::{self, In};
use crate::{App, Msg as RootMsg};
use neil_ui::KeyChord;
use neil_ui::brief::Load;
use neil_ui::rail::Mark;
use neil_ui::stage::keys::{Risk, Scope, Verb};
use neil_ui::stage::pane::{
    Block, Chip, Col, FieldVm, HeadTone, LockCard, PaneHead, PaneSrc, PaneVm, StageScreen,
};
use neil_ui::stage::{self, AnswerKey, Card};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Position, Rect};
use ratatui::style::{Modifier, Style};
use std::borrow::Cow;
use std::rc::Rc;

/// The hit id of a triage body (the whole body; item = the pane).
pub const ID: &str = "pane.triage";
/// The prefix of a clickable key inside a triage body: `pane.triage.key:<chord>`.
pub const KEY: &str = "pane.triage.key:";

// ---------------------------------------------------------------------------------------
// The view-model
// ---------------------------------------------------------------------------------------

/// The view-model of pane `pane` (`stage::pane::screens_with` at the reducer's window width
/// and age clock). `None`: no such pane, or it shows no pane body (a lens). Pure: the
/// reducer's reads are in-memory (`drive::Src`), no I/O (H3).
pub fn pane_vm(app: &App, pane: usize) -> Option<PaneVm> {
    let p = app.host.st.stage_vm.panes.get(pane)?;
    // One pane: the stage screen of the view build (shared with the action row and facts).
    if app.host.st.stage_vm.panes.len() < 2 {
        return match &*drive::screen_at(app, app.host.st.win_w) {
            Some(StageScreen::Pane(v)) if v.object == p.object => Some((**v).clone()),
            _ => None,
        };
    }
    drive::with_ctx(&drive::src_of(app), app.now_ms(), |ctx| {
        let src = PaneSrc::default();
        let screens = stage::pane::screens_with(
            &app.host.st,
            ctx,
            &src,
            app.host.st.win_w,
            app.host.st.stage_clock,
        );
        screens.into_iter().find_map(|s| match s.screen {
            StageScreen::Pane(v) if v.object == p.object => Some(*v),
            _ => None,
        })
    })
}

/// The glyph and colour of a session mark (shapes, so 16 colours lose nothing).
pub fn mark(m: Mark) -> (&'static str, Role) {
    match m {
        Mark::Blocked => ("■", Role::Danger),
        Mark::Stuck => ("■", Role::Warning),
        Mark::Ready => ("●", Role::Info),
        Mark::Flowing => ("▶", Role::Success),
        Mark::Rest => ("○", Role::Muted),
    }
}

/// The head line of a pane, left to right (§4.3): position, mark, boxed word, title,
/// `CLOUD`, repository, profile, PR, notes, and `here because`. Never a question (I10).
pub fn head_line(h: &PaneHead) -> String {
    let mut parts: Vec<Cow<'_, str>> = Vec::with_capacity(8);
    if !h.position.is_empty() {
        parts.push(Cow::Borrowed(&h.position));
    }
    let mut title = String::new();
    if let Some(m) = h.mark {
        title.push_str(mark(m).0);
        title.push(' ');
    }
    if let Some(w) = h.boxed {
        title.push('[');
        title.push_str(w);
        title.push_str("] ");
    }
    title.push_str(&h.title);
    if h.cloud {
        title.push_str(if h.github_only {
            " [GITHUB ONLY]"
        } else {
            " [CLOUD]"
        });
    }
    parts.push(Cow::Owned(title));
    for s in [&h.repo, &h.profile] {
        if !s.is_empty() {
            parts.push(Cow::Borrowed(s));
        }
    }
    if !h.runs_on.is_empty() {
        parts.push(Cow::Borrowed(h.runs_on));
    }
    if let Some(n) = h.pr {
        parts.push(Cow::Owned(format!("PR #{n}")));
    }
    parts.extend(h.notes.iter().map(|n| Cow::Borrowed(n.as_str())));
    if !h.because.is_empty() {
        parts.push(Cow::Borrowed(&h.because));
    }
    parts.join(" · ")
}

/// The colour of a head by its tone (§6 rule 4).
pub fn head_role(h: &PaneHead) -> Role {
    match h.tone {
        HeadTone::Session => h.mark.map_or(Role::Fg, |m| mark(m).1),
        HeadTone::Neutral => Role::Fg,
        HeadTone::Warn => Role::Warning,
        HeadTone::Green => Role::Success,
    }
}

/// The head line of pane `pane` (for the frame, 1.4).
pub fn head(app: &App, pane: usize) -> Option<String> {
    pane_vm(app, pane).map(|v| head_line(&v.head))
}

// ---------------------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------------------

/// The body of a triage pane.
pub fn view(app: &App, pane: usize) -> Node<RootMsg> {
    match pane_vm(app, pane) {
        Some(vm) => body(app, pane, Rc::new(vm)),
        None => {
            let t: Text = text("").class("text-muted");
            col("grow", [Node::from(t)])
        }
    }
}

/// The body of pane `pane` drawn from its view-model (shared, never copied: H4).
pub fn body(app: &App, pane: usize, vm: Rc<PaneVm>) -> Node<RootMsg> {
    let n = app.host.st.stage_vm.panes.len();
    let focused = n < 2 || pane == app.host.st.stage_vm.focus;
    Node::leaf(
        "grow",
        Body {
            vm,
            pane,
            scope: drive::scope(app, app.now_ms()),
            focused,
        },
    )
}

/// A click may press `chord` only when its action in `scope` sends nothing and leaves
/// nothing outside Neil (H7: a click never answers).
pub fn click_safe(scope: Scope, chord: &KeyChord) -> bool {
    scope.resolve(chord).is_some_and(|a| {
        matches!(a.risk, Risk::Harmless | Risk::InsideNeil)
            && a.verb != Verb::Send
            && a.verb != Verb::Accept
            && !a.terminal_focus
    })
}

/// The hit id of a clickable key.
pub fn key_id(c: &KeyChord) -> String {
    let mut s = String::from(KEY);
    for (on, m) in [
        (c.ctrl, "ctrl+"),
        (c.meta, "super+"),
        (c.alt, "alt+"),
        (c.shift, "shift+"),
    ] {
        if on {
            s.push_str(m);
        }
    }
    s.push_str(if c.key == " " { "space" } else { &c.key });
    s
}

/// The chord of an answer key (the GUI's `option_chord`).
pub fn option_chord(k: AnswerKey) -> KeyChord {
    KeyChord::plain(&match k {
        AnswerKey::Yes => "y".to_string(),
        AnswerKey::No => "n".to_string(),
        AnswerKey::Option(n) => n.to_string(),
    })
}

/// A pointer event inside a triage body (`pane.triage*` ids). A click on a pane out of the
/// focus focuses it; a click on a key presses it as a chip when [`click_safe`]. A click
/// never answers (H7).
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref()?;
    let MouseAct::Click { .. } = ev.act else {
        return None;
    };
    let at = app.now_ms();
    let vm = &app.host.st.stage_vm;
    let pane = t.item.unwrap_or(vm.focus);
    let stage_in = |e: In| Some(RootMsg::Stage(super::Msg::In(e, at)));
    if vm.panes.len() > 1 && pane != vm.focus {
        return stage_in(In::Click(stage::Click::Pane(pane)));
    }
    let chord: KeyChord = t.id.strip_prefix(KEY)?.parse().ok()?;
    if !click_safe(drive::scope(app, at), &chord) {
        return None;
    }
    stage_in(In::Chip(chord))
}

// ---------------------------------------------------------------------------------------
// Lines in cells
// ---------------------------------------------------------------------------------------

/// One run of text: its colour, weight, background and the key a click presses.
struct Seg {
    text: String,
    role: Role,
    bold: bool,
    bg: Option<Role>,
    key: Option<KeyChord>,
}

impl Seg {
    fn new(text: impl Into<String>, role: Role) -> Self {
        Seg {
            text: text.into(),
            role,
            bold: false,
            bg: None,
            key: None,
        }
    }
    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

/// One screen line of a column.
#[derive(Default)]
struct Ln {
    segs: Vec<Seg>,
    /// The whole line has this background (a selected option).
    fill: Option<Role>,
}

impl Ln {
    fn of(seg: Seg) -> Self {
        Ln {
            segs: vec![seg],
            fill: None,
        }
    }
    fn blank() -> Self {
        Ln::default()
    }
}

/// Display width of `s` in cells.
pub(crate) fn width(s: &str) -> usize {
    ratatui::text::Span::raw(s).width()
}

fn char_width(c: char) -> usize {
    let mut b = [0u8; 4];
    width(c.encode_utf8(&mut b))
}

/// `s` wrapped at words into lines of at most `w` cells (a longer word is cut).
pub(crate) fn wrap(s: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut cur = String::new();
        let mut cur_w = 0;
        for word in para.split_whitespace() {
            let ww = width(word);
            if cur_w > 0 && cur_w + 1 + ww <= w {
                cur.push(' ');
                cur.push_str(word);
                cur_w += 1 + ww;
                continue;
            }
            if cur_w > 0 {
                out.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            if ww <= w {
                cur.push_str(word);
                cur_w = ww;
                continue;
            }
            for c in word.chars() {
                let cw = char_width(c);
                if cur_w + cw > w {
                    out.push(std::mem::take(&mut cur));
                    cur_w = 0;
                }
                cur.push(c);
                cur_w += cw;
            }
        }
        out.push(cur);
    }
    out
}

/// Pushes `s` wrapped at `w` as lines of one colour.
fn para(out: &mut Vec<Ln>, s: &str, w: usize, role: Role, bold: bool) {
    for l in wrap(s, w) {
        let mut seg = Seg::new(l, role);
        seg.bold = bold;
        out.push(Ln::of(seg));
    }
}

/// The caption of a block: upper-case words, bold, in `role`; `rest` dim after ` · `.
fn cap(out: &mut Vec<Ln>, word: &str, rest: &str, role: Role) {
    let mut l = Ln::of(Seg::new(word, role).bold());
    if !rest.is_empty() {
        l.segs.push(Seg::new(" · ", Role::Muted));
        l.segs.push(Seg::new(rest, Role::Muted));
    }
    out.push(l);
}

/// A row of key chips: `[cap] words`; a chip gets its key when a click may press it.
fn chips(out: &mut Vec<Ln>, cs: &[Chip], scope: Scope, w: usize) {
    let mut l = Ln::default();
    let mut used = 0;
    for c in cs {
        let cap_s = if c.cap.is_empty() {
            String::new()
        } else {
            format!("[{}] ", c.cap)
        };
        let cw = width(&cap_s) + width(&c.label) + 2;
        if used > 0 && used + cw > w {
            out.push(std::mem::take(&mut l));
            used = 0;
        }
        let key = c
            .chords
            .first()
            .filter(|k| !c.inert && click_safe(scope, k));
        let role = if c.inert { Role::Muted } else { Role::Accent };
        let mut a = Seg::new(cap_s, role).bold();
        a.key = key.cloned();
        let mut b = Seg::new(
            c.label.clone(),
            if c.inert { Role::Muted } else { Role::Fg },
        );
        b.key = key.cloned();
        l.segs.push(a);
        l.segs.push(b);
        l.segs.push(Seg::new("  ", Role::Fg));
        used += cw;
    }
    if !l.segs.is_empty() {
        out.push(l);
    }
}

/// The status line role of a decision card.
fn status_role(c: &Card) -> Role {
    match c {
        Card::Nothing => Role::Muted,
        Card::WillSend { .. } | Card::SendingAt { .. } => Role::Accent,
        Card::Sending | Card::Sent => Role::Success,
        Card::NotSent => Role::Danger,
        Card::AnsweredElsewhere | Card::Cancelled => Role::Warning,
    }
}

/// The lines of one block at `w` cells. Questions and options are drawn here only (I10).
fn block_lines(b: &Block, w: usize, lock: Option<&LockCard>, scope: Scope, out: &mut Vec<Ln>) {
    match b {
        Block::Decision(d) => {
            cap(out, d.head, &d.asked, Role::Accent);
            for q in &d.question {
                para(out, q, w, Role::Fg, true);
            }
            if let Some(c) = &d.question_cut {
                para(out, c, w, Role::Muted, false);
            }
            for o in &d.options {
                let mut l = Ln::default();
                l.segs
                    .push(Seg::new(if o.selected { "▸ " } else { "  " }, Role::Accent));
                let key = o.key.map(option_chord).filter(|k| click_safe(scope, k));
                if !o.cap.is_empty() {
                    let mut c = Seg::new(format!("{:<2} ", o.cap), Role::Accent).bold();
                    c.key = key.clone();
                    l.segs.push(c);
                }
                let room = w.saturating_sub(width(&o.cap).max(2) + 3);
                let label: String = cut(&o.label, room);
                let mut s = Seg::new(label, Role::Fg);
                s.bold = o.selected;
                s.key = key;
                l.segs.push(s);
                if o.selected {
                    l.fill = Some(Role::Selection);
                }
                out.push(l);
            }
            if let Some(m) = &d.more {
                para(out, m, w, Role::Muted, false);
            }
            match lock.filter(|l| l.in_card) {
                Some(l) => para(out, &l.text, w, Role::Warning, true),
                None => para(out, &d.status_text, w, status_role(&d.status), false),
            }
            chips(out, &d.status_keys, scope, w);
        }
        Block::Reason(r) => {
            let (word, role) = if r.ask {
                ("WAITS FOR YOU", Role::Accent)
            } else {
                ("STUCK", Role::Warning)
            };
            cap(out, word, "", role);
            para(out, &r.reason, w, Role::Fg, true);
            for e in &r.evidence {
                para(out, e, w, Role::Muted, false);
            }
            chips(out, &r.keys, scope, w);
        }
        Block::Handled(h) => {
            cap(out, h.head, &h.age, Role::Success);
            if let Some(s) = &h.sent {
                para(out, &format!("{s} sent"), w, Role::Success, false);
            }
        }
        Block::Recap(v) => {
            cap(out, "WHAT IT DID", "", Role::Muted);
            for l in v {
                para(out, l, w, Role::Fg, false);
            }
        }
        Block::Changed {
            rows,
            total,
            add,
            del,
            load,
            head,
            ..
        } => {
            if head.is_empty() {
                let mut l = Ln::of(Seg::new("CHANGED", Role::Muted).bold());
                l.segs
                    .push(Seg::new(format!(" · {total} files "), Role::Muted));
                l.segs.push(Seg::new(format!("+{add} "), Role::Success));
                l.segs.push(Seg::new(format!("−{del}"), Role::Danger));
                out.push(l);
            } else {
                cap(out, "CHANGED", head, Role::Muted);
            }
            match load {
                Load::Loading => out.push(Ln::of(Seg::new("loading…", Role::Muted))),
                Load::Failed(c) => para(out, c, w, Role::Warning, false),
                Load::Idle => {
                    for (path, a, d) in rows {
                        let nums = if *d > 0 {
                            format!(" +{a} −{d}")
                        } else {
                            format!(" +{a}")
                        };
                        let mut l = Ln::of(Seg::new(
                            cut(path, w.saturating_sub(width(&nums))),
                            Role::Fg,
                        ));
                        l.segs.push(Seg::new(format!(" +{a}"), Role::Success));
                        if *d > 0 {
                            l.segs.push(Seg::new(format!(" −{d}"), Role::Danger));
                        }
                        out.push(l);
                    }
                }
            }
        }
        Block::Terminal(v) => {
            for l in v {
                out.push(Ln::of(Seg::new(cut(&format!("│ {l}"), w), Role::Muted)));
            }
        }
        Block::Live(t) | Block::Snapshot(t) => {
            let mut tabs = Ln::default();
            for tab in &t.tabs {
                let mut s = Seg::new(format!(" {} ", tab.label), Role::Muted);
                if tab.shown {
                    s.role = Role::Fg;
                    s.bold = true;
                    s.bg = Some(Role::Surface2);
                }
                tabs.segs.push(s);
            }
            out.push(tabs);
            for s in [&t.ended, &t.scrolled, &t.find].into_iter().flatten() {
                para(out, s, w, Role::Muted, false);
            }
            let rows = t.history.as_ref().unwrap_or(&t.lines);
            for l in rows {
                out.push(Ln::of(Seg::new(cut(l, w), Role::Fg)));
            }
        }
        Block::Facts {
            rows,
            page,
            pages,
            head,
            note,
            ..
        } => {
            if !head.is_empty() {
                cap(out, "FACTS", head, Role::Muted);
            }
            let kw = rows.iter().map(|r| width(&r.0)).max().unwrap_or(0).min(14);
            for (k, v) in rows {
                for (i, part) in v.split('\n').enumerate() {
                    let key = if i == 0 { k.as_str() } else { "" };
                    let mut l = Ln::of(Seg::new(format!("{:<kw$} ", cut(key, kw)), Role::Muted));
                    l.segs
                        .push(Seg::new(cut(part, w.saturating_sub(kw + 1)), Role::Fg));
                    out.push(l);
                }
            }
            if let Some(n) = note {
                para(out, n, w, Role::Muted, false);
            }
            if *pages > 1 {
                let s = format!("page {} of {pages}", page + 1);
                out.push(Ln::of(Seg::new(s, Role::Muted)));
            }
        }
        Block::UpNext(rows) => {
            cap(out, "UP NEXT", "", Role::Muted);
            for r in rows {
                up_next_row(out, r, w);
            }
        }
        Block::Away(a) => {
            cap(out, a.head, &a.wait, Role::Accent);
            para(out, &a.title, w, Role::Fg, true);
            para(out, &a.note, w, Role::Muted, false);
            let mut cs = vec![a.open.clone()];
            cs.extend(a.attach.clone());
            chips(out, &cs, scope, w);
            if let Some(o) = a.attach_off {
                para(out, o, w, Role::Muted, false);
            }
            para(out, a.foot, w, Role::Muted, false);
        }
        Block::NoLink(n) => {
            cap(out, n.head, &n.wait, Role::Warning);
            para(out, n.title, w, Role::Fg, true);
            para(out, n.note, w, Role::Muted, false);
            if let Some(c) = &n.pr {
                chips(out, std::slice::from_ref(c), scope, w);
            }
            para(out, n.foot, w, Role::Muted, false);
        }
        Block::Stuck(s) => {
            let role = if s.warn { Role::Warning } else { Role::Info };
            cap(out, s.head, &s.wait, role);
            para(out, &s.title, w, Role::Fg, true);
            para(out, &s.lead, w, Role::Muted, false);
            if let Some(r) = &s.reason {
                para(out, r, w, Role::Fg, false);
            }
            let cs: Vec<Chip> = s.buttons.iter().map(|b| b.chip.clone()).collect();
            chips(out, &cs, scope, w);
            para(out, &s.foot, w, Role::Muted, false);
        }
        Block::NoPr(s) => para(out, s, w, Role::Muted, false),
        Block::Said(s) => {
            cap(out, &s.title.to_uppercase(), &s.head, Role::Muted);
            for (i, p) in s.paras.iter().enumerate() {
                let role = if i == 0 { Role::Fg } else { Role::Muted };
                para(out, p, w, role, false);
            }
        }
        Block::Activity(a) => {
            cap(out, "ACTIVITY", &a.head, Role::Muted);
            for s in [&a.archived, &a.empty].into_iter().flatten() {
                para(out, s, w, Role::Muted, false);
            }
            for r in &a.rows {
                let mut l = Ln::of(Seg::new(format!("{} ", r.time), Role::Muted));
                l.segs
                    .push(Seg::new(format!("{:<6} ", r.source.tag()), Role::Info));
                let times = r.times.as_deref().unwrap_or("");
                let room = w.saturating_sub(width(&r.time) + 8 + width(times));
                l.segs.push(Seg::new(cut(&r.text, room), Role::Fg));
                if !times.is_empty() {
                    l.segs.push(Seg::new(format!(" {times}"), Role::Muted));
                }
                out.push(l);
            }
            if !a.foot.is_empty() {
                para(out, &a.foot, w, Role::Muted, false);
            }
            chips(out, &a.keys, scope, w);
        }
        Block::Checks(c) => {
            cap(out, "CHECKS", &c.head, Role::Muted);
            for r in &c.rows {
                let mut l = Ln::of(Seg::new(format!("{:<9} ", r.result.word()), Role::Muted));
                l.segs
                    .push(Seg::new(cut(&r.name, w.saturating_sub(10)), Role::Fg));
                out.push(l);
            }
            if c.rows.is_empty() && !c.summary.is_empty() {
                para(out, &c.summary, w, Role::Muted, false);
            }
        }
        Block::Commits(c) => {
            cap(out, "COMMITS", &c.head, Role::Muted);
            for r in &c.rows {
                let mut l = Ln::of(Seg::new(format!("{} ", r.sha), Role::Info));
                let room = w.saturating_sub(width(&r.sha) + 2 + width(&r.time));
                l.segs.push(Seg::new(cut(&r.subject, room), Role::Fg));
                l.segs.push(Seg::new(format!(" {}", r.time), Role::Muted));
                out.push(l);
            }
        }
        Block::Aside(v) => {
            cap(out, "SET ASIDE", stage::cloud_pane::ASIDE_HEAD, Role::Muted);
            for a in v {
                para(out, &a.title, w, Role::Fg, false);
                let role = if a.moving { Role::Success } else { Role::Muted };
                para(out, &a.said, w, role, false);
            }
        }
        Block::StateToday(s) => {
            cap(out, "STATE TODAY", &s.head, Role::Muted);
            if let Some(e) = s.empty {
                para(out, e, w, Role::Muted, false);
            }
            for r in &s.rows {
                let mut l = Ln::of(Seg::new(format!("{:<10} ", r.word), Role::Muted));
                l.segs.push(Seg::new(r.time.clone(), Role::Fg));
                out.push(l);
            }
        }
        Block::TypeInto(t) => {
            cap(out, "TO TYPE INTO IT", "", Role::Muted);
            let mut cs = vec![t.open.clone()];
            cs.extend(t.attach.clone());
            chips(out, &cs, scope, w);
            if let Some(n) = t.note {
                para(out, n, w, Role::Muted, false);
            }
        }
    }
}

fn up_next_row(out: &mut Vec<Ln>, r: &stage::pane::UpNextRow, w: usize) {
    let mut l = Ln::default();
    match r.mark {
        Some(m) => {
            let (g, role) = mark(m);
            l.segs.push(Seg::new(format!("{g} "), role));
        }
        None => l.segs.push(Seg::new("  ", Role::Muted)),
    }
    l.segs.push(Seg::new(format!("{:<6}", r.tag), Role::Muted));
    let room = w.saturating_sub(9 + width(&r.wait));
    l.segs.push(Seg::new(cut(&r.title, room), Role::Fg));
    l.segs.push(Seg::new(format!(" {}", r.wait), Role::Muted));
    out.push(l);
    if !r.detail.is_empty() {
        out.push(Ln::of(Seg::new(
            cut(&format!("        {}", r.detail), w),
            Role::Muted,
        )));
    }
}

/// `s` cut to `w` cells with " …".
pub(crate) fn cut(s: &str, w: usize) -> String {
    if width(s) <= w {
        return s.to_string();
    }
    let room = w.saturating_sub(2);
    let (mut used, mut out) = (0, String::new());
    for c in s.chars() {
        let cw = char_width(c);
        if used + cw > room {
            break;
        }
        used += cw;
        out.push(c);
    }
    if w >= 2 {
        out.push_str(" …");
    }
    out
}

// ---------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------

struct Paint<'a, 'b> {
    buf: &'a mut Buffer,
    cx: &'a RenderCx<'b>,
    pane: usize,
    /// Keys get hit targets (the pane has the focus).
    keys: bool,
}

impl Paint<'_, '_> {
    fn style(&self, role: Role, bold: bool, bg: Option<Role>) -> Style {
        let mut s = self.cx.style().fg(self.cx.theme.color(role));
        if let Some(b) = bg {
            s = s.bg(self.cx.theme.color(b));
        }
        if bold {
            s = s.add_modifier(Modifier::BOLD);
        }
        s
    }

    /// Paints `lines` from the top of `r`; returns the rows used.
    fn lines(&mut self, r: Rect, lines: &[Ln]) -> u16 {
        let mut y = r.y;
        for l in lines {
            if y >= r.bottom() {
                break;
            }
            self.line(Rect::new(r.x, y, r.width, 1), l);
            y += 1;
        }
        y - r.y
    }

    fn line(&mut self, r: Rect, l: &Ln) {
        if let Some(f) = l.fill {
            // A filled line covers what was drawn under it: clear the text, then style.
            let s = self.style(Role::Fg, false, Some(f));
            for x in r.left()..r.right() {
                self.buf[(x, r.y)].set_symbol(" ");
            }
            self.buf.set_style(r, s);
        }
        let mut x = r.x;
        for s in &l.segs {
            if x >= r.right() {
                break;
            }
            let room = usize::from(r.right() - x);
            let st = self.style(s.role, s.bold, s.bg.or(l.fill));
            let (nx, _) = self.buf.set_stringn(x, r.y, &s.text, room, st);
            if let Some(k) = s.key.as_ref().filter(|_| self.keys && nx > x) {
                hits::push(
                    Rect::new(x, r.y, nx - x, 1),
                    Target::new(key_id(k)).item(self.pane),
                );
            }
            x = nx;
        }
    }

    fn vbar(&mut self, x: u16, r: Rect) {
        let st = self.style(Role::Border, false, None);
        for y in r.top()..r.bottom() {
            self.buf.set_string(x, y, "│", st);
        }
    }
}

/// The lines of a column of blocks.
fn column(blocks: &[&Block], w: usize, lock: Option<&LockCard>, scope: Scope) -> Vec<Ln> {
    let mut out = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push(Ln::blank());
        }
        block_lines(b, w, lock, scope, &mut out);
    }
    out
}

/// The first character of `w`.
fn first(w: &str) -> &str {
    w.char_indices().nth(1).map_or(w, |(i, _)| &w[..i])
}

/// The lines of the wide Triage's third column (§6.4): up next and the fleet. Read only.
fn wide_lines(wv: &stage::wide::WideVm, w: usize) -> Vec<Ln> {
    let mut out = Vec::new();
    cap(&mut out, "UP NEXT", "", Role::Muted);
    if wv.up_next.is_empty() {
        out.push(Ln::of(Seg::new("Nothing else waits.", Role::Muted)));
    }
    for r in &wv.up_next {
        up_next_row(&mut out, r, w);
    }
    out.push(Ln::blank());
    // Full words over the counts when they fit, else their first letters and a legend.
    let full = w >= 7 * wv.words.len() + 12;
    let cw = if full { 7 } else { 3 };
    let nw = w.saturating_sub(cw * wv.words.len()).max(4);
    let mut h = Ln::of(Seg::new(format!("{:<nw$}", "FLEET"), Role::Muted).bold());
    for word in wv.words {
        let s = if full { word } else { first(word) };
        h.segs.push(Seg::new(format!("{s:>cw$}"), Role::Muted));
    }
    out.push(h);
    for r in &wv.fleet {
        let mut l = Ln::of(Seg::new(format!("{:<nw$}", cut(&r.repo, nw - 1)), Role::Fg));
        for (i, n) in r.counts.iter().enumerate() {
            let (s, role) = match (*n, i) {
                (0, _) => ("·".to_string(), Role::Muted),
                (n, 0 | 1) => (n.to_string(), Role::Danger),
                (n, _) => (n.to_string(), Role::Fg),
            };
            l.segs.push(Seg::new(format!("{s:>cw$}"), role));
        }
        out.push(l);
    }
    if wv.more > 0 {
        let s = format!("+{} repositories", wv.more);
        out.push(Ln::of(Seg::new(s, Role::Muted)));
    }
    if !full {
        let legend: Vec<String> = (wv.words.iter())
            .map(|w| format!("{} {w}", first(w)))
            .collect();
        para(&mut out, &legend.join(" · "), w, Role::Muted, false);
    }
    out
}

/// The open text field (§12.5): title, the draft (cut at the cell, so the cursor maps),
/// its keys. Returns the lines and the cursor's (row, col) in them.
fn field_lines(f: &FieldVm, w: usize, scope: Scope) -> (Vec<Ln>, (usize, usize)) {
    let mut out = Vec::new();
    cap(&mut out, &f.title.to_uppercase(), "", Role::Accent);
    let w = w.max(2);
    let (mut row, mut colw) = (out.len(), 0usize);
    let mut cursor = (row, 0);
    let mut cur = String::new();
    let mut at = 0;
    for c in f.text.chars() {
        if at == f.cursor {
            cursor = (row, colw);
        }
        at += c.len_utf8();
        if c == '\n' {
            out.push(Ln::of(Seg::new(std::mem::take(&mut cur), Role::Fg)));
            row += 1;
            colw = 0;
            continue;
        }
        let cw = char_width(c);
        if colw + cw > w {
            out.push(Ln::of(Seg::new(std::mem::take(&mut cur), Role::Fg)));
            row += 1;
            colw = 0;
        }
        cur.push(c);
        colw += cw;
    }
    if at <= f.cursor {
        cursor = (row, colw);
    }
    out.push(Ln::of(Seg::new(cur, Role::Fg)));
    chips(&mut out, &f.hint, scope, w);
    (out, cursor)
}

/// The triage body leaf: holds the view-model behind an `Rc` (H4) and lays it out in
/// cells while it paints.
struct Body {
    vm: Rc<PaneVm>,
    pane: usize,
    scope: Scope,
    focused: bool,
}

impl<M> Widget<M> for Body {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.is_empty() {
            return;
        }
        hits::push(area, Target::new(ID).item(self.pane));
        let vm = &*self.vm;
        let scope = self.scope;
        let mut p = Paint {
            buf,
            cx,
            pane: self.pane,
            keys: self.focused,
        };
        let aw = usize::from(area.width);
        // Bars at the bottom of the body: the lock (when not in the card), what moved
        // behind `]`.
        let mut foot = Vec::new();
        if let Some(l) = vm.lock.as_ref().filter(|l| !l.in_card) {
            para(&mut foot, &l.text, aw, Role::Warning, true);
        }
        if let Some(b) = stage::pane::behind_text(&vm.behind) {
            para(&mut foot, &b, aw, Role::Muted, false);
        }
        let fh = (foot.len() as u16).min(area.height / 2);
        let body = Rect::new(area.x, area.y, area.width, area.height - fh);
        p.lines(Rect::new(area.x, body.bottom(), area.width, fh), &foot);
        if vm.pr.is_some() || vm.other.is_some() {
            // The pull request, run, config change and Neil item bodies are their lanes'
            // (3.2, 3.4); triage names the object in the head only.
            let l = Ln::of(Seg::new(
                "This item opens in its own pane (Enter).",
                Role::Muted,
            ));
            p.lines(body, std::slice::from_ref(&l));
            return;
        }
        let lock = vm.lock.as_ref();
        let main_rect;
        if vm.compact {
            // Stacked (§4.1 compact): card, evidence, facts, in the order of the model.
            main_rect = body;
            let all: Vec<&Block> = vm.blocks.iter().map(|b| &b.block).collect();
            let lines = column(&all, aw, lock, scope);
            p.lines(body, &lines);
        } else {
            let pick = |c: Col| -> Vec<&Block> {
                (vm.blocks.iter())
                    .filter(|b| b.col == c)
                    .map(|b| &b.block)
                    .collect()
            };
            let (main, main2, right) = (pick(Col::Main), pick(Col::Main2), pick(Col::Right));
            let total = body.width;
            let right_w = if right.is_empty() {
                0
            } else {
                // The card lives here (§6.1): wider than the GUI's share, as a cell is.
                (total * 2 / 5)
                    .max((vm.right_px / 10) as u16)
                    .min(64)
                    .min(total / 2)
            };
            let wide_w = if vm.wide.is_some() {
                (total / 4).clamp(24, 40)
            } else {
                0
            };
            let seps = u16::from(right_w > 0) + u16::from(wide_w > 0);
            let main_w = total.saturating_sub(right_w + wide_w + seps * 3);
            main_rect = Rect::new(body.x, body.y, main_w, body.height);
            let mut x = body.x + main_w;
            let mut col_lines = column(&main, usize::from(main_w), lock, scope);
            if !main2.is_empty() {
                col_lines.push(Ln::blank());
                col_lines.extend(column(&main2, usize::from(main_w), lock, scope));
            }
            p.lines(main_rect, &col_lines);
            if let Some(wv) = vm.wide.as_ref() {
                p.vbar(x + 1, body);
                let r = Rect::new(x + 3, body.y, wide_w, body.height);
                p.lines(r, &wide_lines(wv, usize::from(wide_w)));
                x += 3 + wide_w;
            }
            if right_w > 0 {
                p.vbar(x + 1, body);
                let r = Rect::new(x + 3, body.y, right_w, body.height);
                p.lines(r, &column(&right, usize::from(right_w), lock, scope));
            }
        }
        // Over the body: the why view at the top, the field at the bottom of the main column.
        if let Some(w) = vm.why.as_ref() {
            let mut l = Vec::new();
            para(
                &mut l,
                &w.head,
                usize::from(main_rect.width),
                Role::Fg,
                true,
            );
            for s in &w.lines {
                para(&mut l, s, usize::from(main_rect.width), Role::Muted, false);
            }
            let h = (l.len() as u16).min(main_rect.height);
            let r = Rect::new(main_rect.x, main_rect.y, main_rect.width, h);
            l.iter_mut().for_each(|x| x.fill = Some(Role::Surface2));
            // Clear what the card drew under it: the view covers its rows.
            let blank = Ln {
                segs: vec![],
                fill: Some(Role::Surface2),
            };
            for y in r.top()..r.bottom() {
                p.line(Rect::new(r.x, y, r.width, 1), &blank);
            }
            p.lines(r, &l);
        }
        if let Some(f) = vm.field.as_ref() {
            let (mut l, (cr, cc)) = field_lines(f, usize::from(main_rect.width), scope);
            let h = (l.len() as u16).min(main_rect.height);
            let r = Rect::new(main_rect.x, main_rect.bottom() - h, main_rect.width, h);
            l.iter_mut().for_each(|x| x.fill = Some(Role::Surface2));
            let blank = Ln {
                segs: vec![],
                fill: Some(Role::Surface2),
            };
            for y in r.top()..r.bottom() {
                p.line(Rect::new(r.x, y, r.width, 1), &blank);
            }
            p.lines(r, &l);
            let (cy, cx_) = (r.y + cr as u16, r.x + cc as u16);
            if self.focused && cy < r.bottom() && cx_ < r.right() {
                cursor::request(Position::new(cx_, cy), cursor::Shape::Bar);
            }
        }
    }

    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}
