mod comparison;
mod decision;
mod eval;
mod ollama;
mod policy;
mod scan;
mod service;
mod shadow;
mod worktree;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Report,
    Ask,
    Yolo,
}
impl Mode {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "report" => Ok(Self::Report),
            "ask" => Ok(Self::Ask),
            "yolo" => Ok(Self::Yolo),
            _ => bail!("invalid mode {value:?}; use report, ask or yolo"),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Report => "report",
            Self::Ask => "ask",
            Self::Yolo => "yolo",
        }
    }
}

#[derive(Debug, PartialEq)]
enum Cli {
    Start(u32, Mode, bool),
    Stop,
    Scan(Mode, bool),
    Run(Mode, bool),
    Clean(String, Option<usize>),
    Report,
    ShadowReport,
    ShadowReplay,
    EvalModel,
    EvalWorktreeModel,
    EvalReview,
    EvalCapture(String, Option<String>),
    EvalLabel(String, String, String, String),
    EvalReplay,
    EvalCompare(Vec<String>),
    EvalThresholds(String),
    Help,
}
fn parse_args(args: &[String]) -> Result<Cli> {
    let Some(command) = args.first().map(String::as_str) else {
        bail!("usage: space-debris start [minutes] [report|ask|yolo] | stop | scan [mode] | report")
    };
    let mut rest = args[1..].to_vec();
    let ollama = if let Some(i) = rest.iter().position(|v| v == "--ollama") {
        rest.remove(i);
        true
    } else {
        false
    };
    match command {
        "--help" | "-h" | "help" => {
            ensure!(rest.is_empty() && !ollama, "unexpected arguments");
            Ok(Cli::Help)
        }
        "start" => {
            let minutes = if rest.first().is_some_and(|v| v.parse::<u32>().is_ok()) {
                rest.remove(0).parse::<u32>()?
            } else {
                30
            };
            ensure!(
                (1..=10080).contains(&minutes),
                "minutes must be between 1 and 10080"
            );
            let mode = if rest.is_empty() {
                Mode::Report
            } else {
                Mode::parse(&rest.remove(0))?
            };
            ensure!(rest.is_empty(), "unexpected arguments");
            Ok(Cli::Start(minutes, mode, ollama))
        }
        "scan" | "run" => {
            let mode = if rest.is_empty() {
                Mode::Report
            } else {
                Mode::parse(&rest.remove(0))?
            };
            ensure!(rest.is_empty(), "unexpected arguments");
            Ok(if command == "scan" {
                Cli::Scan(mode, ollama)
            } else {
                Cli::Run(mode, ollama)
            })
        }
        "clean" => {
            ensure!(
                rest.len() == 2 && !ollama,
                "expected a report ID and row number or all"
            );
            Ok(Cli::Clean(
                rest[0].clone(),
                if rest[1] == "all" {
                    None
                } else {
                    Some(rest[1].parse()?)
                },
            ))
        }
        "eval-review" | "eval-replay" => {
            ensure!(rest.is_empty() && !ollama, "unexpected arguments");
            Ok(if command == "eval-review" {
                Cli::EvalReview
            } else {
                Cli::EvalReplay
            })
        }
        "eval-compare" => {
            ensure!(
                !rest.is_empty() && !ollama && !rest.iter().any(|s| s.starts_with("--")),
                "expected one or more explicit local model names"
            );
            Ok(Cli::EvalCompare(rest))
        }
        "eval-thresholds" => {
            ensure!(
                rest.len() == 1 && !ollama,
                "expected a saved score JSON file"
            );
            Ok(Cli::EvalThresholds(rest.remove(0)))
        }
        "eval-capture" => {
            ensure!(
                (1..=2).contains(&rest.len()) && !ollama,
                "expected report ID and optional candidate ID"
            );
            Ok(Cli::EvalCapture(rest[0].clone(), rest.get(1).cloned()))
        }
        "eval-label" => {
            ensure!(
                rest.len() == 4 && !ollama,
                "expected report ID, candidate ID, label and category"
            );
            Ok(Cli::EvalLabel(
                rest[0].clone(),
                rest[1].clone(),
                rest[2].clone(),
                rest[3].clone(),
            ))
        }
        "eval-worktree-model" => {
            ensure!(rest.is_empty() && !ollama, "unexpected arguments");
            Ok(Cli::EvalWorktreeModel)
        }
        "eval-model" => {
            ensure!(rest.is_empty() && !ollama, "unexpected arguments");
            Ok(Cli::EvalModel)
        }
        "shadow-report" | "shadow-replay" => {
            ensure!(rest.is_empty() && !ollama, "unexpected arguments");
            Ok(if command == "shadow-report" {
                Cli::ShadowReport
            } else {
                Cli::ShadowReplay
            })
        }
        "stop" | "report" => {
            ensure!(rest.is_empty() && !ollama, "unexpected arguments");
            Ok(if command == "stop" {
                Cli::Stop
            } else {
                Cli::Report
            })
        }
        _ => bail!("unknown command {command:?}"),
    }
}

