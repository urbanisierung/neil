//! The terminal pane and the manual shells of a session (docs/design/session-terminals-eval.md):
//! the user's own `$SHELL` in a Neil PTY, as tabs beside the agent's terminal (`shells.rs` has
//! the tab state). The cloud hand-off's local terminal (roadmap-next 4.2 step 4) is one of
//! them: a command the cloud session asks for is pasted into the prompt line (bracketed: never
//! run); only the user's Enter runs it. Local surface only: the web surface cannot open or
//! type into a shell.
use crate::shells::TermTab;
use crate::view::{LocalCmd, ResultPreview};
use crate::{TermSnap, UiState};
use dioxus::prelude::*;
use neil_backend::{PtyHost, PtySize};
use neil_core::SessionId;
use neil_orchestrator::handoff::{self, Capture};
use neil_vt::shellmarks::{Assembler, Scanner};
use neil_vt::{InputModes, Size, VtEngine};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// §11: a terminal resize waits this long after the last act of the person.
pub const GRID_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(150);

/// Stage layout, I14 (§8, §11): when a session's grid follows its pane. Only two things
/// start it, both acts of the person: the reducer's count of them moved
/// (`StageVm::grid_ask`: terminal focus, the facts column) or the window has another
/// size. The grid follows once, [`GRID_DEBOUNCE`] after the last of them. The first pass
/// only records what it sees: the start-up is no act. Nothing here reads a terminal.
#[derive(Default)]
pub struct GridPace {
    /// The window (px) and the count at the last pass.
    seen: Option<((u32, u32), u32)>,
    /// The session the act was for, and when its wait ends.
    wait: Option<(SessionId, std::time::Instant)>,
}

impl GridPace {
    /// One pass of the window's loop. `pane`: the session of the pane in focus (a window
    /// resize is for it). Returns the session whose grid follows its pane now.
    pub fn pass(
        &mut self,
        win: (u32, u32),
        ask: Option<&(SessionId, u32)>,
        pane: Option<&SessionId>,
        now: std::time::Instant,
    ) -> Option<SessionId> {
        let n = ask.map_or(0, |a| a.1);
        if let Some((w, m)) = self.seen {
            let by = if m != n {
                ask.map(|a| &a.0)
            } else if w != win {
                pane
            } else {
                None
            };
            if let Some(id) = by {
                self.wait = Some((id.clone(), now + GRID_DEBOUNCE));
            }
        }
        self.seen = Some((win, n));
        let due = self.wait.as_ref().is_some_and(|(_, t)| now >= *t);
        due.then(|| self.wait.take().map(|(id, _)| id)).flatten()
    }

    /// When the loop has to run again for a wait that is on.
    pub fn due(&self) -> Option<std::time::Instant> {
        self.wait.as_ref().map(|(_, t)| *t)
    }
}

