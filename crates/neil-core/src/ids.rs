use crate::error::ConfigError;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

macro_rules! string_id {
    ($n:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $n(String);
        impl $n {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl fmt::Display for $n {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl FromStr for $n {
            type Err = ConfigError;
            fn from_str(s: &str) -> Result<Self, ConfigError> {
                if s.is_empty() {
                    return Err(ConfigError::invalid(stringify!($n), "empty id"));
                }
                Ok(Self(s.to_string()))
            }
        }
    };
}
string_id!(SessionId);
string_id!(EnvId);

impl SessionId {
    pub fn new() -> Self {
        Self(uuid::Uuid::now_v7().to_string())
    }
}
impl Default for SessionId {
    fn default() -> Self {
        Self::new()
    }
}

/// "owner/name", validated.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct RepoSlug(String);

impl RepoSlug {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Display for RepoSlug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl FromStr for RepoSlug {
    type Err = ConfigError;
    fn from_str(s: &str) -> Result<Self, ConfigError> {
        let ok = |p: &str| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && !p.starts_with('-')
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        match s.split_once('/') {
            Some((o, n)) if ok(o) && ok(n) => Ok(Self(s.to_string())),
            _ => Err(ConfigError::invalid(
                "repo slug",
                format!("expected owner/name, got {s:?}"),
            )),
        }
    }
}
#[cfg(feature = "schema")]
impl schemars::JsonSchema for RepoSlug {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "RepoSlug".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "A GitHub repository as `owner/name`.",
            "pattern": "^[A-Za-z0-9._][A-Za-z0-9._-]*/[A-Za-z0-9._][A-Za-z0-9._-]*$",
            "examples": ["acme/api"]
        })
    }
}
impl<'de> Deserialize<'de> for RepoSlug {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrRef {
    pub repo: RepoSlug,
    pub number: u64,
}

#[cfg(test)]
mod repo_slug_tests {
    use super::RepoSlug;

    #[test]
    fn rejects_leading_dash() {
        assert!("-o/repo".parse::<RepoSlug>().is_err());
        assert!("org/--force".parse::<RepoSlug>().is_err());
        assert!("org/repo-x".parse::<RepoSlug>().is_ok());
    }
}