fn private_dir(home: &Path) -> Result<PathBuf> {
    let dir = home.join("Library/Application Support/space-scout");
    fs::create_dir_all(&dir)?;
    ensure!(
        dir.symlink_metadata()?.is_dir() && dir.canonicalize()? == dir,
        "report directory must not contain links"
    );
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

// A spawned process can temporarily inherit the open file description before
// close-on-exec takes effect. Unlock explicitly at the end of the guard's scope
// so such an inherited descriptor cannot extend our critical section.
struct LockGuard(File);
impl std::ops::Deref for LockGuard {
    type Target = File;
    fn deref(&self) -> &File {
        &self.0
    }
}
impl Drop for LockGuard {
    fn drop(&mut self) {
        // SAFETY: the guard owns a live file descriptor until after this call.
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}
fn lock(path: &Path, create: bool) -> Result<LockGuard> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    // SAFETY: flock operates on the valid open file descriptor and does not retain it.
    ensure!(
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
        "already running or build is active"
    );
    Ok(LockGuard(file))
}

#[derive(Serialize, Deserialize)]
struct Item {
    #[serde(default)]
    policy: Option<policy::Metadata>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    candidate_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snapshot: Option<scan::Cache>,
    path: PathBuf,
    kind: scan::Kind,
    bytes: Option<u64>,
    days_idle: Option<u64>,
    decision: String,
    reason: String,
    action: String,
}
#[derive(Serialize, Deserialize)]
struct Report {
    #[serde(default)]
    id: String,
    timestamp_unix: u64,
    mode: Mode,
    skipped_directories: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decision_schema: Option<String>,
    items: Vec<Item>,
    #[serde(default)]
    worktree_reviews: Vec<worktree::Review>,
}
fn save(dir: &Path, report: &Report) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut f, report)?;
    f.write_all(b"\n")?;
    f.as_file().sync_all()?;
    f.persist(dir.join("latest.json"))?;
    Ok(())
}
#[derive(Serialize, Deserialize)]
struct DecisionLog {
    #[serde(default)]
    policy: Option<policy::Metadata>,
    #[serde(default)]
    report_id: String,
    #[serde(default)]
    candidate_id: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    deterministic: String,
    #[serde(default)]
    model_skip_reason: Option<String>,
    #[serde(default)]
    verified_layout: Option<bool>,
    #[serde(default)]
    shared_files: Option<bool>,
    #[serde(default)]
    lock_evidence: String,
    #[serde(default)]
    confirmation: String,
    #[serde(default)]
    execution_mode: String,
    #[serde(default)]
    selection: String,
    #[serde(default)]
    final_check: String,
    #[serde(default)]
    context: Option<decision::DecisionContext>,
    #[serde(default)]
    shadow_context: Option<decision::DecisionContext>,
    timestamp_unix: u64,
    provider: String,
    model: String,
    prompt_version: String,
    schema_version: String,
    model_ran: bool,
    model_error: bool,
    model_decision: Option<decision::Verdict>,
    model_risk: Option<decision::Risk>,
    model_reason: Option<String>,
    category: String,
    allocated_mib: Option<u64>,
    days_idle: Option<u64>,
    decision: String,
    reason: String,
    action: String,
}
fn save_logs(dir: &Path, entries: Vec<DecisionLog>) -> Result<()> {
    const LIMIT: usize = 500;
    let path = dir.join("decisions.json");
    let mut logs: Vec<DecisionLog> = match File::open(&path) {
        Ok(f) => serde_json::from_reader(f)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    logs.extend(entries);
    if logs.len() > LIMIT {
        logs.drain(..logs.len() - LIMIT);
    }
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut f, &logs)?;
    f.write_all(b"\n")?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}
fn show(report: &Report) {
    println!(
        "Space Debris {} | {} | {} candidate(s) | {} discovery gap(s)",
        report.timestamp_unix,
        report.mode.name(),
        report.items.len(),
        report.skipped_directories
    );
    let approved: u64 = report
        .items
        .iter()
        .filter(|i| i.decision == "approve" && i.snapshot.is_some())
        .filter_map(|i| i.bytes)
        .sum();
    let measured: u64 = report.items.iter().filter_map(|i| i.bytes).sum();
    println!(
        "Cache size measured: {:.2} GiB | Approved for Trash: {} MiB",
        measured as f64 / (1024 * scan::MIB) as f64,
        approved / scan::MIB
    );
    for review in &report.worktree_reviews {
        println!(
            "Worktree shadow | {} | {} | {}",
            review.path.to_string_lossy().escape_debug(),
            review.decision.escape_debug(),
            review.reason.escape_debug()
        );
    }
    for item in &report.items {
        println!(
            "{} | {} | {} MiB | {} days | {} | {} | {}",
            item.path.to_string_lossy().escape_debug(),
            item.kind.name(),
            item.bytes
                .map(|b| (b / scan::MIB).to_string())
                .unwrap_or_else(|| "unknown".into()),
            item.days_idle
                .map(|d| d.to_string())
                .unwrap_or_else(|| "unknown".into()),
            item.decision.escape_debug(),
            item.action.escape_debug(),
            item.reason.escape_debug()
        );
    }
}

