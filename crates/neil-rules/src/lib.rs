#![forbid(unsafe_code)]
pub mod attention;
pub mod explain;
pub mod expr;
pub mod flow;
pub mod queue;
pub mod state;

pub use attention::AttentionHit;
pub use explain::{Explanation, RuleEval, explain};
#[doc(hidden)]
pub use expr::clear_compile_cache;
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
        let states = neil_core::config::effective_states(cfg);
        let att = neil_core::config::effective_attention(cfg);
        Ok(Self {
            states: StateMachine::compile_rules(&states)?,
            flows: FlowEngine::compile(cfg)?,
            attention: attention::compile(&att)?,
            queues: queue::compile(cfg)?,
        })
    }
}
