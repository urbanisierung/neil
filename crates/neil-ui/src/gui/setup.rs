//! First-run setup overlay (S01–S04), the safe-mode panel (S06), the config banner, the
//! "explain a setting" list and the setup checklist of the empty fleet. No setup logic lives
//! here: `crate::setup::reduce` decides, this module draws its views and carries out its
//! commands, every slow one (detection, field checks, writes, undo, the clipboard, the editor)
//! on `rt.spawn_blocking`. Results come back as [`Msg`]s that the app loop drains, so the
//! window never waits on the machine.
use super::{ConfigStatus, SetupHooks, handle, widgets::Hints};
use crate::{
    Action, Hint, KeyChord, Toast, UiState,
    model::{SafeMode, SetupInfo},
    setup::{self, Screen, SetupCmd, SetupEvent, SetupUi, Snapshot},
    view::SafeModeView,
};
use dioxus::prelude::*;
use neil_core::onboard::{Detected, Page, State, write::Undo};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// Rows of the "explain a setting" list.
const EXPLAIN_ROWS: usize = 10;
/// Marks the badge and checklist as hidden (next to `onboarding.toml`).
const DISMISSED_FILE: &str = "setup-dismissed";

/// A result coming back from a background task.
pub(crate) enum Msg {
    Ev(SetupEvent),
    Detected(Box<Detected>),
    Written(Undo),
    Snapshot(Box<Snapshot>),
    Toast(Toast),
}

/// The setup side of the app: its own signals plus the channel results come back on.
#[derive(Clone)]
pub(crate) struct Shell {
    pub setup: Signal<Option<SetupUi>>,
    pub ui: Signal<UiState>,
    tx: UnboundedSender<Msg>,
    undo: Arc<Mutex<Option<Undo>>>,
    t0: Instant,
    hub: super::integrations::Shell,
    /// The last status evaluated (setup opens on it at once).
    last: Arc<Mutex<Option<Snapshot>>>,
    /// Detection has answered once: the status means something.
    detected: Arc<AtomicBool>,
    /// The first status decides whether setup opens by itself (once).
    boot: Arc<AtomicBool>,
    /// This is a first run: the plan opens by itself.
    first_run: Arc<AtomicBool>,
}

fn hooks() -> Option<&'static SetupHooks> {
    handle().setup.as_ref()
}

