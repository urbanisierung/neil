//! Runs a registered tool: no shell, cleared environment (a small base set, the
//! tool's `pass_env`, and its resolved auth vars), its cwd, its timeout. Secret values
//! live only in the child env and in zeroized memory here; they are masked in the
//! returned output.
use crate::registry::{EnvRef, ToolDef};
use std::process::Stdio;
use std::time::Duration;
use zeroize::Zeroizing;

/// Resolves a reference to its value. Implemented over the OS keychain in the app.
pub trait SecretSource: Send + Sync {
    fn resolve(&self, r: &EnvRef) -> Result<Zeroizing<String>, String>;
}

/// Reads `env:` refs from the process env; `keychain:` refs fail (closed) unless a
/// keychain function is supplied.
pub struct EnvSecrets<F = fn(&str) -> Result<Zeroizing<String>, String>> {
    pub keychain: Option<F>,
}

impl<F: Fn(&str) -> Result<Zeroizing<String>, String> + Send + Sync> SecretSource
    for EnvSecrets<F>
{
    fn resolve(&self, r: &EnvRef) -> Result<Zeroizing<String>, String> {
        match r {
            EnvRef::Env(v) => std::env::var(v)
                .map(Zeroizing::new)
                .map_err(|_| format!("env var {v} is not set")),
            EnvRef::Keychain(n) => match &self.keychain {
                Some(f) => f(n),
                None => Err(format!(
                    "keychain:{n}: keychain support not compiled in (rebuild with --features keychain)"
                )),
            },
        }
    }
}

/// Resolved name/value pairs. `Debug` prints names only; values zeroized on drop.
#[derive(Clone, Default)]
pub struct ResolvedEnv(Vec<(String, Zeroizing<String>)>);

impl std::fmt::Debug for ResolvedEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(k, _)| format!("{k}=<redacted>")))
            .finish()
    }
}

impl ResolvedEnv {
    pub fn push(&mut self, k: String, v: Zeroizing<String>) {
        self.0.retain(|(n, _)| n != &k);
        self.0.push((k, v));
    }
    pub fn names(&self) -> Vec<&str> {
        self.0.iter().map(|(k, _)| k.as_str()).collect()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Masks every value (≥ 4 chars) in `s`.
    pub fn mask(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (_, v) in &self.0 {
            if v.len() >= 4 {
                out = out.replace(v.as_str(), "[REDACTED]");
            }
        }
        out
    }
}

/// Resolves every auth ref of `def` for `profile`. Any failure ⇒ error (fail closed).
pub fn resolve_env(
    def: &ToolDef,
    profile: Option<&str>,
    src: &dyn SecretSource,
) -> Result<ResolvedEnv, String> {
    let mut out = ResolvedEnv::default();
    for (name, r) in def.env_for(profile) {
        let v = src.resolve(&r).map_err(|e| format!("{name}: {e}"))?;
        out.push(name, v);
    }
    Ok(out)
}

/// Base variables every tool keeps (so an existing CLI login under `HOME` works).
pub const BASE_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    // Windows
    "SYSTEMROOT",
    "SystemRoot",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "PATHEXT",
];

