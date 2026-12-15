//! Attach (4.7): stage files for a session's next message. The GUI opens a file picker; a
//! terminal has none, so this is a path line (type it, or paste / drop files onto the
//! terminal) and the list of what is staged. Copies go to `<data_dir>/attachments/<session>/`
//! owner-only (never a checkout), off the loop (H3). The rules (names, limits, the prompt
//! text) are `neil_ui::attach`; [`take_for_send`] hands the prompt text to the terminal pane.

use super::slack::kit::{self, In, Ln};
use crate::rt::Fx;
use crate::ui::{Node, Role};
use crate::views::dialogs::Msg as DlgMsg;
use crate::{App, Msg as RootMsg};
use neil_core::SessionId;
use neil_ui::attach::{self as at, Staged, Tray};
use neil_ui::keymap::KeyChord;
use neil_ui::lineedit::{LineEdit, Outcome};
use neil_ui::view::Hint;
use ratatui::crossterm::event::KeyEvent;
use std::path::{Path, PathBuf};

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {
    pub tray: Tray,
    /// The session the files are for (`Msg::Target`; else one made at the first open).
    pub id: Option<SessionId>,
    /// What the target is called on screen.
    pub label: String,
    pub input: LineEdit,
    /// The list has the keys (else the path line).
    pub list_focus: bool,
    pub sel: usize,
    pub note: Option<String>,
    /// Where copies go: the app's data dir (`None`: nothing can be attached).
    pub data: Option<PathBuf>,
    /// A copy is running.
    pub busy: bool,
}

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    /// The next `Open` is for this session (its title is the label).
    Target(SessionId, String),
    /// A copy finished: what was staged and one line per file left out.
    Staged(Vec<Staged>, Vec<String>),
    /// A staged copy was deleted.
    Removed,
    /// The clipboard image was copied in (or why not).
    Clip(Result<Staged, String>),
}

fn msg(m: Msg) -> RootMsg {
    RootMsg::Dialog(DlgMsg::Attach(m))
}

/// `Msg::Open(Kind::Attach)`.
pub fn open(app: &mut App, _fx: &mut Fx) {
    let label = app
        .fleet
        .rows
        .get(app.selected)
        .map(|r| {
            r.title
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect()
        })
        .unwrap_or_default();
    let data = app.jobs.as_ref().map(|j| j.handle().prefs_dir.clone());
    let s = &mut app.dialogs.attach;
    if let Some(d) = data {
        s.data = d;
    }
    s.id.get_or_insert_with(SessionId::new);
    if s.label.is_empty() {
        s.label = label;
    }
    s.input = LineEdit::new(false);
    s.list_focus = false;
    s.note = s
        .data
        .is_none()
        .then(|| "Nothing can be attached: Neil has no data folder to keep attachments in".into());
}

/// The text pasted into the terminal prompt before the user's Enter; takes what is staged
/// for `id` (the copies stay on disk for the CLI to read). Empty when nothing is staged.
pub fn take_for_send(app: &mut App, id: &SessionId) -> String {
    let oc = is_opencode(app, id);
    at::prompt_text_for(&app.dialogs.attach.tray.take(id), oc)
}

/// Whether `id` runs opencode (the activity of that session is in the snapshot's list).
pub fn is_opencode(app: &App, id: &SessionId) -> bool {
    let s = &app.home.snap;
    (s.acts.iter()).any(|a| a.key == id.as_str() && s.opencode.contains(&a.id))
}

/// Files staged for `id` (the Details line and the row chip count).
pub fn staged_count(app: &App, id: &SessionId) -> usize {
    app.dialogs.attach.tray.staged_for(id).len()
}

/// The Activities lane's `@` (a path field) or `Ctrl+V` (the clipboard image) for `id`, a
/// running local session titled `label`. The copy runs off the loop.
pub fn from_lane(app: &mut App, id: SessionId, label: String, clip: bool, fx: &mut Fx) {
    {
        let s = &mut app.dialogs.attach;
        s.id = Some(id);
        s.label = label.chars().filter(|c| !c.is_control()).take(80).collect();
    }
    if clip {
        if let Some(d) = app.jobs.as_ref().map(|j| j.handle().prefs_dir.clone()) {
            app.dialogs.attach.data = d;
        }
        clip_image(app, fx);
    } else {
        super::update(app, DlgMsg::Open(super::Kind::Attach), fx);
    }
}

