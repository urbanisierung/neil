//! AI drafting of feedback (docs/FEEDBACK.md); the agent draft box is in `feedback_cmd.rs`.
//!
//! Drafting: one local `claude -p` run with the cheap model, no tools, like `naming.rs`. The
//! model gets only [`neil_runner::feedback::ai_data`]: the scrubbed note and the allowlisted
//! environment facts, never a session, repository, path or config. The answer is parsed
//! strictly and scrubbed again. It counts against the shared daily cap (`organize.max_per_day`,
//! counted by `naming::runs_today`, owner `feedbacker`). Without claude, over the cap or on
//! any failure the plain template is used. Always call it off the UI thread.
//!
use crate::{naming, summarise::day};
use neil_core::config::Config;
use neil_runner::feedback::{EnvFacts, Kind, ai_data, ai_prompt, parse_ai, template};
use neil_storage::{Db, UsageDayRow};
use neil_subscribe::connector::{ClaudeRun, RunCost, envelope_cost};
use std::time::Duration;

pub const OWNER: &str = "feedbacker";
const TIMEOUT: Duration = Duration::from_secs(60);

/// Where a draft text came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Ai,
    /// The plain template, and why (shown to the user).
    Template(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggested {
    pub title: String,
    pub body: String,
    pub hidden: String,
    pub source: Source,
}

fn usage_row(model: &str, day: &str, messages: u64, c: &RunCost) -> UsageDayRow {
    let t = c.tokens.unwrap_or_default();
    UsageDayRow {
        owner_kind: OWNER.into(),
        owner_id: OWNER.into(),
        day: day.into(),
        model: model.into(),
        sidechain: false,
        input: t.input,
        output: t.output,
        cache_read: t.cache_read,
        cache_write_5m: t.cache_write_5m,
        cache_write_1h: t.cache_write_1h,
        messages,
        usd_actual: c.usd,
    }
}

fn fallback(kind: Kind, note: &str, home: Option<&str>, why: impl Into<String>) -> Suggested {
    let d = template(kind, note, home);
    Suggested {
        title: d.title,
        body: d.body,
        hidden: d.hidden,
        source: Source::Template(why.into()),
    }
}

fn ai_result(
    stdout: &str,
    home: Option<&str>,
) -> Result<(neil_runner::feedback::Drafted, RunCost), String> {
    let env: serde_json::Value =
        serde_json::from_str(stdout.trim()).map_err(|_| "output is not JSON")?;
    if env.get("is_error").and_then(|v| v.as_bool()) == Some(true)
        || env
            .get("subtype")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s != "success")
    {
        return Err("claude run failed".into());
    }
    let cost = envelope_cost(&env);
    let text = env.get("result").and_then(|v| v.as_str()).unwrap_or("");
    Ok((parse_ai(text, home)?, cost))
}

/// Drafts title and body from `kind` and an optional `note`. Never fails: the template is the
/// fallback. `claude` is the spawner (a fake in tests).
#[allow(clippy::too_many_arguments)]
pub async fn draft(
    cfg: &Config,
    db: &Db,
    claude: &dyn ClaudeRun,
    bin: &str,
    kind: Kind,
    note: &str,
    env: Option<&EnvFacts>,
    now: i64,
    offset: i32,
    home: Option<&str>,
) -> Suggested {
    if let Err(e) = naming::check(cfg, db, now, offset, false) {
        return fallback(kind, note, home, e.to_string());
    }
    let (model, budget) = (&cfg.organize.model, cfg.organize.budget_usd);
    let dy = day(now, offset);
    let prompt = ai_prompt(&ai_data(kind, note, env, home));
    // Counted before it starts: a failure still counts against the day.
    if db
        .add_usage(&usage_row(model, &dy, 1, &RunCost::default()))
        .is_err()
    {
        return fallback(kind, note, home, "usage not recorded");
    }
    let argv = crate::summarise::argv(model, budget, &prompt);
    let out = claude.run(bin, &argv, TIMEOUT).await;
    match out.and_then(|o| ai_result(&o, home)) {
        Ok((d, cost)) => {
            if cost.usd.is_some() || cost.tokens.is_some() {
                let _ = db.add_usage(&usage_row(model, &dy, 0, &cost));
            }
            Suggested {
                title: d.title,
                body: d.body,
                hidden: d.hidden,
                source: Source::Ai,
            }
        }
        Err(e) => fallback(
            kind,
            note,
            home,
            format!(
                "no AI draft ({})",
                neil_runner::Redactor::default().redact(&e)
            ),
        ),
    }
}