/// The full child env (base + pass_env from `parent`, then resolved auth vars).
pub fn child_env(
    def: &ToolDef,
    parent: impl IntoIterator<Item = (String, String)>,
    auth: &ResolvedEnv,
) -> Vec<(String, Zeroizing<String>)> {
    let mut env: Vec<(String, Zeroizing<String>)> = parent
        .into_iter()
        .filter(|(k, _)| BASE_ENV.contains(&k.as_str()) || def.pass_env.iter().any(|p| p == k))
        .map(|(k, v)| (k, Zeroizing::new(v)))
        .collect();
    env.push(("NO_COLOR".into(), Zeroizing::new("1".into())));
    env.push(("GH_PROMPT_DISABLED".into(), Zeroizing::new("1".into())));
    for (k, v) in auth.iter() {
        env.retain(|(n, _)| n != k);
        env.push((k.into(), Zeroizing::new(v.into())));
    }
    env
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl ToolOutput {
    pub fn ok(&self) -> bool {
        self.code == Some(0) && !self.timed_out
    }
}

pub const MAX_OUTPUT: usize = 64 * 1024;

impl ResolvedEnv {
    /// Longest value that [`ResolvedEnv::mask`] would mask.
    fn max_len(&self) -> usize {
        self.0.iter().map(|(_, v)| v.len()).max().unwrap_or(0)
    }

    /// Masks every value (≥ 4 bytes) in `buf`, then cuts the result at `MAX_OUTPUT`
    /// bytes of `buf`. `total` is how many bytes the stream had (`buf` may hold only a
    /// prefix). A value that starts before the cut is masked whole, so `buf` must hold
    /// `MAX_OUTPUT + max value length` bytes when the stream was longer.
    fn mask_clip(&self, buf: &[u8], total: usize) -> String {
        let mut hits: Vec<(usize, usize)> = vec![];
        for (_, v) in &self.0 {
            let v = v.as_bytes();
            if v.len() < 4 || v.len() > buf.len() {
                continue;
            }
            let mut i = 0;
            while i + v.len() <= buf.len() {
                if &buf[i..i + v.len()] == v {
                    hits.push((i, i + v.len()));
                    i += v.len();
                } else {
                    i += 1;
                }
            }
        }
        hits.sort_unstable();
        let mut merged: Vec<(usize, usize)> = vec![];
        for (a, b) in hits {
            match merged.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        let cut = buf.len().min(MAX_OUTPUT);
        let mut out = Vec::with_capacity(cut + 64);
        let mut pos = 0;
        for (a, b) in merged {
            if a >= cut {
                break;
            }
            out.extend_from_slice(&buf[pos..a]);
            out.extend_from_slice(b"[REDACTED]");
            pos = b;
        }
        if pos < cut {
            out.extend_from_slice(&buf[pos..cut]);
        }
        let s = String::from_utf8_lossy(&out).into_owned();
        if total > MAX_OUTPUT {
            format!("{s}\n… [truncated {} bytes]", total - MAX_OUTPUT)
        } else {
            s
        }
    }
}

/// Reads a pipe to EOF, keeping at most `keep` bytes; the rest is read and dropped
/// so the child never blocks on a full pipe. Returns (kept bytes, total length).
async fn read_capped<R: tokio::io::AsyncRead + Unpin>(
    r: Option<R>,
    keep: usize,
) -> std::io::Result<(Vec<u8>, usize)> {
    use tokio::io::AsyncReadExt;
    let Some(mut r) = r else {
        return Ok((vec![], 0));
    };
    let (mut buf, mut total, mut chunk) = (Vec::new(), 0usize, vec![0u8; 8192]);
    loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            return Ok((buf, total));
        }
        total = total.saturating_add(n);
        let room = keep.saturating_sub(buf.len()).min(n);
        buf.extend_from_slice(&chunk[..room]);
    }
}

/// Spawns `def.bin args…`. Does **not** check allow/deny: callers do (`ToolDef::check`),
/// except for the configured health check.
pub async fn exec(
    def: &ToolDef,
    args: &[String],
    auth: &ResolvedEnv,
    timeout: Duration,
) -> Result<ToolOutput, String> {
    let mut cmd = tokio::process::Command::new(&def.bin);
    cmd.args(args)
        .env_clear()
        .envs(
            child_env(def, std::env::vars(), auth)
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str())),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(c) = def.cwd_path() {
        cmd.current_dir(c);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{}: cannot start {}: {e}", def.name, def.bin))?;
    // Keep the cap plus the longest secret, so a secret straddling the cut is still
    // seen whole and masked before the output is cut.
    let keep = MAX_OUTPUT + auth.max_len();
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let run = async {
        let (o, e, st) = tokio::join!(read_capped(out, keep), read_capped(err, keep), child.wait());
        Ok::<_, std::io::Error>((o?, e?, st?))
    };
    match tokio::time::timeout(timeout, run).await {
        Ok(Ok(((ob, ot), (eb, et), st))) => Ok(ToolOutput {
            code: st.code(),
            stdout: auth.mask_clip(&ob, ot),
            stderr: auth.mask_clip(&eb, et),
            timed_out: false,
        }),
        Ok(Err(e)) => Err(format!("{}: {e}", def.name)),
        Err(_) => Ok(ToolOutput {
            code: None,
            stdout: String::new(),
            stderr: format!("timed out after {}s", timeout.as_secs()),
            timed_out: true,
        }),
    }
}

/// Health check: resolve auth (fails closed) then run the `test` argv.
pub async fn health(
    def: &ToolDef,
    profile: Option<&str>,
    src: &dyn SecretSource,
) -> Result<ToolOutput, String> {
    def.validate()?;
    let auth = resolve_env(def, profile, src)?;
    exec(
        def,
        &def.test,
        &auth,
        Duration::from_secs(def.timeout_secs.min(30)),
    )
    .await
}

/// Checked invocation: allow/deny, resolve auth, run.
pub async fn invoke(
    def: &ToolDef,
    args: &[String],
    profile: Option<&str>,
    src: &dyn SecretSource,
) -> Result<ToolOutput, String> {
    if let crate::Verdict::Denied(why) = def.check(args) {
        return Err(format!("denied: {why}"));
    }
    let auth = resolve_env(def, profile, src)?;
    exec(def, args, &auth, Duration::from_secs(def.timeout_secs)).await
}
