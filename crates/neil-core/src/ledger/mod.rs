//! Ledger: token usage read from Claude Code transcripts, prices and USD estimates
//! (docs/design/hub-plan-3.md §4.2). Pure functions; storage lives in `neil-storage`.
//!
//! Only counters and ids are read from a transcript: the text of a message is never parsed
//! into any type here.
pub mod agents;
pub mod estimate;
pub mod parse;
pub mod paths;
pub mod prices;
#[cfg(test)]
mod tests;

/// Token counters of one message or a sum of messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
}
