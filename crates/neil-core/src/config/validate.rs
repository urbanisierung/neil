use super::{
    narrow::GuardCeiling,
    schema::{Config, NOTIFY_KINDS, NOTIFY_URGENCIES, NotifyCfg},
};
use crate::{error::ConfigError, light::LightRank};
use std::collections::HashSet;

pub struct ValidateCtx<'a> {
    pub ceiling: &'a GuardCeiling,
    pub compile_expr: &'a dyn Fn(&str) -> Result<(), String>,
}

fn dups<'a>(what: &str, it: impl Iterator<Item = &'a str>, errs: &mut Vec<ConfigError>) {
    let mut seen = HashSet::new();
    for x in it {
        if !seen.insert(x) {
            errs.push(ConfigError::invalid(what, format!("duplicate id {x:?}")));
        }
    }
}

pub fn validate(cfg: &Config, ctx: &ValidateCtx) -> Result<(), Vec<ConfigError>> {
    let mut e: Vec<ConfigError> = vec![];
    if let Err(x) = LightRank::from_config(&cfg.light.rank) {
        e.push(x);
    }
    for (k, v, max) in [
        ("ui.stale_days", cfg.ui.stale_days, 3_650),
        ("ui.stuck_after_h", cfg.ui.stuck_after_h, 720),
        (
            "retention.learnings_max",
            cfg.retention.learnings_max,
            1_000_000,
        ),
        (
            "retention.summaries_max",
            cfg.retention.summaries_max,
            1_000_000,
        ),
    ] {
        if !(1..=max).contains(&v) {
            e.push(ConfigError::invalid(k, format!("{v} is not 1 to {max}")));
        }
    }
    if !(20..=100_000).contains(&cfg.retention.archived_events_keep) {
        e.push(ConfigError::invalid(
            "retention.archived_events_keep",
            format!("{} is not 20 to 100000", cfg.retention.archived_events_keep),
        ));
    }
    dups(
        "environments",
        cfg.environments.iter().map(|x| x.id.as_str()),
        &mut e,
    );
    dups("repos", cfg.repos.iter().map(|x| x.slug.as_str()), &mut e);
    dups("source", cfg.source.iter().map(|x| x.id.as_str()), &mut e);
    dups(
        "subscription",
        cfg.subscription.iter().map(|x| x.id.as_str()),
        &mut e,
    );
    for s in &cfg.source {
        for (i, r) in s.repos.iter().enumerate() {
            if r.parse::<crate::RepoSlug>().is_err() {
                e.push(ConfigError::invalid(
                    format!("source[{}].repos[{i}]", s.id),
                    format!("{r:?} is not owner/name"),
                ));
            }
        }
        if s.kind == "pr_watch" {
            let label_ok = Some(s.label.as_str()).is_some_and(|l| {
                (1..=50).contains(&l.len())
                    && !l.starts_with(['-', ' '])
                    && !l.ends_with(' ')
                    && l.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b" ._:/+-".contains(&b))
            });
            if !label_ok {
                e.push(ConfigError::invalid(
                    format!("source[{}].label", s.id),
                    "pr_watch needs a label: letters, digits, space and ._:/+-, 1-50 chars",
                ));
            }
            if s.repos.is_empty() {
                e.push(ConfigError::invalid(
                    format!("source[{}].repos", s.id),
                    "pr_watch needs at least one owner/name",
                ));
            }
            if s.every_secs < 60 {
                e.push(ConfigError::invalid(
                    format!("source[{}].every_secs", s.id),
                    "pr_watch reads GitHub: at least 60",
                ));
            }
        }
        if s.adopt_max_age_days == 0 {
            e.push(ConfigError::invalid(
                format!("source[{}].adopt_max_age_days", s.id),
                "must be at least 1",
            ));
        }
    }
    for s in &cfg.subscription {
        e.extend(super::subscription::validate_subscription(s));
    }
    dups("state", cfg.state.iter().map(|x| x.name.as_str()), &mut e);
    dups(
        "attention",
        cfg.attention.iter().map(|x| x.name.as_str()),
        &mut e,
    );
    dups("queue", cfg.queue.iter().map(|x| x.name.as_str()), &mut e);
    dups("wizard", cfg.wizard.iter().map(|x| x.id.as_str()), &mut e);
    dups(
        "web.view",
        cfg.web.view.iter().map(|x| x.id.as_str()),
        &mut e,
    );
    dups("bind", cfg.bind.iter().map(|x| x.key.as_str()), &mut e);

    let env_names = super::profile::environment_names(cfg);
    let envs: HashSet<&str> = env_names.iter().map(String::as_str).collect();
    let queues: HashSet<&str> = cfg.queue.iter().map(|x| x.name.as_str()).collect();
    let unknown_env = |path: String, id: &str| super::profile::unknown_env(path, id, &env_names);
    if !matches!(cfg.open.browser.as_str(), "" | "system" | "chrome") {
        e.push(ConfigError::invalid(
            "open.browser",
            "must be `system` or `chrome`",
        ));
    }
    if let Some(d) = &cfg.open.chrome_profile
        && !crate::browser::valid_chrome_profile(d)
    {
        e.push(ConfigError::invalid(
            "open.chrome_profile",
            "must be a Chrome profile folder name such as `Default` or `Profile 2`",
        ));
    }
    if let Some(b) = &cfg.open.browser_cmd
        && let Err(m) = crate::browser::validate_argv(b)
    {
        e.push(ConfigError::invalid("open.browser_cmd", m));
    }
    if let Some(b) = &cfg.global.browser
        && let Err(m) = crate::browser::validate_argv(b)
    {
        e.push(ConfigError::invalid("global.browser", m));
    }
    if let Some(d) = cfg.global.default_environment.as_deref()
        && !envs.contains(d)
    {
        e.push(unknown_env("global.default_environment".into(), d));
    }
    for env in &cfg.environments {
        if !valid_cloud_env_id(&env.cloud_env_id) {
            e.push(ConfigError::invalid(
                format!("environments[{}].cloud_env_id", env.id),
                "must be letters, digits, '_' or '-' (for example env_01AbC), at most 128",
            ));
        }
    }
    for r in &cfg.repos {
        if let Some(x) = r.environment.as_deref()
            && !envs.contains(x)
        {
            e.push(unknown_env(format!("repos[{}].environment", r.slug), x));
        }
        if r.cloud_env
            .as_deref()
            .is_some_and(|x| !valid_cloud_env_id(x))
        {
            e.push(ConfigError::invalid(
                format!("repos[{}].cloud_env", r.slug),
                "must be letters, digits, '_' or '-' (for example env_demo), at most 128",
            ));
        }
        if r.needs_secrets && r.cloud_env.is_some() {
            e.push(ConfigError::invalid(
                format!("repos[{}].needs_secrets", r.slug),
                "a repository that needs secrets never runs in the cloud: drop cloud_env",
            ));
        }
        if !["keelstack", "bosun", "none"].contains(&r.policy.as_str()) {
            e.push(ConfigError::invalid(
                format!("repos[{}].policy", r.slug),
                "must be keelstack|bosun|none",
            ));
        }
    }
    for v in &cfg.web.view {
        if !queues.contains(v.queue.as_str()) {
            e.push(ConfigError::invalid(
                format!("web.view[{}].queue", v.id),
                "unknown queue",
            ));
        }
    }
    for w in &cfg.wizard {
        for s in &w.steps {
            if let Some(f) = &s.from
                && !["repos", "environments", "queues", "locations", "agents"].contains(&f.as_str())
            {
                e.push(ConfigError::invalid(
                    format!("wizard[{}].from", w.id),
                    format!("unknown source {f:?}"),
                ));
            }
        }
    }
    for q in &cfg.queue {
        if !["oldest", "newest", "priority"].contains(&q.order.as_str()) {
            e.push(ConfigError::invalid(
                format!("queue[{}].order", q.name),
                "must be oldest|newest|priority",
            ));
        }
    }
    for g in cfg.group.values() {
        if !["repo", "environment", "state", "light", "parent", "profile"].contains(&g.by.as_str())
        {
            e.push(ConfigError::invalid(
                "group.by",
                format!("unknown {:?}", g.by),
            ));
        }
    }

    if let Some(n) = &cfg.integrations.narro {
        validate_narro(n, &mut e);
    }

    validate_profiles(cfg, &env_names, &mut e);
    if let Some(d) = &cfg.notes.sync_dir
        && !super::profile::path_ok(d)
    {
        e.push(ConfigError::invalid(
            "notes.sync_dir",
            "must be absolute or ~/…",
        ));
    }
    if let Some(b) = &cfg.backup {
        if b.keep == 0 {
            e.push(ConfigError::invalid("backup.keep", "must be at least 1"));
        }
        if let Some(d) = &b.dir
            && !super::profile::path_ok(d)
        {
            e.push(ConfigError::invalid(
                "backup.dir",
                "must be absolute or ~/…",
            ));
        }
        if b.interval_secs != 0 && b.interval_secs < 60 {
            e.push(ConfigError::invalid(
                "backup.interval_secs",
                "0 (off) or at least 60",
            ));
        }
    }

    validate_notify(&cfg.notify, &mut e);
    validate_hub(cfg, &mut e);

    // CEL expressions
    let mut exprs: Vec<(String, &str)> = vec![];
    for s in &cfg.state {
        exprs.push((format!("state[{}].enter", s.name), &s.enter));
        if let Some(x) = &s.exit {
            exprs.push((format!("state[{}].exit", s.name), x));
        }
    }
    for (fname, f) in &cfg.flow {
        for (n, st) in &f.stage {
            exprs.push((format!("flow.{fname}.stage.{n}.when"), &st.when));
        }
        for p in &f.problems {
            exprs.push((format!("flow.{fname}.problems[{}].when", p.name), &p.when));
        }
    }
    for a in &cfg.attention {
        exprs.push((format!("attention[{}].when", a.name), &a.when));
    }
    for q in &cfg.queue {
        exprs.push((format!("queue[{}].filter", q.name), &q.filter));
    }
    for (path, x) in exprs {
        if !x.is_empty()
            && let Err(m) = (ctx.compile_expr)(x)
        {
            e.push(ConfigError::invalid(path, m));
        }
    }

    // allow rules: exact read-only commands only (`allow.rs`); the deny-list wins
    for (i, r) in cfg.allow_rules.rule.iter().enumerate() {
        if let Some(why) = super::allow::refuse_rule(r) {
            e.push(ConfigError::WidensGuard {
                path: format!("allow_rules.rule[{i}]"),
                msg: format!("{:?}: {why}", r.command),
            });
        }
    }

    // agent table (`[[agent]]`, crate::agents)
    for (i, f, m) in crate::agents::problems(cfg) {
        e.push(ConfigError::invalid(format!("agent[{i}].{f}"), m));
    }

    // saved commands (`[[command]]`, crate::commands)
    for (i, f, m) in crate::commands::problems(cfg) {
        e.push(ConfigError::invalid(format!("command[{i}].{f}"), m));
    }
    // declared Claude Code projects (`[[project]]`, crate::claude_projects)
    for (i, f, m) in crate::claude_projects::problems(cfg) {
        e.push(ConfigError::invalid(format!("project[{i}].{f}"), m));
    }

    // guard ceiling: config may only narrow
    let c = ctx.ceiling;
    let mut widen = |path: String, items: &[String], ceil: &[&str]| {
        for i in items {
            if !ceil.contains(&i.as_str()) {
                e.push(ConfigError::WidensGuard {
                    path: path.clone(),
                    msg: format!("{i:?} not permitted by compiled ceiling"),
                });
            }
        }
    };
    widen("surface.web.verbs".into(), &cfg.surface.web.verbs, c.verbs);
    widen(
        "surface.remote.verbs".into(),
        &cfg.surface.remote.verbs,
        c.verbs,
    );
    widen(
        "surface.web.fields".into(),
        &cfg.surface.web.fields,
        c.fields,
    );
    widen(
        "surface.remote.fields".into(),
        &cfg.surface.remote.fields,
        c.fields,
    );
    widen("overlay.allow".into(), &cfg.overlay.allow, c.overlay);
    let shapes: Vec<String> = cfg.write.values().map(|w| w.shape.clone()).collect();
    widen("write.*.shape".into(), &shapes, c.shapes);

    if e.is_empty() { Ok(()) } else { Err(e) }
}

