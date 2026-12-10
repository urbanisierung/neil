//! Menu / palette / find across objects (4.1). Typing narrows the list; Up/Down choose a
//! row; Enter acts only on an arrow-chosen row (as the GUI does); `Esc` closes.
//!
//! The layer snapshots its rows when it opens (the registry's commands). Search-everything
//! hits arrive off-thread and are added with [`extend_hits`]; nothing here does I/O (H3).
use super::Msg as LayerMsg;
use crate::rt::Fx;
use crate::rt::cursor::{self, Shape};
use crate::rt::input::chord_of;
use crate::ui::palette::{Keyed, commands, paint_row};
use crate::ui::popup::Popup;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, RenderCx, Role, Widget};
use crate::{App, Msg as RootMsg};
use neil_ui::keymap::{ChordFocus, ChordOutcome, ChordScope, KeyChord};
use neil_ui::lineedit::{LineEdit, Outcome};
use neil_ui::palette::{PaletteItem, search};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use std::rc::Rc;

/// Hit id of the list; rows carry the row index as the item.
pub const LIST: &str = "layer.menu.list";

pub struct State {
    q: LineEdit,
    all: Vec<PaletteItem>,
    /// Hits from search-everything, shown after the matching commands.
    extra: Vec<PaletteItem>,
    shown: Rc<Vec<PaletteItem>>,
    /// The arrow-chosen row; `None` until an arrow key (or a click) chooses one.
    sel: Option<usize>,
    list: Rc<ListState>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            q: LineEdit::new(false),
            all: Vec::new(),
            extra: Vec::new(),
            shown: Rc::new(Vec::new()),
            sel: None,
            list: ListState::new(),
        }
    }
}

impl State {
    /// The text typed so far.
    pub fn query(&self) -> &str {
        self.q.as_str()
    }
    /// The rows shown now.
    pub fn rows(&self) -> &[PaletteItem] {
        &self.shown
    }
    /// The arrow-chosen row.
    pub fn selected(&self) -> Option<usize> {
        self.sel
    }
    fn refilter(&mut self) {
        let mut v = search(&self.all, self.q.as_str());
        v.extend(self.extra.iter().cloned());
        self.shown = Rc::new(v);
        self.sel = None;
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// An editing key in the find field.
    Edit(KeyChord),
    /// Pasted text.
    Paste(String),
    /// Choose the row `n` away (negative: up).
    Move(i32),
    /// A click on row `i`: choose it and act.
    Click(usize),
    /// Search-everything hits arrived (off-thread job result).
    Hits(Vec<PaletteItem>),
    /// A key the field ignores; keeps the modal trapping.
    Nothing,
}

/// Adds search-everything hits (commands first, then these). The seam for the hub job.
pub fn extend_hits(app: &mut App, hits: Vec<PaletteItem>) {
    let s = &mut app.lu.menu;
    s.extra = hits;
    let keep = s.sel;
    s.refilter();
    s.sel = keep.filter(|i| *i < s.shown.len());
}

pub fn opened(app: &mut App, _fx: &mut Fx) {
    let s = &mut app.lu.menu;
    *s = State::default();
    s.all = commands();
    s.refilter();
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Edit(c) => {
            if app.lu.menu.q.handle(&c) == Outcome::Edited {
                app.lu.menu.refilter();
            }
        }
        Msg::Paste(t) => {
            app.lu.menu.q.paste(&t);
            app.lu.menu.refilter();
        }
        Msg::Move(d) => {
            let s = &mut app.lu.menu;
            let n = s.shown.len();
            if n > 0 {
                let i = match s.sel {
                    None if d > 0 => 0,
                    None => n - 1,
                    Some(i) => (i as i64 + i64::from(d)).clamp(0, n as i64 - 1) as usize,
                };
                s.sel = Some(i);
                s.list.follow();
            }
        }
        Msg::Click(i) => {
            if let Some(it) = app.lu.menu.shown.get(i) {
                let a = it.action.clone();
                super::update(app, LayerMsg::Run(a), fx);
            }
        }
        Msg::Hits(h) => extend_hits(app, h),
        Msg::Nothing => {}
    }
}

fn wrap(m: Msg) -> RootMsg {
    RootMsg::Layer(LayerMsg::Menu(m))
}

