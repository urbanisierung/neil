//! Kept sessions (improve PLAN 10.3, `global.keep_sessions`): a local session's program
//! runs under a holder process (`neil_backend::holder`) and outlives this process. At
//! start-up [`Orchestrator::recover`] attaches to it again before it marks anything lost.
use super::{Orchestrator, PtySize, SessionStatus, json};
use neil_backend::HolderLayer;
use neil_storage::SessionRow;
use std::path::{Path, PathBuf};

/// Where holders live, once [`Orchestrator::enable_keep`] ran.
pub(crate) struct Cfg {
    dir: PathBuf,
    /// The program that becomes a holder; `None` in a process that hosts no sessions.
    exe: Option<PathBuf>,
}

/// What start-up recovery found for a row without a live session here.
pub(super) enum Held {
    /// No holder answers: the session is lost (resume it).
    No,
    /// Its holder runs: attached again, or left for the process that hosts sessions.
    Kept,
    /// Its holder runs but cannot be attached to (the reason, for the person).
    Refused(String),
}

/// The size every session starts with; the window resizes it when it is shown.
const SIZE: PtySize = PtySize {
    rows: 40,
    cols: 120,
};

impl Orchestrator {
    /// Tells where kept sessions' holders live (`<data_dir>/holders`). With `exe` this
    /// process hosts sessions: recovery attaches to running holders, and new local sessions
    /// run under `<exe> pty-holder` while `global.keep_sessions` is on. Without it (a CLI
    /// command) a session whose holder runs is only left alone. Call once, before
    /// [`Orchestrator::recover`]. Does nothing where there are no holders (not unix).
    pub fn enable_keep(&self, data_dir: &Path, exe: Option<PathBuf>) {
        if cfg!(unix) && data_dir.is_absolute() {
            let _ = self.keep.set(Cfg {
                dir: HolderLayer::dir_in(data_dir),
                exe,
            });
        }
    }

    /// The holder layer of a new local session, when the setting is on in a hosting process.
    pub(crate) fn keep_layer(&self) -> Option<HolderLayer> {
        let c = self.keep.get()?;
        let exe = c.exe.clone()?;
        self.cfg().global.keep_sessions.then(|| HolderLayer {
            dir: c.dir.clone(),
            exe,
            ttl: neil_backend::HOLDER_TTL,
        })
    }

    /// Start-up recovery of one row: is its program still running under a holder? Bounded
    /// (`holder::IO_TIMEOUT` per step) and off the async threads; a dead socket costs
    /// nothing. Never stops or signals anything.
    #[cfg(unix)]
    pub(super) async fn held(&self, r: &SessionRow) -> Held {
        use neil_backend::holder;
        let Some(c) = self.keep.get() else {
            return Held::No;
        };
        let started = matches!(r.status, SessionStatus::Running | SessionStatus::Spawning);
        let Ok(agent) = r.agent.parse::<neil_core::Agent>() else {
            return Held::No;
        };
        if r.location != "local" || !started {
            return Held::No;
        }
        let (dir, id) = (c.dir.clone(), r.id.clone());
        let info = tokio::task::spawn_blocking(move || {
            // No socket file: no syscall beyond one stat, nothing to wait for.
            holder::sock_path(&dir, &id)
                .exists()
                .then(|| holder::ask(&dir, &id, holder::OP_INFO))
                .flatten()
        })
        .await
        .ok()
        .flatten();
        let Some(info) = info else {
            return Held::No;
        };
        let other_version = || {
            Held::Refused(
                "it is still running under another Neil version; stop it with `neil sessions holders --stop`, then resume it"
                    .into(),
            )
        };
        if info.version != holder::VERSION {
            return other_version();
        }
        let Some(exe) = c.exe.clone() else {
            return Held::Kept;
        };
        let layer = HolderLayer {
            dir: c.dir.clone(),
            exe,
            ttl: neil_backend::HOLDER_TTL,
        };
        match self.d.backend.reattach(&r.id, agent, &layer).await {
            Ok(sp) => {
                let pid = sp.pid;
                self.dbw(&r.id, self.d.db.set_pid(&r.id, Some(pid)));
                if r.status == SessionStatus::Spawning {
                    self.dbw(
                        &r.id,
                        self.d
                            .db
                            .update_status(&r.id, r.status, SessionStatus::Running),
                    );
                }
                // Its hooks' nonce died with the last run: the screen is read as always.
                self.go_live(&r.id, sp, agent, SIZE, None, vec![], false);
                // Holder and screen agree on the size again (and the program repaints).
                let _ = self.d.backend.resize(&r.id, SIZE.rows, SIZE.cols).await;
                self.emit(&r.id, "session.reattached", json!({"pid": pid}))
                    .await;
                Held::Kept
            }
            Err(neil_backend::BackendError::NotSupported(_)) => other_version(),
            Err(e) => {
                tracing::warn!(id = %r.id, "kept session not attached: {e}");
                Held::No
            }
        }
    }

    #[cfg(not(unix))]
    pub(super) async fn held(&self, _: &SessionRow) -> Held {
        Held::No
    }
}
