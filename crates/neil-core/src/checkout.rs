//! Where a repository's checkout lives on this machine, and where a missing one is cloned:
//! the pure rules (no I/O except through the closures passed in).
//!
//! * [`parse_remote`]: a GitHub remote URL (https, `git@github.com:o/n.git`,
//!   `ssh://git@github.com/o/n`, a trailing `.git` or `/`) → its form and `owner/name`.
//!   Credentials in a URL (`https://user:token@…`) are dropped, never kept.
//! * [`choose_form`] / [`clone_url`]: https unless the checkouts the user already has use ssh.
//! * [`clone_target`]: `<work_dirs[0]>/<name>`, or `<name>-<owner>` when `<name>` is taken by
//!   something that is not this repository.
//! * [`ClonePlan`]: what a clone would run, as shown on the confirm.
use std::path::{Path, PathBuf};

/// How a remote URL reaches GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RemoteForm {
    Https,
    Ssh,
}

/// A remote read as `(form, owner, name)`; `None` for anything but a GitHub URL.
pub fn parse_remote(url: &str) -> Option<(RemoteForm, String, String)> {
    let s = url.trim();
    let (form, path) = if let Some(rest) = s.strip_prefix("ssh://") {
        // ssh://git@github.com[:port]/owner/name
        let (host, path) = rest.split_once('/')?;
        let host = host.rsplit('@').next()?;
        let host = host.split(':').next()?;
        (github_host(host).then_some(RemoteForm::Ssh)?, path)
    } else if let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .or_else(|| s.strip_prefix("git://"))
    {
        let (host, path) = rest.split_once('/')?;
        let host = host.rsplit('@').next()?;
        (github_host(host).then_some(RemoteForm::Https)?, path)
    } else if !s.contains("://") {
        // scp-like: git@github.com:owner/name
        let (host, path) = s.split_once(':')?;
        let host = host.rsplit('@').next()?;
        (github_host(host).then_some(RemoteForm::Ssh)?, path)
    } else {
        return None;
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (ok(owner) && ok(name)).then(|| (form, owner.to_string(), name.to_string()))
}

/// `github.com`, or an ssh-config alias such as `github.com-work`.
fn github_host(h: &str) -> bool {
    let h = h.to_ascii_lowercase();
    h == "github.com" || h.starts_with("github.com-")
}

/// The key a repository is cached under: `owner/name`, lowercase (GitHub ignores case).
pub fn slug_key(repo: &str) -> String {
    repo.trim().to_ascii_lowercase()
}

/// The form to clone with: ssh when most of the user's detected checkouts use it, else
/// https (it needs no key; a tie is https).
pub fn choose_form(detected: &[RemoteForm]) -> RemoteForm {
    let ssh = detected.iter().filter(|f| **f == RemoteForm::Ssh).count();
    if ssh > detected.len() - ssh {
        RemoteForm::Ssh
    } else {
        RemoteForm::Https
    }
}

/// The clone URL of `owner/name` in `form`.
pub fn clone_url(owner: &str, name: &str, form: RemoteForm) -> String {
    match form {
        RemoteForm::Https => format!("https://github.com/{owner}/{name}.git"),
        RemoteForm::Ssh => format!("git@github.com:{owner}/{name}.git"),
    }
}

/// What is at a candidate clone target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetState {
    /// Missing, or an empty folder: a clone can go there.
    Free,
    /// A checkout of this very repository.
    ThisRepo,
    /// Anything else (another repository, a non-empty folder, a file).
    Taken,
}

/// Where to clone `owner/name` under `base` (the profile's first work folder): `<name>`;
/// `<name>-<owner>` when `<name>` is [`TargetState::Taken`]; then `<name>-<owner>-2`, `-3`…
/// `state` reads what is at a path. A [`TargetState::ThisRepo`] folder is returned as is
/// (the caller should have found it already).
pub fn clone_target(
    base: &Path,
    owner: &str,
    name: &str,
    state: &dyn Fn(&Path) -> TargetState,
) -> PathBuf {
    let first = base.join(name);
    if state(&first) != TargetState::Taken {
        return first;
    }
    let second = base.join(format!("{name}-{owner}"));
    if state(&second) != TargetState::Taken {
        return second;
    }
    (2..)
        .map(|n| base.join(format!("{name}-{owner}-{n}")))
        .find(|p| state(p) != TargetState::Taken)
        .unwrap_or(second)
}

