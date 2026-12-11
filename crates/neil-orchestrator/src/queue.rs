use neil_backend::SpawnSpec;
use neil_core::SessionId;
use std::collections::{BTreeSet, VecDeque};

/// FIFO of sessions waiting for a slot.
#[derive(Default)]
pub struct SpawnQueue {
    q: VecDeque<(SessionId, SpawnSpec)>,
    /// Sessions a schedule, workflow or subscription started (the forecast may hold them;
    /// a start by hand is never held by a forecast).
    unattended: BTreeSet<SessionId>,
}

impl SpawnQueue {
    pub fn push(&mut self, id: SessionId, spec: SpawnSpec) {
        self.q.push_back((id, spec));
    }
    /// [`Self::push`] for a start nobody typed: a soft hold (the forecast) applies to it.
    pub fn push_unattended(&mut self, id: SessionId, spec: SpawnSpec) {
        self.unattended.insert(id.clone());
        self.push(id, spec);
    }
    pub fn pop(&mut self) -> Option<(SessionId, SpawnSpec)> {
        let x = self.q.pop_front();
        if let Some((i, _)) = &x {
            self.unattended.remove(i);
        }
        x
    }
    pub fn len(&self) -> usize {
        self.q.len()
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn remove(&mut self, id: &SessionId) -> bool {
        let n = self.q.len();
        self.q.retain(|(i, _)| i != id);
        self.unattended.remove(id);
        n != self.q.len()
    }
    /// Distinct profiles of the queued sessions.
    pub fn profiles(&self) -> Vec<String> {
        let mut v: Vec<String> = vec![];
        for (_, s) in &self.q {
            if !v.contains(&s.profile) {
                v.push(s.profile.clone());
            }
        }
        v
    }
    /// First session (FIFO) whose profile is not in `blocked`; the others keep their place.
    pub fn pop_unblocked(&mut self, blocked: &[String]) -> Option<(SessionId, SpawnSpec)> {
        self.pop_startable(blocked, &[])
    }
    /// First session (FIFO) that may start: its profile is not in `hard` (a limit is
    /// reached), and, when nobody typed the start, not in `soft` (the forecast holds it).
    pub fn pop_startable(
        &mut self,
        hard: &[String],
        soft: &[String],
    ) -> Option<(SessionId, SpawnSpec)> {
        let i = self.q.iter().position(|(id, s)| {
            !hard.contains(&s.profile)
                && !(soft.contains(&s.profile) && self.unattended.contains(id))
        })?;
        let x = self.q.remove(i);
        if let Some((id, _)) = &x {
            self.unattended.remove(id);
        }
        x
    }
    /// Takes session `id` out of the queue, wherever it waits.
    pub fn take(&mut self, id: &SessionId) -> Option<SpawnSpec> {
        let i = self.q.iter().position(|(i, _)| i == id)?;
        self.unattended.remove(id);
        self.q.remove(i).map(|(_, s)| s)
    }
    pub fn contains(&self, id: &SessionId) -> bool {
        self.q.iter().any(|(i, _)| i == id)
    }
}

/// The `why` of a hold that comes from the forecast (the row reads `queued: limit forecast`).
pub const WHY_FORECAST: &str = "limit forecast";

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
