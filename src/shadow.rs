//! Research model inference only. This module performs no cleanup or I/O.
use crate::decision::{BuildActivity, DecisionContext, Reproducibility, WorktreeStatus};
use serde::{Deserialize, Deserializer, de::Error};
use serde_json::value::RawValue;
use std::sync::OnceLock;

pub const MODEL_ID: &str =
    "tabular-v1-gradient-boosting-52e405d878864787f72503e2a22f052438e7bee1746e344b2940b079bd571330";
pub const THRESHOLD: f64 = 0.5916053882146061;
const MODEL_JSON: &str = include_str!("../ml/runs/tabular-v1/fit/gradient_boosting.json");
// Pin the exact embedded export; this is an accidental-change check, not authentication.
const MODEL_FNV: u64 = 0x4d0edd1420b0aa65;
const FEATURES: [&str; 24] = [
    "allocated_mib",
    "days_idle",
    "entry_count",
    "entry_count_missing",
    "manifest_days_idle",
    "manifest_days_idle_missing",
    "verified_layout",
    "no_external_links",
    "kind=artifact_group",
    "kind=incremental",
    "kind=dependency_directory",
    "kind=build_directory",
    "kind=fingerprints",
    "kind=other_tool",
    "lock=lock_available_at_probe",
    "lock=lock_unavailable",
    "lock=unknown",
    "rebuild=recognized_incremental",
    "rebuild=recognized_artifact",
    "rebuild=unknown",
    "worktree=confirmed_linked",
    "worktree=unknown",
    "allocated_mib_zero",
    "entry_count_zero",
];

// Parsing from the original JSON token uses Rust's correctly rounded parser without
// enabling serde_json's float_roundtrip behavior for the rest of the application.
#[derive(Clone, Copy, Debug)]
struct ExactFloat(f64);
impl<'de> Deserialize<'de> for ExactFloat {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(deserializer)?;
        let value = raw.get().parse::<f64>().map_err(D::Error::custom)?;
        if !value.is_finite() {
            return Err(D::Error::custom("non-finite number"));
        }
        Ok(Self(value))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    #[serde(default, deserialize_with = "present")]
    value: Option<ExactFloat>,
    #[serde(default, deserialize_with = "present")]
    feature: Option<usize>,
    #[serde(default, deserialize_with = "present")]
    threshold: Option<ExactFloat>,
    #[serde(default, deserialize_with = "present")]
    left: Option<usize>,
    #[serde(default, deserialize_with = "present")]
    right: Option<usize>,
}
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    schema_version: u32,
    model_type: String,
    feature_names: Vec<String>,
    threshold: ExactFloat,
    initial_raw_score: ExactFloat,
    learning_rate: ExactFloat,
    trees: Vec<Vec<Node>>,
}
impl Model {
    fn parse(json: &str) -> Option<Self> {
        let model: Self = serde_json::from_str(json).ok()?;
        if model.schema_version != 1
            || model.model_type != "gradient_boosting"
            || model.feature_names.iter().map(String::as_str).ne(FEATURES)
            || model.threshold.0 != THRESHOLD
            || model.learning_rate.0 != 0.1
            || model.trees.len() != 100
        {
            return None;
        }
        for tree in &model.trees {
            if tree.is_empty() {
                return None;
            }
            // Reject cycles, duplicate parents and unreachable nodes as well as bad indices.
            let mut visited = vec![false; tree.len()];
            let mut pending = vec![0];
            while let Some(i) = pending.pop() {
                let node = tree.get(i)?;
                if visited[i] {
                    return None;
                }
                visited[i] = true;
                match (
                    node.value,
                    node.feature,
                    node.threshold,
                    node.left,
                    node.right,
                ) {
                    (Some(_), None, None, None, None) => {}
                    (None, Some(feature), Some(_), Some(left), Some(right))
                        if feature < FEATURES.len() && left < tree.len() && right < tree.len() =>
                    {
                        pending.push(left);
                        pending.push(right);
                    }
                    _ => return None,
                }
            }
            if visited.iter().any(|seen| !seen) {
                return None;
            }
        }
        Some(model)
    }
    fn score(&self, x: &[f64; 24]) -> Option<f64> {
        let mut raw = self.initial_raw_score.0;
        for tree in &self.trees {
            let mut i = 0;
            let mut leaf = None;
            for _ in 0..tree.len() {
                let n = tree.get(i)?;
                if let Some(v) = n.value {
                    leaf = Some(v.0);
                    break;
                }
                let feature = n.feature?;
                i = if f64::from(*x.get(feature)? as f32) <= n.threshold?.0 {
                    n.left?
                } else {
                    n.right?
                };
            }
            raw += self.learning_rate.0 * leaf?;
            if !raw.is_finite() {
                return None;
            }
        }
        let score = if raw >= 0.0 {
            1.0 / (1.0 + (-raw).exp())
        } else {
            let e = raw.exp();
            e / (1.0 + e)
        };
        score.is_finite().then_some(score)
    }
}

