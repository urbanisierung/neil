//! View-time filter: which stored sessions and PRs the current config lets the UI show.
//!
//! `profiles.<p>.cloud_scope` (cloud rows) and `profiles.<p>.repos` (all rows) are applied
//! to everything read from the database, not only to discovery routing. Rows are hidden,
//! never deleted: when the config changes back, they show again. When `neil.toml` lists
//! repositories (`[[repos]]`, and the `repos` of `[[source]]` entries), a row on any other
//! repository is hidden too, whatever its profile. A row with no repository, or of a profile
//! that is not configured, is otherwise always shown. Built once per config load;
//! [`ScopeFilter::visible`] is a few hash lookups per row.
use crate::config::Config;
use std::collections::{HashMap, HashSet};

/// The current filter, read per pass (it follows a config applied in place).
pub type ScopeFn = std::sync::Arc<dyn Fn() -> std::sync::Arc<ScopeFilter> + Send + Sync>;

/// One compiled pattern list (`owner/*`, `owner/name`, `!` excludes), lowercased.
#[derive(Clone, Debug, Default)]
struct Compiled {
    incl_exact: HashSet<String>,
    incl_owner: HashSet<String>,
    excl_exact: HashSet<String>,
    excl_owner: HashSet<String>,
    /// No include entries: everything not excluded is in.
    only_excl: bool,
}

impl Compiled {
    fn new<S: AsRef<str>>(patterns: &[S]) -> Self {
        let mut c = Compiled::default();
        for p in patterns.iter().map(AsRef::as_ref) {
            let (excl, body) = match p.strip_prefix('!') {
                Some(b) => (true, b),
                None => (false, p),
            };
            let body = body.to_ascii_lowercase();
            let (exact, owner) = if excl {
                (&mut c.excl_exact, &mut c.excl_owner)
            } else {
                (&mut c.incl_exact, &mut c.incl_owner)
            };
            match body.strip_suffix("/*") {
                Some(o) => owner.insert(o.to_string()),
                None => exact.insert(body),
            };
        }
        c.only_excl = c.incl_exact.is_empty() && c.incl_owner.is_empty();
        c
    }

    /// Same answer as [`crate::cloud_discovery::scope_allows`]; `repo` is lowercase.
    fn allows(&self, repo: &str) -> bool {
        let owner = repo.split_once('/').map(|(o, _)| o);
        let hit = |exact: &HashSet<String>, own: &HashSet<String>| {
            exact.contains(repo) || owner.is_some_and(|o| own.contains(o))
        };
        if hit(&self.excl_exact, &self.excl_owner) {
            return false;
        }
        self.only_excl || hit(&self.incl_exact, &self.incl_owner)
    }
}

#[derive(Clone, Debug, Default)]
struct ProfileScope {
    /// `cloud_scope` when set and not empty (empty means all).
    cloud: Option<Compiled>,
    /// `repos` when set; `Some(None)` = an empty list (allows no repository).
    repos: Option<Option<Compiled>>,
}

/// The compiled view filter of one config.
#[derive(Clone, Debug, Default)]
pub struct ScopeFilter {
    profiles: HashMap<String, ProfileScope>,
    /// Some configured profile narrows nothing (or none is configured).
    any_open: bool,
    /// The repositories configured in `neil.toml` (`[[repos]]` slugs and `[[source]].repos`);
    /// `None` when none is listed (then only the profiles narrow).
    configured: Option<Compiled>,
}

impl ScopeFilter {
    pub fn new(cfg: &Config) -> Self {
        let profiles = (cfg.profiles.iter())
            .filter_map(|(name, p)| {
                let cloud = (p.cloud_scope.as_deref())
                    .filter(|v| !v.is_empty())
                    .map(Compiled::new);
                let repos = (p.repos.as_deref()).map(|v| (!v.is_empty()).then(|| Compiled::new(v)));
                (cloud.is_some() || repos.is_some())
                    .then(|| (name.clone(), ProfileScope { cloud, repos }))
            })
            .collect::<HashMap<_, _>>();
        let any_open = cfg.profiles.is_empty() || cfg.profiles.len() > profiles.len();
        let slugs: Vec<String> = (cfg.repos.iter().map(|r| r.slug.to_string()))
            .chain(cfg.source.iter().flat_map(|s| s.repos.iter().cloned()))
            .filter(|s| !s.trim().is_empty())
            .collect();
        let configured = (!slugs.is_empty()).then(|| Compiled::new(&slugs));
        ScopeFilter {
            profiles,
            any_open,
            configured,
        }
    }

    /// A provider of the filter that narrows nothing (tests, one-shot tools).
    pub fn noop_fn() -> ScopeFn {
        // `any_open`: a default filter would hide every repository from `repo_visible`.
        let f = std::sync::Arc::new(ScopeFilter {
            any_open: true,
            ..Default::default()
        });
        std::sync::Arc::new(move || f.clone())
    }

    /// No profile narrows anything: every row is visible.
    pub fn is_noop(&self) -> bool {
        self.profiles.is_empty() && self.configured.is_none()
    }