/// `~/x` for a path under the home folder (what the user recognises, and what the
/// screenshots show the same on every machine).
pub(crate) fn tilde(p: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

fn dismissed(dir: Option<&Path>) -> bool {
    dir.is_some_and(|d| d.join(DISMISSED_FILE).is_file())
}

fn has_backup(problems: &[neil_core::Located]) -> bool {
    problems
        .iter()
        .find_map(|p| p.file.as_deref())
        .is_some_and(|f| bak_of(f).is_file())
}

fn bak_of(f: &Path) -> PathBuf {
    let mut n = f.file_name().unwrap_or_default().to_os_string();
    n.push(".bak");
    f.with_file_name(n)
}

/// The safe-mode model for a status (`None` once the file is valid again: the window then
/// only asks for a restart).
pub(crate) fn safe_mode_for(st: &ConfigStatus, prev: Option<&SafeMode>) -> Option<SafeMode> {
    if !st.safe || st.restart_needed {
        return None;
    }
    let mut sm = SafeMode::new(st.problems.clone());
    sm.has_backup = has_backup(&st.problems);
    // A fix waiting for its confirm stays only while the list is the same.
    if let Some(p) = prev.filter(|p| p.problems == st.problems) {
        sm.pending = p.pending;
        sm.environments = p.environments.clone();
        sm.profiles = p.profiles.clone();
    }
    Some(sm)
}

/// The config status now (defaults when setup is off).
pub(crate) fn status_now() -> ConfigStatus {
    hooks().map(|h| (h.status)()).unwrap_or_default()
}

/// What the window starts with: setup info and safe mode.
pub(crate) fn initial(st: &mut UiState) {
    let Some(h) = hooks() else { return };
    let status = (h.status)();
    let state = h.state_dir.as_deref().map(State::load).unwrap_or_default();
    st.setup = Some(SetupInfo {
        state,
        detected: Detected::default(),
        dismissed: dismissed(h.state_dir.as_deref()),
        hidden: h.no_setup,
        checklist: None,
    });
    st.safe_mode = safe_mode_for(&status, None);
}

/// The plan opens by itself: first start on built-in defaults, plan never seen,
/// `NEIL_NO_SETUP` unset, not in safe mode.
pub(crate) fn show_plan(st: &UiState, status: &ConfigStatus) -> bool {
    let Some(h) = hooks() else { return false };
    !h.no_setup
        && !status.safe
        && status.defaults
        && st.setup.as_ref().is_some_and(|i| !i.state.seen_plan)
}

impl Shell {
    pub fn new(
        setup: Signal<Option<SetupUi>>,
        ui: Signal<UiState>,
        hub: super::integrations::Shell,
    ) -> (Self, UnboundedReceiver<Msg>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let s = Self {
            setup,
            ui,
            tx,
            undo: Arc::new(Mutex::new(None)),
            t0: Instant::now(),
            hub,
            last: Arc::new(Mutex::new(None)),
            detected: Arc::new(AtomicBool::new(false)),
            boot: Arc::new(AtomicBool::new(true)),
            first_run: Arc::new(AtomicBool::new(false)),
        };
        (s, rx)
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.t0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Run `f` off the UI thread; what it returns (if anything) comes back as a message.
    fn bg(&self, f: impl FnOnce() -> Option<Msg> + Send + 'static) {
        let tx = self.tx.clone();
        handle().rt.spawn_blocking(move || {
            if let Some(m) = f() {
                let _ = tx.send(m);
            }
        });
    }

    fn toast(&mut self, t: Toast) {
        self.ui.write().toast = Some(t);
    }

    /// The window starts: detection, then the status; setup opens by itself on a first run
    /// or when something needs attention (once).
    pub fn boot(&self, first_run: bool) {
        self.first_run.store(first_run, Ordering::Relaxed);
        self.detect();
    }

    /// Detection in the background; the result updates the badge, the empty states and an
    /// open setup screen, then the status is evaluated again.
    pub fn detect(&self) {
        let Some(h) = hooks() else { return };
        let f = h.detect.clone();
        self.bg(move || Some(Msg::Detected(Box::new(f()))));
    }

    /// Read the file and evaluate the checklist in the background (`Msg::Snapshot`). Waits
    /// for the first detection: before it every program looks missing.
    pub fn refresh(&self) {
        let Some(h) = hooks() else { return };
        if !self.detected.load(Ordering::Relaxed) {
            return;
        }
        let (state, det) = self
            .ui
            .peek()
            .setup
            .as_ref()
            .map(|i| (i.state.clone(), i.detected.clone()))
            .unwrap_or_default();
        let (read, probe, v, home, status) = (
            h.read_config.clone(),
            h.probe.clone(),
            h.validator.clone(),
            h.home.clone(),
            h.status.clone(),
        );
        self.bg(move || {
            let file = read();
            let extra = status().problems;
            let snap = setup::snapshot(
                file.as_ref().map(|(p, t)| (p.as_path(), t.as_str())),
                &extra,
                &v,
                &det,
                &state,
                &*probe,
                home.as_deref(),
            );
            Some(Msg::Snapshot(Box::new(snap)))
        });
    }

    /// Open setup (`Cmd::OpenSetup`): where something is open, or at `page`.
    pub fn open(&mut self, page: Option<Page>) {
        let Some(h) = hooks() else {
            self.toast(Toast::warn("Setup is not available here"));
            return;
        };
        let (state, det) = self
            .ui
            .peek()
            .setup
            .as_ref()
            .map(|i| (i.state.clone(), i.detected.clone()))
            .unwrap_or_default();
        let snap = self.last.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let loaded = snap.is_some();
        let mut s = SetupUi::new(det, state, snap.unwrap_or_default(), loaded)
            .with_validator(h.validator.clone());
        if let Some(t) = &h.target {
            s = s.with_target(tilde(t));
        }
        if let Some(p) = page {
            s.open(p);
        }
        s.now_ms = self.now_ms();
        self.setup.set(Some(s));
        self.refresh();
    }

    /// The first status after start: open setup when it should open by itself.
    fn on_boot_status(&mut self, snap: &Snapshot) {
        if !self.boot.swap(false, Ordering::Relaxed) || self.setup.peek().is_some() {
            return;
        }
        if let Some(t) = setup::config_warnings_toast(&snap.checklist) {
            self.toast(Toast::warn(t));
        }
        let Some(h) = hooks() else { return };
        if h.no_setup {
            return;
        }
        let (dismissed, seen) = self
            .ui
            .peek()
            .setup
            .as_ref()
            .map_or((false, false), |i| (i.dismissed, i.state.seen_plan));
        let safe = self.ui.peek().safe_mode.is_some();
        let first = self.first_run.load(Ordering::Relaxed) && !seen;
        let layout = self.ui.peek().layout;
        if setup::should_open_in(layout, first, &snap.checklist, dismissed, safe) {
            self.open(if safe {
                Some(Page::Config)
            } else {
                snap.checklist.first_attention()
            });
        }
    }

    /// One event into the setup reducer, then its commands.
    pub fn feed(&mut self, ev: SetupEvent) {
        let announce = matches!(ev, SetupEvent::Written | SetupEvent::Undone);
        // The 1 Hz tick only moves the clock: it is reduced on a copy and written only when
        // something shown changed (each signal write repaints the whole window). Other events
        // stamp the clock first, so a skipped tick never leaves it stale.
        let tick = matches!(ev, SetupEvent::Tick { .. });
        let (cmds, toast) = if tick {
            let mut next = self.setup.peek().clone();
            let Some(s) = next.as_mut() else { return };
            let before = s.tick_key();
            let cmds = setup::reduce(s, ev);
            if s.tick_key() != before || !cmds.is_empty() {
                self.setup.set(next);
            }
            (cmds, None)
        } else {
            let now = self.now_ms();
            let mut w = self.setup.write();
            let Some(s) = w.as_mut() else { return };
            s.now_ms = s.now_ms.max(now);
            let cmds = setup::reduce(s, ev);
            (cmds, s.toast.clone().filter(|_| announce))
        };
        if let Some(t) = toast {
            let ttl = t.until_ms.saturating_sub(self.now_ms());
            let mut toast = Toast::ok(t.text);
            toast.ttl_ms = u32::try_from(ttl).unwrap_or(u32::MAX);
            self.toast(toast);
        }
        for c in cmds {
            self.exec(c);
        }
    }

    fn exec(&mut self, c: SetupCmd) {
        let Some(h) = hooks() else { return };
        match c {
            SetupCmd::Close => {}
            SetupCmd::SaveState(st) => {
                if let Some(i) = self.ui.write().setup.as_mut() {
                    i.state = (*st).clone();
                }
                if let Some(dir) = h.state_dir.clone() {
                    self.bg(move || {
                        st.save(&dir).err().map(|e| {
                            Msg::Toast(Toast::warn(format!(
                                "Setup progress not saved ({:?})",
                                e.kind()
                            )))
                        })
                    });
                }
            }
            SetupCmd::Write(text) => {
                if h.target.is_none() {
                    self.feed(SetupEvent::WriteFailed(
                        "There is no place for the config file (HOME is not set). Run: neil init --config PATH".into(),
                    ));
                    return;
                }
                let w = h.write_config.clone();
                self.bg(move || {
                    Some(match w(&text) {
                        Ok(u) => Msg::Written(u),
                        Err(e) => Msg::Ev(SetupEvent::WriteFailed(e)),
                    })
                });
            }
            SetupCmd::Undo => {
                let slot = self.undo.lock().unwrap_or_else(|e| e.into_inner()).take();
                let Some(u) = slot else {
                    self.toast(Toast::warn("Nothing to undo"));
                    return;
                };
                self.bg(move || {
                    Some(match u.apply() {
                        Ok(()) => Msg::Ev(SetupEvent::Undone),
                        Err(e) => Msg::Toast(Toast::error(format!("Not undone — {e}"))),
                    })
                });
            }
            SetupCmd::Detect => self.detect(),
            SetupCmd::Refresh => self.refresh(),
            SetupCmd::FindCheckout { slug } => {
                let f = h.find_checkout.clone();
                self.bg(move || {
                    let path = f(&slug).map(|p| tilde(&p));
                    Some(Msg::Ev(SetupEvent::Checkout { slug, path }))
                });
            }
            SetupCmd::OpenFile { path, line } => {
                let Some(path) = path.or_else(|| h.target.clone()) else {
                    self.toast(Toast::warn("No config file is known here"));
                    return;
                };
                let open = h.open_file.clone();
                let shown = tilde(&path);
                self.bg(move || {
                    Some(Msg::Toast(match open(&path, line) {
                        Ok(()) => Toast::ok(format!("Opened {shown}")),
                        Err(e) => Toast::warn(format!("Not opened — {e}")),
                    }))
                });
            }
            SetupCmd::OpenHub => self.hub.open(None),
            SetupCmd::OpenCapabilities => super::capabilities::open(&mut self.ui.write()),
            SetupCmd::OpenCloudGuide => super::cloud_guide::open(self.ui),
            SetupCmd::Check { field, text } => {
                let f = h.check.clone();
                self.bg(move || {
                    let check = f(field, &text);
                    Some(Msg::Ev(SetupEvent::Checked { field, text, check }))
                });
            }
            SetupCmd::Copy(text) => self.bg(move || {
                Some(Msg::Toast(match crate::clip::copy(&text) {
                    Ok(()) => Toast::ok("Copied"),
                    Err(e) => Toast::warn(format!("Not copied — {e}")),
                }))
            }),
            SetupCmd::Notice(text) => self.toast(Toast::ok(text)),
            SetupCmd::Complete { text } => {
                let f = h.complete.clone();
                self.bg(move || {
                    let items = f(&text);
                    Some(Msg::Ev(SetupEvent::Completed { text, items }))
                });
            }
            SetupCmd::LoadGhRepos => {
                let f = h.gh_repos.clone();
                self.bg(move || Some(Msg::Ev(SetupEvent::GhRepos(f()))));
            }
            SetupCmd::PickFolder => {
                let f = h.pick_folder.clone();
                self.bg(move || match f() {
                    Ok(None) => None,
                    Ok(Some(p)) => {
                        let home = std::env::var_os("HOME").map(PathBuf::from);
                        if home.as_deref() == Some(p.as_path()) {
                            Some(Msg::Toast(Toast::warn(
                                "Pick a folder inside your home folder, not home itself.",
                            )))
                        } else {
                            Some(Msg::Ev(SetupEvent::Picked(Some(tilde(&p)))))
                        }
                    }
                    Err(_) => Some(Msg::Ev(SetupEvent::NoPicker)),
                });
            }
            SetupCmd::TestNotify => {
                let f = h.test_notify.clone();
                self.bg(move || {
                    Some(Msg::Toast(match f() {
                        Ok(()) => Toast::ok("Test notification sent"),
                        Err(e) => Toast::warn(format!("No test notification — {e}")),
                    }))
                });
            }
        }
    }

    /// Results of background tasks, in the order they finished.
    pub fn drain(&mut self, rx: &mut UnboundedReceiver<Msg>) {
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Ev(ev) => self.feed(ev),
                Msg::Detected(d) => {
                    if let Some(i) = self.ui.write().setup.as_mut() {
                        i.detected = (*d).clone();
                    }
                    self.detected.store(true, Ordering::Relaxed);
                    self.feed(SetupEvent::Detected(d));
                    self.refresh();
                }
                Msg::Snapshot(snap) => {
                    if let Some(i) = self.ui.write().setup.as_mut() {
                        i.checklist = Some(snap.checklist.clone());
                    }
                    *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some((*snap).clone());
                    self.on_boot_status(&snap);
                    self.feed(SetupEvent::Status(snap));
                }
                Msg::Written(u) => {
                    *self.undo.lock().unwrap_or_else(|e| e.into_inner()) = Some(u);
                    self.feed(SetupEvent::Written);
                }
                Msg::Toast(t) => self.toast(t),
            }
        }
    }

    /// The clock for the undo window and the automatic re-check (1 Hz is enough for both).
    /// Setup (or its undo) is on screen: [`Self::tick`] keeps its clock.
    pub fn ticking(&self) -> bool {
        self.setup.peek().is_some()
    }

    /// When setup next needs a [`Self::tick`] (`None`: no countdown or re-check is running).
    pub fn tick_in(&self) -> Option<std::time::Duration> {
        let ms = self.setup.peek().as_ref()?.next_tick_in_ms()?;
        Some(std::time::Duration::from_millis(ms))
    }

    pub fn tick(&mut self) {
        let Some((closed, live)) = self
            .setup
            .peek()
            .as_ref()
            .map(|s| (s.screen == Screen::Closed, s.undo_live()))
        else {
            return;
        };
        let now = self.now_ms();
        self.feed(SetupEvent::Tick { now_ms: now });
        if closed && !live && self.setup.peek().as_ref().is_some_and(|s| !s.undo_live()) {
            self.setup.set(None);
        }
    }

    /// A key while setup is open, or `u` while its undo is live. `text` is what the key
    /// types. Returns whether the key was setup's.
    ///
    /// Text boxes (the Claude path, a folder, a profile name or label, the repository filter)
    /// take what is typed. While a box is empty the letters its page acts on (`r` and `y` on
    /// Agents, `s`, `b` and `r` on Repositories) act instead, so the hints always work before
    /// typing starts.
    pub fn key(&mut self, c: &KeyChord, text: Option<&str>) -> bool {
        let (screen, boxed, undo) = match self.setup.peek().as_ref() {
            None => return false,
            Some(s) => (
                s.screen,
                s.field
                    .as_ref()
                    .map(|f| f.text.clone())
                    .or_else(|| (s.screen == Screen::Page(Page::Repos)).then(|| s.filter.clone())),
                s.undo_live(),
            ),
        };
        if screen == Screen::Closed {
            if undo && c.key == "u" && !c.ctrl && !c.alt {
                self.feed(SetupEvent::Key(c.clone()));
                return true;
            }
            return false;
        }
        if let Some(cur) = boxed
            && !c.ctrl
            && !c.alt
        {
            if c.key == "backspace" {
                let mut t = cur;
                t.pop();
                self.feed(SetupEvent::Input(t));
                return true;
            }
            let typed = text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
            if let Some(t) = typed {
                let step_key = match (screen, t) {
                    (Screen::Page(Page::Repos), " ") => true,
                    (Screen::Page(Page::Agents), "r" | "y" | "u")
                    | (Screen::Page(Page::Repos), "s" | "b" | "r" | "u") => cur.is_empty(),
                    _ => false,
                };
                if !step_key {
                    self.feed(SetupEvent::Input(format!("{cur}{t}")));
                    return true;
                }
            }
        }
        self.feed(SetupEvent::Key(c.clone()));
        true
    }

    /// `Setup: hide the reminder`: remembered next to the setup state.
    pub fn dismiss(&self) {
        let Some(dir) = hooks().and_then(|h| h.state_dir.clone()) else {
            return;
        };
        self.bg(move || {
            let r = std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(dir.join(DISMISSED_FILE), b"dismissed\n"));
            r.err().map(|e| {
                Msg::Toast(Toast::warn(format!(
                    "The choice is not remembered ({:?})",
                    e.kind()
                )))
            })
        });
    }

    /// `e` / `Settings: open config file`: the file with the problem (at its line), else
    /// the file setup writes.
    pub fn open_config(&mut self, line: Option<usize>) {
        let Some(h) = hooks() else {
            self.toast(Toast::warn("No config file is known here"));
            return;
        };
        let problem_file = self
            .ui
            .peek()
            .safe_mode
            .as_ref()
            .and_then(|sm| sm.problems.iter().find_map(|p| p.file.clone()));
        let (path, line) = match problem_file {
            Some(f) => (f, line),
            None => match h.target.clone() {
                Some(t) if t.is_file() => (t, None),
                _ => {
                    self.toast(Toast::warn(
                        "There is no config file yet: Neil runs on built-in defaults. Set up: Ctrl+P, Setup",
                    ));
                    return;
                }
            },
        };
        let open = h.open_file.clone();
        let shown = tilde(&path);
        self.bg(move || {
            Some(Msg::Toast(match open(&path, line) {
                Ok(()) => Toast::ok(format!("Opened {shown}")),
                Err(e) => Toast::warn(format!("Not opened — {e}")),
            }))
        });
    }

    /// `r` in safe mode / `Settings: check config`.
    /// Config file and log file paths (`SetupHooks::paths`), as one toast.
    pub fn show_paths(&mut self) {
        let Some(h) = hooks() else { return };
        let text = h
            .paths
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join(" · ");
        self.toast(Toast::ok(if text.is_empty() {
            "No paths known".to_string()
        } else {
            text
        }));
    }

    pub fn check_config(&self) {
        let Some(h) = hooks() else { return };
        let f = h.check_config.clone();
        let safe = self.ui.peek().safe_mode.is_some();
        self.bg(move || {
            Some(Msg::Toast(match f() {
                Ok(()) if safe => Toast::ok("The config is valid now. Leaving safe mode"),
                Ok(()) => Toast::ok("The config is valid"),
                Err(ps) => {
                    let first = ps.first().map(ToString::to_string).unwrap_or_default();
                    let n = ps.len();
                    Toast::error(format!(
                        "{n} problem{}: {first}",
                        if n == 1 { "" } else { "s" }
                    ))
                }
            }))
        });
    }

    /// A confirmed quick fix: the file as it is now, the one line edit, then the same
    /// writer setup uses (`.bak`, atomic). The watch picks the result up.
    pub fn apply_fix(&self, fix: crate::model::QuickFix) {
        let Some(file) = fix.file.clone() else {
            let _ = self.tx.send(Msg::Toast(Toast::warn(
                "Not fixed: the problem names no file",
            )));
            return;
        };
        self.bg(move || {
            let r = std::fs::read_to_string(&file)
                .map_err(|e| e.to_string())
                .and_then(|text| fix.render(&text))
                .and_then(|new| {
                    neil_core::onboard::write::write(&file, &new)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                });
            Some(Msg::Toast(match r {
                Ok(()) => Toast::ok(format!("Fixed: {}. Checking the file again…", fix.summary)),
                Err(e) => Toast::error(format!("Not fixed — {e}")),
            }))
        });
    }

    /// `b` in safe mode: put `<file>.bak` back. The broken file is kept as `<file>.broken`.
    pub fn restore_backup(&self) {
        let file = self
            .ui
            .peek()
            .safe_mode
            .as_ref()
            .and_then(|sm| sm.problems.iter().find_map(|p| p.file.clone()));
        let Some(file) = file else { return };
        self.bg(move || {
            let bak = bak_of(&file);
            let mut broken = file.file_name().unwrap_or_default().to_os_string();
            broken.push(".broken");
            let r = std::fs::copy(&file, file.with_file_name(broken))
                .and_then(|_| std::fs::read(&bak))
                .map_err(|e| e.to_string())
                .and_then(|b| {
                    let tmp = bak.with_extension("restore.tmp");
                    std::fs::write(&tmp, b)
                        .and_then(|()| std::fs::rename(&tmp, &file))
                        .map_err(|e| e.to_string())
                });
            Some(Msg::Toast(match r {
                Ok(()) => Toast::ok("Backup restored. Checking the file again…"),
                Err(e) => Toast::error(format!("Backup not restored — {e}")),
            }))
        });
    }
}

