//! A note: free text with an optional checklist (`a n`, docs/design/tui/12-activities-r2.md S5).
//! The text is the row's work spec (`activity_spec`, at most 4 KiB, local only, never synced);
//! the first line is the title. A note never needs you and has nothing to poll. Details show
//! the text with a line cursor: `j` `k` move, `Space` ticks the box of the line, `o` opens the
//! first `https://` address of the line (through the same opener and scheme check as every
//! link), `e` edits. The editor is a modal with a multi-line field; `Ctrl+S` saves.

use super::super::open::Target;
use super::super::{Lane, Msg as Lanes, Op};
use super::{AddRow, Flow, KindView};
use crate::rt::Fx;
use crate::ui::textarea::{Edit, TextArea};
use crate::ui::theme::Tone;
use crate::ui::{Node, Role, col, modal, text};
use crate::views::status::{Badge, Cell};
use crate::{App, Msg as Root};
use neil_core::plan::Step;
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use neil_storage::ActivityRow;
use neil_ui::checklist;
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Hit id of the editor's field.
const FIELD_ID: &str = "lanes.note";

/// Largest stored note, in bytes of its spec (`{"text":"…"}`, escapes counted).
pub const MAX_SPEC: usize = neil_core::plan::MAX_ITEM_SPEC;

/// The spec a note is stored as, or why it is refused: too long, or it holds something that
/// looks like a secret (`neil_core::plan::check_item_spec`: a note is not a vault).
pub fn spec_of(text: &str) -> Result<serde_json::Value, String> {
    let v = serde_json::json!({ "text": text });
    if v.to_string().len() > MAX_SPEC {
        return Err(format!(
            "Too long: a note holds at most {} KiB",
            MAX_SPEC / 1024
        ));
    }
    neil_core::plan::check_item_spec(&v).map_err(|e| format!("Not saved: {e}"))?;
    Ok(v)
}

/// The text of a stored note spec (empty when it is not one).
pub fn text_of(spec: &str) -> String {
    serde_json::from_str::<serde_json::Value>(spec)
        .ok()
        .and_then(|v| v.get("text")?.as_str().map(String::from))
        .unwrap_or_default()
}

/// The stored size of `text` as a spec, in bytes.
fn used(text: &str) -> usize {
    serde_json::json!({ "text": text }).to_string().len()
}

pub struct Note;

pub static VIEW: Note = Note;

/// The editor (a modal) and the line cursor of the note shown in Details.
#[derive(Debug, Default)]
pub struct State {
    /// The note the cursor belongs to; another note resets it to the first line.
    pub row: Option<ActivityId>,
    pub cursor: usize,
    pub editor: Option<Editor>,
    /// A tick not yet in the snapshot: (note, text, `Snapshot::now` it was made at). It
    /// keeps a second `Space` from toggling the stale text before the reload lands.
    pub ticked: Option<(ActivityId, String, i64)>,
}

#[derive(Debug)]
pub struct Editor {
    pub project: ProjectId,
    /// The note being edited (`None`: a new one).
    pub row: Option<(ActivityId, String)>,
    pub area: TextArea,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// `a n`: a new note in the project.
    New(ProjectId),
    /// `e`: edit the note.
    Edit(ActivityId),
    Key(KeyEvent),
    Paste(String),
    Save,
    Cancel,
    /// `j` / `k` in Details (line delta).
    Move(ActivityId, i32),
    /// `Space` in Details: tick or untick the box of the cursor line.
    Tick(ActivityId),
    /// A click in the editor's field (screen cell).
    Click(u16, u16),
    /// The wheel over the editor's field (lines; positive scrolls down).
    Wheel(i32),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Note(m))
}

/// The note's text as Details show it: a tick the snapshot does not hold yet wins.
pub fn text_now(app: &App, a: ActivityId) -> String {
    match &app.lanes.note.ticked {
        Some((id, t, at)) if *id == a && *at == app.home.snap.now => t.clone(),
        _ => app.home.snap.note(a).to_string(),
    }
}

/// The cursor line of note `a`, kept inside its text.
pub fn cursor(app: &App, a: ActivityId) -> usize {
    let st = &app.lanes.note;
    let n = if st.row == Some(a) { st.cursor } else { 0 };
    n.min(text_now(app, a).split('\n').count().saturating_sub(1))
}

fn row_of(app: &App, a: ActivityId) -> Option<&ActivityRow> {
    (app.home.snap.acts.iter()).find(|x| x.id == a && x.kind == ActivityKind::Note)
}

/// A new key for a note: unique per call and per clock reading, never the text.
fn new_key() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("note-{t:x}-{}", SEQ.fetch_add(1, Ordering::Relaxed))
}

