//! Which UI `neil` runs (TUI plan 0.10, owner decision D3): in a terminal the TUI, in the
//! foreground, in this process; `--gui` the desktop window (while the `gui` feature
//! exists); `--headless` or no terminal: services only, as before.

use std::sync::OnceLock;

/// The front end of this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ui {
    Tui,
    Gui,
    Headless,
}

static UI: OnceLock<Ui> = OnceLock::new();

/// Decides once, from the flags and whether stdin and stdout are a terminal.
pub fn decide(gui_flag: bool, headless: bool, tty: bool, gui_display: bool) -> Ui {
    let ui = rule(gui_flag, headless, tty, gui_display);
    *UI.get_or_init(|| ui)
}

fn rule(gui_flag: bool, headless: bool, tty: bool, gui_display: bool) -> Ui {
    if headless {
        Ui::Headless
    } else if cfg!(feature = "tui") && tty && !gui_flag {
        Ui::Tui
    } else if cfg!(feature = "gui") && gui_display && (gui_flag || !cfg!(feature = "tui")) {
        Ui::Gui
    } else {
        Ui::Headless
    }
}

/// The decision of this run ([`decide`]); headless when nothing decided.
pub fn ui() -> Ui {
    UI.get().copied().unwrap_or(Ui::Headless)
}

/// Whether stdin and stdout are both a terminal.
pub fn tty() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Runs the TUI on a blocking thread until the user quits or `quit` fires. While it runs,
/// stderr goes to `log` (unix): log lines must not land on the screen (plan E9).
#[cfg(feature = "tui")]
pub async fn run(
    h: neil_ui::handle::AppHandle,
    store: Option<std::sync::Arc<dyn neil_tui::views::home::store::Store>>,
    log: &std::path::Path,
    quit: tokio_util::sync::CancellationToken,
) -> anyhow::Result<()> {
    let _redirect = StderrTo::file(log);
    let h = std::sync::Arc::new(h);
    let stats = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
        neil_tui::app::launch(h, store, move |w| {
            tokio::spawn(neil_core::task::boxed(async move {
                quit.cancelled().await;
                w.quit();
            }));
        })
    }))
    .await??;
    drop(_redirect);
    tracing::debug!(?stats, "tui closed");
    Ok(())
}

/// Points stderr at a file until dropped (unix; a no-op elsewhere).
struct StderrTo {
    #[cfg(unix)]
    saved: Option<std::os::fd::OwnedFd>,
}

impl StderrTo {
    #[cfg_attr(not(feature = "tui"), allow(dead_code))]
    fn file(path: &std::path::Path) -> Self {
        #[cfg(unix)]
        {
            let saved = (|| {
                let f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .ok()?;
                let saved = rustix::io::dup(std::io::stderr()).ok()?;
                rustix::stdio::dup2_stderr(&f).ok()?;
                Some(saved)
            })();
            Self { saved }
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Self {}
        }
    }
}

impl Drop for StderrTo {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(fd) = self.saved.take() {
            let _ = rustix::stdio::dup2_stderr(&fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_table() {
        assert_eq!(rule(false, true, true, true), Ui::Headless);
        assert_eq!(rule(false, false, false, false), Ui::Headless);
        if cfg!(feature = "tui") {
            assert_eq!(rule(false, false, true, true), Ui::Tui);
            assert_eq!(rule(false, false, false, true), Ui::Headless);
        }
        if cfg!(feature = "gui") {
            assert_eq!(rule(true, false, true, true), Ui::Gui);
            assert_eq!(rule(true, false, true, false), Ui::Headless);
        }
    }
}
