//! Built-in `[[state]]` and `[[attention]]` rules (`defaults.toml`, parsed through the normal
//! config loader so they stay validated). They apply only where the effective config defines
//! none of that kind; see [`with_default_rules`].

use super::{Attention, Config, StateRule, load_str};

const SRC: &str = include_str!("defaults.toml");

fn parsed() -> Config {
    load_str(SRC).expect("built-in defaults.toml is valid")
}

pub fn default_states() -> Vec<StateRule> {
    parsed().state
}

pub fn default_attention() -> Vec<Attention> {
    parsed().attention
}

/// `cfg` with the built-in states filled in if it has none, and the built-in attention
/// rules if it has none. A config that defines either is left exactly as it is.
pub fn with_default_rules(cfg: &Config) -> std::borrow::Cow<'_, Config> {
    if !cfg.state.is_empty() && !cfg.attention.is_empty() {
        return std::borrow::Cow::Borrowed(cfg);
    }
    let mut c = cfg.clone();
    let d = parsed();
    if c.state.is_empty() {
        c.state = d.state;
    }
    if c.attention.is_empty() {
        c.attention = d.attention;
    }
    std::borrow::Cow::Owned(c)
}