/// What the config banner says (`None`: no banner).
pub(crate) fn banner(st: &ConfigStatus, safe: Option<&SafeMode>) -> Option<(String, bool)> {
    if st.safe && st.restart_needed {
        return Some((
            "The config is valid again. Leaving safe mode (restart Neil if this stays).".into(),
            false,
        ));
    }
    if let Some(sm) = safe {
        let n = sm.problems.len();
        return Some((
            format!(
                "Safe mode: the config has {n} problem{}. Sessions cannot start until it is fixed.",
                if n == 1 { "" } else { "s" }
            ),
            true,
        ));
    }
    if !st.problems.is_empty() {
        return Some((
            format!(
                "The config file is invalid now ({}). The running settings stay in effect.",
                st.problems[0]
            ),
            true,
        ));
    }
    st.restart_needed
        .then(|| {
            (
                "The config file changed. Restart Neil to apply it.".to_string(),
                false,
            )
        })
        .or_else(|| st.local_note.clone().map(|n| (n, false)))
}

// ---------------------------------------------------------------------------------------
// Views

/// What the overlay draws for the current screen.
#[derive(Clone, Debug, PartialEq)]
// Built once per render of an open overlay: the size difference does not matter.
#[allow(clippy::large_enum_variant)]
pub(crate) enum SetupScreen {
    Plan(setup::PlanView),
    Page(setup::PageView),
}

