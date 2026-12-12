//! Which config changes a running app applies in place (see docs/design/setup-status.md,
//! "Applying without restart").
use super::Config;

/// What a running app does with a changed (valid) config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reload {
    /// Nothing differs.
    Same,
    /// Only sections the running app reads at use time (or swaps) differ: apply in place.
    Hot,
    /// These sections are read once at start: the change waits for a restart.
    Restart(Vec<&'static str>),
}

/// Compares the sections only a restart applies: the data dir, what is started once
/// (sources, web, bridges, Narro, backups, the update check), the window's keymap (`bind`,
/// `wizard`) and the runner's write policy. Everything else (the rest of `global`,
/// profiles, repos, environments, rules, views, prompts, notify) is read at use time from
/// the swapped config (`Orchestrator::reload_config`, the notifier, the GUI handle).
pub fn classify(old: &Config, new: &Config) -> Reload {
    if old == new {
        return Reload::Same;
    }
    let restart: Vec<&'static str> = [
        (
            "global.data_dir",
            old.global.data_dir != new.global.data_dir,
        ),
        ("source", old.source != new.source),
        ("subscription", old.subscription != new.subscription),
        ("surface", old.surface != new.surface),
        ("web", old.web != new.web),
        ("bind", old.bind != new.bind),
        ("wizard", old.wizard != new.wizard),
        ("write", old.write != new.write),
        ("bridges", old.bridges != new.bridges),
        ("integrations", old.integrations != new.integrations),
        ("backup", old.backup != new.backup),
        ("notes", old.notes != new.notes),
        ("update", old.update != new.update),
    ]
    .into_iter()
    .filter_map(|(k, d)| d.then_some(k))
    .collect();
    if restart.is_empty() {
        Reload::Hot
    } else {
        Reload::Restart(restart)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::load_str;

    fn cfg(s: &str) -> Config {
        load_str(s).unwrap()
    }

    fn hot(edit: &str) {
        let (a, b) = (Config::default(), cfg(edit));
        assert_ne!(a, b, "{edit}");
        assert_eq!(classify(&a, &b), Reload::Hot, "{edit}");
    }

    fn restart(edit: &str, section: &'static str) {
        let (a, b) = (Config::default(), cfg(edit));
        assert_eq!(classify(&a, &b), Reload::Restart(vec![section]), "{edit}");
    }

    #[test]
    fn same() {
        assert_eq!(
            classify(&Config::default(), &Config::default()),
            Reload::Same
        );
    }

    #[test]
    fn setup_writes_are_hot() {
        hot("[profiles.work]\nwork_dirs = [\"~/src\"]\n");
        hot("[[repos]]\nslug = \"acme/api\"\n");
        hot("[[environments]]\nid = \"prod\"\ncloud_env_id = \"env_1\"\n");
        hot("[global]\ndefault_profile = \"work\"\n[profiles.work]\n");
        hot("[global]\ndefault_environment = \"prod\"\n");
        hot("[global]\nclaude_bin = \"/opt/claude\"\nopencode_bin = \"/opt/oc\"\n");
        hot("[global]\nmax_concurrent_sessions = 9\n");
        hot("[notify]\nsound = false\n");
    }

    #[test]
    fn rules_and_view_sections_are_hot() {
        hot("[thresholds]\nwatchdog_secs = 5\npoll_secs = 9\n");
        hot(
            "[light]\nrank = [\"grey\", \"green\", \"pending\", \"unknown\", \"yellow\", \"blue\", \"red\"]\n",
        );
        hot("[overlay]\nallow = [\"pin\"]\n");
        hot("[prompts]\nbase = \"be brief\"\n");
        hot("[[attention]]\nname = \"x\"\nwhen = \"unread > 0\"\n");
        hot("[[queue]]\nname = \"q\"\nfilter = \"unread > 0\"\n");
        hot("[[state]]\nname = \"s\"\nlight = \"red\"\nenter = \"true\"\n");
    }

    #[test]
    fn started_once_needs_restart() {
        restart("[global]\ndata_dir = \"/elsewhere\"\n", "global.data_dir");
        restart("[[source]]\nid = \"gh\"\nkind = \"github_pr\"\n", "source");
        restart("[surface.web]\nenabled = true\n", "surface");
        restart("[[bind]]\nkey = \"x\"\naction = \"quit\"\n", "bind");
        restart("[update]\nauto = false\n", "update");
        restart("[backup]\nkeep = 2\n", "backup");
        restart("[integrations.narro]\nenabled = true\n", "integrations");
    }

    #[test]
    fn restart_names_every_section_and_wins_over_hot() {
        let b = cfg("[global]\ndata_dir = \"/x\"\nclaude_bin = \"c\"\n[update]\nauto = false\n");
        assert_eq!(
            classify(&Config::default(), &b),
            Reload::Restart(vec!["global.data_dir", "update"])
        );
    }
}
