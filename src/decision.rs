//! Provider-independent, fail-closed model decision contract.
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

pub const PROMPT_VERSION: &str = "5";
pub const SCHEMA_VERSION: &str = "3";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionContext {
    pub category: String,
    pub allocated_mib: u64,
    pub days_idle: u64,
    pub meets_min_size: bool,
    #[serde(rename = "old_enough_for_automation", alias = "meets_min_age")]
    pub meets_min_age: bool,
    pub verified_layout: bool,
    pub no_external_links: bool,
    pub build_lock_available: bool,
    pub observed_issues: Vec<String>,
    #[serde(default)]
    pub signals: Signals,
}

// These are bounded observations, not claims about a project's safety or free space.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signals {
    pub project_manifest_days_idle: Option<u64>,
    pub build_activity: BuildActivity,
    pub reproducibility: Reproducibility,
    pub linked_worktree: WorktreeStatus,
    pub rebuild_cost: Unknown,
    pub entry_count: Option<u64>,
    pub recoverable_space: Unknown,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unknown {
    #[default]
    Unknown,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeStatus {
    #[default]
    Unknown,
    ConfirmedLinked,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildActivity {
    #[default]
    Unknown,
    LockAvailableAtProbe,
    LockUnavailable,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reproducibility {
    #[default]
    Unknown,
    RecognizedIncremental,
    RecognizedArtifact,
}

impl DecisionContext {
    pub fn normalize_issues(&mut self) {
        self.observed_issues = DecisionContext::new(
            self.allocated_mib,
            self.days_idle,
            self.verified_layout,
            self.no_external_links,
            self.build_lock_available,
        )
        .observed_issues;
        if self.signals.build_activity == BuildActivity::Unknown
            && !self.build_lock_available
            && let Some(issue) = self.observed_issues.last_mut()
        {
            *issue = "build lock not checked".into();
        }
        if self.category != "cargo_incremental"
            && self.category != "cargo_artifact"
            && self.observed_issues.is_empty()
        {
            self.observed_issues
                .push("category not eligible for automatic cleanup".into());
        }
    }
    pub fn new(
        allocated_mib: u64,
        days_idle: u64,
        verified_layout: bool,
        no_external_links: bool,
        build_lock_available: bool,
    ) -> Self {
        let mut observed_issues = Vec::new();
        if allocated_mib < 100 {
            observed_issues.push("below size threshold");
        }
        if days_idle < 7 {
            observed_issues.push("below age threshold");
        }
        if !verified_layout {
            observed_issues.push("unrecognized layout");
        }
        if !no_external_links {
            observed_issues.push("external hard links");
        }
        if !build_lock_available {
            observed_issues.push("active or unavailable build lock");
        }
        Self {
            category: "cargo_incremental".into(),
            allocated_mib,
            days_idle,
            meets_min_size: allocated_mib >= 100,
            meets_min_age: days_idle >= 7,
            verified_layout,
            no_external_links,
            build_lock_available,
            observed_issues: observed_issues.into_iter().map(str::to_owned).collect(),
            signals: Signals {
                build_activity: if build_lock_available {
                    BuildActivity::LockAvailableAtProbe
                } else {
                    BuildActivity::LockUnavailable
                },
                reproducibility: if verified_layout {
                    Reproducibility::RecognizedIncremental
                } else {
                    Reproducibility::Unknown
                },
                ..Signals::default()
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Approve,
    Reject,
    Review,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Low,
    Medium,
    High,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub decision: Verdict,
    pub reason: String,
    pub risk: Risk,
    pub requires_human_review: bool,
}
impl Decision {
    pub fn parse(s: &str) -> Result<Self> {
        let decision: Self = serde_json::from_str(s)?;
        decision.validate()?;
        Ok(decision)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.reason.trim().is_empty()
                && self.reason.len() <= 512
                && !self.reason.chars().any(char::is_control),
            "invalid reason"
        );
        match self.decision {
            Verdict::Approve => ensure!(
                self.risk == Risk::Low && !self.requires_human_review,
                "contradictory approval"
            ),
            Verdict::Review => ensure!(self.requires_human_review, "review requires human review"),
            Verdict::Reject => ensure!(!self.requires_human_review, "contradictory rejection"),
        }
        Ok(())
    }
}
pub fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{
        "decision":{"type":"string","enum":["approve","reject","review"]},
        "reason":{"type":"string","minLength":1,"maxLength":512},
        "risk":{"type":"string","enum":["low","medium","high"]},
        "requires_human_review":{"type":"boolean"}},
        "required":["decision","reason","risk","requires_human_review"]})
}
pub trait DecisionModel {
    fn decide(&self, context: &DecisionContext) -> Result<Decision>;
    fn review_worktree(&self, _evidence: &crate::worktree::Evidence) -> Result<Decision> {
        bail!("worktree model review unavailable")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelConfig {
    pub provider: String,
    pub name: String,
    pub temperature: f64,
    pub timeout_seconds: u64,
}
impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            provider: "ollama".into(),
            name: "qwen2.5:3b".into(),
            temperature: 0.0,
            timeout_seconds: 30,
        }
    }
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub model: ModelConfig,
    pub discovery: crate::scan::DiscoveryConfig,
}
impl Config {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join(".config/space-scout/config.toml");
        let config: Config = match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e.into()),
        };
        config.model.validate()?;
        Ok(config)
    }
}
impl ModelConfig {
    pub fn load(home: &Path) -> Result<Self> {
        Ok(Config::load(home)?.model)
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.temperature.is_finite() && (0.0..=2.0).contains(&self.temperature),
            "invalid temperature"
        );
        ensure!((1..=120).contains(&self.timeout_seconds), "invalid timeout");
        Ok(())
    }
}
pub fn registered_model(config: &ModelConfig) -> Result<Box<dyn DecisionModel>> {
    config.validate()?;
    match config.provider.as_str() {
        "ollama" => Ok(Box::new(crate::ollama::Ollama::new(config.clone())?)),
        _ => bail!("unsupported model provider"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contract_rejects_invalid_or_contradictory_answers() {
        assert!(Decision::parse(r#"{"decision":"approve","reason":"stale cache","risk":"low","requires_human_review":false}"#).is_ok());
        for s in [
            r#"{"decision":"approve","reason":"x","risk":"high","requires_human_review":false}"#,
            r#"{"decision":"approve","reason":"x","risk":"low","requires_human_review":true}"#,
            r#"{"decision":"review","reason":"x","risk":"low","requires_human_review":false}"#,
            r#"{"decision":"reject","reason":"x","risk":"low","requires_human_review":true}"#,
            r#"{"decision":"approve","reason":"","risk":"low","requires_human_review":false}"#,
            r#"{"decision":"approve","decision":"reject","reason":"x","risk":"low","requires_human_review":false}"#,
            r#"{"decision":"approve","reason":"x","risk":"low","requires_human_review":false,"extra":1}"#,
            "garbage",
        ] {
            assert!(Decision::parse(s).is_err(), "{s}");
        }
    }
    #[test]
    fn contexts_contain_only_computed_factual_evidence() {
        let safe = DecisionContext::new(100, 7, true, true, true);
        assert!(safe.observed_issues.is_empty());
        let unsafe_facts = DecisionContext::new(99, 6, false, false, false);
        assert_eq!(
            unsafe_facts.observed_issues,
            [
                "below size threshold",
                "below age threshold",
                "unrecognized layout",
                "external hard links",
                "active or unavailable build lock"
            ]
        );
        let json = serde_json::to_string(&unsafe_facts).unwrap();
        assert!(!json.contains("path"));
        assert!(!json.contains("content"));
    }
    #[test]
    fn configuration_rejects_remote_and_invalid_values() {
        let mut c = ModelConfig::default();
        assert!(c.validate().is_ok());
        for name in ["model:cloud", "example.com/model", "foo@bar", ""] {
            c.name = name.into();
            assert!(registered_model(&c).is_err());
        }
        c = ModelConfig::default();
        c.provider = "cloud".into();
        assert!(registered_model(&c).is_err());
        c = ModelConfig::default();
        c.timeout_seconds = 0;
        assert!(c.validate().is_err());
    }
}
