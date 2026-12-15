//! What the user has answered in setup so far, prefilled from detection and the current
//! config (the current value always wins). Turned into key/value edits for the writer.

use super::{
    detect::{Claude, Detected},
    probe::Probe,
    state::Step,
};
use crate::{
    config::{Config, DEFAULT_PROFILE, active_profile_name, profile},
    ids::RepoSlug,
    local::Location,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, str::FromStr};

/// Repositories are all preselected up to this many, none above.
pub const PRESELECT_MAX: usize = 10;
/// Fields the web page shows when set up from `neil init --web`.
pub const WEB_FIELDS: [&str; 4] = ["title", "light", "state", "repo"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answers {
    /// Profile the per-profile keys are written under.
    pub profile: String,
    /// `global.claude_bin`; `None` when plain `claude` on `PATH` is fine.
    pub claude_bin: Option<String>,
    pub location: Option<Location>,
    pub work_dirs: Vec<String>,
    pub repos: Vec<String>,
    pub notify: Option<bool>,
    /// Port of the read-only web page (`neil init --web`); `None` leaves it off.
    pub web: Option<u16>,
    /// Steps the user skipped: nothing is written for them.
    pub skipped: Vec<Step>,
    /// The profile's `repos` allow-list when it has one: picked repositories join it so
    /// the profile may use them. `None`: no list (all allowed), none is created.
    pub profile_repos: Option<Vec<String>>,
    /// Local checkouts of detected repositories (`slug`, path): written as `[[repos]] path`.
    pub repo_paths: Vec<(String, String)>,
}

impl Default for Answers {
    fn default() -> Self {
        Self {
            profile: DEFAULT_PROFILE.into(),
            claude_bin: None,
            location: None,
            work_dirs: vec![],
            repos: vec![],
            notify: None,
            web: None,
            skipped: vec![],
            profile_repos: None,
            repo_paths: vec![],
        }
    }
}

/// Fields that can be checked while typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    ClaudePath,
    WorkDir,
    Repo,
    Port,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldCheck {
    Ok,
    Bad {
        message: String,
        /// A replacement that would pass, accepted with `Tab`.
        suggestion: Option<String>,
    },
}

impl FieldCheck {
    fn bad(message: impl Into<String>) -> Self {
        Self::Bad {
            message: message.into(),
            suggestion: None,
        }
    }
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }
}

impl Answers {
    /// Prefill: values already in `cfg` win over what detection found.
    pub fn suggest(det: &Detected, cfg: &Config) -> Self {
        let name = active_profile_name(cfg, None, None).unwrap_or_else(|_| DEFAULT_PROFILE.into());
        let prof = profile(cfg, &name);
        let configured = cfg.global.claude_bin.trim();
        let claude_bin = if !configured.is_empty() && configured != "claude" {
            Some(configured.to_string())
        } else {
            match &det.claude {
                Claude::Found {
                    path,
                    on_path: false,
                    ..
                } => Some(path.display().to_string()),
                _ => None,
            }
        };
        let location = Some(
            prof.as_ref()
                .and_then(|p| p.default_location)
                .unwrap_or(Location::Cloud),
        );
        let work_dirs = match prof.as_ref().map(|p| p.work_dirs.clone()) {
            Some(w) if !w.is_empty() => w,
            _ => det
                .work_dirs
                .first()
                .map(|d| vec![d.path.display().to_string()])
                .unwrap_or_default(),
        };
        let repos = if !cfg.repos.is_empty() {
            cfg.repos.iter().map(|r| r.slug.to_string()).collect()
        } else if det.repos.len() <= PRESELECT_MAX {
            det.repos.iter().map(|r| r.to_string()).collect()
        } else {
            vec![]
        };
        Self {
            profile: name,
            claude_bin,
            location,
            work_dirs,
            repos,
            notify: Some(cfg.notify.enabled),
            web: cfg
                .surface
                .web
                .enabled
                .then_some(cfg.surface.web.port)
                .flatten(),
            skipped: vec![],
            profile_repos: prof
                .as_ref()
                .and_then(|p| p.repos.as_ref())
                .map(|r| r.iter().map(ToString::to_string).collect()),
            repo_paths: det
                .local_repos
                .iter()
                .map(|l| (l.slug.to_string(), l.path.display().to_string()))
                .collect(),
        }
    }

    /// Drop the answers of a step and remember it was skipped: nothing is written for it.
    pub fn skip(&mut self, step: Step) {
        match step {
            Step::Claude => self.claude_bin = None,
            Step::Location => {
                self.location = None;
                self.work_dirs.clear();
            }
            Step::Repos => self.repos.clear(),
            Step::Notify => self.notify = None,
            Step::Web => self.web = None,
            _ => {}
        }
        if !self.skipped.contains(&step) {
            self.skipped.push(step);
        }
    }

