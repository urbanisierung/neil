//! API v2 host test fixture: a tiny connector.
wit_bindgen::generate!({ path: "../../wit-v2", world: "plugin" });

use neil::plugin::host;
use neil::plugin::types::{Header, HttpReq};

struct P;

fn get(url: &str, secret: Option<&str>) -> Result<(u16, String), String> {
    let r = host::http_request(&HttpReq {
        method: "GET".into(),
        url: url.into(),
        headers: vec![Header {
            name: "Accept".into(),
            value: "application/json".into(),
        }],
        body: None,
        secret: secret.map(String::from),
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok((r.status, String::from_utf8_lossy(&r.body).into_owned()))
}

impl Guest for P {
    fn on_event(_ev: Event) -> Result<(), String> {
        Ok(())
    }

    fn on_command(ctx: CommandContext) -> Result<(), String> {
        match ctx.command.as_str() {
            // Hangs inside the guest: fuel / epoch must stop it.
            "spin" => {
                let mut x = 0u64;
                loop {
                    x = x.wrapping_add(std::hint::black_box(1));
                }
            }
            // A request to a host the manifest does not declare.
            "evil" => get("https://evil.example.org/", None).map(|_| ()),
            "http-plain" => get("http://api.example.com/", None).map(|_| ()),
            "ip" => get("https://127.0.0.1/", None).map(|_| ()),
            "big" => get("https://api.example.com/big", None).map(|_| ()),
            // The body of the answer is reported back through notify (redacted).
            "show" => {
                let (s, b) = get("https://api.example.com/echo", Some("tracker"))?;
                host::notify(&format!("status {s}"), &b).map_err(|e| format!("{e:?}"))
            }
            "slow" => get("https://api.example.com/slow", None).map(|_| ()),
            "stranger" => get("https://api.example.com/echo", Some("nope")).map(|_| ()),
            "kv-fill" => {
                for i in 0..1000 {
                    host::kv_set(&format!("k{i}"), "v").map_err(|e| format!("{i}: {e:?}"))?;
                }
                Ok(())
            }
            other => Err(format!("unknown {other}")),
        }
    }

    fn run_step(_kind: String, input_json: String) -> Result<String, String> {
        Ok(input_json)
    }

    fn poll(cursor: Option<String>) -> Result<Option<String>, String> {
        // kv: count the polls, survive restarts.
        let n: u64 = host::kv_get("polls")
            .map_err(|e| format!("{e:?}"))?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
            + 1;
        host::kv_set("polls", &n.to_string()).map_err(|e| format!("{e:?}"))?;
        let since = cursor.unwrap_or_else(|| "0".into());
        let (status, body) = get(
            &format!("https://api.example.com/issues?since={since}"),
            Some("tracker"),
        )?;
        if status != 200 {
            return Err(format!("status {status}"));
        }
        // The body is `<next cursor>` on the first line, then one title per line.
        let mut lines = body.lines();
        let next = lines.next().unwrap_or("0").to_string();
        for title in lines {
            let data = format!("{{\"title\":\"{title}\",\"url\":\"https://x.example/{title}\"}}");
            host::emit_event("fx2.issue", &data).map_err(|e| format!("{e:?}"))?;
        }
        // An undeclared kind is refused by the host.
        if host::emit_event("fx2.undeclared", "{}").is_ok() {
            return Err("undeclared kind accepted".into());
        }
        Ok(Some(next))
    }

    fn on_action(ctx: ActionContext) -> Result<String, String> {
        match ctx.action.as_str() {
            "echo" => Ok(ctx.args_json),
            "polls" => Ok(host::kv_get("polls")
                .map_err(|e| format!("{e:?}"))?
                .unwrap_or_default()),
            // Events may only be emitted inside `poll`.
            "emit" => Ok(format!("{:?}", host::emit_event("fx2.issue", "{}").err())),
            // Hangs inside the guest (an item action that never answers): the deadline
            // must stop it.
            "spin" => {
                let mut x = 0u64;
                loop {
                    x = x.wrapping_add(std::hint::black_box(1));
                }
            }
            "hang-poll" => {
                get("https://api.example.com/slow", None)?;
                Ok("done".into())
            }
            other => Err(format!("unknown {other}")),
        }
    }
}

export!(P);
