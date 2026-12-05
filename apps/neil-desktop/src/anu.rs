//! `neil anu …`: identities, settings, compose → preview → confirm → post, drafts and the
//! stdio MCP proxy sessions start. Keys live in the OS keychain (service `neil`, account
//! `<profile>/anu-<name>`); the CLI also accepts `NEIL_SECRET_ANU_<NAME>[__<PROFILE>]`,
//! the MCP proxy only the keychain. See docs/ANU.md.
use crate::cli::{AnuArgs, AnuCmd, AnuIdCmd, AnuPost};
use anyhow::{Result, anyhow};
use neil_anu::{
    AnuApi, AnuFile, Base, Draft, HttpApi, Identity, Kind, Preview,
    mcp::{HttpUpstream, Proxy},
    registry::{key_account, key_env_var},
    session::session_anu,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
};
use zeroize::Zeroizing;

pub fn file_or_default(f: Option<PathBuf>) -> PathBuf {
    f.unwrap_or_else(AnuFile::default_path)
}

/// Drafts live next to `anu.toml` (`anu-drafts/<code>.json`, 0600): redacted text only,
/// never in sqlite or a backup.
fn drafts_dir(file: &Path) -> PathBuf {
    file.parent().unwrap_or(Path::new(".")).join("anu-drafts")
}

/// The confirm step needs a person: stdin and stderr must be a terminal. A steered session
/// runs `neil` with pipes, so it neither sees the code nor can repeat it (SA-05). Debug
/// builds accept `NEIL_ANU_ASSUME_TTY` so the CLI tests can drive the flow.
fn interactive() -> bool {
    use std::io::IsTerminal;
    (std::io::stdin().is_terminal() && std::io::stderr().is_terminal())
        || (cfg!(debug_assertions) && std::env::var_os("NEIL_ANU_ASSUME_TTY").is_some())
}

const NO_TTY: &str = "posting needs a confirmation from a person: run this from a terminal, \
                      or confirm in the Neil app";

/// The user's own `anu.toml`. `NEIL_ANU_FILE` only counts in debug builds: a session can
/// set env vars for the `neil` it runs.
fn user_anu_path() -> PathBuf {
    if cfg!(debug_assertions) {
        return AnuFile::default_path();
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from("."))
        .join("neil")
        .join("anu.toml")
}

