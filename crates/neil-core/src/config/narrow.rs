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
        enabled: b.enabled && o.enabled,
        port: o.port.or(b.port),
        fields: inter(&b.fields, &o.fields),
        verbs: inter(&b.verbs, &o.verbs),
    }
}

fn auto_merge(r: &Repo) -> bool {
    r.review_flow.as_ref().is_some_and(|f| f.auto_merge)
}

fn clamp_repo(mut r: Repo, policy: String, am: bool) -> Repo {
    r.policy = policy;
    if let Some(f) = r.review_flow.as_mut() {
        f.auto_merge = am;
    }
    r
}

/// Per slug: policy may only stay or move to `none`, auto_merge = base && over.
/// Slugs unknown to the base layer get `none` / no auto-merge.
fn merge_repos(base: Vec<Repo>, over: Vec<Repo>) -> Vec<Repo> {
    let mut out: Vec<Repo> = Vec::new();
    for b in &base {
        let r = match over.iter().find(|o| o.slug == b.slug) {
            Some(o) => {
                let p = if o.policy == b.policy || o.policy == "none" {
                    o.policy.clone()
                } else {
                    "none".into()
                };
                clamp_repo(o.clone(), p, auto_merge(b) && auto_merge(o))
            }
            None => b.clone(),
        };
        out.push(r);
    }
    for o in over {
        if !base.iter().any(|b| b.slug == o.slug) {
            out.push(clamp_repo(o, "none".into(), false));
        }
    }
    out
}

/// A later layer may only narrow Slack: it cannot introduce the bridge, enable it,
/// upgrade webhook → socket, redirect a channel already set, or add allowed users.
/// Omitting the section keeps the earlier one.
fn merge_slack(base: Option<Slack>, over: Option<Slack>) -> Option<Slack> {
    let b = base?;
    let Some(o) = over else { return Some(b) };
    // Take the later mode only if set and not an upgrade to socket (inbound).
    let upgrade = o.mode == "socket" && b.mode != "socket";
    Some(Slack {
        enabled: b.enabled && o.enabled,
        mode: if o.mode.is_empty() || upgrade {
            b.mode.clone()
        } else {
            o.mode.clone()
        },
        channel: if b.channel.is_empty() {
            o.channel
        } else {
            b.channel
        },
        allowed_user_ids: inter(&b.allowed_user_ids, &o.allowed_user_ids),
    })
}

/// Slack thread following narrows like Slack: a later layer cannot introduce or enable
/// it, add channels, swap the Claude user, the credential or the workspace host, or
/// poll faster / look further back.
fn merge_slack_threads(
    base: Option<SlackThreads>,
    over: Option<SlackThreads>,
) -> Option<SlackThreads> {
    let b = base?;
    let Some(o) = over else { return Some(b) };
    Some(SlackThreads {
        enabled: b.enabled && o.enabled,
        channels: inter(&b.channels, &o.channels),
        poll_secs: b.poll_secs.max(o.poll_secs),
        lookback_hours: b.lookback_hours.min(o.lookback_hours),
        ..b
    })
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
        .filter(|(k, v)| base.write.get(k) == Some(v))
        .collect();
    // First layer that sets claude_bin wins; later layers cannot change the launched program.
    if base.global.claude_bin != Global::default().claude_bin {
        c.global.claude_bin = base.global.claude_bin.clone();
    }
    c.environments = pick(base.environments, over.environments);
    c.repos = merge_repos(base.repos, over.repos);
    c.source = pick(base.source, over.source);
    c.state = pick(base.state, over.state);
    c.attention = pick(base.attention, over.attention);
    c.queue = pick(base.queue, over.queue);
    c.bind = pick(base.bind, over.bind);
    c.wizard = pick(base.wizard, over.wizard);
    c.web.view = pick(base.web.view, over.web.view);
    // Any layer opting out of the update check wins.
    c.update.auto = base.update.auto && over.update.auto;
    c.bridges.slack = merge_slack(base.bridges.slack, over.bridges.slack);
    c.bridges.slack_threads =
        merge_slack_threads(base.bridges.slack_threads, over.bridges.slack_threads);
    let mut flow = base.flow;
    flow.extend(over.flow);
    c.flow = flow;
    let mut group = base.group;
    group.extend(over.group);
    c.group = group;
    c
}