trait Actions {
    fn confirm(&self, cache: &scan::Cache) -> Result<bool>;
    fn trash(&self, cache: &scan::Cache) -> Result<()>;
}
struct SystemActions;
impl Actions for SystemActions {
    fn confirm(&self, cache: &scan::Cache) -> Result<bool> {
        let message = format!(
            "Move this inactive {} cache to Trash?\n{}\n{} MiB",
            cache.kind.name(),
            cache.path.display(),
            cache.bytes / scan::MIB
        );
        let out = Command::new("/usr/bin/osascript").args(["-e", "on run argv\nset answer to display dialog (item 1 of argv) buttons {\"Keep\", \"Move to Trash\"} default button \"Keep\" cancel button \"Keep\" giving up after 30\nif gave up of answer then return \"no\"\nreturn button returned of answer\nend run", &message]).output()?;
        Ok(out.status.success() && out.stdout == b"Move to Trash\n")
    }
    fn trash(&self, cache: &scan::Cache) -> Result<()> {
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        let path = cache.path.to_str().context("non-UTF-8 cache path")?;
        let url = NSURL::fileURLWithPath_isDirectory(
            &NSString::from_str(path),
            cache.kind != scan::Kind::CargoArtifact,
        );
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|e| anyhow::anyhow!("Trash failed: {e}"))
    }
}

struct ObservedActions<'a, A> {
    inner: &'a A,
    confirmation: std::cell::Cell<&'static str>,
}
impl<A: Actions> Actions for ObservedActions<'_, A> {
    fn confirm(&self, cache: &scan::Cache) -> Result<bool> {
        let result = self.inner.confirm(cache);
        self.confirmation.set(match &result {
            Ok(true) => "accepted",
            Ok(false) => "declined or timed out",
            Err(_) => "unavailable",
        });
        result
    }
    fn trash(&self, cache: &scan::Cache) -> Result<()> {
        self.inner.trash(cache)
    }
}

