use crate::backend::*;
use async_trait::async_trait;
use neil_core::{Location, ids::SessionId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Mixed fleet: routes each session to the cloud or the local backend by
/// `SpawnSpec::location` and remembers the route for input, resize and stop.
pub struct FleetBackend {
    cloud: Arc<dyn SessionBackend>,
    local: Arc<dyn SessionBackend>,
    routes: Mutex<HashMap<SessionId, Location>>,
}

impl FleetBackend {
    pub fn new(cloud: Arc<dyn SessionBackend>, local: Arc<dyn SessionBackend>) -> Self {
        Self {
            cloud,
            local,
            routes: Mutex::default(),
        }
    }
    fn by(&self, l: Location) -> &Arc<dyn SessionBackend> {
        match l {
            Location::Cloud => &self.cloud,
            Location::Local => &self.local,
        }
    }
    fn route(&self, id: &SessionId) -> Result<&Arc<dyn SessionBackend>, BackendError> {
        let l = *self
            .routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .ok_or_else(|| BackendError::NotFound(id.clone()))?;
        Ok(self.by(l))
    }
}

#[async_trait]
impl SessionBackend for FleetBackend {
    async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        let (id, l) = (spec.session_id.clone(), spec.location);
        let s = self.by(l).spawn(spec).await?;
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, l);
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
