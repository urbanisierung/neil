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

    if let Some(n) = &cfg.integrations.narro {
        validate_narro(n, &mut e);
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