/// What a clone of a repository would do: shown on the confirm, run on `Ctrl+Enter`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClonePlan {
    /// `owner/name` as the session names it.
    pub repo: String,
    pub url: String,
    pub target: String,
}

impl ClonePlan {
    /// The command, for the confirm and for Copy.
    pub fn command(&self) -> String {
        format!("git clone {} {}", self.url, shell_word(&self.target))
    }
}

fn shell_word(s: &str) -> String {
    if s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-~+@:".contains(&b))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(u: &str) -> Option<(RemoteForm, String, String)> {
        parse_remote(u)
    }
    fn on(f: RemoteForm, o: &str, n: &str) -> Option<(RemoteForm, String, String)> {
        Some((f, o.into(), n.into()))
    }

    #[test]
    fn remotes_parse_in_every_form() {
        use RemoteForm::*;
        assert_eq!(p("https://github.com/o/n.git"), on(Https, "o", "n"));
        assert_eq!(p("https://github.com/o/n"), on(Https, "o", "n"));
        assert_eq!(p("https://github.com/o/n/"), on(Https, "o", "n"));
        assert_eq!(p("git@github.com:o/n.git"), on(Ssh, "o", "n"));
        assert_eq!(p("git@github.com:o/n"), on(Ssh, "o", "n"));
        assert_eq!(p("ssh://git@github.com/o/n"), on(Ssh, "o", "n"));
        assert_eq!(p("ssh://git@github.com:22/o/n.git"), on(Ssh, "o", "n"));
        assert_eq!(p("git@github.com-work:o/n.git"), on(Ssh, "o", "n"));
        // A credential in the URL is dropped.
        assert_eq!(p("https://u:tok@github.com/o/n.git"), on(Https, "o", "n"));
        assert_eq!(p("  https://GitHub.com/o/n.git\n"), on(Https, "o", "n"));
        assert_eq!(p("https://gitlab.com/o/n.git"), None);
        assert_eq!(p("/srv/git/o/n.git"), None);
        assert_eq!(p("https://github.com/o"), None);
        assert_eq!(p("https://github.com/o/../n"), None);
        assert_eq!(p("https://github.com/o/n x"), None);
    }

    #[test]
    fn form_follows_the_users_checkouts() {
        use RemoteForm::*;
        assert_eq!(choose_form(&[]), Https);
        assert_eq!(choose_form(&[Https, Https, Ssh]), Https);
        assert_eq!(choose_form(&[Ssh, Https]), Https);
        assert_eq!(choose_form(&[Ssh, Ssh, Https]), Ssh);
        assert_eq!(clone_url("o", "n", Https), "https://github.com/o/n.git");
        assert_eq!(clone_url("o", "n", Ssh), "git@github.com:o/n.git");
    }

    #[test]
    fn target_naming_and_collisions() {
        use TargetState::*;
        let base = Path::new("/w");
        let with = |taken: &'static [&'static str]| {
            move |p: &Path| {
                if taken.iter().any(|t| Path::new(t) == p) {
                    Taken
                } else {
                    Free
                }
            }
        };
        assert_eq!(clone_target(base, "o", "n", &with(&[])), Path::new("/w/n"));
        // `n` is another repository or a non-empty folder.
        assert_eq!(
            clone_target(base, "o", "n", &with(&["/w/n"])),
            Path::new("/w/n-o")
        );
        assert_eq!(
            clone_target(base, "o", "n", &with(&["/w/n", "/w/n-o"])),
            Path::new("/w/n-o-2")
        );
        // This repository itself is not a collision.
        let this = |p: &Path| {
            if p == Path::new("/w/n") {
                ThisRepo
            } else {
                Free
            }
        };
        assert_eq!(clone_target(base, "o", "n", &this), Path::new("/w/n"));
    }

    #[test]
    fn plan_command_quotes_odd_paths() {
        let plan = ClonePlan {
            repo: "o/n".into(),
            url: clone_url("o", "n", RemoteForm::Https),
            target: "/w/my dir/n".into(),
        };
        assert_eq!(
            plan.command(),
            "git clone https://github.com/o/n.git '/w/my dir/n'"
        );
    }
}
