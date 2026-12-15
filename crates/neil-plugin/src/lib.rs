//! Plugin host for neil.
//!
//! A plugin is a WebAssembly component (see `wit/neil-plugin.wit`) plus a
//! `plugin.toml` manifest that names the capabilities it wants. The user grants
//! capabilities explicitly; the grant is bound to the sha256 of the component, so a
//! changed binary loses its grant (fail closed). Plugins run on their own threads,
//! off the UI and orchestrator paths: the app only ever does a non-blocking
//! `try_send` into a bounded queue, and every call into a plugin runs under a fuel
//! and wall-clock (epoch) budget.
#![deny(unsafe_code)]

pub mod broker;
pub mod capability;
#[cfg(feature = "runtime")]
pub mod host;
pub mod install;
pub mod kv;
pub mod manifest;
pub mod registry;
#[cfg(feature = "http")]
pub mod transport;

pub use capability::{Capability, CapabilitySet};
pub use manifest::{
    ActionDecl, ActivityDecl, CommandDecl, EmitDecl, HttpDecl, ManifestError, PluginManifest,
    PollDecl, RuleDecl, SecretDecl, StepDecl,
};
pub use registry::{InstalledPlugin, Registry, RegistryError};

/// The result of one `poll`: the cursor to pass next time and the events emitted
/// (declared kinds, redacted, valid JSON). Nothing is returned if the poll failed.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PollOut {
    pub cursor: Option<String>,
    pub events: Vec<(String, String)>,
}

/// One item of a plugin's `[[activity]]` kind, as `list-items` returned it or a poll
/// reported it (an event of that kind). Strings are redacted and cut by the host; the
/// state is one of Neil's eight words (anything else reads as unknown downstream).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PluginItem {
    pub id: String,
    pub title: String,
    pub state: String,
    pub needs: bool,
    pub text: String,
    pub url: Option<String>,
}
