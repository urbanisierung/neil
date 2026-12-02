use neil_tools::{
    EnvRef, Expose, Registry, ToolDef, ToolEnv,
    claude::{McpLaunch, mcp_config, prompt_note, session_tooling, settings},
};

fn gh() -> ToolDef {
    let mut t = ToolDef::new("gh", "gh", "GitHub PRs");
    t.allow = vec![
        "pr view *".into(),
        "pr list".into(),
        "api * --x".into(),
        "run view **".into(),
    ];
    t.deny = vec!["pr view * --web".into()];
    t.env = vec![ToolEnv {
        name: "GH_TOKEN".into(),
        from: "keychain:gh".into(),
        profile: None,
    }];
    t
}

fn strs(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn bash_rules_never_wider_than_patterns() {
    let mut t = gh();
    t.expose = Expose::Bash;
    let s = settings(&[&t]);
    let allow = strs(&s["permissions"]["allow"]);
    // `pr view *` admits no flags, so a prefix rule would be wider: none for it.
    assert_eq!(allow, vec!["Bash(gh pr list)", "Bash(gh run view:*)"]);
    assert!(!allow.iter().any(|a| a.starts_with("Bash(gh api")));
    assert_eq!(strs(&s["permissions"]["deny"]), vec!["Bash(gh pr view:*)"]);
    // A deny that starts with a flag blocks all Bash use (it cannot be a prefix rule).
    t.deny = vec!["--web".into()];
    let s = settings(&[&t]);
    assert_eq!(strs(&s["permissions"]["deny"]), vec!["Bash(gh:*)"]);
}

#[test]
fn mcp_only_denies_direct_bash() {
    let mut t = gh();
    t.bin = "/opt/bin/gh".into();
    let s = settings(&[&t]);
    assert_eq!(
        strs(&s["permissions"]["allow"]),
        vec!["mcp__neil-tools__gh"]
    );
    let deny = strs(&s["permissions"]["deny"]);
    for d in ["Bash(/opt/bin/gh:*)", "Bash(gh:*)", "Bash(gh)"] {
        assert!(deny.contains(&d.to_string()), "{d} in {deny:?}");
    }
}

#[test]
fn mcp_config_only_when_needed() {
    let l = McpLaunch::new("/usr/bin/neil", "/c/tools.toml", Some("work"));
    let mut t = gh();
    let m = mcp_config(&[&t], &l).unwrap();
    assert_eq!(m["mcpServers"]["neil-tools"]["command"], "/usr/bin/neil");
    assert_eq!(
        strs(&m["mcpServers"]["neil-tools"]["args"]),
        vec![
            "tools",
            "mcp",
            "--file",
            "/c/tools.toml",
            "--profile",
            "work"
        ]
    );
    t.expose = Expose::Bash;
    assert!(mcp_config(&[&t], &l).is_none());
}

#[test]
fn tooling_args_contain_no_secrets_and_list_bash_env() {
    let mut r = Registry::default();
    r.upsert(gh()).unwrap();
    let mut k = ToolDef::new("k", "kubectl", "cluster");
    k.expose = Expose::Bash;
    k.allow = vec!["get **".into()];
    k.env = vec![ToolEnv {
        name: "KTOKEN".into(),
        from: "env:K_TOKEN_SRC".into(),
        profile: None,
    }];
    r.upsert(k).unwrap();
    let st = session_tooling(&r, None, &McpLaunch::new("neil", "t.toml", None));
    assert_eq!(st.args[0], "--settings");
    assert!(st.args.contains(&"--mcp-config".to_string()));
    assert!(st.args.contains(&"--append-system-prompt".to_string()));
    // GH_TOKEN belongs to an MCP-only tool: it must not go into Claude's env.
    assert_eq!(
        st.bash_env,
        vec![("KTOKEN".into(), EnvRef::Env("K_TOKEN_SRC".into()))]
    );
    let joined = st.args.join(" ");
    assert!(!joined.contains("keychain:"), "refs stay out of argv");
}

#[test]
fn empty_registry_no_args() {
    let st = session_tooling(&Registry::default(), None, &McpLaunch::new("n", "f", None));
    assert!(st.args.is_empty() && st.bash_env.is_empty());
}

#[test]
fn note_lists_purpose_and_patterns() {
    let t = gh();
    let n = prompt_note(&[&t]);
    assert!(n.contains("GitHub PRs"));
    assert!(n.contains("`pr view *`"));
    assert!(n.contains("mcp__neil-tools__gh"));
}

#[test]
fn extra_servers_merge_into_one_settings_and_mcp_config() {
    use neil_tools::claude::{ExtraServer, session_tooling_with};
    let extra = ExtraServer {
        name: "anu".into(),
        launch: McpLaunch {
            command: "/bin/neil".into(),
            args: vec!["anu".into(), "mcp".into()],
        },
        allow: vec!["mcp__anu__anu_feed".into()],
        note: "## anu note".into(),
    };
    // Without registered tools the extra server alone is configured.
    let st = session_tooling_with(
        &Registry::default(),
        Some("work"),
        &McpLaunch::new("n", "f", Some("work")),
        std::slice::from_ref(&extra),
    );
    let i = |f: &str| st.args.iter().position(|a| a == f).unwrap();
    assert_eq!(st.args.iter().filter(|a| *a == "--mcp-config").count(), 1);
    let mcp: serde_json::Value = serde_json::from_str(&st.args[i("--mcp-config") + 1]).unwrap();
    assert_eq!(
        mcp["mcpServers"]["anu"]["args"],
        serde_json::json!(["anu", "mcp"])
    );
    assert!(mcp["mcpServers"].get("neil-tools").is_none());
    let set: serde_json::Value = serde_json::from_str(&st.args[i("--settings") + 1]).unwrap();
    assert_eq!(
        set["permissions"]["allow"],
        serde_json::json!(["mcp__anu__anu_feed"])
    );
    assert_eq!(st.args[i("--append-system-prompt") + 1], "## anu note");
    // An extra may not take neil's own server name.
    let mut clash = extra.clone();
    clash.name = "neil-tools".into();
    let st = session_tooling_with(
        &Registry::default(),
        None,
        &McpLaunch::new("n", "f", None),
        &[clash],
    );
    assert!(st.args.is_empty());
}