pub(crate) fn screen_view(s: &SetupUi) -> Option<SetupScreen> {
    match s.screen {
        Screen::Plan => Some(SetupScreen::Plan(setup::plan_view(s))),
        Screen::Page(_) => setup::page_view(s).map(SetupScreen::Page),
        Screen::Closed => None,
    }
}

/// The setup checklist under an empty fleet (dismissible; `None` once nothing is open).
pub(crate) fn checklist(info: &SetupInfo) -> Option<Vec<setup::RailItem>> {
    setup::rail_checklist(info)
}

#[component]
fn Rail(items: Vec<setup::RailItem>, onevent: EventHandler<SetupEvent>) -> Element {
    rsx! {
        div { class: "setup-steps",
            for (i, r) in items.into_iter().enumerate() {
                div {
                    class: if r.current { "setup-step click cur" } else { "setup-step click" },
                    key: "{i}",
                    onclick: move |_| onevent.call(SetupEvent::GoTo(r.page)),
                    span { class: "setup-num", "{i + 1}" }
                    span { class: "setup-step-title", "{r.title}" }
                    if !r.status.is_empty() {
                        span { class: "setup-status setup-{r.tone.class()}", "{r.status}" }
                    }
                }
            }
        }
    }
}

/// Footer hints; each one is also a button for its first key.
#[component]
fn Foot(hints: Vec<setup::SetupHint>, onevent: EventHandler<SetupEvent>) -> Element {
    rsx! {
        div { class: "setup-foot",
            for h in hints.into_iter() {
                {
                    let shown = h.hint();
                    let k = h.keys.first().cloned();
                    rsx! {
                        span {
                            class: "hint click",
                            key: "{shown.keys}{shown.label}",
                            onclick: move |_| if let Some(k) = k.clone() { onevent.call(SetupEvent::Key(k)) },
                            span { class: "kbd", "{shown.keys}" }
                            span { class: "hint-label", "{shown.label}" }
                        }
                    }
                }
            }
        }
    }
}

