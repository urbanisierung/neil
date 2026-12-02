use crate::ids::SessionId;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: i64,
    pub session_id: SessionId,
    pub ts: OffsetDateTime,
    pub kind: String,
    pub data: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewEvent {
    pub session_id: SessionId,
    pub kind: String,
    pub data: serde_json::Value,
}