/// The op that stores `text` as note `key` of `project` (a new key adds the row; the same
/// key replaces its title and text).
fn save_op(project: ProjectId, key: String, text: &str) -> Result<Op, String> {
    let spec = spec_of(text)?;
    let mut title = checklist::title_of(text);
    if title.is_empty() {
        title = "Note".into();
    }
    Ok(Op::Add(
        project,
        Step::AddItem {
            item: ActivityKind::Note.as_str().into(),
            key,
            title,
            repo: None,
            spec: Some(spec),
        },
    ))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::New(p) => {
            app.lanes.picker = None;
            app.lanes.note.editor = Some(editor(p, None, ""));
        }
        Msg::Edit(a) => {
            let Some(x) = row_of(app, a) else {
                return;
            };
            let Some(p) = x.project_id else {
                return app.lanes.fail("File the note in a project first");
            };
            let ed = editor(p, Some((a, x.key.clone())), &text_now(app, a));
            app.lanes.note.editor = Some(ed);
        }
        Msg::Key(k) => {
            let Some(ed) = app.lanes.note.editor.as_mut() else {
                return;
            };
            match ed.area.key(&k) {
                Edit::Send => update(app, Msg::Save, fx),
                Edit::Cancel => app.lanes.note.editor = None,
                Edit::Edited => ed.error = None,
                Edit::Moved | Edit::Ignored => {}
            }
        }
        Msg::Paste(t) => {
            if let Some(ed) = app.lanes.note.editor.as_mut()
                && ed.area.paste(&t) == Edit::Edited
            {
                ed.error = None;
            }
        }
        Msg::Click(x, y) => {
            if let Some(ed) = app.lanes.note.editor.as_mut() {
                click(ed, x, y);
            }
        }
        Msg::Wheel(n) => {
            if let Some(ed) = app.lanes.note.editor.as_mut() {
                ed.area.scroll_by(n);
            }
        }
        Msg::Cancel => app.lanes.note.editor = None,
        Msg::Save => {
            let Some(ed) = app.lanes.note.editor.as_mut() else {
                return;
            };
            let text = ed.area.text();
            if text.trim().is_empty() {
                ed.error = Some("Type a note first".into());
                return;
            }
            let key = ed.row.as_ref().map_or_else(new_key, |(_, k)| k.clone());
            match save_op(ed.project, key, &text) {
                Ok(op) => {
                    app.lanes.note.editor = None;
                    super::super::update(app, Lanes::Run(op), fx);
                }
                Err(e) => ed.error = Some(e),
            }
        }
        Msg::Move(a, d) => {
            let at = cursor(app, a);
            let last = text_now(app, a).split('\n').count().saturating_sub(1);
            let to = (at as i64 + i64::from(d)).clamp(0, last as i64) as usize;
            app.lanes.note.row = Some(a);
            app.lanes.note.cursor = to;
        }
        Msg::Tick(a) => {
            let Some(x) = row_of(app, a) else {
                return;
            };
            let Some(p) = x.project_id else {
                return;
            };
            let key = x.key.clone();
            let old = text_now(app, a);
            let Some(new) = checklist::toggle(&old, cursor(app, a)) else {
                app.lanes.status = "Move to a checklist line (- [ ] item), then Space".into();
                return;
            };
            match save_op(p, key, &new) {
                Ok(op) => {
                    app.lanes.note.ticked = Some((a, new, app.home.snap.now));
                    super::super::update(app, Lanes::Run(op), fx);
                }
                Err(e) => app.lanes.fail(e),
            }
        }
    }
}

/// A click in the field: the caret goes to the cell; on the `[ ]` of a checklist line the
/// box is ticked or unticked as well (an ordinary edit: it can be undone with `Ctrl+Z`).
fn click(ed: &mut Editor, x: u16, y: u16) {
    let Some((row, col)) = ed.area.cell(x, y) else {
        return;
    };
    let hit = box_hit(&ed.area.edit.borrow(), row, col);
    ed.area.click(x, y);
    if let Some(mark) = hit {
        let mut e = ed.area.edit.borrow_mut();
        let now = if e.text[mark..].starts_with(' ') {
            "x"
        } else {
            " "
        };
        (e.anchor, e.cursor) = (Some(mark), mark + 1);
        e.insert_text(now);
        ed.error = None;
    }
}

