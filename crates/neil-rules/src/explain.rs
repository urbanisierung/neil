use crate::{AttentionHit, Rules, Transition, state::SessionFacts};
use neil_core::{Event, Light};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleEval {
    pub rule: String,
    pub expr: String,
    pub result: Result<bool, String>,
}

#[derive(Clone, Debug)]
pub struct Explanation {
    pub state: String,
    pub light: Light,
    pub trace: Vec<Transition>,
    pub attention: Vec<AttentionHit>,
    pub queues: Vec<String>,
    /// Rule evaluations for the last event.
    pub considered: Vec<RuleEval>,
}

pub fn explain(rules: &Rules, events: &[Event], s: &SessionFacts) -> Explanation {
    let mut cur = "unknown".to_string();
    let (mut trace, mut considered) = (Vec::new(), Vec::new());
    for ev in events {
        let (t, evals) = rules.states.step_detailed(&cur, ev, s);
        cur = t.to.clone();
        considered = evals;
        if t.from != t.to {
            trace.push(t);
        }
    }
    let light = rules.states.light_of(&cur);
    let mut facts = s.clone();
    facts.state = cur.clone();
    facts.light = light;
    let attention = rules.attention(&facts).unwrap_or_default();
    let queues = rules
        .queue_names()
        .into_iter()
        .filter(|q| {
            rules
                .queue(q, std::slice::from_ref(&facts))
                .is_ok_and(|v| !v.is_empty())
        })
        .map(String::from)
        .collect();
    Explanation {
        state: cur,
        light,
        trace,
        attention,
        queues,
        considered,
    }
}

impl fmt::Display for Explanation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "state: {} ({})", self.state, self.light)?;
        writeln!(f, "trace:")?;
        for t in &self.trace {
            writeln!(
                f,
                "  #{} {} -> {} via {} [{}]",
                t.event_id, t.from, t.to, t.rule, t.expr
            )?;
        }
        writeln!(f, "attention:")?;
        for a in &self.attention {
            writeln!(
                f,
                "  {} (priority {}) notify={}",
                a.name,
                a.priority,
                a.notify.join(",")
            )?;
        }
        writeln!(f, "queues: {}", self.queues.join(","))?;
        writeln!(f, "considered:")?;
        for c in &self.considered {
            match &c.result {
                Ok(b) => writeln!(f, "  {} = {} [{}]", c.rule, b, c.expr)?,
                Err(e) => writeln!(f, "  {} = error: {} [{}]", c.rule, e, c.expr)?,
            }
        }
        Ok(())
    }
}
