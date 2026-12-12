//! Accounts (docs/design/tui/03-plan.md, 6.3): a name plus the folders of a Claude login (and
//! optionally a `gh` login). An account is a configured profile (`[profiles.<name>]`); this
//! module is the account-shaped view on it.
//!
//! Neil never reads a token or a credential file. Whether a login works is asked of the CLI
//! itself (`claude auth status --json`, [`crate::onboard::detect::claude_login`]), run with
//! exactly the account's environment ([`spawn_env`]).
use crate::config::{
    Config,
    profile::{DEFAULT_PROFILE, expand_home, profile, profile_names},
};
use crate::onboard::{detect::Login, probe::Probe};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    /// What lists show (`label`, else the name).
    pub label: String,
    /// `CLAUDE_CONFIG_DIR` of the login (`None`: claude's default folder).
    pub claude_config_dir: Option<PathBuf>,
    /// `GH_CONFIG_DIR` of the `gh` login (`None`: gh's default).
    pub gh_config_dir: Option<PathBuf>,
    /// The `claude` program.
    pub claude_bin: String,
    /// Repository patterns the account is limited to (`None`: all).
    pub repos: Option<Vec<String>>,
}

/// Every configured account, by name (the implicit `default` when none is configured).
pub fn list(cfg: &Config, home: Option<&Path>) -> Vec<Account> {
    profile_names(cfg)
        .into_iter()
        .filter_map(|n| {
            let p = profile(cfg, &n)?;
            Some(Account {
                label: p.display_label(&n).to_string(),
                claude_config_dir: p.claude_config_dir.as_deref().map(|d| expand_home(d, home)),
                gh_config_dir: p.gh_config_dir.as_deref().map(|d| expand_home(d, home)),
                claude_bin: p.claude_bin(cfg).to_string(),
                repos: p.repos.clone(),
                name: n,
            })
        })
        .collect()
}

/// Variables an account's spawned commands get on top of the scrubbed inherited set: the
/// profile's own (`CLAUDE_CONFIG_DIR`, `HOME`) plus `GH_CONFIG_DIR` when set. Paths only.
pub fn spawn_env(cfg: &Config, name: &str, home: Option<&Path>) -> Vec<(String, String)> {
    let Some(p) = profile(cfg, name) else {
        return vec![];
    };
    let mut v = p.launch_env(home);
    if let Some(g) = &p.gh_config_dir {
        v.push((
            "GH_CONFIG_DIR".into(),
            expand_home(g, home).to_string_lossy().into_owned(),
        ));
    }
    v
}

/// The account a new activity on `repo` runs under: the local per-repository choice
/// (`overrides`, from storage), else the one account whose `repos` names the repository
/// exactly, else the one whose `repos` names its owner (`owner/*`), else `active`.
pub fn default_for_repo(
    cfg: &Config,
    overrides: &[(String, String)],
    repo: Option<&str>,
    active: &str,
) -> String {
    let Some(repo) = repo.map(|r| r.trim().to_ascii_lowercase()) else {
        return active.to_string();
    };
    if let Some((_, a)) = overrides
        .iter()
        .find(|(r, _)| r.eq_ignore_ascii_case(&repo))
        && profile(cfg, a).is_some()
    {
        return a.clone();
    }
    let owner = repo.split_once('/').map(|(o, _)| format!("{o}/*"));
    let one = |hit: &dyn Fn(&str) -> bool| {
        let mut it = cfg.profiles.iter().filter(|(_, p)| {
            p.repos
                .as_deref()
                .is_some_and(|v| v.iter().any(|x| hit(&x.to_ascii_lowercase())))
        });
        match (it.next(), it.next()) {
            (Some((n, _)), None) => Some(n.clone()),
            _ => None,
        }
    };
    one(&|x| x == repo)
        .or_else(|| one(&|x| Some(x) == owner.as_deref()))
        .unwrap_or_else(|| active.to_string())
}

/// Whether the account is signed in, asked of its own `claude` (never a file read: a missing
/// answer stays [`Login::Unknown`] unless the CLI's login file exists).
pub fn auth_status(
    probe: &dyn Probe,
    cfg: &Config,
    name: &str,
    home: Option<&Path>,
    inherited: impl IntoIterator<Item = (String, String)>,
    timeout: Duration,
) -> Login {
    let Some(a) = list(cfg, home).into_iter().find(|a| a.name == name) else {
        return Login::Unknown;
    };
    let env = crate::config::profile::process_env(inherited, &spawn_env(cfg, name, home), &[]);
    let dir = a.claude_config_dir.clone().unwrap_or_else(|| {
        home.map(|h| h.join(".claude"))
            .unwrap_or_else(|| PathBuf::from(".claude"))
    });
    crate::onboard::detect::claude_login(
        probe,
        Path::new(&a.claude_bin),
        Some(&env),
        None,
        &dir,
        timeout,
    )
}

