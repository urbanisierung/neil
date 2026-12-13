//! The review view (`R`, S3, `docs/REVIEW.md`): what a local session changed in its folder
//! against the merge base, file by file, in the Details lane. Notes on hunks go back to the
//! session as one prompt (`Ctrl+S`). No key writes to the repository.
//!
//! Reads run on jobs ([`Job`], [`run`]): `git merge-base`, `git diff --numstat`, `git diff`
//! of one file, `git status` (read-only shapes, `neil_orchestrator::review`). "Seen" is
//! kept in memory only: a file is seen once its diff was shown, until its counts change.
//! The `Δn` row glyph counts the changed files not seen; it is read with the branch refs
//! (on a reload, at most every [`super::REFS_TTL`] seconds), never polled on its own.
use super::rows::{ARow, ASel};
use crate::rt::Fx;
use crate::ui::{Kind, Node, col, row, text};
use crate::views::status::Badge;
use crate::views::toasts::toast;
use crate::{App, Msg as Root};
use neil_core::SessionId;
use neil_core::project::{ActivityId, ActivityKind};
use neil_orchestrator::review::{self as rv, FileStat, ReviewSet};
use neil_runner::{ProcessExec, PtyGuard, Redactor, Runner, RunnerPolicy, SafeDir};
use neil_ui::stage::keys::lanes as hints;
use neil_ui::stage::review_pane::{self as pane, Loaded, Review};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Most bytes `y` copies (OSC 52 carries it to the terminal's clipboard).
pub const MAX_COPY: usize = 256 * 1024;

/// What a file looked like when seen: `(+, −, binary)`.
pub type Mark = (u64, u64, bool);

/// The review in Details.
#[derive(Clone, Debug)]
pub struct State {
    pub session: SessionId,
    pub activity: ActivityId,
    /// The session's folder (local-only information: never sent anywhere).
    pub dir: String,
    pub r: Review,
    /// Paths whose diff read is under way.
    pub asked: std::collections::BTreeSet<String>,
}

/// What the lanes remember of reviews, in memory only.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    /// The last read changed files of each local session.
    pub stats: BTreeMap<SessionId, Vec<FileStat>>,
    /// Per session: path → how it looked when the user saw its diff.
    pub seen: BTreeMap<SessionId, BTreeMap<String, Mark>>,
    /// When the stats were read (`Snapshot::now`); a read is under way.
    pub at: Option<i64>,
    pub busy: bool,
    /// Jobs waiting for a runner: only without `Jobs` (the test driver runs them).
    pub pending: Vec<Job>,
}

impl Memory {
    /// Changed files of `id` not seen since they last changed.
    pub fn unseen(&self, id: &SessionId) -> usize {
        let empty = BTreeMap::new();
        let seen = self.seen.get(id).unwrap_or(&empty);
        self.stats.get(id).map_or(0, |f| rv::unseen(f, seen))
    }
}

/// A read or a send, off the loop.
#[derive(Clone, Debug)]
pub enum Job {
    /// The base and changed files of a session's folder.
    Load { session: SessionId, dir: String },
    /// The diff of one file.
    File {
        session: SessionId,
        dir: String,
        base: String,
        file: FileStat,
    },
    /// The changed files of several sessions (the `Δn` glyph).
    Stats(Vec<(SessionId, String)>),
    /// The note prompt to the session (through the orchestrator's send path).
    Send {
        guard: PtyGuard,
        line: String,
        notes: usize,
    },
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open,
    Close,
    Loaded(SessionId, Result<ReviewSet, String>),
    File(SessionId, String, Result<Loaded, String>),
    Stats(SessionId, Result<Vec<FileStat>, String>),
    StatsDone(i64),
    Move(i32),
    Hunk(i32),
    Mark,
    Note,
    Type(Option<char>),
    Paste(String),
    SaveNote,
    CancelNote,
    Send,
    /// The send ended: how many notes went, or why not.
    Sent(Result<usize, String>),
    Copy,
    /// `o`: the folder (over the caps): its path is copied.
    Folder,
    Reload,
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(super::Msg::Review(m))
}

/// A note is being typed.
pub fn typing(app: &App) -> bool {
    app.lanes
        .review
        .as_ref()
        .is_some_and(|s| s.r.field.is_some())
}

