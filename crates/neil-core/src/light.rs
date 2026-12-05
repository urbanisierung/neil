use crate::error::ConfigError;
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Light {
    Red,
    Blue,
    Yellow,
    Unknown,
    Pending,
    Green,
    Grey,
}

impl Light {
    pub const ALL: [Light; 7] = [
        Light::Red,
        Light::Blue,
        Light::Yellow,
        Light::Unknown,
        Light::Pending,
        Light::Green,
        Light::Grey,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Light::Red => "red",
            Light::Blue => "blue",
            Light::Yellow => "yellow",
            Light::Unknown => "unknown",
            Light::Pending => "pending",
            Light::Green => "green",
            Light::Grey => "grey",
        }
    }
}
impl fmt::Display for Light {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
impl FromStr for Light {
    type Err = ConfigError;
    fn from_str(s: &str) -> Result<Self, ConfigError> {
        Light::ALL
            .into_iter()
            .find(|l| l.as_str() == s)
            .ok_or_else(|| ConfigError::invalid("light", format!("unknown light {s:?}")))
    }
}

/// Worst → best ordering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LightRank([Light; 7]);

impl LightRank {
    pub fn default_rank() -> Self {
        Self(Light::ALL)
    }
    pub fn from_config(order: &[Light]) -> Result<Self, ConfigError> {
        let arr: [Light; 7] = order
            .try_into()
            .map_err(|_| ConfigError::invalid("light.rank", "must list all 7 lights"))?;
        for l in Light::ALL {
            if arr.iter().filter(|x| **x == l).count() != 1 {
                return Err(ConfigError::invalid(
                    "light.rank",
                    format!("not a permutation ({l})"),
                ));
            }
        }
        Ok(Self(arr))
    }
    fn pos(&self, l: Light) -> usize {
        self.0.iter().position(|x| *x == l).unwrap_or(usize::MAX)
    }
    pub fn worst(&self, it: impl IntoIterator<Item = Light>) -> Light {
        it.into_iter()
            .min_by_key(|l| self.pos(*l))
            .unwrap_or(Light::Grey)
    }
}
