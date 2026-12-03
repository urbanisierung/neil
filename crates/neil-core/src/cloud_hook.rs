//! Live status of Claude Code cloud sessions (docs/CLOUD_FOLLOW.md).
//!
//! claude has no public way to read a cloud session's status. A *user-level* hook, installed
//! by the cloud environment's setup script ([`setup_script`]), pushes a tiny orphan commit
//! holding only `status.json` to a temporary branch, `claude/neil-status/<id>` (`<id>` is the
//! session id without its `cse_` / `session_` prefix). The cloud git proxy allows creating
//! and force-updating `claude/*` branches. Neil reads the branch with the user's own git login
//! (`git ls-remote`, one fetch of that ref) and deletes it once the session is done.
//!
//! The hook is plain `sh` + `git`: no model, no agent, no output, always exit 0. The commit
//! has one file, fixed author / committer / date and sorted-key JSON, so the same status is
//! the same commit and nothing is pushed twice. It never touches the work tree, the real
//! index or the session branch (git plumbing only: `hash-object`, `mktree`, `commit-tree`).

/// Branch prefix the hook pushes to.
pub const BRANCH_PREFIX: &str = "claude/neil-status/";
/// `ls-remote` pattern that lists every status branch.
pub const LS_REMOTE_PATTERN: &str = "refs/heads/claude/neil-status/*";
/// The one file on the status branch.
pub const STATUS_FILE: &str = "status.json";
/// The states a hook reports.
pub const STATES: [&str; 3] = ["busy", "idle", "done"];

/// `(hook event, argument of the script, tool-name matcher)`.
pub const EVENTS: [(&str, &str, Option<&str>); 6] = [
    ("UserPromptSubmit", "busy", None),
    ("Stop", "idle", None),
    ("SessionEnd", "done", None),
    ("SubagentStart", "substart", None),
    ("SubagentStop", "substop", None),
    (
        "PostToolUse",
        "tool",
        Some("mcp__claude-code-remote__create_session"),
    ),
];

pub const SCRIPT: &str = r##"#!/bin/sh
# Neil cloud status hook (docs/CLOUD_FOLLOW.md): sh + git only, no output, no model, exit 0.
in=$(cat); exec >/dev/null 2>&1 </dev/null; export LC_ALL=C
[ -n "${CLAUDE_CODE_REMOTE:-}" ] || exit 0
id=${CLAUDE_CODE_REMOTE_SESSION_ID:-}; id=${id#cse_}; id=${id#session_}
case "$id" in ''|*[!A-Za-z0-9_-]*) exit 0;; esac
cd "${CLAUDE_PROJECT_DIR:-.}" && git rev-parse --git-dir || exit 0
D="$HOME/.claude/neil-status/$id"; mkdir -p "$D" || exit 0
if [ "$1" = push ]; then
  t=; command -v timeout && t="timeout 20"; u=$(git remote get-url origin) || exit 0
  [ -z "$(find "$D/pl" -maxdepth 0 -mmin +1)" ] || rmdir "$D/pl"
  while mkdir "$D/pl"; do
    bad=
    while w=$(cat "$D/want") && [ "$w" != "$(cat "$D/pushed")" ]; do
      $t git -c protocol.ext.allow=never push -q --force "$u" "$w:refs/heads/claude/neil-status/$id" &&
        { git update-ref -d "refs/remotes/origin/claude/neil-status/$id"; echo "$w" >"$D/pushed"; } || { bad=1; break; }
    done
    rmdir "$D/pl"; [ -z "$bad" ] || exit 0
    [ "$(cat "$D/want")" != "$(cat "$D/pushed")" ] || exit 0
  done
  exit 0