fn runner() -> Runner<ProcessExec> {
    Runner::new(
        ProcessExec::from_env(std::env::vars()),
        RunnerPolicy::read_only(),
        Redactor::default(),
    )
}

fn safe(dir: &str) -> Result<SafeDir, String> {
    let d = PathBuf::from(dir);
    SafeDir::new(&d, std::slice::from_ref(&d)).map_err(|_| "the session's folder is gone".into())
}

fn block<T>(f: impl std::future::Future<Output = T>) -> Result<T, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    Ok(rt.block_on(f))
}

/// Runs one read. BLOCKS (git children): a job thread only. A send is not run here (it
/// needs the orchestrator): see [`start`].
pub fn run(job: Job, send: &dyn Fn(Msg)) {
    let r = runner();
    match job {
        Job::Load { session, dir } => {
            let res = safe(&dir).and_then(|d| block(rv::load(&r, &d)).and_then(|x| x));
            send(Msg::Loaded(session, res));
        }
        Job::File {
            session,
            dir,
            base,
            file,
        } => {
            let res = safe(&dir)
                .and_then(|d| block(rv::load_file(&r, &d, &base, &file)).and_then(|x| x))
                .map(Loaded::new);
            send(Msg::File(session, file.path, res));
        }
        Job::Stats(list) => {
            for (s, dir) in list {
                let res = safe(&dir).and_then(|d| block(rv::load(&r, &d)).and_then(|x| x));
                send(Msg::Stats(s, res.map(|x| x.files)));
            }
        }
        Job::Send { .. } => send(Msg::Sent(Err("no session runner here".into()))),
    }
}

/// Starts `job`: on a job thread, or kept in `pending` for the test driver.
fn start(app: &mut App, job: Job) {
    let Some(j) = app.jobs.as_ref() else {
        app.lanes.reviews.pending.push(job);
        return;
    };
    if let Job::Send { guard, line, notes } = job {
        let h = j.handle().clone();
        j.run(move |send| {
            let r =
                h.rt.block_on(h.orch.send_line(guard, &line, neil_board::Surface::Local));
            send(wrap(Msg::Sent(r.map(|_| notes).map_err(|e| e.to_string()))));
        });
        return;
    }
    j.run(move |send| run(job, &|m| send(wrap(m))));
}

/// The folder of a local session, when this Neil knows it.
fn dir_of(app: &App, id: &SessionId) -> Option<String> {
    let v = crate::views::stage::drive::view_of(app, id)?;
    (v.location == neil_core::Location::Local)
        .then(|| v.checkout_dir().map(str::to_string))
        .flatten()
}

/// Reads, off the loop, the changed files of the local sessions with a known folder (the
/// `Δn` glyph). Called with the branch refs (`super::want_refs`): on a reload, at most
/// every [`super::REFS_TTL`] seconds.
pub fn want(app: &mut App) {
    let now = app.home.snap.now;
    let m = &app.lanes.reviews;
    if m.busy || m.at.is_some_and(|t| now - t < super::REFS_TTL) {
        return;
    }
    let list: Vec<(SessionId, String)> = (app.home.snap.acts.iter())
        .filter(|a| a.kind == ActivityKind::Local)
        .filter_map(|a| a.key.parse::<SessionId>().ok())
        .filter_map(|id| dir_of(app, &id).map(|d| (id, d)))
        .collect();
    if list.is_empty() || app.jobs.is_none() {
        return;
    }
    app.lanes.reviews.busy = true;
    app.lanes.reviews.at = Some(now);
    if let Some(j) = app.jobs.as_ref() {
        j.run(move |send| {
            run(Job::Stats(list), &|m| send(wrap(m)));
            send(wrap(Msg::StatsDone(now)));
        });
    }
}