struct ObservedModel<'a> {
    inner: &'a dyn decision::DecisionModel,
    result: std::cell::RefCell<Option<Option<decision::Decision>>>,
    context: std::cell::RefCell<Option<decision::DecisionContext>>,
}
impl decision::DecisionModel for ObservedModel<'_> {
    fn decide(&self, context: &decision::DecisionContext) -> Result<decision::Decision> {
        *self.context.borrow_mut() = Some(context.clone());
        let answer = self.inner.decide(context).and_then(|d| {
            d.validate()?;
            Ok(d)
        });
        *self.result.borrow_mut() = Some(answer.as_ref().ok().cloned());
        answer
    }
}
fn enrich_context(
    context: &mut decision::DecisionContext,
    cache: &scan::Cache,
    now: i64,
    source: &str,
) {
    context.signals.entry_count = Some(cache.entries);
    if source == "linked worktree" {
        context.signals.linked_worktree = decision::WorktreeStatus::ConfirmedLinked;
    }
    if let Some(markers) = &cache.cargo {
        use std::os::unix::fs::MetadataExt;
        let times: Vec<_> = ["Cargo.toml", "Cargo.lock"]
            .iter()
            .filter_map(|name| {
                let metadata = markers.project.join(name).symlink_metadata().ok()?;
                metadata.is_file().then_some(metadata.mtime())
            })
            .collect();
        if let Some(newest) = times.into_iter().max() {
            context.signals.project_manifest_days_idle =
                Some((now.saturating_sub(newest).max(0) / scan::DAY) as u64);
        }
    }
}
#[cfg(test)]
fn execute_candidate<A: Actions>(
    cache: &scan::Cache,
    now: i64,
    mode: Mode,
    actions: &A,
    model: &dyn decision::DecisionModel,
) -> (String, String, String, bool) {
    execute_candidate_traced(
        cache,
        now,
        mode,
        actions,
        model,
        &std::cell::Cell::new("not attempted"),
        (false, "conventional"),
    )
}
fn execute_candidate_traced<A: Actions>(
    cache: &scan::Cache,
    now: i64,
    mode: Mode,
    actions: &A,
    model: &dyn decision::DecisionModel,
    final_check: &std::cell::Cell<&'static str>,
    execution: (bool, &str),
) -> (String, String, String, bool) {
    let (manual, source) = execution;
    let approved = match cache.decide(now) {
        Ok(reason) => reason,
        Err(e) => return ("reject".into(), e.to_string(), "kept".into(), false),
    };
    // Scheduled moves retain the earlier stale conventional incremental boundary.
    let manual_only = policy::cargo_manual_only(mode, manual, cache.kind, source, cache.days(now));
    if !matches!(
        cache.kind,
        scan::Kind::RustIncremental
            | scan::Kind::ObservedIncremental
            | scan::Kind::CargoArtifact
            | scan::Kind::CargoArtifactGroup
    ) {
        return (
            "review".into(),
            "manual review: cannot reliably rule out an active build".into(),
            "kept".into(),
            false,
        );
    }
    let Some(parent) = (if cache.kind == scan::Kind::CargoArtifact {
        cache.path.parent().and_then(Path::parent)
    } else {
        cache.path.parent()
    }) else {
        return (
            "reject".into(),
            "missing Cargo profile".into(),
            "kept".into(),
            false,
        );
    };
    match lock(&parent.join(".cargo-lock"), false) {
        Ok(probe) => {
            use std::os::unix::fs::MetadataExt;
            let same_lock = matches!((probe.metadata(), parent.join(".cargo-lock").symlink_metadata()), (Ok(a), Ok(b)) if b.is_file() && a.dev() == b.dev() && a.ino() == b.ino());
            if !same_lock
                || !scan::remeasure(cache)
                    .is_ok_and(|current| current == *cache && current.decide(now).is_ok())
            {
                return (
                    "reject".into(),
                    "cache changed before model review".into(),
                    "kept".into(),
                    false,
                );
            }
            drop(probe);
        }
        Err(e) => {
            return (
                "reject".into(),
                format!("build lock unavailable: {e}"),
                "kept".into(),
                false,
            );
        }
    }
    let mut context =
        decision::DecisionContext::new(cache.bytes / scan::MIB, cache.days(now), true, true, true);
    context
        .observed_issues
        .retain(|issue| issue != "below age threshold");
    if matches!(
        cache.kind,
        scan::Kind::CargoArtifact | scan::Kind::CargoArtifactGroup
    ) {
        context.category = "cargo_artifact".into();
        context.signals.reproducibility = decision::Reproducibility::RecognizedArtifact;
    }
    enrich_context(&mut context, cache, now, source);
    if let Err(reason) = policy::cargo_evidence(&context) {
        return (
            "reject".into(),
            format!("Cargo evidence blocked: {reason}"),
            "kept".into(),
            false,
        );
    }
    let model_reason = match model.decide(&context).and_then(|d| {
        d.validate()?;
        Ok(d)
    }) {
        Ok(answer) if answer.decision == decision::Verdict::Approve => answer.reason,
        Ok(answer) => {
            return (
                match answer.decision {
                    decision::Verdict::Review => "review",
                    _ => "reject",
                }
                .into(),
                answer.reason,
                "kept".into(),
                true,
            );
        }
        Err(_) => {
            return (
                "reject".into(),
                "model unavailable or invalid".into(),
                "kept".into(),
                true,
            );
        }
    };
    if (mode == Mode::Report && !manual) || manual_only {
        return (
            "approve".into(),
            format!(
                "{approved}; model: {model_reason}{}",
                if manual_only {
                    "; manual cleanup only"
                } else {
                    ""
                }
            ),
            "reported".into(),
            true,
        );
    }
    if !policy::cargo_can_move(manual, mode, cache.kind, source, cache.days(now)) {
        return (
            "reject".into(),
            "policy does not permit execution".into(),
            "kept".into(),
            true,
        );
    }
    if mode == Mode::Ask {
        match actions.confirm(cache) {
            Ok(true) => {}
            Ok(false) => {
                return (
                    "approve".into(),
                    "user declined or confirmation timed out".into(),
                    "kept".into(),
                    true,
                );
            }
            Err(e) => {
                return (
                    "approve".into(),
                    format!("confirmation unavailable: {e}"),
                    "kept".into(),
                    true,
                );
            }
        }
    }
    let _build_lock = match lock(&parent.join(".cargo-lock"), false) {
        Ok(l) => l,
        Err(e) => {
            final_check.set("lock unavailable");
            return (
                "reject".into(),
                format!("build lock unavailable: {e}"),
                "kept".into(),
                true,
            );
        }
    };
    use std::os::unix::fs::MetadataExt;
    let lock_metadata = _build_lock.metadata();
    let lock_path_metadata = parent.join(".cargo-lock").symlink_metadata();
    if !matches!((lock_metadata, lock_path_metadata), (Ok(a), Ok(b)) if b.is_file() && a.dev() == b.dev() && a.ino() == b.ino())
    {
        final_check.set("lock replaced");
        return (
            "reject".into(),
            "build lock changed".into(),
            "kept".into(),
            true,
        );
    }
    let members = if cache.kind == scan::Kind::CargoArtifactGroup {
        cache
            .cargo
            .clone()
            .and_then(|markers| scan::measure_group(&cache.path, markers).ok())
            .filter(|(current, _)| current == cache && current.decide(now).is_ok())
            .map(|(_, members)| members)
    } else {
        scan::remeasure(cache)
            .ok()
            .filter(|current| current == cache && current.decide(now).is_ok())
            .map(|_| Vec::new())
    };
    let Some(members) = members else {
        final_check.set("cache changed");
        return (
            "reject".into(),
            "cache changed before action".into(),
            "kept".into(),
            true,
        );
    };
    final_check.set("passed");
    if cache.kind == scan::Kind::CargoArtifactGroup {
        let mut moved = 0usize;
        for member in &members {
            // Check each individual file again before moving it; never pass the directory to Trash.
            let result = scan::remeasure(member).and_then(|current| {
                ensure!(current == *member, "artifact changed");
                actions.trash(member)
            });
            if let Err(e) = result {
                return (
                    "reject".into(),
                    format!(
                        "Partial cleanup: {moved} of {} files moved; stopped: {e}",
                        members.len()
                    ),
                    if moved == 0 {
                        "kept"
                    } else {
                        "partially moved to Trash"
                    }
                    .into(),
                    true,
                );
            }
            moved += 1;
        }
        return (
            "approve".into(),
            format!("{approved}; moved {moved} verified files; model: {model_reason}"),
            "moved to Trash".into(),
            true,
        );
    }
    match actions.trash(cache) {
        Ok(()) => (
            "approve".into(),
            format!("{approved}; model: {model_reason}"),
            "moved to Trash".into(),
            true,
        ),
        Err(e) => (
            "approve".into(),
            format!("Trash failed: {e}"),
            "kept".into(),
            true,
        ),
    }
}

