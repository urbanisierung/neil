//! D1: demo Neil workflows and cloud routines for the Scheduled group (track D).

use anyhow::Result;
use neil_core::SessionId;
use std::collections::HashMap;

/// Seeds the demo rows of the track. Empty until the track lands.
pub fn seed(_db: &neil_storage::Db, _ids: &HashMap<&str, SessionId>, _now: i64) -> Result<()> {
    Ok(())
}
