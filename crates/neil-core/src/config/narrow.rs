use super::schema::*;
use std::collections::BTreeMap;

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

fn no_review(r: &Repo) -> bool {
    r.review_flow
        .as_ref()
        .is_some_and(|f| f.auto_merge_without_review)
}

fn approve(r: &Repo) -> bool {
    r.review_flow.as_ref().is_some_and(|f| f.approve)
}

fn clamp_repo(mut r: Repo, policy: String, am: bool, no_rev: bool, appr: bool) -> Repo {
    r.policy = policy;
    // Cloud routing is account data: only the first layer that names the repository sets it.
    r.cloud_env = None;
    r.cloud_with = Vec::new();
    r.needs_secrets = false;
    if let Some(f) = r.review_flow.as_mut() {
        f.auto_merge = am;
        f.auto_merge_without_review = no_rev && am;
        f.approve = appr;
    }
    r
}

/// Per slug: policy may only stay or move to `none`, auto_merge = base && over, and
/// `auto_merge_without_review` and `approve` likewise.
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
                let mut r = clamp_repo(
                    o.clone(),
                    p,
                    auto_merge(b) && auto_merge(o),
                    no_review(b) && no_review(o),
                    approve(b) && approve(o),
                );
                r.cloud_env = b.cloud_env.clone();
                r.cloud_with = b.cloud_with.clone();
                r.needs_secrets = b.needs_secrets;
                r
            }
            None => b.clone(),
        };
        out.push(r);
    }
    for o in over {
        if !base.iter().any(|b| b.slug == o.slug) {
            out.push(clamp_repo(o, "none".into(), false, false, false));
        }
    }
    out
}

/// A later layer may only narrow Narro: it cannot introduce it, enable it, change the
/// program, add hosts or lengthen the timeout. Omitting the section keeps the earlier one.
fn merge_narro(base: Option<Narro>, over: Option<Narro>) -> Option<Narro> {
    let b = base?;
    let Some(o) = over else { return Some(b) };
    Some(Narro {
        enabled: b.enabled && o.enabled,
        bin: b.bin.clone(),
        allowed_hosts: inter(&b.allowed_hosts, &o.allowed_hosts),
        viewport: o.viewport,
        timeout_secs: b.timeout_secs.min(o.timeout_secs),
    })
}

/// `None` = everything; `Some` lists intersect, so a later layer can only remove entries.
fn inter_opt<T: Clone + PartialEq>(b: Option<Vec<T>>, o: Option<Vec<T>>) -> Option<Vec<T>> {
    match (b, o) {
        (None, x) | (x, None) => x,
        (Some(b), Some(o)) => Some(o.into_iter().filter(|x| b.contains(x)).collect()),
    }
}

/// Profiles merge per name. A later layer cannot introduce a profile (put profiles in your
/// user config), cannot change its identity (`claude_bin`, `claude_config_dir`, `gh_config_dir`, `browser`, `cloud_scope`, `home`,
/// `data_dir`: fixed by the introducing layer), and can only narrow its allowlists
/// (`environments`, `repos`, `notify`, `work_dirs`, `local_env`; `permission_mode` only gets
/// stricter; `default_location` is fixed). `label` and `default_environment` may
/// change (validation keeps the latter inside the allowlist).
///
/// A profile without its own `claude_bin` / `opencode_bin` is pinned to the program the base
/// layer would launch, so a later layer's `global.*_bin` cannot change what it runs.
/// `default_agent` is fixed like `default_location`.
fn merge_profiles(
    base: BTreeMap<String, Profile>,
    mut over: BTreeMap<String, Profile>,
    base_global: &Global,
) -> BTreeMap<String, Profile> {
    base.into_iter()
        .map(|(name, mut b)| {
            b.claude_bin
                .get_or_insert_with(|| base_global.claude_bin.clone());
            b.opencode_bin
                .get_or_insert_with(|| base_global.opencode_bin.clone());
            let Some(o) = over.remove(&name) else {
                return (name, b);
            };
            let work_dirs = if o.work_dirs.is_empty() {
                b.work_dirs.clone()
            } else {
                o.work_dirs
                    .into_iter()
                    .filter(|d| b.work_dirs.contains(d))
                    .collect()
            };
            let p = Profile {
                label: if o.label.is_empty() { b.label } else { o.label },
                claude_bin: b.claude_bin,
                claude_config_dir: b.claude_config_dir,
                gh_config_dir: b.gh_config_dir,
                browser: b.browser,
                cloud_scope: b.cloud_scope,
                opencode_bin: b.opencode_bin,
                agent_bin: b.agent_bin,
                default_agent: b.default_agent,
                home: b.home,
                data_dir: b.data_dir,
                default_environment: o.default_environment.or(b.default_environment),
                environments: inter_opt(b.environments, o.environments),
                repos: inter_opt(b.repos, o.repos),
                work_dirs,
                notify: inter_opt(b.notify, o.notify),
                narro_hosts: inter_opt(b.narro_hosts, o.narro_hosts),
                default_location: b.default_location,
                // Only ever stricter (fewer things run without a prompt).
                permission_mode: match (b.permission_mode, o.permission_mode) {
                    (b, Some(o)) if o.laxity() < b.unwrap_or_default().laxity() => Some(o),
                    (b, _) => b,
                },
                local_env: b
                    .local_env
                    .into_iter()
                    .filter(|k| o.local_env.is_empty() || o.local_env.contains(k))
                    .collect(),
                // Spends money: an explicit `false` in any layer wins.
                summarise: match (b.summarise, o.summarise) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (b, o) => o.or(b),
                },
            };
            (name, p)
        })
        .collect()
}

