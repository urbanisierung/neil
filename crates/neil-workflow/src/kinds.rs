//! Step kinds. Each kind parses and checks its own params; new kinds (plugins) implement
//! [`StepKind`] and are added to a [`Registry`].
use crate::{
    dur,
    host::{ClaudeReq, EnvVal, GhRead, GhWrite, Host, ProcSpec, parse_pr},
    redact::RunRedactor,
    template,
};
use async_trait::async_trait;
use neil_rules::{Expr, Vars};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

pub type Outputs = Map<String, Value>;

/// What a running step sees. `params` are already rendered (except the kind's raw keys).
pub struct StepCx<'a> {
    pub host: &'a dyn Host,
    pub params: &'a toml::Table,
    pub step_id: &'a str,
    /// Run context: `inputs`, `steps`, `event`, `run`, `workflow`.
    pub ctx: &'a Value,
    pub log: &'a (dyn Fn(&str) + Send + Sync),
    pub redact: &'a RunRedactor,
    /// Sessions this run started (only those may be answered).
    pub sessions: &'a Mutex<Vec<String>>,
}

#[async_trait]
pub trait StepKind: Send + Sync {
    fn name(&self) -> &'static str;
    /// Top-level params not templated (CEL sources).
    fn raw_keys(&self) -> &'static [&'static str] {
        &[]
    }
    /// Static check of the unrendered params.
    fn validate(&self, params: &toml::Table) -> Result<(), String>;
    /// Writes outside neil (never retried).
    fn is_write(&self, _params: &toml::Table) -> bool {
        false
    }
    /// One line for dry-run, from rendered params.
    fn describe(&self, params: &toml::Table) -> String;
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String>;
}

#[derive(Clone)]
pub struct Registry(BTreeMap<&'static str, Arc<dyn StepKind>>);

impl Registry {
    pub fn empty() -> Self {
        Self(BTreeMap::new())
    }
    pub fn builtin() -> Self {
        let mut r = Self::empty();
        for k in [
            Arc::new(Claude) as Arc<dyn StepKind>,
            Arc::new(Run),
            Arc::new(Wait),
            Arc::new(Answer),
            Arc::new(Notify),
            Arc::new(Gh),
        ] {
            r.register(k).expect("builtin kinds are distinct");
        }
        r
    }
    pub fn register(&mut self, k: Arc<dyn StepKind>) -> Result<(), String> {
        if self.0.contains_key(k.name()) {
            return Err(format!("step kind {:?} already registered", k.name()));
        }
        self.0.insert(k.name(), k);
        Ok(())
    }
    pub fn get(&self, name: &str) -> Option<&Arc<dyn StepKind>> {
        self.0.get(name)
    }
    pub fn names(&self) -> Vec<&'static str> {
        self.0.keys().copied().collect()
    }
}

fn parse<T: DeserializeOwned>(t: &toml::Table) -> Result<T, String> {
    toml::Value::Table(t.clone())
        .try_into()
        .map_err(|e: toml::de::Error| e.message().to_string())
}

fn cel(src: &str) -> Result<Expr, String> {
    Expr::compile(src).map_err(|e| e.to_string())
}

/// CEL variables of a run context.
pub fn vars(ctx: &Value) -> Vars {
    let g = |k: &str| ctx.get(k).cloned().unwrap_or(json!({}));
    Vars::new()
        .with("inputs", g("inputs"))
        .with("steps", g("steps"))
        .with("event", g("event"))
}