/// `R` on the selected activity: a local session's review, a cloud session's PR diff.
fn open(app: &mut App, fx: &mut Fx) {
    let x = match super::selected(app) {
        Some(ASel::Act(a)) => app.home.snap.acts.iter().find(|x| x.id == a).cloned(),
        _ => None,
    };
    let Some(x) = x else {
        app.lanes.status = "Select a session to review its changes".into();
        return;
    };
    if x.kind == ActivityKind::Cloud {
        return open_cloud(app, x.id);
    }
    if x.kind != ActivityKind::Local {
        app.lanes.status = "Review works on a session: local changes, or a cloud PR".into();
        return;
    }
    let Ok(id) = x.key.parse::<SessionId>() else {
        return;
    };
    let Some(dir) = dir_of(app, &id) else {
        toast(
            app,
            Kind::Warning,
            "The session's folder is not known here: start or resume it, then press R",
        );
        return;
    };
    app.lanes.review = Some(State {
        session: id.clone(),
        activity: x.id,
        dir: dir.clone(),
        r: Review::new(x.title.clone()),
        asked: Default::default(),
    });
    start(app, Job::Load { session: id, dir });
    app.lanes.focus = super::Lane::Details;
    fx.focus = Some(super::ID_D.into());
}

/// A cloud session: the diff pane of its pull request, or why there is none.
fn open_cloud(app: &mut App, a: ActivityId) {
    let pr = (app.lanes.refs.get(&a).into_iter())
        .flat_map(|r| r.rows.iter())
        .flat_map(|b| {
            b.prs
                .iter()
                .map(move |p| (b.repo.clone(), p.pr.number, p.state.clone()))
        })
        .min_by_key(|(_, _, st)| u8::from(st != "open" && st != "draft"));
    match pr {
        Some((Some(repo), n, _)) => {
            neil_ui::stage::review_pane::open_pr_diff(&mut app.host.st, &format!("{repo}#{n}"));
            app.host.remake();
        }
        Some((None, ..)) => toast(
            app,
            Kind::Warning,
            "The session's PR has no known repository: o opens the session on claude.ai",
        ),
        None => toast(
            app,
            Kind::Info,
            "No pull request for this cloud session yet: its changes show on claude.ai (o)",
        ),
    }
}

/// Asks for the selected file's diff when it is not read yet; marks it seen when it is.
fn follow(app: &mut App) {
    let Some(s) = app.lanes.review.as_ref() else {
        return;
    };
    let (Some(f), Some(set)) = (s.r.current().cloned(), s.r.set.as_ref()) else {
        return;
    };
    if s.r.diffs.contains_key(&f.path) {
        let id = s.session.clone();
        (app.lanes.reviews.seen.entry(id).or_default()).insert(f.path.clone(), f.mark());
        return;
    }
    if s.asked.contains(&f.path) {
        return;
    }
    let job = Job::File {
        session: s.session.clone(),
        dir: s.dir.clone(),
        base: set.base.clone(),
        file: f.clone(),
    };
    if let Some(s) = app.lanes.review.as_mut() {
        s.asked.insert(f.path);
    }
    start(app, job);
}