/// Copies the clipboard's image into the session's folder (a job: the helper may block).
fn clip_image(app: &mut App, fx: &mut Fx) {
    let first = staged_len(app);
    let s = &mut app.dialogs.attach;
    let Some(data) = s.data.clone() else {
        return toast(
            app,
            true,
            "Nothing attached: Neil has no data folder to keep attachments in",
        );
    };
    if s.busy {
        return;
    }
    if first >= at::MAX_STAGED {
        return toast(app, true, "At most 10 files per message are staged");
    }
    s.busy = true;
    let id = s.id.get_or_insert_with(SessionId::new).clone();
    kit::run(
        app,
        fx,
        move || clip_copy(&data, &id, first),
        |r| msg(Msg::Clip(r)),
    );
}

const NO_IMAGE: &str = "The clipboard has no image, or no clipboard helper is installed \
(wl-clipboard, xclip). Press @ to type a file path instead";

/// Writes the clipboard's PNG owner-only into the session folder (blocking).
fn clip_copy(data: &Path, id: &SessionId, first: usize) -> Result<Staged, String> {
    let png = match neil_ui::clip::paste_image(at::MAX_FILE_BYTES) {
        Ok(Some(b)) => b,
        Ok(None) => return Err(NO_IMAGE.into()),
        Err(e) => return Err(e),
    };
    let dir = at::session_dir(data, id);
    private_dirs(&dir).map_err(|_| "the attachment folder could not be created".to_string())?;
    let dest = dir.join(at::safe_name("clipboard.png", first + 1));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(&mut o.open(&dest).map_err(|e| e.kind().to_string())?, &png)
        .map_err(|e| e.kind().to_string())?;
    Ok(Staged {
        bytes: png.len() as u64,
        path: dest,
        name: "clipboard.png".into(),
        image: true,
        thumb: None,
    })
}

fn toast(app: &mut App, warn: bool, t: &str) {
    let k = if warn {
        crate::ui::Kind::Warning
    } else {
        crate::ui::Kind::Success
    };
    crate::views::toasts::toast(app, k, t);
}

/// A pasted or dropped path, as the terminal wrote it: quotes, `\ ` escapes, `file://`, `~/`.
pub fn parse_paths(text: &str) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let quoted: Vec<&str> = if line.starts_with(['\'', '"']) {
            line.split(['\'', '"'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            vec![line]
        };
        for q in quoted {
            let q = q.strip_prefix("file://").unwrap_or(q);
            let mut s = String::new();
            let mut it = q.chars();
            while let Some(c) = it.next() {
                match c {
                    '\\' => s.extend(it.next()),
                    c => s.push(c),
                }
            }
            let p = match (s.strip_prefix("~/"), &home) {
                (Some(rest), Some(h)) => h.join(rest),
                _ => PathBuf::from(s),
            };
            out.push(p);
        }
    }
    out
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Target(id, label) => {
            let s = &mut app.dialogs.attach;
            s.id = Some(id);
            s.label = label;
        }
        Msg::Staged(ok, skipped) => {
            let s = &mut app.dialogs.attach;
            s.busy = false;
            let id = s.id.get_or_insert_with(SessionId::new).clone();
            let n = ok.len();
            for f in ok {
                s.tray.stage(&id, f);
            }
            s.note = Some(match (n, skipped.first()) {
                (_, Some(why)) => format!("Not attached: {why}"),
                (0, None) => return,
                (n, None) => format!(
                    "Attached {n} {}: sent with your next Enter in the terminal",
                    if n == 1 { "file" } else { "files" }
                ),
            });
        }
        Msg::Removed => {}
        Msg::Clip(r) => {
            app.dialogs.attach.busy = false;
            match r {
                Ok(f) => {
                    let s = &mut app.dialogs.attach;
                    let id = s.id.get_or_insert_with(SessionId::new).clone();
                    s.tray.stage(&id, f);
                    let oc = is_opencode(app, &id);
                    let n = staged_count(app, &id);
                    toast(
                        app,
                        false,
                        &format!(
                            "Attached the clipboard image ({n} staged): sent with your next Enter{}",
                            if oc { " as an @ mention" } else { "" }
                        ),
                    );
                }
                Err(e) => toast(app, true, &e),
            }
        }
        Msg::Paste(t) => {
            if t.contains('\n') {
                stage(app, fx, parse_paths(&t));
            } else {
                app.dialogs.attach.input.insert_text(&t);
            }
        }
        Msg::Key(k) => match kit::input(&k, true) {
            Some(In::Chord(c)) => key(app, fx, &c, None),
            Some(In::Text(t)) => key(app, fx, &KeyChord::plain(&t), Some(t)),
            None => {}
        },
    }
}

