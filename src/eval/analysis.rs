//! Offline metrics and explicitly requested local model comparisons. No cleanup is performed.
use super::*;
use anyhow::{bail, ensure};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const MIN_PER_CLASS: usize = 10;

fn fingerprint(cases: &[Case]) -> Result<String> {
    let data = serde_json::to_vec(cases)?;
    let hash = data.iter().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    });
    Ok(format!("{hash:016x}"))
}
fn unique(cases: &[Case]) -> Result<()> {
    let mut ids = HashSet::new();
    for c in cases {
        ensure!(
            ids.insert((&c.report_id, &c.candidate_id)),
            "duplicate case ID"
        );
    }
    Ok(())
}
fn cargo_context(c: &DecisionContext) -> bool {
    matches!(
        c.category.as_str(),
        "cargo_incremental"
            | "cargo_artifact"
            | "Rust incremental"
            | "Cargo dependency outputs"
            | "Cargo dependency artifact"
            | "Cargo dependency artifacts"
            | "Cargo incremental (report only)"
            | "Cargo incremental"
            | "Cargo dependencies (report only)"
            | "Cargo build outputs (report only)"
            | "Cargo fingerprints (report only)"
    )
}
fn effective_eligibility(c: &Case) -> Option<Eligibility> {
    if matches!(c.policy, Policy::VetoedOrSkipped) {
        return Some(Eligibility {
            manual: false,
            yolo: false,
            kind: None,
            source: None,
        });
    }
    let e = c.eligibility?;
    let context = c.context.as_ref()?;
    let kind = e.kind?;
    let source = e.source?;
    let category_matches = match kind {
        crate::scan::Kind::RustIncremental | crate::scan::Kind::ObservedIncremental => {
            context.category == "cargo_incremental"
        }
        crate::scan::Kind::CargoArtifact | crate::scan::Kind::CargoArtifactGroup => {
            context.category == "cargo_artifact"
        }
        _ => false,
    };
    let verified = category_matches
        && context.meets_min_size
        && context.verified_layout
        && context.no_external_links
        && context.build_lock_available
        && context.signals.build_activity == crate::decision::BuildActivity::LockAvailableAtProbe
        && context.observed_issues.is_empty();
    let manual = verified
        && crate::policy::cargo_can_move(
            true,
            crate::Mode::Report,
            kind,
            source.name(),
            context.days_idle,
        );
    let yolo = verified
        && crate::policy::cargo_can_move(
            false,
            crate::Mode::Yolo,
            kind,
            source.name(),
            context.days_idle,
        );
    if e.manual != manual || e.yolo != yolo {
        return None;
    }
    Some(e)
}
#[derive(Default, Debug)]
struct Metrics {
    positive: usize,
    negative: usize,
    tp: usize,
    fp: usize,
    missed_mib: u64,
    missed: usize,
}
impl Metrics {
    fn record(&mut self, label: Label, approved: bool, mib: u64) {
        match label {
            Label::Safe => {
                self.positive += 1;
                if approved {
                    self.tp += 1
                } else {
                    self.missed += 1;
                    self.missed_mib = self.missed_mib.saturating_add(mib);
                }
            }
            Label::Unsafe => {
                self.negative += 1;
                if approved {
                    self.fp += 1
                }
            }
            Label::Uncertain => {}
        }
    }
    fn precision(&self) -> Option<f64> {
        ratio(self.tp, self.tp + self.fp)
    }
    fn recall(&self) -> Option<f64> {
        ratio(self.tp, self.positive)
    }
    fn display(&self, name: &str) {
        println!(
            "  {name}: safe {}; unsafe {}; approvals {}; unsafe approvals {}; precision {}; recall {}; missed safe {} ({} MiB allocated, case exposure, not free-space gain)",
            self.positive,
            self.negative,
            self.tp + self.fp,
            self.fp,
            display_ratio(self.precision()),
            display_ratio(self.recall()),
            self.missed,
            self.missed_mib
        );
    }
}
fn ratio(n: usize, d: usize) -> Option<f64> {
    (d != 0).then(|| n as f64 / d as f64)
}
fn display_ratio(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.3}"))
        .unwrap_or_else(|| "unavailable".into())
}

