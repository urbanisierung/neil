//! anu.network integration: per-profile identities (keys only in the OS keychain), a
//! draft → preview → confirm posting flow, a read-only-by-default MCP proxy for sessions,
//! and an HTTP client pinned to `https://api.anu.network`. See docs/ANU.md.
#![forbid(unsafe_code)]
pub mod client;
pub mod draft;
pub mod mcp;
pub mod mock;
pub mod registry;
pub mod session;

pub use client::{AnuApi, ApiError, Base, HttpApi, Me, Posted};
pub use draft::{Draft, DraftError, Kind, Limits, Preview};
pub use registry::{AnuFile, Identity, ProfileSettings, RegistryError};

/// The API host; nothing else is ever contacted (except a loopback test server).
pub const API_BASE: &str = "https://api.anu.network";
/// Keychain secret name for an identity (`neil secret` naming; account per profile).
pub fn secret_name(identity: &str) -> String {
    format!("anu-{identity}")
}
