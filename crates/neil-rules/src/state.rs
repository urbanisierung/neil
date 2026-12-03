use crate::{
    RuleError,
    explain::RuleEval,
    expr::{Expr, Vars},
};
use neil_core::{Event, Light, SessionId, config::Config};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub from: String,
    pub to: String,
    pub event_id: i64,
    pub rule: String,
    pub expr: String,
}

/// Context-window usage as shown everywhere (session panel, sidebar/header pill, API).
/// The `/context` report is canonical; the status-line `N% context` is only an estimate
/// until a report has been seen for the session. This is the one place that decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ContextUsage {
    pub percent: u8,
    pub is_estimate: bool,
}

impl ContextUsage {
    /// `report` = last `/context` report percent, `status_line` = last status-line percent.
    /// A report always wins, whichever was seen more recently.
    pub fn resolve(report: Option<u8>, status_line: Option<u8>) -> Option<Self> {
        match (report, status_line) {
            (Some(p), _) => Some(Self {
                percent: p.min(100),
                is_estimate: false,
            }),
            (None, Some(p)) => Some(Self {
                percent: p.min(100),
                is_estimate: true,
            }),
            (None, None) => None,
        }
    }

    /// Display text: `42%` canonical, `~42%` estimate.
    pub fn label(&self) -> String {
        let tilde = if self.is_estimate { "~" } else { "" };
        format!("{tilde}{}%", self.percent)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionFacts {
    pub id: SessionId,
    pub repo: Option<String>,
    pub status: String,
    pub state: String,
    pub light: Light,
    pub age_secs: u64,
    pub unread: u32,
    pub context: Option<ContextUsage>,
}

impl SessionFacts {
    pub fn vars(&self) -> Vars {
        // Flat view for rules: `session.context_pct` stays a plain number (the nested
        // `context` object of the API shape costs a map per evaluation).
        #[derive(Serialize)]
        struct View<'a> {
            id: &'a SessionId,
            repo: &'a Option<String>,
            status: &'a str,
            state: &'a str,
            light: Light,
            age_secs: u64,
            unread: u32,
            context_pct: Option<u8>,
        }
        let v = View {
            id: &self.id,
            repo: &self.repo,
            status: &self.status,
            state: &self.state,
            light: self.light,
            age_secs: self.age_secs,
            unread: self.unread,
            context_pct: self.context.map(|c| c.percent),
        };
        Vars::new().with("session", serde_json::to_value(v).unwrap_or_default())
    }
}

struct Rule {
    name: String,
    light: Light,
    enter: Option<Expr>,
    exit: Option<Expr>,
}

pub struct StateMachine {
    rules: Vec<Rule>,
}

pub(crate) fn event_vars(ev: &Event, s: &SessionFacts) -> Vars {
    s.vars().with(
        "event",
        serde_json::json!({"id": ev.id, "session_id": ev.session_id, "kind": ev.kind, "data": ev.data}),
    )
}

fn opt(src: &str) -> Result<Option<Expr>, RuleError> {
    if src.trim().is_empty() {
        Ok(None)
    } else {
        Expr::compile(src).map(Some)
    }
}

impl StateMachine {
    pub fn compile(cfg: &Config) -> Result<Self, RuleError> {
        let rules = cfg
            .state
            .iter()
            .map(|s| {
                Ok(Rule {
                    name: s.name.clone(),
                    light: s.light,
                    enter: opt(&s.enter)?,
                    exit: s.exit.as_deref().map(opt).transpose()?.flatten(),
                })
            })
            .collect::<Result<_, RuleError>>()?;
        Ok(Self { rules })
    }

    pub fn light_of(&self, state: &str) -> Light {
        self.rules
            .iter()
            .find(|r| r.name == state)
            .map_or(Light::Unknown, |r| r.light)
    }

    pub fn step(&self, cur: &str, ev: &Event, s: &SessionFacts) -> Result<Transition, RuleError> {
        Ok(self.step_detailed(cur, ev, s).0)
    }

    /// Same as `step`, also returning every rule evaluation (for `explain`).
    pub fn step_detailed(
        &self,
        cur: &str,
        ev: &Event,
        s: &SessionFacts,
    ) -> (Transition, Vec<RuleEval>) {
        let vars = event_vars(ev, s);
        let mut evals = Vec::new();
        let (mut ok, mut errs) = (0usize, 0usize);
        let mut run = |rule: String, e: &Expr| {
            let r = e.eval_bool(&vars);
            match &r {
                Ok(_) => ok += 1,
                Err(_) => errs += 1,
            }
            evals.push(RuleEval {
                rule,
                expr: e.src().to_string(),
                result: r.map_err(|e| e.to_string()),
            });
            matches!(evals.last().map(|e| &e.result), Some(Ok(true)))
        };
        let mut state = cur.to_string();
        let mut by: (String, String) = (String::new(), String::new());
        if let Some(r) = self.rules.iter().find(|r| r.name == cur)
            && let Some(x) = &r.exit
            && run(format!("{}.exit", r.name), x)
        {
            state = "unknown".into();
            by = (format!("{}.exit", r.name), x.src().to_string());
        }
        for r in &self.rules {
            if let Some(x) = &r.enter
                && run(format!("{}.enter", r.name), x)
            {
                if r.name != state {
                    by = (format!("{}.enter", r.name), x.src().to_string());
                }
                state = r.name.clone();
                break;
            }
        }
        if ok == 0 && errs > 0 {
            state = "unknown".into();
            by = ("all_rules_errored".into(), String::new());
        }
        let rule = if state == cur { String::new() } else { by.0 };
        let expr = if state == cur { String::new() } else { by.1 };
        (
            Transition {
                from: cur.into(),
                to: state,
                event_id: ev.id,
                rule,
                expr,
            },
            evals,
        )
    }

    pub fn replay(
        &self,
        events: &[Event],
        s: &SessionFacts,
    ) -> Result<(String, Light, Vec<Transition>), RuleError> {
        let mut cur = "unknown".to_string();
        let mut trace = Vec::new();
        for ev in events {
            let t = self.step(&cur, ev, s)?;
            cur = t.to.clone();
            if t.from != t.to {
                trace.push(t);
            }
        }
        let l = self.light_of(&cur);
        Ok((cur, l, trace))
    }
}