/// Back, Skip and the primary action, as buttons.
#[component]
fn Buttons(buttons: Vec<setup::SetupHint>, onevent: EventHandler<SetupEvent>) -> Element {
    rsx! {
        div { class: "setup-buttons",
            for b in buttons.into_iter() {
                {
                    let shown = b.hint();
                    let k = b.keys.first().cloned();
                    rsx! {
                        span {
                            class: if b.primary { "btn primary" } else { "btn" },
                            key: "{shown.label}",
                            onclick: move |_| if let Some(k) = k.clone() { onevent.call(SetupEvent::Key(k)) },
                            span { class: "kbd", "{shown.keys}" }
                            span { class: "btn-label", "{shown.label}" }
                        }
                    }
                }
            }
        }
    }
}

/// One row of a page: a checkbox row, or a status line with its command and button.
#[component]
fn RowView(r: setup::Row, i: usize, onevent: EventHandler<SetupEvent>) -> Element {
    if let Some(on) = r.check {
        let mark = if on { "setup-box on" } else { "setup-box" };
        return rsx! {
            div {
                class: if r.cursor { "setup-check click cur" } else { "setup-check click" },
                onclick: move |_| onevent.call(SetupEvent::Click(i)),
                span { class: mark }
                span { class: "setup-check-label", "{r.label}" }
                if !r.detail.is_empty() { span { class: "setup-check-detail", "{r.detail}" } }
                if let Some(t) = r.tag.clone() {
                    span { class: "tag setup-tag setup-{t.tone.class()}", "{t.text}" }
                }
            }
        };
    }
    let details: Vec<String> = r.detail.lines().map(String::from).collect();
    rsx! {
        div { class: if r.cursor { "setup-line setup-row cur" } else { "setup-line setup-row" },
            div { class: "setup-line-text click", onclick: move |_| onevent.call(SetupEvent::Click(i)),
                div { class: "setup-row-title", "{r.label}" }
                for (n, d) in details.into_iter().enumerate() {
                    div { class: "setup-line-help", key: "{n}", "{d}" }
                }
                if let Some(c) = r.command.clone() { div { class: "setup-cmd", "{c}" } }
            }
            if let Some(t) = r.tag.clone() {
                span { class: "tag setup-tag setup-{t.tone.class()}", "{t.text}" }
            }
            if let Some(a) = r.action.clone() {
                span { class: "btn", onclick: move |_| onevent.call(SetupEvent::RowAction(i)),
                    span { class: "btn-label", "{a}" }
                }
            }
        }
    }
}