/// The window's side of the feedback dialog. Every hook blocks; the window calls them on a
/// blocking thread.
pub fn gui_hooks(w: &std::sync::Arc<crate::wire::Wire>) -> neil_ui::handle::FeedbackHooks {
    let rt = tokio::runtime::Handle::current();
    let (a, b, c) = (w.clone(), w.clone(), w.clone());
    let bin = w.orchestrator.cfg().global.claude_bin.clone();
    neil_ui::handle::FeedbackHooks {
        env: std::sync::Arc::new(move || crate::feedback_cmd::env_facts(&bin, true)),
        open: {
            let o = w.orchestrator.clone();
            std::sync::Arc::new(move |u: &str| crate::connect::open_url_profile(&o, u))
        },
        draft: std::sync::Arc::new(move |kind, note, env| {
            let cfg = a.orchestrator.cfg();
            let (offset, now) = (
                crate::ledger_cmd::local_offset(),
                crate::ledger_cmd::now_unix(),
            );
            let (bin, claude) =
                crate::summarise::claude_for(&cfg, &a.orchestrator.active_profile());
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .ok();
            let s = rt.block_on(draft(
                &cfg,
                &a.db,
                &claude,
                &bin,
                kind,
                &note,
                env.as_ref(),
                now,
                offset,
                home.as_deref(),
            ));
            let left = naming::remaining(&cfg, &a.db, now, offset);
            neil_ui::handle::FeedbackDrafted {
                title: s.title,
                body: s.body,
                note: match s.source {
                    Source::Ai => format!(
                        "Drafted by AI ({left} of {} drafting runs left today). Edit it, or Ctrl+G to draft again.",
                        cfg.organize.max_per_day
                    ),
                    Source::Template(why) => {
                        format!("Plain template: {why}. Fill in the rest yourself.")
                    }
                },
            }
        }),
        drafts: std::sync::Arc::new(move || crate::feedback_cmd::list_agent(&b.db)),
        remove: std::sync::Arc::new(move |id| crate::feedback_cmd::remove_agent(&c.db, id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::Mutex;

    const NOW: i64 = 1_796_256_000;

    struct Fake(Result<String, String>, Mutex<Vec<Vec<String>>>);

    #[async_trait]
    impl ClaudeRun for Fake {
        async fn run(&self, _p: &str, a: &[String], _t: Duration) -> Result<String, String> {
            self.1.lock().unwrap().push(a.to_vec());
            self.0.clone()
        }
    }

    fn fake(r: Result<String, String>) -> Fake {
        Fake(r, Mutex::new(vec![]))
    }

    fn env_json(result: &str) -> String {
        serde_json::json!({"type":"result","subtype":"success","is_error":false,
            "result":result,"total_cost_usd":0.001,"usage":{"input_tokens":100,"output_tokens":20}})
        .to_string()
    }

    fn cfg() -> Config {
        neil_core::config::load_str("").unwrap()
    }

    async fn run(f: &Fake, db: &Db, c: &Config, note: &str) -> Suggested {
        draft(
            c,
            db,
            f,
            "claude",
            Kind::Bug,
            note,
            None,
            NOW,
            0,
            Some("/home/jane"),
        )
        .await
    }

    #[tokio::test]
    async fn ai_draft_is_scrubbed_counted_and_gets_only_the_note() {
        let db = Db::open_in_memory().unwrap();
        let f = fake(Ok(env_json(
            r#"{"title":"Palette dies","body":"At /home/jane/x, mail a@b.co"}"#,
        )));
        let s = run(&f, &db, &cfg(), "palette dies, session SECRET-REPO-NAME").await;
        assert_eq!(s.source, Source::Ai);
        assert_eq!(s.title, "Palette dies");
        assert!(!s.body.contains("jane") && !s.body.contains("a@b.co"));
        assert_eq!(naming::runs_today(&db, NOW, 0), 1);
        let calls = f.1.lock().unwrap();
        let p = calls[0].iter().find(|a| a.contains("<<<DATA")).unwrap();
        assert!(p.contains("note: palette dies") && !p.contains("home/jane"));
        assert!(
            calls[0].contains(&"haiku".to_string())
                || calls[0].iter().any(|a| a == &cfg().organize.model)
        );
    }

    #[tokio::test]
    async fn template_when_claude_fails_or_garbage() {
        let db = Db::open_in_memory().unwrap();
        for r in [
            Err("spawn failed".to_string()),
            Ok(env_json("not json at all")),
        ] {
            let s = run(&fake(r), &db, &cfg(), "it dies").await;
            assert!(matches!(s.source, Source::Template(_)));
            assert_eq!(s.title, "it dies");
        }
    }

    #[tokio::test]
    async fn template_without_a_run_when_the_cap_is_used_up() {
        let db = Db::open_in_memory().unwrap();
        let mut c = cfg();
        c.organize.max_per_day = 1;
        let f = fake(Ok(env_json(r#"{"title":"t","body":"b"}"#)));
        assert_eq!(run(&f, &db, &c, "x").await.source, Source::Ai);
        let s = run(&f, &db, &c, "x").await;
        assert!(matches!(s.source, Source::Template(_)));
        assert_eq!(f.1.lock().unwrap().len(), 1, "no second spawn");
    }
}