fi
L="$D/lock"; n=0
until mkdir "$L"; do n=$((n+1)); [ $n -le 30 ] || { rmdir "$L"; mkdir "$L"; break; }; sleep 0.1; done
trap 'rmdir "$L"' EXIT
S="$D/state"; touch "$D/subs" "$D/kids"
f() { printf '%s' "$in" | grep -o "\"$1\" *: *\"[^\"]*\"" | head -n1 | sed 's/^[^:]*: *"//;s/"$//' | tr -cd 'A-Za-z0-9_.:-'; }
case "$1" in
  busy|idle|done) echo "$1" >"$S";;
  substart|substop)
    a=$(f agent_id); [ -n "$a" ] || exit 0
    t=$(f agent_type); [ -n "$t" ] || t=$(grep "^$a " "$D/subs" | cut -d' ' -f2); t=${t:-agent}
    s=running; [ "$1" != substop ] || s=done
    [ -s "$S" ] || echo busy >"$S"
    { grep -v "^$a " "$D/subs"; echo "$a $t $s"; } >"$D/subs.n"; mv "$D/subs.n" "$D/subs";;
  tool)
    [ -s "$S" ] || echo busy >"$S"
    printf '%s' "$in" | grep -o '"tool_response".*' | grep -o '\(cse\|session\)_[A-Za-z0-9]\{8,\}' |
      sed 's/^cse_//;s/^session_//' | grep -vx "$id" >>"$D/kids"
    sort -u "$D/kids" -o "$D/kids";;
  *) exit 0;;
esac
st=$(cat "$S"); st=${st:-idle}
k=$(grep . "$D/kids" | sort -u | sed 's/.*/"&"/' | paste -sd, -)
u=$(grep . "$D/subs" | sort | sed 's/^\([^ ]*\) \([^ ]*\) \([^ ]*\)$/{"id":"\1","state":"\3","type":"\2"}/' | paste -sd, -)
c=$(printf '{"children":[%s],"state":"%s","subagents":[%s],"v":1}\n' "$k" "$st" "$u" | git hash-object -w --stdin |
  { read -r b; printf '100644 blob %s\tstatus.json\n' "$b" | git mktree; } |
  { read -r t; GIT_AUTHOR_NAME=neil GIT_AUTHOR_EMAIL=neil@invalid GIT_AUTHOR_DATE=2000-01-01T00:00:00Z \
      GIT_COMMITTER_NAME=neil GIT_COMMITTER_EMAIL=neil@invalid GIT_COMMITTER_DATE=2000-01-01T00:00:00Z \
      git -c commit.gpgsign=false commit-tree "$t" -m neil-status; })
[ -n "$c" ] || exit 0
[ "$c" != "$(cat "$D/pushed")" ] || exit 0
echo "$c" >"$D/want"
if command -v setsid; then setsid sh "$0" push & else sh "$0" push & fi
exit 0
"##;

/// Delimiter of the heredocs in [`setup_script`]; `SCRIPT` must not contain it.
const HEREDOC_END: &str = "NEIL_HOOK_EOF";

/// A bash script for a claude.ai cloud environment's *setup script* box: it installs the hook
/// at user level (`$HOME/.claude`), so no repository commit is needed and it works in any
/// repository. Idempotent, non-interactive, no secrets, always exits 0 (a failing setup script
/// stops the session from starting). Environment limits: at most 100 lines of at most 200
/// bytes, no control characters.
pub fn setup_script() -> String {
    let events: String = EVENTS
        .iter()
        .map(|(e, a, m)| match m {
            Some(m) => format!("(\"{e}\",\"{a}\",\"{m}\")"),
            None => format!("(\"{e}\",\"{a}\",\"\")"),
        })
        .collect::<Vec<_>>()
        .join(",\n    ");
    format!(
        r#"#!/bin/bash
# Neil cloud status hook, user level (docs/CLOUD_FOLLOW.md). Safe to run again; always exits 0.
d="$HOME/.claude/hooks"; h="$d/neil-status.sh"; f="$HOME/.claude/settings.json"
mkdir -p "$d" || exit 0
cat > "$h" <<'{end}'
{script}{end}
chmod +x "$h" || true
if command -v python3 >/dev/null 2>&1; then
python3 - "$f" "$h" <<'{end}' || true
import json, sys
f, h = sys.argv[1:3]
try:
    d = json.load(open(f))
except FileNotFoundError:
    d = {{}}
except Exception:
    sys.exit(0)
if not isinstance(d, dict) or not isinstance(d.setdefault("hooks", {{}}), dict):
    sys.exit(0)
for ev, st, m in (
    {events},
):
    c = 'sh "%s" %s' % (h, st)
    l = d["hooks"].setdefault(ev, [])
    if isinstance(l, list) and not any(isinstance(x, dict) and any(isinstance(y, dict) and y.get("command") == c for y in x.get("hooks", [])) for x in l):
        e = {{"hooks": [{{"type": "command", "command": c}}]}}
        if m:
            e["matcher"] = m
        l.append(e)
open(f, "w").write(json.dumps(d, indent=2) + "\n")
{end}
fi
exit 0
"#,
        end = HEREDOC_END,
        script = SCRIPT,
        events = events,
    )
}