fn staged_len(app: &App) -> usize {
    let s = &app.dialogs.attach;
    s.id.as_ref().map_or(0, |i| s.tray.staged_for(i).len())
}

fn key(app: &mut App, fx: &mut Fx, c: &KeyChord, typed: Option<String>) {
    let plain = !c.ctrl && !c.alt;
    if c.key == "esc" && plain {
        return kit::close(app);
    }
    let n = staged_len(app);
    if c.key == "tab" && plain {
        let s = &mut app.dialogs.attach;
        s.list_focus = !s.list_focus && n > 0;
        s.sel = s.sel.min(n.saturating_sub(1));
        return;
    }
    if app.dialogs.attach.list_focus {
        let s = &mut app.dialogs.attach;
        match c.key.as_str() {
            "j" | "down" if plain => s.sel = (s.sel + 1).min(n.saturating_sub(1)),
            "k" | "up" if plain => s.sel = s.sel.saturating_sub(1),
            "x" | "delete" | "backspace" if plain => unstage(app, fx),
            "enter" if plain => s.list_focus = false,
            _ => {}
        }
        return;
    }
    let s = &mut app.dialogs.attach;
    if let Some(t) = typed.filter(|t| plain && !t.is_empty()) {
        s.input.insert_text(&t);
        s.note = None;
        return;
    }
    match s.input.handle(c) {
        Outcome::Commit if s.input.as_str().trim().is_empty() => kit::close(app),
        Outcome::Commit => {
            let paths = parse_paths(s.input.as_str());
            s.input.clear();
            stage(app, fx, paths);
        }
        Outcome::Edited => s.note = None,
        _ => {}
    }
}

fn unstage(app: &mut App, fx: &mut Fx) {
    let s = &mut app.dialogs.attach;
    let Some(id) = s.id.clone() else { return };
    let Some(f) = s.tray.unstage(&id, s.sel) else {
        return;
    };
    s.sel = s.sel.min(s.tray.staged_for(&id).len().saturating_sub(1));
    s.list_focus &= !s.tray.staged_for(&id).is_empty();
    kit::run(
        app,
        fx,
        move || {
            let _ = std::fs::remove_file(&f.path);
        },
        |()| msg(Msg::Removed),
    );
}

fn stage(app: &mut App, fx: &mut Fx, paths: Vec<PathBuf>) {
    let first = staged_len(app);
    let s = &mut app.dialogs.attach;
    let Some(data) = s.data.clone() else {
        s.note = Some("Nothing attached: Neil has no data folder to keep attachments in".into());
        return;
    };
    if paths.is_empty() || s.busy {
        return;
    }
    s.busy = true;
    s.note = Some("Copying…".into());
    let id = s.id.get_or_insert_with(SessionId::new).clone();
    kit::run(
        app,
        fx,
        move || copy_in(&data, &id, first, paths),
        |(ok, skipped)| msg(Msg::Staged(ok, skipped)),
    );
}

