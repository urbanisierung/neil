//! Only module importing `cel_interpreter`.
use crate::RuleError;
use cel_interpreter::{Context, Program, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, LazyLock, Mutex},
};

pub struct Expr {
    src: String,
    prog: Arc<Program>,
}

/// Most compiled programs kept. A config has tens of expressions; when edits of a long-running
/// app have filled the cache it is emptied and fills again from the live config.
const CACHE_MAX: usize = 512;

/// Compiled programs by expression text, process-wide. A program depends on its text only, so
/// a cached one gives the same results as a fresh one. Only successful compiles are kept.
static CACHE: LazyLock<Mutex<HashMap<String, Arc<Program>>>> = LazyLock::new(Mutex::default);

fn cache() -> std::sync::MutexGuard<'static, HashMap<String, Arc<Program>>> {
    CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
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

/// Empties the compile cache. For benchmarks and tests that measure a first compile; the app
/// never needs it.
#[doc(hidden)]
pub fn clear_compile_cache() {
    cache().clear();
}

impl Expr {
    pub fn compile(src: &str) -> Result<Self, RuleError> {
        if let Some(prog) = cache().get(src).cloned() {
            return Ok(Self {
                src: src.to_string(),
                prog,
            });
        }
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
        let prog = Arc::new(prog);
        let mut c = cache();
        if c.len() >= CACHE_MAX {
            c.clear();
        }
        c.insert(s.clone(), prog.clone());
        drop(c);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cached_program_is_shared_and_evaluates_the_same() {
        let src = "x > 41 && y == \"cache-test-a\"";
        let a = Expr::compile(src).unwrap();
        let b = Expr::compile(src).unwrap();
        assert!(Arc::ptr_eq(&a.prog, &b.prog));
        assert_eq!(b.src(), src);
        let v = |x: i64| {
            Vars::new()
                .with("x", serde_json::json!(x))
                .with("y", serde_json::json!("cache-test-a"))
        };
        for x in [0, 41, 42] {
            assert_eq!(a.eval_bool(&v(x)).unwrap(), b.eval_bool(&v(x)).unwrap());
            assert_eq!(b.eval_bool(&v(x)).unwrap(), x > 41);
        }
    }

    #[test]
    fn errors_are_not_cached_and_stay_errors() {
        let bad = "x == == \"cache-test-b\"";
        for _ in 0..2 {
            assert!(matches!(Expr::compile(bad), Err(RuleError::Compile { .. })));
        }
        assert!(!cache().contains_key(bad));
    }

    #[test]
    fn the_cache_is_bounded() {
        for i in 0..(CACHE_MAX + 50) {
            Expr::compile(&format!("x == {i} && \"cache-test-c\" != \"\"")).unwrap();
            assert!(cache().len() <= CACHE_MAX);
        }
        // an expression compiled before the cache was emptied still works
        let e = Expr::compile("x == 0 && \"cache-test-c\" != \"\"").unwrap();
        assert!(
            e.eval_bool(&Vars::new().with("x", serde_json::json!(0)))
                .unwrap()
        );
    }
}
