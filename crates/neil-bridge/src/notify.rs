use crate::bridge::*;
use async_trait::async_trait;
use neil_runner::Redactor;
use tokio::sync::mpsc;

/// Desktop notification (feature `os-notify`); otherwise a no-op.
#[derive(Default)]
pub struct OsNotifyBridge {
    redactor: Redactor,
}

impl OsNotifyBridge {
    pub fn new(redactor: Redactor) -> Self {
        Self { redactor }
    }
}

#[async_trait]
impl CommBridge for OsNotifyBridge {
    fn name(&self) -> &'static str {
        "os"
    }
    fn local(&self) -> bool {
        true
    }
    async fn notify(&self, m: &Outbound) -> Result<Option<String>, BridgeError> {
        let body = match &m.detail {
            Some(d) => format!("{}\n{d}", m.text),
            None => m.text.clone(),
        };
        let (title, text) = (self.redactor.redact(&m.title), self.redactor.redact(&body));
        #[cfg(feature = "os-notify")]
        notify_rust::Notification::new()
            .summary(&title)
            .body(&text)
            .show()
            .map_err(|e| BridgeError::Transport(e.to_string()))?;
        #[cfg(not(feature = "os-notify"))]
        let _ = (title, text);
        Ok(None)
    }
    async fn inbound(&self) -> Option<mpsc::Receiver<Inbound>> {
        None
    }
}
