use neil_runner::*;
use static_assertions::assert_not_impl_any;

assert_not_impl_any!(Secret: std::fmt::Debug, std::fmt::Display, Clone, serde::Serialize);
assert_not_impl_any!(Redactor: std::fmt::Debug, Clone, serde::Serialize);

#[test]
fn each_pattern_redacted() {
    let r = Redactor::default();
    for (input, leak) in [
        ("tok ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 x", "ghp_ABC"),
        ("gho_abcdefghijklmnop1234", "gho_abc"),
        (
            "github_pat_11ABCDEFG0123456789_abcdefghijkl",
            "github_pat_11",
        ),
        ("xoxb-123456789012-abcdefABCDEF", "xoxb-1234"),
        ("xoxp-1234567890-zzz", "xoxp-1234"),
        ("key sk-ant-api03-abcdefghijk_lmn", "sk-ant-api03"),
        ("sk-proj1234567890abcdefXYZ", "sk-proj1234"),
        ("AKIAIOSFODNN7EXAMPLE", "AKIAIOSFODNN7"),
        ("Authorization: Bearer eyJhbGciOi.payload.sig", "eyJhbGciOi"),
        (
            "https://hooks.slack.com/services/T000/B000/XXXXXXXX",
            "T000/B000",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----",
            "MIIEow",
        ),
        ("password=hunter2&x=1", "hunter2"),
        ("API_KEY: abc123def", "abc123def"),
        (r#"{"client_secret":"s3cr3t"}"#, "s3cr3t"),
    ] {
        let out = r.redact(input);
        assert!(!out.contains(leak), "{input:?} -> {out:?}");
        assert!(out.contains("[REDACTED]"), "{input:?} -> {out:?}");
    }
    assert_eq!(
        r.redact("plain text, nothing here"),
        "plain text, nothing here"
    );
}

#[test]
fn registered_secret_redacted() {
    let s = Secret::from_reader_line(&mut &b"correct-horse-battery\n"[..]).unwrap();
    assert_eq!(s.expose(), "correct-horse-battery");
    let r = Redactor::new(&[&s]);
    assert_eq!(r.redact("x correct-horse-battery y"), "x [REDACTED] y");
    assert!(Secret::from_reader_line(&mut &b"\n"[..]).is_err());
}

#[test]
fn json_deep() {
    let s = Secret::from_reader_line(&mut &b"zzsecretzz"[..]).unwrap();
    let r = Redactor::new(&[&s]);
    let mut v = serde_json::json!({
        "a": [{"b": "zzsecretzz"}, "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123"],
        "nested": {"github_token": 12345, "apiKey": "x", "ok": "fine"},
        "zzsecretzz": 1
    });
    r.redact_json(&mut v);
    let t = v.to_string();
    for leak in ["zzsecretzz", "ghp_", "12345"] {
        assert!(!t.contains(leak), "{t}");
    }
    assert_eq!(v["nested"]["ok"], "fine");
    assert_eq!(v["nested"]["github_token"], "[REDACTED]");
}

#[test]
fn web_launch_token_redacted() {
    let r = Redactor::default();
    let tok = "0123456789abcdef".repeat(4);
    let out = r.redact(&format!("open http://127.0.0.1:7341/auth/{tok} now"));
    assert!(!out.contains(&tok), "{out}");
    assert!(out.contains("/auth/[REDACTED]"), "{out}");
    let cookie = r.redact(&format!("Cookie: neil_token_7341={tok}"));
    assert!(!cookie.contains(&tok), "{cookie}");
}
