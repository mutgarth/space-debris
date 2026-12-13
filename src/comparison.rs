//! Audit only. Called with immutable observations after the real report is saved.
use crate::{
    DecisionLog,
    decision::{DecisionContext, Verdict},
    shadow,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::Path,
};

const FILE: &str = "shadow-comparisons.json";
const LIMIT: usize = 500;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    latest_report: String,
    rows: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    report_id: String,
    candidate_id: String,
    timestamp_unix: u64,
    provider: String,
    model: String,
    prompt_version: String,
    schema_version: String,
    policy_version: Option<String>,
    context: DecisionContext,
    primary: Option<Verdict>,
    shadow_model: String,
    threshold: f64,
    score: Option<f64>,
    // Preserve the exact threshold decision across JSON round trips.
    suggests: Option<bool>,
}

impl Row {
    fn compare(log: &DecisionLog) -> Option<Self> {
        if !log.model_ran
            || log
                .policy
                .as_ref()
                .is_some_and(|p| p.id != "cargo-cache" || !p.permissions.shadow)
        {
            return None;
        }
        let mut context = log.context.clone()?;
        if !matches!(
            context.category.as_str(),
            "cargo_incremental" | "cargo_artifact"
        ) {
            return None;
        }
        context.observed_issues.clear();
        let score = shadow::score(&context);
        Some(Self {
            report_id: log.report_id.clone(),
            candidate_id: log.candidate_id.clone(),
            timestamp_unix: log.timestamp_unix,
            provider: log.provider.clone(),
            model: log.model.clone(),
            prompt_version: log.prompt_version.clone(),
            schema_version: log.schema_version.clone(),
            policy_version: log.policy.as_ref().map(|p| p.version.clone()),
            context,
            primary: if log.model_error {
                None
            } else {
                log.model_decision
            },
            shadow_model: shadow::MODEL_ID.into(),
            threshold: shadow::THRESHOLD,
            score,
            suggests: score.map(|s| s >= shadow::THRESHOLD),
        })
    }
    fn disagreement(&self) -> Option<bool> {
        Some((self.primary? == Verdict::Approve) != self.suggests?)
    }
}

fn read(dir: &Path) -> Result<History> {
    let path = dir.join(FILE);
    match fs::symlink_metadata(&path) {
        Ok(meta) => ensure!(
            meta.is_file() && meta.len() <= 4 * 1024 * 1024,
            "invalid shadow history"
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(History::default()),
        Err(e) => return Err(e.into()),
    }
    Ok(serde_json::from_reader(File::open(path)?)?)
}

// Caller holds run.lock. Never append replayed observations.
pub fn record(dir: &Path, id: &str, logs: &[DecisionLog]) -> Result<()> {
    let mut history = read(dir)?;
    history.latest_report = id.into();
    history.rows.extend(logs.iter().filter_map(Row::compare));
    history
        .rows
        .drain(..history.rows.len().saturating_sub(LIMIT));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, &history)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dir.join(FILE))?;
    Ok(())
}

fn summary<'a>(label: &str, rows: impl Iterator<Item = &'a Row>) {
    let (mut pairs, mut disagreements, mut primary_missing, mut shadow_missing) = (0, 0, 0, 0);
    let mut approvals = 0;
    let mut suggestions = 0;
    for r in rows {
        primary_missing += usize::from(r.primary.is_none());
        shadow_missing += usize::from(r.suggests.is_none());
        if let Some(diff) = r.disagreement() {
            pairs += 1;
            approvals += usize::from(r.primary == Some(Verdict::Approve));
            suggestions += usize::from(r.suggests == Some(true));
            disagreements += usize::from(diff);
        }
    }
    println!(
        "{label} — {pairs} pairs, {approvals} primary approvals, {suggestions} shadow suggestions, {disagreements} disagreements, {primary_missing} primary unavailable, {shadow_missing} shadow unavailable"
    );
}

