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

/// Built-in states of cloud sessions; added to any config that does not define that name.
pub const CLOUD_STATES: [&str; 9] = [
    "in_cloud",
    "discovered",
    "cloud_active",
    "cloud_quiet",
    "cloud_stale",
    "cloud_done",
    "cloud_busy",
    "cloud_idle",
    "cloud_pr",
];

/// `cfg` with the built-in states filled in if it has none, and the built-in attention
/// rules if it has none. A config that defines either keeps its rules, except that the
/// built-in cloud states ([`CLOUD_STATES`]) it does not define by name are appended.
pub fn with_default_rules(cfg: &Config) -> std::borrow::Cow<'_, Config> {
    let missing = |c: &Config, n: &str| !c.state.iter().any(|s| s.name == n);
    let need_cloud = !cfg.state.is_empty() && CLOUD_STATES.iter().any(|n| missing(cfg, n));
    if !cfg.state.is_empty() && !cfg.attention.is_empty() && !need_cloud {
        return std::borrow::Cow::Borrowed(cfg);
    }
    let mut c = cfg.clone();
    let d = parsed();
    if c.attention.is_empty() {
        c.attention = d.attention;
    }
    if c.state.is_empty() {
        c.state = d.state;
    } else {
        let have = c.clone();
        c.state.extend(
            d.state
                .into_iter()
                .filter(|s| CLOUD_STATES.contains(&s.name.as_str()) && missing(&have, &s.name)),
        );
    }
    std::borrow::Cow::Owned(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_gets_every_default_state() {
        let base = Config::default();
        let c = with_default_rules(&base);
        assert_eq!(c.state, default_states());
        for n in CLOUD_STATES {
            assert!(c.state.iter().any(|s| s.name == n), "{n}");
        }
        let d = |n: &str| default_states().into_iter().find(|s| s.name == n).unwrap();
        assert_eq!(d("discovered").light, crate::Light::Grey);
        assert_eq!(d("cloud_quiet").light, crate::Light::Blue);
        assert_eq!(d("cloud_stale").light, crate::Light::Grey);
        assert_eq!(d("cloud_done").light, crate::Light::Grey);
    }

    #[test]
    fn custom_states_still_get_the_missing_cloud_states_only() {
        let cfg = load_str(
            "[[state]]\nname = \"mine\"\nlight = \"red\"\nenter = 'event.kind == \"x\"'\n\
             [[state]]\nname = \"cloud_stale\"\nlight = \"yellow\"\nenter = 'event.kind == \"y\"'\n",
        )
        .unwrap();
        let c = with_default_rules(&cfg);
        assert_eq!(c.state[0].name, "mine");
        let n = |name: &str| c.state.iter().filter(|s| s.name == name).count();
        assert_eq!(n("cloud_stale"), 1, "the config's own wins");
        assert_eq!(
            c.state
                .iter()
                .find(|s| s.name == "cloud_stale")
                .unwrap()
                .light,
            crate::Light::Yellow
        );
        for name in CLOUD_STATES {
            assert_eq!(n(name), 1, "{name}");
        }
        assert_eq!(n("done"), 0, "non-cloud built-ins are not added");
        // attention still comes from the defaults
        assert_eq!(c.attention, default_attention());
    }

    #[test]
    fn complete_config_is_borrowed() {
        let mut cfg = Config::default();
        cfg.state = with_default_rules(&cfg).state.clone();
        cfg.attention = default_attention();
        assert!(matches!(
            with_default_rules(&cfg),
            std::borrow::Cow::Borrowed(_)
        ));
    }
}
