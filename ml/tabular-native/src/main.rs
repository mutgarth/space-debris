//! Standalone CPU benchmark for trusted local research exports. Never moves files.
use serde::Deserialize;
use serde_json::json;
use std::{env, fs, hint::black_box, time::Instant};

type Input = [f64; 24];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Facts {
    allocated_mib: u64,
    days_idle: u64,
    entry_count: Option<u64>,
    manifest_days_idle: Option<u64>,
    verified_layout: bool,
    no_external_links: bool,
    kind: String,
    lock: String,
    rebuild: String,
    worktree: String,
}

impl Facts {
    fn features(self) -> Input {
        let mut x = [0.; 24];
        x[..8].copy_from_slice(&[
            self.allocated_mib as f64 / 1024.,
            self.days_idle as f64 / 365.,
            self.entry_count.unwrap_or(0) as f64 / 100.,
            f64::from(self.entry_count.is_none()),
            self.manifest_days_idle.unwrap_or(0) as f64 / 365.,
            f64::from(self.manifest_days_idle.is_none()),
            f64::from(self.verified_layout),
            f64::from(self.no_external_links),
        ]);
        let mut set = |offset: usize, val: &str, choices: &[&str]| {
            x[offset
                + choices
                    .iter()
                    .position(|s| *s == val)
                    .expect("unknown category")] = 1.;
        };
        set(
            8,
            &self.kind,
            &[
                "artifact_group",
                "incremental",
                "dependency_directory",
                "build_directory",
                "fingerprints",
                "other_tool",
            ],
        );
        set(
            14,
            &self.lock,
            &["lock_available_at_probe", "lock_unavailable", "unknown"],
        );
        set(
            17,
            &self.rebuild,
            &["recognized_incremental", "recognized_artifact", "unknown"],
        );
        set(20, &self.worktree, &["confirmed_linked", "unknown"]);
        x[22] = f64::from(self.allocated_mib == 0);
        x[23] = f64::from(self.entry_count == Some(0));
        x
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Node {
    Leaf {
        value: f64,
    },
    Branch {
        feature: usize,
        threshold: f64,
        left: usize,
        right: usize,
    },
}

fn predict(nodes: &[Node], x: &Input) -> f64 {
    let mut i = 0;
    for _ in 0..nodes.len() {
        match nodes[i] {
            Node::Leaf { value } => return value,
            Node::Branch {
                feature,
                threshold,
                left,
                right,
            } => {
                i = if f64::from(x[feature] as f32) <= threshold {
                    left
                } else {
                    right
                };
            }
        }
    }
    panic!("malformed tree")
}

#[derive(Deserialize)]
#[serde(tag = "model_type", rename_all = "snake_case")]
enum Model {
    Logistic {
        intercept: f64,
        coefficients: Input,
    },
    DecisionTree {
        nodes: Vec<Node>,
    },
    GradientBoosting {
        initial_raw_score: f64,
        learning_rate: f64,
        trees: Vec<Vec<Node>>,
    },
}

impl Model {
    fn score(&self, x: &Input) -> f64 {
        let z = match self {
            Self::Logistic {
                intercept,
                coefficients,
            } => intercept + coefficients.iter().zip(x).map(|(a, b)| a * b).sum::<f64>(),
            Self::DecisionTree { nodes } => return predict(nodes, x),
            Self::GradientBoosting {
                initial_raw_score,
                learning_rate,
                trees,
            } => trees.iter().fold(*initial_raw_score, |sum, t| {
                sum + learning_rate * predict(t, x)
            }),
        };
        if z >= 0. {
            1. / (1. + (-z).exp())
        } else {
            let e = z.exp();
            e / (1. + e)
        }
    }
}

fn main() {
    let args: Vec<_> = env::args().collect();
    let start = Instant::now();
    let model: Model = serde_json::from_slice(&fs::read(&args[1]).unwrap()).unwrap();
    let load_ns = start.elapsed().as_nanos();
    let inputs: Vec<Input> = fs::read_to_string(&args[2])
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Facts>(line).unwrap().features())
        .collect();
    assert!(!inputs.is_empty());
    let scores: Vec<_> = inputs.iter().map(|x| model.score(x)).collect();
    assert!(scores.iter().all(|p| (0.0..=1.0).contains(p)));
    let mut samples = Vec::new();
    for _ in 0..31 {
        let start = Instant::now();
        for _ in 0..16 {
            for x in &inputs {
                black_box(model.score(black_box(x)));
            }
        }
        samples.push(start.elapsed().as_secs_f64() * 1e9 / (16 * inputs.len()) as f64);
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "{}",
        json!({"scores":scores,"median_ns":samples[15],"p95_ns":samples[29],"load_ns":load_ns})
    );
}
