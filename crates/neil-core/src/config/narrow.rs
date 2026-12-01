use super::schema::*;

/// Compiled-in upper bounds. Config sets must be subsets.
pub struct GuardCeiling {
    pub verbs: &'static [&'static str],
    pub shapes: &'static [&'static str],
    pub fields: &'static [&'static str],
    pub overlay: &'static [&'static str],
}

fn inter(a: &[String], b: &[String]) -> Vec<String> {
    a.iter().filter(|x| b.contains(x)).cloned().collect()
}

fn pick<T>(base: Vec<T>, over: Vec<T>) -> Vec<T> {
    if over.is_empty() { base } else { over }
}

fn merge_surface(b: Surface, o: Surface) -> Surface {
    Surface {
        enabled: o.enabled,
        port: o.port.or(b.port),
        fields: inter(&b.fields, &o.fields),
        verbs: inter(&b.verbs, &o.verbs),
    }
}

/// Allowlists intersect, numeric limits take min, lists replace when set, scalars last-wins.
pub fn merge_narrowing(base: Config, over: Config) -> Config {
    let mut c = over.clone();
    c.global.max_concurrent_sessions = base
        .global
        .max_concurrent_sessions
        .min(over.global.max_concurrent_sessions);
    c.overlay.allow = inter(&base.overlay.allow, &over.overlay.allow);
    c.surface = Surfaces {
        web: merge_surface(base.surface.web, over.surface.web),
        remote: merge_surface(base.surface.remote, over.surface.remote),
    };
    c.write = over
        .write
        .into_iter()
        .filter(|(k, _)| base.write.contains_key(k))
        .collect();
    c.environments = pick(base.environments, over.environments);
    c.repos = pick(base.repos, over.repos);
    c.source = pick(base.source, over.source);
    c.state = pick(base.state, over.state);
    c.attention = pick(base.attention, over.attention);
    c.queue = pick(base.queue, over.queue);
    c.bind = pick(base.bind, over.bind);
    c.wizard = pick(base.wizard, over.wizard);
    c.web.view = pick(base.web.view, over.web.view);
    let mut flow = base.flow;
    flow.extend(over.flow);
    c.flow = flow;
    let mut group = base.group;
    group.extend(over.group);
    c.group = group;
    c
}
