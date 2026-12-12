//! Workflow runs as the Run kind reads them (`gh run list --json`, `gh workflow list
//! --json`), read-only. Pure: parsing, the mapping to the eight item states, the failed
//! step of a log, and a cleaned, capped log. Nothing here runs a process or stores a secret.
//! Spec: docs/design/tui/12-activities-r2.md S2; docs/RUNS.md.

use crate::kind::{ItemState, State};
use time::format_description::well_known::Rfc3339;

/// How many runs a read keeps (and Details list).
pub const KEEP: usize = 5;
/// Longest failed log kept, in bytes (the end of it, where the failure is).
pub const LOG_CAP: usize = 64 * 1024;
/// The fact a run's id is stored under: what "seen" compares.
pub const REV: &str = "rev";
/// The fact the failed `job · step` is stored under.
pub const FAILED: &str = "failed";
/// The fact label of one of the last runs (`state|unix|sha|event|id`).
pub const RUN: &str = "run";

/// One workflow run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunLine {
    pub id: u64,
    pub name: String,
    /// `queued`, `in_progress`, `completed`, …
    pub status: String,
    /// `success`, `failure`, `cancelled`, … (empty until completed).
    pub conclusion: String,
    pub branch: String,
    pub sha: String,
    pub event: String,
    /// RFC 3339.
    pub created_at: String,
    pub url: String,
}

/// One workflow of a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub active: bool,
}

/// The branch a run row watches when none is typed.
pub const DEFAULT_BRANCH: &str = "main";

/// What a Run row watches (`activity_spec`): a workflow (name, file or id; none: all of
/// them) on one branch. No secret, no environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunSpec {
    pub workflow: Option<String>,
    pub branch: String,
}

impl RunSpec {
    /// The spec as the JSON object `add_item` stores.
    pub fn to_json(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        if let Some(w) = &self.workflow {
            m.insert("workflow".into(), w.clone().into());
        }
        m.insert("branch".into(), self.branch.clone().into());
        m.into()
    }

    /// Reads a stored spec; an unreadable one watches every workflow on the default branch.
    pub fn from_json(s: &str) -> Self {
        let v: serde_json::Value = serde_json::from_str(s).unwrap_or_default();
        Self {
            workflow: v["workflow"]
                .as_str()
                .map(str::to_string)
                .filter(|w| !w.is_empty()),
            branch: v["branch"]
                .as_str()
                .filter(|b| !b.is_empty())
                .unwrap_or(DEFAULT_BRANCH)
                .to_string(),
        }
    }

    /// The row's title: `CI · main`, or `all workflows · main`.
    pub fn title(&self) -> String {
        format!(
            "{} · {}",
            self.workflow.as_deref().unwrap_or("all workflows"),
            self.branch
        )
    }

    /// The row's key (one source, one read): `owner/name:workflow:branch`.
    pub fn key(&self, repo: &str) -> String {
        format!(
            "{repo}:{}:{}",
            self.workflow.as_deref().unwrap_or("*"),
            self.branch
        )
    }
}

