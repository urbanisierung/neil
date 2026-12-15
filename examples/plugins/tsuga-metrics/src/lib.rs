//! neil plugin `tsuga-metrics` (API v2): one GET per poll, one `tsuga-metrics.metric` event
//! per log level. neil charts them (docs/CHARTS.md). Parsing is plain Rust, tested natively.

/// `{"counts": {"error": 12, "warn": 40}}` -> metric events (kind, JSON data).
pub fn metrics(body: &str) -> Result<Vec<(&'static str, String)>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("json: {e}"))?;
    let counts = v.get("counts").ok_or("no `counts` in the answer")?;
    let mut out = vec![];
    for (level, series) in [("error", "errors"), ("warn", "warnings")] {
        let Some(n) = counts.get(level).and_then(|n| n.as_f64()) else {
            continue;
        };
        let data = serde_json::json!({
            "chart": "log levels", "series": series, "value": n, "unit": "logs"
        });
        out.push(("tsuga-metrics.metric", data.to_string()));
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
mod plugin {
    wit_bindgen::generate!({ path: "../../../crates/neil-plugin/wit-v2", world: "plugin" });
    use neil::plugin::host;
    use neil::plugin::types::HttpReq;

    struct Tsuga;
    impl Guest for Tsuga {
        fn on_event(_ev: Event) -> Result<(), String> {
            Ok(())
        }
        fn on_command(ctx: CommandContext) -> Result<(), String> {
            Err(format!("unknown command {}", ctx.command))
        }
        fn run_step(kind: String, _input_json: String) -> Result<String, String> {
            Err(format!("unknown step {kind}"))
        }
        fn on_action(ctx: ActionContext) -> Result<String, String> {
            Err(format!("unknown action {}", ctx.action))
        }
        fn poll(cursor: Option<String>) -> Result<Option<String>, String> {
            let resp = host::http_request(&HttpReq {
                method: "GET".into(),
                url: "https://api.tsuga.example/v1/logs/levels?window=5m".into(),
                headers: vec![],
                body: None,
                secret: Some("tsuga".into()),
            })
            .map_err(|e| format!("http: {e:?}"))?;
            if resp.status != 200 {
                return Err(format!("tsuga: http status {}", resp.status));
            }
            for (kind, data) in super::metrics(&String::from_utf8_lossy(&resp.body))? {
                host::emit_event(kind, &data).map_err(|e| format!("emit: {e:?}"))?;
            }
            Ok(cursor)
        }
    }
    export!(Tsuga);
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_become_metric_events() {
        let m = super::metrics(r#"{"counts":{"error":3,"warn":9.5,"info":100}}"#).unwrap();
        assert_eq!(m.len(), 2);
        let d: serde_json::Value = serde_json::from_str(&m[0].1).unwrap();
        assert_eq!((d["series"].as_str(), d["value"].as_f64()), (Some("errors"), Some(3.0)));
        assert!(super::metrics("{}").is_err() && super::metrics("nope").is_err());
    }
}