/// The id part the hook and Neil agree on (`cse_X` / `session_X` → `X`).
pub fn ref_id(cloud_session_id: &str) -> Option<&str> {
    if !crate::claude_ai::valid_session_id(cloud_session_id) {
        return None;
    }
    cloud_session_id
        .strip_prefix("cse_")
        .or_else(|| cloud_session_id.strip_prefix("session_"))
}

/// The remote branch of status `id` (an id from [`ref_id`]).
pub fn status_branch(id: &str) -> String {
    format!("{BRANCH_PREFIX}{id}")
}

/// `(id, sha)` of every status branch in a `git ls-remote` listing. Malformed lines and ids
/// with odd characters are skipped.
pub fn parse_ls_remote(out: &str) -> Vec<(String, String)> {
    let prefix = format!("refs/heads/{BRANCH_PREFIX}");
    out.lines()
        .filter_map(|l| {
            let (sha, name) = l.split_once('\t')?;
            let id = name.trim().strip_prefix(prefix.as_str())?;
            let hex = sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            (hex && matches!(sha.len(), 40 | 64) && valid_token(id))
                .then(|| (id.to_string(), sha.to_string()))
        })
        .collect()
}

fn valid_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

/// One subagent as the hook reports it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SubAgent {
    pub id: String,
    /// The agent type (`Explore`, `general-purpose`, …).
    #[serde(rename = "type")]
    pub kind: String,
    /// `running` or `done`.
    pub state: String,
}

/// What `status.json` says.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloudStatus {
    /// `busy`, `idle` or `done`.
    pub state: String,
    pub subagents: Vec<SubAgent>,
    /// Ids (without prefix) of cloud sessions this session started.
    pub children: Vec<String>,
}

