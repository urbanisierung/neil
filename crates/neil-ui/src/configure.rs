//! "Configure with Claude": the prompt (shared with `neil config prompt`) and the plan that
//! starts a local Claude session in Neil's config directory (design: discoverability section 2).

use neil_core::capabilities::{self, Capability};
use neil_core::config::{Config, Origin, Origins, docs};
use neil_core::onboard::snapshot::{Snapshot, snapshot};
use neil_orchestrator::SpawnRequest;
use std::path::{Path, PathBuf};

/// docs/AGENTS-CONFIG.md: how an agent edits Neil's config (palette "Copy agent config guide").
pub const AGENT_GUIDE: &str = include_str!("../../../docs/AGENTS-CONFIG.md");

/// The key's name looks like it holds a secret (shown as "set", never as a value).
fn secret_like(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    [
        "token", "secret", "password", "passwd", "api_key", "api-key", "apikey",
    ]
    .iter()
    .any(|w| k.contains(w))
}

fn walk<'a>(v: &'a toml::Value, key: &str) -> Option<&'a toml::Value> {
    let mut cur = v;
    for seg in key.split('.') {
        cur = cur.as_table()?.get(seg)?;
    }
    Some(cur)
}

/// The origin of `key` (the layer whose value is effective) and its value there.
pub fn layer_value(origins: &Origins, key: &str) -> Option<(Origin, toml::Value)> {
    let o = origins.of(key);
    let p = o.path.clone()?;
    let v: toml::Value = toml::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    let x = walk(&v, key)?.clone();
    Some((o, x))
}

/// Effective values of the given sections, like `neil config explain`; secret-like keys as "set".
pub fn current_values(sections: Option<&[&str]>, origins: &Origins) -> String {
    let mut out = String::new();
    for d in docs::FIELDS.iter().filter(|d| {
        sections.is_none_or(|s| s.contains(&d.path.split('.').next().unwrap_or(d.path)))
    }) {
        let (val, by) = match layer_value(origins, d.path) {
            Some((o, v)) => (v.to_string(), o.describe()),
            None => (d.default.to_string(), "default".to_string()),
        };
        let val = if secret_like(d.path) && by != "default" {
            "\"set\"".to_string()
        } else {
            val
        };
        out.push_str(&format!("{} = {val}  (set by: {by})\n", d.path));
    }
    out
}

/// The whole prompt for `cap` (or everything) targeting `target`, passed through the redactor.
pub fn build_prompt(
    cap: Option<&Capability>,
    target: &Path,
    label: &str,
    origins: &Origins,
) -> String {
    let sections = cap.map(|c| c.sections);
    let text = capabilities::claude_prompt(
        cap,
        target,
        label,
        &docs::schema_markdown(sections),
        &current_values(sections, origins),
    );
    neil_runner::Redactor::default().redact(&text)
}

/// What "Configure with Claude" starts: the session request and the file snapshot to watch.
#[derive(Debug)]
pub struct Plan {
    pub req: SpawnRequest,
    pub snapshot: Snapshot,
}

/// Config dir of `target` (created if missing) and the snapshot to watch.
fn prepare(target: Option<PathBuf>) -> Result<(PathBuf, PathBuf, Snapshot), String> {
    let target = target.ok_or("no user config location (HOME is not set)")?;
    let dir = target
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or("the config file has no directory")?
        .to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let snap = snapshot(&target).map_err(|e| format!("cannot back up the config: {e}"))?;
    Ok((target, dir, snap))
}

/// A local Claude session of `profile` (when it exists) in `dir`, which only this spawn may use.
fn request(task: String, title: String, cfg: &Config, profile: &str, dir: PathBuf) -> SpawnRequest {
    SpawnRequest {
        task,
        title: Some(title),
        profile: cfg
            .profiles
            .contains_key(profile)
            .then(|| profile.to_string()),
        location: Some(neil_core::Location::Local),
        dir: Some(dir.clone()),
        agent: Some(neil_core::Agent::Claude),
        extra_root: Some(dir),
        ..SpawnRequest::default()
    }
}

/// The one tool rule a "Configure with agent" session gets without asking:
/// `Bash(<exe> config:*)`, i.e. only the `config` subcommand of the exact running binary.
/// `\`, `(` and `)` are escaped for Claude's rule syntax. `None` (the session then asks as
/// usual) for a relative path or one with a comma / control character, which `--allowedTools`
/// would split or misread.
pub fn config_allow_rule(exe: &Path) -> Option<String> {
    let s = exe.to_str()?;
    if !exe.is_absolute() || s.contains(',') || s.chars().any(char::is_control) {
        return None;
    }
    let mut e = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '(' | ')') {
            e.push('\\');
        }
        e.push(c);
    }
    Some(format!("Bash({e} config:*)"))
}

