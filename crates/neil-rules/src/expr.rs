//! Only module importing `cel_interpreter`.
use crate::RuleError;
use cel_interpreter::{Context, Program, Value};
use std::collections::BTreeMap;

pub struct Expr {
    src: String,
    prog: Program,
}

#[derive(Default, Clone)]
pub struct Vars(BTreeMap<String, serde_json::Value>);

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with(mut self, k: &str, v: serde_json::Value) -> Self {
        self.0.insert(k.to_string(), v);
        self
    }
}

impl Expr {
    pub fn compile(src: &str) -> Result<Self, RuleError> {
        // CEL parser may panic on pathological input; treat as compile error.
        let s = src.to_string();
        let prog = std::panic::catch_unwind(|| Program::compile(&s))
            .map_err(|_| RuleError::Compile {
                rule: src.into(),
                msg: "parser panic".into(),
            })?
            .map_err(|e| RuleError::Compile {
                rule: src.into(),
                msg: e.to_string(),
            })?;
        Ok(Self { src: s, prog })
    }
    pub fn src(&self) -> &str {
        &self.src
    }
    pub fn eval_bool(&self, vars: &Vars) -> Result<bool, RuleError> {
        let mut ctx = Context::default();
        for (k, v) in &vars.0 {
            let val = cel_interpreter::to_value(v).map_err(|e| RuleError::Eval(e.to_string()))?;
            ctx.add_variable_from_value(k.as_str(), val);
        }
        let out =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.prog.execute(&ctx)))
                .map_err(|_| RuleError::Eval("evaluator panic".into()))?
                .map_err(|e| RuleError::Eval(e.to_string()))?;
        match out {
            Value::Bool(b) => Ok(b),
            other => Err(RuleError::Eval(format!("expected bool, got {other:?}"))),
        }
    }
}

/// Plugs into core `ValidateCtx.compile_expr`.
pub fn compile_check(src: &str) -> Result<(), String> {
    Expr::compile(src).map(|_| ()).map_err(|e| e.to_string())
}