fn pinned_model() -> Option<&'static Model> {
    static MODEL: OnceLock<Option<Model>> = OnceLock::new();
    MODEL
        .get_or_init(|| {
            let hash = MODEL_JSON.bytes().fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
            if hash != MODEL_FNV {
                return None;
            }
            Model::parse(MODEL_JSON)
        })
        .as_ref()
}

fn features(c: &DecisionContext) -> Option<[f64; 24]> {
    let mut x = [0.0; 24];
    x[0] = c.allocated_mib as f64 / 1024.0;
    x[1] = c.days_idle as f64 / 365.0;
    x[2] = c.signals.entry_count.unwrap_or(0) as f64 / 100.0;
    x[3] = f64::from(c.signals.entry_count.is_none());
    x[4] = c.signals.project_manifest_days_idle.unwrap_or(0) as f64 / 365.0;
    x[5] = f64::from(c.signals.project_manifest_days_idle.is_none());
    x[6] = f64::from(c.verified_layout);
    x[7] = f64::from(c.no_external_links);
    x[match c.category.as_str() {
        "cargo_artifact" => 8,
        "cargo_incremental" => 9,
        _ => return None,
    }] = 1.0;
    x[match c.signals.build_activity {
        BuildActivity::LockAvailableAtProbe => 14,
        BuildActivity::LockUnavailable => 15,
        BuildActivity::Unknown => 16,
    }] = 1.0;
    x[match c.signals.reproducibility {
        Reproducibility::RecognizedIncremental => 17,
        Reproducibility::RecognizedArtifact => 18,
        Reproducibility::Unknown => 19,
    }] = 1.0;
    x[match c.signals.linked_worktree {
        WorktreeStatus::ConfirmedLinked => 20,
        WorktreeStatus::Unknown => 21,
    }] = 1.0;
    x[22] = f64::from(c.allocated_mib == 0);
    x[23] = f64::from(c.signals.entry_count == Some(0));
    Some(x)
}

pub fn score(context: &DecisionContext) -> Option<f64> {
    pinned_model()?.score(&features(context)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_python_exported_scores() {
        // Independently calculated with the Python export and float32 tree inputs.
        let mut c = DecisionContext::new(1, 0, true, true, true);
        c.signals.entry_count = Some(113);
        assert!((score(&c).unwrap() - 0.8010901341931511).abs() < 1e-14);
        c.category = "cargo_artifact".into();
        c.days_idle = 37;
        c.signals.entry_count = Some(160);
        c.signals.project_manifest_days_idle = Some(20);
        c.signals.reproducibility = Reproducibility::RecognizedArtifact;
        assert!((score(&c).unwrap() - 0.7175300987493376).abs() < 1e-14);
        c.category = "cargo_incremental".into();
        c.allocated_mib = 0;
        c.days_idle = 74;
        c.verified_layout = false;
        c.no_external_links = false;
        c.signals.entry_count = Some(0);
        c.signals.project_manifest_days_idle = Some(21);
        c.signals.build_activity = BuildActivity::Unknown;
        c.signals.reproducibility = Reproducibility::Unknown;
        c.signals.linked_worktree = WorktreeStatus::ConfirmedLinked;
        assert!((score(&c).unwrap() - 3.4795714245094037e-06).abs() < 1e-17);
        c.allocated_mib = 511;
        c.days_idle = 2;
        c.verified_layout = true;
        c.no_external_links = true;
        c.signals.entry_count = None;
        c.signals.project_manifest_days_idle = None;
        c.signals.build_activity = BuildActivity::LockUnavailable;
        c.signals.reproducibility = Reproducibility::RecognizedIncremental;
        c.signals.linked_worktree = WorktreeStatus::Unknown;
        assert!((score(&c).unwrap() - 0.0003052347951582495).abs() < 1e-16);
        c.category = "other".into();
        assert!(score(&c).is_none());
    }

    #[test]
    fn rejects_invalid_models_and_exact_cutoff_is_preserved() {
        assert_eq!(
            Model::parse(MODEL_JSON).unwrap().threshold.0.to_bits(),
            THRESHOLD.to_bits()
        );
        let baseline: serde_json::Value = serde_json::from_str(MODEL_JSON).unwrap();
        assert!(Model::parse(&baseline.to_string()).is_some());
        for mutate in 0..11 {
            let mut m: serde_json::Value = serde_json::from_str(MODEL_JSON).unwrap();
            match mutate {
                0 => m["schema_version"] = json!(2),
                1 => m["model_type"] = json!("other"),
                2 => m["feature_names"][0] = json!("wrong"),
                3 => m["threshold"] = json!(0.0),
                4 => m["trees"][0][0]["feature"] = json!(24),
                5 => m["trees"][0][0]["left"] = json!(999),
                6 => m["trees"][0][0]["left"] = json!(0),
                7 => m["trees"][0][0]["value"] = json!(1.0),
                8 => m["trees"][0] = json!([]),
                9 => m["unknown"] = json!(1),
                _ => m["trees"][0][0]["value"] = json!(null),
            }
            assert!(Model::parse(&m.to_string()).is_none(), "mutation {mutate}");
        }
        assert!(serde_json::from_str::<ExactFloat>("1e999").is_err());
        assert!(Model::parse("garbage").is_none());
    }
}