struct Scope;
impl ChordScope for Scope {
    fn is_bound(&self, _: &KeyChord) -> bool {
        false
    }
    fn focus(&self) -> ChordFocus {
        ChordFocus::FindField
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let s = &app.lu.menu;
    route(k, s.sel.and_then(|i| s.shown.get(i)).map(|it| &it.action))
}

/// The message for a key; `chosen` is the arrow-chosen row's action. `None` lets the shell
/// keys see it: `Esc` closes, `Ctrl+Q` quits, `Ctrl+K` reopens, `?` is the app's help key.
fn route(k: &KeyEvent, chosen: Option<&neil_ui::keymap::Action>) -> Option<RootMsg> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let plain = !ctrl && !k.modifiers.contains(KeyModifiers::ALT);
    match k.code {
        KeyCode::Esc | KeyCode::Char('?') if plain => return None,
        KeyCode::Char('q' | 'k') if ctrl => return None,
        KeyCode::Down | KeyCode::Tab if plain => return Some(wrap(Msg::Move(1))),
        KeyCode::Up | KeyCode::BackTab if plain => return Some(wrap(Msg::Move(-1))),
        // Legacy-safe twins of the arrows (every terminal sends Ctrl+N / Ctrl+P).
        KeyCode::Char('n') if ctrl => return Some(wrap(Msg::Move(1))),
        KeyCode::Char('p') if ctrl => return Some(wrap(Msg::Move(-1))),
        KeyCode::PageDown => return Some(wrap(Msg::Move(8))),
        KeyCode::PageUp => return Some(wrap(Msg::Move(-8))),
        KeyCode::Enter => {
            return Some(match chosen {
                Some(a) => RootMsg::Layer(LayerMsg::Run(a.clone())),
                None => wrap(Msg::Nothing),
            });
        }
        _ => {}
    }
    Some(match chord_of(k, &Scope) {
        ChordOutcome::Text(t) => wrap(Msg::Paste(t)),
        ChordOutcome::Chord(c) => wrap(Msg::Edit(c)),
        ChordOutcome::Nothing => wrap(Msg::Nothing),
    })
}

pub fn paste(_app: &App, s: String) -> Option<RootMsg> {
    Some(wrap(Msg::Paste(s)))
}

pub fn view(app: &App) -> Node<RootMsg> {
    let s = &app.lu.menu;
    let (cols, rows) = (app.cols, app.rows);
    let w = cols.saturating_sub(4).min(76);
    let h = rows.saturating_sub(4).clamp(6, 20);
    let shown_keys = s.shown.clone();
    let (q, shown, sel, state) = (
        s.q.as_str().to_string(),
        s.shown.clone(),
        s.sel,
        s.list.clone(),
    );
    let body = Rc::new(move |a: Rect, b: &mut Buffer, cx: &RenderCx<'_>| {
        if a.height < 3 {
            return;
        }
        let st = cx.style();
        let muted = st.fg(cx.theme.color(Role::Muted));
        b.set_stringn(a.x + 1, a.y, "> ", 2, muted);
        let field_w = usize::from(a.width.saturating_sub(4));
        b.set_stringn(a.x + 3, a.y, &q, field_w, st);
        let caret = (q.chars().count()).min(field_w) as u16;
        cursor::request(Position::new(a.x + 3 + caret, a.y), Shape::Bar);
        let count = format!("{}", shown.len());
        let cw = count.len() as u16;
        b.set_string(a.x + a.width.saturating_sub(cw + 1), a.y, &count, muted);
        let sep = "─".repeat(usize::from(a.width));
        b.set_stringn(a.x, a.y + 1, &sep, usize::from(a.width), muted);
        let list = Rect::new(a.x, a.y + 2, a.width, a.height - 2);
        if shown.is_empty() {
            b.set_stringn(a.x + 1, list.y, "No match", usize::from(a.width), muted);
            return;
        }
        let rows = shown.clone();
        let v: VList<RootMsg> = VList::new(
            LIST,
            rows.len(),
            sel.unwrap_or(usize::MAX),
            state.clone(),
            Rc::new(move |i, r, buf, cx, is_sel| paint_row(&rows[i], r, buf, cx, is_sel)),
            Rc::new(|i| wrap(Msg::Click(i))),
        );
        v.render(list, b, cx);
    });
    let chosen = sel
        .and_then(|i| shown_keys.get(i))
        .map(|it| it.action.clone());
    let popup = Popup {
        id: "layer.menu".into(),
        anchor: Rect::new(cols.saturating_sub(w) / 2, 2, w, 0),
        size: (w, h),
        title: "Menu".into(),
        layer: 1,
        body,
    };
    let keyed = Keyed {
        inner: Box::new(popup),
        keys: Rc::new(move |k| route(k, chosen.as_ref())),
    };
    Node::leaf("w-full h-full", keyed).id("layer.menu")
}
