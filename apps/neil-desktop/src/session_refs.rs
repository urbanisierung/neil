//! The branches and PRs of a session activity (docs/design/tui/05-lanes.md L14), for the
//! Activities lane: the branch a local session's folder is on, the branches the session
//! record names (`session.branch`, or the outcome branch discovery found a cloud session
//! on), how each stands against its upstream (`git for-each-ref`, local refs only: no
//! fetch), and the PRs whose head is each branch (`gh pr list --head`, `gh`'s own login).
//! Read-only: nothing is written to git or GitHub. Runs on a job thread.
use neil_core::onboard::Probe;
use neil_storage::{ActivityRow, Db, PrMatch};
use neil_tui::views::home::store::{BranchLine, PrRef};
use std::path::Path;
use std::time::Duration;

const GIT_TIMEOUT: Duration = Duration::from_secs(4);
/// PRs listed per branch.
const PRS: &str = "5";
/// Branches listed per session.
const BRANCHES: usize = 8;

/// Reads the branches and PRs of session activity `a` (its key is Neil's session id).
pub fn read(db: &Db, p: &dyn Probe, a: &ActivityRow) -> Result<Vec<BranchLine>, String> {
    let id: neil_core::SessionId = (a.key.parse()).map_err(|_| "not a session".to_string())?;
    let row = db.get_session(&id).map_err(|e| e.to_string())?;
    let evs = db.events_since(&id, 0).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = (evs.iter())
        .filter(|e| e.kind == "session.branch" || e.kind == "session.discovered")
        .filter_map(|e| e.data.get("branch")?.as_str().map(str::to_string))
        .collect();
    let dir = (row.work_dir.as_deref())
        .map(Path::new)
        .filter(|d| p.is_dir(d));
    let git = dir.and(p.which("git"));
    if let (Some(d), Some(g)) = (dir, git.as_deref())
        && let Some(cur) = git_out(p, g, d, &["symbolic-ref", "--quiet", "--short", "HEAD"])
    {
        names.push(cur.trim().to_string());
    }
    let repo = (row.repo.clone().or_else(|| a.repo.clone()))
        .filter(|r| r.parse::<neil_core::ids::RepoSlug>().is_ok());
    let gh = repo.as_ref().and_then(|_| p.which("gh"));
    Ok(lines(names, |name| BranchLine {
        name: name.to_string(),
        repo: repo.clone(),
        sync: match (dir, git.as_deref()) {
            (Some(d), Some(g)) => sync_of(git_out(
                p,
                g,
                d,
                &[
                    "for-each-ref",
                    "--format=%(upstream:short)\t%(upstream:track)",
                    &format!("refs/heads/{name}"),
                ],
            )),
            _ => String::new(),
        },
        prs: match (&repo, &gh) {
            (Some(r), Some(gh)) => prs_of(p, gh, r, name),
            _ => vec![],
        },
    }))
}

/// Distinct safe branch names, sorted, at most [`BRANCHES`], each made into a line.
fn lines(mut names: Vec<String>, f: impl Fn(&str) -> BranchLine) -> Vec<BranchLine> {
    names.retain(|b| neil_core::cloud_api::safe_ref(b));
    names.sort();
    names.dedup();
    names.truncate(BRANCHES);
    names.iter().map(|n| f(n)).collect()
}

fn git_out(p: &dyn Probe, git: &Path, dir: &Path, args: &[&str]) -> Option<String> {
    let d = dir.to_string_lossy();
    let mut v = vec!["-C", d.as_ref()];
    v.extend_from_slice(args);
    match p.run(git, &v, GIT_TIMEOUT) {
        Some((0, out)) => Some(out),
        _ => None,
    }
}

/// `for-each-ref` output (`<upstream>\t<track>`) as shown; `None` (no such local branch):
/// empty.
pub fn sync_of(out: Option<String>) -> String {
    let Some(out) = out else {
        return String::new();
    };
    let Some(l) = out.lines().next() else {
        return String::new();
    };
    let (up, track) = l.split_once('\t').unwrap_or((l, ""));
    if up.trim().is_empty() {
        return "not pushed".into();
    }
    let t = track.trim().trim_start_matches('[').trim_end_matches(']');
    if t == "gone" {
        return "upstream gone".into();
    }
    let mut v = vec![];
    for part in t.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            v.push(format!("↑{n}"));
        } else if let Some(n) = part.strip_prefix("behind ") {
            v.push(format!("↓{n}"));
        }
    }
    if v.is_empty() {
        "pushed".into()
    } else {
        v.join(" ")
    }
}

fn prs_of(p: &dyn Probe, gh: &Path, repo: &str, branch: &str) -> Vec<PrRef> {
    let args = [
        "pr",
        "list",
        "--repo",
        repo,
        "--head",
        branch,
        "--state",
        "all",
        "--limit",
        PRS,
        "--json",
        "number,title,state,isDraft",
        "--jq",
        r#".[] | "\(.number)\t\(.state)\t\(.isDraft)\t\(.title[0:80])""#,
    ];
    match p.run(gh, &args, neil_core::onboard::pick::GH_TIMEOUT) {
        Some((0, out)) => pr_lines(&out),
        _ => vec![],
    }
}

/// `number\tSTATE\tisDraft\ttitle` lines as PRs (control characters dropped).
pub fn pr_lines(out: &str) -> Vec<PrRef> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(4, '\t');
            let number: u64 = it.next()?.trim().parse().ok().filter(|n| *n > 0)?;
            let state = it.next()?.trim().to_ascii_lowercase();
            let draft = it.next()?.trim() == "true";
            let title: String = (it.next().unwrap_or("").chars())
                .filter(|c| !c.is_control())
                .collect();
            let state = match state.as_str() {
                "open" if draft => "draft".to_string(),
                "open" | "merged" | "closed" => state,
                _ => return None,
            };
            Some(PrRef {
                pr: PrMatch {
                    number,
                    title: title.trim().to_string(),
                    ..Default::default()
                },
                state,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_track_reads_as_arrows() {
        let s = |x: &str| sync_of(Some(x.into()));
        assert_eq!(s("origin/feat\t[ahead 2, behind 1]\n"), "↑2 ↓1");
        assert_eq!(s("origin/feat\t[behind 3]"), "↓3");
        assert_eq!(s("origin/feat\t"), "pushed");
        assert_eq!(s("\t"), "not pushed");
        assert_eq!(s("origin/feat\t[gone]"), "upstream gone");
        assert_eq!(sync_of(None), "");
        assert_eq!(s(""), "");
    }

    #[test]
    fn pr_lines_keep_state_and_drop_junk() {
        let v = pr_lines(
            "7\tOPEN\tfalse\tFix parser\n8\tOPEN\ttrue\tWip\x1b\n9\tMERGED\tfalse\tDone\nx\tOPEN\tfalse\tbad\n10\tWEIRD\tfalse\tno\n",
        );
        let got: Vec<_> = (v.iter())
            .map(|p| (p.pr.number, p.state.as_str(), p.pr.title.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (7, "open", "Fix parser"),
                (8, "draft", "Wip"),
                (9, "merged", "Done")
            ]
        );
    }

    #[test]
    fn branch_names_are_safe_sorted_and_distinct() {
        let v = lines(
            vec![
                "main".into(),
                "-x".into(),
                "claude/a".into(),
                "main".into(),
                "a b".into(),
            ],
            |n| BranchLine {
                name: n.into(),
                ..Default::default()
            },
        );
        let n: Vec<_> = v.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(n, ["claude/a", "main"]);
    }
}
