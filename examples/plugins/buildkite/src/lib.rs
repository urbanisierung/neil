//! neil connector plugin `buildkite` (API v2). All parsing and mapping is in [`logic`] (plain
//! Rust, unit tested natively); the wasm bindings are only built for wasm32.
pub mod logic;
#[cfg(target_arch = "wasm32")]
mod plugin;
