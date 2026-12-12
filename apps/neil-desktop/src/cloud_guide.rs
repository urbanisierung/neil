//! The app side of the "Try cloud discovery" guide (`neil_ui::cloud_guide`).
//!
//! ONE place holds every live check of the guide: [`live_hooks`]. The pass/fail of the guide's
//! steps comes from the doctor ([`crate::cloud_doctor`]: `doctor` hook, one source of truth
//! with Settings and `neil doctor cloud`). The `gh` hooks are thin reads through the existing
//! read-only runner (`GhApiGet`) that only supply facts (login, repositories); the writes go
//! through the checked config writer.
use neil_core::RepoSlug;
use neil_core::config::{Config, ValidateCtx, user_config_path, validate};
use neil_core::onboard::{cloud_source as cs, write};
use neil_runner::{ApiPath, Exec, Login, Runner, Shape};
use neil_ui::cloud_guide::{ConfigFacts, DemoKind, DoctorLine, Sev};
use neil_ui::handle::CloudGuideHooks;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Res = Result<String, String>;

static UNDO: Mutex<Option<write::Undo>> = Mutex::new(None);

fn gh_get<E: Exec + 'static>(
    rt: &tokio::runtime::Handle,
    runner: &Runner<E>,
    path: ApiPath,
    body_only: bool,
) -> Res {
    let run = runner.run(Shape::GhApiGet { path, etag: None });
    let o = rt
        .block_on(async { tokio::time::timeout(Duration::from_secs(20), run).await })
        .map_err(|_| "gh timed out".to_string())?
        .map_err(|e| {
            let e = e.to_string();
            if e.contains("not found") || e.contains("No such file") {
                "gh is not installed".to_string()
            } else {
                e
            }
        })?;
    let head = o.stdout.lines().next().unwrap_or_default();
    let code: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    match code {
        200..=299 if body_only => {
            let (_, body) = o
                .stdout
                .split_once("\r\n\r\n")
                .or_else(|| o.stdout.split_once("\n\n"))
                .unwrap_or(("", ""));
            Ok(body.to_string())
        }
        200..=299 => Ok(o.stdout),
        401 => Err("gh is not logged in: run `gh auth login -s repo`".into()),
        403 | 429 => Err(format!("HTTP {code} (rate limit?)")),
        0 => Err("gh gave no HTTP answer (not logged in?)".into()),
        c => Err(format!("HTTP {c}")),
    }
}

fn user_file() -> Result<std::path::PathBuf, String> {
    user_config_path(&|k| std::env::var_os(k)).ok_or_else(|| "HOME is not set".to_string())
}

fn validator(c: &Config) -> Result<(), Vec<neil_core::ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &crate::wire::GUARD_CEILING,
            compile_expr: &neil_rules::compile_check,
        },
    )
}

