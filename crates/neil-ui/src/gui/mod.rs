//! dioxus-native shell (feature `gui`). All logic lives in the feature-free modules.
mod allow;
mod app;
mod artifacts;
mod attach;
mod capabilities;
mod chart;
mod cloud_guide;
mod configure;
mod feedback;
pub mod gpu;
mod inspector;
mod integrations;
mod workflows;
// The pane frame (phase 7) renders it; until then only its test does.
#[allow(dead_code)]
mod lens;
mod memory;
pub mod menu;
mod organize;
#[cfg(test)]
mod roles_tests;
mod setup;
mod slack_thread;
mod stage;
mod stage_clear;
mod stage_hosted;
mod stage_layers;
mod stage_other;
mod stage_pr;
mod stage_watched;
mod stage_wide;
mod strip;
mod term_html;
mod term_paint;
mod terminal;
mod triage;
mod updates;
mod views;
mod widgets;

use crate::Layout;

pub use setup::open_file_os;
pub use terminal::stop_every_shell;

pub const CSS: &str = include_str!("../../assets/neil.css");

pub use crate::handle::*;
/// The GUI's name for [`AppHandle`] (kept until cutover).
pub type GuiHandle = AppHandle;

/// The OS folder picker: the XDG desktop portal on Linux (works on Wayland and X11, no
/// GTK), the native dialog on macOS and Windows.
pub fn pick_folder_os() -> Result<Option<std::path::PathBuf>, String> {
    if cfg!(target_os = "linux") && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        return Err("no desktop portal".into());
    }
    Ok(rfd::FileDialog::new()
        .set_title("Folder for local sessions")
        .set_directory(std::env::var_os("HOME").unwrap_or_default())
        .pick_folder())
}

static HUB: Slot<HubHooks> = Slot::new();

/// Install the hub hooks (before [`launch`], and again when the app is rewired). Without
/// them the views show their empty states.
pub fn set_hub(h: HubHooks) {
    HUB.replace(h);
}

pub(crate) fn hub() -> Option<&'static HubHooks> {
    HUB.get()
}

