use crate::bridge::*;
use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// Records notifications; inbound messages are injected through the sender.
#[derive(Clone)]
pub struct MockBridge {
    name: &'static str,
    local: bool,
    sent: Arc<Mutex<Vec<Outbound>>>,
    rx: Arc<Mutex<Option<mpsc::Receiver<Inbound>>>>,
    tx: mpsc::Sender<Inbound>,
}

impl MockBridge {
    pub fn new(name: &'static str) -> Self {
        let (tx, rx) = mpsc::channel(64);
        Self {
            name,
            local: false,
            sent: Arc::default(),
            rx: Arc::new(Mutex::new(Some(rx))),
            tx,
        }
    }
    /// Like [`CommBridge::local`] bridges (the desktop notification): no thread id.
    pub fn local(name: &'static str) -> Self {
        Self {
            local: true,
            ..Self::new(name)
        }
    }
    pub fn sent(&self) -> Vec<Outbound> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn injector(&self) -> mpsc::Sender<Inbound> {
        self.tx.clone()
    }
}

#[async_trait]
impl CommBridge for MockBridge {
    fn name(&self) -> &'static str {
        self.name
    }
    fn local(&self) -> bool {
        self.local
    }
    async fn notify(&self, m: &Outbound) -> Result<Option<String>, BridgeError> {
        let mut g = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        g.push(m.clone());
        Ok((!self.local).then(|| format!("mock-{}", g.len())))
    }
    async fn inbound(&self) -> Option<mpsc::Receiver<Inbound>> {
        self.rx.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}
