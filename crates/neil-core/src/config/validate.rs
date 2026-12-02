use super::{narrow::GuardCeiling, schema::Config};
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
    dups(
        "environments",
        cfg.environments.iter().map(|x| x.id.as_str()),
        &mut e,
    );
    dups("repos", cfg.repos.iter().map(|x| x.slug.as_str()), &mut e);
    dups("source", cfg.source.iter().map(|x| x.id.as_str()), &mut e);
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

    let envs: HashSet<&str> = cfg.environments.iter().map(|x| x.id.as_str()).collect();
    let queues: HashSet<&str> = cfg.queue.iter().map(|x| x.name.as_str()).collect();
    if !envs.contains(cfg.global.default_environment.as_str()) {
        e.push(ConfigError::invalid(
            "global.default_environment",
            "unknown environment",
        ));
    }
    for r in &cfg.repos {
        if !envs.contains(r.environment.as_str()) {
            e.push(ConfigError::invalid(
                format!("repos[{}].environment", r.slug),
                "unknown environment",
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
                && !["repos", "environments", "queues"].contains(&f.as_str())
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
        if !["repo", "environment", "state", "light", "parent"].contains(&g.by.as_str()) {
            e.push(ConfigError::invalid(
                "group.by",
                format!("unknown {:?}", g.by),
            ));
        }
    }
    if let Some(s) = &cfg.bridges.slack
        && !["webhook", "socket"].contains(&s.mode.as_str())
    {
        e.push(ConfigError::invalid(
            "bridges.slack.mode",
            "must be webhook|socket",
        ));
    }
    if let Some(t) = &cfg.bridges.slack_threads {
        slack_threads(t, &mut e);
    }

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

fn slack_id(s: &str, first: &[char]) -> bool {
    s.len() >= 2
        && s.starts_with(first)
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn slack_threads(t: &crate::config::SlackThreads, e: &mut Vec<ConfigError>) {
    let k = "bridges.slack_threads";
    let cred_ok = match t.credential.split_once(':') {
        Some(("keychain", n)) => !n.is_empty() && !n.contains(char::is_whitespace),
        Some(("env", n)) => {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        _ => false,
    };
    if !cred_ok {
        e.push(ConfigError::invalid(
            format!("{k}.credential"),
            "must be keychain:<name> or env:<VAR>",
        ));
    }
    if !t.claude_user_id.is_empty() && !slack_id(&t.claude_user_id, &['U', 'W', 'B']) {
        e.push(ConfigError::invalid(
            format!("{k}.claude_user_id"),
            "must be a Slack user id (U…)",
        ));
    }
    if t.claude_user_id.is_empty() && !t.channels.is_empty() {
        e.push(ConfigError::invalid(
            format!("{k}.claude_user_id"),
            "required when channels are watched",
        ));
    }
    for c in &t.channels {
        if !slack_id(c, &['C', 'G', 'D']) {
            e.push(ConfigError::invalid(
                format!("{k}.channels"),
                format!("{c:?} is not a channel id (C…)"),
            ));
        }
    }
    if t.poll_secs < 15 {
        e.push(ConfigError::invalid(
            format!("{k}.poll_secs"),
            "must be >= 15 (Slack rate limits)",
        ));
    }
    if t.workspace_host.contains(['/', ':', ' ']) {
        e.push(ConfigError::invalid(
            format!("{k}.workspace_host"),
            "host only, e.g. acme.slack.com",
        ));
    }
}