fn with(app: &mut App, f: impl FnOnce(&mut Review)) {
    if let Some(s) = app.lanes.review.as_mut() {
        f(&mut s.r);
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open => open(app, fx),
        Msg::Close => {
            app.lanes.review = None;
        }
        Msg::Reload => {
            if let Some(s) = &app.lanes.review {
                let job = Job::Load {
                    session: s.session.clone(),
                    dir: s.dir.clone(),
                };
                start(app, job);
            }
        }
        Msg::Loaded(id, r) => {
            if let Ok(set) = &r {
                app.lanes
                    .reviews
                    .stats
                    .insert(id.clone(), set.files.clone());
            }
            if let Some(s) = app.lanes.review.as_mut().filter(|s| s.session == id) {
                s.asked.clear();
                match r {
                    Ok(set) => s.r.set_loaded(set),
                    Err(e) => s.r.error = Some(e),
                }
            }
        }
        Msg::File(id, path, r) => {
            if let Some(s) = app.lanes.review.as_mut().filter(|s| s.session == id) {
                s.asked.remove(&path);
                s.r.diffs.insert(path, r);
            }
        }
        Msg::Stats(id, r) => {
            if let Ok(f) = r {
                app.lanes.reviews.stats.insert(id, f);
            }
        }
        Msg::StatsDone(_) => app.lanes.reviews.busy = false,
        Msg::Move(by) => with(app, |r| {
            r.move_file(by);
        }),
        Msg::Hunk(by) => with(app, |r| {
            r.move_hunk(by);
        }),
        Msg::Mark => with(app, |r| {
            r.toggle_mark();
        }),
        Msg::Note => {
            let mut why = None;
            with(app, |r| why = r.begin_note().err());
            if let Some(w) = why {
                toast(app, Kind::Info, w);
            }
        }
        Msg::Type(c) => with(app, |r| r.type_char(c)),
        Msg::Paste(t) => with(app, |r| r.paste(&t)),
        Msg::SaveNote => with(app, |r| {
            r.save_note();
        }),
        Msg::CancelNote => with(app, |r| r.field = None),
        Msg::Send => send_notes(app),
        Msg::Sent(r) => {
            with(app, |x| x.sending = false);
            match r {
                Ok(n) => {
                    with(app, |x| {
                        x.notes.drain(..n.min(x.notes.len()));
                    });
                    let t = format!("Sent {n} review note{} to the session", plural(n));
                    toast(app, Kind::Success, &t);
                }
                Err(e) => toast(app, Kind::Danger, &format!("Notes not sent: {e}")),
            }
        }
        Msg::Copy => copy(app, fx),
        Msg::Folder => {
            if let Some(d) = app.lanes.review.as_ref().map(|s| s.dir.clone()) {
                fx.emit.extend(crate::term::select::osc52(&d));
                toast(app, Kind::Success, "Copied the session's folder path");
            }
        }
    }
    follow(app);
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// `Ctrl+S`: every note as one prompt, sent with a guard issued now.
fn send_notes(app: &mut App) {
    let Some(s) = app.lanes.review.as_ref() else {
        return;
    };
    if s.r.sending {
        return;
    }
    let Some((line, notes)) = rv::note_prompt(&s.r.notes, &Redactor::default()) else {
        return toast(app, Kind::Info, "No notes yet: c on a hunk writes one");
    };
    let state = (app.host.views.iter())
        .find(|v| v.facts.id == s.session)
        .map(|v| v.facts.state.clone());
    let Some(guard) = state.and_then(|st| (app.src.guard)(&s.session, &st)) else {
        return toast(
            app,
            Kind::Warning,
            "The session is not running here: notes kept, send them once it runs",
        );
    };
    with(app, |r| r.sending = true);
    start(app, Job::Send { guard, line, notes });
}

fn copy(app: &mut App, fx: &mut Fx) {
    let Some(s) = app.lanes.review.as_ref() else {
        return;
    };
    let path = s.r.current().map(|f| f.path.clone()).unwrap_or_default();
    match s.r.diff_text() {
        Some(t) if t.len() <= MAX_COPY => {
            fx.emit.extend(crate::term::select::osc52(&t));
            toast(app, Kind::Success, &format!("Copied the diff of {path}"));
        }
        Some(_) => toast(
            app,
            Kind::Warning,
            "The diff is too large to copy (256 KiB)",
        ),
        None => toast(app, Kind::Info, "No text diff to copy for this file"),
    }
}

/// Keys while the review is open. `None`: not the review's (Ctrl+K, F-keys go on to the
/// shell). In the note field every printable key types (H6).
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    let s = app.lanes.review.as_ref()?;
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k
        .modifiers
        .intersects(KeyModifiers::ALT | KeyModifiers::SUPER);
    if s.r.field.is_some() {
        if ctrl || alt {
            return None;
        }
        let m = match k.code {
            KeyCode::Enter => Msg::SaveNote,
            KeyCode::Esc => Msg::CancelNote,
            KeyCode::Backspace => Msg::Type(None),
            KeyCode::Char(c) => Msg::Type(Some(c)),
            _ => return Some(None),
        };
        return Some(Some(wrap(m)));
    }
    if ctrl {
        return match k.code {
            KeyCode::Char('s') => Some(Some(wrap(Msg::Send))),
            _ => None,
        };
    }
    if alt || matches!(k.code, KeyCode::F(_) | KeyCode::Char('?')) {
        return None;
    }
    let m = match k.code {
        KeyCode::Char('j') | KeyCode::Down => Msg::Move(1),
        KeyCode::Char('k') | KeyCode::Up => Msg::Move(-1),
        KeyCode::Char('J') | KeyCode::PageDown => Msg::Hunk(1),
        KeyCode::Char('K') | KeyCode::PageUp => Msg::Hunk(-1),
        KeyCode::Char(' ') => Msg::Mark,
        KeyCode::Char('c') => Msg::Note,
        KeyCode::Char('y') => Msg::Copy,
        KeyCode::Char('o') => Msg::Folder,
        KeyCode::Char('r') => Msg::Reload,
        KeyCode::Esc | KeyCode::Char('h') | KeyCode::Left => Msg::Close,
        _ => return Some(None),
    };
    Some(Some(wrap(m)))
}