    /// Does the config let a row of `profile` (in the cloud when `cloud`) on `repo` show?
    pub fn visible(&self, profile: &str, cloud: bool, repo: Option<&str>) -> bool {
        let Some(repo) = repo.map(str::trim).filter(|r| !r.is_empty()) else {
            return true;
        };
        let lower;
        let repo = if repo.bytes().any(|b| b.is_ascii_uppercase()) {
            lower = repo.to_ascii_lowercase();
            lower.as_str()
        } else {
            repo
        };
        if self.configured.as_ref().is_some_and(|c| !c.allows(repo)) {
            return false;
        }
        let Some(s) = self.profiles.get(profile) else {
            return true;
        };
        if cloud && s.cloud.as_ref().is_some_and(|c| !c.allows(repo)) {
            return false;
        }
        match &s.repos {
            None => true,
            Some(None) => false,
            Some(Some(c)) => c.allows(repo),
        }
    }

    /// Whether `repo` is one of the repositories `neil.toml` lists (always, when none is
    /// listed). Discovery adopts nothing outside them (docs/design/tui/03-plan.md, 6.2).
    pub fn configured_allows(&self, repo: &str) -> bool {
        (self.configured.as_ref()).is_none_or(|c| c.allows(&repo.trim().to_ascii_lowercase()))
    }

    /// A row with no profile (a PR found outside Neil's sessions): shown when some profile's
    /// scope lets the repository in, as a cloud row of that profile would be.
    pub fn repo_visible(&self, repo: &str) -> bool {
        if (self.configured.as_ref()).is_some_and(|c| !c.allows(&repo.trim().to_ascii_lowercase()))
        {
            return false;
        }
        self.any_open
            || self
                .profiles
                .keys()
                .any(|p| self.visible(p, true, Some(repo)))
    }

    /// [`Self::visible`] for a stored location string (`"cloud"` / `"local"`).
    pub fn visible_at(&self, profile: &str, location: &str, repo: Option<&str>) -> bool {
        self.visible(profile, location == crate::Location::Cloud.as_str(), repo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(s: &str) -> Config {
        toml::from_str(s).unwrap()
    }

    #[test]
    fn cloud_scope_with_exclude() {
        let f = ScopeFilter::new(&cfg(
            "[profiles.work]\ncloud_scope = [\"acme/*\", \"!acme/secret\"]\n",
        ));
        assert!(f.visible("work", true, Some("acme/api")));
        assert!(f.visible("work", true, Some("ACME/Api")));
        assert!(!f.visible("work", true, Some("acme/secret")));
        assert!(!f.visible("work", true, Some("other/x")));
        // Local rows: cloud_scope does not apply.
        assert!(f.visible("work", false, Some("other/x")));
        // Unknown repo, unknown profile: shown.
        assert!(f.visible("work", true, None));
        assert!(f.visible("gone", true, Some("other/x")));
    }

    #[test]
    fn repos_apply_everywhere_and_match_scope_allows() {
        let f = ScopeFilter::new(&cfg("[profiles.p]\nrepos = [\"!a/b\"]\n"));
        assert!(f.visible("p", false, Some("a/c")));
        assert!(!f.visible("p", false, Some("a/b")));
        let none = ScopeFilter::new(&cfg("[profiles.p]\nrepos = []\n"));
        assert!(!none.visible("p", true, Some("a/c")));
        assert!(none.visible("p", true, None));
        for pats in [vec!["acme/*", "!acme/secret"], vec!["!x/*"], vec!["a/b"]] {
            let c = Compiled::new(&pats);
            for r in ["acme/api", "acme/secret", "x/y", "a/b", "q/r"] {
                assert_eq!(c.allows(r), crate::cloud_discovery::scope_allows(&pats, r));
            }
        }
    }

    #[test]
    fn only_repos_configured_in_neil_toml_show() {
        let f = ScopeFilter::new(&cfg(
            "[[repos]]\nslug = \"acme/api\"\n[[source]]\nid = \"d\"\nkind = \"cloud_discovery\"\nrepos = [\"me/dots\"]\n",
        ));
        assert!(!f.is_noop());
        assert!(f.visible("default", true, Some("acme/api")));
        assert!(f.visible("default", false, Some("ACME/Api")));
        assert!(f.visible("default", true, Some("me/dots")));
        assert!(!f.visible("default", true, Some("other/x")));
        assert!(!f.visible("default", false, Some("acme/web")));
        // No repository known: shown.
        assert!(f.visible("default", true, None));
        assert!(f.repo_visible("acme/api"));
        assert!(!f.repo_visible("other/x"));
        // Nothing listed: nothing narrowed.
        assert!(ScopeFilter::new(&cfg("")).is_noop());
    }

    #[test]
    fn profileless_repo_needs_some_profile_to_allow_it() {
        let f = ScopeFilter::new(&cfg(
            "[profiles.work]\ncloud_scope = [\"acme/*\", \"!acme/secret\"]\n\
             [profiles.home]\nrepos = [\"me/*\"]\n",
        ));
        assert!(f.repo_visible("acme/api"));
        assert!(f.repo_visible("me/dots"));
        assert!(!f.repo_visible("acme/secret"));
        assert!(!f.repo_visible("other/x"));
        let open = ScopeFilter::new(&cfg(
            "[profiles.work]\ncloud_scope = [\"acme/*\"]\n[profiles.free]\n",
        ));
        assert!(open.repo_visible("other/x"));
        assert!(ScopeFilter::new(&cfg("")).repo_visible("other/x"));
    }

    #[test]
    fn empty_scope_or_no_profiles_is_noop() {
        assert!(ScopeFilter::new(&cfg("")).is_noop());
        assert!(ScopeFilter::new(&cfg("[profiles.p]\ncloud_scope = []\n")).is_noop());
    }
}