/// `owner/name [workflow][@branch]` typed in the add field -> `(repo, spec)`. The branch is
/// the default one ([`DEFAULT_BRANCH`]) when none is typed; `all` or nothing as the workflow
/// stands for every workflow.
pub fn parse_add(text: &str) -> Result<(String, RunSpec), String> {
    let bad = || "Write it as owner/name, then a workflow and @branch (CI@main)".to_string();
    let t = text.trim();
    let (repo, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    let repo = repo.to_ascii_lowercase();
    if !crate::project::valid_repo_pattern(&repo) || repo.ends_with("/*") || repo.contains('*') {
        return Err(bad());
    }
    let rest = rest.trim();
    let (wf, branch) = match rest.rsplit_once('@') {
        Some((w, b)) => (w.trim(), b.trim()),
        None => (rest, DEFAULT_BRANCH),
    };
    let wf = (!wf.is_empty() && !wf.eq_ignore_ascii_case("all")).then(|| wf.to_string());
    let bad_char = |c: char| !(c.is_ascii_alphanumeric() || " ._:/+-".contains(c));
    if branch.is_empty()
        || branch.len() > 200
        || branch.starts_with('-')
        || branch.contains("..")
        || branch.contains(bad_char)
        || branch.contains(' ')
    {
        return Err("The branch may use letters, digits and . _ / -".into());
    }
    if let Some(w) = &wf
        && (w.len() > 100 || w.starts_with('-') || w.contains(bad_char))
    {
        return Err("The workflow may use letters, digits, spaces and . _ : / + -".into());
    }
    Ok((
        repo,
        RunSpec {
            workflow: wf,
            branch: branch.to_string(),
        },
    ))
}

/// What a read of one row found: the latest runs, or why there are none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunRead {
    pub runs: Vec<RunLine>,
    /// A line for Details when the spec matches nothing (an unknown workflow).
    pub note: Option<String>,
}

fn one_line(s: &str, n: usize) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    t.chars().take(n).collect()
}

/// The runs of `gh run list --json …`, newest first as `gh` prints them. `None`: not that
/// shape.
pub fn parse_runs(json: &str) -> Option<Vec<RunLine>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut out = vec![];
    for r in v.as_array()? {
        let s = |k: &str, n: usize| one_line(r[k].as_str().unwrap_or(""), n);
        let id = r["databaseId"].as_u64()?;
        out.push(RunLine {
            id,
            name: s("name", 100),
            status: s("status", 30),
            conclusion: s("conclusion", 30),
            branch: s("headBranch", 100),
            sha: s("headSha", 40),
            event: s("event", 30),
            created_at: s("createdAt", 40),
            url: s("url", 300),
        });
        if out.len() == KEEP {
            break;
        }
    }
    Some(out)
}

/// The workflows of `gh workflow list --json id,name,path,state`. `None`: not that shape.
pub fn parse_workflows(json: &str) -> Option<Vec<Workflow>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut out = vec![];
    for w in v.as_array()? {
        out.push(Workflow {
            id: w["id"].as_u64()?,
            name: one_line(w["name"].as_str().unwrap_or(""), 100),
            path: one_line(w["path"].as_str().unwrap_or(""), 200),
            active: w["state"].as_str() == Some("active"),
        });
    }
    Some(out)
}

/// The workflow a typed name stands for: its name, file name (with or without the
/// directory) or id, case-insensitive.
pub fn find_workflow<'a>(all: &'a [Workflow], typed: &str) -> Option<&'a Workflow> {
    let t = typed.trim().to_lowercase();
    all.iter().find(|w| {
        let file = w.path.rsplit('/').next().unwrap_or_default().to_lowercase();
        w.name.to_lowercase() == t
            || file == t
            || w.path.to_lowercase() == t
            || w.id.to_string() == t
    })
}

impl RunLine {
    /// The item state of this run: queued is `open`, running `running`, success `ok`,
    /// failure (also timed out, startup failure) `failed`, cancelled or skipped `closed`,
    /// "action required" `waiting`.
    pub fn state(&self) -> State {
        if self.status != "completed" {
            return match self.status.as_str() {
                "in_progress" => State::Running,
                "" => State::Unknown,
                // queued, waiting, requested, pending
                _ => State::Open,
            };
        }
        match self.conclusion.as_str() {
            "success" => State::Ok,
            "failure" | "timed_out" | "startup_failure" => State::Failed,
            "cancelled" | "skipped" | "neutral" | "stale" => State::Closed,
            "action_required" => State::Waiting,
            _ => State::Unknown,
        }
    }

    /// Unix seconds of the start (`0` when unreadable).
    pub fn created(&self) -> i64 {
        time::OffsetDateTime::parse(&self.created_at, &Rfc3339)
            .map(|t| t.unix_timestamp())
            .unwrap_or(0)
    }

