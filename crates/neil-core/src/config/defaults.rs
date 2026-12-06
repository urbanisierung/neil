//! Built-in `[[state]]` and `[[attention]]` rules (`defaults.toml`, parsed through the normal
//! config loader so they stay validated). They apply only where the effective config defines
//! none of that kind; see [`with_default_rules`].

use super::{Attention, Config, StateRule, load_str};
use std::borrow::Cow;
use std::sync::LazyLock;

const SRC: &str = include_str!("defaults.toml");

/// Parsed and validated once per process.
static PARSED: LazyLock<Config> =
    LazyLock::new(|| load_str(SRC).expect("built-in defaults.toml is valid"));

pub fn default_states() -> Vec<StateRule> {
    PARSED.state.clone()
}

pub fn default_attention() -> Vec<Attention> {
    PARSED.attention.clone()
}

/// Built-in states of cloud sessions; added to any config that does not define that name.
pub const CLOUD_STATES: [&str; 12] = [
    "in_cloud",
    "discovered",
    "cloud_active",
    "cloud_quiet",
    "cloud_stale",
    "cloud_done",
    "cloud_busy",
    "cloud_idle",
    "cloud_waiting",
    "cloud_failed",
    "cloud_unknown",
    "cloud_pr",
];

/// The effective state list of `cfg`: its own, with the built-in states filled in if it
/// has none, and the built-in cloud states ([`CLOUD_STATES`]) it does not define by name
/// appended. Borrowed when nothing is added.
pub fn effective_states(cfg: &Config) -> Cow<'_, [StateRule]> {
    if cfg.state.is_empty() {
        return Cow::Borrowed(&PARSED.state);
    }
    let missing = |n: &str| !cfg.state.iter().any(|s| s.name == n);
    if !CLOUD_STATES.iter().any(|n| missing(n)) {
        return Cow::Borrowed(&cfg.state);
    }
    let mut v = cfg.state.clone();
    v.extend(
        PARSED
            .state
            .iter()
            .filter(|s| CLOUD_STATES.contains(&s.name.as_str()) && missing(&s.name))
            .cloned(),
    );
    Cow::Owned(v)
}

/// The effective attention rules of `cfg`: its own, or the built-in ones if it has none.
pub fn effective_attention(cfg: &Config) -> Cow<'_, [Attention]> {
    if cfg.attention.is_empty() {
        Cow::Borrowed(&PARSED.attention)
    } else {
        Cow::Borrowed(&cfg.attention)
    }
}

/// `cfg` with the built-in states filled in if it has none, and the built-in attention
/// rules if it has none. A config that defines either keeps its rules, except that the
/// built-in cloud states ([`CLOUD_STATES`]) it does not define by name are appended.
pub fn with_default_rules(cfg: &Config) -> Cow<'_, Config> {
    let (st, at) = (effective_states(cfg), effective_attention(cfg));
    if matches!((&st, &at), (Cow::Borrowed(_), Cow::Borrowed(_)))
        && std::ptr::eq(st.as_ptr(), cfg.state.as_ptr())
        && std::ptr::eq(at.as_ptr(), cfg.attention.as_ptr())
    {
        return Cow::Borrowed(cfg);
    }
    let mut c = cfg.clone();
    c.state = st.into_owned();
    c.attention = at.into_owned();
    Cow::Owned(c)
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
        assert_eq!(d("cloud_quiet").light, crate::Light::Grey);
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
    fn cloud_waiting_is_red_and_needs_you() {
        let d = |n: &str| default_states().into_iter().find(|s| s.name == n).unwrap();
        assert_eq!(d("cloud_waiting").light, crate::Light::Red);
        assert!(
            default_attention()
                .iter()
                .any(|a| a.name == "needs_me" && a.when.contains("cloud_waiting"))
        );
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