fn validate_narro(n: &super::schema::Narro, e: &mut Vec<ConfigError>) {
    let p = "integrations.narro";
    // `narro` (looked up on PATH) or an absolute path: never relative to a run directory.
    let bin_ok = n.bin == "narro"
        || (std::path::Path::new(&n.bin).is_absolute() && !n.bin.chars().any(char::is_control));
    if !bin_ok {
        e.push(ConfigError::invalid(
            format!("{p}.bin"),
            "must be \"narro\" or an absolute path",
        ));
    }
    if !(5..=900).contains(&n.timeout_secs) {
        e.push(ConfigError::invalid(
            format!("{p}.timeout_secs"),
            "must be 5..=900",
        ));
    }
    let vp = n
        .viewport
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
    if !vp.is_some_and(|(w, h)| (240..=3840).contains(&w) && (240..=4320).contains(&h)) {
        e.push(ConfigError::invalid(
            format!("{p}.viewport"),
            "must be WxH, e.g. 1280x800",
        ));
    }
    for h in &n.allowed_hosts {
        let name = h.strip_prefix("*.").unwrap_or(h);
        let ok = name == "[::1]"
            || (!name.is_empty()
                && name.split('.').all(|l| {
                    !l.is_empty()
                        && l.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                }));
        // A bare `*.tld` would allow every site under a public suffix.
        let too_wide = h.starts_with("*.") && !name.contains('.');
        if !ok || too_wide {
            e.push(ConfigError::invalid(
                format!("{p}.allowed_hosts"),
                format!("{h:?}: lower-case host or *.domain.tld"),
            ));
        }
    }
}