    /// The seven-character commit.
    pub fn short_sha(&self) -> &str {
        self.sha.get(..7).unwrap_or(&self.sha)
    }
}

/// The row's state from the latest runs of its source. A failed latest run needs the user
/// (until seen, or a newer run is green: the latest run decides). No run yet: unknown.
/// `failed` is the `job · step` of the failed run when known.
pub fn item_state(
    runs: &[RunLine],
    failed: Option<&str>,
    note: Option<&str>,
    now: i64,
) -> ItemState {
    let Some(latest) = runs.first() else {
        return ItemState {
            state: State::Unknown,
            text: note.unwrap_or("no run yet").into(),
            read_at: now,
            ..Default::default()
        };
    };
    let state = latest.state();
    let mut facts = vec![(REV.to_string(), latest.id.to_string())];
    if state == State::Failed
        && let Some(f) = failed
    {
        facts.push((FAILED.into(), f.into()));
    }
    for r in runs.iter().take(KEEP) {
        facts.push((
            RUN.into(),
            format!(
                "{}|{}|{}|{}|{}",
                r.state().as_str(),
                r.created(),
                r.short_sha(),
                r.event,
                r.id
            ),
        ));
    }
    let word = match (state, latest.conclusion.as_str()) {
        (State::Failed, c) if c != "failure" && !c.is_empty() => c.replace('_', " "),
        (State::Closed, c) if !c.is_empty() => c.into(),
        (State::Waiting, _) => "approval needed".into(),
        _ => String::new(),
    };
    let mut text = format!("{} · {}", latest.branch, latest.short_sha());
    if !word.is_empty() {
        text = format!("{word} · {text}");
    }
    ItemState {
        state,
        needs: state == State::Failed,
        text,
        url: (!latest.url.is_empty()).then(|| latest.url.clone()),
        facts,
        read_at: now,
    }
    .clean()
}

/// The `(job, step)` of the first failed line of `gh run view --log-failed` (lines are
/// `job \t step \t timestamp message`).
pub fn failed_step(log: &str) -> Option<(String, String)> {
    log.lines().find_map(|l| {
        let mut it = l.split('\t');
        let (job, step) = (it.next()?.trim(), it.next()?.trim());
        // A log line has a third column; anything else is not a step line.
        it.next()?;
        (!job.is_empty() && !step.is_empty() && job != "UNKNOWN STEP")
            .then(|| (one_line(job, 60), one_line(step, 80)))
    })
}

/// A log as Details show it: no escape sequences or control characters, `job \t step \t`
/// prefixes and timestamps turned into `job · step │ message`, the end of it, at most
/// `cap` bytes. (The runner redacts secrets before it gets here.)
pub fn clean_log(raw: &str, cap: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(cap * 2));
    for l in raw.lines() {
        let mut it = l.splitn(3, '\t');
        let (a, b, c) = (it.next(), it.next(), it.next());
        let l = match (a, b, c) {
            (Some(job), Some(step), Some(msg)) => {
                // Drop the leading timestamp of the message.
                let msg = msg.split_once(' ').map_or(msg, |(t, m)| {
                    if t.ends_with('Z') && t.contains('T') {
                        m
                    } else {
                        msg
                    }
                });
                format!("{job} · {step} │ {msg}")
            }
            _ => l.to_string(),
        };
        out.push_str(&strip_escapes(&l));
        out.push('\n');
    }
    tail(&out, cap)
}

fn strip_escapes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                for n in it.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\t' {
            out.push_str("  ");
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out
}

