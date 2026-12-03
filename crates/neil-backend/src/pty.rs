use crate::backend::*;
use bytes::Bytes;
use neil_core::ids::SessionId;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize as PP, native_pty_system};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// A program's request to switch bracketed paste on (DECSET 2004).
const BRACKETED_ON: &[u8] = b"\x1b[?2004h";

struct Entry {
    pid: u32,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

/// portable-pty wrapper. One entry per live session.
#[derive(Clone, Default)]
pub struct PtyHost {
    map: Arc<Mutex<HashMap<SessionId, Entry>>>,
}

fn io<E: std::fmt::Display>(e: E) -> BackendError {
    BackendError::Io(e.to_string())
}

/// A UTF-8 `LANG` for the child when neither `LANG` nor `LC_ALL` is set (started from
/// Finder or a desktop launcher). `TERM` / `COLORTERM` come from
/// [`neil_core::config::process_env`] (`SESSION_TERM_ENV`), not from here.
fn with_utf8_locale(mut cmd: CommandBuilder) -> CommandBuilder {
    if cmd.get_env("LANG").is_none() && cmd.get_env("LC_ALL").is_none() {
        let lang = if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        };
        cmd.env("LANG", lang);
    }
    cmd
}

impl PtyHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn_command(
        &self,
        id: &SessionId,
        cmd: CommandBuilder,
        size: PtySize,
    ) -> Result<SpawnedSession, BackendError> {
        self.spawn_command_paste(id, cmd, size, None)
    }

    /// Like [`Self::spawn_command`]; `paste` (if any) is written once the program has switched
    /// bracketed paste on (`ESC [ ? 2004 h` in its output), i.e. once its input is ready.
    /// Never written if it does not.
    pub fn spawn_command_paste(
        &self,
        id: &SessionId,
        cmd: CommandBuilder,
        size: PtySize,
        paste: Option<Vec<u8>>,
    ) -> Result<SpawnedSession, BackendError> {
        let pair = native_pty_system()
            .openpty(PP {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| BackendError::Spawn(format!("could not open a terminal: {e:#}")))?;
        let mut child = pair
            .slave
            .spawn_command(with_utf8_locale(cmd))
            // `{:#}`: the whole cause chain (e.g. "No such file or directory"), not just the top.
            .map_err(|e| BackendError::Spawn(format!("{e:#}")))?;
        drop(pair.slave);
        let pid = child.process_id().unwrap_or(0);
        let mut reader = pair.master.try_clone_reader().map_err(io)?;
        let writer = pair.master.take_writer().map_err(io)?;
        let killer = child.clone_killer();
        // Registered before the threads start: a fast exit removes it, a ready program is
        // pasted into through it.
        self.map.lock().map_err(|_| BackendError::Closed)?.insert(
            id.clone(),
            Entry {
                pid,
                master: pair.master,
                writer,
                killer,
            },
        );
        let (otx, orx) = mpsc::channel(256);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (pmap, psid) = (self.map.clone(), id.clone());
        std::thread::spawn(move || {
            let _done = done_tx; // dropped when the output ends
            let mut paste = paste;
            let mut seen = Vec::<u8>::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if paste.is_some() {
                    // The tail of the previous read too: the sequence may be split.
                    seen.extend_from_slice(&buf[..n]);
                    if seen.windows(BRACKETED_ON.len()).any(|w| w == BRACKETED_ON) {
                        if let (Some(p), Ok(mut m)) = (paste.take(), pmap.lock())
                            && let Some(e) = m.get_mut(&psid)
                        {
                            let _ = e.writer.write_all(&p).and_then(|_| e.writer.flush());
                        }
                    } else {
                        let keep = seen.len().saturating_sub(BRACKETED_ON.len() - 1);
                        seen.drain(..keep);
                    }
                }
                if otx
                    .blocking_send(Bytes::copy_from_slice(&buf[..n]))
                    .is_err()
                {
                    break;
                }
            }
        });
        let (etx, erx) = oneshot::channel();
        let map = self.map.clone();
        let sid = id.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|s| s.exit_code() as i32);
            // Let the last output (often the reason it stopped) reach the channel before the
            // exit is reported. Bounded: a grandchild may keep the terminal open.
            let _ = done_rx.recv_timeout(Duration::from_millis(500));
            if let Ok(mut m) = map.lock() {
                m.remove(&sid);
            }
            let _ = etx.send(ExitStatus { code });
        });
        Ok(SpawnedSession {
            pid,
            output: orx,
            exit: erx,
        })
    }

    fn with<T>(
        &self,
        id: &SessionId,
        f: impl FnOnce(&mut Entry) -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let mut m = self.map.lock().map_err(|_| BackendError::Closed)?;
        f(m.get_mut(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?)
    }

    pub fn write(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        self.with(id, |e| {
            e.writer.write_all(bytes).map_err(io)?;
            e.writer.flush().map_err(io)
        })
    }

    pub fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        self.with(id, |e| {
            e.master
                .resize(PP {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(io)
        })
    }

    pub fn pid(&self, id: &SessionId) -> Option<u32> {
        self.map.lock().ok()?.get(id).map(|e| e.pid)
    }

    /// Stops the whole process tree: the descendants are listed first (they would be
    /// re-parented once the leader exits), then hangup (drop master → SIGHUP) and SIGTERM to
    /// the session's process group and every descendant, then SIGKILL after 2s. On Windows
    /// `taskkill /T /F` ends the tree. A local session's agent may have started dev servers
    /// or other CLIs; none may outlive the session.
    pub fn terminate(&self, id: &SessionId) -> Result<(), BackendError> {
        let e = self
            .map
            .lock()
            .map_err(|_| BackendError::Closed)?
            .remove(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?;
        let Entry {
            pid,
            master,
            writer,
            mut killer,
        } = e;
        let tree = crate::tree::descendants(pid);
        drop(writer);
        drop(master);
        crate::tree::signal_tree(pid, &tree, false);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            crate::tree::signal_tree(pid, &tree, true);
            let _ = killer.kill();
        });
        Ok(())
    }
}