/// The plan and the setup pages over the window.
#[component]
pub(crate) fn SetupOverlay(
    v: SetupScreen,
    onevent: EventHandler<SetupEvent>,
    /// Stage layout: drawn in the stage frame (the center), not as a scrimmed overlay.
    #[props(default)]
    inline: bool,
) -> Element {
    let overlay = if inline {
        "overlay setup-inline"
    } else {
        "overlay"
    };
    match v {
        SetupScreen::Plan(p) => rsx! {
            div { class: "{overlay}",
                div { class: "setup-card",
                    div { class: "setup-head",
                        span { class: "setup-kicker", "First start" }
                        div { class: "setup-title", "{p.title}" }
                        div { class: "setup-sub", "{p.subtitle}" }
                    }
                    div { class: "setup-lines",
                        for l in p.lines {
                            div { class: "setup-line", key: "{l.title}",
                                div { class: "setup-line-text",
                                    div { class: "setup-line-head",
                                        span { class: "setup-line-title", "{l.title}" }
                                        span { class: "setup-line-value", "{l.value}" }
                                    }
                                    div { class: "setup-line-help", "{l.help}" }
                                }
                                span { class: "tag setup-tag setup-{l.tag.tone.class()}", "{l.tag.text}" }
                            }
                        }
                    }
                    div { class: "setup-actions",
                        span { class: "btn primary",
                            onclick: move |_| onevent.call(SetupEvent::Key(KeyChord::plain("enter"))),
                            span { class: "kbd", "{p.primary.keys}" }
                            span { class: "btn-label", "{p.primary.label}" }
                        }
                        span { class: "setup-note", "{p.note}" }
                    }
                    Foot { hints: p.hints, onevent }
                }
            }
        },
        SetupScreen::Page(s) => {
            let rows = s.rows.clone();
            rsx! {
            div { class: "{overlay}",
                div { class: "setup-card setup-wide",
                    div { class: "setup-head",
                        div { class: "setup-head-line",
                            span { class: "setup-kicker", "{s.kicker}" }
                            span { class: "tag setup-tag setup-{s.tag.tone.class()}", "{s.tag.text}" }
                            span { class: "setup-profile", "{s.profile}" }
                        }
                        div { class: "setup-title", "{s.title}" }
                        div { class: "setup-sub", "{s.intro}" }
                    }
                    div { class: "setup-body",
                        Rail { items: s.rail, onevent }
                        div { class: "setup-main",
                            if let Some(e) = s.error.clone() { div { class: "banner-warn", span { class: "banner-text", "{e}" } } }
                            if let Some(c) = s.claude { ClaudeBlock { c } }
                            for (head, choices) in s.choices.into_iter() {
                                div { class: "setup-group", key: "{head}",
                                    div { class: "setup-subhead", "{head}" }
                                    div { class: "setup-choices",
                                        for c in choices.into_iter() {
                                            {
                                                let k = KeyChord::plain(&c.key);
                                                rsx! {
                                                    div {
                                                        class: if c.enabled { "setup-check click" } else { "setup-check setup-off" },
                                                        key: "{c.key}",
                                                        onclick: move |_| onevent.call(SetupEvent::Key(k.clone())),
                                                        span { class: "kbd", "{c.key}" }
                                                        span { class: if c.on { "setup-box radio on" } else { "setup-box radio" } }
                                                        span { class: "setup-check-label", "{c.label}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(f) = s.filter.clone() {
                                div { class: "setup-field",
                                    span { class: "setup-field-label", "Filter" }
                                    div { class: "setup-input",
                                        span { class: "prompt-buf", "{f}" }
                                        span { class: "caret" }
                                        if f.is_empty() { span { class: "setup-ph", "type to filter" } }
                                    }
                                }
                            }
                            if let Some(i) = s.input.clone() { InputBlock { i } }
                            if !s.rows_title.is_empty() && !rows.is_empty() {
                                div { class: "setup-label", "{s.rows_title}" }
                            }
                            if !rows.is_empty() {
                                div { class: "setup-group",
                                    for (i, r) in rows.iter().cloned().enumerate() {
                                        div { class: "setup-item", key: "{i}{r.label}",
                                            if !r.group.is_empty() && (i == 0 || rows[i - 1].group != r.group) {
                                                div { class: "setup-subhead", "{r.group}" }
                                            }
                                            RowView { r, i: i + s.rows_offset, onevent }
                                        }
                                    }
                                }
                            }
                            if let Some(e) = s.empty { div { class: "setup-empty", "{e}" } }
                            for n in s.notes.iter() { div { class: "setup-note", key: "{n}", "{n}" } }
                            if s.writing { div { class: "setup-note", "Saving…" } }
                            if !s.pending.is_empty() {
                                div { class: "setup-label", "Enter saves" }
                                div { class: "setup-code",
                                    for (i, l) in s.pending.iter().enumerate() {
                                        div { class: "setup-code-line", key: "{i}", "{l}" }
                                    }
                                }
                            }
                            if !s.keys.is_empty() {
                                div { class: "setup-keys",
                                    div { class: "setup-label", "Settings this page writes" }
                                    for k in s.keys.into_iter() {
                                        div { class: "setup-key", key: "{k.key}",
                                            span { class: "setup-key-name", "{k.key}" }
                                            span { class: "setup-key-sum", "{k.summary}" }
                                            span { class: "setup-key-def", "default {k.default}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Buttons { buttons: s.buttons, onevent }
                    Foot { hints: s.hints, onevent }
                }
            }
            }
        }
    }
}

#[component]
fn ClaudeBlock(c: setup::ClaudeView) -> Element {
    match c {
        setup::ClaudeView::Missing { install, searched } => rsx! {
            div { class: "setup-label", "Install it" }
            div { class: "setup-code", div { class: "setup-code-line", "{install}" } }
            div { class: "setup-label", "Places searched" }
            div { class: "setup-searched",
                for p in searched.into_iter() {
                    div { class: "setup-mono setup-dim", key: "{p}", "{p}" }
                }
            }
            div { class: "setup-note", "Neil looks again every 5 seconds while this page is open." }
        },
        setup::ClaudeView::Checking => rsx! {
            div { class: "setup-note", "Looking for the claude program…" }
        },
    }
}

#[component]
fn InputBlock(i: setup::InputView) -> Element {
    let cls = if i.problem.is_some() {
        "setup-input bad"
    } else if i.ok {
        "setup-input ok"
    } else {
        "setup-input"
    };
    rsx! {
        div { class: "setup-field",
            span { class: "setup-field-label", "{i.label}" }
            div { class: cls,
                span { class: "prompt-buf", "{i.text}" }
                span { class: "caret" }
                if i.text.is_empty() { span { class: "setup-ph", "{i.placeholder}" } }
                if i.ok { span { class: "setup-ok", "found" } }
            }
            if !i.completions.is_empty() {
                div { class: "setup-group setup-completions",
                    for (n, c) in i.completions.iter().enumerate() {
                        div { class: if n == i.completion { "setup-check cur" } else { "setup-check" }, key: "{c}",
                            span { class: "setup-check-label", "{c}" }
                        }
                    }
                }
            }
            if let Some(p) = i.problem { div { class: "prompt-problem", "{p}" } }
            else if i.ok && !i.ok_note.is_empty() { div { class: "setup-note", "{i.ok_note}" } }
            if let Some(s) = i.suggestion { div { class: "setup-note", "Did you mean {s}? Tab takes it." } }
        }
    }
}

/// The strip under the top bar: safe mode, a valid-again file, a file that changed.
#[component]
pub(crate) fn ConfigBanner(text: String, warn: bool, onopen: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: if warn { "banner-warn banner-strip click" } else { "banner-note banner-strip" },
            onclick: move |_| if warn { onopen.call(()) },
            span { class: "toast-dot" }
            span { class: "banner-text", "{text}" }
            if warn { span { class: "banner-more", "Show problems" } }
        }
    }
}

/// S06: every problem, its place and a plain explanation; quick fixes ask first.
#[component]
pub(crate) fn SafePanel(v: SafeModeView, note: Option<String>, onfix: EventHandler<()>) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "setup-card setup-wide",
                div { class: "banner-warn", span { class: "toast-dot" } span { class: "banner-text", "{v.banner}" } }
                div { class: "setup-sub",
                    "Existing sessions can still be viewed, answered and stopped. New sessions, workflows, bridges, the web page and plugins are off. The file is watched: fix it and Neil notices."
                }
                if let Some(n) = note { div { class: "setup-note", "{n}" } }
                div { class: "setup-lines",
                    for r in v.rows.into_iter() {
                        div { class: "setup-line setup-problem", key: "{r.n}",
                            span { class: if r.fix.is_some() { "kbd" } else { "setup-num" }, "{r.n}" }
                            div { class: "setup-line-text",
                                div { class: "setup-line-head",
                                    span { class: "setup-mono setup-dim", "{r.location}" }
                                    if let Some(k) = r.key.clone() { span { class: "tag", "{k}" } }
                                }
                                div { class: "setup-line-title", "{r.message}" }
                                if let Some(e) = r.explanation.clone() { div { class: "setup-line-help", "{e}" } }
                                if let Some(f) = r.fix.clone() { div { class: "setup-fix", "Quick fix ({r.n}): {f.summary}" } }
                            }
                        }
                    }
                }
                if let Some(q) = v.confirm { div { class: "banner-warn", span { class: "banner-text", "{q}" } } }
                div { class: "setup-buttons",
                    span { class: "btn primary", onclick: move |_| onfix.call(()),
                        span { class: "kbd", "f" }
                        span { class: "btn-label", "Fix in setup" }
                    }
                }
                div { class: "setup-foot",
                    Hints { show: vec![true; v.hints.len()], hints: v.hints }
                }
            }
        }
    }
}

/// Safe mode on the stage (stage-spec §17 row 8): the `NEIL` pane in the stage frame, with the
/// same rows as [`SafePanel`] (`view::safe_mode_view`) and an action row of registry chips.
/// Mapping only: `SafePaneVm` has the words; the keys are the panel's (the window handles
/// them while it is open).
#[component]
pub(crate) fn StageSafe(
    vm: crate::stage::safe_pane::SafePaneVm,
    onfix: EventHandler<()>,
) -> Element {
    let v = vm.view;
    rsx! {
        div { class: "stage-pane clear safe", role: "region", aria_label: "{vm.mode}",
            div { class: "stage-pbody clear",
                div { class: "stage-main stage-safe",
                    div { span { class: "stage-mode", "{vm.mode}" } }
                    div { class: "stage-dec warn", "{v.banner}" }
                    div { class: "stage-dim", "{vm.note}" }
                    if let Some(n) = vm.data_note { div { class: "stage-dim", "{n}" } }
                    for r in v.rows.into_iter() {
                        div { class: "stage-tr", key: "{r.n}",
                            b { "{r.n}" }
                            div {
                                div { class: "stage-line-t",
                                    span { class: "setup-mono setup-dim", "{r.location}" }
                                    if let Some(k) = r.key.clone() { span { class: "tag", " {k}" } }
                                }
                                div { "{r.message}" }
                                if let Some(e) = r.explanation.clone() { div { class: "stage-dim", "{e}" } }
                                if let Some(f) = r.fix.clone() { div { class: "setup-fix", "Quick fix ({r.n}): {f.summary}" } }
                            }
                        }
                    }
                    if let Some(q) = v.confirm { div { class: "stage-dec warn", "{q}" } }
                    div { class: "stage-dim",
                        for (i , h) in v.hints.iter().enumerate() {
                            span { key: "{i}", "{h.keys} {h.label}  " }
                        }
                    }
                }
            }
            div { class: "stage-acts", role: "toolbar", aria_label: "actions",
                for c in vm.chips.iter() {
                    {
                        let chord = c.chords.first().cloned();
                        rsx! {
                            span {
                                key: "{c.action}",
                                class: "stage-key click primary",
                                role: "button",
                                aria_label: "{c.cap} {c.label}",
                                onclick: move |_| {
                                    if chord.is_some() {
                                        onfix.call(());
                                    }
                                },
                                b { "{c.cap}" }
                                span { "{c.label}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `Settings: explain a setting…`: every documented key, filtered by what is typed.
#[component]
pub(crate) fn ExplainOverlay(query: String) -> Element {
    let q = query.trim().to_lowercase();
    let all: Vec<&neil_core::config::docs::FieldDoc> = neil_core::config::docs::FIELDS
        .iter()
        .filter(|d| {
            q.is_empty()
                || d.path.to_lowercase().contains(&q)
                || d.summary.to_lowercase().contains(&q)
        })
        .collect();
    let n = all.len();
    let rows: Vec<(String, String, String)> = all
        .into_iter()
        .take(EXPLAIN_ROWS)
        .map(|d| {
            (
                d.path.to_string(),
                d.summary.to_string(),
                d.default.replace('`', ""),
            )
        })
        .collect();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette",
                div { class: "palette-input",
                    span { class: "prompt-label", "explain" }
                    span { class: "prompt-buf", "{query}" }
                    span { class: "caret" }
                    if query.is_empty() { span { class: "palette-ph", "Type part of a setting, e.g. work_dirs" } }
                    span { class: "spacer" }
                    span { class: "palette-count", "{n}" }
                }
                div { class: "setup-keys setup-explain",
                    for (p, s, d) in rows.into_iter() {
                        div { class: "setup-key", key: "{p}",
                            span { class: "setup-key-name", "{p}" }
                            span { class: "setup-key-sum", "{s}" }
                            span { class: "setup-key-def", "default {d}" }
                        }
                    }
                    if n == 0 { div { class: "palette-empty", "No setting matches." } }
                    if n > EXPLAIN_ROWS { div { class: "palette-more", "{n - EXPLAIN_ROWS} more: type to narrow" } }
                }
                div { class: "setup-foot",
                    Hints { hints: vec![Hint { keys: "Esc".into(), label: "close".into() }], show: vec![true] }
                }
            }
        }
    }
}

/// The setup checklist of the empty fleet.
#[component]
pub(crate) fn SetupChecklist(
    items: Vec<setup::RailItem>,
    onaction: EventHandler<Action>,
) -> Element {
    rsx! {
        div { class: "setup-rail-card",
            div { class: "setup-label", "Setup" }
            div { class: "setup-steps",
                for (i, r) in items.into_iter().enumerate() {
                    div {
                        class: "setup-step click",
                        key: "{i}",
                        onclick: move |_| onaction.call(Action::OpenSetupPage(r.page)),
                        span { class: "setup-num", "{i + 1}" }
                        span { class: "setup-step-title", "{r.title}" }
                        span { class: "setup-status setup-{r.tone.class()}", "{r.status}" }
                    }
                }
            }
            div { class: "setup-rail-foot",
                span { class: "chip click", onclick: move |_| onaction.call(Action::OpenSetup(None)), "Continue" }
                span { class: "chip click", onclick: move |_| onaction.call(Action::DismissSetup), "Hide" }
            }
        }
    }
}

/// Opens a file for editing without a terminal: `$VISUAL` / `$EDITOR` when it names an editor
/// known to open its own window (then at the line), else the OS opener (no line). argv only,
/// never a shell.
pub fn open_file_os(path: &Path, line: Option<usize>) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.trim().is_empty());
    let file = path.display().to_string();
    let mut cmd = None;
    if let Some(e) = editor {
        let mut parts = e.split_whitespace();
        let prog = parts.next().unwrap_or_default().to_string();
        let args: Vec<String> = parts.map(String::from).collect();
        let name = Path::new(&prog)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let at = |sep: &str| match line {
            Some(n) => vec![format!("{file}{sep}{n}")],
            None => vec![file.clone()],
        };
        let plus = || match line {
            Some(n) => vec![format!("+{n}"), file.clone()],
            None => vec![file.clone()],
        };
        let extra: Option<Vec<String>> = match name.as_str() {
            "code" | "codium" | "code-insiders" | "cursor" => {
                Some([vec!["-g".to_string()], at(":")].concat())
            }
            "subl" | "zed" | "mate" => Some(at(":")),
            "gedit" | "gvim" | "mvim" | "kwrite" => Some(plus()),
            "kate" => Some(match line {
                Some(n) => vec!["-l".into(), n.to_string(), file.clone()],
                None => vec![file.clone()],
            }),
            _ => None,
        };
        if let Some(extra) = extra {
            let mut c = Command::new(prog);
            c.args(args).args(extra);
            cmd = Some(c);
        }
    }
    let mut c = match cmd {
        Some(c) => c,
        None => {
            #[cfg(target_os = "macos")]
            let c = {
                let mut c = Command::new("open");
                c.arg(&file);
                c
            };
            #[cfg(windows)]
            let c = {
                // `explorer.exe <file>` opens the default app; no shell parses the path.
                let mut c = Command::new("explorer.exe");
                c.arg(&file);
                c
            };
            #[cfg(all(unix, not(target_os = "macos")))]
            let c = {
                let mut c = Command::new("xdg-open");
                c.arg(&file);
                c
            };
            c
        }
    };
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start an editor: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod banner_tests {
    use super::{ConfigStatus, banner};

    #[test]
    fn ignored_local_keys_show_after_other_notices() {
        let note = "./neil.toml: ignored global.claude_bin".to_string();
        let st = ConfigStatus {
            local_note: Some(note.clone()),
            ..Default::default()
        };
        assert_eq!(banner(&st, None), Some((note, false)));
        let st = ConfigStatus {
            restart_needed: true,
            ..st
        };
        assert!(banner(&st, None).unwrap().0.contains("Restart"));
    }
}
