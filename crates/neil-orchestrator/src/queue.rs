use neil_backend::SpawnSpec;
use neil_core::SessionId;
use std::collections::VecDeque;

/// FIFO of sessions waiting for a slot.
#[derive(Default)]
pub struct SpawnQueue(VecDeque<(SessionId, SpawnSpec)>);

impl SpawnQueue {
    pub fn push(&mut self, id: SessionId, spec: SpawnSpec) {
        self.0.push_back((id, spec));
    }
    pub fn pop(&mut self) -> Option<(SessionId, SpawnSpec)> {
        self.0.pop_front()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn remove(&mut self, id: &SessionId) -> bool {
        let n = self.0.len();
        self.0.retain(|(i, _)| i != id);
        n != self.0.len()
    }
    pub fn contains(&self, id: &SessionId) -> bool {
        self.0.iter().any(|(i, _)| i == id)
    }
}

/// How many queued sessions may start now.
pub fn admit(running: usize, max: usize) -> usize {
    max.saturating_sub(running)
}