/// `column-reverse` + a growing spacer: the snapshot sits at the top while it fits and is
/// pinned to its last rows (where the prompt is) as soon as it is taller than the pane.
/// `focused`: keys go straight to the session (terminal focus); a click asks for it.
///
/// A snapshot with cells (`TermSnap::grid`, every live read) is painted by the terminal
/// surface ([`super::term_paint`]): one element sized to the rows, the cells drawn straight
/// into the scene, so a new snapshot costs the renderer no DOM, style, layout or shaping
/// per cell. Its plain text is the element's accessible label, at most once a second.
/// A snapshot of HTML only (tests, older reads) is drawn as rows of the DOM ([`term_rows`]).
#[component]
pub fn Terminal(
    snap: crate::TermSnap,
    marks: Option<super::term_paint::RowMarks>,
    focused: bool,
    onfocus: EventHandler<()>,
) -> Element {
    use super::term_paint::Surface;
    crate::perf::term_render();
    let class = if focused { "term term-focused" } else { "term" };
    let probe = use_hook(|| {
        crate::perf::probing()
            .then(|| dioxus_native::CustomWidgetAttr::new(super::term_paint::PaintProbe))
    });
    // The surface and what it paints next; made once per mounted terminal.
    let surface = use_hook(|| {
        let feed: super::term_paint::FeedRef = Default::default();
        let attr = dioxus_native::CustomWidgetAttr::new(Surface::new(feed.clone()));
        (feed, attr)
    });
    // The accessible text, replaced at most once a second (screen readers get no flood).
    let mut sel_gen = use_signal(|| 0u32);
    let mut label = use_hook(|| {
        std::rc::Rc::new(std::cell::RefCell::new((
            None::<std::time::Instant>,
            String::new(),
        )))
    });
    let body = if let Some(grid) = snap.grid.clone() {
        let n = grid.rows.len();
        let generation = {
            let mut f = surface.0.borrow_mut();
            let same = f
                .grid
                .as_ref()
                .is_some_and(|g| std::sync::Arc::ptr_eq(g, &grid));
            if !same {
                f.set_grid(grid);
            }
            if f.marks != marks {
                f.marks = marks;
                f.generation += 1;
            }
            f.generation
        };
        {
            let mut l = label.borrow_mut();
            if l.0
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1))
                && l.1 != snap.text
            {
                *l = (Some(std::time::Instant::now()), snap.text.clone());
            }
        }
        let text = label.borrow().1.clone();
        let attr = surface.1.clone();
        // Selection: a drag over the cells (the surface paints it; Ctrl+Shift+C copies it).
        let (f1, f2, f3) = (surface.0.clone(), surface.0.clone(), surface.0.clone());
        let g = generation + 1_000_000 * u64::from(*sel_gen.read());
        rsx! {
            div { class: "term-body",
                // The surface takes no pointer events (see `term_paint::pointer_events`): its
                // wrapper, the same box, listens.
                onpointerdown: move |e| {
                    let p = e.data().element_coordinates();
                    if e.data().trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary)
                        && f1.borrow_mut().press(p.x, p.y)
                    {
                        sel_gen += 1;
                    }
                },
                onpointermove: move |e| {
                    let p = e.data().element_coordinates();
                    if f2.borrow_mut().drag_to(p.x, p.y) {
                        sel_gen += 1;
                    }
                },
                onpointerup: move |_| {
                    if f3.borrow_mut().release() {
                        sel_gen += 1;
                    }
                },
                object {
                    class: "vt vt-surface",
                    data: attr,
                    "data-g": "{g}",
                    role: "log",
                    aria_label: "{text}",
                    style: "height: calc({n} * 1.35em)",
                }
            }
        }
    } else {
        let html = match &marks {
            Some(m) => crate::search::mark_html(
                &snap.html,
                &m.query,
                &crate::search::Marks {
                    current: m.current,
                    others: m.others.clone(),
                },
            ),
            None => snap.html.clone(),
        };
        match term_rows(&html) {
            Some(rows) => rsx! {
                div { class: "term-body",
                    pre { class: "vt",
                        for (k , r) in rows {
                            div { key: "{k}", class: "vt-row", dangerous_inner_html: "{r}" }
                        }
                    }
                }
            },
            None => rsx! { div { class: "term-body", dangerous_inner_html: "{html}" } },
        }
    };
    let _ = &mut label;
    rsx! {
        div { class: "{class}", onclick: move |_| onfocus.call(()),
            if let Some(p) = probe {
                object { data: p, style: "position:absolute;left:0;top:0;width:1px;height:1px" }
            }
            div { class: "term-fill" }
            {body}
        }
    }
}

/// The rows of a snapshot's HTML (`neil_vt::html`: `<pre class="vt">` of
/// `<div class="vt-row">` rows) as `(key, inner HTML)`. The key is the row's content (a
/// hash) and how many equal rows came before it, so a row keeps its key when the screen
/// scrolls. `None` for any other shape: drawn whole. Row text is escaped by the renderer,
/// so no row holds a `</div>` of its own.
pub fn term_rows(html: &str) -> Option<Vec<(String, &str)>> {
    use std::hash::{Hash, Hasher};
    const ROW: &str = "<div class=\"vt-row\">";
    const END: &str = "</div>";
    let mut rest = html
        .strip_prefix("<pre class=\"vt\">")?
        .strip_suffix("</pre>")?;
    let mut out = Vec::with_capacity(64);
    let mut seen = std::collections::HashMap::<u64, u32>::new();
    while !rest.is_empty() {
        rest = rest.strip_prefix(ROW)?;
        let end = rest.find(END)?;
        let inner = &rest[..end];
        rest = &rest[end + END.len()..];
        let mut h = std::hash::DefaultHasher::new();
        inner.hash(&mut h);
        let h = h.finish();
        let n = seen.entry(h).or_default();
        out.push((format!("{h:x}.{n}"), inner));
        *n += 1;
    }
    Some(out)
}

