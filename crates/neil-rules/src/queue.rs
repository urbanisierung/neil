use crate::{RuleError, Rules, expr::Expr, state::SessionFacts};
use neil_core::{SessionId, config::Config};

pub(crate) struct CompiledQueue {
    pub name: String,
    pub order: String,
    pub filter: Expr,
}

pub(crate) fn compile(cfg: &Config) -> Result<Vec<CompiledQueue>, RuleError> {
    cfg.queue
        .iter()
        .map(|q| {
            if !matches!(q.order.as_str(), "oldest" | "newest" | "priority") {
                return Err(RuleError::Unknown(format!("queue order {}", q.order)));
            }
            Ok(CompiledQueue {
                name: q.name.clone(),
                order: q.order.clone(),
                filter: Expr::compile(&q.filter)?,
            })
        })
        .collect()
}

impl Rules {
    pub fn queue_names(&self) -> Vec<&str> {
        self.queues.iter().map(|q| q.name.as_str()).collect()
    }

    pub fn queue(&self, name: &str, all: &[SessionFacts]) -> Result<Vec<SessionId>, RuleError> {
        let q = self
            .queues
            .iter()
            .find(|q| q.name == name)
            .ok_or_else(|| RuleError::Unknown(format!("queue {name}")))?;
        let mut v: Vec<(&SessionFacts, i64)> = Vec::new();
        for s in all {
            if q.filter.eval_bool(&s.vars()).unwrap_or(false) {
                let p = if q.order == "priority" {
                    self.attention(s)?.first().map_or(i64::MIN, |h| h.priority)
                } else {
                    0
                };
                v.push((s, p));
            }
        }
        match q.order.as_str() {
            "oldest" => v.sort_by(|a, b| {
                b.0.age_secs
                    .cmp(&a.0.age_secs)
                    .then_with(|| a.0.id.cmp(&b.0.id))
            }),
            "newest" => v.sort_by(|a, b| {
                a.0.age_secs
                    .cmp(&b.0.age_secs)
                    .then_with(|| a.0.id.cmp(&b.0.id))
            }),
            _ => v.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.0.age_secs.cmp(&a.0.age_secs))
                    .then_with(|| a.0.id.cmp(&b.0.id))
            }),
        }
        Ok(v.into_iter().map(|(s, _)| s.id.clone()).collect())
    }
}
