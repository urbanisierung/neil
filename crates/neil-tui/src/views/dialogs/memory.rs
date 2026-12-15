//! Memory: the repository's `CLAUDE.md` and Claude's memory files for the selected session.
//! Phase 4 (4.6). Viewing is read-only (file text goes through the redactor); `e` edits
//! `CLAUDE.md` by handing the terminal to `$VISUAL` / `$EDITOR` (`rt::suspend::external`) and
//! taking it back. The editor is a field of the state so a test can fake it.

use super::{frame, line, room};
use crate::app::App;
use crate::rt::Fx;
use crate::ui::{Kind, Node};
use crate::views::toasts;
use crate::{Msg as RootMsg, views::dialogs};
use neil_ui::views::diary::memory::{self as mem, MemEvent, MemoryUi};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::Path;
use std::rc::Rc;

/// Opens a file in the user's editor and waits; the terminal is theirs meanwhile.
#[derive(Clone)]
pub struct Editor(pub Rc<EditFn>);

/// Opens `path` in an editor; `Err` is the reason it did not.
pub type EditFn = dyn Fn(&Path) -> Result<(), String>;

impl Default for Editor {
    fn default() -> Self {
        Self(Rc::new(run_editor))
    }
}

/// `$VISUAL`, else `$EDITOR`, else `vi` (a command with arguments is fine: `code -w`).
pub fn editor_command() -> String {
    ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "vi".into())
}

fn run_editor(p: &Path) -> Result<(), String> {
    let cmd = editor_command();
    let mut it = cmd.split_whitespace();
    let prog = it.next().unwrap_or("vi");
    let st =
        crate::rt::suspend::external(|| std::process::Command::new(prog).args(it).arg(p).status())
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("{prog}: {e}"))?;
    st.success()
        .then_some(())
        .ok_or(format!("{prog} exited with {st}"))
}

#[derive(Default)]
pub struct State {
    pub ui: Option<MemoryUi>,
    pub editor: Editor,
    /// The session the opening command named (`Cmd::OpenMemory`); taken by the next open.
    pub session: Option<neil_core::SessionId>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The folders were read (off the loop).
    Loaded(Box<MemoryUi>),
    Key(neil_ui::KeyChord),
    /// A file's redacted text, read off the loop.
    Viewed(String, String),
    /// `e`: edit `CLAUDE.md` in the user's editor.
    Edit,
    Close,
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(dialogs::Msg::Memory(m))
}

/// The memory of the selected session: its repo's `CLAUDE.md` and its Claude memory folder.
pub fn opened(app: &mut App, k: dialogs::Kind) {
    if k != dialogs::Kind::Memory {
        return;
    }
    app.dialogs.memory.ui = None;
    // By id, never by title (two sessions can share one): the command's, else the Stage's.
    let id = (app.dialogs.memory.session.take())
        .or_else(|| neil_ui::stage::session_in_focus(&app.host.st));
    let Some(j) = app.jobs.as_ref() else { return };
    let h = j.handle().clone();
    app.spawn(move |out| {
        let views = (h.views)();
        let Some(v) = pick_view(&views, id.as_ref()) else {
            return;
        };
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let dir = v.work_dir.as_deref().map(Path::new);
        let mem_dir = v.work_dir.as_deref().and_then(|d| {
            neil_core::diary::memory::profile_config_dir(&h.cfg, &v.profile, home.as_deref())
                .map(|c| neil_core::diary::memory::memory_dir(&c, d))
        });
        out(msg(Msg::Loaded(Box::new(MemoryUi::new(
            &v.title,
            dir,
            mem_dir.as_deref(),
        )))));
    });
}

/// The session whose memory is shown: the one with `id`, else the first with a folder.
pub fn pick_view<'a>(
    views: &'a [neil_board::SessionView],
    id: Option<&neil_core::SessionId>,
) -> Option<&'a neil_board::SessionView> {
    views
        .iter()
        .find(|v| id.is_some_and(|i| &v.facts.id == i))
        .or_else(|| views.iter().find(|v| v.work_dir.is_some()))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let s = &mut app.dialogs.memory;
    match m {
        Msg::Loaded(u) => s.ui = Some(*u),
        Msg::Viewed(name, text) => {
            if let Some(u) = s.ui.as_mut() {
                u.viewing = Some((name, text));
                u.scroll = 0;
            }
        }
        Msg::Close => app.dialogs.open = None,
        Msg::Key(c) => {
            let Some(u) = s.ui.as_mut() else { return };
            // `Esc` in a file goes back to the list; `Esc` in the list closes.
            match u.key(&c) {
                MemEvent::Close => app.dialogs.open = None,
                MemEvent::None => {}
                MemEvent::OpenClaudeMd(p) => view_file(app, "CLAUDE.md".into(), p, fx),
                MemEvent::View(f) => view_file(app, f.name, f.path, fx),
            }
        }
        Msg::Edit => {
            let Some(p) = s.ui.as_ref().and_then(|u| u.claude_md.clone()) else {
                return toasts::toast(app, Kind::Warning, "No CLAUDE.md here");
            };
            // The loop waits while the editor owns the terminal; nothing is drawn.
            match (s.editor.0)(&p) {
                Ok(()) => toasts::toast(app, Kind::Success, "Back from the editor"),
                Err(e) => toasts::toast(app, Kind::Warning, &format!("Not edited: {e}")),
            }
            if app
                .dialogs
                .memory
                .ui
                .as_ref()
                .is_some_and(|u| u.viewing.as_ref().is_some_and(|v| v.0 == "CLAUDE.md"))
            {
                view_file(app, "CLAUDE.md".into(), p, fx);
            }
        }
    }
}

/// Reads a file off the loop (capped, redacted) and shows it.
fn view_file(app: &mut App, name: String, path: std::path::PathBuf, fx: &mut Fx) {
    for m in app.spawn(move |out| out(msg(Msg::Viewed(name, mem::text_of(&path))))) {
        crate::views::update(app, m, fx);
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let u = app.dialogs.memory.ui.as_ref();
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    if k.code == KeyCode::Char('e') {
        return Some(msg(Msg::Edit));
    }
    if k.code == KeyCode::Esc && u.is_none() {
        return Some(msg(Msg::Close));
    }
    Some(msg(Msg::Key(dialogs::chord(k)?)))
}

pub fn view(app: &App) -> Node<RootMsg> {
    let hints = "j/k move · Enter view · e edit CLAUDE.md in $EDITOR · Esc back";
    let Some(u) = app.dialogs.memory.ui.as_ref() else {
        let t = vec![
            line(
                "text-muted",
                "Read-only. Nothing here is written or sent to a session.",
            ),
            line(
                "text-muted",
                "No session with a folder is selected (or still reading).",
            ),
        ];
        return frame(app, "Memory", t, "Esc close");
    };
    let mut rows = vec![line(
        "text-muted",
        "Read-only (edit: CLAUDE.md only). Nothing is sent to a session.",
    )];
    if let Some((name, text)) = &u.viewing {
        rows.push(line("text-accent", name.clone()));
        let n = room(app).saturating_sub(2);
        rows.extend(text.lines().skip(u.scroll).take(n).map(|l| line("", l)));
    } else {
        for (t, d, cur) in u.lines() {
            rows.push(line(
                if cur { "text-accent" } else { "" },
                format!("{} {t:<28} {d}", if cur { ">" } else { " " }),
            ));
        }
    }
    frame(app, &format!("Memory: {}", u.repo), rows, hints)
}