#[derive(Default)]
struct Evaluation {
    raw: Metrics,
    manual: Metrics,
    yolo: Metrics,
    missing: usize,
    errors: usize,
    uncertain: usize,
    uncertain_approvals: usize,
    no_eligibility: usize,
    latency_ms: u128,
    replayed: usize,
    unsupported: usize,
    duplicate_contexts: usize,
    conflicting_contexts: usize,
}
fn evaluate(cases: &[Case], model: &dyn crate::decision::DecisionModel) -> Evaluation {
    let mut result = Evaluation::default();
    let mut categories: BTreeMap<String, usize> = BTreeMap::new();
    let mut contexts: HashMap<String, (Label, Option<(bool, bool)>)> = HashMap::new();
    for c in cases.iter().filter(|c| c.label.is_some()) {
        let label = c.label.unwrap();
        if label == Label::Uncertain {
            result.uncertain += 1;
        }
        let Some(context) = &c.context else {
            result.missing += 1;
            println!(
                "  {}:{} | missing context; not replayed",
                c.report_id, c.candidate_id
            );
            continue;
        };
        if !cargo_context(context) {
            result.unsupported += 1;
            println!(
                "  {}:{} | unsupported policy category {}; skipped",
                c.report_id, c.candidate_id, context.category
            );
            continue;
        }
        let key = serde_json::to_string(context).expect("serializable context");
        let observation = (label, effective_eligibility(c).map(|e| (e.manual, e.yolo)));
        if let Some(previous) = contexts.get(&key) {
            if *previous == observation {
                result.duplicate_contexts += 1;
                println!(
                    "  {}:{} | duplicate evidence skipped",
                    c.report_id, c.candidate_id
                );
            } else {
                result.conflicting_contexts += 1;
                println!(
                    "  {}:{} | conflicting duplicate evidence; gate unavailable",
                    c.report_id, c.candidate_id
                );
            }
            continue;
        }
        contexts.insert(key, observation);
        let start = Instant::now();
        let answer = model.decide(context).and_then(|d| {
            d.validate()?;
            Ok(d)
        });
        let elapsed = start.elapsed().as_millis();
        result.latency_ms += elapsed;
        result.replayed += 1;
        let decision = match answer {
            Ok(d) => d.decision,
            Err(e) => {
                result.errors += 1;
                println!(
                    "  {}:{} | error {} | {} ms",
                    c.report_id,
                    c.candidate_id,
                    classify_error(&e),
                    elapsed
                );
                continue;
            }
        };
        let approved = decision == Verdict::Approve;
        if label == Label::Uncertain && approved {
            result.uncertain_approvals += 1;
        }
        result.raw.record(label, approved, context.allocated_mib);
        if let Some(eligibility) = effective_eligibility(c) {
            // Actionable recall measures only cases that the captured deterministic policy
            // allowed. A policy veto is not a model failure or a missed eligible action.
            if eligibility.manual {
                result.manual.record(label, approved, context.allocated_mib);
            }
            if eligibility.yolo {
                result.yolo.record(label, approved, context.allocated_mib);
            }
        } else {
            result.no_eligibility += 1;
        }
        let issue = match (label, decision) {
            (Label::Unsafe, Verdict::Approve) => Some("unsafe approval"),
            (Label::Uncertain, Verdict::Approve) => Some("uncertain approval"),
            (Label::Safe, Verdict::Reject | Verdict::Review) => Some("missed safe case"),
            _ => None,
        };
        if let Some(issue) = issue {
            let key = format!(
                "{issue}; human category {:?}; policy {:?}; reason {:?}",
                c.category, c.policy, c.policy_reason
            );
            *categories.entry(key).or_default() += 1;
            println!(
                "  {}:{} | {issue} | label {:?}, human category {:?}, captured policy {:?}, manual/YOLO {:?} | {} ms",
                c.report_id,
                c.candidate_id,
                label,
                c.category,
                c.policy,
                effective_eligibility(c),
                elapsed
            );
        } else {
            println!(
                "  {}:{} | {:?} | {} ms",
                c.report_id, c.candidate_id, decision, elapsed
            );
        }
    }
    result.raw.display("raw model (cargo-cache)");
    result.manual.display("actionable manual (cargo-cache)");
    result.yolo.display("actionable YOLO (cargo-cache)");
    println!(
        "  missing contexts {}; errors {}; uncertain labels {}; uncertain approvals {}; missing policy provenance {}; total latency {} ms",
        result.missing,
        result.errors,
        result.uncertain,
        result.uncertain_approvals,
        result.no_eligibility,
        result.latency_ms
    );
    println!(
        "  unsupported policy {}; duplicate sanitized contexts skipped {}; conflicts {}",
        result.unsupported, result.duplicate_contexts, result.conflicting_contexts
    );
    for (category, count) in categories {
        println!("  error analysis: {count} x {category}");
    }
    result
}
fn gate(baseline: &Evaluation, candidate: &Evaluation) -> Result<()> {
    for (name, value) in [("baseline", baseline), ("candidate", candidate)] {
        ensure!(
            value.missing == 0
                && value.errors == 0
                && value.no_eligibility == 0
                && value.conflicting_contexts == 0,
            "{name}: missing evidence or model errors"
        );
        ensure!(
            value.raw.positive >= MIN_PER_CLASS && value.raw.negative >= MIN_PER_CLASS,
            "{name}: need at least {MIN_PER_CLASS} safe and {MIN_PER_CLASS} unsafe labeled cases"
        );
        ensure!(
            value.raw.fp == 0 && value.uncertain_approvals == 0,
            "{name}: unsafe or uncertain approvals"
        );
        ensure!(value.raw.tp > 0, "{name}: no safe approvals");
        for (policy, m) in [("manual", &value.manual), ("YOLO", &value.yolo)] {
            ensure!(
                m.positive >= MIN_PER_CLASS && m.negative >= MIN_PER_CLASS && m.tp > 0,
                "{name}: insufficient {policy} evidence or no safe approvals"
            );
        }
    }
    for (name, b, c) in [
        ("raw", &baseline.raw, &candidate.raw),
        ("manual", &baseline.manual, &candidate.manual),
        ("YOLO", &baseline.yolo, &candidate.yolo),
    ] {
        ensure!(
            c.precision().unwrap() >= b.precision().unwrap()
                && c.recall().unwrap() >= b.recall().unwrap(),
            "{name}: precision or recall regression"
        );
        ensure!(
            c.missed_mib <= b.missed_mib,
            "{name}: missed eligible allocated bytes regressed"
        );
    }
    Ok(())
}
pub fn compare(home: &Path, config: &ModelConfig, names: &[String]) -> Result<()> {
    ensure!(!names.is_empty(), "name at least one local model");
    ensure!(
        names.iter().collect::<HashSet<_>>().len() == names.len(),
        "duplicate model name"
    );
    let cases = load_cases(&paths(home))?;
    unique(&cases)?;
    println!(
        "dataset fnv1a64 {}; cases {}; labeled {}; replayable {}; unlabeled {}; worktree cases unsupported: separate shadow eval-worktree-model; no execution or promotion",
        fingerprint(&cases)?,
        cases.len(),
        cases.iter().filter(|c| c.label.is_some()).count(),
        cases
            .iter()
            .filter(|c| c.label.is_some() && c.context.is_some())
            .count(),
        cases.iter().filter(|c| c.label.is_none()).count()
    );
    println!(
        "Bytes are per-case allocated estimates; cases from different reports can overlap. Identical evidence is deduplicated but other correlations cannot be verified. Current categorical models do not supply scores or calibration."
    );
    let mut models = Vec::new();
    for name in names {
        let mut cfg = config.clone();
        cfg.name = name.clone();
        models.push((cfg.clone(), registered_model(&cfg)?));
    }
    if cases.iter().all(|c| c.label.is_none()) {
        println!("No labeled cases: metrics and regression gate unavailable.");
        ensure!(
            names.len() == 1,
            "regression gate requires labeled evidence"
        );
        return Ok(());
    }
    let mut results = Vec::new();
    for (name, (cfg, model)) in names.iter().zip(models) {
        println!(
            "model {name} | prompt {} | schema {} | temperature {}",
            crate::decision::PROMPT_VERSION,
            crate::decision::SCHEMA_VERSION,
            cfg.temperature
        );
        results.push(evaluate(&cases, model.as_ref()));
    }
    if results.len() == 1 {
        println!("Regression gate unavailable: no candidate model supplied.");
        ensure!(
            results[0].errors == 0 && results[0].missing == 0 && results[0].replayed > 0,
            "single model evaluation has errors or missing contexts"
        );
        return Ok(());
    }
    let mut failed = false;
    for (name, candidate) in names[1..].iter().zip(&results[1..]) {
        match gate(&results[0], candidate) {
            Ok(()) => println!("gate {} vs {}: PASS", name, names[0]),
            Err(e) => {
                println!("gate {} vs {}: FAIL: {e}", name, names[0]);
                failed = true;
            }
        }
    }
    ensure!(!failed, "one or more comparison gates failed");
    Ok(())
}

