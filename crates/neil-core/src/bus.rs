use crate::event::Event;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Kinds a late subscriber must still learn (B31): app-level news that is published once,
/// often right after start, before the window has subscribed. The bus keeps the newest
/// event of each; [`EventBus::retained`] reads them back.
pub const RETAINED_KINDS: [&str; 2] = ["storage.degraded", "detect.untested_version"];

#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Arc<Event>>,
    /// The newest event of each of [`RETAINED_KINDS`], in the order first seen.
    kept: Arc<Mutex<Vec<Arc<Event>>>>,
}

impl EventBus {
    pub fn new(cap: usize) -> Self {
        Self {
            tx: broadcast::channel(cap.max(1)).0,
            kept: Arc::default(),
        }
    }
    pub fn publish(&self, e: Event) {
        let e = Arc::new(e);
        if RETAINED_KINDS.contains(&e.kind.as_str()) {
            // A poisoned lock only means a panic elsewhere held it: the list is still whole.
            let mut kept = self.kept.lock().unwrap_or_else(|p| p.into_inner());
            match kept.iter_mut().find(|k| k.kind == e.kind) {
                Some(k) => *k = e.clone(),
                None => kept.push(e.clone()),
            }
        }
        let _ = self.tx.send(e); // no receivers is fine
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Event>> {
        self.tx.subscribe()
    }
    /// The newest event of each retained kind published so far (see [`RETAINED_KINDS`]).
    /// Read it after [`subscribe`](Self::subscribe), and again after a lag: an event of
    /// these kinds is then never missed (it may be seen twice; readers are idempotent).
    pub fn retained(&self) -> Vec<Arc<Event>> {
        self.kept.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, n: i64) -> Event {
        Event {
            id: n,
            session_id: crate::SessionId::new(),
            ts: time::OffsetDateTime::UNIX_EPOCH,
            kind: kind.into(),
            data: serde_json::json!({}),
        }
    }

    #[test]
    fn a_late_subscriber_reads_the_retained_kinds_back() {
        let bus = EventBus::new(4);
        bus.publish(ev("storage.degraded", 1));
        bus.publish(ev("session.output", 2));
        bus.publish(ev("detect.untested_version", 3));
        bus.publish(ev("detect.untested_version", 4));
        let mut rx = bus.subscribe();
        assert!(rx.try_recv().is_err(), "a broadcast is not replayed");
        let kept: Vec<_> = bus
            .retained()
            .iter()
            .map(|e| (e.kind.clone(), e.id))
            .collect();
        assert_eq!(
            kept,
            [
                ("storage.degraded".to_string(), 1),
                ("detect.untested_version".to_string(), 4)
            ]
        );
    }
}