// ---- claude ---------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaudeP {
    prompt: String,
    repo: Option<String>,
    env: Option<String>,
    title: Option<String>,
    profile: Option<String>,
}
fn opt(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

pub struct Claude;
#[async_trait]
impl StepKind for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let c: ClaudeP = parse(p)?;
        if c.prompt.trim().is_empty() {
            return Err("prompt is empty".into());
        }
        // The profile is part of what a trust review approves: a literal, never chosen at
        // run time by an input or event.
        if c.profile.as_deref().is_some_and(|p| p.contains("${{")) {
            return Err("profile must be a literal name (templating refused)".into());
        }
        Ok(())
    }
    fn describe(&self, p: &toml::Table) -> String {
        let c: ClaudeP = match parse(p) {
            Ok(c) => c,
            Err(e) => return e,
        };
        format!(
            "start a Claude session in {} under {} and wait: {:?}",
            c.repo.as_deref().unwrap_or("(no repo)"),
            opt(c.profile)
                .map(|p| format!("profile {p:?}"))
                .unwrap_or_else(|| "the run's profile".into()),
            c.prompt
        )
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let c: ClaudeP = parse(cx.params)?;
        let id = cx
            .host
            .spawn_claude(ClaudeReq {
                prompt: c.prompt,
                repo: opt(c.repo),
                env: opt(c.env),
                title: opt(c.title),
                profile: opt(c.profile),
            })
            .await?;
        cx.sessions.lock().expect("lock").push(id.clone());
        (cx.log)(&format!("session {id} started"));
        let st = loop {
            cx.host.tick().await;
            let st = cx.host.session_state(&id).await?;
            if st.ended {
                break st;
            }
            tokio::time::sleep(cx.host.poll()).await;
        };
        (cx.log)(&format!("session {id} ended: {}", st.status));
        let mut o = Outputs::new();
        o.insert("session_id".into(), json!(id));
        o.insert("status".into(), json!(st.status));
        o.insert("exit_code".into(), json!(st.exit_code));
        if st.exit_code != Some(0) {
            return Err(format!("session {id} ended {}", st.status));
        }
        Ok(o)
    }
}

// ---- run ------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(untagged)]
enum EnvSpec {
    Plain(String),
    Secret(SecretRef),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretRef {
    secret: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunP {
    argv: Option<Vec<String>>,
    argv_linux: Option<Vec<String>>,
    argv_macos: Option<Vec<String>>,
    argv_unix: Option<Vec<String>>,
    argv_windows: Option<Vec<String>>,
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, EnvSpec>,
    #[serde(default)]
    json: bool,
    ok_codes: Option<Vec<i32>>,
    #[serde(default)]
    inherit_env: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
    Windows,
}
impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Macos
        } else {
            Os::Linux
        }
    }
}

impl RunP {
    fn argv(&self, os: Os) -> Option<&Vec<String>> {
        match os {
            Os::Linux => self.argv_linux.as_ref().or(self.argv_unix.as_ref()),
            Os::Macos => self.argv_macos.as_ref().or(self.argv_unix.as_ref()),
            Os::Windows => self.argv_windows.as_ref(),
        }
        .or(self.argv.as_ref())
    }
    fn all(&self) -> impl Iterator<Item = &Vec<String>> {
        [
            &self.argv,
            &self.argv_linux,
            &self.argv_macos,
            &self.argv_unix,
            &self.argv_windows,
        ]
        .into_iter()
        .flatten()
    }
}

