//! The Stage (plan E5). Phase 0: the session list of the fleet as a frame for the lanes;
//! triage (1.2), focus panes (1.4) and the pane kinds replace it.

pub mod drive;
pub mod other;
pub mod pr;
pub mod read;
pub mod session;
pub mod triage;
pub mod watched;

use crate::rt::Fx;
use crate::ui::vlist::VList;
use crate::ui::{Node, RenderCx, Role, col};
use crate::{App, Msg as RootMsg};
use neil_core::Light;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use std::rc::Rc;

/// The focus and hit id of the Stage list.
pub const ID: &str = "stage";

#[derive(Clone, Debug)]
pub enum Msg {
    /// One event for the stage reducer, at this time of its clock (unix ms).
    In(drive::In, i64),
    /// The clock's tick (`stage::next_clock`).
    Tick(i64),
    /// A board read, made off the loop.
    Read(std::sync::Arc<read::Read>),
    /// The report of a command, at this time.
    Done(drive::Done, i64),
    Select(usize),
    /// Wheel: rows, positive down. The selection stays.
    Scroll(i32),
    Group(usize),
    ScrollGroups(i32),
    ToggleLeft,
    ToggleFacts,
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    if drive::update(app, &m, fx) {
        return;
    }
    match m {
        Msg::In(..) | Msg::Tick(_) | Msg::Read(_) | Msg::Done(..) => {}
        Msg::Select(i) => {
            app.selected = i.min(app.fleet.rows.len().saturating_sub(1));
            app.list.follow();
        }
        Msg::Scroll(d) => app.list.scroll(d),
        Msg::Group(i) => {
            app.group_sel = i.min(app.fleet.groups.len().saturating_sub(1));
            app.groups.follow();
            if let Some(r) = app.fleet.rows.iter().position(|r| r.group == app.group_sel) {
                app.selected = r;
                app.list.follow();
            }
        }
        Msg::ScrollGroups(d) => app.groups.scroll(d),
        Msg::ToggleLeft => app.left_open = !app.left_open,
        // Where a column fits `Alt+B` is the reducer's flag (`Pane::facts`); below that the
        // facts are an overlay the shell holds.
        Msg::ToggleFacts if app.fit.facts.is_some() => {
            let ev = drive::In::Key {
                chord: "alt+b".parse().expect("a chord"),
                typed: None,
                repeat: false,
            };
            drive::feed(app, ev, app.now_ms(), fx);
        }
        Msg::ToggleFacts => app.facts_open = !app.facts_open,
    }
}

/// Every chord counts as bound: the reducer decides what a key does, the chord builder
/// only names it (as the GUI hands every key-down to `stage::event`).
struct AllKeys(neil_ui::keymap::ChordFocus);

impl neil_ui::keymap::ChordScope for AllKeys {
    fn is_bound(&self, _: &neil_ui::KeyChord) -> bool {
        true
    }
    fn focus(&self) -> neil_ui::keymap::ChordFocus {
        self.0
    }
}

/// A key-down as the reducer's event: its chord, the text it types and whether it repeats.
pub fn key_msg(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    use neil_ui::keymap::ChordOutcome;
    use ratatui::crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    let at = app.now_ms();
    let focus = drive::scope(app, at).focus();
    let chord = match crate::rt::input::chord_of(k, &AllKeys(focus)) {
        ChordOutcome::Chord(c) => c,
        ChordOutcome::Text(t) => t.parse().ok()?,
        ChordOutcome::Nothing => return None,
    };
    let typed = match k.code {
        KeyCode::Char(c)
            if !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
        {
            Some(c.to_string())
        }
        _ => None,
    };
    let ev = drive::In::Key {
        chord,
        typed,
        repeat: k.kind == KeyEventKind::Repeat,
    };
    Some(RootMsg::Stage(Msg::In(ev, at)))
}

fn mark(l: Light) -> (&'static str, Role) {
    match l {
        Light::Red => ("●", Role::Danger),
        Light::Green => ("▶", Role::Success),
        Light::Pending => ("◌", Role::Info),
        _ => ("○", Role::Muted),
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let fleet = app.fleet.clone();
    let row = Rc::new(
        move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
            let r = &fleet.rows[i];
            let st = cx.style();
            let (m, role) = mark(r.light);
            let mst = if sel { st } else { st.fg(cx.theme.color(role)) };
            b.set_stringn(a.x + 1, a.y, m, 1, mst);
            b.set_stringn(a.x + 3, a.y, &r.state, 9, mst);
            let w = usize::from(a.width);
            let repo = r.repo.as_deref().unwrap_or("");
            let repo_w = if w > 60 { 24 } else { 0 };
            b.set_stringn(a.x + 13, a.y, &r.title, w.saturating_sub(14 + repo_w), st);
            if repo_w > 0 {
                let rst = if sel {
                    st
                } else {
                    st.fg(cx.theme.color(Role::Muted))
                };
                b.set_stringn(a.x + a.width - repo_w as u16, a.y, repo, repo_w - 1, rst);
            }
        },
    );
    let list = Node::leaf(
        "grow",
        VList::new(
            ID,
            app.fleet.rows.len(),
            app.selected,
            app.list.clone(),
            row,
            Rc::new(|i| RootMsg::Stage(Msg::Select(i))),
        ),
    )
    .id(ID);
    col("grow border", [list]).title(if app.loaded {
        "Sessions"
    } else {
        "Sessions (reading…)"
    })
}

/// The stage's own view state that the reducer does not hold (1.4: pane widths after a
/// border drag).
#[derive(Clone, Debug, Default)]
pub struct Local {}

/// A pointer event on the stage (`stage`, `pane.<i>...` ids; 1.2, 1.4). Targets inside a
/// triage body (`pane.triage*`) are the triage's ([`triage::mouse`]).
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    use crate::rt::MouseAct;
    let t = ev.target.as_ref()?;
    if t.id.starts_with("pane.triage") {
        return triage::mouse(app, ev);
    }
    match (t.id.as_ref(), &ev.act, t.item) {
        (ID, MouseAct::Click { .. }, Some(i)) => Some(RootMsg::Stage(Msg::Select(i))),
        (ID, MouseAct::Wheel(n), _) => Some(RootMsg::Stage(Msg::Scroll(i32::from(*n) * 3))),
        _ => None,
    }
}
