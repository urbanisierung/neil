//! The terminal pane, and the local terminal of the cloud hand-off (roadmap-next 4.2 step 4):
//! the user's own `$SHELL` in a Neil PTY, in the cloud session's checkout. A command the
//! cloud session asks for is pasted into the prompt line (bracketed: never run); only the
//! user's Enter runs it. Local surface only: the web surface cannot open or type into it.
use crate::view::{LocalCmd, LocalTab, ResultPreview};
use crate::{TermSnap, UiState};
use dioxus::prelude::*;
use neil_backend::{PtyHost, PtySize};
use neil_core::SessionId;
use neil_orchestrator::handoff::{self, Capture};
use neil_vt::{InputModes, Size, VtEngine};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// `column-reverse` + a growing spacer: the snapshot sits at the top while it fits and is
/// pinned to its last rows (where the prompt is) as soon as it is taller than the pane.
/// `focused`: keys go straight to the session (terminal focus); a click asks for it.
#[component]
pub fn Terminal(html: String, focused: bool, onfocus: EventHandler<()>) -> Element {
    let class = if focused { "term term-focused" } else { "term" };
    rsx! {
        div { class: "{class}", onclick: move |_| onfocus.call(()),
            div { class: "term-fill" }
            div { class: "term-body", dangerous_inner_html: "{html}" }
        }
    }
}

/// The tab strip above the local terminal: where it runs and what can be done with it.
#[component]
pub fn LocalTabBar(
    tab: LocalTab,
    result_key: Option<String>,
    onaction: EventHandler<crate::Action>,
) -> Element {
    use crate::Action;
    rsx! {
        div { class: "local-tab",
            span { class: "local-tab-name", "Local terminal" }
            span { class: "meta", "{tab.dir}" }
            if tab.ended { span { class: "tag", "shell ended" } }
            span { class: "spacer" }
            span { class: "act on", onclick: move |_| onaction.call(Action::LocalResult),
                if let Some(k) = result_key { span { class: "kbd", "{k}" } }
                span { "use output as result" }
            }
            span { class: "act", onclick: move |_| onaction.call(Action::LocalClose),
                span { "close" }
            }
        }
    }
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

/// One local terminal (one at a time).
pub struct LocalShell {
    pub for_id: SessionId,
    pty: SessionId,
    host: PtyHost,
    vt: Arc<Mutex<Box<dyn VtEngine>>>,
    /// History line where the user's command started (set by their first Enter).
    mark: Mutex<Option<usize>>,
    ended: Arc<AtomicBool>,
}

static SHELL: Mutex<Option<Arc<LocalShell>>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<Arc<LocalShell>>> {
    SHELL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The local terminal of `id`, if one is open.
pub fn shell_of(id: &SessionId) -> Option<Arc<LocalShell>> {
    slot().clone().filter(|s| &s.for_id == id)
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
    pub fn open(
        rt: &tokio::runtime::Handle,
        for_id: SessionId,
        dir: &Path,
        command: &str,
        size: (u16, u16),
    ) -> Result<Arc<Self>, String> {
        let cl =
            neil_backend::shell_command(std::env::var("SHELL").ok().as_deref(), std::env::vars());
        let host = PtyHost::new();
        let pty = SessionId::new();
        let spawned = host
            .spawn_command_paste(
                &pty,
                neil_backend::shell_builder(&cl, dir),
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
        let (v, e) = (vt.clone(), ended.clone());
        let mut out = spawned.output;
        rt.spawn(async move {
            while let Some(b) = out.recv().await {
                v.lock().unwrap_or_else(|p| p.into_inner()).feed(&b);
                neil_core::activity::output();
            }
            e.store(true, Ordering::Release);
        });
        let s = Arc::new(Self {
            for_id,
            pty,
            host,
            vt,
            mark: Mutex::new(None),
            ended,
        });
        if let Some(old) = slot().replace(s.clone()) {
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
        self.vt().resize(Size { rows, cols });
        let _ = self.host.resize(&self.pty, rows, cols);
    }

    /// The pane's snapshot (`back` lines into history), like a session's.
    pub fn snap(&self, back: usize) -> TermSnap {
        let vt = self.vt();
        let o = Default::default();
        let view = (back > 0).then(|| vt.scrollback_view(back)).flatten();
        let html = match view {
            Some((view, _)) => neil_vt::html::render_html_trimmed(&*view, &o),
            None => neil_vt::html::render_html_trimmed(&**vt, &o),
        };
        let max_back = vt.scrollback_len();
        TermSnap {
            html,
            text: vt.screen_text(),
            back: back.min(max_back),
            max_back,
        }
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
            profile,
            work_dir,
            command,
        } => {
            let cfg = h.cfg.clone();
            let rt = h.rt.clone();
            let (id, cmd) = (for_id.clone(), command.clone());
            let task = h.rt.spawn_blocking(move || {
                let dir = shell_dir(&cfg, &profile, work_dir.as_deref());
                LocalShell::open(&rt, id, &dir, &cmd, grid).map(|_| show_dir(&dir))
            });
            spawn(async move {
                match tokio::task::unconstrained(task).await {
                    Ok(Ok(dir)) => {
                        let mut st = ui.write();
                        st.cloud_loop.shell = Some(LocalTab {
                            for_id: for_id.clone(),
                            dir,
                            command,
                            ended: false,
                        });
                        // Keys go to the shell at once: the user reads the line and presses Enter.
                        if st.selected.as_ref() == Some(&for_id) {
                            st.mode = crate::Mode::Terminal { id: for_id };
                            st.term_back = 0;
                        }
                        st.toast = Some(crate::Toast::ok(
                            "Local terminal: the command is on the prompt line, not started — read it, then press Enter",
                        ));
                    }
                    Ok(Err(e)) => ui.write().toast = Some(crate::Toast::warn(e)),
                    Err(_) => {}
                }
            });
        }
        LocalCmd::Capture(id) => {
            let Some(s) = shell_of(&id) else {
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
                        .cloud_loop
                        .shell
                        .as_ref()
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
        LocalCmd::Close => {
            if let Some(s) = slot().take() {
                h.rt.spawn_blocking(move || s.stop());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
