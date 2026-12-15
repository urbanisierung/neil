//! `neil plan "<prompt>"`: ask claude for a typed plan, print it as a checklist, confirm,
//! then execute the steps in order. Nothing runs before the confirm; `--json` prints the plan
//! and runs nothing. The schema, parsing and validation live in `neil_core::plan`.

pub use neil_core::plan::Plan;
use neil_core::plan::{PlanContext, Step, parse_plan, planner_args, planner_prompt, validate};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Most planner stdout bytes kept.
pub const MAX_PLANNER_OUT: usize = 256 * 1024;
/// Most stderr bytes kept for an error message.
const MAX_PLANNER_ERR: usize = 4 * 1024;

/// `planner(args, stdin) -> stdout`, or a one-line reason it did not run.
pub type Planner<'a> = dyn FnMut(&[String], &str) -> Result<String, String> + 'a;

/// Runs one confirmed step; returns a one-line outcome.
pub trait PlanExecutor {
    fn exec(&mut self, step: &Step) -> anyhow::Result<String>;
}

/// How a `neil plan` run ended (errors are returned as `Err`).
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// `--json`: the plan was printed, nothing ran.
    Printed(Plan),
    /// The user said no; nothing ran.
    Declined,
    /// Every step ran.
    Done { steps: usize },
}