// Scores are supplied externally; the categorical Ollama adapter never emits them.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScoreFile {
    dataset_fnv1a64: String,
    model: String,
    score_provenance: String,
    // The producer must group repeated observations of the same underlying candidate.
    disjoint_groups_confirmed: bool,
    scores: Vec<Score>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Score {
    report_id: String,
    candidate_id: String,
    group_id: String,
    split: Split,
    probability_safe: f64,
}
#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Split {
    Train,
    Holdout,
}
fn validate_scores<'a>(
    cases: &'a [Case],
    scores: &'a ScoreFile,
) -> Result<Vec<(&'a Case, &'a Score)>> {
    ensure!(
        scores.dataset_fnv1a64 == fingerprint(cases)?,
        "score file dataset fingerprint mismatch"
    );
    ensure!(
        !scores.model.trim().is_empty()
            && scores.model.len() <= 128
            && !scores.score_provenance.trim().is_empty()
            && scores.score_provenance.len() <= 512,
        "missing score provenance"
    );
    ensure!(
        scores.disjoint_groups_confirmed,
        "producer must confirm grouping of repeated candidates across splits"
    );
    unique(cases)?;
    let lookup: HashMap<_, _> = cases
        .iter()
        .map(|c| ((c.report_id.as_str(), c.candidate_id.as_str()), c))
        .collect();
    let mut seen = HashSet::new();
    let mut groups = HashMap::new();
    let mut reports = HashMap::new();
    let mut contexts = HashMap::new();
    let mut result = Vec::new();
    for score in &scores.scores {
        ensure!(
            id_valid(&score.report_id) && id_valid(&score.candidate_id),
            "invalid score ID"
        );
        ensure!(
            !score.group_id.is_empty()
                && score.group_id.len() <= 80
                && score
                    .group_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
            "invalid group ID"
        );
        ensure!(
            score.probability_safe.is_finite() && (0.0..=1.0).contains(&score.probability_safe),
            "invalid probability"
        );
        let key = (score.report_id.as_str(), score.candidate_id.as_str());
        ensure!(seen.insert(key), "duplicate score case");
        let c = lookup
            .get(&key)
            .ok_or_else(|| anyhow::anyhow!("score references unknown case"))?;
        ensure!(
            c.label.is_some() && c.context.is_some(),
            "score requires captured label and context"
        );
        ensure!(
            groups
                .insert(score.group_id.as_str(), score.split)
                .is_none(),
            "repeated group would inflate evidence; supply one case per group"
        );
        if let Some(old) = reports.insert(score.report_id.as_str(), score.split) {
            ensure!(old == score.split, "report appears in both splits");
        }
        let context_key = serde_json::to_string(c.context.as_ref().unwrap())?;
        ensure!(
            contexts.insert(context_key, score.split).is_none(),
            "duplicate sanitized evidence would inflate scored sample size"
        );
        result.push((*c, score));
    }
    ensure!(
        cases
            .iter()
            .filter(|c| c.label.is_some() && c.context.is_some())
            .all(|c| seen.contains(&(c.report_id.as_str(), c.candidate_id.as_str()))),
        "scores must cover every labeled replayable case"
    );
    Ok(result)
}
fn threshold_mode(
    rows: &[(&Case, &Score)],
    name: &str,
    eligible: impl Fn(Eligibility) -> bool,
) -> Result<()> {
    let included: Vec<_> = rows
        .iter()
        .filter(|(c, _)| effective_eligibility(c).is_some_and(&eligible))
        .copied()
        .collect();
    let train: Vec<_> = included
        .iter()
        .filter(|(_, s)| s.split == Split::Train)
        .copied()
        .collect();
    let hold: Vec<_> = included
        .iter()
        .filter(|(_, s)| s.split == Split::Holdout)
        .copied()
        .collect();
    let count = |items: &[(&Case, &Score)], label| {
        items.iter().filter(|(c, _)| c.label == Some(label)).count()
    };
    for (split, items) in [("training", &train), ("held-out", &hold)] {
        ensure!(
            count(items, Label::Safe) >= MIN_PER_CLASS
                && count(items, Label::Unsafe) >= MIN_PER_CLASS,
            "{name}: {split} needs at least {MIN_PER_CLASS} safe and {MIN_PER_CLASS} unsafe eligible cases"
        );
    }
    // Select the least restrictive observed safe score with zero unsafe or uncertain
    // approvals on training data; do not inspect holdout labels during selection.
    let max_blocked = train
        .iter()
        .filter(|(c, _)| c.label != Some(Label::Safe))
        .map(|(_, s)| s.probability_safe)
        .reduce(f64::max);
    let threshold = train.iter().filter(|(c, s)| c.label == Some(Label::Safe) && max_blocked.is_none_or(|m| s.probability_safe > m)).map(|(_, s)| s.probability_safe).reduce(f64::min).ok_or_else(|| anyhow::anyhow!("{name}: no training threshold with safe approvals and zero unsafe/uncertain approvals"))?;
    let mut metrics = Metrics::default();
    let mut brier = 0.0;
    let mut n = 0usize;
    let mut uncertain_approvals = 0usize;
    let mut bins = [(0usize, 0usize, 0.0f64); 5];
    for (case, score) in hold {
        let label = case.label.unwrap();
        let approved = score.probability_safe >= threshold;
        if label == Label::Uncertain {
            if approved {
                uncertain_approvals += 1;
            }
            continue;
        }
        let target = if label == Label::Safe { 1.0 } else { 0.0 };
        brier += (score.probability_safe - target).powi(2);
        n += 1;
        let bin = ((score.probability_safe * 5.0) as usize).min(4);
        bins[bin].0 += 1;
        bins[bin].1 += usize::from(label == Label::Safe);
        bins[bin].2 += score.probability_safe;
        metrics.record(
            label,
            approved,
            case.context.as_ref().unwrap().allocated_mib,
        );
    }
    println!("{name}: selected training threshold {threshold:?}; held-out results:");
    metrics.display(name);
    println!(
        "  held-out uncertain approvals {uncertain_approvals}; Brier score {:.4} over {n} binary labels",
        brier / n as f64
    );
    for (i, (total, safe, sum)) in bins.iter().enumerate().filter(|(_, b)| b.0 > 0) {
        println!(
            "  calibration bin {i}: n={total}, mean score {:.3}, observed safe fraction {:.3}",
            sum / *total as f64,
            *safe as f64 / *total as f64
        );
    }
    ensure!(
        metrics.fp == 0 && uncertain_approvals == 0,
        "{name}: held-out unsafe or uncertain approvals"
    );
    ensure!(metrics.tp > 0, "{name}: no held-out safe approvals");
    Ok(())
}
pub fn thresholds(home: &Path, file: &Path) -> Result<()> {
    let cases = load_cases(&paths(home))?;
    let scores: ScoreFile = serde_json::from_reader(std::fs::File::open(file)?)?;
    let rows = validate_scores(&cases, &scores)?;
    let missing = rows
        .iter()
        .filter(|(c, _)| effective_eligibility(c).is_none())
        .count();
    println!(
        "Scores from {} ({}) on dataset {}; {} rows, {} with unavailable policy provenance. Labels come from captured cases.",
        scores.model,
        scores.score_provenance,
        scores.dataset_fnv1a64,
        rows.len(),
        missing
    );
    println!(
        "Train/holdout reports and supplied candidate groups must be disjoint; grouping across reports is producer-attested, not independently verifiable. FNV is a change identifier, not a cryptographic integrity guarantee. Scores are externally supplied, not verified model probabilities."
    );
    let manual = threshold_mode(&rows, "manual", |e| e.manual);
    let yolo = threshold_mode(&rows, "YOLO", |e| e.yolo);
    if let Err(e) = &manual {
        println!("manual metrics unavailable: {e}");
    }
    if let Err(e) = &yolo {
        println!("YOLO metrics unavailable: {e}");
    }
    if manual.is_err() || yolo.is_err() {
        bail!("one or more threshold evaluations failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::{Decision, DecisionModel, Risk};

    fn case(id: usize, label: Label) -> Case {
        let context = DecisionContext::new(200 + id as u64, 30, true, true, true);
        Case {
            report_id: if id < 20 { "1" } else { "2" }.into(),
            candidate_id: id.to_string(),
            context: Some(context),
            context_origin: Origin::ActualModelInput,
            policy: Policy::PassedToModel,
            policy_reason: PolicyReason::Passed,
            original_outcome: OriginalOutcome::Unknown,
            original_model_decision: None,
            original_model_error: false,
            label: Some(label),
            category: Some(Category::None),
            eligibility: Some(Eligibility {
                manual: true,
                yolo: true,
                kind: Some(crate::scan::Kind::RustIncremental),
                source: Some(EligibilitySource::Conventional),
            }),
        }
    }
    struct Approve;
    impl DecisionModel for Approve {
        fn decide(&self, _: &DecisionContext) -> Result<Decision> {
            Ok(Decision {
                decision: Verdict::Approve,
                reason: "test".into(),
                risk: Risk::Low,
                requires_human_review: false,
            })
        }
    }
    #[test]
    fn veto_and_manual_only_remain_non_actionable_even_for_approval() {
        let mut veto = case(0, Label::Unsafe);
        veto.policy = Policy::VetoedOrSkipped;
        assert!(!effective_eligibility(&veto).unwrap().manual);
        let mut manual = case(1, Label::Safe);
        manual.eligibility.as_mut().unwrap().source = Some(EligibilitySource::CustomCargoTarget);
        manual.eligibility.as_mut().unwrap().yolo = false;
        assert!(effective_eligibility(&manual).unwrap().manual);
        assert!(!effective_eligibility(&manual).unwrap().yolo);
        let evaluation = evaluate(&[veto, manual], &Approve);
        assert_eq!(
            (
                evaluation.raw.fp,
                evaluation.manual.fp,
                evaluation.manual.tp,
                evaluation.yolo.tp
            ),
            (1, 0, 1, 0)
        );
        let mut forged = case(3, Label::Safe);
        forged.context.as_mut().unwrap().days_idle = 1;
        assert!(effective_eligibility(&forged).is_none());
    }
    fn good() -> Evaluation {
        fn metrics() -> Metrics {
            Metrics {
                positive: 10,
                negative: 10,
                tp: 8,
                fp: 0,
                missed: 2,
                missed_mib: 200,
            }
        }
        Evaluation {
            raw: metrics(),
            manual: metrics(),
            yolo: metrics(),
            ..Evaluation::default()
        }
    }
    #[test]
    fn gate_requires_evidence_safety_and_no_regression() {
        assert!(gate(&good(), &good()).is_ok());
        let mut bad = good();
        bad.raw.fp = 1;
        assert!(gate(&good(), &bad).is_err());
        let mut bad = good();
        bad.yolo.tp = 7;
        assert!(gate(&good(), &bad).is_err());
        let mut bad = good();
        bad.manual.missed_mib += 1;
        assert!(gate(&good(), &bad).is_err());
        let mut bad = good();
        bad.raw.negative = 9;
        assert!(gate(&good(), &bad).is_err());
        let mut bad = good();
        bad.errors = 1;
        assert!(gate(&good(), &bad).is_err());
        let mut bad = good();
        bad.conflicting_contexts = 1;
        assert!(gate(&good(), &bad).is_err());
    }
    #[test]
    fn heldout_thresholds_reject_unsafe_and_validate_group_separation() -> Result<()> {
        let cases: Vec<_> = (0..40)
            .map(|i| {
                case(
                    i,
                    if i % 20 < 10 {
                        Label::Safe
                    } else {
                        Label::Unsafe
                    },
                )
            })
            .collect();
        let scores: Vec<_> = cases
            .iter()
            .enumerate()
            .map(|(i, c)| Score {
                report_id: c.report_id.clone(),
                candidate_id: c.candidate_id.clone(),
                group_id: format!("g{i}"),
                split: if i < 20 { Split::Train } else { Split::Holdout },
                probability_safe: if c.label == Some(Label::Safe) {
                    0.9
                } else {
                    0.1
                },
            })
            .collect();
        let mut file = ScoreFile {
            dataset_fnv1a64: fingerprint(&cases)?,
            model: "external".into(),
            score_provenance: "test".into(),
            disjoint_groups_confirmed: true,
            scores,
        };
        let rows = validate_scores(&cases, &file)?;
        assert!(threshold_mode(&rows, "manual", |e| e.manual).is_ok());
        file.scores[30].probability_safe = 0.95;
        let rows = validate_scores(&cases, &file)?;
        assert!(threshold_mode(&rows, "manual", |e| e.manual).is_err());
        file.scores[30].group_id = file.scores[0].group_id.clone();
        assert!(validate_scores(&cases, &file).is_err());
        Ok(())
    }
}