/// The exact text that would leave the machine; nothing goes until the user says so.
#[component]
pub fn ResultPreviewCard(p: ResultPreview, onaction: EventHandler<crate::Action>) -> Element {
    use crate::Action;
    let n = p.capture.text.len();
    let why = p.routes.first().map(|r| r.1).unwrap_or_default();
    rsx! {
        div { class: "overlay",
            div { class: "palette preview",
                div { class: "decision-head",
                    span { class: "decision-kicker", "Result preview" }
                    span { class: "decision-q", "This exact text leaves your machine ({n} bytes)" }
                }
                pre { class: "cmd preview-text", "{p.capture.text}" }
                if p.capture.cut { div { class: "muted", "Long output: the middle was left out, first and last lines kept." } }
                div { class: "muted", "Secrets are masked. {why}" }
                div { class: "acts",
                    span { class: "act on", onclick: move |_| onaction.call(Action::LocalReturn),
                        span { class: "kbd", "Enter" }
                        span { "copy and open claude.ai" }
                    }
                    span { class: "act", onclick: move |_| onaction.call(Action::LocalPreviewClose),
                        span { class: "kbd", "Esc" }
                        span { "send nothing" }
                    }
                }
            }
        }
    }
}

/// One manual shell of a session.
pub struct LocalShell {
    pub for_id: SessionId,
    pub n: u8,
    pty: SessionId,
    host: PtyHost,
    vt: Arc<Mutex<Box<dyn VtEngine>>>,
    /// History line where the user's command started (set by their first Enter).
    mark: Mutex<Option<usize>>,
    ended: Arc<AtomicBool>,
    /// Finished commands are stored (off when paused, or when the shell has no hooks).
    pub recording: Arc<AtomicBool>,
}

/// Where a shell's finished commands go: the app's history hook, and the data dir its hook
/// scripts are written to (never a repository, never a user rc file).
#[derive(Clone)]
pub struct RecordTo {
    pub data_dir: PathBuf,
    pub hook: Arc<super::ShellHistoryFn>,
}

/// Writes in flight; above [`MAX_PENDING`] a record is dropped (counted), never queued
/// behind a busy database and never waited for by the PTY reader.
static PENDING: AtomicUsize = AtomicUsize::new(0);
const MAX_PENDING: usize = 8;
/// Records dropped because the database was busy.
pub static DROPPED: AtomicU64 = AtomicU64::new(0);
/// Bumped after each stored record: a shown history list reads itself again.
pub static HISTORY_GEN: AtomicU64 = AtomicU64::new(0);

