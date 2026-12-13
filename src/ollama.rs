//! Local Ollama adapter; only sanitized facts are sent over loopback.
use crate::decision::{
    Decision, DecisionContext, DecisionModel, ModelConfig, PROMPT_VERSION, SCHEMA_VERSION, schema,
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::process::Command;

pub struct Ollama {
    config: ModelConfig,
}
impl Ollama {
    pub fn new(config: ModelConfig) -> Result<Self> {
        ensure!(
            !config.name.is_empty()
                && config.name.len() <= 128
                && config
                    .name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b':')),
            "invalid local model name"
        );
        ensure!(
            !config.name.to_ascii_lowercase().contains("cloud"),
            "cloud models are not allowed"
        );
        Ok(Self { config })
    }
    fn request(&self, endpoint: &str, request: &Value) -> Result<Value> {
        let out = Command::new("/usr/bin/curl")
            .args(["-q", "-fsS", "--noproxy", "*", "--connect-timeout", "2"])
            .args([
                "-m",
                &self.config.timeout_seconds.to_string(),
                "--max-filesize",
                "65536",
            ])
            .args(["-w", "%{http_code}", "--json", &request.to_string()])
            .arg(format!("http://127.0.0.1:11434/api/{endpoint}"))
            .output()?;
        ensure!(
            out.status.success() && out.stdout.ends_with(b"200") && out.stdout.len() <= 65539,
            "local Ollama request failed"
        );
        Ok(serde_json::from_slice(&out.stdout[..out.stdout.len() - 3])?)
    }
}
impl DecisionModel for Ollama {
    fn decide(&self, context: &DecisionContext) -> Result<Decision> {
        // Cloud aliases can proxy remote inference even through loopback. Refuse them before chat.
        let details = self.request("show", &json!({"model":self.config.name}))?;
        ensure!(
            details.is_object() && details.get("error").is_none(),
            "local model unavailable"
        );
        for field in ["remote_host", "remote_model"] {
            ensure!(
                details.get(field).is_none_or(Value::is_null),
                "remote model is not permitted"
            );
        }
        let request = json!({
            "model": self.config.name, "stream": false, "think": false, "keep_alive": 0,
            "messages": [{"role":"system", "content":format!("Decision protocol {PROMPT_VERSION}; schema {SCHEMA_VERSION}. You assess Cargo output safety for moving to Trash. If safety_gate is blocked, reject. If safety_gate is passed, assess whether the output can be regenerated without losing user data. Approve low-risk rebuildable outputs. If regeneration is uncertain, review. Recent use affects rebuild time only. Return only the four JSON fields required by the schema. For approve use risk low and requires_human_review false. For reject use risk high and requires_human_review false. For review use risk medium and requires_human_review true. Give a short reason describing the evidence.")},
                {"role":"user", "content":serde_json::to_string(&json!({"facts":context,"safety_gate":if context.observed_issues.is_empty() { "passed" } else { "blocked" }}))?}],
            "options":{"temperature":self.config.temperature,"num_predict":256,"num_ctx":2048}, "format":schema()
        });
        let value = self.request("chat", &request)?;
        parse(value, &self.config.name)
    }
    fn review_worktree(&self, evidence: &crate::worktree::Evidence) -> Result<Decision> {
        let details = self.request("show", &json!({"model":self.config.name}))?;
        ensure!(
            details.is_object() && details.get("error").is_none(),
            "local model unavailable"
        );
        for field in ["remote_host", "remote_model"] {
            ensure!(
                details.get(field).is_none_or(Value::is_null),
                "remote model is not permitted"
            );
        }
        let gate = !evidence.locked
            && evidence.dirty_or_untracked_or_ignored == Some(false)
            && evidence.unique_commits == Some(0)
            && evidence.head_commit_days_idle.is_some();
        let request = json!({"model": self.config.name, "stream": false, "think": false, "keep_alive": 0,
            "messages": [{"role":"system", "content":format!("Worktree review protocol {}; schema {}. This is shadow review only. No worktree can be removed. If safety_gate is blocked, reject with risk high and requires_human_review false. If safety_gate is passed, return review with risk medium and requires_human_review true: commit age is incomplete activity evidence, so human review is needed. Never approve or claim deletion is safe. Return only the four required JSON fields and a short reason.", crate::worktree::PROMPT_VERSION, SCHEMA_VERSION)},
            {"role":"user", "content":serde_json::to_string(&json!({"facts":evidence,"safety_gate":if gate { "passed" } else { "blocked" }}))?}],
            "options":{"temperature":self.config.temperature,"num_predict":256,"num_ctx":2048}, "format":schema()});
        parse(self.request("chat", &request)?, &self.config.name)
    }
}
fn parse(value: Value, model: &str) -> Result<Decision> {
    #[derive(Deserialize)]
    struct Reply {
        model: String,
        done: bool,
        done_reason: String,
        message: Message,
        error: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Message {
        role: String,
        content: String,
    }
    let reply: Reply = serde_json::from_value(value)?;
    ensure!(
        reply.model == model
            && reply.done
            && reply.done_reason == "stop"
            && reply.message.role == "assistant"
            && reply.error.is_none(),
        "unexpected local Ollama response"
    );
    Decision::parse(&reply.message.content)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_contract_answers_count() {
        let answer = |content: &str, reason: &str| {
            parse(
                json!({"model":"qwen2.5:3b","done":true,"done_reason":reason,"message":{"role":"assistant","content":content}}),
                "qwen2.5:3b",
            )
        };
        let valid = r#"{"decision":"approve","reason":"inactive","risk":"low","requires_human_review":false}"#;
        assert!(answer(valid, "stop").is_ok());
        assert!(answer(valid, "length").is_err());
        assert!(answer(r#"{"safe":true}"#, "stop").is_err());
    }
}