/// The last `cap` bytes of `s`, from a line start when one is near (never cut inside a
/// character).
pub fn tail(s: &str, cap: usize) -> String {
    if s.len() <= cap {
        return s.to_string();
    }
    let mut i = s.len() - cap;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    let cut = &s[i..];
    let cut = cut.split_once('\n').map_or(cut, |(_, rest)| rest);
    format!("… (earlier lines cut)\n{cut}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNS: &str = r#"[
      {"databaseId":42,"name":"CI","status":"completed","conclusion":"failure","headBranch":"main","headSha":"0123456789abcdef0123456789abcdef01234567","event":"push","createdAt":"2026-12-01T10:00:00Z","url":"https://github.com/acme/widgets/actions/runs/42"},
      {"databaseId":41,"name":"CI","status":"completed","conclusion":"success","headBranch":"main","headSha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","event":"push","createdAt":"2026-11-30T10:00:00Z","url":"https://github.com/acme/widgets/actions/runs/41"}
    ]"#;

    fn run(status: &str, conclusion: &str) -> RunLine {
        RunLine {
            id: 1,
            status: status.into(),
            conclusion: conclusion.into(),
            branch: "main".into(),
            sha: "0123456789abcdef".into(),
            created_at: "2026-12-01T10:00:00Z".into(),
            ..Default::default()
        }
    }

    #[test]
    fn runs_parse_and_map_to_states() {
        let v = parse_runs(RUNS).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].id, 42);
        assert_eq!(v[0].short_sha(), "0123456");
        assert_eq!(v[0].state(), State::Failed);
        assert_eq!(v[1].state(), State::Ok);
        assert!(parse_runs("{}").is_none());
        assert!(parse_runs("nope").is_none());
        assert_eq!(parse_runs("[]").unwrap(), vec![]);
    }

    #[test]
    fn every_status_has_a_state() {
        let st = |s, c| run(s, c).state();
        assert_eq!(st("queued", ""), State::Open);
        assert_eq!(st("waiting", ""), State::Open);
        assert_eq!(st("in_progress", ""), State::Running);
        assert_eq!(st("completed", "success"), State::Ok);
        assert_eq!(st("completed", "failure"), State::Failed);
        assert_eq!(st("completed", "timed_out"), State::Failed);
        assert_eq!(st("completed", "cancelled"), State::Closed);
        assert_eq!(st("completed", "skipped"), State::Closed);
        assert_eq!(st("completed", "action_required"), State::Waiting);
        assert_eq!(st("completed", "something new"), State::Unknown);
        assert_eq!(st("", ""), State::Unknown);
    }

    #[test]
    fn a_failed_latest_run_needs_you_and_a_newer_green_one_does_not() {
        let mut v = parse_runs(RUNS).unwrap();
        let s = item_state(&v, Some("test · cargo test"), None, 100);
        assert!(s.needs);
        assert_eq!(s.state, State::Failed);
        assert!(
            s.facts
                .contains(&(FAILED.into(), "test · cargo test".into()))
        );
        assert!(s.facts.contains(&(REV.into(), "42".into())));
        assert_eq!(s.facts.iter().filter(|(k, _)| k == RUN).count(), 2);
        assert_eq!(
            s.url.as_deref(),
            Some("https://github.com/acme/widgets/actions/runs/42")
        );
        // A newer green run: nothing needs you.
        v.insert(
            0,
            RunLine {
                id: 43,
                ..run("completed", "success")
            },
        );
        let s = item_state(&v, None, None, 100);
        assert!(!s.needs);
        assert_eq!(s.state, State::Ok);
        // Running and cancelled never need you.
        assert!(!item_state(&[run("in_progress", "")], None, None, 1).needs);
        assert!(!item_state(&[run("completed", "cancelled")], None, None, 1).needs);
    }

    #[test]
    fn no_run_yet_is_unknown_with_a_line() {
        let s = item_state(&[], None, None, 5);
        assert_eq!(
            (s.state, s.needs, s.text.as_str()),
            (State::Unknown, false, "no run yet")
        );
        let s = item_state(&[], None, Some("no workflow named x"), 5);
        assert_eq!(s.text, "no workflow named x");
    }

    #[test]
    fn workflows_parse_and_match_by_name_file_or_id() {
        let j = r#"[{"id":7,"name":"CI","path":".github/workflows/ci.yml","state":"active"},
                    {"id":9,"name":"Nightly","path":".github/workflows/nightly.yml","state":"disabled_manually"}]"#;
        let w = parse_workflows(j).unwrap();
        assert!(w[0].active && !w[1].active);
        assert_eq!(find_workflow(&w, "ci").map(|x| x.id), Some(7));
        assert_eq!(find_workflow(&w, "nightly.yml").map(|x| x.id), Some(9));
        assert_eq!(find_workflow(&w, "9").map(|x| x.id), Some(9));
        assert_eq!(
            find_workflow(&w, ".github/workflows/ci.yml").map(|x| x.id),
            Some(7)
        );
        assert!(find_workflow(&w, "deploy").is_none());
    }

    #[test]
    fn the_add_field_reads_repo_workflow_and_branch() {
        let (r, s) = parse_add("Acme/Widgets CI@main").unwrap();
        assert_eq!(
            (r.as_str(), s.workflow.as_deref(), s.branch.as_str()),
            ("acme/widgets", Some("CI"), "main")
        );
        let (_, s) = parse_add("acme/widgets deploy prod.yml@release/1").unwrap();
        assert_eq!(
            (s.workflow.as_deref(), s.branch.as_str()),
            (Some("deploy prod.yml"), "release/1")
        );
        let (_, s) = parse_add("acme/widgets @dev").unwrap();
        assert_eq!((s.workflow, s.branch.as_str()), (None, "dev"));
        let (_, s) = parse_add("acme/widgets").unwrap();
        assert_eq!((s.workflow, s.branch.as_str()), (None, "main"));
        let (_, s) = parse_add("acme/widgets nightly").unwrap();
        assert_eq!(
            (s.workflow.as_deref(), s.branch.as_str()),
            (Some("nightly"), "main")
        );
        let (_, s) = parse_add("acme/widgets all@main").unwrap();
        assert_eq!(s.workflow, None);
        for bad in [
            "",
            "widgets",
            "acme/*",
            "acme/widgets ci@",
            "acme/widgets ci@-x",
            "acme/widgets ci@a..b",
            "acme/widgets -ci@main",
            "acme/widgets ci;rm@main",
            "acme/widgets ci@ma in",
        ] {
            assert!(parse_add(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_spec_round_trips_and_names_its_row() {
        let (r, s) = parse_add("acme/widgets nightly@main").unwrap();
        assert_eq!(RunSpec::from_json(&s.to_json().to_string()), s);
        assert_eq!(s.title(), "nightly · main");
        assert_eq!(s.key(&r), "acme/widgets:nightly:main");
        assert_eq!(RunSpec::from_json("junk").branch, "main");
        // No secret or environment ever lands in the spec.
        crate::plan::check_item_spec(&s.to_json()).unwrap();
    }

    #[test]
    fn the_failed_step_is_the_first_step_line() {
        let log = "test\tcargo test\t2026-12-01T10:00:01Z error: boom\ntest\tcargo test\t2026-12-01T10:00:02Z more\n";
        assert_eq!(failed_step(log), Some(("test".into(), "cargo test".into())));
        assert_eq!(failed_step("plain text only\n"), None);
        assert_eq!(failed_step(""), None);
    }

    #[test]
    fn a_log_is_cleaned_and_capped_at_its_end() {
        let raw = "test\tcargo test\t2026-12-01T10:00:01Z \u{1b}[31merror\u{1b}[0m: boom\r\n";
        let c = clean_log(raw, LOG_CAP);
        assert_eq!(c, "test · cargo test │ error: boom\n");
        let big: String = (0..5000)
            .map(|i| format!("line {i} {}\n", "x".repeat(40)))
            .collect();
        let c = clean_log(&big, LOG_CAP);
        assert!(c.len() <= LOG_CAP + 40);
        assert!(c.starts_with("… (earlier lines cut)"));
        assert!(c.trim_end().ends_with(&"x".repeat(40)));
        assert!(c.contains("line 4999"));
        // No cut inside a character.
        let e = "é".repeat(100);
        assert!(tail(&e, 51).is_char_boundary(0));
    }
}