/// The byte of the mark of the box under visible row `row`, display column `col`, if the
/// cell is on the `[`, the mark or the `]` of a checklist line that starts on that row.
fn box_hit(e: &neil_ui::lineedit::LineEdit, row: usize, col: usize) -> Option<usize> {
    let lines = e.visual_lines();
    let first = e.scroll.min(lines.len().checked_sub(1)?);
    let (s, _) = *lines.get(first + row)?;
    // A wrapped continuation row is not the start of a line.
    if s > 0 && e.text.as_bytes().get(s - 1) != Some(&b'\n') {
        return None;
    }
    let end = e.text[s..].find('\n').map_or(e.text.len(), |p| s + p);
    let line = &e.text[s..end];
    let (a, b) = checklist::box_span(line)?;
    if !(a..=b).contains(&col) {
        return None;
    }
    Some(s + checklist::box_mark(line)?)
}

/// A pointer event over the editor (its field is the only hit target it handles).
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Root> {
    use crate::rt::MouseAct;
    typing(app).then_some(())?;
    (ev.target.as_ref()?.id == FIELD_ID).then_some(())?;
    match ev.act {
        MouseAct::Click { .. } => Some(wrap(Msg::Click(ev.x, ev.y))),
        MouseAct::Wheel(n) => Some(wrap(Msg::Wheel(i32::from(n) * 3))),
        _ => None,
    }
}

fn editor(project: ProjectId, row: Option<(ActivityId, String)>, text: &str) -> Editor {
    let area = TextArea::with_text(text);
    area.edit.borrow_mut().max_chars = Some(MAX_SPEC);
    Editor {
        project,
        row,
        area,
        error: None,
    }
}

/// Whether the editor has the keyboard.
pub fn typing(app: &App) -> bool {
    app.lanes.note.editor.is_some()
}

/// Every key goes to the field while the editor is open.
pub fn key(_app: &App, k: &KeyEvent) -> Option<Root> {
    Some(wrap(Msg::Key(*k)))
}

pub fn paste(app: &App, t: String) -> Option<Root> {
    typing(app).then(|| wrap(Msg::Paste(t)))
}

/// The editor over the lanes.
pub fn view(app: &App) -> Option<Node<Root>> {
    let ed = app.lanes.note.editor.as_ref()?;
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    let h = app.rows.saturating_sub(4).clamp(9, 16);
    let rows = h.saturating_sub(5).max(3);
    let t = ed.area.text();
    let n = used(&t);
    let tone = if n > MAX_SPEC {
        "text-danger"
    } else {
        "text-muted"
    };
    let mut body: Vec<Node<Root>> = vec![
        Node::leaf(
            &format!("h-{rows} shrink-0"),
            ed.area.view(
                FIELD_ID,
                "First line is the title. - [ ] item makes a checklist",
                true,
            ),
        ),
        text(format!("{n} of {MAX_SPEC} bytes"))
            .class(&format!("{tone} truncate shrink-0"))
            .into(),
    ];
    if let Some(e) = &ed.error {
        body.push(text(e.clone()).class("text-danger wrap shrink-0").into());
    }
    body.push(
        text(hints::fit(
            &[hints::NOTE_EDIT],
            usize::from(wd.saturating_sub(4)),
        ))
        .class("text-muted truncate shrink-0")
        .into(),
    );
    let title = if ed.row.is_some() {
        "Edit note"
    } else {
        "New note"
    };
    Some(modal(
        title,
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Cancel),
    ))
}

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// The status column of a checklist: `2/5`, `✓` at all done, nothing for plain text.
pub fn cells(done: usize, total: usize) -> Vec<Cell> {
    if total == 0 {
        return vec![];
    }
    let blank: Cell = (" ", Tone::Role(Role::Muted));
    if done == total {
        return vec![blank, ("✓", Tone::Role(Role::Success))];
    }
    let m = Tone::Role(Role::Muted);
    let mut v = vec![blank];
    let num = |v: &mut Vec<Cell>, n: usize| {
        for b in n.min(99).to_string().bytes() {
            v.push((DIGITS[usize::from(b - b'0')], m));
        }
    };
    num(&mut v, done);
    v.push(("/", m));
    num(&mut v, total);
    v
}

