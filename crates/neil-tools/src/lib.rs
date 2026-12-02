//! Tool registry: user-registered CLIs (gh, kubectl, psql, scripts…) that neil points
//! Claude sessions at. Pure parts (registry, patterns, generated Claude config, MCP
//! protocol) plus a process runner with a cleared environment.
#![forbid(unsafe_code)]
pub mod claude;
pub mod mcp;
pub mod pattern;
pub mod registry;
pub mod run;

pub use pattern::{ArgPattern, Verdict};
pub use registry::{EnvRef, Expose, Registry, RegistryError, ToolDef, ToolEnv};
pub use run::{ResolvedEnv, SecretSource, ToolOutput};
