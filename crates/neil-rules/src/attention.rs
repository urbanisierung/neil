use crate::{RuleError, Rules, expr::Expr, state::SessionFacts};
use neil_core::config::Attention;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttentionHit {
    pub name: String,
    pub priority: i64,
    pub notify: Vec<String>,
}

pub(crate) struct CompiledAttention {
    pub name: String,
    pub priority: i64,
    pub notify: Vec<String>,
    pub when: Expr,
}

pub(crate) fn compile(rules: &[Attention]) -> Result<Vec<CompiledAttention>, RuleError> {
    rules
        .iter()
        .map(|a| {
            Ok(CompiledAttention {
                name: a.name.clone(),
                priority: a.priority,
                notify: a.notify.clone(),
                when: Expr::compile(&a.when)?,
            })
        })
        .collect()
}

impl Rules {
    /// Hits sorted by priority desc, then name. Eval errors count as no hit.
    pub fn attention(&self, s: &SessionFacts) -> Result<Vec<AttentionHit>, RuleError> {
        let vars = s.vars();
        let mut hits: Vec<_> = self
            .attention
            .iter()
            .filter(|a| a.when.eval_bool(&vars).unwrap_or(false))
            .map(|a| AttentionHit {
                name: a.name.clone(),
                priority: a.priority,
                notify: a.notify.clone(),
            })
            .collect();
        hits.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(hits)
    }
}