impl KindView for Note {
    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        let (done, total, _) = checklist::parse(&text_now(app, x.id));
        let mut b = Badge {
            cells: cells(done, total),
            ..Badge::default()
        };
        if total > 0 {
            b.facts = vec![("Checklist", format!("{done} of {total} done"))];
        }
        b
    }

    fn pane(&self, app: &App, x: &ActivityRow) -> Option<Vec<Node<Root>>> {
        let t = text_now(app, x.id);
        let (done, total, lines) = checklist::parse(&t);
        let at = cursor(app, x.id);
        let focus = app.lanes.focus == Lane::Details;
        let muted =
            |s: String| -> Node<Root> { text(s).class("text-muted truncate shrink-0").into() };
        let mut v: Vec<Node<Root>> = vec![
            text(x.title.clone())
                .class("text-accent truncate shrink-0")
                .into(),
            muted(if total > 0 {
                format!("note · {done} of {total} done")
            } else {
                "note".into()
            }),
            text(String::new()).class("h-1 shrink-0").into(),
        ];
        // A window of lines around the cursor; the rest is counted.
        let win = usize::from(app.rows.saturating_sub(12)).max(5);
        let from = at
            .saturating_sub(win / 2)
            .min(lines.len().saturating_sub(win));
        let to = (from + win).min(lines.len());
        if from > 0 {
            v.push(muted(format!("… {from} more above")));
        }
        for (i, l) in lines.iter().enumerate().take(to).skip(from) {
            let mark = if focus && i == at { "›" } else { " " };
            let class = match l.item {
                Some(true) => "text-muted wrap shrink-0",
                _ if focus && i == at => "text-accent wrap shrink-0",
                _ => "wrap shrink-0",
            };
            v.push(text(format!("{mark} {}", l.text)).class(class).into());
        }
        if to < lines.len() {
            v.push(muted(format!("… {} more below", lines.len() - to)));
        }
        v.push(text(String::new()).class("h-1 shrink-0").into());
        v.push(muted(hints::fit(
            &[hints::NOTE_DETAILS],
            usize::from(app.cols.saturating_sub(4)).max(20),
        )));
        Some(v)
    }

    /// `o` opens the first `https://` address of the cursor line (Details focused; else the
    /// first of the note). Enter and `o` in the Activities lane only show the note, so a
    /// link is never opened by a stray Enter.
    fn target(&self, app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        if app.lanes.focus != Lane::Details {
            return Ok(Target::Nothing(
                "A note shows in Details: press o there on a line with a link",
            ));
        }
        let t = text_now(app, x.id);
        let lines: Vec<&str> = t.split('\n').collect();
        let line = lines.get(cursor(app, x.id)).copied().unwrap_or("");
        let url = checklist::first_url(line).or_else(|| checklist::first_url(&t));
        match url.and_then(neil_ui::model::WebLink::new) {
            Some(l) => Ok(Target::Link(neil_ui::BrowserLink::Web(l))),
            None => Ok(Target::Nothing("No https address on this line")),
        }
    }

    fn key(&self, _app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        plain(k).then_some(())?;
        (k.code == KeyCode::Char('e')).then(|| wrap(Msg::Edit(x.id)))
    }

    fn details_key(&self, _app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        plain(k).then_some(())?;
        let m = match k.code {
            KeyCode::Up | KeyCode::Char('k') => Msg::Move(x.id, -1),
            KeyCode::Down | KeyCode::Char('j') => Msg::Move(x.id, 1),
            KeyCode::PageUp => Msg::Move(x.id, -8),
            KeyCode::PageDown => Msg::Move(x.id, 8),
            KeyCode::Home | KeyCode::Char('g') => Msg::Move(x.id, i32::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => Msg::Move(x.id, i32::MAX / 2),
            KeyCode::Char(' ') => Msg::Tick(x.id),
            KeyCode::Char('e') => Msg::Edit(x.id),
            _ => return None,
        };
        Some(wrap(m))
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        hints::NOTE_DETAILS
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'n',
            label: "Write a note",
            mark: ("✎", Role::Accent),
            flow: Flow::Open(|app, p, fx| update(app, Msg::New(p), fx)),
        }]
    }
}

/// No Ctrl or Alt chord (those belong to the shell).
fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_round_trips_and_is_capped() {
        let v = spec_of("a\nb").unwrap();
        assert_eq!(text_of(&v.to_string()), "a\nb");
        assert_eq!(text_of("not json"), "");
        assert_eq!(text_of("{}"), "");
        assert!(spec_of(&"x ".repeat(2100)).is_err());
        assert!(spec_of(&"x".repeat(MAX_SPEC - 12)).is_ok());
        // Escapes count: 3000 quotes serialize to 6000 bytes.
        assert!(spec_of(&"\"".repeat(3000)).is_err());
    }

    #[test]
    fn a_note_never_stores_a_secret() {
        assert!(spec_of("token: ghp_abcdefghijklmnopqrstuvwxyz0123456789").is_err());
        assert!(spec_of("clone https://user:pw@acme.example/widgets.git").is_err());
    }

    #[test]
    fn cells_are_two_columns_at_least() {
        let s = |v: Vec<Cell>| v.iter().map(|c| c.0).collect::<String>();
        assert_eq!(s(cells(2, 5)), " 2/5");
        assert_eq!(s(cells(5, 5)), " ✓");
        assert!(cells(0, 0).is_empty());
        assert_eq!(s(cells(0, 120)), " 0/99");
    }

    #[test]
    fn keys_are_unique() {
        assert_ne!(new_key(), new_key());
    }
}