const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "cmd",
    "pwsh",
    "powershell",
];
fn is_shell(prog: &str) -> bool {
    let base = prog
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(prog)
        .to_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    SHELLS.contains(&base)
}
fn env_name_ok(k: &str) -> bool {
    let mut c = k.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

pub struct Run;
#[async_trait]
impl StepKind for Run {
    fn name(&self) -> &'static str {
        "run"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let r: RunP = parse(p)?;
        if r.argv(Os::current()).is_none() {
            return Err(format!("no argv for {:?}", Os::current()));
        }
        for a in r.all() {
            let Some(prog) = a.first() else {
                return Err("argv is empty".into());
            };
            if template::has_template(prog) {
                return Err("the program (argv[0]) cannot be templated".into());
            }
            if is_shell(prog) && a[1..].iter().any(|x| template::has_template(x)) {
                return Err(format!(
                    "templating into a {prog} script is refused; pass the value through env"
                ));
            }
        }
        for k in &r.inherit_env {
            if !env_name_ok(k) {
                return Err(format!("bad inherit_env name {k:?}"));
            }
        }
        for (k, v) in &r.env {
            if !env_name_ok(k) {
                return Err(format!("bad env name {k:?}"));
            }
            if let EnvSpec::Secret(s) = v
                && template::has_template(&s.secret)
            {
                return Err("a secret name cannot be templated".into());
            }
        }
        Ok(())
    }
    fn describe(&self, p: &toml::Table) -> String {
        let r: RunP = match parse(p) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let env: Vec<&str> = r.env.keys().map(String::as_str).collect();
        format!(
            "run {:?}{}{}",
            r.argv(Os::current()).cloned().unwrap_or_default(),
            r.cwd.map(|d| format!(" in {d}")).unwrap_or_default(),
            if env.is_empty() {
                String::new()
            } else {
                format!(" env {}", env.join(","))
            }
        )
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let r: RunP = parse(cx.params)?;
        let argv = r.argv(Os::current()).ok_or("no argv for this OS")?.clone();
        let mut env = vec![];
        for (k, v) in r.env {
            let v = match v {
                EnvSpec::Plain(s) => EnvVal::Plain(s),
                EnvSpec::Secret(s) => {
                    let sec = cx.host.secret(&s.secret)?;
                    cx.redact.add(sec.expose());
                    EnvVal::Secret(sec)
                }
            };
            env.push((k, v));
        }
        (cx.log)(&format!("$ {argv:?}"));
        let out = cx
            .host
            .run_process(ProcSpec {
                argv,
                cwd: r.cwd.filter(|d| !d.is_empty()).map(Into::into),
                env,
                inherit: r.inherit_env,
            })
            .await?;
        let (so, se) = (cx.redact.redact(&out.stdout), cx.redact.redact(&out.stderr));
        for l in so.lines().chain(se.lines()) {
            (cx.log)(l);
        }
        let mut o = Outputs::new();
        o.insert("exit_code".into(), json!(out.code));
        if r.json {
            let v: Value =
                serde_json::from_str(&so).map_err(|e| format!("stdout is not JSON: {e}"))?;
            o.insert("json".into(), v);
        }
        o.insert("stdout".into(), json!(so));
        o.insert("stderr".into(), json!(se));
        let ok = r.ok_codes.unwrap_or_else(|| vec![0]);
        match out.code {
            Some(c) if ok.contains(&c) => Ok(o),
            c => Err(format!("exit code {c:?}")),
        }
    }
}

// ---- wait -----------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitP {
    #[serde(rename = "for")]
    dur: Option<String>,
    until: Option<String>,
    every: Option<String>,
    pr: Option<String>,
}

pub struct Wait;
#[async_trait]
impl StepKind for Wait {
    fn name(&self) -> &'static str {
        "wait"
    }
    fn raw_keys(&self) -> &'static [&'static str] {
        &["until"]
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let w: WaitP = parse(p)?;
        match (&w.dur, &w.until) {
            (Some(d), None) => dur::parse(d).map(|_| ()),
            (None, Some(u)) => {
                if let Some(e) = &w.every {
                    dur::parse(e)?;
                }
                cel(u).map(|_| ())
            }
            _ => Err("wait needs exactly one of `for` or `until`".into()),
        }
    }
    fn describe(&self, p: &toml::Table) -> String {
        let w: WaitP = match parse(p) {
            Ok(w) => w,
            Err(e) => return e,
        };
        match (w.dur, w.until) {
            (Some(d), _) => format!("wait {d}"),
            (_, Some(u)) => format!(
                "wait until {u}{}",
                w.pr.map(|p| format!(" (reading {p})")).unwrap_or_default()
            ),
            _ => String::new(),
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let w: WaitP = parse(cx.params)?;
        let t0 = tokio::time::Instant::now();
        let done = |o: &mut Outputs| {
            o.insert("waited_secs".into(), json!(t0.elapsed().as_secs()));
        };
        let mut o = Outputs::new();
        if let Some(d) = w.dur {
            tokio::time::sleep(dur::parse(&d)?).await;
            done(&mut o);
            return Ok(o);
        }
        let e = cel(w.until.as_deref().ok_or("no until")?)?;
        let every = match w.every {
            Some(s) => dur::parse(&s)?,
            None => Duration::from_secs(30),
        };
        loop {
            let mut v = vars(cx.ctx);
            if let Some(pr) = &w.pr {
                v = v.with("pr", cx.host.gh_read(GhRead::View, pr).await?);
            }
            if e.eval_bool(&v).map_err(|e| e.to_string())? {
                done(&mut o);
                return Ok(o);
            }
            tokio::time::sleep(every).await;
        }
    }
}