    /// Key path (profile filled in) and value for every answer given. Values equal to the
    /// default are not filtered here; the writer leaves those out.
    pub fn to_edits(&self) -> Vec<(String, toml::Value)> {
        use toml::Value as V;
        let strings = |v: &[&str]| V::Array(v.iter().map(|s| V::String((*s).into())).collect());
        let p = &self.profile;
        let mut e = vec![];
        if let Some(b) = &self.claude_bin {
            e.push(("global.claude_bin".into(), V::String(b.clone())));
        }
        if let Some(l) = self.location {
            e.push((
                format!("profiles.{p}.default_location"),
                V::String(l.as_str().into()),
            ));
        }
        if !self.work_dirs.is_empty() {
            let dirs: Vec<&str> = self.work_dirs.iter().map(String::as_str).collect();
            e.push((format!("profiles.{p}.work_dirs"), strings(&dirs)));
        }
        if let Some(allowed) = &self.profile_repos {
            let mut all: Vec<&str> = allowed.iter().map(String::as_str).collect();
            let before = all.len();
            for r in &self.repos {
                if !all.contains(&r.as_str()) {
                    all.push(r);
                }
            }
            if all.len() > before {
                e.push((format!("profiles.{p}.repos"), strings(&all)));
            }
        }
        if let Some(n) = self.notify {
            e.push(("notify.enabled".into(), V::Boolean(n)));
        }
        if let Some(port) = self.web {
            e.push(("surface.web.enabled".into(), V::Boolean(true)));
            e.push(("surface.web.port".into(), V::Integer(port.into())));
            e.push(("surface.web.fields".into(), strings(&WEB_FIELDS)));
            e.push(("surface.web.verbs".into(), strings(&["view"])));
        }
        e
    }

    /// The writer's input: [`Self::to_edits`] without values equal to the built-in
    /// defaults (AC7: the file lists only what differs), plus the repositories.
    pub fn edits(&self) -> super::write::Edits {
        let base = toml::Value::try_from(crate::config::Config::default()).ok();
        let prof = toml::Value::try_from(crate::config::Profile::default()).ok();
        let lookup = |root: &Option<toml::Value>, parts: &[&str]| -> Option<toml::Value> {
            let mut v = root.as_ref()?;
            for k in parts {
                v = v.get(k)?;
            }
            Some(v.clone())
        };
        let is_default = |path: &str, val: &toml::Value| -> bool {
            let parts: Vec<&str> = path.split('.').collect();
            if parts.first() == Some(&"profiles") && parts.len() >= 3 {
                // An unset `default_location` means cloud.
                if parts[2] == "default_location" && val.as_str() == Some("cloud") {
                    return true;
                }
                return lookup(&prof, &parts[2..]).as_ref() == Some(val);
            }
            lookup(&base, &parts).as_ref() == Some(val)
        };
        super::write::Edits {
            sets: self
                .to_edits()
                .into_iter()
                .filter(|(k, v)| !is_default(k, v))
                .collect(),
            add_repos: self.repos(),
            repo_paths: self.repo_paths.clone(),
            remove_repos: vec![],
            remove: vec![],
            ops: vec![],
        }
    }

    /// Repository slugs to add as `[[repos]]` entries.
    pub fn repos(&self) -> Vec<String> {
        self.repos.clone()
    }

    /// Check what was typed into a field. Touches the machine only through `p`.
    pub fn check(&self, field: Field, typed: &str, p: &dyn Probe) -> FieldCheck {
        let t = typed.trim();
        match field {
            Field::ClaudePath => {
                if t.is_empty() {
                    return FieldCheck::bad("Enter the path of the claude program.");
                }
                let found = if t.contains(['/', '\\']) {
                    p.is_file(Path::new(&expand(t, p)))
                } else {
                    p.which(t).is_some()
                };
                if found {
                    FieldCheck::Ok
                } else {
                    FieldCheck::Bad {
                        message: format!("No program found at {t}."),
                        suggestion: p.which("claude").map(|c| c.display().to_string()),
                    }
                }
            }
            Field::WorkDir => {
                if t.is_empty() {
                    FieldCheck::bad("Enter a folder.")
                } else if p.is_dir(Path::new(&expand(t, p))) {
                    FieldCheck::Ok
                } else {
                    FieldCheck::bad(format!("{t} is not a folder."))
                }
            }
            Field::Repo => match RepoSlug::from_str(t) {
                Ok(_) => FieldCheck::Ok,
                Err(_) => FieldCheck::bad("Use the form owner/name, for example acme/api."),
            },
            Field::Port => match t.parse::<u16>() {
                Ok(n) if n >= 1024 => FieldCheck::Ok,
                _ => FieldCheck::bad("Use a number from 1024 to 65535."),
            },
        }
    }
}

fn expand(t: &str, p: &dyn Probe) -> String {
    match (t.strip_prefix("~/"), p.env("HOME")) {
        (Some(rest), Some(h)) => format!("{}/{rest}", h.trim_end_matches('/')),
        _ => t.to_string(),
    }
}