/// Plan, show, confirm, execute. `planner(args, stdin) -> stdout`. `ask` is not called when
/// `yes` or `json_only`; `exec` is never called unless the plan was confirmed.
#[allow(clippy::too_many_arguments)]
pub fn run(
    prompt: &str,
    ctx: &PlanContext,
    budget_usd: f64,
    json_only: bool,
    yes: bool,
    ask: &mut dyn FnMut(&Plan) -> bool,
    planner: &mut Planner<'_>,
    exec: &mut dyn PlanExecutor,
    out: &mut dyn Write,
) -> anyhow::Result<Outcome> {
    if prompt.trim().is_empty() {
        anyhow::bail!("say what to plan: neil plan \"<what you want>\"");
    }
    let args = planner_args(budget_usd);
    let stdout = planner(&args, &planner_prompt(prompt, ctx))
        .map_err(|e| anyhow::anyhow!("the planner did not run: {e}"))?;
    let plan = parse_plan(&stdout)?;
    validate(&plan, ctx)?;
    if json_only {
        writeln!(out, "{}", serde_json::to_string_pretty(&plan)?)?;
        return Ok(Outcome::Printed(plan));
    }
    writeln!(out, "{}", plan.title)?;
    if !plan.summary.trim().is_empty() {
        writeln!(out, "{}", plan.summary.trim())?;
    }
    for line in plan.checklist() {
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    if !yes && !ask(&plan) {
        writeln!(out, "Nothing was run.")?;
        return Ok(Outcome::Declined);
    }
    let n = plan.steps.len();
    for (i, step) in plan.steps.iter().enumerate() {
        match exec.exec(step) {
            Ok(msg) => writeln!(out, "[{}/{n}] ok: {msg}", i + 1)?,
            Err(e) => {
                writeln!(out, "[{}/{n}] failed: {e:#}", i + 1)?;
                if i + 1 < n {
                    writeln!(out, "Stopped; {} step(s) were not run.", n - i - 1)?;
                }
                return Err(e.context(format!("step {} ({}) failed", i + 1, step.kind())));
            }
        }
    }
    Ok(Outcome::Done { steps: n })
}

fn read_bounded(mut r: impl Read, max: usize) -> Vec<u8> {
    let mut v = Vec::new();
    let _ = r.by_ref().take(max as u64).read_to_end(&mut v);
    // Drain the rest so the child never blocks on a full pipe.
    let _ = std::io::copy(&mut r, &mut std::io::sink());
    v
}

/// A planner that runs `program <args>` with only `env` set (env cleared), the prompt on
/// stdin, stdout bounded, killed after `timeout`. Blocking.
pub fn claude_planner(
    program: &str,
    env: &[(String, String)],
    timeout: Duration,
) -> impl FnMut(&[String], &str) -> Result<String, String> + use<> {
    claude_planner_cancel(program, env, timeout, Default::default())
}

/// [`claude_planner`] whose child is killed within ~50 ms once `cancel` is set.
pub fn claude_planner_cancel(
    program: &str,
    env: &[(String, String)],
    timeout: Duration,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> impl FnMut(&[String], &str) -> Result<String, String> + use<> {
    let program = program.to_string();
    let env = env.to_vec();
    move |args: &[String], input: &str| {
        let mut cmd = Command::new(&program);
        cmd.args(args)
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("{program} could not be started: {e}"))?;
        let stdin = child.stdin.take().map(|mut w| {
            let data = input.as_bytes().to_vec();
            std::thread::spawn(move || {
                let _ = w.write_all(&data);
            })
        });
        let o = child
            .stdout
            .take()
            .map(|r| std::thread::spawn(move || read_bounded(r, MAX_PLANNER_OUT)));
        let e = child
            .stderr
            .take()
            .map(|r| std::thread::spawn(move || read_bounded(r, MAX_PLANNER_ERR)));
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if cancel.load(std::sync::atomic::Ordering::Relaxed) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("planning cancelled".into());
                }
                Ok(None) if start.elapsed() >= timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "{program} did not answer within {} s",
                        timeout.as_secs()
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(err) => return Err(err.to_string()),
            }
        };
        if let Some(h) = stdin {
            let _ = h.join();
        }
        let join = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
            h.and_then(|h| h.join().ok()).unwrap_or_default()
        };
        let stdout = String::from_utf8_lossy(&join(o)).into_owned();
        let stderr = String::from_utf8_lossy(&join(e)).trim().to_string();
        // A failed run with a JSON envelope on stdout (`is_error`) is reported by the parser.
        if status.success() || !stdout.trim().is_empty() {
            Ok(stdout)
        } else if stderr.is_empty() {
            Err(format!("{program} exited with {status}"))
        } else {
            Err(format!("{program} failed: {stderr}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::plan::DEFAULT_BUDGET_USD;

    const FIXTURE: &str = r#"{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.01,"result":"Sure:\n```json\n{\"title\":\"Demo\",\"summary\":\"Two steps\",\"steps\":[{\"kind\":\"add_repo\",\"repo\":\"acme/api\"},{\"kind\":\"note\",\"text\":\"done\"}]}\n```"}"#;

    #[derive(Default)]
    struct Rec {
        ran: Vec<String>,
        fail_at: Option<usize>,
    }
    impl PlanExecutor for Rec {
        fn exec(&mut self, step: &Step) -> anyhow::Result<String> {
            if self.fail_at == Some(self.ran.len()) {
                anyhow::bail!("demo failure");
            }
            self.ran.push(step.kind().to_string());
            Ok(step.describe())
        }
    }

    fn ctx() -> PlanContext {
        PlanContext {
            repos: vec!["acme/api".into()],
            accounts: vec!["work".into()],
            snippets: vec![],
        }
    }

    fn go(
        fixture: &str,
        json_only: bool,
        yes: bool,
        answer: bool,
        rec: &mut Rec,
    ) -> (anyhow::Result<Outcome>, String, usize, Vec<String>) {
        let mut asked = 0;
        let mut ask = |_: &Plan| {
            asked += 1;
            answer
        };
        let mut seen_args = Vec::new();
        let mut planner = |a: &[String], stdin: &str| {
            assert!(stdin.contains("demo prompt"));
            seen_args = a.to_vec();
            Ok(fixture.to_string())
        };
        let mut out = Vec::new();
        let r = run(
            "demo prompt",
            &ctx(),
            DEFAULT_BUDGET_USD,
            json_only,
            yes,
            &mut ask,
            &mut planner,
            rec,
            &mut out,
        );
        assert!(seen_args.iter().all(|a| !a.contains("demo prompt")));
        (r, String::from_utf8(out).unwrap(), asked, seen_args)
    }

    #[test]
    fn declined_runs_nothing() {
        let mut rec = Rec::default();
        let (r, out, asked, _) = go(FIXTURE, false, false, false, &mut rec);
        assert_eq!(r.unwrap(), Outcome::Declined);
        assert_eq!(asked, 1);
        assert!(rec.ran.is_empty());
        assert!(out.contains(" 1. Add repository acme/api"), "{out}");
        assert!(out.contains("Nothing was run."));
    }

    #[test]
    fn json_only_runs_nothing_and_never_asks() {
        let mut rec = Rec::default();
        let (r, out, asked, _) = go(FIXTURE, true, false, true, &mut rec);
        assert!(matches!(r.unwrap(), Outcome::Printed(_)));
        assert_eq!(asked, 0);
        assert!(rec.ran.is_empty());
        let p: Plan = serde_json::from_str(&out).unwrap();
        assert_eq!(p.steps.len(), 2);
    }

    #[test]
    fn yes_runs_in_order_without_asking() {
        let mut rec = Rec::default();
        let (r, out, asked, args) = go(FIXTURE, false, true, false, &mut rec);
        assert_eq!(r.unwrap(), Outcome::Done { steps: 2 });
        assert_eq!(asked, 0);
        assert_eq!(rec.ran, ["add_repo", "note"]);
        assert!(out.contains("[2/2] ok"));
        assert_eq!(args.last().unwrap(), "0.50");
    }

    #[test]
    fn confirmed_stops_at_first_error() {
        let mut rec = Rec {
            fail_at: Some(0),
            ..Default::default()
        };
        let (r, out, asked, _) = go(FIXTURE, false, false, true, &mut rec);
        assert!(r.is_err());
        assert_eq!(asked, 1);
        assert!(rec.ran.is_empty());
        assert!(out.contains("1 step(s) were not run"), "{out}");
    }

    #[test]
    fn unknown_or_invalid_steps_run_nothing() {
        for bad in [
            r#"{"title":"t","summary":"s","steps":[{"kind":"note","text":"x"},{"kind":"shell","cmd":"ls"}]}"#,
            r#"{"title":"t","summary":"s","steps":[{"kind":"start_session","prompt":"x","account":"stranger"}]}"#,
            r#"{"type":"result","is_error":true,"result":"over budget"}"#,
        ] {
            let mut rec = Rec::default();
            let (r, _, asked, _) = go(bad, false, true, true, &mut rec);
            assert!(r.is_err(), "{bad}");
            assert_eq!(asked, 0);
            assert!(rec.ran.is_empty());
        }
    }

    #[cfg(unix)]
    #[test]
    fn claude_planner_feeds_stdin_and_clears_env() {
        let mut p = claude_planner(
            "/bin/sh",
            &[("DEMO_VAR".into(), "demo".into())],
            Duration::from_secs(10),
        );
        let args = vec![
            "-c".into(),
            "printf '%s|' \"$DEMO_VAR\" \"$HOME\"; cat".into(),
        ];
        assert_eq!(p(&args, "from stdin").unwrap(), "demo||from stdin");
        let fail = vec!["-c".into(), "echo nope >&2; exit 3".into()];
        assert!(p(&fail, "").unwrap_err().contains("nope"));
        let slow = vec!["-c".into(), "exec sleep 5".into()];
        let mut q = claude_planner("/bin/sh", &[], Duration::from_millis(200));
        assert!(q(&slow, "").unwrap_err().contains("did not answer"));
    }
}
