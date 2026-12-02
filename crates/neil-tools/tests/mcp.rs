use neil_tools::{EnvRef, Expose, Registry, SecretSource, ToolDef, mcp::Server};
use serde_json::{Value, json};
use zeroize::Zeroizing;

struct NoSecrets;
impl SecretSource for NoSecrets {
    fn resolve(&self, _: &EnvRef) -> Result<Zeroizing<String>, String> {
        Err("none".into())
    }
}

fn server() -> Server {
    let mut r = Registry::default();
    let mut t = ToolDef::new(
        "echo",
        if cfg!(windows) { "cmd" } else { "echo" },
        "Echo things",
    );
    t.allow = vec!["hello *".into()];
    r.upsert(t).unwrap();
    let mut b = ToolDef::new("bashonly", "x", "not over mcp");
    b.expose = Expose::Bash;
    r.upsert(b).unwrap();
    let mut w = ToolDef::new("worktool", "x", "work profile only");
    w.profiles = vec!["work".into()];
    r.upsert(w).unwrap();
    Server {
        registry: r,
        profile: None,
        secrets: Box::new(NoSecrets),
    }
}

async fn call(s: &Server, m: Value) -> Value {
    s.handle(&m).await.unwrap()
}

#[tokio::test]
async fn initialize_and_list() {
    let s = server();
    let r = call(
        &s,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}),
    )
    .await;
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert!(
        s.handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await
            .is_none()
    );
    let l = call(&s, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await;
    let tools = l["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1, "bash-only and other-profile tools hidden");
    assert_eq!(tools[0]["name"], "echo");
    assert!(
        tools[0]["description"]
            .as_str()
            .unwrap()
            .contains("Echo things")
    );
    assert!(
        tools[0]["description"]
            .as_str()
            .unwrap()
            .contains("hello *")
    );
}

#[tokio::test]
async fn denied_call_is_error_result() {
    let s = server();
    let r = call(
        &s,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"args":["bye"]}}}),
    )
    .await;
    assert_eq!(r["result"]["isError"], true);
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("denied")
    );
}

#[tokio::test]
async fn unknown_and_hidden_tools_rejected() {
    let s = server();
    for name in ["nope", "bashonly", "worktool"] {
        let r = call(
            &s,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":name,"arguments":{"args":[]}}}),
        )
        .await;
        assert!(r["error"].is_object(), "{name}");
    }
    let r = call(
        &s,
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"echo","arguments":{"args":[1]}}}),
    )
    .await;
    assert!(r["error"].is_object());
}

#[cfg(unix)]
#[tokio::test]
async fn allowed_call_runs_over_stdio() {
    let s = server();
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":{"args":["hello","world"]}}}"#,
        "\nnot json\n"
    );
    let mut out = Vec::new();
    s.serve(tokio::io::BufReader::new(input.as_bytes()), &mut out)
        .await
        .unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    let text = lines[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("exit: 0") && text.contains("hello world"),
        "{text}"
    );
    assert_eq!(lines[1]["error"]["code"], -32700);
}

#[test]
fn unknown_method() {
    let s = server();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let r = rt.block_on(call(&s, json!({"jsonrpc":"2.0","id":9,"method":"x"})));
    assert_eq!(r["error"]["code"], -32601);
}
