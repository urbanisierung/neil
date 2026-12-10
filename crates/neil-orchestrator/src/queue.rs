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
    /// Distinct profiles of the queued sessions.
    pub fn profiles(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for (_, s) in &self.0 {
            if !v.contains(&s.profile) {
                v.push(s.profile.clone());
            }
        }
        v
    }
    /// First session (FIFO) whose profile is not in `blocked`; the others keep their place.
    pub fn pop_unblocked(&mut self, blocked: &[String]) -> Option<(SessionId, SpawnSpec)> {
        let i = self
            .0
            .iter()
            .position(|(_, s)| !blocked.contains(&s.profile))?;
        self.0.remove(i)
    }
    /// Takes session `id` out of the queue, wherever it waits.
    pub fn take(&mut self, id: &SessionId) -> Option<SpawnSpec> {
        let i = self.0.iter().position(|(i, _)| i == id)?;
        self.0.remove(i).map(|(_, s)| s)
    }
    pub fn contains(&self, id: &SessionId) -> bool {
        self.0.iter().any(|(i, _)| i == id)
    }
}

/// Answer of the queue gate: may a queued session of this profile start now?
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueGate {
    Go,
    /// Not now (for example a plan limit is reached). The session stays queued and is looked
    /// at again on the next pass; nothing waits for `until` (epoch s, informational).
    Wait {
        until: Option<i64>,
        why: String,
    },
}

/// `(config, profile, now)`. Must return at once (a read, never a sleep).
pub type QueueGateFn = dyn Fn(&neil_core::config::Config, &str, i64) -> QueueGate + Send + Sync;

/// How many queued sessions may start now.
pub fn admit(running: usize, max: usize) -> usize {
    max.saturating_sub(running)
}