/// A `cloud_env_id` is an identifier (D10), checked for shape only: empty (Claude's own
/// default) or `[A-Za-z0-9_-]{1,128}`. No network check.
pub fn valid_cloud_env_id(s: &str) -> bool {
    s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn validate_profiles(cfg: &Config, env_names: &[String], e: &mut Vec<ConfigError>) {
    use super::profile::{path_ok, profile_env_suffix, quoted, unknown_env, valid_profile_name};
    let envs: HashSet<&str> = env_names.iter().map(String::as_str).collect();
    let dp = cfg.global.default_profile.as_str();
    if !dp.is_empty() && !cfg.profiles.contains_key(dp) {
        e.push(ConfigError::invalid(
            "global.default_profile",
            format!(
                "unknown profile {dp:?} (defined: {})",
                quoted(&super::profile::profile_names(cfg))
            ),
        ));
    }
    // Env overrides are scoped `<VAR>__<SUFFIX>`: each profile needs its own suffix.
    let mut suffixes: std::collections::HashMap<String, &str> = Default::default();
    for (name, p) in &cfg.profiles {
        let at = |k: &str| format!("profiles.{name}.{k}");
        for (i, pat) in p.cloud_scope.iter().flatten().enumerate() {
            if !crate::cloud_discovery::valid_scope(pat) {
                e.push(ConfigError::invalid(
                    format!("profiles.{name}.cloud_scope[{i}]"),
                    format!("{pat:?} is not owner/*, owner/name or ! before either"),
                ));
            }
        }
        if !valid_profile_name(name) {
            e.push(ConfigError::invalid(
                format!("profiles.{name}"),
                "name must match [a-z0-9][a-z0-9_-]{0,31}",
            ));
        } else {
            match profile_env_suffix(name) {
                None => e.push(ConfigError::invalid(
                    format!("profiles.{name}"),
                    "name must not contain consecutive '-' / '_'",
                )),
                Some(s) => {
                    if let Some(other) = suffixes.insert(s.clone(), name) {
                        e.push(ConfigError::invalid(
                            format!("profiles.{name}"),
                            format!(
                                "same env-var suffix {s:?} as profile {other:?} ('-' and '_' are the same there)"
                            ),
                        ));
                    }
                }
            }
        }
        for (i, pat) in p.repos.iter().flatten().enumerate() {
            if !crate::cloud_discovery::valid_scope(pat) {
                e.push(ConfigError::invalid(
                    format!("profiles.{name}.repos[{i}]"),
                    format!("{pat:?} is not owner/*, owner/name or ! before either"),
                ));
            }
        }
        for (k, v) in [
            ("claude_config_dir", &p.claude_config_dir),
            ("gh_config_dir", &p.gh_config_dir),
            ("home", &p.home),
            ("data_dir", &p.data_dir),
        ] {
            if let Some(v) = v
                && !path_ok(v)
            {
                e.push(ConfigError::invalid(at(k), "must be absolute or ~/…"));
            }
        }
        for d in &p.work_dirs {
            if !path_ok(d) {
                e.push(ConfigError::invalid(
                    at("work_dirs"),
                    "must be absolute or ~/…",
                ));
            }
        }
        for k in &p.local_env {
            if !crate::local::grantable_env_name(k) {
                e.push(ConfigError::invalid(
                    at("local_env"),
                    format!("{k:?} is not a plain variable name, or is reserved (HOME, NEIL_*, CLAUDE_*, ANTHROPIC_*)"),
                ));
            }
        }
        if let Some(b) = &p.claude_bin
            && b.trim().is_empty()
        {
            e.push(ConfigError::invalid(at("claude_bin"), "must not be empty"));
        }
        if let Some(b) = &p.browser
            && let Err(m) = crate::browser::validate_argv(b)
        {
            e.push(ConfigError::invalid(at("browser"), m));
        }
        if let Some(b) = &p.opencode_bin
            && b.trim().is_empty()
        {
            e.push(ConfigError::invalid(
                at("opencode_bin"),
                "must not be empty",
            ));
        }
        for (k, b) in &p.agent_bin {
            let msg = if matches!(k.as_str(), "claude" | "opencode") {
                Some(format!("{k} has its own {k}_bin"))
            } else if !crate::agents::all(cfg).iter().any(|a| a.as_str() == k) {
                Some(format!("unknown agent {k:?}: add it with [[agent]]"))
            } else if b.trim().is_empty() {
                Some("must not be empty".into())
            } else {
                None
            };
            if let Some(m) = msg {
                e.push(ConfigError::invalid(at(&format!("agent_bin.{k}")), m));
            }
        }
        if crate::agents::spec(cfg, p.default_agent()).is_none() {
            e.push(ConfigError::invalid(
                at("default_agent"),
                format!(
                    "unknown agent {}: add it with [[agent]] (docs/AGENTS.md)",
                    p.default_agent()
                ),
            ));
        }
        if !p.default_agent().supports_cloud()
            && p.default_location() == crate::local::Location::Cloud
        {
            e.push(ConfigError::invalid(
                at("default_agent"),
                format!(
                    "{} runs local sessions only; set default_location = \"local\"",
                    p.default_agent()
                ),
            ));
        }
        for env in p.environments.iter().flatten() {
            if !envs.contains(env.as_str()) {
                e.push(unknown_env(at("environments"), env, env_names));
            }
        }
        if let Some(de) = p.default_environment.as_deref() {
            if !envs.contains(de) {
                e.push(unknown_env(at("default_environment"), de, env_names));
            } else if !p.allows_env(de) {
                e.push(ConfigError::invalid(
                    at("default_environment"),
                    format!("{de:?} is not in this profile's environments"),
                ));
            }
        } else if let Err(x) = super::profile::resolve_environment(cfg, p, None) {
            // e.g. an allowlist that names none of the environments
            e.push(ConfigError::invalid(at("environments"), x.to_string()));
        }
    }
}

/// Non-fatal config problems: the config loads and the offending entry is ignored, or a
/// documented guess is made. An unknown notification channel in `profiles.<p>.notify` or
/// `attention[].notify`; several profiles and no `global.default_profile` (the first by
/// name is used); several environments and no default (the first is used).
pub fn warnings(cfg: &Config) -> Vec<String> {
    use super::profile::NOTIFY_BRIDGES;
    let mut w = vec![];
    let mut chk = |path: String, list: &[String]| {
        for b in list {
            if !NOTIFY_BRIDGES.contains(&b.as_str()) {
                w.push(format!(
                    "{path}: unknown notification channel {b:?} (ignored; known: {})",
                    NOTIFY_BRIDGES.join("|")
                ));
            }
        }
    };
    for (name, p) in &cfg.profiles {
        chk(
            format!("profiles.{name}.notify"),
            p.notify.as_deref().unwrap_or(&[]),
        );
    }
    for a in &cfg.attention {
        chk(format!("attention[{}].notify", a.name), &a.notify);
    }
    if cfg.global.default_profile.is_empty() && cfg.profiles.len() > 1 {
        let first = super::profile::profile_names(cfg).swap_remove(0);
        w.push(format!(
            "global.default_profile: several profiles, none is the default: using the first by name, {first:?}"
        ));
    }
    // One warning per distinct guess (profiles may narrow the list differently).
    let mut seen = HashSet::new();
    for name in super::profile::profile_names(cfg) {
        if let Some(p) = super::profile::profile(cfg, &name)
            && let Ok(r) = super::profile::resolve_environment(cfg, &p, None)
            && let Some(x) = r.warning
            && seen.insert(x.clone())
        {
            w.push(format!("global.default_environment: {x}"));
        }
    }
    w
}

/// `[ledger]`, `[diary]` and `[[bind]] view` (docs/design/hub-plan-3.md §4.3).
fn validate_hub(cfg: &Config, e: &mut Vec<ConfigError>) {
    use super::schema::VIEWS;
    for b in &cfg.bind {
        if let Some(v) = &b.view
            && !VIEWS.contains(&v.as_str())
        {
            e.push(ConfigError::invalid(
                format!("bind[{}].view", b.key),
                format!("unknown view {v:?} (one of {})", VIEWS.join("|")),
            ));
        }
    }
    if let Some(w) = cfg.ledger.daily_warn_usd
        && !(w.is_finite() && w > 0.0)
    {
        e.push(ConfigError::invalid(
            "ledger.daily_warn_usd",
            "must be more than 0 (leave it out to turn the warning off)",
        ));
    }
    for (m, p) in &cfg.ledger.prices {
        for (k, v) in [
            ("input", p.input),
            ("output", p.output),
            ("cache_read", p.cache_read),
            ("cache_write_5m", p.cache_write_5m),
            ("cache_write_1h", p.cache_write_1h),
        ] {
            if !(v.is_finite() && v >= 0.0) {
                e.push(ConfigError::invalid(
                    format!("ledger.prices.{m}.{k}"),
                    "must be 0 or more",
                ));
            }
        }
    }
    let d = &cfg.diary;
    if d.summary_model.trim().is_empty() {
        e.push(ConfigError::invalid(
            "diary.summary_model",
            "must not be empty",
        ));
    }
    if !(d.summary_budget_usd.is_finite() && d.summary_budget_usd > 0.0) {
        e.push(ConfigError::invalid(
            "diary.summary_budget_usd",
            "must be more than 0",
        ));
    }
    let rl = &cfg.review_loop;
    if !(1..=10).contains(&rl.max_rounds) {
        e.push(ConfigError::invalid(
            "review_loop.max_rounds",
            "must be 1 to 10",
        ));
    }
    if rl.channel.as_deref().is_some_and(|c| c.trim().is_empty()) {
        e.push(ConfigError::invalid(
            "review_loop.channel",
            "must not be empty (leave it out for no Slack half)",
        ));
    }
    let m = &cfg.mentions;
    if m.every_secs < super::mentions::MIN_EVERY_SECS {
        e.push(ConfigError::invalid(
            "mentions.every_secs",
            "must be at least 60",
        ));
    }
    if !(1..=288).contains(&m.max_runs_per_day) {
        e.push(ConfigError::invalid(
            "mentions.max_runs_per_day",
            "must be 1 to 288",
        ));
    }
    if m.enabled && m.user_id.trim().is_empty() && m.handle.trim().is_empty() {
        e.push(ConfigError::invalid(
            "mentions.user_id",
            "set user_id or handle when mentions are enabled",
        ));
    }
    if !(1..=1_440).contains(&cfg.focus.default_minutes) {
        e.push(ConfigError::invalid(
            "focus.default_minutes",
            "must be 1 to 1440",
        ));
    }
    if cfg.config_agent.model.trim().is_empty() {
        e.push(ConfigError::invalid(
            "config_agent.model",
            "must not be empty",
        ));
    }
    let o = &cfg.organize;
    if o.model.trim().is_empty() {
        e.push(ConfigError::invalid("organize.model", "must not be empty"));
    }
    if !(o.budget_usd.is_finite() && o.budget_usd > 0.0) {
        e.push(ConfigError::invalid(
            "organize.budget_usd",
            "must be more than 0",
        ));
    }
    if !super::schema::RAIL_GROUP_BY.contains(&cfg.rail.group_by.as_str()) {
        e.push(ConfigError::invalid("rail.group_by", "must be repo|status"));
    }
    if cfg.rail.recent_mins > 10_080 {
        e.push(ConfigError::invalid(
            "rail.recent_mins",
            "must be at most 10080 (one week)",
        ));
    }
}

fn hhmm(s: &str) -> bool {
    let Some((h, m)) = s.split_once(':') else {
        return false;
    };
    matches!((h.parse::<u32>(), m.parse::<u32>()), (Ok(h), Ok(m)) if h < 24 && m < 60 && m.to_string().len() <= 2)
}

fn validate_notify(n: &NotifyCfg, e: &mut Vec<ConfigError>) {
    let urg = |path: String, u: &str, e: &mut Vec<ConfigError>| {
        if !NOTIFY_URGENCIES.contains(&u) {
            e.push(ConfigError::invalid(&path, "must be low|normal|critical"));
        }
    };
    urg("notify.urgency".into(), &n.urgency, e);
    let (qs, qe) = (n.quiet.start.as_str(), n.quiet.end.as_str());
    if qs.is_empty() != qe.is_empty() || (!qs.is_empty() && !(hhmm(qs) && hhmm(qe))) {
        e.push(ConfigError::invalid(
            "notify.quiet",
            "start and end must both be HH:MM (24h) or both empty",
        ));
    }
    if n.quiet
        .utc_offset_minutes
        .is_some_and(|o| o.abs() > 14 * 60)
    {
        e.push(ConfigError::invalid(
            "notify.quiet.utc_offset_minutes",
            "out of range",
        ));
    }
    if !n.sound_file.is_empty() && !std::path::Path::new(&n.sound_file).is_absolute() {
        e.push(ConfigError::invalid(
            "notify.sound_file",
            "must be an absolute path",
        ));
    }
    for (k, c) in &n.kinds {
        if !NOTIFY_KINDS.contains(&k.as_str()) {
            e.push(ConfigError::invalid(
                format!("notify.kinds.{k}"),
                format!("unknown kind (one of {})", NOTIFY_KINDS.join(" ")),
            ));
        }
        if let Some(u) = &c.urgency {
            urg(format!("notify.kinds.{k}.urgency"), u, e);
        }
        if c.sound_file
            .as_deref()
            .is_some_and(|f| !f.is_empty() && !std::path::Path::new(f).is_absolute())
        {
            e.push(ConfigError::invalid(
                format!("notify.kinds.{k}.sound_file"),
                "must be an absolute path",
            ));
        }
    }
    for (r, k) in &n.rules {
        if !NOTIFY_KINDS.contains(&k.as_str()) {
            e.push(ConfigError::invalid(
                format!("notify.rules.{r}"),
                format!("unknown kind {k:?}"),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{GoModifier, UiLayout, load_str};

    /// `keys.go_modifier` is a serde enum: `alt` by default, `super`, `super!`; any other
    /// word is a parse error that names the allowed values.
    #[test]
    fn go_modifier_values() {
        assert_eq!(load_str("").unwrap().keys.go_modifier, GoModifier::Alt);
        for (word, want) in [
            ("alt", GoModifier::Alt),
            ("super", GoModifier::Super),
            ("super!", GoModifier::SuperForced),
        ] {
            let c = load_str(&format!("[keys]\ngo_modifier = \"{word}\"\n")).unwrap();
            assert_eq!(c.keys.go_modifier, want);
        }
        let e = load_str("[keys]\ngo_modifier = \"meta\"\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("meta") && e.contains("super!"), "{e}");
        assert!(load_str("[keys]\nmodifier = \"alt\"\n").is_err());
    }

    /// `global.layout` is a serde enum: the default is `stage`, and any other word is a
    /// parse error that names the allowed values.
    #[test]
    fn layout_values() {
        assert_eq!(load_str("").unwrap().global.layout, UiLayout::Stage);
        let stage = load_str("[global]\nlayout = \"stage\"\n").unwrap();
        assert_eq!(stage.global.layout, UiLayout::Stage);
        let e = load_str("[global]\nlayout = \"tiles\"\n")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("tiles") && e.contains("classic") && e.contains("stage"),
            "{e}"
        );
    }

    /// `ui.stale_days` is 14 and `ui.stuck_after_h` 2 unless set (stage-spec §2.2).
    #[test]
    fn ui_stale_and_stuck_values() {
        let d = load_str("").unwrap();
        assert_eq!((d.ui.stale_days, d.ui.stuck_after_h), (14, 2));
        let c = load_str("[ui]\nstale_days = 30\nstuck_after_h = 6\n").unwrap();
        assert_eq!((c.ui.stale_days, c.ui.stuck_after_h), (30, 6));
        let ctx = super::super::ValidateCtx {
            ceiling: &super::super::GuardCeiling {
                verbs: &[],
                shapes: &[],
                fields: &[],
                overlay: &[],
            },
            compile_expr: &|_| Ok(()),
        };
        let zero = load_str("[ui]\nstuck_after_h = 0\n").unwrap();
        let about_ui = |c: &crate::config::Config| {
            let errs = super::super::validate(c, &ctx).err().unwrap_or_default();
            errs.iter().any(|e| e.to_string().contains("ui."))
        };
        assert!(about_ui(&zero));
        assert!(!about_ui(&c));
        assert!(load_str("[ui]\nstale_days = -1\n").is_err());
        assert!(load_str("[ui]\nstale = 3\n").is_err());
    }
}
