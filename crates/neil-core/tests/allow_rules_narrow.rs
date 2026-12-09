//! Suggested allow rules (improve PLAN 12.1): exact read-only commands only, the deny-list
//! wins, and config can only narrow (a project file sets none, a later layer only removes).
use neil_core::config::allow::{add_rule, claude_rule, refuse, remove_rule, rules_for};
use neil_core::config::{
    AllowRule, Config, GuardCeiling, ValidateCtx, load_str, merge_narrowing, restrict_cwd, validate,
};

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn valid(c: &Config) -> bool {
    let ok = |_: &str| Ok(());
    validate(
        c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
    .is_ok()
}

fn rule(cwd: &str, command: &str) -> AllowRule {
    AllowRule {
        cwd: cwd.into(),
        command: command.into(),
    }
}

const USER: &str = r#"
[[allow_rules.rule]]
cwd = "/home/demo/app"
command = "git status"

[[allow_rules.rule]]
cwd = "/home/demo/app"
command = "ls -la"
"#;

#[test]
fn read_only_exact_commands_pass() {
    for c in [
        "git status",
        "git diff --stat",
        "git log --oneline -5",
        "ls -la",
        "cat README.md",
        "grep -rn TODO src",
        "wc -l src/main.rs",
    ] {
        assert_eq!(refuse(c), None, "{c}");
    }
}

#[test]
fn deny_list_and_shell_syntax_win() {
    for c in [
        "rm -rf build",
        "git push",
        "git push origin main",
        "gh pr merge 1",
        "curl https://example.com",
        "python3 x.py",
        "bash -c ls",
        "cargo test",
        "ls | sh",
        "ls; rm x",
        "ls && rm x",
        "cat $(whoami)",
        "cat `id`",
        "ls > out",
        "ls *",
        "git *",
        "Bash(*)",
        "cat /etc/passwd",
        "cat ../secret",
        "cat ~/.ssh/id_rsa",
        "git log --output=x",
        "rg --pre ./x foo",
        "git -C /tmp status",
        "git checkout main",
        "git branch -D main",
        "ls  -la",
        " ls",
        "",
        "ls\n",
        "ls\trm",
        "echo hi",
        "./ls",
    ] {
        assert!(refuse(c).is_some(), "{c:?} must be refused");
    }
    assert!(refuse(&"ls ".repeat(100)).is_some());
}

#[test]
fn invalid_rule_fails_validation() {
    let bad = "[[allow_rules.rule]]\ncwd = \"/home/demo/app\"\ncommand = \"git push\"\n";
    assert!(!valid(&load_str(bad).unwrap()));
    let rel = "[[allow_rules.rule]]\ncwd = \"app\"\ncommand = \"ls\"\n";
    assert!(!valid(&load_str(rel).unwrap()));
    let c = load_str(USER).unwrap();
    assert!(valid(&c));
    assert_eq!(c.allow_rules.rule.len(), 2);
    assert!(c.allow_rules.suggest, "suggestions are on by default");
}

#[test]
fn project_layer_cannot_add_rules() {
    let base = load_str("").unwrap();
    let (c, ignored) = restrict_cwd(USER, Some(&base)).unwrap();
    assert!(c.allow_rules.rule.is_empty());
    assert!(
        ignored.iter().any(|k| k.starts_with("allow_rules")),
        "{ignored:?}"
    );
    // Not even on top of a user layer that has rules.
    let user = load_str(USER).unwrap();
    let more = "[[allow_rules.rule]]\ncwd = \"/home/demo/app\"\ncommand = \"cat x\"\n";
    let (c, _) = restrict_cwd(more, Some(&user)).unwrap();
    assert_eq!(c.allow_rules.rule, user.allow_rules.rule);
}

#[test]
fn later_layer_only_removes() {
    let user = load_str(USER).unwrap();
    let later = load_str(
        "[[allow_rules.rule]]\ncwd = \"/home/demo/app\"\ncommand = \"git status\"\n\
         [[allow_rules.rule]]\ncwd = \"/home/demo/app\"\ncommand = \"cat x\"\n",
    )
    .unwrap();
    let m = merge_narrowing(user.clone(), later);
    assert_eq!(
        m.allow_rules.rule,
        vec![rule("/home/demo/app", "git status")]
    );
    // A later layer without rules keeps them; any layer turns suggestions off.
    let off = load_str("[allow_rules]\nsuggest = false\n").unwrap();
    let m = merge_narrowing(user, off);
    assert_eq!(m.allow_rules.rule.len(), 2);
    assert!(!m.allow_rules.suggest);
}

#[test]
fn rules_apply_to_their_exact_directory_only() {
    let c = load_str(USER).unwrap();
    assert_eq!(
        rules_for(&c.allow_rules, "/home/demo/app"),
        vec!["Bash(git status)".to_string(), "Bash(ls -la)".to_string()]
    );
    assert!(rules_for(&c.allow_rules, "/home/demo/app/sub").is_empty());
    assert!(rules_for(&c.allow_rules, "/home/demo").is_empty());
    assert_eq!(claude_rule(&rule("/a", "git diff")), "Bash(git diff)");
}

#[test]
fn accept_and_revoke_edit_the_user_config() {
    let r = rule("/home/demo/app", "git status");
    let text = "# mine\n[global]\nmax_concurrent_sessions = 4\n";
    let added = add_rule(text, &r).unwrap();
    assert!(added.starts_with("# mine\n"));
    assert_eq!(load_str(&added).unwrap().allow_rules.rule, vec![r.clone()]);
    assert_eq!(
        add_rule(&added, &r).unwrap(),
        added,
        "adding twice is a no-op"
    );
    let gone = remove_rule(&added, &r).unwrap();
    assert!(load_str(&gone).unwrap().allow_rules.rule.is_empty());
    assert!(add_rule(text, &rule("/home/demo/app", "rm -rf x")).is_err());
}