/// Parse `status.json`. Strict: unknown version, state or odd characters in an id → None
/// (the file comes from a remote branch; nothing in it is trusted).
pub fn parse_status(json: &str) -> Option<CloudStatus> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if v["v"] != 1 {
        return None;
    }
    let state = v["state"].as_str().filter(|s| STATES.contains(s))?;
    let strs = |k: &str| -> Option<Vec<String>> {
        v[k].as_array()?
            .iter()
            .map(|x| x.as_str().filter(|s| valid_token(s)).map(str::to_string))
            .collect()
    };
    let children = strs("children")?;
    let subagents = v["subagents"]
        .as_array()?
        .iter()
        .map(|a| {
            let f = |k: &str| a[k].as_str().filter(|s| valid_token(s)).map(str::to_string);
            let state = f("state").filter(|s| s == "running" || s == "done")?;
            Some(SubAgent {
                id: f("id")?,
                kind: f("type")?,
                state,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(CloudStatus {
        state: state.into(),
        subagents,
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};

    fn have(c: &str) -> bool {
        Command::new(c).arg("--version").output().is_ok()
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    /// A scratch "cloud session": a work repository with a local bare origin and a HOME.
    struct Cloud {
        _t: tempfile::TempDir,
        origin: std::path::PathBuf,
        work: std::path::PathBuf,
        home: std::path::PathBuf,
        script: std::path::PathBuf,
    }

    impl Cloud {
        fn new() -> Self {
            let t = tempfile::tempdir().unwrap();
            let (origin, work, home) = (
                t.path().join("o.git"),
                t.path().join("w"),
                t.path().join("h"),
            );
            for d in [&work, &home] {
                std::fs::create_dir_all(d).unwrap();
            }
            git(
                t.path(),
                &["init", "-q", "--bare", origin.to_str().unwrap()],
            );
            git(&work, &["init", "-q"]);
            git(
                &work,
                &["remote", "add", "origin", origin.to_str().unwrap()],
            );
            std::fs::write(work.join("a.txt"), "x").unwrap();
            git(&work, &["add", "a.txt"]);
            git(
                &work,
                &[
                    "-c",
                    "user.name=u",
                    "-c",
                    "user.email=u@x",
                    "commit",
                    "-qm",
                    "init",
                ],
            );
            let script = t.path().join("neil-status.sh");
            std::fs::write(&script, SCRIPT).unwrap();
            Self {
                _t: t,
                origin,
                work,
                home,
                script,
            }
        }

        fn run(&self, arg: &str, stdin: &str, remote: bool) -> Output {
            let mut c = Command::new("sh");
            c.arg(&self.script)
                .arg(arg)
                .current_dir(&self.work)
                .env("HOME", &self.home)
                .env("CLAUDE_PROJECT_DIR", &self.work)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            c.env_remove("CLAUDE_CODE_REMOTE")
                .env_remove("CLAUDE_CODE_REMOTE_SESSION_ID");
            if remote {
                c.env("CLAUDE_CODE_REMOTE", "true")
                    .env("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01AbCdEfGhIj");
            }
            let mut ch = c.spawn().unwrap();
            use std::io::Write;
            ch.stdin
                .take()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            ch.wait_with_output().unwrap()
        }

        /// The branch head once the background push has landed (`want` = expected sha, or
        /// any head when None).
        fn head(&self, want: Option<&str>) -> Option<String> {
            for _ in 0..100 {
                let o = Command::new("git")
                    .args([
                        "rev-parse",
                        "-q",
                        "--verify",
                        "refs/heads/claude/neil-status/01AbCdEfGhIj",
                    ])
                    .current_dir(&self.origin)
                    .output()
                    .unwrap();
                let h = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !h.is_empty() && want.is_none_or(|w| w == h) {
                    return Some(h);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            None
        }

        /// Wait until the background job has finished with `want` (its last step).
        fn settled(&self) {
            let p = self.home.join(".claude/neil-status/01AbCdEfGhIj/pushed");
            for _ in 0..100 {
                if std::fs::read_to_string(&p).ok()
                    == std::fs::read_to_string(
                        self.home.join(".claude/neil-status/01AbCdEfGhIj/want"),
                    )
                    .ok()
                {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("push did not settle");
        }

        fn status(&self, sha: &str) -> String {
            git(&self.origin, &["show", &format!("{sha}:status.json")])
        }

        fn want(&self) -> String {
            std::fs::read_to_string(self.home.join(".claude/neil-status/01AbCdEfGhIj/want"))
                .unwrap()
                .trim()
                .to_string()
        }
    }

    #[test]
    fn script_prints_nothing_for_every_event_and_always_exits_zero() {
        if !have("git") || !have("sh") {
            return;
        }
        let c = Cloud::new();
        let sub = r#"{"agent_id":"a1b2","agent_type":"Explore"}"#;
        let tool = r#"{"tool_response":"{\"session_id\":\"session_01ZzYyXxWwVv\"}"}"#;
        for (arg, input) in [
            ("busy", "{}"),
            ("idle", ""),
            ("done", "{}"),
            ("substart", sub),
            ("substop", sub),
            ("tool", tool),
            ("nonsense", "{}"),
            ("push", ""),
        ] {
            for remote in [true, false] {
                let o = c.run(arg, input, remote);
                assert!(o.status.success(), "{arg} remote={remote}");
                assert!(o.stdout.is_empty(), "{arg}: stdout {:?}", o.stdout);
                assert!(o.stderr.is_empty(), "{arg}: stderr {:?}", o.stderr);
            }
        }
        // outside a repository and without HOME: still silent, still 0
        let o = Command::new("sh")
            .arg(&c.script)
            .arg("busy")
            .current_dir(c.home.as_path())
            .env("CLAUDE_CODE_REMOTE", "true")
            .env("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01AbCdEfGhIj")
            .env("CLAUDE_PROJECT_DIR", &c.home)
            .env("HOME", &c.home)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o.status.success() && o.stdout.is_empty() && o.stderr.is_empty());
    }

    #[test]
    fn script_outside_a_cloud_session_does_nothing() {
        if !have("git") {
            return;
        }
        let c = Cloud::new();
        assert!(c.run("busy", "{}", false).status.success());
        assert!(!c.home.join(".claude").exists());
    }

    #[test]
    fn script_pushes_status_json_only_and_leaves_the_checkout_alone() {
        if !have("git") {
            return;
        }
        let c = Cloud::new();
        let before = (
            git(&c.work, &["status", "--porcelain=v2", "--branch"]),
            git(&c.work, &["for-each-ref"]),
            std::fs::read(c.work.join(".git/index")).unwrap(),
            git(&c.work, &["ls-files", "-s"]),
        );
        let sub = r#"{"hook_event_name":"SubagentStart","agent_id":"a1b2","agent_type":"Explore"}"#;
        assert!(c.run("busy", r#"{"prompt":"hi"}"#, true).status.success());
        assert!(c.run("substart", sub, true).status.success());
        let tool = r#"{"tool_name":"mcp__claude-code-remote__create_session","tool_input":{"prompt":"session_01Other0000"},"tool_response":"{\"session_id\":\"session_01ZzYyXxWwVv\",\"status\":\"x\"}"}"#;
        assert!(c.run("tool", tool, true).status.success());
        let w = c.want();
        let head = c.head(Some(&w)).expect("push landed");
        // one root commit, one file, fixed identity and date
        assert_eq!(git(&c.origin, &["rev-list", "--count", &head]).trim(), "1");
        assert_eq!(
            git(&c.origin, &["ls-tree", "-r", "--name-only", &head]).trim(),
            "status.json"
        );
        assert_eq!(
            git(
                &c.origin,
                &["log", "-1", "--format=%an <%ae> %cn <%ce> %at %ct", &head]
            )
            .trim(),
            "neil <neil@invalid> neil <neil@invalid> 946684800 946684800"
        );
        let json = c.status(&head);
        assert_eq!(
            json.trim(),
            r#"{"children":["01ZzYyXxWwVv"],"state":"busy","subagents":[{"id":"a1b2","state":"running","type":"Explore"}],"v":1}"#
        );
        let s = parse_status(&json).unwrap();
        assert_eq!(s.children, ["01ZzYyXxWwVv"]);
        assert_eq!(s.subagents[0].kind, "Explore");
        // stop → idle, subagent stop → done
        assert!(
            c.run("substop", r#"{"agent_id":"a1b2"}"#, true)
                .status
                .success()
        );
        assert!(c.run("idle", "{}", true).status.success());
        let head2 = c.head(Some(&c.want())).unwrap();
        let s = parse_status(&c.status(&head2)).unwrap();
        assert_eq!(
            (
                s.state.as_str(),
                s.subagents[0].state.as_str(),
                s.subagents[0].kind.as_str()
            ),
            ("idle", "done", "Explore")
        );
        c.settled();
        // the checkout, its real index and its refs are untouched
        let after = (
            git(&c.work, &["status", "--porcelain=v2", "--branch"]),
            git(&c.work, &["for-each-ref"]),
            std::fs::read(c.work.join(".git/index")).unwrap(),
            git(&c.work, &["ls-files", "-s"]),
        );
        assert_eq!(before, after);
        assert_eq!(
            std::fs::read_dir(&c.work).unwrap().count(),
            2,
            "a.txt + .git only"
        );
        // only the status branch exists on origin
        let refs = git(&c.origin, &["for-each-ref", "--format=%(refname)"]);
        assert_eq!(refs.trim(), "refs/heads/claude/neil-status/01AbCdEfGhIj");
    }

    /// Some git versions write a remote-tracking ref when pushing to a URL that names a
    /// configured remote. The hook removes it, so the checkout's refs stay as they were.
    #[test]
    fn a_tracking_ref_written_by_the_push_is_removed() {
        if !have("git") {
            return;
        }
        let c = Cloud::new();
        let tip = git(&c.work, &["rev-parse", "HEAD"]);
        let r = "refs/remotes/origin/claude/neil-status/01AbCdEfGhIj";
        git(&c.work, &["update-ref", r, tip.trim()]);
        assert!(c.run("busy", "{}", true).status.success());
        c.head(Some(&c.want())).unwrap();
        c.settled();
        assert!(!git(&c.work, &["for-each-ref", r]).contains("neil-status"));
    }

    #[test]
    fn same_status_is_the_same_commit_and_is_not_pushed_twice() {
        if !have("git") {
            return;
        }
        let a = Cloud::new();
        let b = Cloud::new();
        for c in [&a, &b] {
            assert!(c.run("busy", "{}", true).status.success());
        }
        let (ha, hb) = (a.head(None).unwrap(), b.head(Some(&b.want())).unwrap());
        assert_eq!(ha, hb, "deterministic across machines");
        // same input again: same commit, nothing new pushed
        assert!(a.run("busy", "{}", true).status.success());
        assert_eq!(a.want(), ha);
        // an unchanged status skips the push: delete the remote branch, run again → not re-pushed
        git(
            &a.origin,
            &[
                "update-ref",
                "-d",
                "refs/heads/claude/neil-status/01AbCdEfGhIj",
            ],
        );
        assert!(a.run("busy", "{}", true).status.success());
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert!(
            git(&a.origin, &["for-each-ref"]).trim().is_empty(),
            "skipped: identical to what was pushed"
        );
        // a changed status pushes again
        assert!(a.run("idle", "{}", true).status.success());
        assert_ne!(a.head(None).unwrap(), ha);
    }

    #[test]
    fn setup_script_fits_environment_limits() {
        let s = setup_script();
        assert!(!SCRIPT.contains(HEREDOC_END));
        assert!(s.lines().count() <= 100, "{} lines", s.lines().count());
        for l in s.lines() {
            assert!(l.len() <= 200, "{} bytes: {l}", l.len());
        }
        assert!(
            !s.chars().any(|c| c.is_control() && c != '\n'),
            "control char"
        );
        assert!(s.ends_with('\n'));
    }

    fn bash_run(script: &Path, home: &Path) -> Output {
        Command::new("bash")
            .arg(script)
            .env("HOME", home)
            .output()
            .unwrap()
    }

    #[test]
    fn setup_script_installs_merges_and_is_idempotent() {
        if !have("bash") || !have("python3") {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let script = t.path().join("setup.sh");
        std::fs::write(&script, setup_script()).unwrap();
        let syn = Command::new("bash")
            .arg("-n")
            .arg(&script)
            .output()
            .unwrap();
        assert!(
            syn.status.success(),
            "{}",
            String::from_utf8_lossy(&syn.stderr)
        );

        let home = t.path().join("h1");
        std::fs::create_dir_all(&home).unwrap();
        assert!(bash_run(&script, &home).status.success());
        let hook = home.join(".claude/hooks/neil-status.sh");
        assert_eq!(std::fs::read_to_string(&hook).unwrap(), SCRIPT);
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(hook.metadata().unwrap().permissions().mode() & 0o111, 0);
        let sp = home.join(".claude/settings.json");
        let first = std::fs::read_to_string(&sp).unwrap();
        let v: serde_json::Value = serde_json::from_str(&first).unwrap();
        for (ev, arg, m) in EVENTS {
            let a = v["hooks"][ev].as_array().unwrap();
            assert_eq!(a.len(), 1, "{ev}");
            assert_eq!(
                a[0]["hooks"][0]["command"],
                format!("sh \"{}\" {arg}", hook.display())
            );
            assert_eq!(a[0]["matcher"].as_str(), m, "{ev}");
        }
        assert_eq!(v["hooks"].as_object().unwrap().len(), EVENTS.len());
        assert!(bash_run(&script, &home).status.success());
        assert_eq!(std::fs::read_to_string(&sp).unwrap(), first, "idempotent");

        // existing settings: other keys and hooks are kept
        let home = t.path().join("h2");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let sp = home.join(".claude/settings.json");
        std::fs::write(
            &sp,
            r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo hi"}]}],"PreToolUse":[]}}"#,
        )
        .unwrap();
        assert!(bash_run(&script, &home).status.success());
        let a = std::fs::read_to_string(&sp).unwrap();
        let v: serde_json::Value = serde_json::from_str(&a).unwrap();
        assert_eq!(v["permissions"]["allow"][0], "Bash(ls)");
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["command"], "echo hi");
        assert!(bash_run(&script, &home).status.success());
        assert_eq!(std::fs::read_to_string(&sp).unwrap(), a);

        // unparsable settings: left alone, still exit 0
        let home = t.path().join("h3");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(home.join(".claude/settings.json"), "{nope").unwrap();
        assert!(bash_run(&script, &home).status.success());
        assert_eq!(
            std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
            "{nope"
        );
    }

    #[test]
    fn ids_listing_and_status_parsing() {
        assert_eq!(
            ref_id("cse_01SsFUkfYRRFXhgxRk3AnhZH"),
            Some("01SsFUkfYRRFXhgxRk3AnhZH")
        );
        assert_eq!(
            ref_id("session_01SsFUkfYRRFXhgxRk3AnhZH"),
            Some("01SsFUkfYRRFXhgxRk3AnhZH")
        );
        assert_eq!(ref_id("--upload-pack=x"), None);
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let out = format!(
            "{a}\trefs/heads/claude/neil-status/X1\n{b}\trefs/heads/claude/neil-status/X2\nzz\trefs/heads/claude/neil-status/X3\n{a}\trefs/heads/claude/other\n{a}\trefs/heads/claude/neil-status/bad id\njunk\n"
        );
        assert_eq!(parse_ls_remote(&out), [("X1".into(), a), ("X2".into(), b)]);

        let ok = r#"{"children":["C1"],"state":"idle","subagents":[{"id":"a1","state":"done","type":"Explore"}],"v":1}"#;
        let s = parse_status(ok).unwrap();
        assert_eq!(
            (s.state.as_str(), s.children.len(), s.subagents.len()),
            ("idle", 1, 1)
        );
        for bad in [
            "",
            "{}",
            r#"{"children":[],"state":"weird","subagents":[],"v":1}"#,
            r#"{"children":[],"state":"idle","subagents":[],"v":2}"#,
            r#"{"children":["a b"],"state":"idle","subagents":[],"v":1}"#,
            r#"{"children":[],"state":"idle","subagents":[{"id":"a","state":"x","type":"t"}],"v":1}"#,
        ] {
            assert!(parse_status(bad).is_none(), "{bad}");
        }
    }
}
