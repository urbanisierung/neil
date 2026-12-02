use neil_core::config::*;

fn st(src: &str) -> Config {
    load_str(&format!("[bridges.slack_threads]\n{src}")).unwrap()
}
fn errs(src: &str) -> Vec<String> {
    let c = st(src);
    let ceil = GuardCeiling {
        verbs: &[],
        shapes: &[],
        fields: &[],
        overlay: &[],
    };
    let ok = |_: &str| -> Result<(), String> { Ok(()) };
    let ctx = ValidateCtx {
        ceiling: &ceil,
        compile_expr: &ok,
    };
    match validate(&c, &ctx) {
        Ok(()) => vec![],
        Err(v) => v
            .iter()
            .map(|e| e.to_string())
            .filter(|e| e.contains("slack_threads"))
            .collect(),
    }
}

#[test]
fn defaults() {
    let t = st("enabled = true\n").bridges.slack_threads.unwrap();
    assert_eq!(t.credential, "keychain:slack-user");
    assert_eq!(t.poll_secs, 60);
    assert!(errs("enabled = true\n").is_empty());
}

#[test]
fn token_key_is_refused() {
    assert!(load_str("[bridges.slack_threads]\ntoken = \"xoxp-1\"\n").is_err());
}

#[test]
fn bad_values_are_reported() {
    let e = errs(
        "credential = \"xoxp-123\"\nchannels = [\"general\"]\npoll_secs = 5\nworkspace_host = \"https://x\"\n",
    );
    let has = |k: &str| e.iter().any(|x| x.contains(k));
    assert!(has("credential"), "{e:?}");
    assert!(has("claude_user_id"), "{e:?}");
    assert!(has("channels"), "{e:?}");
    assert!(has("poll_secs"), "{e:?}");
    assert!(has("workspace_host"), "{e:?}");
    assert!(
        errs(
            "credential = \"env:SLACK_USER\"\nclaude_user_id = \"U0CLAUDE\"\nchannels = [\"C01\"]\n"
        )
        .is_empty()
    );
}

#[test]
fn later_layer_only_narrows() {
    let base = st(
        "enabled = true\nclaude_user_id = \"U1\"\nchannels = [\"C1\", \"C2\"]\npoll_secs = 60\n",
    );
    let over = st(
        "enabled = true\nclaude_user_id = \"U9\"\nchannels = [\"C2\", \"C3\"]\npoll_secs = 15\ncredential = \"env:X\"\n",
    );
    let t = merge_narrowing(base, over).bridges.slack_threads.unwrap();
    assert!(t.enabled);
    assert_eq!(t.claude_user_id, "U1");
    assert_eq!(t.channels, ["C2"]);
    assert_eq!(t.poll_secs, 60);
    assert_eq!(t.credential, "keychain:slack-user");
    let none = merge_narrowing(Config::default(), st("enabled = true\n"));
    assert!(none.bridges.slack_threads.is_none());
}
