#![cfg(unix)]
use neil_tools::{
    EnvRef, SecretSource, ToolDef, ToolEnv, ToolOutput,
    run::{health as health_once, invoke as invoke_once},
};
use zeroize::Zeroizing;

struct Fake;
impl SecretSource for Fake {
    fn resolve(&self, r: &EnvRef) -> Result<Zeroizing<String>, String> {
        match r {
            EnvRef::Keychain(n) if n == "tok" => Ok(Zeroizing::new("s3cr3t-value".into())),
            _ => Err("missing".into()),
        }
    }
}

// ETXTBSY: a parallel test can fork while another test's freshly written
// script still has its write fd open, so exec fails with "Text file busy".
// That race is in the test harness, not the code under test: retry it.
async fn invoke(
    t: &ToolDef,
    args: &[String],
    p: Option<&str>,
    s: &dyn SecretSource,
) -> Result<ToolOutput, String> {
    for _ in 0..20 {
        match invoke_once(t, args, p, s).await {
            Err(e) if e.contains("Text file busy") => {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await
            }
            r => return r,
        }
    }
    invoke_once(t, args, p, s).await
}

async fn health(t: &ToolDef, p: Option<&str>, s: &dyn SecretSource) -> Result<ToolOutput, String> {
    for _ in 0..20 {
        match health_once(t, p, s).await {
            Err(e) if e.contains("Text file busy") => {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await
            }
            r => return r,
        }
    }
    health_once(t, p, s).await
}

fn sh(script: &str) -> ToolDef {
    let d = tempfile::tempdir().unwrap().keep();
    let p = d.join("tool.sh");
    std::fs::write(&p, format!("#!/bin/sh\n{script}\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut t = ToolDef::new("t", p.to_str().unwrap(), "test tool");
    t.allow = vec!["echo *".into()];
    t
}

fn a(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

#[tokio::test]
async fn secret_reaches_child_but_is_masked() {
    let mut t = sh("echo \"tok=$TOK\"; echo \"home=${HOME:+set}\"; echo \"leak=${CARGO:-none}\"");
    t.env = vec![ToolEnv {
        name: "TOK".into(),
        from: "keychain:tok".into(),
        profile: None,
    }];
    let o = invoke(&t, &a("echo hi"), None, &Fake).await.unwrap();
    assert!(o.ok());
    assert!(o.stdout.contains("tok=[REDACTED]"), "{}", o.stdout);
    assert!(!o.stdout.contains("s3cr3t"));
    assert!(o.stdout.contains("home=set"));
    assert!(
        o.stdout.contains("leak=none"),
        "env not cleared: {}",
        o.stdout
    );
}

#[tokio::test]
async fn denied_never_runs() {
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("ran");
    let t = sh(&format!("touch {}", marker.display()));
    let e = invoke(&t, &a("rm -rf /"), None, &Fake).await.unwrap_err();
    assert!(e.starts_with("denied"));
    assert!(!marker.exists());
}

#[tokio::test]
async fn missing_secret_fails_closed() {
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("ran");
    let mut t = sh(&format!("touch {}", marker.display()));
    t.env = vec![ToolEnv {
        name: "TOK".into(),
        from: "keychain:nope".into(),
        profile: None,
    }];
    assert!(invoke(&t, &a("echo"), None, &Fake).await.is_err());
    assert!(health(&t, None, &Fake).await.is_err());
    assert!(!marker.exists());
}

#[tokio::test]
async fn timeout_and_exit_code() {
    let mut t = sh("sleep 5");
    t.timeout_secs = 1;
    let o = invoke(&t, &a("echo"), None, &Fake).await.unwrap();
    assert!(o.timed_out && !o.ok());
    let t = sh("exit 3");
    assert_eq!(health(&t, None, &Fake).await.unwrap().code, Some(3));
}

#[tokio::test]
async fn args_are_not_shell_interpreted() {
    let t = sh("printf '%s|' \"$@\"");
    let o = invoke(&t, &["echo".into(), "$(id);x".into()], None, &Fake)
        .await
        .unwrap();
    assert_eq!(o.stdout, "echo|$(id);x|");
}

#[tokio::test]
async fn huge_output_is_capped() {
    let t = sh("head -c 3000000 /dev/zero | tr '\\0' a; echo done >&2");
    let o = invoke(&t, &a("echo"), None, &Fake).await.unwrap();
    assert!(o.ok(), "{o:?}");
    let max = neil_tools::run::MAX_OUTPUT;
    assert!(o.stdout.len() <= max + 64, "{}", o.stdout.len());
    assert!(
        o.stdout
            .ends_with(&format!("[truncated {} bytes]", 3_000_000 - max))
    );
    assert_eq!(o.stderr, "done\n");
}

#[tokio::test]
async fn secret_straddling_the_cut_is_masked() {
    let max = neil_tools::run::MAX_OUTPUT;
    let mut t = sh(&format!(
        "head -c {} /dev/zero | tr '\\0' a; printf '%s' \"$TOK\"; head -c 5000 /dev/zero | tr '\\0' b",
        max - 5
    ));
    t.env = vec![ToolEnv {
        name: "TOK".into(),
        from: "keychain:tok".into(),
        profile: None,
    }];
    let o = invoke(&t, &a("echo"), None, &Fake).await.unwrap();
    assert!(o.ok());
    assert!(!o.stdout.contains("s3cr3"), "secret prefix leaked");
    assert!(o.stdout.contains("[REDACTED]"));
    // Fully masked output is not longer than cap + marker + note.
    assert!(o.stdout.len() <= max + 64);
}
