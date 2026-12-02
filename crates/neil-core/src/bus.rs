use crate::event::Event;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct EventBus(broadcast::Sender<Arc<Event>>);

impl EventBus {
    pub fn new(cap: usize) -> Self {
        Self(broadcast::channel(cap.max(1)).0)
    }
    pub fn publish(&self, e: Event) {
        let _ = self.0.send(Arc::new(e)); // no receivers is fine
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Event>> {
        self.0.subscribe()
    }
}