/// The `Δn` glyph of local sessions with files changed and not seen.
pub fn mark_rows(app: &App, rows: &[ARow], badges: &mut [Badge]) {
    let m = &app.lanes.reviews;
    if m.stats.is_empty() {
        return;
    }
    for (r, b) in rows.iter().zip(badges.iter_mut()) {
        let ARow::Act { idx, .. } = r else { continue };
        let Some(x) = app.home.snap.acts.get(*idx) else {
            continue;
        };
        if x.kind != ActivityKind::Local {
            continue;
        }
        let Ok(id) = x.key.parse::<SessionId>() else {
            continue;
        };
        for (g, role) in crate::views::status::review(m.unseen(&id)) {
            b.cells.push((g, role));
        }
    }
}

/// The Details lane while the review is open: the file list, the diff, the notes.
pub fn view(app: &App) -> Option<Vec<Node<Root>>> {
    let s = app.lanes.review.as_ref()?;
    let empty = BTreeMap::new();
    let seen = app.lanes.reviews.seen.get(&s.session).unwrap_or(&empty);
    let v = pane::vm(&s.r, seen);
    let mut files: Vec<Node<Root>> = (v.files.iter())
        .map(|f| {
            let class = match (f.sel, f.unseen) {
                (true, _) => "text-accent truncate shrink-0",
                (false, true) => "truncate shrink-0",
                (false, false) => "text-muted truncate shrink-0",
            };
            let lead = if f.sel { "▶" } else { " " };
            text(format!("{lead}{}", f.text)).class(class).into()
        })
        .collect();
    if let Some(c) = &v.cap {
        files.push(
            text(c.clone())
                .class("text-warning truncate shrink-0")
                .into(),
        );
    }
    // Wide Details: the list left of the diff. Narrow: a few list rows over the diff.
    let (pw, aw) = super::view::widths(app.cols);
    let dw = if app.lanes.zoom {
        app.cols
    } else {
        app.cols.saturating_sub(pw + aw)
    };
    let wide = dw >= 70;
    let list_h = if wide {
        usize::from(app.rows.saturating_sub(8)).max(1)
    } else {
        5
    };
    // The list keeps the selected file in view.
    let skip = (s.r.file + 1).saturating_sub(list_h);
    let files: Vec<Node<Root>> = files.into_iter().skip(skip).take(list_h + 1).collect();
    let diff = crate::views::stage::pr::main_node(&v.main);
    let body = if wide {
        let lw = (dw / 3).clamp(18, 40);
        row("grow", [col(&format!("w-{lw} shrink-0 pr-1"), files), diff])
    } else {
        let h = files.len();
        col("grow", [col(&format!("h-{h} shrink-0"), files), diff])
    };
    let mut out = vec![
        text(v.head.clone())
            .class("text-accent truncate shrink-0")
            .into(),
        body,
    ];
    for n in v.notes.iter().rev().take(3).rev() {
        out.push(text(format!("✎ {n}")).class("truncate shrink-0").into());
    }
    if v.notes.len() > 3 {
        out.push(
            text(format!("… {} notes in all", v.notes.len()))
                .class("text-muted truncate shrink-0")
                .into(),
        );
    }
    if let Some((label, t)) = &v.field {
        out.push(
            text(format!("{label}: {t}▏"))
                .class("text-warning truncate shrink-0")
                .into(),
        );
    }
    Some(out)
}

/// The footer keys while the review is open.
pub fn hints(app: &App) -> Option<&'static [(&'static str, &'static str)]> {
    let s = app.lanes.review.as_ref()?;
    Some(if s.r.field.is_some() {
        hints::REVIEW_NOTE
    } else {
        hints::REVIEW
    })
}
