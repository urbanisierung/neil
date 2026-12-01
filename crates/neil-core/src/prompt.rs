use crate::{
    config::Config,
    error::ConfigError,
    ids::{EnvId, RepoSlug, SessionId},
};
use sha2::{Digest, Sha256};

pub struct PromptInput<'a> {
    pub cfg: &'a Config,
    pub env: &'a EnvId,
    pub repo: Option<&'a RepoSlug>,
    pub task: &'a str,
    pub parent: Option<&'a SessionId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledPrompt {
    pub text: String,
    /// (layer name, sha256 hex of layer text)
    pub layers: Vec<(String, String)>,
}

fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Layers concatenated in configured order; the task is always appended last, verbatim.
pub fn compile_prompt(i: &PromptInput) -> Result<CompiledPrompt, ConfigError> {
    let env = i
        .cfg
        .environments
        .iter()
        .find(|e| e.id == i.env.as_str())
        .ok_or_else(|| {
            ConfigError::invalid("environment", format!("unknown environment {}", i.env))
        })?;
    let mut parts: Vec<(String, String)> = vec![];
    for l in &i.cfg.prompts.layers {
        let t = match l.as_str() {
            "base" => i.cfg.prompts.base.clone(),
            "environment" => env.prompt.clone(),
            "repo" => i
                .repo
                .and_then(|r| i.cfg.repos.iter().find(|x| &x.slug == r))
                .map(|r| r.prompt.clone())
                .unwrap_or_default(),
            "task" => continue, // always last
            other => {
                return Err(ConfigError::invalid(
                    "prompts.layers",
                    format!("unknown layer {other:?}"),
                ));
            }
        };
        parts.push((l.clone(), t));
    }
    parts.push(("task".into(), i.task.to_string()));
    let mut text = String::new();
    let mut layers = vec![];
    for (name, t) in parts {
        if t.is_empty() {
            continue;
        }
        text.push_str(&format!("## {name}\n{t}\n"));
        layers.push((name, sha(&t)));
    }
    Ok(CompiledPrompt { text, layers })
}