/// The handle the window draws from, swapped once safe mode ends (see [`reload`]).
static HANDLE: Slot<GuiHandle> = Slot::new();
static START_INBOX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `--inbox`: the window opens with the inbox up, once the first board is there (the hook a
/// notification click calls). It is the same action as the inbox key, hold included.
pub fn start_in_inbox() {
    START_INBOX.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// True once, when [`start_in_inbox`] was asked for.
pub(crate) fn take_start_inbox() -> bool {
    START_INBOX.swap(false, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn handle() -> &'static GuiHandle {
    HANDLE.get().expect("gui handle")
}

/// How many times the handle was swapped; the window rebuilds when it changes.
pub(crate) fn generation() -> u64 {
    HANDLE.generation()
}

/// A value that can be replaced while readers hold `&'static` references to the old one.
/// Each replaced value is leaked: it happens once per safe-mode exit or applied config edit
/// (a person saving the file), never in a loop.
pub(crate) struct Slot<T: 'static> {
    cur: std::sync::RwLock<Option<&'static T>>,
    generation: std::sync::atomic::AtomicU64,
}

impl<T: Send + Sync + 'static> Slot<T> {
    pub(crate) const fn new() -> Self {
        Self {
            cur: std::sync::RwLock::new(None),
            generation: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub(crate) fn get(&self) -> Option<&'static T> {
        *self.cur.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Installs `v`; the first install is generation 0, each replacement adds one.
    pub(crate) fn set(&self, v: T) {
        if self.replace(v) {
            self.generation
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Installs `v` in the same generation; true when it replaced a value.
    pub(crate) fn replace(&self, v: T) -> bool {
        let v: &'static T = Box::leak(Box::new(v));
        let old = self
            .cur
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .replace(v);
        old.is_some()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Safe mode ended and the full app is wired: the open window rebuilds on `h` (onboarding
/// AC5, no restart). Before [`launch`] it only installs `h`.
pub fn reload(h: GuiHandle) {
    HANDLE.set(h);
    // One waiter (the window root); a permit is kept when it is not waiting yet.
    SWAPPED.notify_one();
}

/// Signalled when [`reload`] swapped the handle: the window root waits on it instead of
/// polling (P5).
static SWAPPED: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Waits until the handle is swapped again (returns at once if a swap was not yet seen).
pub(crate) async fn swapped() {
    SWAPPED.notified().await;
}

static CFG_APPLIED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A config change was applied in place (`config::hot`): `h` carries the new config. The
/// window is not rebuilt (open screens keep their state); it reads `h` from the next frame.
pub fn apply_config(h: GuiHandle) {
    if HANDLE.replace(h) {
        CFG_APPLIED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// How many config changes were applied in place.
pub(crate) fn cfg_applied() -> u64 {
    CFG_APPLIED.load(std::sync::atomic::Ordering::SeqCst)
}

/// The first window size: `WxH` from `NEIL_WINDOW_SIZE` when it parses (480x320 at least),
/// else [`Layout::WINDOW`].
pub fn window_size(v: Option<&str>) -> (u32, u32) {
    v.and_then(|v| v.split_once('x'))
        .and_then(|(a, b)| Some((a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?)))
        .filter(|(a, b)| *a >= 480 && *b >= 320 && *a <= 8192 && *b <= 8192)
        .unwrap_or(Layout::WINDOW)
}

pub fn launch(h: GuiHandle) {
    HANDLE.set(h);
    // `NEIL_WINDOW_SIZE=WxH` (logical px): the first window size, for screenshot scripts
    // (no window manager under Xvfb resizes reliably).
    let (w, hgt) = window_size(std::env::var("NEIL_WINDOW_SIZE").ok().as_deref());
    let attrs = dioxus_native::WindowAttributes::default()
        .with_title("Neil")
        .with_surface_size(dioxus_native::LogicalSize::new(w, hgt))
        .with_min_surface_size(dioxus_native::LogicalSize::new(480, 320));
    // `launch_cfg` builds its own tokio runtime and drops it when the window closes. Called
    // from the app's async `main`, that drop panics ("Cannot drop a runtime in a context where
    // blocking is not allowed"), so leave the async context first.
    // No HTML parser in the build: the terminal's markup is read by `term_html` (P0.5).
    let _ = blitz_shell::HTML_PARSER.set(term_html::provider);
    // A frame the surface did not take (acquire timeout) is drawn again, not left stale.
    let _ = blitz_shell::REDRAW_AGAIN.set(anyrender_vello_gpu::take_dropped_frame);
    outside_async(|| dioxus_native::launch_cfg(app::App, vec![], vec![Box::new(attrs)]));
}

/// Run blocking code that may build and drop a tokio runtime of its own. Inside a
/// multi-thread runtime (even on its `block_on` thread) the thread leaves the async
/// context for the call; outside any runtime it just runs `f`.
pub fn outside_async<R>(f: impl FnOnce() -> R) -> R {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::task::block_in_place(f)
    } else {
        f()
    }
}

#[cfg(test)]
mod outside_async_tests {
    use super::outside_async;

    fn build_and_drop_runtime() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .build()
            .expect("runtime");
        drop(rt);
    }

    /// The window toolkit builds a runtime inside `launch`; from the async `main` that
    /// drop used to panic.
    #[tokio::test(flavor = "multi_thread")]
    async fn runtime_dropped_inside_async_context_is_allowed() {
        assert!(std::panic::catch_unwind(build_and_drop_runtime).is_err());
        outside_async(build_and_drop_runtime);
    }

    #[test]
    fn runs_plainly_outside_a_runtime() {
        assert_eq!(outside_async(|| 7), 7);
    }
}

#[cfg(test)]
mod slot_tests {
    use super::Slot;

    #[test]
    fn slot_swaps_and_counts_generations() {
        static S: Slot<u32> = Slot::new();
        assert_eq!(S.get(), None);
        S.set(1);
        let old = S.get().unwrap();
        assert_eq!((*old, S.generation()), (1, 0));
        // safe mode ends: the full app replaces the safe one
        S.set(2);
        assert_eq!((*S.get().unwrap(), S.generation()), (2, 1));
        // a reference to the old value stays valid
        assert_eq!(*old, 1);
    }

    #[test]
    fn quiet_replace_keeps_the_generation() {
        static S: Slot<u32> = Slot::new();
        S.set(1);
        // a config applied in place: same window, new value
        S.replace(2);
        assert_eq!((*S.get().unwrap(), S.generation()), (2, 0));
    }
}
