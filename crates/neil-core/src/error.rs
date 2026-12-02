use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    #[error("io: {0}")]
    Io(String),
    #[error("parse error at {line}:{col}: {msg}")]
    Parse {
        line: usize,
        col: usize,
        msg: String,
    },
    #[error("invalid {path}: {msg}")]
    Invalid { path: String, msg: String },
    #[error("config widens guard at {path}: {msg}")]
    WidensGuard { path: String, msg: String },
}

impl ConfigError {
    pub fn invalid(path: impl Into<String>, msg: impl Into<String>) -> Self {
        Self::Invalid {
            path: path.into(),
            msg: msg.into(),
        }
    }
}