fn is_same_file(file: &Path, own: &Path) -> bool {
    match (std::fs::canonicalize(file), std::fs::canonicalize(own)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn valid_code(c: &str) -> bool {
    c.len() == 12
        && c.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// ---------- keys ----------

#[cfg(feature = "keychain")]
fn keychain_get(account: &str) -> Result<Zeroizing<String>, String> {
    let k = keyring::Entry::new("neil", account)
        .and_then(|e| e.get_password())
        .map(Zeroizing::new)
        .map_err(|e| format!("keychain entry {account:?}: {e}"))?;
    neil_runner::register_secret(&k);
    Ok(k)
}
#[cfg(not(feature = "keychain"))]
fn keychain_get(account: &str) -> Result<Zeroizing<String>, String> {
    Err(format!(
        "keychain entry {account:?}: keychain support not compiled in (rebuild with --features keychain)"
    ))
}

#[cfg(feature = "keychain")]
fn keychain_set(account: &str, v: &str) -> Result<(), String> {
    keyring::Entry::new("neil", account)
        .and_then(|e| e.set_password(v))
        .map_err(|e| format!("keychain entry {account:?}: {e}"))
}
#[cfg(not(feature = "keychain"))]
fn keychain_set(account: &str, _v: &str) -> Result<(), String> {
    Err(format!(
        "cannot store {account:?}: keychain support not compiled in (rebuild with --features keychain, \
         or use --no-key and NEIL_SECRET_ANU_<NAME>)"
    ))
}

#[cfg(feature = "keychain")]
fn keychain_delete(account: &str) {
    if let Ok(e) = keyring::Entry::new("neil", account) {
        let _ = e.delete_credential();
    }
}
#[cfg(not(feature = "keychain"))]
fn keychain_delete(_account: &str) {}

/// CLI key lookup: the scoped env override first, then the keychain. Fails closed.
/// The key joins the process-wide redaction set.
pub fn cli_key(profile: &str, identity: &str) -> Result<Zeroizing<String>, String> {
    let k = match key_env_var(profile, identity).and_then(|n| std::env::var(n).ok()) {
        Some(v) if !v.is_empty() => Zeroizing::new(v),
        _ => keychain_get(&key_account(profile, identity))?,
    };
    neil_runner::register_secret(&k);
    Ok(k)
}

fn api() -> Result<HttpApi> {
    let base = Base::from_env().map_err(|e| anyhow!(e))?;
    HttpApi::new(base).map_err(|e| anyhow!(e))
}

// ---------- spawn hook ----------

/// The anu MCP server entry for a new session of `profile` (`None` unless opted in).
/// Invalid `anu.toml` refuses the spawn, like an invalid `tools.toml`.
pub fn session_extra(
    file: &Path,
    profile: &str,
    neil_exe: &str,
) -> Result<Option<neil_tools::claude::ExtraServer>, String> {
    let f = AnuFile::load(file).map_err(|e| format!("anu.toml: {e}"))?;
    Ok(
        session_anu(&f, profile, neil_exe, &file.to_string_lossy()).map(|s| {
            neil_tools::claude::ExtraServer {
                name: s.server.into(),
                launch: neil_tools::claude::McpLaunch {
                    command: s.command,
                    args: s.args,
                },
                allow: s.allow,
                note: s.note,
            }
        }),
    )
}

// ---------- CLI ----------

fn read_stdin_text() -> Result<String> {
    let mut s = String::new();
    std::io::stdin().take(64 * 1024).read_to_string(&mut s)?;
    Ok(s)
}

fn line(i: &Identity, active: bool) -> String {
    format!(
        "{} {}{}",
        if active { "*" } else { " " },
        i.name,
        i.handle
            .as_deref()
            .map(|h| format!(" ({h})"))
            .unwrap_or_default()
    )
}

pub async fn cli(a: AnuArgs, profile: &str) -> Result<ExitCode> {
    let file = file_or_default(a.file);
    match a.cmd {
        AnuCmd::Id(c) => id_cmd(&file, profile, c).await,
        AnuCmd::Status => status(&file, profile).await,
        AnuCmd::Set { key, value } => set(&file, profile, &key, &value),
        AnuCmd::Post(p) => post(&file, profile, *p).await,
        AnuCmd::Drafts { rm } => drafts(&file, rm.as_deref()),
        AnuCmd::Mcp { identity } => mcp(&file, profile, identity.as_deref()).await,
    }
}

async fn id_cmd(file: &Path, profile: &str, c: AnuIdCmd) -> Result<ExitCode> {
    let mut f = AnuFile::load(file)?;
    match c {
        AnuIdCmd::Add {
            name,
            handle,
            no_verify,
            no_key,
        } => {
            let id = Identity {
                name: name.clone(),
                profile: profile.into(),
                handle,
            };
            f.add(id)?; // validates before any key is read or stored
            if !no_key {
                let key = neil_runner::Secret::from_stdin_line()?;
                if key.expose().trim().is_empty() {
                    return Err(anyhow!("empty key on stdin"));
                }
                if !no_verify {
                    let me = api()?
                        .me(key.expose().trim())
                        .await
                        .map_err(|e| anyhow!("key check failed: {e} (use --no-verify to skip)"))?;
                    println!("verified: {}", me.summary());
                }
                keychain_set(&key_account(profile, &name), key.expose().trim())
                    .map_err(|e| anyhow!(e))?;
            }
            f.save(file)?;
            println!(
                "added anu identity {name} to profile {profile}{}",
                if f.settings(profile).active.as_deref() == Some(name.as_str()) {
                    " (active)"
                } else {
                    ""
                }
            );
            Ok(ExitCode::SUCCESS)
        }
        AnuIdCmd::Ls { json } => {
            let active = f.settings(profile).active;
            let ids = f.for_profile(profile);
            if json {
                let v: Vec<_> = ids
                    .iter()
                    .map(|i| {
                        serde_json::json!({
                            "name": i.name, "handle": i.handle,
                            "active": active.as_deref() == Some(i.name.as_str()),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else if ids.is_empty() {
                println!(
                    "no anu identities in profile {profile}; add one with `neil anu id add <name>`"
                );
            } else {
                for i in ids {
                    println!("{}", line(i, active.as_deref() == Some(i.name.as_str())));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        AnuIdCmd::Rm { name } => {
            f.remove(profile, &name)?;
            f.save(file)?;
            keychain_delete(&key_account(profile, &name));
            println!("removed anu identity {name}");
            Ok(ExitCode::SUCCESS)
        }
        AnuIdCmd::Use { name } => {
            f.set_active(profile, &name)?;
            f.save(file)?;
            println!("active anu identity for profile {profile}: {name}");
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn status(file: &Path, profile: &str) -> Result<ExitCode> {
    let f = AnuFile::load(file)?;
    let s = f.settings(profile);
    println!("profile {profile}");
    match f.pick(profile, None) {
        Ok(i) => {
            println!("identity: {}", line(i, true).trim_start_matches("* "));
            match cli_key(profile, &i.name) {
                Ok(k) => match api()?.me(&k).await {
                    Ok(me) => println!("anu: {}", me.summary()),
                    Err(e) => println!("anu: {e}"),
                },
                Err(e) => println!("key: not available ({e})"),
            }
        }
        Err(e) => println!("identity: none ({e})"),
    }
    println!(
        "mcp: {}{}",
        if s.mcp { "on" } else { "off" },
        if s.mcp && s.mcp_write {
            " (write tools ON)"
        } else {
            ""
        }
    );
    if !s.default_topics.is_empty() {
        println!("default topics: {}", s.default_topics.join(", "));
    }
    if !s.auto_post_workflows.is_empty() {
        println!(
            "auto-post workflows (no confirm!): {}",
            s.auto_post_workflows.join(", ")
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn on_off(v: &str) -> Result<bool> {
    match v {
        "on" | "true" | "yes" => Ok(true),
        "off" | "false" | "no" => Ok(false),
        _ => Err(anyhow!("{v:?}: use on or off")),
    }
}

fn set(file: &Path, profile: &str, key: &str, value: &str) -> Result<ExitCode> {
    let mut f = AnuFile::load(file)?;
    let s = f.settings_mut(profile);
    match key {
        "mcp" => s.mcp = on_off(value)?,
        "mcp-write" | "mcp_write" => {
            s.mcp_write = on_off(value)?;
            if s.mcp_write {
                eprintln!(
                    "warning: sessions of profile {profile} can now call anu write tools (publish, annotate, \
                     handshake, retract, mute) as your identity; each call still asks for permission in the session"
                );
            }
        }
        "topics" | "default-topics" => {
            s.default_topics = value
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(String::from)
                .collect()
        }
        "auto-post-add" => {
            if !s.auto_post_workflows.iter().any(|w| w == value) {
                s.auto_post_workflows.push(value.into());
            }
            eprintln!(
                "warning: workflow {value} can now post to anu WITHOUT a preview or confirmation"
            );
        }
        "auto-post-rm" => s.auto_post_workflows.retain(|w| w != value),
        k => {
            return Err(anyhow!(
                "unknown setting {k:?} (mcp, mcp-write, topics, auto-post-add, auto-post-rm)"
            ));
        }
    }
    f.save(file)?;
    println!("ok");
    Ok(ExitCode::SUCCESS)
}

/// Builds the draft from the CLI flags (text from the argument or stdin).
pub fn draft_from(f: &AnuFile, profile: &str, p: &AnuPost, text: &str) -> Result<Draft> {
    let ident = f
        .pick(profile, p.identity.as_deref())
        .map_err(|e| anyhow!(e))?;
    let mut d = Draft::from_text(profile, &ident.name, text);
    d.kind = Some(Kind::parse(&p.kind).ok_or_else(|| {
        anyhow!(
            "--kind {:?}: one of {}",
            p.kind,
            Kind::ALL.map(|k| k.as_str()).join(", ")
        )
    })?);
    d.url = p.url.clone();
    d.topics = if p.topic.is_empty() {
        f.settings(profile).default_topics
    } else {
        p.topic.clone()
    };
    d.products = p.product.clone();
    for kv in &p.field {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| anyhow!("--field {kv:?}: expected KEY=VALUE"))?;
        d.fields.insert(k.trim().into(), v.into());
    }
    Ok(d)
}

fn save_draft(dir: &Path, code: &str, d: &Draft) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = dir.join(format!("{code}.json"));
    let tmp = dir.join(format!("{code}.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(d)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, path)?;
    Ok(())
}

fn load_draft(dir: &Path, code: &str) -> Result<Draft> {
    if !valid_code(code) {
        return Err(anyhow!(
            "{code:?} is not a confirm code (12 hex characters)"
        ));
    }
    let s = std::fs::read_to_string(dir.join(format!("{code}.json")))
        .map_err(|_| anyhow!("no draft with code {code} (see `neil anu drafts`)"))?;
    Ok(serde_json::from_str(&s)?)
}

/// Prepares with neil's redactor; the identity's key (when resolvable) is masked too.
fn prepare(d: &Draft, key: Option<&str>) -> Result<Preview> {
    let s = key.map(|k| neil_runner::Secret::from_reader_line(&mut k.as_bytes()));
    let s = match s {
        Some(Ok(s)) => Some(s),
        _ => None,
    };
    let red = neil_runner::Redactor::new(&s.iter().collect::<Vec<_>>());
    d.prepare(&red).map_err(|e| anyhow!(e))
}

async fn publish(p: &Preview, c: neil_anu::draft::Confirmed, key: &str) -> Result<ExitCode> {
    if p.body.to_string().contains(key) {
        return Err(anyhow!("refused: the post contains the identity's key"));
    }
    match api()?.publish(key, &c).await {
        Ok(r) => {
            match r.link {
                Some(l) => println!("posted as {}: {l}", p.identity),
                None => println!("posted as {} (no record id returned)", p.identity),
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(e) => {
            eprintln!("not posted: {e}");
            Ok(ExitCode::from(1))
        }
    }
}

async fn post(file: &Path, profile: &str, p: AnuPost) -> Result<ExitCode> {
    let f = AnuFile::load(file)?;
    let dir = drafts_dir(file);
    if let Some(code) = &p.confirm {
        if !interactive() {
            return Err(anyhow!(NO_TTY));
        }
        let d = load_draft(&dir, code)?;
        if d.profile != profile {
            return Err(anyhow!(
                "draft {code} belongs to profile {}; use --profile {}",
                d.profile,
                d.profile
            ));
        }
        f.pick(profile, Some(&d.identity)).map_err(|e| anyhow!(e))?;
        let key = cli_key(profile, &d.identity).map_err(|e| anyhow!("no key: {e}"))?;
        let pv = prepare(&d, Some(&key))?;
        let c = pv.confirm(code).map_err(|e| anyhow!(e))?;
        print!("{}", pv.render());
        let out = publish(&pv, c, &key).await?;
        if out == ExitCode::SUCCESS {
            let _ = std::fs::remove_file(dir.join(format!("{code}.json")));
        }
        return Ok(out);
    }
    let text = match p.text.as_deref() {
        None | Some("-") => read_stdin_text()?,
        Some(t) => t.to_string(),
    };
    let d = draft_from(&f, profile, &p, &text)?;
    let key = cli_key(profile, &d.identity).ok();
    let pv = prepare(&d, key.as_deref().map(|k| k.as_str()))?;
    if !p.auto && !interactive() {
        // Preview only: without a terminal the code is never shown.
        let r = pv.render();
        print!(
            "{}",
            r.lines()
                .filter(|l| !l.starts_with("confirm code:"))
                .map(|l| format!("{l}\n"))
                .collect::<String>()
        );
        return Err(anyhow!("not posted: {NO_TTY}"));
    }
    print!("{}", pv.render());
    if p.auto {
        let wf = p.workflow.as_deref().unwrap_or("");
        let c = pv
            .confirm_auto(&f.settings(profile), wf)
            .map_err(|e| anyhow!(e))?;
        let key = key.ok_or_else(|| anyhow!("no key for identity {}", d.identity))?;
        return publish(&pv, c, &key).await;
    }
    save_draft(&dir, &pv.code, &d)?;
    println!(
        "\nnot posted. To post exactly this, run:\n  neil{} anu post --confirm {}",
        if profile == neil_core::config::DEFAULT_PROFILE {
            String::new()
        } else {
            format!(" --profile {profile}")
        },
        pv.code
    );
    Ok(ExitCode::SUCCESS)
}

fn drafts(file: &Path, rm: Option<&str>) -> Result<ExitCode> {
    let dir = drafts_dir(file);
    if let Some(code) = rm {
        if !valid_code(code) {
            return Err(anyhow!("{code:?} is not a confirm code"));
        }
        std::fs::remove_file(dir.join(format!("{code}.json")))
            .map_err(|_| anyhow!("no draft {code}"))?;
        println!("deleted draft {code}");
        return Ok(ExitCode::SUCCESS);
    }
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut names: Vec<_> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                e.file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".json"))
                    .filter(|c| valid_code(c))
                    .map(String::from)
            })
            .collect();
        names.sort();
        for code in names {
            if let Ok(d) = load_draft(&dir, &code) {
                n += 1;
                println!(
                    "{code}  [{}] {}/{}  {}",
                    d.kind.unwrap_or(Kind::Other).as_str(),
                    d.profile,
                    d.identity,
                    neil_anu::client::clean(&d.headline, 60)
                );
            }
        }
    }
    if n == 0 {
        println!("no drafts");
    }
    Ok(ExitCode::SUCCESS)
}

/// The stdio MCP proxy a session starts. Its environment is the session's, so the key
/// comes from the keychain only; without one it runs anonymously (reads need no key).
async fn mcp(file: &Path, profile: &str, identity: Option<&str>) -> Result<ExitCode> {
    // The key comes from the keychain but the permissions from `file`: only the user's own
    // file may combine them, or a written file could switch `mcp_write` on (SA-05).
    if !is_same_file(file, &user_anu_path()) {
        return Err(anyhow!(
            "neil anu mcp only runs with your own anu.toml (the default location)"
        ));
    }
    let f = AnuFile::load(file)?;
    let s = f.settings(profile);
    if !s.mcp {
        return Err(anyhow!(
            "anu MCP is off for profile {profile} (neil anu set mcp on)"
        ));
    }
    let key = match identity {
        Some(n) => {
            f.pick(profile, Some(n)).map_err(|e| anyhow!(e))?;
            match keychain_get(&key_account(profile, n)) {
                Ok(k) => Some(k),
                Err(e) => {
                    eprintln!("neil anu mcp: {e}; continuing without a key (read-only)");
                    None
                }
            }
        }
        None => None,
    };
    let write = s.mcp_write && key.is_some();
    let proxy = Proxy {
        upstream: Box::new(HttpUpstream::new(api()?, key)),
        write,
    };
    proxy
        .serve(
            tokio::io::BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
        )
        .await?;
    Ok(ExitCode::SUCCESS)
}

// ---------- window (palette / compose) ----------

/// One identity as the window lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityLine {
    pub name: String,
    pub handle: Option<String>,
    pub active: bool,
}

/// Identities of `profile` (empty when `anu.toml` is missing or invalid).
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn identity_lines(file: &Path, profile: &str) -> Vec<IdentityLine> {
    let Ok(f) = AnuFile::load(file) else {
        return vec![];
    };
    let active = f.pick(profile, None).ok().map(|i| i.name.clone());
    f.for_profile(profile)
        .into_iter()
        .map(|i| IdentityLine {
            name: i.name.clone(),
            handle: i.handle.clone(),
            active: active.as_deref() == Some(i.name.as_str()),
        })
        .collect()
}

/// Palette "anu: use identity …".
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn use_identity(file: &Path, profile: &str, name: &str) -> Result<(), String> {
    let mut f = AnuFile::load(file).map_err(|e| e.to_string())?;
    f.set_active(profile, name).map_err(|e| e.to_string())?;
    f.save(file).map_err(|e| e.to_string())
}

fn compose_draft(f: &AnuFile, profile: &str, text: &str) -> Result<Draft, String> {
    let ident = f.pick(profile, None)?;
    Ok(Draft::from_compose(
        profile,
        &ident.name,
        text,
        &f.settings(profile).default_topics,
    ))
}

/// The compose box's preview: rendered text and its confirm code. No network, no key
/// needed (the key, when available, is masked too).
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn compose_preview(file: &Path, profile: &str, text: &str) -> Result<(String, String), String> {
    let f = AnuFile::load(file).map_err(|e| e.to_string())?;
    let d = compose_draft(&f, profile, text)?;
    let key = cli_key(profile, &d.identity).ok();
    let p = prepare(&d, key.as_deref().map(|k| k.as_str())).map_err(|e| e.to_string())?;
    Ok((p.render(), p.code))
}

/// Posts the compose text the user confirmed in the preview showing `code`. Refused when
/// the text (or identity, profile, settings) no longer yields that exact preview.
/// `Ok` = the line for a toast (with the record link when anu returned one).
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub async fn compose_post(
    file: &Path,
    profile: &str,
    text: &str,
    code: &str,
) -> Result<String, String> {
    let f = AnuFile::load(file).map_err(|e| e.to_string())?;
    let d = compose_draft(&f, profile, text)?;
    let key = cli_key(profile, &d.identity)?;
    let p = prepare(&d, Some(&key)).map_err(|e| e.to_string())?;
    let c = p.confirm(code).map_err(|e| e.to_string())?;
    if p.body.to_string().contains(key.as_str()) {
        return Err("refused: the post contains the identity's key".into());
    }
    let r = api()
        .map_err(|e| e.to_string())?
        .publish(&key, &c)
        .await
        .map_err(|e| e.to_string())?;
    Ok(match r.link {
        Some(l) => format!("Posted to anu as {}: {l}", p.identity),
        None => format!("Posted to anu as {}", p.identity),
    })
}

/// The window's anu handle. The profile is read from the orchestrator at every call: a
/// profile switch in the window applies to the next list / preview / post.
#[cfg(feature = "gui")]
pub fn gui_handle(o: std::sync::Arc<neil_orchestrator::Orchestrator>) -> neil_ui::gui::AnuHandle {
    use std::sync::Arc;
    let file = AnuFile::default_path();
    let (f1, o1) = (file.clone(), o.clone());
    let (f2, o2) = (file.clone(), o.clone());
    let (f3, o3) = (file.clone(), o.clone());
    neil_ui::gui::AnuHandle {
        list: Arc::new(move || {
            identity_lines(&f1, &o1.active_profile())
                .into_iter()
                .map(|l| neil_ui::AnuLine {
                    name: l.name,
                    handle: l.handle,
                    active: l.active,
                })
                .collect()
        }),
        use_identity: Arc::new(move |name: &str| use_identity(&f2, &o2.active_profile(), name)),
        preview: Arc::new(move |text: &str| compose_preview(&f3, &o3.active_profile(), text)),
        post: Arc::new(
            move |text: String, code: String| -> neil_ui::gui::ActFuture {
                let (file, profile) = (file.clone(), o.active_profile());
                Box::pin(async move { compose_post(&file, &profile, &text, &code).await })
            },
        ),
    }
}

/// `neil demo`'s anu handle: the real registry file (a throwaway one in the demo dir), list,
/// switch and preview as in the app, but no key is read (no keychain, no env) and the post
/// sends nothing: it only answers with the toast a post would show.
#[cfg(feature = "gui")]
pub fn demo_handle(file: PathBuf, profile: &'static str) -> neil_ui::gui::AnuHandle {
    use std::sync::Arc;
    let (f1, f2, f3) = (file.clone(), file.clone(), file);
    neil_ui::gui::AnuHandle {
        list: Arc::new(move || {
            identity_lines(&f1, profile)
                .into_iter()
                .map(|l| neil_ui::AnuLine {
                    name: l.name,
                    handle: l.handle,
                    active: l.active,
                })
                .collect()
        }),
        use_identity: Arc::new(move |name: &str| use_identity(&f2, profile, name)),
        preview: Arc::new(move |text: &str| {
            let f = AnuFile::load(&f3).map_err(|e| e.to_string())?;
            let d = compose_draft(&f, profile, text)?;
            let p = prepare(&d, None).map_err(|e| e.to_string())?;
            Ok((p.render(), p.code))
        }),
        post: Arc::new(|_text: String, _code: String| -> neil_ui::gui::ActFuture {
            Box::pin(async { Ok("Demo: nothing was posted (no network in the demo)".into()) })
        }),
    }
}
