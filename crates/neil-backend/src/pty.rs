use crate::backend::*;
use bytes::Bytes;
use neil_core::ids::SessionId;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize as PP, native_pty_system};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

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
            .spawn_command(cmd)
            // `{:#}`: the whole cause chain (e.g. "No such file or directory"), not just the top.
            .map_err(|e| BackendError::Spawn(format!("{e:#}")))?;
        drop(pair.slave);
        let pid = child.process_id().unwrap_or(0);
        let mut reader = pair.master.try_clone_reader().map_err(io)?;
        let writer = pair.master.take_writer().map_err(io)?;
        let killer = child.clone_killer();
        let (otx, orx) = mpsc::channel(256);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0
                    || otx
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
            if let Ok(mut m) = map.lock() {
                m.remove(&sid);
            }
            let _ = etx.send(ExitStatus { code });
        });
        self.map.lock().map_err(|_| BackendError::Closed)?.insert(
            id.clone(),
            Entry {
                pid,
                master: pair.master,
                writer,
                killer,
            },
        );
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