/// Creates `dir` owner-only (0700 on unix; a looser one is tightened).
fn private_dirs(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Copies `src` to `dst`, owner-only (0600 on unix, whatever the source's mode).
fn copy_private(src: &Path, dst: &Path) -> std::io::Result<u64> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut to = o.open(dst)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        to.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    std::io::copy(&mut std::fs::File::open(src)?, &mut to)
}

/// Copies the files into the session's folder (blocking). Returns what was staged and one
/// line per file left out (not a file, too big, over the limit, unreadable).
pub fn copy_in(
    data: &Path,
    id: &SessionId,
    first: usize,
    paths: Vec<PathBuf>,
) -> (Vec<Staged>, Vec<String>) {
    let dir = at::session_dir(data, id);
    let (mut ok, mut skipped) = (vec![], vec![]);
    if private_dirs(&dir).is_err() {
        return (
            ok,
            vec!["the attachment folder could not be created".into()],
        );
    }
    for p in paths {
        let name = p
            .file_name()
            .map_or_else(|| "file".into(), |s| s.to_string_lossy().into_owned());
        let n = first + ok.len();
        if n >= at::MAX_STAGED {
            skipped.push(format!(
                "{name}: at most {} files per message",
                at::MAX_STAGED
            ));
            continue;
        }
        let job = match std::fs::metadata(&p) {
            Ok(m) if !m.is_file() => Err("not a file".to_string()),
            Ok(m) if m.len() > at::MAX_FILE_BYTES => Err(format!(
                "larger than {}",
                at::size_label(at::MAX_FILE_BYTES)
            )),
            Ok(_) => Ok(()),
            Err(_) => Err("cannot be read".to_string()),
        };
        let dest = dir.join(at::safe_name(&name, n + 1));
        match job.and_then(|()| copy_private(&p, &dest).map_err(|e| e.kind().to_string())) {
            Ok(bytes) => ok.push(Staged {
                image: at::is_image(&dest),
                path: dest,
                name,
                bytes,
                thumb: None,
            }),
            Err(e) => skipped.push(format!("{name}: {e}")),
        }
    }
    (ok, skipped)
}

/// A click on the path line (item 0) or on staged file `i - 1`: that part gets the keys.
pub fn click(app: &mut App, i: usize) {
    let n = staged_len(app);
    let s = &mut app.dialogs.attach;
    s.list_focus = i > 0 && n > 0;
    if s.list_focus {
        s.sel = (i - 1).min(n - 1);
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let w = kit::inner_w(app);
    let s = &app.dialogs.attach;
    let staged = s.id.as_ref().map_or(&[][..], |i| s.tray.staged_for(i));
    let target = if s.label.is_empty() {
        "the selected session"
    } else {
        &s.label
    };
    let mut lines = vec![
        Ln::muted(kit::clip(&format!("For: {target}"), w)),
        Ln::blank(),
        Ln::new(
            "Path (type it, or paste / drop files onto the terminal)",
            if s.list_focus {
                Role::Muted
            } else {
                Role::Accent
            },
        )
        .bold()
        .hit(0),
    ];
    let at_input = lines.len();
    let text = kit::clip(s.input.as_str(), w.saturating_sub(2));
    let mut l = Ln::plain(format!("> {text}")).hit(0);
    if !s.list_focus {
        l.caret = Some(
            2 + kit::width(&kit::clip(
                &s.input.text[..s.input.cursor],
                w.saturating_sub(2),
            )),
        );
    }
    lines.push(l);
    lines.push(Ln::blank());
    lines.push(
        Ln::new(
            format!(
                "Staged for the next message ({}/{})",
                staged.len(),
                at::MAX_STAGED
            ),
            if s.list_focus {
                Role::Accent
            } else {
                Role::Muted
            },
        )
        .bold(),
    );
    let mut focus = (at_input, at_input);
    if staged.is_empty() {
        lines.push(Ln::muted("  nothing yet"));
    }
    for (i, f) in staged.iter().enumerate() {
        let at = lines.len();
        let kind = if f.image { "image" } else { "file" };
        let row = format!(
            "  {} {}  {kind}  {}",
            if i == s.sel && s.list_focus { ">" } else { " " },
            f.name,
            at::size_label(f.bytes)
        );
        lines.push(
            Ln::plain(kit::clip(&row, w))
                .sel(s.list_focus && i == s.sel)
                .hit(i + 1),
        );
        if s.list_focus && i == s.sel {
            focus = (at, at);
        }
    }
    if !staged.is_empty() {
        lines.push(Ln::blank());
        lines.push(Ln::muted("The terminal gets:"));
        let prompt = at::prompt_text(staged);
        lines.extend(kit::wrap(prompt.trim(), w).into_iter().map(Ln::muted));
    }
    if let Some(n) = &s.note {
        lines.push(Ln::blank());
        lines.extend(kit::wrap(n, w).into_iter().map(|t| Ln::new(t, Role::Info)));
    }
    let h = |k: &str, l: &str| Hint {
        keys: k.into(),
        label: l.into(),
    };
    let hints = if s.list_focus {
        vec![
            h("j/k", "move"),
            h("x", "remove"),
            h("Tab", "path"),
            h("Esc", "close"),
        ]
    } else {
        vec![
            h("Enter", "attach"),
            h("Tab", "staged"),
            h("Enter on empty", "done"),
            h("Esc", "close"),
        ]
    };
    kit::frame(app, "Attach files", lines, focus, &hints, |k| {
        msg(Msg::Key(k))
    })
}