// ---- answer ---------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerP {
    session: String,
    answer: String,
    when: Option<String>,
}
const ANSWERS: &[&str] = &[
    "y", "n", "enter", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

pub struct Answer;
#[async_trait]
impl StepKind for Answer {
    fn name(&self) -> &'static str {
        "answer"
    }
    fn raw_keys(&self) -> &'static [&'static str] {
        &["when"]
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let a: AnswerP = parse(p)?;
        if !ANSWERS.contains(&a.answer.as_str()) {
            return Err(format!("answer must be one of {ANSWERS:?}"));
        }
        if let Some(w) = &a.when {
            cel(w)?;
        }
        Ok(())
    }
    fn describe(&self, p: &toml::Table) -> String {
        match parse::<AnswerP>(p) {
            Ok(a) => format!("answer {:?} to session {}", a.answer, a.session),
            Err(e) => e,
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let a: AnswerP = parse(cx.params)?;
        if !cx.sessions.lock().expect("lock").contains(&a.session) {
            return Err(format!("session {} was not started by this run", a.session));
        }
        let q = cx
            .host
            .pending_question(&a.session)
            .await?
            .ok_or("no pending prompt")?;
        let mut o = Outputs::new();
        if let Some(w) = &a.when
            && !cel(w)?
                .eval_bool(&Vars::new().with("question", json!(q)))
                .map_err(|e| e.to_string())?
        {
            (cx.log)("prompt does not match `when`; not answered");
            o.insert("answered".into(), json!(false));
            return Ok(o);
        }
        cx.host.answer(&a.session, &a.answer).await?;
        (cx.log)(&format!("answered {:?}", a.answer));
        o.insert("answered".into(), json!(true));
        Ok(o)
    }
}

// ---- notify ---------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotifyP {
    title: String,
    #[serde(default)]
    text: String,
}

pub struct Notify;
#[async_trait]
impl StepKind for Notify {
    fn name(&self) -> &'static str {
        "notify"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        parse::<NotifyP>(p).map(|_| ())
    }
    fn describe(&self, p: &toml::Table) -> String {
        match parse::<NotifyP>(p) {
            Ok(n) => format!("notify {:?}: {:?}", n.title, n.text),
            Err(e) => e,
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let n: NotifyP = parse(cx.params)?;
        cx.host
            .notify(&cx.redact.redact(&n.title), &cx.redact.redact(&n.text))
            .await?;
        Ok(Outputs::new())
    }
}

// ---- gh -------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GhP {
    action: String,
    pr: String,
    body: Option<String>,
}