/// Validate `text` as a whole config and write it as the user's file (`.bak`, atomic); the
/// undo is kept for [`undo`].
fn write_text(path: &std::path::Path, text: &str, what: &str) -> Res {
    let cfg = neil_core::config::load_str(text).map_err(|e| e.to_string())?;
    validator(&cfg).map_err(|es| {
        es.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let u = write::write(path, text).map_err(|e| e.to_string())?;
    *UNDO.lock().unwrap_or_else(|e| e.into_inner()) = Some(u);
    Ok(format!("{what}: {}", path.display()))
}

fn edit(f: impl FnOnce(&str) -> Result<Option<String>, String>, what: &str) -> Res {
    let path = user_file()?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    match f(existing.as_deref().unwrap_or(""))? {
        None => Ok("nothing to change".into()),
        Some(t) => write_text(&path, &t, what),
    }
}

fn undo() -> Res {
    let u = UNDO
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .ok_or("nothing to undo")?;
    u.apply().map_err(|e| e.to_string())?;
    Ok("undone".into())
}

/// The doctor's lines as the guide's: read-only, blocking (the shell calls it off the UI
/// thread).
fn doctor_lines(cfg: &Config) -> Vec<DoctorLine> {
    use crate::doctor::Status;
    let db = crate::cloud_doctor::open_db_read_only(cfg);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    crate::cloud_doctor::block_on_checks(cfg, db.as_ref(), &[], false, now)
        .into_iter()
        .map(|c| DoctorLine {
            id: c.id.to_string(),
            sev: match c.status {
                Status::Ok => Sev::Ok,
                Status::Warn => Sev::Warn,
                Status::Fail => Sev::Fail,
                Status::Skip => Sev::Skip,
            },
            detail: c.detail,
            fix: c.fix,
        })
        .collect()
}

/// The guide's live checks, on the real machine.
pub fn live_hooks<E: Exec + 'static>(
    runner: Arc<Runner<E>>,
    cfg: Arc<Config>,
    rt: tokio::runtime::Handle,
) -> CloudGuideHooks {
    let (r1, r2, r3) = (runner.clone(), runner.clone(), runner);
    let (t1, t2, t3) = (rt.clone(), rt.clone(), rt);
    let doctor_cfg = cfg.clone();
    CloudGuideHooks {
        doctor: Arc::new(move || Ok(doctor_lines(&doctor_cfg))),
        gh_user: Arc::new(move || gh_get(&t1, &r1, ApiPath::User, false)),
        gh_events: Arc::new(move |login| {
            let l = Login::new(login).map_err(|e| e.to_string())?;
            gh_get(&t2, &r2, ApiPath::UserEvents(l), true)
        }),
        gh_refs: Arc::new(move |repo| {
            let s: RepoSlug = repo.parse().map_err(|_| format!("bad repository {repo}"))?;
            gh_get(&t3, &r3, ApiPath::ClaudeRefs(s), true)
        }),
        config: Arc::new(move || {
            // The file says what a restart will read; the running config names the repos.
            let text = user_file()
                .ok()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            let (has_source, status_ref) = cs::facts(&text);
            let repos = cfg
                .source
                .iter()
                .filter(|s| s.kind == cs::KIND)
                .flat_map(|s| s.repos.iter().cloned())
                .collect();
            Ok(ConfigFacts {
                has_source,
                status_ref,
                repos,
            })
        }),
        add_source: Arc::new(|| {
            edit(
                |t| cs::add(Some(t).filter(|t| !t.is_empty())),
                "added the cloud_discovery source to",
            )
        }),
        set_status_ref: Arc::new(|on| edit(|t| cs::set_status_ref(t, on), "changed status_ref in")),
        undo: Arc::new(undo),
        start: None,
    }
}

const DEMO_EVENTS: &str = r#"[
 {"type":"PushEvent","public":true,"repo":{"name":"octo-demo/neil"},"payload":{"ref":"refs/heads/claude/wordcount-ab12"}},
 {"type":"PushEvent","public":false,"repo":{"name":"octo-demo/payments"},"payload":{"ref":"refs/heads/claude/fix-retry-cd34"}}]"#;

/// Canned results for `NEIL_DEMO` (screenshots): nothing is read or written. With `start` the
/// guide opens by itself on that fixture.
pub fn demo_hooks(start: Option<DemoKind>) -> CloudGuideHooks {
    CloudGuideHooks {
        doctor: Arc::new(|| Err("the demo runs no checks".into())),
        gh_user: Arc::new(|| {
            Ok(
                "HTTP/2.0 200 OK\r\nX-OAuth-Scopes: gist, repo\r\n\r\n{\"login\":\"octo-demo\"}"
                    .into(),
            )
        }),
        gh_events: Arc::new(|_| Ok(DEMO_EVENTS.into())),
        gh_refs: Arc::new(|_| Ok("[]".into())),
        config: Arc::new(|| {
            Ok(ConfigFacts {
                has_source: true,
                ..ConfigFacts::default()
            })
        }),
        add_source: Arc::new(|| Err("the demo writes nothing".into())),
        set_status_ref: Arc::new(|_| Err("the demo writes nothing".into())),
        undo: Arc::new(|| Err("the demo writes nothing".into())),
        start,
    }
}

/// `NEIL_DEMO_CLOUDGUIDE=top|failing|hook` (or `1`).
pub fn demo_start() -> Option<Option<DemoKind>> {
    match std::env::var("NEIL_DEMO_CLOUDGUIDE").ok()?.as_str() {
        "failing" => Some(Some(DemoKind::Failing)),
        "hook" => Some(Some(DemoKind::Hook)),
        "top" | "1" | "" => Some(Some(DemoKind::Top)),
        _ => None,
    }
}
