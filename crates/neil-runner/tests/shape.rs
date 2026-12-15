use neil_core::RepoSlug;
use neil_runner::*;
use proptest::prelude::*;
use std::collections::BTreeSet;

fn repo() -> RepoSlug {
    "acme/api".parse().unwrap()
}
fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
fn sha() -> shape::CommitSha {
    shape::CommitSha::new(SHA).unwrap()
}
fn dir() -> (tempfile::TempDir, SafeDir) {
    let t = tempfile::tempdir().unwrap();
    let d = SafeDir::new(t.path(), &[t.path().to_path_buf()]).unwrap();
    (t, d)
}

fn all(d: &SafeDir) -> Vec<Shape> {
    let r = repo();
    vec![
        Shape::GhPrView {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrChecks {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrList {
            repo: r.clone(),
            head: BranchName::new("feat/x").unwrap(),
        },
        Shape::GhPrSearch {
            repo: r.clone(),
            session: neil_runner::CloudSessionRef::new("session_013rdtRmtj82hdAobEo7kNqu").unwrap(),
        },
        Shape::GhPrComment {
            repo: r.clone(),
            number: 7,
            body: Body::new("hi; rm -rf / --force").unwrap(),
        },
        Shape::GhPrReviewRequest {
            repo: r.clone(),
            number: 7,
            reviewers: vec![Login::new("octo").unwrap(), Login::new("cat-1").unwrap()],
        },
        Shape::GhPrReady {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrAutoMerge {
            repo: r.clone(),
            number: 7,
            head: sha(),
        },
        Shape::GhPrLastComment {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhApiGet {
            path: ApiPath::RepoEvents(r.clone()),
            etag: Some(Etag::new("W/\"abc123\"").unwrap()),
        },
        Shape::GitRevParse { dir: d.clone() },
        Shape::GitStatus { dir: d.clone() },
        Shape::GhApiDeleteStatus {
            repo: repo(),
            session: shape::CloudSessionRef::new("session_01AbCdEfGhIj").unwrap(),
        },
        Shape::GhSearchPrs {
            role: PrSearchRole::Author,
        },
        Shape::GhPrChecksLinks {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhRunLogFailed {
            repo: r.clone(),
            run: 4242,
        },
        Shape::GhPrThreads {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrReviewRounds {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhCopilotReviewRequest {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrListLabeled {
            repo: r.clone(),
            label: neil_runner::Label::new("ready to merge").unwrap(),
        },
        Shape::GhPrListOpen { repo: r.clone() },
        Shape::GhPrChecksRequired {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrReviews {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhApiUser,
        Shape::GhPrDetail {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrDiff {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhPrApprove {
            repo: r.clone(),
            number: 7,
            head: sha(),
        },
        Shape::GitMergeBase {
            dir: d.clone(),
            base: BranchName::new("main").unwrap(),
        },
        Shape::GitDiffStat {
            dir: d.clone(),
            base: sha(),
        },
        Shape::GitDiffFile {
            dir: d.clone(),
            base: sha(),
            path: RelPath::new("src/lib.rs").unwrap(),
        },
        Shape::GhIssueList {
            repo: r.clone(),
            assigned_to_me: false,
        },
        Shape::GhIssueView {
            repo: r.clone(),
            number: 7,
        },
        Shape::GhWorkflowList { repo: r.clone() },
        Shape::GhRunList {
            repo: r.clone(),
            workflow: None,
            branch: None,
        },
    ]
}

// Exhaustive: adding a variant without updating NAMES breaks this match.
fn _exhaustive(x: &Shape) {
    match x {
        Shape::GhPrView { .. }
        | Shape::GhPrChecks { .. }
        | Shape::GhPrList { .. }
        | Shape::GhPrSearch { .. }
        | Shape::GhPrComment { .. }
        | Shape::GhPrReviewRequest { .. }
        | Shape::GhPrReady { .. }
        | Shape::GhPrAutoMerge { .. }
        | Shape::GhPrLastComment { .. }
        | Shape::GhApiGet { .. }
        | Shape::GitRevParse { .. }
        | Shape::GitStatus { .. }
        | Shape::GhApiDeleteStatus { .. }
        | Shape::GhSearchPrs { .. }
        | Shape::GhPrChecksLinks { .. }
        | Shape::GhRunLogFailed { .. }
        | Shape::GhPrThreads { .. }
        | Shape::GhPrReviewRounds { .. }
        | Shape::GhCopilotReviewRequest { .. }
        | Shape::GhPrListLabeled { .. }
        | Shape::GhPrListOpen { .. }
        | Shape::GhPrChecksRequired { .. }
        | Shape::GhPrReviews { .. }
        | Shape::GhApiUser
        | Shape::GhPrDetail { .. }
        | Shape::GhPrDiff { .. }
        | Shape::GhPrApprove { .. }
        | Shape::GitMergeBase { .. }
        | Shape::GitDiffStat { .. }
        | Shape::GitDiffFile { .. }
        | Shape::GhIssueList { .. }
        | Shape::GhIssueView { .. } => {}
        Shape::GhWorkflowList { .. } | Shape::GhRunList { .. } => {}
    }
}

#[test]
fn names_cover_all_variants() {
    let (_t, d) = dir();
    let got: BTreeSet<_> = all(&d).iter().map(Shape::name).collect();
    let want: BTreeSet<_> = Shape::NAMES.iter().copied().collect();
    assert_eq!(got, want);
    assert_eq!(Shape::NAMES.len(), 34);
    for w in Shape::WRITE_NAMES {
        assert!(Shape::NAMES.contains(w));
    }
}

#[test]
fn golden_argv() {
    let (_t, d) = dir();
    let p = d.as_str().to_string();
    let git = |rest: &[&str]| {
        let mut v = s(&[
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-C",
            &p,
        ]);
        v.extend(s(rest));
        v
    };
    let want: Vec<(&str, Vec<String>, bool)> = vec![
        (
            "gh",
            s(&[
                "pr",
                "view",
                "7",
                "-R",
                "acme/api",
                "--json",
                neil_runner::shape::PR_VIEW_FIELDS,
            ]),
            false,
        ),
        (
            "gh",
            s(&[
                "pr",
                "checks",
                "7",
                "-R",
                "acme/api",
                "--json",
                "name,state,bucket",
            ]),
            false,
        ),
        (
            "gh",
            s(&[
                "pr",
                "list",
                "-R",
                "acme/api",
                "--head",
                "feat/x",
                "--json",
                "number,url,state",
            ]),
            false,
        ),
        (
            "gh",
            s(&[
                "pr",
                "list",
                "-R",
                "acme/api",
                "--state",
                "all",
                "--search",
                "session_013rdtRmtj82hdAobEo7kNqu",
                "--limit",
                "5",
                "--json",
                "number,url,state",
            ]),
            false,
        ),
        (
            "gh",
            s(&["pr", "comment", "7", "-R", "acme/api", "--body-file", "-"]),
            true,
        ),
        (
            "gh",
            s(&[
                "pr",
                "edit",
                "7",
                "-R",
                "acme/api",
                "--add-reviewer",
                "octo,cat-1",
            ]),
            true,
        ),
        ("gh", s(&["pr", "ready", "7", "-R", "acme/api"]), true),
        (
            "gh",
            s(&[
                "pr",
                "merge",
                "7",
                "-R",
                "acme/api",
                "--auto",
                "--squash",
                "--match-head-commit",
                SHA,
            ]),
            true,
        ),
        (
            "gh",
            s(&["pr", "view", "7", "-R", "acme/api", "--json", "comments"]),
            false,
        ),
        (
            "gh",
            s(&[
                "api",
                "-i",
                "-H",
                "If-None-Match: W/\"abc123\"",
                "repos/acme/api/events?per_page=100",
            ]),
            false,
        ),
        ("git", git(&["rev-parse", "HEAD"]), false),
        (
            "git",
            git(&["--no-optional-locks", "status", "--porcelain=v1"]),
            false,
        ),
    ];
    for (sh, (prog, argv, w)) in all(&d).iter().zip(want) {
        let r = sh.render();
        assert_eq!(r.program(), prog, "{}", sh.name());
        assert_eq!(r.argv(), argv.as_slice(), "{}", sh.name());
        assert_eq!(sh.is_write(), w, "{}", sh.name());
        assert_eq!(r.shape(), sh.name());
        deny_scan(&r).unwrap();
    }
}

#[test]
fn comment_body_goes_to_stdin_only() {
    let sh = Shape::GhPrComment {
        repo: repo(),
        number: 1,
        body: Body::new("push --force tag").unwrap(),
    };
    let r = sh.render();
    assert_eq!(r.stdin(), Some(&b"push --force tag"[..]));
    assert!(r.argv().iter().all(|a| !a.contains("push")));
    deny_scan(&r).unwrap();
}

#[test]
fn no_variant_renders_merge_without_auto() {
    let (_t, d) = dir();
    for sh in all(&d) {
        let a = sh.render().argv().to_vec();
        if a.iter().any(|x| x == "merge") {
            assert!(a.iter().any(|x| x == "--auto"));
        }
    }
}

#[test]
fn newtype_rejections() {
    for b in [
        "--force", "-f", ";rm", "a..b", "", "a b", "x;y", "$(id)", "-x",
    ] {
        assert!(BranchName::new(b).is_err(), "{b:?}");
    }
    assert!(BranchName::new(&"a".repeat(201)).is_err());
    for l in ["-octo", "a,b", "a b", "", "--force", &"a".repeat(40)] {
        assert!(Login::new(l).is_err(), "{l:?}");
    }
    assert!(Body::new("a\0b").is_err());
    assert!(Body::new("  ").is_err());
    assert!(Body::new(&"a".repeat(Body::MAX + 1)).is_err());
    assert!(Body::new(&"a".repeat(Body::MAX)).is_ok());
    let t = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    assert!(SafeDir::new(t.path(), &[other.path().to_path_buf()]).is_err());
    assert!(SafeDir::new(&t.path().join("nope"), &[t.path().to_path_buf()]).is_err());
    assert!(SafeDir::new(&t.path().join(".."), &[t.path().to_path_buf()]).is_err());
}

#[test]
fn commit_sha_is_full_lowercase_hex() {
    assert!(shape::CommitSha::new(SHA).is_ok());
    assert!(shape::CommitSha::new(&"ab".repeat(32)).is_ok());
    for bad in [
        "",
        "0123456",
        &SHA.to_uppercase(),
        &format!("{SHA}0"),
        &format!("-{}", &SHA[1..]),
        &format!("{} ", &SHA[1..]),
        &"g".repeat(40),
        &"a".repeat(63),
        &"a".repeat(65),
        "--force",
    ] {
        assert!(shape::CommitSha::new(bad).is_err(), "{bad:?}");
    }
}

proptest! {
    // Any accepted head sha renders as exactly the value after --match-head-commit and
    // the argv passes deny_scan.
    #[test]
    fn auto_merge_head_is_one_argv_slot(raw in "([0-9a-f]{40}|[0-9a-f]{64}|[0-9a-fA-F -]{0,70})") {
        if let Ok(h) = shape::CommitSha::new(&raw) {
            let r = Shape::GhPrAutoMerge { repo: repo(), number: 1, head: h.clone() }.render();
            prop_assert_eq!(r.argv().len(), 9);
            prop_assert_eq!(&r.argv()[7], "--match-head-commit");
            prop_assert_eq!(&r.argv()[8], h.as_str());
            prop_assert!(deny_scan(&r).is_ok());
        }
    }
}

#[test]
fn deny_scan_catches_each_forbidden_token() {
    for bad in [
        &["push"][..],
        &["push", "--force"],
        &["--force-with-lease"],
        &["--force=true"],
        &["-f"],
        &["-fd"],
        &["-d"],
        &["--delete-branch"],
        &["--admin"],
        &["release", "create"],
        &["tag", "v1"],
        &["pr", "merge", "1"],
        &["pr", "merge", "1", "--squash"],
        &["PUSH"],
    ] {
        assert!(deny_scan_argv("gh", &s(bad)).is_err(), "{bad:?}");
    }
    assert!(deny_scan_argv("sh", &s(&["-c", "id"])).is_err());
    assert!(deny_scan_argv("gh", &s(&["pr", "merge", "1", "--auto"])).is_ok());
}

#[test]
fn validate_rejects_zero_and_empty_reviewers() {
    assert!(
        Shape::GhPrView {
            repo: repo(),
            number: 0
        }
        .validate()
        .is_err()
    );
    assert!(
        Shape::GhPrReviewRequest {
            repo: repo(),
            number: 1,
            reviewers: vec![]
        }
        .validate()
        .is_err()
    );
}

const FORBIDDEN: &[&str] = &[
    "--force",
    "--force-with-lease",
    "--delete-branch",
    "--admin",
    "release",
    "tag",
    "push",
    "-f",
    "-d",
];

proptest! {
    // Accepted newtype values occupy exactly one argv slot, never look like a flag,
    // and any argv that passes deny_scan contains no forbidden token.
    #[test]
    fn newtypes_never_smuggle_flags(raw in "\\PC{0,40}", raw2 in "[-a-zA-Z0-9.,_/ ;]{0,20}") {
        for cand in [raw.as_str(), raw2.as_str()] {
            if let Ok(b) = BranchName::new(cand) {
                prop_assert!(!b.as_str().starts_with('-'));
                let r = Shape::GhPrList { repo: repo(), head: b.clone() }.render();
                prop_assert_eq!(r.argv().len(), 8);
                prop_assert_eq!(&r.argv()[5], b.as_str());
                if deny_scan(&r).is_ok() {
                    prop_assert!(r.argv().iter().all(|a| !FORBIDDEN.contains(&a.to_ascii_lowercase().as_str())));
                }
            }
            if let Ok(l) = Login::new(cand) {
                prop_assert!(!l.as_str().starts_with('-'));
                let r = Shape::GhPrReviewRequest { repo: repo(), number: 1, reviewers: vec![l] }.render();
                prop_assert_eq!(r.argv().len(), 7);
                if deny_scan(&r).is_ok() {
                    prop_assert!(r.argv().iter().all(|a| !FORBIDDEN.contains(&a.to_ascii_lowercase().as_str())));
                }
            }
        }
    }

    // Arbitrary argv containing any forbidden token anywhere is always denied.
    #[test]
    fn arbitrary_argv_with_forbidden_token_denied(
        pre in proptest::collection::vec("[a-z0-9-]{0,8}", 0..5),
        post in proptest::collection::vec("[a-z0-9-]{0,8}", 0..5),
        idx in 0usize..FORBIDDEN.len(),
    ) {
        let mut v = pre;
        v.push(FORBIDDEN[idx].to_string());
        v.extend(post);
        prop_assert!(deny_scan_argv("gh", &v).is_err());
    }
}

// ---- runner policy ----

fn runner(p: RunnerPolicy) -> Runner<MockExec> {
    Runner::new(MockExec::new(), p, Redactor::default())
}

#[tokio::test]
async fn default_policy_denies_writes_without_exec() {
    let r = runner(RunnerPolicy::default());
    for sh in [
        Shape::GhPrAutoMerge {
            repo: repo(),
            number: 1,
            head: sha(),
        },
        Shape::GhPrReady {
            repo: repo(),
            number: 1,
        },
        Shape::GhPrComment {
            repo: repo(),
            number: 1,
            body: Body::new("x").unwrap(),
        },
    ] {
        assert!(matches!(r.run(sh).await, Err(RunnerError::Denied { .. })));
    }
    assert!(r.exec().calls().is_empty());
    assert!(RunnerPolicy::with_writes(&["gh_pr_force_push"]).is_err());
}

#[tokio::test]
async fn output_redacted_and_exit_mapped() {
    let r = runner(RunnerPolicy::default());
    r.exec().ok(
        "gh_pr_view",
        "token ghp_abcdefghijklmnopqrstuvwxyz0123456789 here",
    );
    let o = r
        .run(Shape::GhPrView {
            repo: repo(),
            number: 1,
        })
        .await
        .unwrap();
    assert!(!o.stdout.contains("ghp_"), "{}", o.stdout);
    let r2 = Runner::new(
        MockExec::new(),
        RunnerPolicy::with_writes(&["gh_pr_ready"]).unwrap(),
        Redactor::default(),
    );
    r2.exec().script(
        "gh_pr_ready",
        Ok(Output {
            code: 1,
            stdout: String::new(),
            stderr: "bad xoxb-1234567890-abc".into(),
        }),
    );
    match r2
        .run(Shape::GhPrReady {
            repo: repo(),
            number: 1,
        })
        .await
    {
        Err(RunnerError::Exit { code: 1, stderr }) => assert!(!stderr.contains("xoxb-")),
        o => panic!("{o:?}"),
    }
    // gh pr checks: exit 8 (pending) is not an error.
    r.exec().script(
        "gh_pr_checks",
        Ok(Output {
            code: 8,
            stdout: "[]".into(),
            stderr: String::new(),
        }),
    );
    assert!(
        r.run(Shape::GhPrChecks {
            repo: repo(),
            number: 1
        })
        .await
        .is_ok()
    );
}

#[test]
fn process_env_is_allowlisted() {
    let p = ProcessExec::from_env(
        [
            ("PATH", "/bin"),
            ("HOME", "/h"),
            ("GH_HOST", "x"),
            ("AWS_SECRET_ACCESS_KEY", "s"),
            ("GITHUB_TOKEN", "t"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string())),
    );
    let n = p.env_names();
    for k in [
        "PATH",
        "HOME",
        "GH_HOST",
        "GH_PROMPT_DISABLED",
        "GIT_TERMINAL_PROMPT",
    ] {
        assert!(n.contains(&k), "{k}");
    }
    assert!(!n.contains(&"AWS_SECRET_ACCESS_KEY"));
    assert!(!n.contains(&"GITHUB_TOKEN"));
}

/// gh reads its stored login from the OS keyring (D-Bus on Linux) or its config dir, and
/// needs proxy / CA settings to reach the API; without them it reports "not logged in".
#[test]
fn process_env_keeps_what_gh_needs_for_auth_and_network() {
    let keep = [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_RUNTIME_DIR",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "DBUS_SESSION_BUS_ADDRESS",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "ALL_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
        "all_proxy",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "USER",
        "LOGNAME",
        "LANG",
    ];
    let drop = [
        "GITHUB_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
        "NEIL_SECRET_X",
        "ANTHROPIC_API_KEY",
        "SSH_AUTH_SOCK",
        "LD_PRELOAD",
    ];
    let p = ProcessExec::from_env(
        keep.iter()
            .chain(drop.iter())
            .map(|k| (k.to_string(), "v".to_string())),
    );
    let n = p.env_names();
    for k in keep {
        assert!(n.contains(&k), "{k} kept");
    }
    for k in drop {
        assert!(!n.contains(&k), "{k} dropped");
    }
}

#[cfg(windows)]
#[test]
fn process_env_keeps_windows_profile_vars() {
    let keep = [
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
        "SystemRoot",
        "TEMP",
    ];
    let p = ProcessExec::from_env(keep.map(|k| (k.to_string(), "v".to_string())));
    let n = p.env_names();
    for k in keep {
        assert!(n.contains(&k), "{k} kept");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn process_exec_clears_env_no_shell() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let gh = t.path().join("gh");
    std::fs::write(&gh, "#!/bin/sh\nprintf '%s|' \"$@\"; env; cat\n").unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", t.path().display());
    let exec = ProcessExec::from_env(
        [("PATH", path.as_str()), ("LEAKME", "1")].map(|(a, b)| (a.to_string(), b.to_string())),
    );
    let r = Runner::new(
        exec,
        RunnerPolicy::with_writes(&["gh_pr_comment"]).unwrap(),
        Redactor::default(),
    );
    let o = r
        .run(Shape::GhPrComment {
            repo: repo(),
            number: 3,
            body: Body::new("$(id) `id`").unwrap(),
        })
        .await
        .unwrap();
    assert!(
        o.stdout
            .starts_with("pr|comment|3|-R|acme/api|--body-file|-|"),
        "{}",
        o.stdout
    );
    assert!(!o.stdout.contains("LEAKME"));
    assert!(o.stdout.contains("GH_PROMPT_DISABLED=1"));
    assert!(o.stdout.ends_with("$(id) `id`"), "{}", o.stdout);
}

#[test]
fn api_get_paths_etag_and_scan() {
    let slug = |x: &str| x.parse::<RepoSlug>().unwrap();
    let runs = Shape::GhApiGet {
        path: ApiPath::FailedRuns(slug("acme/push-tool")),
        etag: None,
    };
    let r = runs.render();
    assert_eq!(
        r.argv(),
        s(&[
            "api",
            "-i",
            "repos/acme/push-tool/actions/runs?status=failure&per_page=20"
        ])
        .as_slice()
    );
    // whole-word matching: `push-tool`, `release-bot` and `tag` inside a path are fine
    deny_scan(&r).unwrap();
    let ev = Shape::GhApiGet {
        path: ApiPath::RepoEvents(slug("release-bot/tag-it")),
        etag: Some(Etag::new("\"a1:b/c=\"").unwrap()),
    };
    deny_scan(&ev.render()).unwrap();
    assert_eq!(ev.ok_codes(), &[0, 1]);
    assert!(!ev.is_write());
    assert!(RunnerPolicy::default().allows("gh_api_get"));
    for bad in ["", "abc", "\"a b\"", "\"a\"\n", "W/abc", "\"a\" -f", "'a'"] {
        assert!(Etag::new(bad).is_err(), "{bad:?}");
    }
    for bad in ["-x/y", ".x/y", "x/-y", "x/.y"] {
        // RepoSlug already rejects '-' prefixes; '.' prefixes reach validate().
        if let Ok(rs) = bad.parse::<RepoSlug>() {
            let sh = Shape::GhApiGet {
                path: ApiPath::RepoEvents(rs),
                etag: None,
            };
            assert!(sh.validate().is_err(), "{bad}");
        }
    }
}

#[test]
fn no_shape_pushes_and_raw_git_delete_is_rejected() {
    let (_t, d) = dir();
    for sh in all(&d) {
        assert!(
            sh.render().argv().iter().all(|a| a != "push"),
            "{}",
            sh.name()
        );
    }
    assert!(!Shape::NAMES.contains(&"git_delete_status"));
    assert!(RunnerPolicy::with_writes(&["git_delete_status"]).is_err());
    // the old raw form, with and without hardening, is denied by every scan
    for v in [
        s(&[
            "push",
            "origin",
            "--delete",
            "refs/heads/claude/neil-status/a",
        ]),
        s(&[
            "-c",
            "protocol.ext.allow=never",
            "push",
            "origin",
            "--delete",
            "refs/heads/claude/neil-status/a",
        ]),
    ] {
        assert!(deny_scan_argv("git", &v).is_err());
        assert!(shape::deny_scan_for("git_delete_status", "git", &v).is_err());
        assert!(shape::deny_scan_for("gh_api_delete_status", "git", &v).is_err());
    }
}

#[test]
fn gh_search_prs_argv() {
    for (role, flag) in [
        (PrSearchRole::Author, "--author=@me"),
        (PrSearchRole::ReviewRequested, "--review-requested=@me"),
    ] {
        let sh = Shape::GhSearchPrs { role };
        let r = sh.render();
        assert_eq!(r.program(), "gh");
        assert_eq!(
            r.argv(),
            s(&[
                "search",
                "prs",
                flag,
                "--state=open",
                "--json",
                neil_runner::shape::SEARCH_PRS_FIELDS,
                "--limit",
                "100",
            ])
        );
        assert_eq!(sh.name(), "gh_search_prs");
        assert!(!sh.is_write());
        assert!(sh.validate().is_ok());
    }
    assert!(!Shape::WRITE_NAMES.contains(&"gh_search_prs"));
}

#[test]
fn cloud_discovery_api_paths() {
    let r = repo();
    let get = |path: ApiPath| Shape::GhApiGet { path, etag: None };
    let path = |p: ApiPath| get(p).render().argv().last().cloned().unwrap();
    assert_eq!(path(ApiPath::User), "user");
    assert_eq!(path(ApiPath::Repo(r.clone())), "repos/acme/api");
    assert_eq!(
        path(ApiPath::UserEvents(Login::new("octo-cat").unwrap())),
        "users/octo-cat/events?per_page=100"
    );
    assert_eq!(
        path(ApiPath::ClaudeRefs(r.clone())),
        "repos/acme/api/git/matching-refs/heads/claude"
    );
    let octo = || Login::new("octo").unwrap();
    assert_eq!(
        path(ApiPath::RepoActivity(r.clone(), octo())),
        "repos/acme/api/activity?actor=octo&time_period=month&per_page=100"
    );
    assert_eq!(
        path(ApiPath::OrgRepos(octo())),
        "orgs/octo/repos?sort=pushed&direction=desc&per_page=100"
    );
    assert_eq!(
        path(ApiPath::OwnerRepos(octo())),
        "users/octo/repos?sort=pushed&direction=desc&per_page=100"
    );
    assert_eq!(
        path(ApiPath::UserRepos),
        "user/repos?sort=pushed&direction=desc&per_page=100&affiliation=owner"
    );
    let b = ClaudeBranch::new("claude/adoring-franklin-auyz4s").unwrap();
    assert_eq!(
        path(ApiPath::BranchCommits(r.clone(), b.clone())),
        "repos/acme/api/commits?sha=claude/adoring-franklin-auyz4s&per_page=50"
    );
    let base = shape::BranchName::new("main").unwrap();
    assert_eq!(
        path(ApiPath::Compare(r.clone(), base.clone(), b.clone(), 1)),
        "repos/acme/api/compare/main...claude/adoring-franklin-auyz4s?per_page=50"
    );
    assert_eq!(
        path(ApiPath::Compare(r.clone(), base.clone(), b.clone(), 3)),
        "repos/acme/api/compare/main...claude/adoring-franklin-auyz4s?per_page=50&page=3"
    );
    assert!(shape::BranchName::new("a..b").is_err() && shape::BranchName::new("a b").is_err());
    let sess = shape::CloudSessionRef::new("session_01AbCdEfGhIj").unwrap();
    assert_eq!(
        path(ApiPath::StatusFile(r.clone(), sess.clone())),
        "repos/acme/api/contents/status.json?ref=claude/neil-status/01AbCdEfGhIj"
    );
    for p in [
        ApiPath::StatusFile(r.clone(), sess),
        ApiPath::User,
        ApiPath::Repo(r.clone()),
        ApiPath::UserEvents(Login::new("octo").unwrap()),
        ApiPath::ClaudeRefs(r.clone()),
        ApiPath::RepoActivity(r.clone(), octo()),
        ApiPath::OrgRepos(octo()),
        ApiPath::OwnerRepos(octo()),
        ApiPath::UserRepos,
        ApiPath::Compare(r.clone(), base, b.clone(), 1),
        ApiPath::BranchCommits(r, b),
    ] {
        let sh = get(p);
        sh.validate().unwrap();
        deny_scan(&sh.render()).unwrap();
    }
    for bad in [
        "main",
        "claude",
        "claude/",
        "claude/a..b",
        "claude/a b",
        "claude/a?x=1",
        "claude/a&b",
        "claude/a\n",
        "-claude/x",
        "claude/é",
    ] {
        assert!(ClaudeBranch::new(bad).is_err(), "{bad:?}");
    }
    assert!(Login::new("-x").is_err() && Login::new("a/b").is_err());
}

#[test]
fn api_status_delete_is_fixed_to_the_status_prefix() {
    let sh = Shape::GhApiDeleteStatus {
        repo: repo(),
        session: shape::CloudSessionRef::new("cse_01AbCdEfGhIj").unwrap(),
    };
    sh.validate().unwrap();
    let r = sh.render();
    assert_eq!(
        r.argv(),
        s(&[
            "api",
            "-X",
            "DELETE",
            "repos/acme/api/git/refs/heads/claude/neil-status/01AbCdEfGhIj"
        ])
    );
    assert!(deny_scan(&r).is_ok());
    // the generic scan has no business with it, and nothing else may carry a DELETE
    assert!(!Shape::WRITE_NAMES.contains(&"gh_api_delete_status"));
    for bad in [
        "repos/acme/api/git/refs/heads/main",
        "repos/acme/api/git/refs/heads/claude/other",
        "repos/acme/api/git/refs/heads/claude/neil-status/",
        "repos/acme/api/git/refs/heads/claude/neil-status/a/b",
        "repos/acme/api/git/refs/heads/claude/neil-status/a b",
        "repos/acme/api/issues/1",
    ] {
        let v = s(&["api", "-X", "DELETE", bad]);
        assert!(
            shape::deny_scan_for("gh_api_delete_status", "gh", &v).is_err(),
            "{bad}"
        );
    }
    let v = s(&[
        "api",
        "-X",
        "PUT",
        "repos/a/b/git/refs/heads/claude/neil-status/x",
    ]);
    assert!(shape::deny_scan_for("gh_api_delete_status", "gh", &v).is_err());
    for sh in all(&dir().1) {
        // The three pinned method shapes (each with its own exact scan).
        if !matches!(
            sh.name(),
            "gh_api_delete_status" | "gh_pr_approve" | "gh_copilot_review_request"
        ) {
            assert!(
                !sh.render()
                    .argv()
                    .iter()
                    .any(|a| a == "DELETE" || a == "-X"),
                "{}",
                sh.name()
            );
        }
    }
}

#[test]
fn pr_task_shapes_are_read_only_and_pass_the_deny_scan() {
    let r = repo();
    let links = Shape::GhPrChecksLinks {
        repo: r.clone(),
        number: 7,
    };
    let log = Shape::GhRunLogFailed {
        repo: r.clone(),
        run: 4242,
    };
    let th = Shape::GhPrThreads {
        repo: r.clone(),
        number: 7,
    };
    for sh in [&links, &log, &th] {
        assert!(!sh.is_write(), "{}", sh.name());
        assert!(!Shape::WRITE_NAMES.contains(&sh.name()));
        sh.validate().unwrap();
        deny_scan(&sh.render()).unwrap();
    }
    assert_eq!(
        links.render().argv(),
        s(&[
            "pr",
            "checks",
            "7",
            "-R",
            "acme/api",
            "--json",
            "name,bucket,link"
        ])
    );
    assert_eq!(links.ok_codes(), &[0, 1, 8]);
    assert_eq!(
        log.render().argv(),
        s(&["run", "view", "4242", "-R", "acme/api", "--log-failed"])
    );
    let q = th.render();
    assert_eq!(&q.argv()[..3], &s(&["api", "graphql", "--raw-field"])[..]);
    assert!(q.argv()[3].starts_with("query=query{repository(owner:\"acme\",name:\"api\")"));
    assert!(q.argv()[3].contains("pullRequest(number:7)"));
    // no mutation can be expressed
    assert!(!q.argv()[3].contains("mutation"));
    assert!(
        Shape::GhRunLogFailed {
            repo: r.clone(),
            run: 0
        }
        .validate()
        .is_err()
    );
    assert!(
        Shape::GhPrThreads { repo: r, number: 0 }
            .validate()
            .is_err()
    );
}

/// The two read-only shapes of the stage's pull-request pane (stage-spec §6.3): fixed
/// fields, no write, nothing the deny-scan refuses.
#[test]
fn pr_pane_shapes_are_read_only() {
    let r = repo();
    let detail = Shape::GhPrDetail {
        repo: r.clone(),
        number: 7,
    };
    let diff = Shape::GhPrDiff { repo: r, number: 7 };
    assert_eq!(
        detail.render().argv(),
        s(&[
            "pr",
            "view",
            "7",
            "-R",
            "acme/api",
            "--json",
            neil_runner::shape::PR_DETAIL_FIELDS
        ])
        .as_slice()
    );
    assert_eq!(
        diff.render().argv(),
        s(&["pr", "diff", "7", "-R", "acme/api", "--color=never"]).as_slice()
    );
    for sh in [&detail, &diff] {
        assert!(!sh.is_write(), "{}", sh.name());
        deny_scan(&sh.render()).unwrap();
        assert_eq!(sh.pr().map(|p| p.number), Some(7));
    }
}

#[test]
fn golden_argv_read_only_git_shapes() {
    let (_t, d) = dir();
    let p = d.as_str().to_string();
    let git = |rest: &[&str]| {
        let mut v = s(&[
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-C",
            &p,
        ]);
        v.extend(s(rest));
        v
    };
    let want = [
        git(&["--no-optional-locks", "merge-base", "HEAD", "main"]),
        git(&[
            "-c",
            "diff.autoRefreshIndex=false",
            "--no-optional-locks",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--numstat",
            "-z",
            SHA,
        ]),
        git(&[
            "-c",
            "diff.autoRefreshIndex=false",
            "--no-optional-locks",
            "--literal-pathspecs",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            SHA,
            "--",
            "src/lib.rs",
        ]),
    ];
    let got: Vec<Shape> = all(&d)
        .into_iter()
        .filter(|x| {
            matches!(
                x.name(),
                "git_merge_base" | "git_diff_stat" | "git_diff_file"
            )
        })
        .collect();
    for (sh, argv) in got.iter().zip(want) {
        let r = sh.render();
        assert_eq!(r.program(), "git", "{}", sh.name());
        assert_eq!(r.argv(), argv.as_slice(), "{}", sh.name());
        assert!(!sh.is_write(), "{}", sh.name());
        assert_eq!(sh.ok_codes(), &[0], "{}", sh.name());
        assert!(sh.validate().is_ok());
        deny_scan(&r).unwrap();
    }
    assert_eq!(got[0].name(), "git_merge_base");
    assert_eq!(got[1].name(), "git_diff_stat");
    assert_eq!(got[2].name(), "git_diff_file");
}

#[test]
fn rel_path_accepts_numstat_paths() {
    for ok in [
        "a",
        "src/lib.rs",
        "dir with space/f g.txt",
        "a/.hidden/b",
        "a..b/c",
        "..a",
        "a..",
        "uni/\u{e9}.txt",
        "ab/c:d",
        "x\\y",
    ] {
        assert!(RelPath::new(ok).is_ok(), "{ok:?}");
    }
    let long = "a".repeat(4096);
    assert_eq!(RelPath::new(&long).unwrap().as_str(), long);
    assert_eq!(RelPath::new("a/b").unwrap().to_string(), "a/b");
}

#[test]
fn rel_path_rejects_the_rest() {
    let too_long = "a".repeat(4097);
    for bad in [
        "",
        "-x",
        "--help",
        "/etc/passwd",
        "\\server\\share",
        "..",
        "../x",
        "a/../b",
        "a/..",
        "./..",
        "a//b",
        "a/",
        "a\0b",
        "a\nb",
        "a\rb",
        "C:",
        "c:/x",
        "Z:foo",
        too_long.as_str(),
    ] {
        assert!(RelPath::new(bad).is_err(), "{bad:?}");
    }
}
