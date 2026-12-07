use crate::backend::*;
use async_trait::async_trait;
use bytes::Bytes;
use neil_core::ids::SessionId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};

struct Fake {
    pid: u32,
    out: mpsc::Sender<Bytes>,
    exit: Option<oneshot::Sender<ExitStatus>>,
    inputs: Vec<Vec<u8>>,
    size: (u16, u16),
}

#[derive(Default)]
struct Inner {
    script: Vec<Vec<u8>>,
    next_pid: u32,
    sessions: HashMap<SessionId, Fake>,
    spawned: Vec<SpawnSpec>,
    /// The next spawn fails with this message (once).
    fail_next: Option<String>,
    /// Pinged on every input, so a scripted reader waits instead of polling.
    input: Arc<tokio::sync::Notify>,
}

/// In-memory backend: emits a scripted output on spawn, records inputs.
#[derive(Clone, Default)]
pub struct FakeBackend(Arc<Mutex<Inner>>);

impl FakeBackend {
    pub fn new(script: Vec<Vec<u8>>) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            script,
            next_pid: 1000,
            ..Default::default()
        })))
    }
    fn g(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Notified after each `send_input` (a permit is kept when nobody waits).
    pub fn input_notify(&self) -> Arc<tokio::sync::Notify> {
        self.g().input.clone()
    }
    pub fn inputs(&self, id: &SessionId) -> Vec<Vec<u8>> {
        self.g()
            .sessions
            .get(id)
            .map(|s| s.inputs.clone())
            .unwrap_or_default()
    }
    /// Make the next spawn fail with `BackendError::Spawn(msg)`.
    pub fn fail_spawn(&self, msg: &str) {
        self.g().fail_next = Some(msg.to_string());
    }
    pub fn spawned(&self) -> Vec<SpawnSpec> {
        self.g().spawned.clone()
    }
    pub fn size(&self, id: &SessionId) -> Option<(u16, u16)> {
        self.g().sessions.get(id).map(|s| s.size)
    }
    /// Push extra output into a live session.
    pub fn push_output(&self, id: &SessionId, b: &[u8]) -> Result<(), BackendError> {
        let tx = self
            .g()
            .sessions
            .get(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?
            .out
            .clone();
        tx.try_send(Bytes::copy_from_slice(b))
            .map_err(|_| BackendError::Closed)?;
        neil_core::activity::output_pending();
        Ok(())
    }
    /// End a session with the given exit code.
    pub fn exit(&self, id: &SessionId, code: i32) -> Result<(), BackendError> {
        let mut s = self
            .g()
            .sessions
            .remove(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?;
        if let Some(tx) = s.exit.take() {
            let _ = tx.send(ExitStatus { code: Some(code) });
        }
        Ok(())
    }
}

#[async_trait]
impl SessionBackend for FakeBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        let mut g = self.g();
        if let Some(m) = g.fail_next.take() {
            return Err(BackendError::Spawn(m));
        }
        let (otx, orx) = mpsc::channel(256);
        let (etx, erx) = oneshot::channel();
        for c in &g.script {
            otx.try_send(Bytes::copy_from_slice(c))
                .map_err(|_| BackendError::Closed)?;
        }
        g.next_pid += 1;
        let pid = g.next_pid;
        let mut inputs = vec![];
        if !spec.prompt.is_empty() {
            inputs.push(spec.prompt.clone().into_bytes());
        }
        let size = (spec.size.rows, spec.size.cols);
        g.sessions.insert(
            spec.session_id.clone(),
            Fake {
                pid,
                out: otx,
                exit: Some(etx),
                inputs,
                size,
            },
        );
        g.spawned.push(spec);
        Ok(SpawnedSession {
            pid,
            output: orx,
            exit: erx,
        })
    }
    async fn send_input(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        let mut g = self.g();
        let s = g
            .sessions
            .get_mut(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?;
        s.inputs.push(bytes.to_vec());
        g.input.notify_one();
        Ok(())
    }
    async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        let mut g = self.g();
        g.sessions
            .get_mut(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?
            .size = (rows, cols);
        Ok(())
    }
    async fn terminate(&self, id: &SessionId) -> Result<(), BackendError> {
        self.exit(id, 143)
    }
    fn pid(&self, id: &SessionId) -> Option<u32> {
        self.g().sessions.get(id).map(|s| s.pid)
    }
}
