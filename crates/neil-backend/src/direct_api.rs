use crate::backend::*;
use async_trait::async_trait;
use neil_core::ids::SessionId;

const NS: &str = "direct api backend: v0.4";

/// v0.4 stub.
#[derive(Clone, Copy, Default)]
pub struct DirectApiBackend;

#[async_trait]
impl SessionBackend for DirectApiBackend {
    async fn spawn(&self, _: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        Err(BackendError::NotSupported(NS))
    }
    async fn send_input(&self, _: &SessionId, _: &[u8]) -> Result<(), BackendError> {
        Err(BackendError::NotSupported(NS))
    }
    async fn resize(&self, _: &SessionId, _: u16, _: u16) -> Result<(), BackendError> {
        Err(BackendError::NotSupported(NS))
    }
    async fn terminate(&self, _: &SessionId) -> Result<(), BackendError> {
        Err(BackendError::NotSupported(NS))
    }
    fn pid(&self, _: &SessionId) -> Option<u32> {
        None
    }
}
