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
    }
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
    for a in [Comment, RequestReview, MarkReady, EnableAutoMerge] {
        assert!(permits(Keelstack, a));
    }
    assert!(permits(Bosun, Comment) && permits(Bosun, RequestReview));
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