/// Plan the session: the user config file is the target, its directory the working directory
/// (created if missing, and allowed for this one spawn only through `extra_root`).
///
/// # Errors
/// An unknown capability id, no config location, or the snapshot failed.
pub fn plan(
    id: Option<&str>,
    cfg: &Config,
    profile: &str,
    target: Option<PathBuf>,
    origins: &Origins,
) -> Result<Plan, String> {
    let cap = match id {
        None => None,
        Some(i) => Some(capabilities::find(i).ok_or_else(|| format!("unknown capability {i}"))?),
    };
    let (target, dir, snapshot) = prepare(target)?;
    let task = build_prompt(cap, &target, "user config", origins);
    let title = cap.map_or_else(
        || "Configure Neil".to_string(),
        |c| format!("Configure: {}", c.title),
    );
    Ok(Plan {
        req: request(task, title, cfg, profile, dir),
        snapshot,
    })
}

/// The prompt of "Configure with agent": the agent guide, where to run `neil`, and the
/// person's request (when given). Passed through the redactor; no config values inside.
pub fn agent_prompt(target: &Path, exe: Option<&Path>, user_request: Option<&str>) -> String {
    let mut p = String::from(AGENT_GUIDE.trim_end());
    p.push_str("\n\n---\n");
    p.push_str(&format!(
        "You are in Neil's config directory. User config file: {}. Edit nothing else (never a repository's ./neil.toml).\n",
        target.display()
    ));
    match exe {
        Some(e) => p.push_str(&format!(
            "Run neil as `{}` (use this path; `neil` may not be on PATH). Use `config explain`, `config schema`, `config check`, `config set`, `config add`; no secrets in commands (use `secret set`).\n",
            e.display()
        )),
        None => p.push_str("Run `neil config explain|schema|check|set|add`; no secrets in commands.\n"),
    }
    match user_request.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => p.push_str(&format!("\nRequest:\n{r}\n")),
        None => p.push_str("\nAsk the person what they want to change, then do it.\n"),
    }
    neil_runner::Redactor::default().redact(&p)
}

/// The model a "Configure with agent" session runs: the one-off override (`--model`), else
/// `config_agent.model`. Blank values count as unset; `None` leaves claude on its own default.
pub fn agent_model(cfg: &Config, over: Option<&str>) -> Option<String> {
    over.map(str::trim)
        .filter(|m| !m.is_empty())
        .or_else(|| Some(cfg.config_agent.model.trim()).filter(|m| !m.is_empty()))
        .map(str::to_string)
}

/// "Configure with agent": a local session of `profile` in the config dir that has the agent
/// guide and the person's request (if any) as its first message. Same safety net as
/// [`plan`]; the profile's permission mode applies, plus a per-spawn allow rule for
/// `<exe> config` only ([`config_allow_rule`]). It starts claude with `--model`
/// ([`agent_model`]: `model_override`, else `config_agent.model`) for this session only, and
/// the title names the model. opencode would ignore the model; this session is always claude.
///
/// # Errors
/// No config location, or the snapshot failed.
pub fn plan_agent(
    user_request: Option<&str>,
    cfg: &Config,
    profile: &str,
    target: Option<PathBuf>,
    exe: Option<&Path>,
    model_override: Option<&str>,
) -> Result<Plan, String> {
    let (target, dir, snapshot) = prepare(target)?;
    let task = agent_prompt(&target, exe, user_request);
    let model = agent_model(cfg, model_override);
    let title = match &model {
        Some(m) => format!("Configure Neil (agent · {m})"),
        None => "Configure Neil (agent)".to_string(),
    };
    let mut req = request(task, title, cfg, profile, dir);
    req.model = model;
    req.allowed_tools = exe.and_then(config_allow_rule).into_iter().collect();
    Ok(Plan { req, snapshot })
}