/// `DEFAULT_PROFILE` re-exported for callers naming the implicit account.
pub const DEFAULT_ACCOUNT: &str = DEFAULT_PROFILE;

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(s: &str) -> Config {
        toml::from_str(s).unwrap()
    }

    const TWO: &str = r#"
[profiles.work]
label = "Work"
claude_config_dir = "~/.claude-work"
gh_config_dir = "~/.gh-work"
repos = ["acme/*"]
[profiles.home]
repos = ["me/site", "acme/blog"]
"#;

    #[test]
    fn lists_accounts_with_folders() {
        let c = cfg(TWO);
        let a = list(&c, Some(Path::new("/h")));
        assert_eq!(a.len(), 2);
        let w = a.iter().find(|a| a.name == "work").unwrap();
        assert_eq!(w.label, "Work");
        assert_eq!(
            w.claude_config_dir.as_deref(),
            Some(Path::new("/h/.claude-work"))
        );
        assert_eq!(w.gh_config_dir.as_deref(), Some(Path::new("/h/.gh-work")));
        assert_eq!(list(&cfg(""), None)[0].name, DEFAULT_ACCOUNT);
    }

    #[test]
    fn spawn_env_is_paths_only() {
        let c = cfg(TWO);
        let e = spawn_env(&c, "work", Some(Path::new("/h")));
        assert!(e.contains(&("CLAUDE_CONFIG_DIR".into(), "/h/.claude-work".into())));
        assert!(e.contains(&("GH_CONFIG_DIR".into(), "/h/.gh-work".into())));
        assert!(
            e.iter()
                .all(|(k, _)| !k.contains("TOKEN") && !k.contains("KEY"))
        );
        assert!(spawn_env(&c, "nope", None).is_empty());
    }

    #[test]
    fn repo_default_order() {
        let c = cfg(TWO);
        let d = |o: &[(String, String)], r| default_for_repo(&c, o, r, "home");
        assert_eq!(d(&[], Some("acme/api")), "work");
        assert_eq!(d(&[], Some("ACME/blog")), "home", "exact beats owner");
        assert_eq!(d(&[], Some("other/x")), "home");
        assert_eq!(d(&[], None), "home");
        let o = [("acme/api".to_string(), "home".to_string())];
        assert_eq!(d(&o, Some("acme/api")), "home");
        let bad = [("acme/api".to_string(), "ghost".to_string())];
        assert_eq!(
            d(&bad, Some("acme/api")),
            "work",
            "an unknown override is ignored"
        );
    }

    struct P {
        answer: Option<&'static str>,
        seen: std::sync::Mutex<Vec<(String, String)>>,
    }
    impl Probe for P {
        fn env(&self, _: &str) -> Option<String> {
            None
        }
        fn is_file(&self, _: &Path) -> bool {
            false
        }
        fn is_dir(&self, _: &Path) -> bool {
            false
        }
        fn read_dir_names(&self, _: &Path, _: usize) -> Vec<String> {
            vec![]
        }
        fn which(&self, _: &str) -> Option<PathBuf> {
            None
        }
        fn run(&self, _: &Path, _: &[&str], _: Duration) -> Option<(i32, String)> {
            None
        }
        fn run_with(
            &self,
            _: &Path,
            args: &[&str],
            env: Option<&[(String, String)]>,
            _: Option<&Path>,
            _: Duration,
        ) -> Option<(i32, String)> {
            assert_eq!(args, ["auth", "status", "--json"]);
            *self.seen.lock().unwrap() = env.unwrap_or_default().to_vec();
            self.answer.map(|a| (0, a.to_string()))
        }
    }

    #[test]
    fn auth_status_asks_the_cli_with_the_accounts_env() {
        let c = cfg(TWO);
        let p = P {
            answer: Some(r#"{"loggedIn": true, "authMethod": "claude.ai"}"#),
            seen: Default::default(),
        };
        let inherited = [
            ("PATH".to_string(), "/bin".to_string()),
            ("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "demo".to_string()),
        ];
        let s = auth_status(
            &p,
            &c,
            "work",
            Some(Path::new("/h")),
            inherited,
            Duration::from_secs(1),
        );
        assert_eq!(s, Login::Present);
        let env = p.seen.lock().unwrap().clone();
        assert!(env.contains(&("CLAUDE_CONFIG_DIR".into(), "/h/.claude-work".into())));
        assert!(
            !env.iter().any(|(k, _)| k.starts_with("CLAUDE_CODE")),
            "login vars scrubbed"
        );
        let p = P {
            answer: Some(r#"{"loggedIn": false}"#),
            seen: Default::default(),
        };
        assert_eq!(
            auth_status(&p, &c, "home", None, [], Duration::from_secs(1)),
            Login::Absent
        );
        let p = P {
            answer: None,
            seen: Default::default(),
        };
        assert_eq!(
            auth_status(&p, &c, "home", None, [], Duration::from_secs(1)),
            Login::Unknown
        );
    }
}
