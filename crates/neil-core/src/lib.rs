#![forbid(unsafe_code)]
pub mod activity;
pub mod bus;
pub mod capabilities;
pub mod claude_ai;
pub mod cloud_api;
pub mod cloud_discovery;
pub mod cloud_hook;
pub mod config;
pub mod deeplink;
pub mod diary;
pub mod error;
pub mod event;
pub mod ids;
pub mod integrations;
pub mod ledger;
pub mod light;
pub mod limits;
pub mod local;
pub mod notify_rt;
pub mod onboard;
pub mod prompt;

pub use bus::EventBus;
pub use error::{ConfigError, Located};
pub use event::{Event, NewEvent};
pub use ids::{EnvId, PrRef, RepoSlug, SessionId};
pub use light::{Light, LightRank};
pub use local::{Agent, Location, PermissionMode};
