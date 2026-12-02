use std::path::PathBuf;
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

/// A config problem with where it was found. `Display` is `file:line:col: message`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub col: Option<usize>,
    pub err: ConfigError,
}

impl std::fmt::Display for Located {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(p) = &self.file {
            write!(f, "{}:", p.display())?;
            if let Some(l) = self.line {
                write!(f, "{l}:")?;
                if let Some(c) = self.col {
                    write!(f, "{c}:")?;
                }
            }
            write!(f, " ")?;
        }
        match &self.err {
            // Position is already in the prefix.
            ConfigError::Parse { msg, .. } => write!(f, "{msg}"),
            e => write!(f, "{e}"),
        }
    }
}