impl RecordTo {
    fn store(&self, session: String, term: u8, rec: neil_vt::shellmarks::Record) {
        if PENDING.fetch_add(1, Ordering::AcqRel) >= MAX_PENDING {
            PENDING.fetch_sub(1, Ordering::AcqRel);
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let hook = self.hook.clone();
        tokio::task::spawn_blocking(move || {
            let ok = hook(crate::shells::ShellDb::Record { session, term, rec }).is_ok();
            PENDING.fetch_sub(1, Ordering::AcqRel);
            if ok {
                HISTORY_GEN.fetch_add(1, Ordering::Release);
                neil_core::activity::output();
            } else {
                DROPPED.fetch_add(1, Ordering::Relaxed);
            }
        });
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

type Key = (SessionId, u8);
static SHELLS: Mutex<BTreeMap<Key, Arc<LocalShell>>> = Mutex::new(BTreeMap::new());

fn reg() -> std::sync::MutexGuard<'static, BTreeMap<Key, Arc<LocalShell>>> {
    SHELLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Shell `n` of `id`, if it is running here.
pub fn shell(id: &SessionId, n: u8) -> Option<Arc<LocalShell>> {
    reg().get(&(id.clone(), n)).cloned()
}

/// Every shell of `id`, in number order.
pub fn shells_of(id: &SessionId) -> Vec<Arc<LocalShell>> {
    reg()
        .range((id.clone(), 0)..=(id.clone(), u8::MAX))
        .map(|(_, s)| s.clone())
        .collect()
}

/// The shell the pane of `id` shows and types into: the selected shell tab; on the agent tab
/// of a session with no agent terminal here (a cloud session), its first shell.
pub fn shown(st: &UiState, id: &SessionId, agent: bool) -> Option<Arc<LocalShell>> {
    match st.shells.selected(id) {
        TermTab::Shell(n) => shell(id, n),
        TermTab::Agent if !agent => shells_of(id).into_iter().next(),
        _ => None,
    }
}

/// Stop every manual shell (app quit, decision D3). Quick: a signal each, no waiting.
pub fn stop_every_shell() {
    let v: Vec<_> = std::mem::take(&mut *reg()).into_values().collect();
    stop_all(v);
}

fn stop_all(v: Vec<Arc<LocalShell>>) {
    for s in v {
        s.stop();
    }
}

/// Bytes that put `command` on the prompt line without running it: a bracketed paste of the
/// plain text (escape sequences and controls removed, so nothing can end the paste early),
/// no trailing newline. Written only once the shell switched bracketed paste on.
pub fn prefill(command: &str) -> Option<Vec<u8>> {
    let c = handoff::plain(command);
    let c = c.trim_end_matches(['\n', '\t', ' ']);
    if c.is_empty() {
        return None;
    }
    let mut v = b"\x1b[200~".to_vec();
    v.extend(c.replace('\n', "\r").bytes());
    v.extend_from_slice(b"\x1b[201~");
    Some(v)
}

/// Bytes for a history re-run: [`prefill`], only while the shell has bracketed paste on.
pub fn paste_back(command: &str, bracketed: bool) -> Result<Vec<u8>, &'static str> {
    if !bracketed {
        return Err("The shell is not at its prompt; copy the command instead");
    }
    prefill(command).ok_or("Nothing to paste")
}

/// The folder for the shell: the session's checkout when it is inside the profile's roots,
/// else the profile's first folder, else home.
pub fn shell_dir(
    cfg: &neil_core::config::Config,
    profile: &str,
    work_dir: Option<&str>,
) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let p = neil_core::config::profile(cfg, profile);
    let dirs = p.as_ref().map(|p| p.work_dirs.clone()).unwrap_or_default();
    let roots = neil_core::local::local_roots(&dirs, home.as_deref());
    work_dir
        .and_then(|d| {
            neil_core::local::resolve_local_dir(Path::new(d), &roots, home.as_deref()).ok()
        })
        .or_else(|| p.and_then(|p| p.work_dir(home.as_deref())))
        .filter(|d| d.is_dir())
        .or(home)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `~/src/app` for a path under home.
pub fn show_dir(d: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|h| d.strip_prefix(h).ok()) {
        Some(r) if r.as_os_str().is_empty() => "~".into(),
        Some(r) => format!("~/{}", r.display()),
        None => d.display().to_string(),
    }
}

impl LocalShell {
    /// Start the shell in `dir`. Blocking only for the fork; output is read on its own task.
    /// `rec`: where finished commands go (`None`: no history for this shell). With it, the
    /// shell loads Neil's hooks from `rec.data_dir` when it is bash, zsh or fish.
    pub fn open(
        rt: &tokio::runtime::Handle,
        for_id: SessionId,
        n: u8,
        dir: &Path,
        command: &str,
        size: (u16, u16),
        rec: Option<RecordTo>,
    ) -> Result<Arc<Self>, String> {
        let shell_env = std::env::var("SHELL").ok();
        let nonce = rec
            .as_ref()
            .map(|_| neil_backend::new_nonce())
            .unwrap_or_default();
        let data = rec.as_ref().map(|r| r.data_dir.as_path());
        // Hooks that cannot be written: the shell still starts, without history.
        let ms = neil_backend::manual_shell(
            shell_env.as_deref(),
            std::env::vars(),
            data,
            &for_id.to_string(),
            &nonce,
            rec.is_some(),
        )
        .or_else(|_| {
            neil_backend::manual_shell(
                shell_env.as_deref(),
                std::env::vars(),
                None,
                &for_id.to_string(),
                "",
                false,
            )
        })
        .map_err(|e| format!("the local terminal did not start: {e}"))?;
        let host = PtyHost::new();
        let pty = SessionId::new();
        let spawned = host
            .spawn_command_paste(
                &pty,
                neil_backend::shell_builder(&ms.line, dir),
                PtySize {
                    rows: size.0,
                    cols: size.1,
                },
                prefill(command),
            )
            .map_err(|e| format!("the local terminal did not start: {e}"))?;
        let vt: Arc<Mutex<Box<dyn VtEngine>>> = Arc::new(Mutex::new(neil_vt::new_engine(Size {
            rows: size.0,
            cols: size.1,
        })));
        let ended = Arc::new(AtomicBool::new(false));
        let recording = Arc::new(AtomicBool::new(ms.history));
        let (v, e) = (vt.clone(), ended.clone());
        // Marks are read only from a shell with hooks; the nonce never leaves this task.
        let mut marks = rec.filter(|_| ms.history).map(|r| {
            (
                Scanner::new(nonce),
                Assembler::default(),
                r,
                recording.clone(),
            )
        });
        let session = for_id.to_string();
        let mut out = spawned.output;
        rt.spawn(async move {
            let mut found = Vec::new();
            while let Some(b) = out.recv().await {
                v.lock().unwrap_or_else(|p| p.into_inner()).feed(&b);
                if let Some((sc, asm, to, on)) = marks.as_mut() {
                    sc.feed(&b, &mut found);
                    for m in found.drain(..) {
                        // Paused at the start or at the end: not stored.
                        if let Some(r) = asm.on_recording(m, now_ms(), on.load(Ordering::Acquire)) {
                            to.store(session.clone(), n, r);
                        }
                    }
                }
                neil_core::activity::output();
            }
            e.store(true, Ordering::Release);
        });
        let s = Arc::new(Self {
            for_id: for_id.clone(),
            n,
            pty,
            host,
            vt,
            mark: Mutex::new(None),
            ended,
            recording,
        });
        // A tab number is never shared (the reducer hands them out); belt and braces.
        if let Some(old) = reg().insert((for_id, n), s.clone()) {
            old.stop();
        }
        Ok(s)
    }

