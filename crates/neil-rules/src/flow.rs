use crate::{
    RuleError,
    expr::{Expr, Vars},
};
use neil_core::{Light, LightRank, config::Config};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub name: String,
    pub light: Light,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowResult {
    pub stage: String,
    pub problems: Vec<Problem>,
    pub light: Light,
}

struct CFlow {
    stages: Vec<(String, Option<Expr>)>,
    problems: Vec<(String, Light, Expr)>,
}
pub struct FlowEngine {
    flows: BTreeMap<String, CFlow>,
    rank: LightRank,
}

impl FlowEngine {
    pub fn compile(cfg: &Config) -> Result<Self, RuleError> {
        let rank = LightRank::from_config(&cfg.light.rank)
            .map_err(|e| RuleError::Unknown(e.to_string()))?;
        let mut flows = BTreeMap::new();
        for (name, f) in &cfg.flow {
            let stages = f
                .stages
                .iter()
                .map(|s| {
                    Ok((
                        s.clone(),
                        f.stage
                            .get(s)
                            .map(|st| Expr::compile(&st.when))
                            .transpose()?,
                    ))
                })
                .collect::<Result<_, RuleError>>()?;
            let problems = f
                .problems
                .iter()
                .map(|p| Ok((p.name.clone(), p.light, Expr::compile(&p.when)?)))
                .collect::<Result<_, RuleError>>()?;
            flows.insert(name.clone(), CFlow { stages, problems });
        }
        Ok(Self { flows, rank })
    }

    pub fn evaluate(
        &self,
        flow: &str,
        subject: &serde_json::Value,
    ) -> Result<FlowResult, RuleError> {
        let f = self
            .flows
            .get(flow)
            .ok_or_else(|| RuleError::Unknown(format!("flow {flow}")))?;
        let vars = Vars::new().with("pr", subject.clone());
        let mut stage = f.stages.first().map(|s| s.0.clone()).unwrap_or_default();
        for (n, w) in &f.stages {
            if let Some(w) = w
                && w.eval_bool(&vars).unwrap_or(false)
            {
                stage = n.clone();
            }
        }
        let problems: Vec<Problem> = f
            .problems
            .iter()
            .filter(|(_, _, w)| w.eval_bool(&vars).unwrap_or(false))
            .map(|(n, l, _)| Problem {
                name: n.clone(),
                light: *l,
            })
            .collect();
        let light = if problems.is_empty() {
            Light::Green
        } else {
            self.rank.worst(problems.iter().map(|p| p.light))
        };
        Ok(FlowResult {
            stage,
            problems,
            light,
        })
    }
}