/// The wording of the "config changed" bar.
pub fn changed_text(restart_needed: bool) -> String {
    let mut t = "Config changed by Claude.".to_string();
    if restart_needed {
        t.push_str(" Restart Neil to apply it.");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_is_a_local_claude_session_in_the_config_dir() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("cfg").join("neil.toml");
        let p = plan(
            Some("sessions.local"),
            &Config::default(),
            "default",
            Some(target.clone()),
            &Origins::default(),
        )
        .unwrap();
        assert_eq!(p.req.location, Some(neil_core::Location::Local));
        assert_eq!(p.req.agent, Some(neil_core::Agent::Claude));
        assert_eq!(p.req.dir.as_deref(), target.parent());
        assert_eq!(p.req.extra_root.as_deref(), target.parent());
        assert!(p.req.task.contains(&target.display().to_string()));
        assert!(p.req.title.as_deref().unwrap().starts_with("Configure: "));
        assert!(target.parent().unwrap().is_dir());
        assert!(!p.snapshot.existed);
    }

    #[test]
    fn agent_plan_has_guide_exe_and_request() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("neil.toml");
        let exe = Path::new("/opt/neil/bin/neil");
        let p = plan_agent(
            Some("only acme/api"),
            &Config::default(),
            "x",
            Some(t.clone()),
            Some(exe),
            None,
        )
        .unwrap();
        assert!(p.req.task.contains("only acme/api"));
        assert!(p.req.task.contains("/opt/neil/bin/neil"));
        assert!(p.req.task.contains(&t.display().to_string()));
        assert!(p.req.task.starts_with(AGENT_GUIDE.lines().next().unwrap()));
        assert_eq!(p.req.location, Some(neil_core::Location::Local));
        assert_eq!(p.req.extra_root.as_deref(), t.parent());
        let none = plan_agent(None, &Config::default(), "x", Some(t), None, None).unwrap();
        assert!(none.req.task.contains("Ask the person"));
    }

    #[test]
    fn plan_keeps_the_profile_permission_mode() {
        // SpawnRequest has no permission field: the plan sets only what it names, so the
        // session asks before edits like any other of the profile.
        let d = tempfile::tempdir().unwrap();
        let p = plan(
            None,
            &Config::default(),
            "default",
            Some(d.path().join("neil.toml")),
            &Origins::default(),
        )
        .unwrap();
        let r = &p.req;
        let named = neil_orchestrator::SpawnRequest {
            task: r.task.clone(),
            title: r.title.clone(),
            profile: r.profile.clone(),
            location: r.location,
            dir: r.dir.clone(),
            agent: r.agent,
            extra_root: r.extra_root.clone(),
            ..Default::default()
        };
        assert_eq!(format!("{r:?}"), format!("{named:?}"));
    }

    #[test]
    fn agent_spawn_gets_only_the_config_rule() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("neil.toml");
        let exe = Path::new("/opt/my neil/bin/neil");
        let p = plan_agent(
            None,
            &Config::default(),
            "x",
            Some(t.clone()),
            Some(exe),
            None,
        )
        .unwrap();
        assert_eq!(
            p.req.allowed_tools,
            ["Bash(/opt/my neil/bin/neil config:*)"]
        );
        let n = plan_agent(None, &Config::default(), "x", Some(t.clone()), None, None).unwrap();
        assert!(n.req.allowed_tools.is_empty());
        let g = plan(None, &Config::default(), "x", Some(t), &Origins::default()).unwrap();
        assert!(g.req.allowed_tools.is_empty());
        assert_eq!(
            config_allow_rule(Path::new("/a(b)\\c/neil")).unwrap(),
            "Bash(/a\\(b\\)\\\\c/neil config:*)"
        );
        assert!(config_allow_rule(Path::new("neil")).is_none());
        assert!(config_allow_rule(Path::new("/a,b/neil")).is_none());
    }

    #[test]
    fn agent_model_from_config_then_flag_and_shown_in_title() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("neil.toml");
        let mut cfg = Config::default();
        let p = plan_agent(None, &cfg, "x", Some(t.clone()), None, None).unwrap();
        assert_eq!(p.req.model.as_deref(), Some("haiku"));
        assert!(p.req.title.as_deref().unwrap().contains("haiku"));
        cfg.config_agent.model = "opus".into();
        let p = plan_agent(None, &cfg, "x", Some(t.clone()), None, None).unwrap();
        assert_eq!(p.req.model.as_deref(), Some("opus"));
        let p = plan_agent(None, &cfg, "x", Some(t.clone()), None, Some(" sonnet ")).unwrap();
        assert_eq!(p.req.model.as_deref(), Some("sonnet"));
        assert_eq!(
            p.req.title.as_deref(),
            Some("Configure Neil (agent · sonnet)")
        );
        let p = plan_agent(None, &cfg, "x", Some(t), None, Some("  ")).unwrap();
        assert_eq!(p.req.model.as_deref(), Some("opus"));
        // the other Configure plan never sets a model
        let g = plan(
            None,
            &cfg,
            "x",
            Some(d.path().join("n2.toml")),
            &Origins::default(),
        )
        .unwrap();
        assert!(g.req.model.is_none());
    }

    #[test]
    fn global_action_and_unknown_id() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("neil.toml");
        let p = plan(
            None,
            &Config::default(),
            "x",
            Some(t.clone()),
            &Origins::default(),
        )
        .unwrap();
        assert_eq!(p.req.title.as_deref(), Some("Configure Neil"));
        assert!(
            plan(
                Some("nope"),
                &Config::default(),
                "x",
                Some(t),
                &Origins::default()
            )
            .is_err()
        );
    }
}
