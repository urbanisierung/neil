//! Spawn routing (round 2 §B1, plan §2.7). Pure: no I/O, no config read, no account data kept.
//!
//! | repo | `--route auto` | notes |
//! |---|---|---|
//! | `needs_secrets` | local | cloud or url only with the override and a confirm |
//! | `cloud_with` not empty | pre-filled URL | `--cloud` takes one repo |
//! | one repo, no secrets | `--cloud` with `cloud_env` | |
//! | no repo | the profile's default | |

/// What the caller asked for (`neil spawn --route`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Want {
    #[default]
    Auto,
    Local,
    Cloud,
    Url,
}

impl Want {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "auto" => Self::Auto,
            "local" => Self::Local,
            "cloud" => Self::Cloud,
            "url" => Self::Url,
            _ => return None,
        })
    }
}

/// The repository facts the routing needs (a view of `[[repos]]`).
#[derive(Clone, Copy, Debug)]
pub struct RepoFacts<'a> {
    pub slug: &'a str,
    pub cloud_env: Option<&'a str>,
    pub cloud_with: &'a [String],
    pub needs_secrets: bool,
}

/// Where the session goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// `claude` on this machine.
    Local,
    /// `claude --cloud`, in `env` when the repository names one.
    Cloud { env: Option<String> },
    /// A pre-filled claude.ai URL the owner opens.
    Url,
    /// No repository: the profile's default location decides.
    ProfileDefault,
}

/// Why a route was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteError {
    /// `needs_secrets` repository sent to the cloud without the override.
    SecretsNeedOverride,
    /// `--route cloud|url` without a repository.
    NeedsRepo,
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SecretsNeedOverride => f.write_str(
                "this repository is marked needs_secrets: it stays local. \
                 Pass --allow-secrets-cloud and confirm to send it to the cloud anyway",
            ),
            Self::NeedsRepo => f.write_str("--route cloud and --route url need --repo"),
        }
    }
}

/// Decide the route. `override_secrets` is the explicit key the caller confirmed.
pub fn decide(
    want: Want,
    repo: Option<RepoFacts<'_>>,
    override_secrets: bool,
) -> Result<Route, RouteError> {
    let Some(r) = repo else {
        return match want {
            Want::Local => Ok(Route::Local),
            Want::Auto => Ok(Route::ProfileDefault),
            Want::Cloud | Want::Url => Err(RouteError::NeedsRepo),
        };
    };
    let multi = !r.cloud_with.is_empty();
    let env = r.cloud_env.map(str::to_string);
    let route = match want {
        Want::Local => return Ok(Route::Local),
        Want::Auto if r.needs_secrets => return Ok(Route::Local),
        Want::Auto if multi => Route::Url,
        Want::Auto | Want::Cloud => Route::Cloud { env },
        Want::Url => Route::Url,
    };
    if r.needs_secrets && !override_secrets {
        return Err(RouteError::SecretsNeedOverride);
    }
    Ok(route)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(with: &'a [String], secrets: bool, env: Option<&'a str>) -> RepoFacts<'a> {
        RepoFacts {
            slug: "acme/widgets",
            cloud_env: env,
            cloud_with: with,
            needs_secrets: secrets,
        }
    }

    #[test]
    fn auto_table() {
        let none: Vec<String> = vec![];
        let with = vec!["acme/shared".to_string()];
        let cloud = Route::Cloud {
            env: Some("env_demo".into()),
        };
        assert_eq!(
            decide(
                Want::Auto,
                Some(facts(&none, true, Some("env_demo"))),
                false
            ),
            Ok(Route::Local)
        );
        assert_eq!(
            decide(
                Want::Auto,
                Some(facts(&none, false, Some("env_demo"))),
                false
            ),
            Ok(cloud)
        );
        assert_eq!(
            decide(
                Want::Auto,
                Some(facts(&with, false, Some("env_demo"))),
                false
            ),
            Ok(Route::Url)
        );
        assert_eq!(decide(Want::Auto, None, false), Ok(Route::ProfileDefault));
        assert_eq!(
            decide(Want::Auto, Some(facts(&none, false, None)), false),
            Ok(Route::Cloud { env: None })
        );
    }

    #[test]
    fn secrets_never_reach_cloud_without_override() {
        let none: Vec<String> = vec![];
        for w in [Want::Cloud, Want::Url] {
            assert_eq!(
                decide(w, Some(facts(&none, true, None)), false),
                Err(RouteError::SecretsNeedOverride)
            );
            assert!(decide(w, Some(facts(&none, true, None)), true).is_ok());
        }
        assert_eq!(
            decide(Want::Local, Some(facts(&none, true, None)), false),
            Ok(Route::Local)
        );
    }

    #[test]
    fn explicit_and_missing_repo() {
        let none: Vec<String> = vec![];
        assert_eq!(
            decide(Want::Url, Some(facts(&none, false, None)), false),
            Ok(Route::Url)
        );
        assert_eq!(decide(Want::Local, None, false), Ok(Route::Local));
        assert_eq!(decide(Want::Cloud, None, false), Err(RouteError::NeedsRepo));
        assert_eq!(Want::parse("url"), Some(Want::Url));
        assert_eq!(Want::parse("x"), None);
    }
}
