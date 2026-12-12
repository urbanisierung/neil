use crate::backend::*;
use async_trait::async_trait;
use neil_core::{Agent, Location, ids::SessionId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Where a session is routed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Cloud,
    Local,
    Opencode,
    /// A table agent (codex, gemini, aider, `[[agent]]`).
    Table,
}

/// Mixed fleet: routes each session by `SpawnSpec::{location, agent}` (cloud claude, local
/// claude, local opencode) and remembers the route for input, resize and stop. opencode in
/// the cloud is refused, as is opencode without an opencode backend.
pub struct FleetBackend {
    cloud: Arc<dyn SessionBackend>,
    local: Arc<dyn SessionBackend>,
    opencode: Option<Arc<dyn SessionBackend>>,
    table: Option<Arc<dyn SessionBackend>>,
    routes: Mutex<HashMap<SessionId, Route>>,
}

impl FleetBackend {
    pub fn new(cloud: Arc<dyn SessionBackend>, local: Arc<dyn SessionBackend>) -> Self {
        Self {
            cloud,
            local,
            opencode: None,
            table: None,
            routes: Mutex::default(),
        }
    }
    /// Adds the backend for local opencode sessions.
    pub fn with_opencode(mut self, b: Arc<dyn SessionBackend>) -> Self {
        self.opencode = Some(b);
        self
    }
    /// Adds the backend for the other table agents (codex, gemini, aider, `[[agent]]`).
    pub fn with_agents(mut self, b: Arc<dyn SessionBackend>) -> Self {
        self.table = Some(b);
        self
    }
    fn pick(l: Location, a: Agent) -> Result<Route, BackendError> {
        match (a, l) {
            (Agent::Claude, Location::Cloud) => Ok(Route::Cloud),
            (Agent::Claude, Location::Local) => Ok(Route::Local),
            (Agent::Opencode, Location::Local) => Ok(Route::Opencode),
            (Agent::Opencode, Location::Cloud) => Err(BackendError::NotSupported(
                "opencode runs local sessions only",
            )),
            (_, Location::Local) => Ok(Route::Table),
            (_, Location::Cloud) => Err(BackendError::NotSupported(
                "only Claude Code runs cloud sessions",
            )),
        }
    }
    fn by(&self, r: Route) -> Result<&Arc<dyn SessionBackend>, BackendError> {
        match r {
            Route::Cloud => Ok(&self.cloud),
            Route::Local => Ok(&self.local),
            Route::Opencode => self
                .opencode
                .as_ref()
                .ok_or(BackendError::NotSupported("no opencode backend")),
            Route::Table => self
                .table
                .as_ref()
                .ok_or(BackendError::NotSupported("no backend for this agent")),
        }
    }
    fn route(&self, id: &SessionId) -> Result<&Arc<dyn SessionBackend>, BackendError> {
        let l = *self
            .routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?;
        self.by(l)
    }
}

#[async_trait]
impl SessionBackend for FleetBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        let id = spec.session_id.clone();
        let l = Self::pick(spec.location, spec.agent)?;
        let s = self.by(l)?.spawn(spec).await?;
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, l);
        Ok(s)
    }
    async fn reattach(
        &self,
        id: &SessionId,
        agent: Agent,
        keep: &HolderLayer,
    ) -> Result<SpawnedSession, BackendError> {
        let l = Self::pick(Location::Local, agent)?;
        let s = self.by(l)?.reattach(id, agent, keep).await?;
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), l);
        Ok(s)
    }
    async fn send_input(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        self.route(id)?.send_input(id, bytes).await
    }
    async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        self.route(id)?.resize(id, rows, cols).await
    }
    async fn terminate(&self, id: &SessionId) -> Result<(), BackendError> {
        let r = self.route(id)?.terminate(id).await;
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        r
    }
    fn pid(&self, id: &SessionId) -> Option<u32> {
        self.route(id).ok()?.pid(id)
    }
}
