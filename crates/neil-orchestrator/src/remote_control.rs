//! Remote Control preset (plan §2.7, round 2 §B2): `claude remote-control --spawn worktree
//! --name <repo>` as a service row in a repository folder. Code and secrets stay local, the
//! owner drives from claude.ai or the phone. The start is manual: `autostart` is never set.

use crate::service::{Mode, Restart, Spec};

/// The one line the row shows (the transcript leaves the machine).
pub const WARNING: &str = "transcript is stored remotely; do not print secrets";

/// The service spec for `repo` (`owner/name`) in `dir`. `None` when `repo` is not a plain slug
/// (the name reaches an argv, so only `[A-Za-z0-9_.-]` and one `/` pass).
pub fn spec(repo: &str, dir: Option<&str>) -> Option<Spec> {
    let (o, n) = repo.split_once('/')?;
    let ok = |p: &str| {
        !p.is_empty()
            && !p.starts_with('-')
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    if !ok(o) || !ok(n) {
        return None;
    }
    Some(Spec {
        argv: [
            "claude",
            "remote-control",
            "--spawn",
            "worktree",
            "--name",
            n,
        ]
        .map(String::from)
        .to_vec(),
        dir: dir.map(str::to_string),
        repo: Some(repo.to_string()),
        mode: Mode::Keep,
        restart: Restart::No,
        autostart: false,
        name: Some(format!("remote-control {n}")),
        ..Spec::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_is_manual_and_exact() {
        let s = spec("acme/widgets", Some("~/code/widgets")).unwrap();
        assert_eq!(
            s.argv,
            [
                "claude",
                "remote-control",
                "--spawn",
                "worktree",
                "--name",
                "widgets"
            ]
        );
        assert!(!s.autostart);
        assert_eq!(s.restart, Restart::No);
        assert!(WARNING.contains("do not print secrets"));
    }

    #[test]
    fn bad_slug_refused() {
        for r in ["widgets", "acme/--x", "a b/c", "acme/w;x", "-a/b", ""] {
            assert!(spec(r, None).is_none(), "{r}");
        }
    }
}
