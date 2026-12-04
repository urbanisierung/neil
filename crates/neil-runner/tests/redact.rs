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

#[test]
fn registered_secret_masked_by_every_redactor() {
    // Built before the secret is known: still masks it (one shared set).
    let early = Redactor::default();
    let v = "q9Zt7unprefixedValueKx2";
    register_secret(v);
    let late = Redactor::default();
    for r in [&early, &late] {
        let out = r.redact(&format!("auth failed for {v}!"));
        assert!(!out.contains(v), "{out}");
        assert!(out.contains("[REDACTED]"), "{out}");
    }
    let mut j = serde_json::json!({ "error": format!("x {v} y"), "n": [v] });
    early.redact_json(&mut j);
    assert!(!j.to_string().contains(v), "{j}");
}

#[test]
fn resolving_a_secret_registers_it() {
    let v = "Hq3resolvedFromStdinZ8";
    let _s = Secret::from_reader_line(&mut format!("{v}\n").as_bytes()).unwrap();
    let out = Redactor::default().redact(&format!("echo {v}"));
    assert!(!out.contains(v), "{out}");
}

#[test]
fn short_values_are_not_registered() {
    // Too short to mask safely: masking would eat ordinary words.
    register_secret("abc12");
    assert_eq!(Redactor::default().redact("abc12 stays"), "abc12 stays");
}

#[test]
fn secret_named_env_vars_are_registered() {
    let (tok, plain) = ("envTokValue0p9o8i7u", "notASecretPathValue1");
    register_env_secrets([
        ("GH_TOKEN".to_string(), tok.to_string()),
        ("HOME".to_string(), plain.to_string()),
    ]);
    let out = Redactor::default().redact(&format!("{tok} {plain}"));
    assert!(!out.contains(tok), "{out}");
    assert!(out.contains(plain), "{out}");
}

#[test]
fn http_json_bodies_stay_valid_json() {
    let r = neil_runner::Redactor::default();
    let body = r#"{"default_branch":"main","security":{"secret_scanning":{"status":"on"}},"commits":[{"commit":{"message":"fix: token: \"abc\" ghp_abcdefghijklmnop0123"}}]}"#;
    let raw = format!("HTTP/2.0 200 OK\r\nEtag: W/\"x\"\r\n\r\n{body}");
    // as text the body breaks
    assert!(serde_json::from_str::<serde_json::Value>(&r.redact(body)).is_err());
    let out = r.redact_http(&raw);
    let json = out.split("\r\n\r\n").nth(1).unwrap();
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(v["default_branch"], "main");
    assert!(!out.contains("ghp_abcdefghijklmnop0123"), "{out}");
    assert!(out.starts_with("HTTP/2.0 200 OK\r\nEtag"));
    // not HTTP, or not JSON: plain text redaction
    assert_eq!(
        r.redact_http("ghp_abcdefghijklmnop0123"),
        r.redact("ghp_abcdefghijklmnop0123")
    );
    assert!(
        !r.redact_http("HTTP/2.0 200 OK\n\nplain ghp_abcdefghijklmnop0123")
            .contains("ghp_abc")
    );
}

#[test]
fn space_separated_secret_flag_values_are_masked() {
    let r = Redactor::default();
    for (input, leak) in [
        ("neil run --token abc123", "abc123"),
        ("tool --api-key abc123 --json", "abc123"),
        ("tool --api_key abc123", "abc123"),
        ("tool --password hunter2x", "hunter2x"),
        ("tool --password \"two words\"", "two words"),
        ("tool --client-secret 's3 cret'", "s3 cret"),
        ("tool -token abc123", "abc123"),
        ("--token abc123", "abc123"),
        ("a --token one --password two", "two"),
    ] {
        let out = r.redact(input);
        assert!(!out.contains(leak), "{input} -> {out}");
        assert!(out.contains("[REDACTED]"), "{input} -> {out}");
    }
    // Flag name stays readable, later flags survive.
    assert_eq!(
        r.redact("tool --api-key abc123 --json"),
        "tool --api-key [REDACTED] --json"
    );
}

#[test]
fn equals_form_still_masked() {
    let r = Redactor::default();
    let out = r.redact("tool --token=abc123 --password=zzz999");
    assert!(!out.contains("abc123") && !out.contains("zzz999"), "{out}");
}

#[test]
fn non_secret_flags_are_not_masked() {
    let r = Redactor::default();
    for input in [
        "tool --port 8080 --profile work",
        "tool -p 8080",
        "tool -p work --name demo",
        "tool --output out.json --verbose",
        "tool --token-stdin --json",
        "tool --token",
        "tool --token --json",
        "tool --count 5",
    ] {
        assert_eq!(r.redact(input), input);
    }
}
