//! Slack thread following (Claude Tag): CLI commands, the background poller and
//! "open in Slack". The token is resolved from the OS keychain or an env var named by
//! `bridges.slack_threads.credential`; nothing works without it (fail closed).
use crate::{cli::SlackCmd, wire};
use anyhow::{Result, anyhow, bail};
use neil_bridge::slack_threads::{
    HttpSlackApi, SlackApi, ThreadPoller, follow_link, parse_thread_link, resolve_credential,
    sanitize_line, send_reply,
};
use neil_core::config::{Config, SlackThreads};
use neil_runner::{Redactor, Secret};
use neil_storage::{Db, SlackThreadRow};
use std::{io::Read, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// Test/mock override of the API base: a loopback mock only, and only in debug builds.
/// A release build refuses to run with it set, so it cannot redirect the token.
const BASE_ENV: &str = "NEIL_SLACK_API_BASE";

/// The API base override from `NEIL_SLACK_API_BASE`, if any. `Err` when it is set but not
/// allowed: not a loopback URL, or this is a release build (fail closed: no Slack call).
fn base_override(v: Option<String>, debug: bool) -> Result<Option<String>> {
    match v.filter(|b| !b.is_empty()) {
        None => Ok(None),
        Some(b) if debug && HttpSlackApi::is_loopback_base(&b) => Ok(Some(b)),
        Some(_) if debug => {
            bail!("{BASE_ENV} must be a loopback URL (127.0.0.1, [::1], localhost)")
        }
        Some(_) => bail!("{BASE_ENV} is only honoured in debug builds; unset it"),
    }
}

pub fn settings(cfg: &Config) -> Result<&SlackThreads> {
    match &cfg.bridges.slack_threads {
        Some(t) if t.enabled => Ok(t),
        _ => bail!("Slack thread following is off: set [bridges.slack_threads] enabled = true"),
    }
}

#[cfg(feature = "keychain")]
fn keychain(name: &str) -> Option<Secret> {
    Secret::from_keychain("neil", name).ok()
}
#[cfg(not(feature = "keychain"))]
fn keychain(_: &str) -> Option<Secret> {
    None
}

/// Token for `profile`, plus a redactor that knows it.
pub fn api(t: &SlackThreads, profile: &str) -> Result<(Arc<dyn SlackApi>, Redactor)> {
    let (api, red) = http_api(t, profile)?;
    Ok((Arc::new(api), red))
}

/// The concrete client (for `auth.test` details in `neil connect`).
pub fn http_api(t: &SlackThreads, profile: &str) -> Result<(HttpSlackApi, Redactor)> {
    let tok = resolve_credential(&t.credential, profile, &keychain).ok_or_else(|| {
        anyhow!(
            "no Slack token for profile {profile:?} ({}); store one with `neil connect slack-threads` or set the env var",
            t.credential
        )
    })?;
    let red = Redactor::new(&[&tok]);
    let base = base_override(std::env::var(BASE_ENV).ok(), cfg!(debug_assertions))?;
    let api = match base {
        Some(b) => HttpSlackApi::with_base(&b, tok)?,
        None => HttpSlackApi::new(tok),
    };
    Ok((api, red))
}

/// Hand a followed thread's link to the system browser / Slack app. Only links that
/// parse as `https://<workspace>.slack.com/archives/…` are ever opened; one argv entry
/// to a fixed program, no shell.
pub fn open_link(link: &str) -> Result<(), String> {
    if parse_thread_link(link).is_none() {
        return Err("refusing to open a link that is not a Slack thread".into());
    }
    #[cfg(target_os = "macos")]
    let (prog, args): (&str, Vec<&str>) = ("open", vec![link]);
    #[cfg(all(unix, not(target_os = "macos")))]
    let (prog, args): (&str, Vec<&str>) = ("xdg-open", vec![link]);
    #[cfg(windows)]
    let (prog, args): (&str, Vec<&str>) = ("rundll32", vec!["url.dll,FileProtocolHandler", link]);
    use std::process::{Command, Stdio};
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start {prog}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Poll in the background for the default profile while the app runs. Silent no-op when
/// the feature is off or no token is configured (logged once, no token in the log).
pub fn spawn(w: &wire::Wire, profile: Option<&str>, stop: CancellationToken) {
    let Ok(t) = settings(&w.cfg).cloned() else {
        return;
    };
    let Ok(profile) = wire::resolve_profile(&w.cfg, profile) else {
        return;
    };
    let profile = profile.as_str();
    let (api, red) = match api(&t, profile) {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!("slack threads: {e}");
            return;
        }
    };
    let mut p = ThreadPoller::new(api, w.db.clone(), t, profile, red);
    tokio::spawn(async move {
        loop {
            let r = p.tick(now()).await;
            if let Some(e) = r.error {
                tracing::warn!("slack threads: {e}");
            }
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
        }
    });
}

/// The followed thread as the GUI list shows it. `last_text` is the stored redacted
/// preview; the link is only ever opened through [`open_link`], which checks it again.
#[cfg(any(feature = "gui", test))]
fn item(r: &SlackThreadRow) -> neil_ui::SlackThreadItem {
    neil_ui::SlackThreadItem {
        id: r.id,
        title: sanitize_line(&r.title),
        unread: r.unread,
        claude_active: r.claude_active,
        last_author: sanitize_line(&r.last_author),
        last_text: sanitize_line(&r.last_text),
        link_ok: parse_thread_link(&r.link).is_some(),
        updated_at: r.updated_at,
    }
}

/// One GUI act. Returns the toast line; errors are the `Display` of the typed errors
/// (never a token or message text).
#[cfg(any(feature = "gui", test))]
async fn run_act(
    db: &Db,
    t: &SlackThreads,
    profile: &str,
    act: neil_ui::SlackAct,
) -> Result<String, String> {
    use neil_ui::SlackAct;
    match act {
        SlackAct::Open(id) => {
            let row = db.slack_thread(id).map_err(|e| e.to_string())?;
            open_link(&row.link)?;
            db.mark_slack_read(id).map_err(|e| e.to_string())?;
            Ok("Opened the thread in Slack".into())
        }
        SlackAct::Read(id) => {
            db.mark_slack_read(id).map_err(|e| e.to_string())?;
            Ok("Marked read".into())
        }
        SlackAct::Unfollow(id) => {
            db.dismiss_slack_thread(id).map_err(|e| e.to_string())?;
            Ok("Unfollowed".into())
        }
        SlackAct::Reply { id, text, mention } => {
            let row = db.slack_thread(id).map_err(|e| e.to_string())?;
            let (api, red) = api(t, &row.profile).map_err(|e| e.to_string())?;
            send_reply(
                api.as_ref(),
                db,
                &t.claude_user_id,
                &red,
                id,
                &text,
                mention,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok("Reply sent".into())
        }
        SlackAct::Follow(link) => {
            let (api, red) = api(t, profile).map_err(|e| e.to_string())?;
            let r = follow_link(api.as_ref(), db, profile, &t.claude_user_id, &red, &link)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("Following thread {}", r.id))
        }
    }
}

/// The GUI's Slack surface for the active profile; `None` (no palette entries) while the
/// feature is off. A missing token does not hide it: each act then says what is missing.
#[cfg(feature = "gui")]
pub fn gui_handle(w: &wire::Wire, profile: Option<&str>) -> Option<neil_ui::gui::SlackHandle> {
    let t = settings(&w.cfg).ok()?.clone();
    let profile = wire::resolve_profile(&w.cfg, profile).ok()?;
    let (db, p) = (w.db.clone(), profile.clone());
    let list = move || {
        db.slack_threads(Some(&p))
            .map(|rows| rows.iter().map(item).collect())
            .unwrap_or_default()
    };
    let db = w.db.clone();
    let act = move |a: neil_ui::SlackAct| -> neil_ui::gui::SlackFuture {
        let (db, t, profile) = (db.clone(), t.clone(), profile.clone());
        Box::pin(async move { run_act(&db, &t, &profile, a).await })
    };
    Some(neil_ui::gui::SlackHandle {
        list: Arc::new(list),
        act: Arc::new(act),
    })
}

/// One terminal line. Every stored text field is sanitised again here (rows stored by
/// older versions may hold escape sequences from Slack).
fn row_line(r: &SlackThreadRow) -> String {
    let dot = if r.unread > 0 { "●" } else { " " };
    let who = if r.claude_active { "claude" } else { "" };
    let last = sanitize_line(&r.last_text);
    format!(
        "{dot} {:>4}  {:<3} {:<6} {:<4} {}  {}",
        r.id,
        r.unread,
        who,
        sanitize_line(&r.source),
        sanitize_line(&r.title),
        if last.is_empty() {
            String::new()
        } else {
            format!("— {last}")
        }
    )
}

/// JSON escapes C0 controls but not C1 or bidi characters: sanitise the text fields.
fn row_json(r: &SlackThreadRow) -> serde_json::Value {
    let s = |x: &str| sanitize_line(x);
    serde_json::json!({
        "id": r.id, "profile": s(&r.profile), "channel": s(&r.channel),
        "thread_ts": s(&r.thread_ts), "link": s(&r.link), "title": s(&r.title),
        "source": s(&r.source), "claude_active": r.claude_active, "unread": r.unread,
        "reply_count": r.reply_count, "last_author": s(&r.last_author),
        "last_text": s(&r.last_text), "updated_at": r.updated_at,
    })
}

fn open_db(paths: &[PathBuf]) -> Result<(Config, Db)> {
    let cfg = wire::load_validated(paths).map_err(|es| {
        anyhow!(
            es.iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;
    let dir = wire::data_dir(&cfg);
    std::fs::create_dir_all(&dir)?;
    let db = Db::open(&dir.join("neil.db"))?;
    Ok((cfg, db))
}

pub async fn cli(paths: &[PathBuf], profile: Option<&str>, cmd: SlackCmd) -> Result<ExitCode> {
    let (cfg, db) = open_db(paths)?;
    let t = settings(&cfg)?.clone();
    let profile = wire::resolve_profile(&cfg, profile)?;
    match cmd {
        SlackCmd::List { json, all } => {
            let rows = db.slack_threads((!all).then_some(profile.as_str()))?;
            if json {
                let v: Vec<_> = rows.iter().map(row_json).collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else if rows.is_empty() {
                println!("no followed threads (neil slack follow <link>)");
            } else {
                rows.iter().for_each(|r| println!("{}", row_line(r)));
            }
        }
        SlackCmd::Follow { link } => {
            let (api, red) = api(&t, &profile)?;
            let r =
                follow_link(api.as_ref(), &db, &profile, &t.claude_user_id, &red, &link).await?;
            println!("{}", row_line(&r));
        }
        SlackCmd::Reply { id, text, mention } => {
            let row = db.slack_thread(id)?;
            let text = if text == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                text
            };
            let (api, red) = api(&t, &row.profile)?;
            send_reply(
                api.as_ref(),
                &db,
                &t.claude_user_id,
                &red,
                id,
                &text,
                mention,
            )
            .await?;
            println!("posted to thread {id}");
        }
        SlackCmd::Open { id } => {
            let row = db.slack_thread(id)?;
            open_link(&row.link).map_err(|e| anyhow!(e))?;
            db.mark_slack_read(id)?;
        }
        SlackCmd::Read { id } => db.mark_slack_read(id)?,
        SlackCmd::Unfollow { id } => db.dismiss_slack_thread(id)?,
        SlackCmd::Poll => {
            let (api, red) = api(&t, &profile)?;
            let mut p = ThreadPoller::new(api, db.clone(), t, &profile, red);
            let r = p.tick(now()).await;
            if let Some(e) = r.error {
                eprintln!("slack: {e}");
                return Ok(ExitCode::from(1));
            }
            println!(
                "discovered {} · polled {} · {} new unread",
                r.discovered, r.polled, r.new_unread
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_ui::SlackAct;

    fn cfg() -> SlackThreads {
        SlackThreads {
            enabled: true,
            ..Default::default()
        }
    }

    fn db_with(link: &str) -> (Db, i64) {
        let db = Db::open_in_memory().unwrap();
        let r = db
            .subscribe_slack_thread("default", "C1", "1700000000.000100", link, "t", "link")
            .unwrap();
        (db, r.id)
    }

    #[test]
    fn item_marks_a_non_slack_link_as_not_openable() {
        let (db, id) = db_with("https://evil.example/archives/C1/p1700000000000100");
        let it = item(&db.slack_thread(id).unwrap());
        assert!(!it.link_ok);
        let (db, id) = db_with("https://acme.slack.com/archives/C1/p1700000000000100");
        assert!(item(&db.slack_thread(id).unwrap()).link_ok);
    }

    #[test]
    fn open_refuses_a_foreign_link_and_leaves_unread_alone() {
        let (db, id) = db_with("https://evil.example/archives/C1/p1700000000000100");
        let r = block(run_act(&db, &cfg(), "default", SlackAct::Open(id)));
        assert!(r.is_err());
    }

    #[test]
    fn read_and_unfollow_update_the_db() {
        let (db, id) = db_with("https://acme.slack.com/archives/C1/p1700000000000100");
        let r = block(run_act(&db, &cfg(), "default", SlackAct::Read(id)));
        assert_eq!(r.unwrap(), "Marked read");
        let r = block(run_act(&db, &cfg(), "default", SlackAct::Unfollow(id)));
        assert_eq!(r.unwrap(), "Unfollowed");
        assert!(db.slack_threads(Some("default")).unwrap().is_empty());
    }

    #[test]
    fn reply_to_an_unknown_thread_is_an_error_line() {
        let db = Db::open_in_memory().unwrap();
        let act = SlackAct::Reply {
            id: 99,
            text: "x".into(),
            mention: true,
        };
        assert!(block(run_act(&db, &cfg(), "default", act)).is_err());
    }

    #[test]
    fn row_line_strips_escapes_from_stored_rows() {
        let db = Db::open_in_memory().unwrap();
        let evil = "a\x1b]52;c;eA==\x07\u{9b}31m\u{202e}b";
        let r = db
            .subscribe_slack_thread(
                "default",
                "C1",
                "1700000000.000100",
                "https://acme.slack.com/archives/C1/p1700000000000100",
                evil,
                "link",
            )
            .unwrap();
        let mut row = db.slack_thread(r.id).unwrap();
        row.last_text = evil.into();
        row.last_author = evil.into();
        let bad = |s: &str| s.chars().any(neil_bridge::slack_threads::is_unsafe_char);
        let line = row_line(&row);
        assert!(!bad(&line), "{line:?}");
        assert!(line.contains("a ]52;c;eA== 31m b"), "{line:?}");
        let json = row_json(&row).to_string();
        assert!(!json.contains("\\u001b") && !bad(&json), "{json}");
        let it = item(&row);
        assert!(!bad(&it.title) && !bad(&it.last_text) && !bad(&it.last_author));
    }

    #[test]
    fn base_override_only_loopback_in_debug() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(base_override(None, true).unwrap(), None);
        assert_eq!(base_override(some(""), false).unwrap(), None);
        assert_eq!(
            base_override(some("http://127.0.0.1:9"), true).unwrap(),
            some("http://127.0.0.1:9")
        );
        for bad in [
            "https://evil.example",
            "http://localhost:@evil.example",
            "https://slack.com/api",
        ] {
            assert!(base_override(some(bad), true).is_err(), "{bad}");
        }
        // Release builds refuse any override, loopback included.
        assert!(base_override(some("http://127.0.0.1:9"), false).is_err());
    }

    fn block<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }
}
