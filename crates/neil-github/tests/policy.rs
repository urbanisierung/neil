use neil_core::{PrRef, config::load_str};
use neil_github::*;
use neil_runner::{Body, Login, deny_scan};

fn pr() -> PrRef {
    PrRef {
        repo: "acme/api".parse().unwrap(),
        number: 3,
    }
}
fn args() -> ActionArgs {
    ActionArgs {
        body: Some(Body::new("hi").unwrap()),
        reviewers: vec![Login::new("octo").unwrap()],
        head: Some(neil_runner::shape::CommitSha::new(&"c".repeat(40)).unwrap()),
    }
}

#[test]
fn auto_merge_needs_and_binds_the_head_commit() {
    let s = shape_for(GhAction::EnableAutoMerge, &pr(), args()).unwrap();
    let argv = s.render().argv().to_vec();
    let i = argv
        .iter()
        .position(|a| a == "--match-head-commit")
        .unwrap();
    assert_eq!(argv[i + 1], "c".repeat(40));
    let no_head = ActionArgs {
        head: None,
        ..args()
    };
    assert_eq!(
        shape_for(GhAction::EnableAutoMerge, &pr(), no_head),
        Err(PolicyError::MissingArg("head"))
    );
}

#[test]
fn table() {
    use GhAction::*;
    use PolicyKind::*;
    for k in [Keelstack, Bosun, PolicyKind::None] {
        for a in [
            DirectMerge,
            ForcePush,
            DeleteBranch,
            CreateTag,
            CreateRelease,
        ] {
            assert!(!permits(k, a), "{k:?} {a:?}");
        }
    }
    for a in GhAction::ALL {
        assert!(!permits(PolicyKind::None, a));
    }
    for a in [
        Comment,
        RequestReview,
        RequestCopilot,
        MarkReady,
        EnableAutoMerge,
    ] {
        assert!(permits(Keelstack, a));
    }
    assert!(permits(Bosun, Comment) && permits(Bosun, RequestReview));
    assert!(permits(Bosun, RequestCopilot));
    assert_eq!(RequestCopilot.label(), "request copilot");
    assert!(!permits(Bosun, MarkReady) && !permits(Bosun, EnableAutoMerge));
    assert_eq!(PolicyKind::parse("keelstack"), Keelstack);
    assert_eq!(PolicyKind::parse("KEELSTACK"), PolicyKind::None);
}

#[test]
fn shape_for_forbidden_errs_and_rest_pass_deny_scan() {
    for a in GhAction::ALL {
        match shape_for(a, &pr(), args()) {
            Ok(s) => {
                assert!(!a.is_forbidden());
                assert!(s.is_write());
                deny_scan(&s.render()).unwrap();
            }
            Err(e) => assert_eq!(e, PolicyError::Forbidden(a)),
        }
    }
    assert_eq!(
        shape_for(GhAction::RequestCopilot, &pr(), ActionArgs::default())
            .unwrap()
            .name(),
        "gh_copilot_review_request"
    );
    assert!(shape_for(GhAction::Comment, &pr(), ActionArgs::default()).is_err());
    assert!(shape_for(GhAction::RequestReview, &pr(), ActionArgs::default()).is_err());
}

fn repo_cfg(policy: &str, auto_merge: Option<bool>) -> neil_core::config::Repo {
    let flow = auto_merge
        .map(|b| format!("[repos.review_flow]\nauto_merge = {b}\n"))
        .unwrap_or_default();
    let src = format!(
        "[[environments]]\nid=\"default\"\ncloud_env_id=\"e\"\n[[repos]]\nslug=\"acme/api\"\npolicy=\"{policy}\"\n{flow}"
    );
    load_str(&src).unwrap().repos.remove(0)
}

#[test]
fn auto_merge_gated_by_repo_flag() {
    use GhAction::EnableAutoMerge;
    assert!(permits_repo(
        &repo_cfg("bosun", Some(true)),
        EnableAutoMerge
    ));
    assert!(!permits_repo(
        &repo_cfg("bosun", Some(false)),
        EnableAutoMerge
    ));
    assert!(!permits_repo(&repo_cfg("bosun", None), EnableAutoMerge));
    assert!(permits_repo(
        &repo_cfg("keelstack", Some(true)),
        EnableAutoMerge
    ));
    assert!(!permits_repo(
        &repo_cfg("keelstack", Some(false)),
        EnableAutoMerge
    ));
    assert!(!permits_repo(
        &repo_cfg("none", Some(true)),
        EnableAutoMerge
    ));
    assert!(!permits_repo(
        &repo_cfg("keelstack", Some(true)),
        GhAction::DirectMerge
    ));
}

#[test]
fn verdicts_match_permits_repo_and_say_why() {
    for (policy, am) in [
        ("keelstack", Some(true)),
        ("keelstack", Some(false)),
        ("bosun", Some(true)),
        ("bosun", None),
        ("none", Some(true)),
        ("weird", None),
    ] {
        let r = repo_cfg(policy, am);
        let v = verdicts(Some(&r));
        assert_eq!(v.len(), GhAction::ALL.len());
        for x in &v {
            assert_eq!(x.allowed, permits_repo(&r, x.action), "{policy} {x:?}");
            assert!(!x.reason.is_empty() && x.reason.len() <= 40);
            if x.action.is_forbidden() {
                assert_eq!((x.allowed, x.reason), (false, "never permitted"));
            }
        }
        assert_eq!(
            &v[..4].iter().map(|x| x.action).collect::<Vec<_>>(),
            &GhAction::FLOW
        );
    }
    let k = verdict(&repo_cfg("keelstack", Some(true)), GhAction::MarkReady);
    assert_eq!((k.allowed, k.reason), (true, "allowed by keelstack"));
    let b = verdict(&repo_cfg("bosun", Some(true)), GhAction::MarkReady);
    assert_eq!((b.allowed, b.reason), (false, "not allowed by bosun"));
    let m = verdict(
        &repo_cfg("keelstack", Some(false)),
        GhAction::EnableAutoMerge,
    );
    assert_eq!(
        (m.allowed, m.reason),
        (false, "needs review_flow.auto_merge")
    );
    let n = verdict(&repo_cfg("weird", None), GhAction::Comment);
    assert_eq!((n.allowed, n.reason), (false, "no policy: read-only"));
    assert!(verdicts(None).iter().all(|x| !x.allowed));
    assert_eq!(GhAction::EnableAutoMerge.label(), "auto-merge");
}