impl Report {
    // The panel sends an immutable report ID and an index, never a filesystem path.
    fn selection(&self, id: &str, row: Option<usize>) -> Result<Vec<scan::Cache>> {
        ensure!(
            !id.is_empty()
                && id == self.id
                && self.decision_schema.as_deref() == Some(decision::SCHEMA_VERSION),
            "Report changed. Please review the latest scan."
        );
        let selected: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(i, item)| {
                row.is_none_or(|n| n == *i)
                    && item.decision == "approve"
                    && item.action != "moved to Trash"
                    && item.action != "partially moved to Trash"
            })
            .filter_map(|(_, item)| {
                item.snapshot
                    .as_ref()
                    .filter(|c| {
                        matches!(
                            c.kind,
                            scan::Kind::RustIncremental
                                | scan::Kind::ObservedIncremental
                                | scan::Kind::CargoArtifactGroup
                        ) && c.cargo.is_some()
                            && c.path == item.path
                            && c.kind == item.kind
                            && Some(c.bytes) == item.bytes
                    })
                    .cloned()
            })
            .collect();
        ensure!(!selected.is_empty(), "No approved caches in this selection");
        Ok(selected)
    }
}

fn scan_now(home: &Path, mode: Mode, selection: Option<(&str, Option<usize>)>) -> Result<()> {
    let config = decision::Config::load(home)?;
    let model = decision::registered_model(&config.model)?;
    scan_with(
        home,
        mode,
        selection,
        &config,
        model.as_ref(),
        &SystemActions,
    )
}
fn scan_with<A: Actions>(
    home: &Path,
    mode: Mode,
    selection: Option<(&str, Option<usize>)>,
    app_config: &decision::Config,
    model: &dyn decision::DecisionModel,
    actions: &A,
) -> Result<()> {
    let dir = private_dir(home)?;
    let _guard = lock(&dir.join("run.lock"), true).context("another scan is running")?;
    let previous: Option<Report> = if selection.is_some() {
        Some(serde_json::from_reader(File::open(
            dir.join("latest.json"),
        )?)?)
    } else {
        None
    };
    let selected = if let Some((id, row)) = selection {
        previous
            .as_ref()
            .context("missing report")?
            .selection(id, row)?
    } else {
        Vec::new()
    };
    let model_config = &app_config.model;
    let config = home.join(".config/space-scout/roots.txt");
    let roots = match fs::read_to_string(config) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Developer\ncoding\n".into(),
        Err(e) => return Err(e.into()),
    };
    let (paths, skipped, worktrees) =
        scan::discover_with_reviews(home, &roots, &app_config.discovery)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let mut report = Report {
        id: UNIX_EPOCH.elapsed()?.as_nanos().to_string(),
        timestamp_unix: now,
        mode,
        skipped_directories: skipped,
        decision_schema: Some(decision::SCHEMA_VERSION.into()),
        items: vec![],
        worktree_reviews: worktrees
            .iter()
            .map(|candidate| worktree::review(candidate, now as i64, model, selection.is_none()))
            .collect(),
    };
    let mut logs = Vec::new();
    let mut seen_files = std::collections::HashSet::new();
    for (index, (path, candidate)) in paths.into_iter().enumerate() {
        let kind = candidate.kind;
        let candidate_id = (index + 1).to_string();
        let mut deterministic = "measurement failed".to_string();
        let mut verified_layout = None;
        let mut shared_files = None;
        let mut lock_evidence = "not checked".to_string();
        let mut model_ran = false;
        let observed = ObservedModel {
            inner: model,
            result: std::cell::RefCell::new(None),
            context: std::cell::RefCell::new(None),
        };
        let observed_actions = ObservedActions {
            inner: actions,
            confirmation: std::cell::Cell::new("not requested"),
        };
        let mut selected_for_clean = false;
        let mut shadow_context = None;
        let final_check = std::cell::Cell::new("not attempted");
        let item = match scan::measure_candidate(&path, &candidate, &mut seen_files) {
            Ok(cache) => {
                deterministic = match cache.decide(now as i64) {
                    Ok(reason) => reason.to_string(),
                    Err(e) => e.to_string(),
                };

                verified_layout = Some(cache.verified);
                shared_files = Some(cache.external_links);
                if kind.report_only() {
                    lock_evidence = match path
                        .parent()
                        .and_then(|p| lock(&p.join(".cargo-lock"), false).ok())
                    {
                        Some(guard) => {
                            drop(guard);
                            "available at probe"
                        }
                        None => "active or unavailable",
                    }
                    .into();
                }
                let mut shadow = decision::DecisionContext::new(
                    cache.bytes / scan::MIB,
                    cache.days(now as i64),
                    cache.verified,
                    !cache.external_links,
                    false,
                );
                shadow.category = if kind == scan::Kind::RustIncremental {
                    "cargo_incremental"
                } else {
                    kind.name()
                }
                .into();
                if !matches!(
                    kind,
                    scan::Kind::RustIncremental | scan::Kind::ObservedIncremental
                ) {
                    shadow.signals.reproducibility = decision::Reproducibility::Unknown;
                }
                enrich_context(&mut shadow, &cache, now as i64, candidate.source);
                shadow_context = Some(shadow);
                selected_for_clean = selected.contains(&cache);
                let (decision, mut reason, action, ran) =
                    if selection.is_some() && !selected_for_clean {
                        if let Some(old) = previous.as_ref().and_then(|report| {
                            report.items.iter().find(|item| {
                                item.decision == "approve"
                                    && item.action != "moved to Trash"
                                    && item.action != "partially moved to Trash"
                                    && item.snapshot.as_ref() == Some(&cache)
                            })
                        }) {
                            (
                                "approve".into(),
                                old.reason.clone(),
                                "reported".into(),
                                false,
                            )
                        } else {
                            (
                                "review".into(),
                                "not selected for cleanup; fresh review required".into(),
                                "kept".into(),
                                false,
                            )
                        }
                    } else {
                        execute_candidate_traced(
                            &cache,
                            now as i64,
                            if selection.is_some() {
                                Mode::Report
                            } else {
                                mode
                            },
                            &observed_actions,
                            &observed,
                            &final_check,
                            (selected_for_clean, candidate.source),
                        )
                    };
                model_ran = ran;
                if reason.starts_with("Cargo evidence blocked:") {
                    deterministic = reason.clone();
                }
                if matches!(
                    kind,
                    scan::Kind::RustIncremental
                        | scan::Kind::ObservedIncremental
                        | scan::Kind::CargoArtifact
                        | scan::Kind::CargoArtifactGroup
                ) {
                    lock_evidence = if ran || reason.starts_with("Cargo evidence blocked:") {
                        "available at initial probe"
                    } else if reason.starts_with("build lock unavailable") {
                        "active or unavailable at initial probe"
                    } else {
                        "not checked"
                    }
                    .into();
                }
                if kind.report_only() && kind != scan::Kind::ObservedIncremental {
                    reason = format!(
                        "report only; build lock {lock_evidence}{}",
                        if cache.external_links {
                            "; shared files: physical savings unknown"
                        } else {
                            ""
                        }
                    );
                }
                Item {
                    policy: policy::cargo_metadata(kind),
                    candidate_id: candidate_id.clone(),
                    path,
                    kind,
                    bytes: Some(cache.bytes),
                    days_idle: Some(cache.days(now as i64)),
                    snapshot: (decision == "approve" && action != "moved to Trash")
                        .then_some(cache),
                    decision,
                    reason,
                    action,
                }
            }
            Err(e) => Item {
                policy: policy::cargo_metadata(kind),
                candidate_id: candidate_id.clone(),
                snapshot: None,
                path,
                kind,
                bytes: None,
                days_idle: None,
                decision: "reject".into(),
                reason: format!("could not inspect: {e}"),
                action: "kept".into(),
            },
        };
        logs.push(DecisionLog {
            policy: policy::cargo_metadata(kind),
            report_id: report.id.clone(),
            candidate_id,
            source: candidate.source.into(),
            deterministic: deterministic.clone(),
            model_skip_reason: (!model_ran).then(|| {
                if selection.is_some() && !selected_for_clean {
                    "not selected for cleanup".into()
                } else if item.reason.starts_with("build lock unavailable") {
                    "build lock unavailable".into()
                } else if item.reason.starts_with("manual review") {
                    "manual review: active build cannot be ruled out".into()
                } else {
                    deterministic
                }
            }),
            verified_layout,
            shared_files,
            lock_evidence: lock_evidence.clone(),
            confirmation: observed_actions.confirmation.get().into(),
            execution_mode: if selected_for_clean {
                "manual clean".into()
            } else {
                mode.name().into()
            },
            selection: if selected_for_clean {
                "manual selection"
            } else {
                "scheduled or scan"
            }
            .into(),
            final_check: final_check.get().into(),
            context: observed.context.borrow().clone(),
            shadow_context: shadow_context.map(|mut context| {
                let available = lock_evidence.contains("available at")
                    && !lock_evidence.contains("unavailable");
                context.build_lock_available = available;
                context.signals.build_activity = if available {
                    decision::BuildActivity::LockAvailableAtProbe
                } else if lock_evidence.contains("unavailable") {
                    decision::BuildActivity::LockUnavailable
                } else {
                    decision::BuildActivity::Unknown
                };
                context.normalize_issues();
                context
            }),
            timestamp_unix: now,
            provider: model_config.provider.clone(),
            model: model_config.name.clone(),
            prompt_version: decision::PROMPT_VERSION.into(),
            schema_version: decision::SCHEMA_VERSION.into(),
            model_ran,
            model_error: matches!(*observed.result.borrow(), Some(None)),
            model_decision: observed
                .result
                .borrow()
                .as_ref()
                .and_then(|v| v.as_ref().map(|d| d.decision)),
            model_risk: observed
                .result
                .borrow()
                .as_ref()
                .and_then(|v| v.as_ref().map(|d| d.risk)),
            model_reason: None,
            category: item.kind.name().into(),
            allocated_mib: item.bytes.map(|v| v / scan::MIB),
            days_idle: item.days_idle,
            decision: item.decision.clone(),
            reason: if model_ran {
                "model consulted; see structured outcome".into()
            } else {
                "model skipped".into()
            },
            action: item.action.clone(),
        });
        report.items.push(item);
    }
    report.items.sort_by(|a, b| {
        (b.decision == "approve")
            .cmp(&(a.decision == "approve"))
            .then_with(|| b.bytes.cmp(&a.bytes))
            .then_with(|| a.path.cmp(&b.path))
    });
    save(&dir, &report)?;
    if comparison::record(&dir, &report.id, &logs).is_err() {
        eprintln!("Could not save shadow comparisons. Check the private history file.");
    }
    if let Err(e) = save_logs(&dir, logs) {
        eprintln!("Could not save decision history: {e}");
    }
    show(&report);
    Ok(())
}
fn main() -> Result<()> {
    let cli = parse_args(&std::env::args().skip(1).collect::<Vec<_>>())?;
    if cli == Cli::Help {
        println!(
            "space-debris start [minutes] [report|ask|yolo]\nspace-debris stop\nspace-debris scan [report|ask|yolo]\nspace-debris report\nspace-debris shadow-report\nspace-debris shadow-replay\nspace-debris eval-model\nspace-debris eval-worktree-model\nspace-debris eval-review\nspace-debris eval-capture <report-id> [candidate-id]\nspace-debris eval-label <report-id> <candidate-id> <safe|unsafe|uncertain> <category>\nspace-debris eval-replay\nspace-debris eval-compare <baseline-model> [candidate-model ...]\nspace-debris eval-thresholds <scores.json>\n\nDefault: every 30 minutes, report only. Local Ollama approval required for cleanup. See README.md for details."
        );
        return Ok(());
    }
    let home =
        PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).canonicalize()?;
    match cli {
        Cli::Start(minutes, mode, _) => {
            service::schedule(&home, minutes, mode.name())?;
            println!("Scheduled every {minutes} minutes in {} mode.", mode.name());
            Ok(())
        }
        Cli::Stop => {
            service::stop(&home)?;
            println!("Stopped.");
            Ok(())
        }
        Cli::Scan(mode, _) | Cli::Run(mode, _) => scan_now(&home, mode, None),
        Cli::Clean(id, row) => scan_now(&home, Mode::Report, Some((&id, row))),
        Cli::EvalModel => eval::run(&decision::ModelConfig::load(&home)?),
        Cli::EvalWorktreeModel => worktree::eval_model(&decision::ModelConfig::load(&home)?),
        Cli::EvalReview => eval::review(&home),
        Cli::EvalCapture(report, candidate) => eval::capture(&home, &report, candidate.as_deref()),
        Cli::EvalLabel(report, candidate, label, category) => {
            eval::label(&home, &report, &candidate, &label, &category)
        }
        Cli::EvalReplay => eval::replay(&home, &decision::ModelConfig::load(&home)?),
        Cli::EvalCompare(models) => {
            eval::compare(&home, &decision::ModelConfig::load(&home)?, &models)
        }
        Cli::EvalThresholds(file) => eval::thresholds(&home, std::path::Path::new(&file)),
        Cli::Help => unreachable!(),
        Cli::ShadowReport => comparison::show(&home, false),
        Cli::ShadowReplay => comparison::show(&home, true),
        Cli::Report => {
            let mut s = String::new();
            File::open(home.join("Library/Application Support/space-scout/latest.json"))
                .context("no report available; run space-debris scan")?
                .read_to_string(&mut s)?;
            show(&serde_json::from_str(&s)?);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }
    #[test]
    fn commands_validate_defaults_and_boundaries() {
        assert_eq!(
            parse_args(&args(&["start"])).unwrap(),
            Cli::Start(30, Mode::Report, false)
        );
        assert_eq!(
            parse_args(&args(&["start", "10080", "ask", "--ollama"])).unwrap(),
            Cli::Start(10080, Mode::Ask, true)
        );
        assert!(parse_args(&args(&["start", "0"])).is_err());
        assert!(parse_args(&args(&["start", "10081"])).is_err());
        assert!(parse_args(&args(&["scan", "yolo", "--ollama", "--ollama"])).is_err());
        assert!(parse_args(&args(&["stop", "--ollama"])).is_err());
        assert_eq!(
            parse_args(&args(&["run"])).unwrap(),
            Cli::Run(Mode::Report, false)
        );
    }
    #[test]
    fn reports_are_private_and_replace_atomically() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        let dir = private_dir(&home)?;
        let report = Report {
            id: "test".into(),
            timestamp_unix: 1,
            mode: Mode::Report,
            skipped_directories: 0,
            decision_schema: None,
            items: vec![],
            worktree_reviews: vec![],
        };
        save(&dir, &report)?;
        let path = dir.join("latest.json");
        let saved: Report = serde_json::from_reader(File::open(&path)?)?;
        assert_eq!(saved.timestamp_unix, 1);
        assert_eq!(fs::metadata(&dir)?.permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(path)?.permissions().mode() & 0o777, 0o600);
        let held = lock(&dir.join("run.lock"), true)?;
        assert!(lock(&dir.join("run.lock"), true).is_err());
        drop(held);
        assert!(lock(&dir.join("run.lock"), true).is_ok());
        Ok(())
    }
    #[test]
    fn dropping_lock_releases_it_even_with_inherited_descriptor() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("lock");
        let guard = lock(&path, true)?;
        let inherited = guard.try_clone()?;
        assert!(lock(&path, false).is_err());
        drop(guard);
        let next = lock(&path, false)?;
        drop(next);
        drop(inherited);
        Ok(())
    }
    #[test]
    fn decision_logs_are_private_and_bounded() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = private_dir(&tmp.path().canonicalize()?)?;
        let entries = (0..501)
            .map(|i| DecisionLog {
                policy: None,
                report_id: String::new(),
                candidate_id: String::new(),
                source: String::new(),
                deterministic: String::new(),
                model_skip_reason: None,
                verified_layout: None,
                shared_files: None,
                lock_evidence: String::new(),
                confirmation: String::new(),
                execution_mode: String::new(),
                selection: String::new(),
                final_check: String::new(),
                context: None,
                shadow_context: None,
                timestamp_unix: i,
                provider: "test".into(),
                model: "fake".into(),
                prompt_version: "1".into(),
                schema_version: "1".into(),
                model_ran: false,
                model_error: false,
                model_decision: None,
                model_risk: None,
                model_reason: None,
                category: "Cargo".into(),
                allocated_mib: None,
                days_idle: None,
                decision: "reject".into(),
                reason: "unsafe".into(),
                action: "kept".into(),
            })
            .collect();
        save_logs(&dir, entries)?;
        let path = dir.join("decisions.json");
        let logs: Vec<DecisionLog> = serde_json::from_reader(File::open(&path)?)?;
        assert_eq!(logs.len(), 500);
        assert_eq!(logs[0].timestamp_unix, 1);
        assert_eq!(fs::metadata(path)?.permissions().mode() & 0o777, 0o600);
        Ok(())
    }
    #[test]
    fn expanded_scan_is_report_only_in_every_mode_and_history_is_correlated() -> Result<()> {
        use std::cell::Cell;
        struct DenySideEffects(Cell<usize>);
        impl Actions for DenySideEffects {
            fn confirm(&self, _: &scan::Cache) -> Result<bool> {
                self.0.set(self.0.get() + 1);
                Ok(true)
            }
            fn trash(&self, _: &scan::Cache) -> Result<()> {
                self.0.set(self.0.get() + 1);
                Ok(())
            }
        }
        impl decision::DecisionModel for DenySideEffects {
            fn decide(&self, _: &decision::DecisionContext) -> Result<decision::Decision> {
                self.0.set(self.0.get() + 1);
                Ok(decision::Decision {
                    decision: decision::Verdict::Approve,
                    risk: decision::Risk::Low,
                    reason: "approve".into(),
                    requires_human_review: false,
                })
            }
        }
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        let project = home.join("project");
        let target = home.join("sensitive-name/target");
        let profile = target.join("architecture/debug");
        fs::create_dir_all(profile.join("incremental"))?;
        fs::create_dir_all(&project)?;
        fs::write(project.join("Cargo.toml"), "[workspace]")?;
        fs::write(
            target.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        )?;
        fs::write(profile.join(".cargo-lock"), "")?;
        fs::write(profile.join("incremental/data"), [1; 4096])?;
        let config = decision::Config {
            model: decision::ModelConfig::default(),
            discovery: scan::DiscoveryConfig {
                worktree_roots: vec![],
                cargo_targets: vec![scan::TargetMapping {
                    project: "project".into(),
                    target: "sensitive-name/target".into(),
                }],
            },
        };
        let fake = DenySideEffects(Cell::new(0));
        for mode in [Mode::Report, Mode::Ask, Mode::Yolo] {
            scan_with(&home, mode, None, &config, &fake, &fake)?;
            let report: Report = serde_json::from_reader(File::open(
                home.join("Library/Application Support/space-scout/latest.json"),
            )?)?;
            assert_eq!(report.items.len(), 1);
            let row = &report.items[0];
            assert!(row.kind.report_only());
            assert!(row.snapshot.is_none());
            assert_eq!(row.action, "kept");
            let log_path = home.join("Library/Application Support/space-scout/decisions.json");
            let history = fs::read_to_string(log_path)?;
            assert!(!history.contains("sensitive-name"));
            let logs: Vec<DecisionLog> = serde_json::from_str(&history)?;
            let last = logs.last().unwrap();
            assert_eq!(last.report_id, report.id);
            assert_eq!(last.candidate_id, row.candidate_id);
            assert_eq!(last.model_skip_reason.as_deref(), Some("below 100 MiB"));
            assert!(!last.model_ran);
            assert_eq!(last.confirmation, "not requested");
            assert_eq!(last.execution_mode, mode.name());
        }
        assert_eq!(fake.0.get(), 0);
        let cache = scan::measure(
            &profile.join("incremental"),
            scan::Kind::ObservedIncremental,
        )?;
        let report = Report {
            id: "forged".into(),
            timestamp_unix: 1,
            mode: Mode::Report,
            skipped_directories: 0,
            decision_schema: Some(decision::SCHEMA_VERSION.into()),
            worktree_reviews: vec![],
            items: vec![Item {
                policy: policy::cargo_metadata(scan::Kind::ObservedIncremental),
                candidate_id: "1".into(),
                path: cache.path.clone(),
                kind: cache.kind,
                bytes: Some(cache.bytes),
                days_idle: Some(10),
                decision: "approve".into(),
                reason: String::new(),
                action: "reported".into(),
                snapshot: Some(cache),
            }],
        };
        assert!(report.selection("forged", None).is_err());
        Ok(())
    }
}
