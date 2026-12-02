use crate::board::SessionView;
use neil_core::config::Config;

/// Pick the placement rule with lowest `order` (ties by key); none → single "all" group.
pub fn rule(cfg: &Config) -> Option<(&str, &neil_core::config::Group)> {
    cfg.group
        .iter()
        .min_by_key(|(k, g)| (g.order, k.as_str()))
        .map(|(k, g)| (k.as_str(), g))
}

pub fn key_of(by: &str, s: &SessionView) -> String {
    match by {
        "repo" => s.facts.repo.clone(),
        "state" => Some(s.facts.state.clone()),
        "light" => Some(s.facts.light.to_string()),
        "status" => Some(s.facts.status.clone()),
        "profile" => Some(s.profile.clone()).filter(|p| !p.is_empty()),
        _ => None,
    }
    .unwrap_or_else(|| "(none)".into())
}

pub fn title(g: &neil_core::config::Group, key: &str) -> String {
    if g.title.is_empty() {
        key.to_string()
    } else {
        g.title.replace(&format!("{{{}}}", g.by), key)
    }
}