/// `[backup]` writes copies of the database to disk, so a later layer can neither introduce
/// it nor move it: `dir` is fixed by the first layer that has the section (an unset `dir` is
/// pinned to that layer's `<data_dir>/backups`), `keep` = the larger of the two (a later
/// layer cannot make rotation delete more), `interval_secs` = the longer (0 = off wins).
fn merge_backup(
    base: Option<BackupCfg>,
    over: Option<BackupCfg>,
    base_data_dir: &str,
) -> Option<BackupCfg> {
    let mut b = base?;
    if b.dir.is_none() && super::profile::path_ok(base_data_dir) {
        b.dir = Some(format!("{}/backups", base_data_dir.trim_end_matches('/')));
    }
    let Some(o) = over else { return Some(b) };
    let interval_secs = if b.interval_secs == 0 || o.interval_secs == 0 {
        0
    } else {
        b.interval_secs.max(o.interval_secs)
    };
    Some(BackupCfg {
        dir: b.dir,
        keep: b.keep.max(o.keep).max(1),
        interval_secs,
    })
}

/// `[[environments]]` merge per id: what an id points at (`cloud_env_id`, `prompt`) is fixed
/// by the earlier layer, so a profile's allowlist cannot be repointed at another cloud
/// environment. A later layer may only drop ids (an empty list keeps all); ids it adds are
/// ignored.
fn merge_environments(base: Vec<Environment>, over: Vec<Environment>) -> Vec<Environment> {
    if over.is_empty() {
        return base;
    }
    base.into_iter()
        .filter(|b| over.iter().any(|o| o.id == b.id))
        .collect()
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
    if base.global.opencode_bin != Global::default().opencode_bin {
        c.global.opencode_bin = base.global.opencode_bin.clone();
    }
    // The browser is a program Neil starts: fixed by the first layer that sets it.
    if base.global.browser.is_some() {
        c.global.browser = base.global.browser.clone();
    }
    // Where notes are written: the first (user) layer only; a repo file cannot start a sync.
    c.notes = base.notes.clone();
    // The browser program: user layer only.
    c.open = base.open.clone();
    // Which programs run as agents: user layer only.
    c.agent = base.agent.clone();
    // Which commands the `!` palette runs: user layer only.
    c.command = base.command.clone();
    // Which claude.ai pages Neil may open for you: user layer only.
    c.project = base.project.clone();
    // Review loop, mention inbox: account data and calls Neil makes; user layer only (H29).
    c.review_loop = base.review_loop.clone();
    c.mentions = base.mentions.clone();
    // Processes that outlive Neil: only the first (user) layer can ask for them.
    c.global.keep_sessions = base.global.keep_sessions;
    // The database (and the default backup dir, app lock) location: fixed like claude_bin.
    if base.global.data_dir != Global::default().data_dir {
        c.global.data_dir = base.global.data_dir.clone();
    }
    if over.global.default_profile.is_empty() {
        c.global.default_profile = base.global.default_profile.clone();
    }
    c.environments = merge_environments(base.environments, over.environments);
    c.repos = merge_repos(base.repos, over.repos);
    c.source = pick(base.source, over.source);
    // Merged by id: a later layer replaces a subscription of the same id, adds the others.
    c.subscription = {
        let mut v = base.subscription;
        for s in over.subscription {
            match v.iter_mut().find(|b| b.id == s.id) {
                Some(b) => *b = s,
                None => v.push(s),
            }
        }
        v
    };
    c.state = pick(base.state, over.state);
    c.attention = pick(base.attention, over.attention);
    c.queue = pick(base.queue, over.queue);
    c.bind = pick(base.bind, over.bind);
    c.wizard = pick(base.wizard, over.wizard);
    c.web.view = pick(base.web.view, over.web.view);
    // Any layer opting out of the update check wins.
    c.update.auto = base.update.auto && over.update.auto;
    c.integrations.narro = merge_narro(base.integrations.narro, over.integrations.narro);
    c.notify = merge_notify(base.notify, over.notify);
    c.allow_rules = super::allow::merge(base.allow_rules, over.allow_rules);
    c.profiles = merge_profiles(base.profiles, over.profiles, &base.global);
    c.backup = merge_backup(base.backup, over.backup, &base.global.data_dir);
    let mut flow = base.flow;
    flow.extend(over.flow);
    c.flow = flow;
    let mut group = base.group;
    group.extend(over.group);
    c.group = group;
    c
}

/// Any layer can turn notifications off or quieter; a later layer cannot point `sound_file`
/// anywhere once an earlier one set it (a repo-local file must not pick what gets played).
fn merge_notify(base: NotifyCfg, over: NotifyCfg) -> NotifyCfg {
    let mut c = over;
    c.enabled &= base.enabled;
    if !base.sound_file.is_empty() {
        c.sound_file = base.sound_file;
    }
    c.max_per_minute = match (base.max_per_minute, c.max_per_minute) {
        (0, m) | (m, 0) => m,
        (a, b) => a.min(b),
    };
    c
}
