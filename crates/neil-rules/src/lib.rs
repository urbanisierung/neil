#![forbid(unsafe_code)]
pub mod attention;
pub mod explain;
pub mod expr;
pub mod flow;
pub mod queue;
pub mod state;

pub use attention::AttentionHit;
pub use explain::{Explanation, RuleEval, explain};
pub use expr::{Expr, Vars, compile_check};
pub use flow::{FlowEngine, FlowResult, Problem};
pub use state::{ContextUsage, SessionFacts, StateMachine, Transition};

use neil_core::config::Config;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error("compile {rule}: {msg}")]
    Compile { rule: String, msg: String },
    #[error("eval: {0}")]
    Eval(String),
    #[error("unknown {0}")]
    Unknown(String),
}

pub struct Rules {
    pub states: StateMachine,
    pub flows: FlowEngine,
    pub(crate) attention: Vec<attention::CompiledAttention>,
    pub(crate) queues: Vec<queue::CompiledQueue>,
}

impl Rules {
    /// Compiles the rules of `cfg`; a config with no `[[state]]` (or no `[[attention]]`)
    /// gets the built-in ones (`neil_core::config::defaults`) for that part.
    pub fn compile(cfg: &Config) -> Result<Self, RuleError> {
        let cfg = &*neil_core::config::with_default_rules(cfg);
        Ok(Self {
            states: StateMachine::compile(cfg)?,
            flows: FlowEngine::compile(cfg)?,
            attention: attention::compile(cfg)?,
            queues: queue::compile(cfg)?,
        })
    }
}