    fn vt(&self) -> std::sync::MutexGuard<'_, Box<dyn VtEngine>> {
        self.vt.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    pub fn modes(&self) -> InputModes {
        self.vt().input_modes()
    }

    /// The cursor row and whether the alternate screen is shown (stage-spec §8.3).
    pub fn place(&self) -> neil_vt::CursorPlace {
        neil_vt::CursorPlace::of(&**self.vt())
    }

    /// Keys typed by the user. Their first Enter marks where the result starts.
    pub fn write(&self, bytes: &[u8]) {
        if bytes.contains(&b'\r') {
            let mut m = self.mark.lock().unwrap_or_else(|p| p.into_inner());
            if m.is_none() {
                let vt = self.vt();
                *m = Some(vt.scrollback_len() + usize::from(vt.cursor().0));
            }
        }
        let _ = self.host.write(&self.pty, bytes);
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        neil_core::activity::pty_resized();
        self.vt().resize(Size { rows, cols });
        let _ = self.host.resize(&self.pty, rows, cols);
    }

    /// The generation of the shell's screen (it moves when the screen changed), for the
    /// snapshot of a pane out of the focus (stage-spec §8). Never waits: `None` while the
    /// screen is taking output or is being read.
    pub fn generation(&self) -> Option<u64> {
        match self.vt.try_lock() {
            Ok(vt) => Some(vt.generation()),
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner().generation()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// The pane's snapshot (`back` lines into history), like a session's.
    pub fn snap(&self, back: usize) -> TermSnap {
        let vt = self.vt();
        let view = (back > 0).then(|| vt.scrollback_view(back)).flatten();
        let grid = match view {
            Some((view, _)) => neil_vt::grid::grid_trimmed(&*view),
            None => neil_vt::grid::grid_trimmed(&**vt),
        };
        let max_back = vt.scrollback_len();
        TermSnap {
            html: String::new(),
            grid: Some(Arc::new(grid)),
            text: vt.screen_text(),
            back: back.min(max_back),
            max_back,
        }
    }

    /// The last `n` lines of the shell's history then its screen, like a session's
    /// (`Orchestrator::vt_tail`, B50).
    pub fn tail(&self, n: usize) -> String {
        neil_vt::search::tail_text(&**self.vt(), n)
    }

    /// Step 5: the output since the command started (all of it before the first Enter),
    /// plain, redacted, cut. Echo-off input never reached the screen, so it is not here.
    pub fn capture(&self) -> Capture {
        let (lines, cursor) = {
            let vt = self.vt();
            (
                vt.history_lines(),
                vt.scrollback_len() + usize::from(vt.cursor().0),
            )
        };
        let from = self
            .mark
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .unwrap_or(0)
            .min(lines.len());
        capture_lines(&lines[from..until(&lines, from, cursor)])
    }

    fn stop(&self) {
        let _ = self.host.terminate(&self.pty);
    }
}

/// End of the capture: the fresh, empty prompt the shell printed after the command (the
/// cursor's line, starting like the command's line) is not part of the result.
pub fn until(lines: &[String], from: usize, cursor: usize) -> usize {
    let end = lines.len();
    let (Some(first), Some(cur)) = (lines.get(from), lines.get(cursor)) else {
        return end;
    };
    let prompt = cur.trim_end();
    let empty_prompt = cursor > from
        && !prompt.is_empty()
        && first.starts_with(prompt)
        && lines[cursor + 1..].iter().all(|l| l.trim().is_empty());
    if empty_prompt { cursor } else { end }
}

/// The captured text of `lines`: trimmed, redacted, cut to [`handoff::MAX_CAPTURE`].
pub fn capture_lines(lines: &[String]) -> Capture {
    let text = lines.join("\n");
    handoff::capture(
        text.trim_matches('\n'),
        &neil_runner::Redactor::default(),
        handoff::MAX_CAPTURE,
    )
}

/// Run a hand-off command (`Cmd::Local`). The shell starts on a blocking thread; the state
/// the views draw is set when it is up.
pub fn exec(
    mut ui: Signal<UiState>,
    h: &'static super::GuiHandle,
    c: LocalCmd,
    grid: (u16, u16),
    view: Option<neil_board::SessionView>,
) {
    match c {
        LocalCmd::Open {
            for_id,
            n,
            profile,
            work_dir,
            command,
        } => {
            let cfg = h.cfg.clone();
            let rt = h.rt.clone();
            let (id, cmd) = (for_id.clone(), command.clone());
            let rec = super::hub()
                .and_then(|x| x.shell_history.clone())
                .zip(h.prefs_dir.clone())
                .filter(|_| cfg.shell.history)
                .map(|(hook, data_dir)| RecordTo { data_dir, hook });
            let task = h.rt.spawn_blocking(move || {
                let dir = shell_dir(&cfg, &profile, work_dir.as_deref());
                LocalShell::open(&rt, id, n, &dir, &cmd, grid, rec).map(|s| (s, show_dir(&dir)))
            });
            spawn(async move {
                match tokio::task::unconstrained(task).await {
                    Ok(Ok((sh, dir))) => {
                        let mut st = ui.write();
                        // Closed while it started: stop it again.
                        let Some(t) = st.shells.get_mut(&for_id, n) else {
                            drop(st);
                            if let Some(s) = reg().remove(&(for_id, n)) {
                                tokio::task::spawn_blocking(move || s.stop());
                            }
                            drop(sh);
                            return;
                        };
                        t.dir = dir;
                        t.up = true;
                        t.recording = sh.recording.load(Ordering::Acquire);
                        if !command.is_empty() {
                            st.toast = Some(crate::Toast::ok(
                                "Local terminal: the command is on the prompt line, not started — read it, then press Enter",
                            ));
                        }
                    }
                    Ok(Err(e)) => {
                        let mut st = ui.write();
                        crate::shells::close(&mut st, &for_id, n);
                        st.toast = Some(crate::Toast::warn(e));
                    }
                    Err(_) => {}
                }
            });
        }
        LocalCmd::Capture { for_id: id, n } => {
            let Some(s) = shell(&id, n) else {
                ui.write().toast = Some(crate::Toast::warn("The local terminal is closed"));
                return;
            };
            let task = h.rt.spawn_blocking(move || s.capture());
            spawn(async move {
                if let Ok(capture) = tokio::task::unconstrained(task).await {
                    let mut st = ui.write();
                    if capture.text.trim().is_empty() {
                        st.toast = Some(crate::Toast::warn(
                            "Nothing to use yet: run the command first",
                        ));
                        return;
                    }
                    let cmd = st
                        .shells
                        .get(&id, n)
                        .map(|t| t.command.clone())
                        .unwrap_or_default();
                    let routes = view
                        .as_ref()
                        .map(|v| crate::view::local_routes(&st, v, &cmd))
                        .unwrap_or_else(|| handoff::routes(handoff::RouteCaps::default()));
                    if matches!(st.mode, crate::Mode::Terminal { .. }) {
                        st.mode = crate::Mode::Normal;
                    }
                    st.cloud_loop.preview = Some(ResultPreview {
                        for_id: id,
                        capture,
                        routes,
                    });
                }
            });
        }
        LocalCmd::Close { for_id, n } => {
            if let Some(s) = reg().remove(&(for_id, n)) {
                h.rt.spawn_blocking(move || s.stop());
            }
        }
        LocalCmd::History { for_id, query } => load_history(ui, h, for_id, query),
        LocalCmd::HistoryDelete { for_id, id } => {
            let session = for_id.to_string();
            history_write(
                ui,
                h,
                for_id,
                crate::shells::ShellDb::Delete { session, id },
            );
        }
        LocalCmd::HistoryClear(for_id) => {
            let s = for_id.to_string();
            history_write(ui, h, for_id, crate::shells::ShellDb::Clear(s));
        }
        LocalCmd::Paste { for_id, n, text } => {
            let Some(s) = shell(&for_id, n) else {
                ui.write().toast = Some(crate::Toast::warn("That shell is closed"));
                return;
            };
            // Bracketed, never run: the user reads it and presses Enter. Without bracketed
            // paste (a program in the foreground, a shell mid-command) each line would run.
            match paste_back(&text, s.modes().bracketed_paste) {
                Ok(b) => {
                    h.rt.spawn_blocking(move || s.write(&b));
                }
                Err(why) => ui.write().toast = Some(crate::Toast::warn(why)),
            }
        }
        LocalCmd::Recording { for_id, n, on } => {
            if let Some(s) = shell(&for_id, n) {
                s.recording.store(on, Ordering::Release);
            }
        }
        LocalCmd::Export { name, text } => {
            // The user picks the place (the home folder is offered, never a repository).
            let home = std::env::var_os("HOME").map(PathBuf::from);
            spawn(async move {
                let mut d = rfd::AsyncFileDialog::new().set_file_name(&name);
                if let Some(h) = &home {
                    d = d.set_directory(h);
                }
                let Some(f) = d.save_file().await else { return };
                let path = f.path().to_path_buf();
                let task = tokio::task::spawn_blocking(move || std::fs::write(&path, text));
                let t = match task.await {
                    Ok(Ok(())) => crate::Toast::ok("History exported"),
                    _ => crate::Toast::warn("The history file was not written"),
                };
                ui.write().toast = Some(t);
            });
        }
        LocalCmd::CloseAll(id) => {
            let v: Vec<_> = {
                let mut r = reg();
                let keys: Vec<Key> = r
                    .range((id.clone(), 0)..=(id.clone(), u8::MAX))
                    .map(|(k, _)| k.clone())
                    .collect();
                keys.iter().filter_map(|k| r.remove(k)).collect()
            };
            if !v.is_empty() {
                h.rt.spawn_blocking(move || stop_all(v));
            }
        }
    }
}

/// Read the history of `id` (blocking thread); the rows land if the list is still for `id`.
pub fn load_history(
    mut ui: Signal<UiState>,
    h: &'static super::GuiHandle,
    id: SessionId,
    query: String,
) {
    let Some(f) = super::hub().and_then(|x| x.shell_history.clone()) else {
        return;
    };
    let (s, q) = (id.to_string(), query.clone());
    let task = h.rt.spawn_blocking(move || {
        f(crate::shells::ShellDb::List {
            session: s,
            query: q,
        })
    });
    spawn(async move {
        match tokio::task::unconstrained(task).await {
            Ok(Ok(rows)) => {
                let mut st = ui.write();
                if st.shells.history.for_id.as_ref() == Some(&id) {
                    st.shells.history.rows = rows;
                    st.shells.history.query = query;
                }
            }
            Ok(Err(e)) => ui.write().toast = Some(crate::Toast::warn(e)),
            Err(_) => {}
        }
    });
}

/// A delete or clear (blocking thread), then the list is read again.
fn history_write(
    mut ui: Signal<UiState>,
    h: &'static super::GuiHandle,
    id: SessionId,
    op: crate::shells::ShellDb,
) {
    let Some(f) = super::hub().and_then(|x| x.shell_history.clone()) else {
        return;
    };
    let task = h.rt.spawn_blocking(move || f(op));
    spawn(async move {
        if let Ok(Err(e)) = tokio::task::unconstrained(task).await {
            ui.write().toast = Some(crate::Toast::warn(e));
        }
        let q = ui.peek().shells.history.query.clone();
        load_history(ui, h, id, q);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// I14, §11: a grid follows its pane only after an act of the person, once, 150 ms
    /// after the last one; a pass with nothing new asks for nothing.
    #[test]
    fn grid_pace_waits_for_the_person_and_150_ms() {
        let (a, b): (SessionId, SessionId) = ("a".parse().unwrap(), "b".parse().unwrap());
        let t0 = std::time::Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let win = (1600, 900);
        let mut p = GridPace::default();
        // The start-up and app events (another session in the pane, time): nothing.
        assert_eq!(p.pass(win, None, Some(&a), at(0)), None);
        assert_eq!(p.pass(win, None, Some(&b), at(500)), None);
        assert_eq!(p.due(), None);
        // The person's act (terminal focus on `a`): after 150 ms, once.
        let ask = (a.clone(), 1);
        assert_eq!(p.pass(win, Some(&ask), Some(&a), at(1000)), None);
        assert_eq!(p.due(), Some(at(1150)));
        assert_eq!(p.pass(win, Some(&ask), Some(&a), at(1100)), None);
        assert_eq!(p.pass(win, Some(&ask), Some(&a), at(1150)), Some(a.clone()));
        assert_eq!(p.pass(win, Some(&ask), Some(&a), at(1200)), None);
        assert_eq!(p.due(), None);
        // A window drag: every new size starts the wait again; one resize at its end,
        // for the session of the pane.
        for (i, w) in (1601..1620).enumerate() {
            assert_eq!(
                p.pass((w, 900), Some(&ask), Some(&b), at(2000 + 16 * i as u64)),
                None
            );
        }
        assert_eq!(p.pass((1619, 900), Some(&ask), Some(&b), at(2400)), None);
        assert_eq!(p.pass((1619, 900), Some(&ask), Some(&b), at(2500)), Some(b));
    }

    /// The perf fix of the stage terminal: each row is its own keyed element, keyed by
    /// its content, so a screen that scrolled by one line keeps every DOM row but one
    /// (Blitz re-shapes only the rows that are new) instead of rebuilding the whole grid.
    #[test]
    fn term_rows_key_by_content_so_a_scroll_keeps_rows() {
        let page = |rows: &[&str]| {
            let mut h = String::from("<pre class=\"vt\">");
            for r in rows {
                h.push_str(&format!("<div class=\"vt-row\">{r}</div>"));
            }
            h + "</pre>"
        };
        let a = page(&[
            "<span>one</span>",
            "<span>two</span>",
            "<span> </span>",
            "<span> </span>",
        ]);
        let b = page(&[
            "<span>two</span>",
            "<span> </span>",
            "<span> </span>",
            "<span>three</span>",
        ]);
        let (ra, rb) = (term_rows(&a).unwrap(), term_rows(&b).unwrap());
        assert_eq!(
            ra.iter().map(|r| r.1).collect::<Vec<_>>()[1],
            "<span>two</span>"
        );
        // The same row keeps its key where it moved; equal blank rows get distinct keys.
        assert_eq!(ra[1].0, rb[0].0);
        assert_eq!((&ra[2].0, &ra[3].0), (&rb[1].0, &rb[2].0));
        assert_ne!(ra[2].0, ra[3].0);
        assert_ne!(rb[3].0, ra[0].0);
        // Anything else is drawn whole, as before.
        assert!(term_rows("<pre class=\"vt\"><b>x</b></pre>").is_none());
        assert!(term_rows("plain").is_none());
        assert_eq!(term_rows(&page(&[])).unwrap().len(), 0);
    }

    #[test]
    fn paste_back_needs_bracketed_paste() {
        // With 2004 off a pasted `\r` would submit each line of a stored command.
        assert!(paste_back("for i in 1 2\ndo rm $i\ndone", false).is_err());
        assert!(paste_back("ls", false).is_err());
        assert_eq!(
            paste_back("a\nb", true).unwrap(),
            b"\x1b[200~a\rb\x1b[201~".to_vec()
        );
        assert!(paste_back(" \n", true).is_err());
    }

    #[test]
    fn prefill_is_a_bracketed_paste_that_cannot_run_or_escape() {
        assert_eq!(
            prefill("npm run migrate\n").unwrap(),
            b"\x1b[200~npm run migrate\x1b[201~".to_vec()
        );
        // an embedded paste end and a carriage return cannot submit anything
        let p = prefill("echo a\x1b[201~\rrm -rf x").unwrap();
        let inner = &p[6..p.len() - 6];
        assert!(!inner.contains(&0x1b), "{inner:?}");
        assert!(!inner.windows(2).any(|w| w == b"\x1b["));
        // multi-line commands stay inside the paste
        let p = prefill("a\nb").unwrap();
        assert_eq!(p, b"\x1b[200~a\rb\x1b[201~".to_vec());
        assert!(prefill("  \n").is_none());
    }

    #[test]
    fn capture_is_redacted_and_trimmed() {
        let c = capture_lines(&[
            String::new(),
            "$ npm login".into(),
            "token: ghp_0123456789abcdefghijklmnopqrstuvwxyzAB".into(),
            String::new(),
        ]);
        assert!(c.text.starts_with("$ npm login"));
        assert!(!c.text.contains("ghp_0123456789"), "{}", c.text);
        assert!(!c.cut);
    }

    #[test]
    fn the_new_empty_prompt_is_not_part_of_the_result() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let lines = l(&["old", "u@h:~/a$ make", "ok", "u@h:~/a$ ", "", ""]);
        assert_eq!(until(&lines, 1, 3), 3);
        // still running: the cursor is on output, everything is kept
        let lines = l(&["u@h:~/a$ make", "building", ""]);
        assert_eq!(until(&lines, 0, 1), 3);
        // a prompt that asks for input (no match with the command's line) is kept
        let lines = l(&["u@h:~/a$ npm login", "Username: "]);
        assert_eq!(until(&lines, 0, 1), 2);
    }

    #[test]
    fn show_dir_shortens_home() {
        if let Some(h) = std::env::var_os("HOME") {
            let h = PathBuf::from(h);
            assert_eq!(show_dir(&h.join("src/app")), "~/src/app");
            assert_eq!(show_dir(&h), "~");
        }
        assert_eq!(show_dir(Path::new("/opt/x")), "/opt/x");
    }
}