pub fn show(home: &Path, replay: bool) -> Result<()> {
    let dir = home.join("Library/Application Support/space-scout");
    let rows = if replay {
        let logs: Vec<DecisionLog> =
            serde_json::from_reader(File::open(dir.join("decisions.json"))?)?;
        logs.iter().filter_map(Row::compare).collect()
    } else {
        let history = read(&dir)?;
        if history.latest_report.is_empty() {
            println!("No live comparisons recorded yet.");
            return Ok(());
        }
        summary(
            "Latest scan (retained)",
            history
                .rows
                .iter()
                .filter(|r| r.report_id == history.latest_report),
        );
        history.rows
    };
    summary(
        if replay {
            "Replay only"
        } else {
            "Live history"
        },
        rows.iter(),
    );
    for r in rows.iter().filter(|r| r.disagreement() == Some(true)) {
        println!(
            "report {:?} candidate {:?} {} {} MiB idle {}d | {:?} {:?} | {:?} score {:.6} suggests {}",
            r.report_id,
            r.candidate_id,
            r.context.category,
            r.context.allocated_mib,
            r.context.days_idle,
            r.model,
            r.primary.unwrap(),
            r.shadow_model,
            r.score.unwrap_or_default(),
            r.suggests.unwrap()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn observation() -> DecisionLog {
        let mut context = DecisionContext::new(1, 0, true, true, true);
        context.signals.entry_count = Some(113);
        context.observed_issues.push("private text".into());
        serde_json::from_value(serde_json::json!({
            "context":context,"model_ran":true,"model_error":false,"model_decision":"review",
            "report_id":"42","candidate_id":"3","timestamp_unix":1,"provider":"test","model":"test",
            "prompt_version":"5","schema_version":"3","category":"Cargo","decision":"reject",
            "reason":"private text","action":"kept"
        }))
        .unwrap()
    }
    #[test]
    fn compares_only_paired_model_verdicts() {
        let mut log = observation();
        let diff = |l: &DecisionLog| Row::compare(l).unwrap().disagreement();
        assert_eq!(diff(&log), Some(true));
        log.model_decision = Some(Verdict::Reject);
        assert_eq!(diff(&log), Some(true));
        log.model_decision = Some(Verdict::Approve);
        assert_eq!(diff(&log), Some(false));
        log.context.as_mut().unwrap().verified_layout = false;
        log.context.as_mut().unwrap().no_external_links = false;
        assert_eq!(diff(&log), Some(true));
        log.model_error = true;
        assert_eq!(diff(&log), None);
        log.model_error = false;
        log.model_decision = None;
        assert_eq!(diff(&log), None);
        log.model_ran = false;
        assert!(Row::compare(&log).is_none());
        log.model_ran = true;
        log.shadow_context = log.context.take();
        assert!(Row::compare(&log).is_none());
        log.context = log.shadow_context.take();
        log.context.as_mut().unwrap().category = "git_worktree".into();
        assert!(Row::compare(&log).is_none());
    }
    #[test]
    fn private_rotating_history_preserves_corrupt_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let path = dir.join(FILE);
        let logs: Vec<_> = (0..=LIMIT)
            .map(|i| DecisionLog {
                timestamp_unix: i as u64,
                ..observation()
            })
            .collect();
        record(dir, "42", &logs)?;
        record(dir, "43", &[])?;
        let h = read(dir)?;
        assert_eq!(h.latest_report, "43");
        assert_eq!(h.rows.len(), LIMIT);
        assert_eq!(h.rows[0].timestamp_unix, 1);
        assert_eq!(h.rows[0].disagreement(), Some(true));
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        assert!(!fs::read_to_string(&path)?.contains("private text"));
        fs::write(&path, "broken")?;
        assert!(record(dir, "44", &logs).is_err());
        assert_eq!(fs::read_to_string(path)?, "broken");
        Ok(())
    }
    #[test]
    fn shadow_commands_never_accept_cleanup_options() {
        for cmd in ["shadow-report", "shadow-replay"] {
            assert!(crate::parse_args(&[cmd.into()]).is_ok());
            for option in ["--ollama", "yolo", "ask"] {
                assert!(crate::parse_args(&[cmd.into(), option.into()]).is_err());
            }
        }
    }
}