pub struct Gh;
#[async_trait]
impl StepKind for Gh {
    fn name(&self) -> &'static str {
        "gh"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let g: GhP = parse(p)?;
        match (g.action.as_str(), &g.body) {
            ("view" | "checks" | "auto_merge", None) => {}
            ("comment", Some(b)) if !b.trim().is_empty() => {}
            ("comment", _) => return Err("comment needs a body".into()),
            ("view" | "checks" | "auto_merge", Some(_)) => {
                return Err(format!("{} takes no body", g.action));
            }
            (a, _) => {
                return Err(format!(
                    "gh action {a:?} unknown (view, checks, comment, auto_merge)"
                ));
            }
        }
        if !template::has_template(&g.pr) {
            parse_pr(&g.pr)?;
        }
        Ok(())
    }
    fn is_write(&self, p: &toml::Table) -> bool {
        // Unknown / unparsable counts as a write (fail closed).
        parse::<GhP>(p).map_or(true, |g| !matches!(g.action.as_str(), "view" | "checks"))
    }
    fn describe(&self, p: &toml::Table) -> String {
        match parse::<GhP>(p) {
            Ok(g) => format!(
                "gh {} {}{}",
                g.action,
                g.pr,
                g.body.map(|b| format!(" body {b:?}")).unwrap_or_default()
            ),
            Err(e) => e,
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let g: GhP = parse(cx.params)?;
        parse_pr(&g.pr)?;
        let mut o = Outputs::new();
        match g.action.as_str() {
            "view" | "checks" => {
                let w = if g.action == "view" {
                    GhRead::View
                } else {
                    GhRead::Checks
                };
                o.insert("json".into(), cx.host.gh_read(w, &g.pr).await?);
            }
            "comment" => {
                let body = g.body.ok_or("no body")?;
                let r = cx
                    .host
                    .gh_write(GhWrite::Comment {
                        pr: g.pr,
                        body: cx.redact.redact(&body),
                    })
                    .await?;
                o.insert("outcome".into(), json!(r));
            }
            "auto_merge" => {
                let r = cx.host.gh_write(GhWrite::AutoMerge { pr: g.pr }).await?;
                o.insert("outcome".into(), json!(r));
            }
            a => return Err(format!("gh action {a:?} unknown")),
        }
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> toml::Table {
        toml::from_str(s).unwrap()
    }
    #[test]
    fn claude_profile_is_literal_and_shown_in_review() {
        let c = Claude;
        assert!(
            c.validate(&t(r#"prompt = "x"
profile = "work""#))
                .is_ok()
        );
        let e = c
            .validate(&t(r#"prompt = "x"
profile = "${{ inputs.p }}""#))
            .unwrap_err();
        assert!(e.contains("literal"), "{e}");
        assert!(
            c.describe(&t(r#"prompt = "x"
profile = "work""#))
                .contains("profile \"work\"")
        );
        assert!(
            c.describe(&t(r#"prompt = "x""#))
                .contains("the run's profile")
        );
    }
    #[test]
    fn run_refuses_shell_templating() {
        let r = Run;
        assert!(
            r.validate(&t(r#"argv = ["cargo", "update", "-p", "${{ inputs.x }}"]"#))
                .is_ok()
        );
        let e = r
            .validate(&t(r#"argv = ["sh", "-c", "echo ${{ inputs.x }}"]"#))
            .unwrap_err();
        assert!(e.contains("refused"), "{e}");
        assert!(
            r.validate(&t(
                r#"argv = ["C:\\Windows\\cmd.exe", "/c", "x ${{ inputs.x }}"]"#
            ))
            .is_err()
        );
        assert!(r.validate(&t(r#"argv = ["${{ inputs.p }}"]"#)).is_err());
        assert!(r.validate(&t(r#"argv = []"#)).is_err());
        assert!(r.validate(&t(r#"argv_windows = ["x"]"#)).is_err() != cfg!(windows));
        assert!(
            r.validate(&t(r#"argv = ["x"]
env = { "BAD-NAME" = "1" }"#))
                .is_err()
        );
        assert!(
            r.validate(&t(r#"argv = ["x"]
bogus = 1"#))
                .is_err()
        );
    }
    #[test]
    fn gh_shapes() {
        let g = Gh;
        assert!(
            g.validate(&t(r#"action = "comment"
pr = "a/b#1""#))
                .is_err()
        );
        assert!(
            g.validate(&t(r#"action = "merge"
pr = "a/b#1""#))
                .is_err()
        );
        assert!(
            g.validate(&t(r#"action = "view"
pr = "a/b""#))
                .is_err()
        );
        assert!(g.is_write(&t(r#"action = "comment"
pr = "a/b#1"
body = "x""#)));
        assert!(!g.is_write(&t(r#"action = "checks"
pr = "a/b#1""#)));
    }
    #[test]
    fn wait_and_answer() {
        assert!(Wait.validate(&t(r#"for = "5m""#)).is_ok());
        assert!(
            Wait.validate(&t(r#"for = "5m"
until = "true""#))
                .is_err()
        );
        assert!(Wait.validate(&t(r#"until = "(""#)).is_err());
        assert!(
            Answer
                .validate(&t(r#"session = "s"
answer = "yes""#))
                .is_err()
        );
        assert!(
            Answer
                .validate(&t(r#"session = "s"
answer = "y"
when = "question.contains('tests')""#))
                .is_ok()
        );
    }
}
