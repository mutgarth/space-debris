use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

pub const MIB: u64 = 1 << 20;
pub const DAY: i64 = 86400;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    RustIncremental,
    RustDeps,
    CargoArtifact,
    CargoArtifactGroup,
    ObservedIncremental,
    ObservedDeps,
    CargoBuild,
    CargoFingerprint,
    GoBuild,
    GoLint,
    Turbo,
    Webpack,
    Node,
    Vite,
    Xcode,
}

impl Kind {
    pub fn report_only(self) -> bool {
        matches!(
            self,
            Self::ObservedIncremental
                | Self::ObservedDeps
                | Self::CargoBuild
                | Self::CargoFingerprint
        )
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::RustIncremental => "Rust incremental",
            Self::RustDeps => "Cargo dependency outputs",
            Self::CargoArtifact => "Cargo dependency artifact",
            Self::CargoArtifactGroup => "Cargo dependency artifacts",
            Self::ObservedIncremental => "Cargo incremental",
            Self::ObservedDeps => "Cargo dependencies (report only)",
            Self::CargoBuild => "Cargo build outputs (report only)",
            Self::CargoFingerprint => "Cargo fingerprints (report only)",
            Self::GoBuild => "Go compiler",
            Self::GoLint => "Go linter",
            Self::Turbo => "Turborepo",
            Self::Webpack => "Next.js webpack",
            Self::Node => "Node tools",
            Self::Vite => "Vite",
            Self::Xcode => "Xcode intermediates",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    pub path: PathBuf,
    pub kind: Kind,
    pub bytes: u64,
    pub newest: i64,
    inode: u64,
    pub entries: u64,
    pub verified: bool,
    #[serde(default)]
    pub external_links: bool,
    fingerprint: u64,
    #[serde(default)]
    pub cargo: Option<CargoMarkers>,
}

impl Cache {
    pub fn days(&self, now: i64) -> u64 {
        (now.saturating_sub(self.newest).max(0) / DAY) as u64
    }

    // An affirmative answer requires every condition. Disk pressure never overrides safety.
    pub fn decide(&self, now: i64) -> Result<&'static str> {
        ensure!(
            matches!(
                self.kind,
                Kind::RustIncremental
                    | Kind::ObservedIncremental
                    | Kind::CargoArtifact
                    | Kind::CargoArtifactGroup
            ),
            "category is report-only"
        );
        ensure!(self.cargo.is_some(), "Cargo provenance unavailable");
        ensure!(self.bytes >= 100 * MIB, "below 100 MiB");
        match self.kind {
            Kind::RustDeps => anyhow::bail!("may contain executables; review with Cargo"),
            Kind::Xcode | Kind::Node | Kind::Vite => {
                anyhow::bail!("mixed outputs; review in the build tool")
            }
            _ => {}
        }
        ensure!(
            !self.external_links,
            "files shared by hard links outside this cache"
        );
        ensure!(self.verified, "unrecognized contents, owner or links");
        let _ = now;
        Ok("verified rebuildable Cargo artifact")
    }
}

fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
}

fn cargo_project(root: &Path) -> bool {
    let tag = root.join("target/CACHEDIR.TAG");
    regular(&root.join("Cargo.toml"))
        && regular(&tag)
        && tag.metadata().is_ok_and(|m| m.len() < 4096)
        && fs::read(tag)
            .is_ok_and(|b| b.starts_with(b"Signature: 8a477f597d28d172789f06886806bc55"))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiscoveryConfig {
    pub worktree_roots: Vec<String>,
    pub cargo_targets: Vec<TargetMapping>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetMapping {
    pub project: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CargoMarkers {
    pub project: PathBuf,
    pub target: PathBuf,
    #[serde(default)]
    pub worktree: Option<WorktreeMarkers>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorktreeMarkers {
    repo: PathBuf,
    checkout: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub kind: Kind,
    pub source: &'static str,
    pub cargo: Option<CargoMarkers>,
}
#[derive(Clone, Debug)]
pub struct WorktreeCandidate {
    pub path: PathBuf,
    pub repo: PathBuf,
    pub locked: bool,
}
struct Collector {
    home: PathBuf,
    dev: u64,
    paths: BTreeMap<PathBuf, Candidate>,
    skipped: usize,
    protected: Vec<PathBuf>,
    invalid_targets: Vec<PathBuf>,
    uncertain: HashSet<PathBuf>,
    allowed_worktrees: HashSet<PathBuf>,
    denied_worktrees: HashSet<PathBuf>,
    worktree_candidates: BTreeMap<PathBuf, WorktreeCandidate>,
}
impl Collector {
    fn add(&mut self, path: PathBuf, kind: Kind, source: &'static str) {
        if !safe_dir(&path, &self.home, self.dev) {
            return;
        }
        if let Some(old) = self.paths.get(&path)
            && old.kind.report_only()
            && !kind.report_only()
        {
            return;
        }
        if self
            .paths
            .get(&path)
            .is_some_and(|old| old.kind == Kind::CargoArtifactGroup)
        {
            return;
        }
        self.paths.insert(
            path,
            Candidate {
                kind,
                source,
                cargo: None,
            },
        );
    }
    fn add_cargo(
        &mut self,
        path: PathBuf,
        kind: Kind,
        source: &'static str,
        project: &Path,
        target: &Path,
    ) {
        self.add(path.clone(), kind, source);
        if let Some(candidate) = self.paths.get_mut(&path) {
            candidate.cargo = Some(CargoMarkers {
                project: project.into(),
                target: target.into(),
                worktree: None,
            });
        }
    }
    fn add_artifacts(
        &mut self,
        profile: &Path,
        source: &'static str,
        project: &Path,
        target: &Path,
    ) {
        let deps = profile.join("deps");
        if safe_dir(&deps, &self.home, self.dev) {
            self.add_cargo(deps, Kind::CargoArtifactGroup, source, project, target);
        }
    }

    fn protect(&mut self, path: PathBuf) {
        self.protected.push(path);
    }
    fn finish(mut self) -> (BTreeMap<PathBuf, Candidate>, usize, Vec<WorktreeCandidate>) {
        let excluded: Vec<_> = self
            .uncertain
            .iter()
            .filter(|p| !self.allowed_worktrees.contains(*p) || self.denied_worktrees.contains(*p))
            .chain(self.denied_worktrees.iter())
            .cloned()
            .collect();
        self.skipped += self
            .uncertain
            .iter()
            .filter(|p| !self.allowed_worktrees.contains(*p) || self.denied_worktrees.contains(*p))
            .count();
        let before = self.paths.len();
        self.paths.retain(|p, candidate| {
            !excluded.iter().any(|root| {
                p.starts_with(root)
                    || candidate
                        .cargo
                        .as_ref()
                        .is_some_and(|markers| markers.project.starts_with(root))
            })
        });
        if self.paths.len() != before {
            self.skipped += 1;
        }
        for (p, c) in &mut self.paths {
            if self
                .invalid_targets
                .iter()
                .any(|target| p.starts_with(target))
            {
                c.cargo = None;
            }
            if self
                .protected
                .iter()
                .any(|root| p.starts_with(root) || root.starts_with(p))
            {
                c.kind = match c.kind {
                    Kind::RustIncremental => Kind::ObservedIncremental,
                    Kind::RustDeps => Kind::ObservedDeps,
                    other => other,
                };
                if c.kind.report_only() && c.source == "conventional" {
                    c.source = "protected overlap";
                }
            }
        }
        // Drop a parent when a more specific row exists; it cannot be safely summed or moved.
        let all: Vec<_> = self.paths.keys().cloned().collect();
        let parents: HashSet<_> = all
            .windows(2)
            .filter(|pair| pair[1].starts_with(&pair[0]))
            .map(|pair| pair[0].clone())
            .collect();
        self.paths.retain(|p, _| {
            if parents.contains(p) {
                self.skipped += 1;
                false
            } else {
                true
            }
        });
        // Directory aliases or repeated sources must not produce duplicate rows.
        let mut seen = HashSet::new();
        self.paths
            .retain(|p, _| p.metadata().is_ok_and(|m| seen.insert((m.dev(), m.ino()))));
        (
            self.paths,
            self.skipped,
            self.worktree_candidates.into_values().collect(),
        )
    }
}
fn relative(home: &Path, text: &str) -> Result<PathBuf> {
    let p = Path::new(text);
    ensure!(
        !text.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_))),
        "expected a path relative to home"
    );
    Ok(home.join(p))
}
fn safe_dir(path: &Path, home: &Path, dev: u64) -> bool {
    path.starts_with(home)
        && path
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.dev() == dev)
        && path.canonicalize().is_ok_and(|p| p == path)
}
fn cargo_tag(target: &Path) -> bool {
    let tag = target.join("CACHEDIR.TAG");
    regular(&tag)
        && tag.metadata().is_ok_and(|m| m.len() < 4096)
        && fs::read(tag)
            .is_ok_and(|b| b.starts_with(b"Signature: 8a477f597d28d172789f06886806bc55"))
}
trait Scanner {
    fn scan(&self, dir: &Path, c: &mut Collector);
}
struct CargoScanner;
impl Scanner for CargoScanner {
    fn scan(&self, p: &Path, c: &mut Collector) {
        if !cargo_project(p) {
            return;
        }
        for profile in ["target/debug", "target/release"] {
            let base = p.join(profile);
            if regular(&base.join(".cargo-lock")) {
                c.add_cargo(
                    base.join("incremental"),
                    Kind::RustIncremental,
                    "conventional",
                    p,
                    &p.join("target"),
                );
                c.add_artifacts(&base, "conventional", p, &p.join("target"));
                c.add(base.join("deps"), Kind::RustDeps, "conventional");
                c.add(base.join("build"), Kind::CargoBuild, "conventional");
                c.add(
                    base.join(".fingerprint"),
                    Kind::CargoFingerprint,
                    "conventional",
                );
            }
        }
    }
}
struct NodeScanner;
impl Scanner for NodeScanner {
    fn scan(&self, p: &Path, c: &mut Collector) {
        if regular(&p.join("package.json")) {
            for (path, kind) in [
                (".turbo/cache", Kind::Turbo),
                (".next/cache/webpack", Kind::Webpack),
                ("node_modules/.cache", Kind::Node),
                ("node_modules/.vite", Kind::Vite),
            ] {
                c.add(p.join(path), kind, "project");
            }
        }
    }
}
fn project_dirs(root: &Path) -> impl Iterator<Item = walkdir::Result<walkdir::DirEntry>> {
    WalkDir::new(root)
        .max_depth(4)
        .same_file_system(true)
        .into_iter()
        .filter_entry(|e| {
            e.file_type().is_dir()
                && (e.depth() == 0 || !e.file_name().as_encoded_bytes().starts_with(b"."))
                && !matches!(
                    e.file_name().to_str(),
                    Some(
                        "node_modules"
                            | "target"
                            | "build"
                            | "dist"
                            | "vendor"
                            | "Pods"
                            | "out"
                            | "venv"
                    )
                )
        })
}
fn observed_target(project: &Path, target: &Path, source: &'static str, c: &mut Collector) {
    if !safe_dir(project, &c.home, c.dev)
        || !regular(&project.join("Cargo.toml"))
        || !safe_dir(target, &c.home, c.dev)
        || !cargo_tag(target)
    {
        c.skipped += 1;
        return;
    }
    for entry in WalkDir::new(target)
        .min_depth(1)
        .max_depth(2)
        .same_file_system(true)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            e.file_type().is_dir()
                && (e.depth() == 0 || !e.file_name().as_encoded_bytes().starts_with(b"."))
        })
    {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                c.skipped += 1;
                continue;
            }
        };
        let profile = entry.path();
        if !safe_dir(profile, &c.home, c.dev) || !regular(&profile.join(".cargo-lock")) {
            continue;
        }
        c.add_artifacts(profile, source, project, target);
        for (name, kind) in [
            ("incremental", Kind::ObservedIncremental),
            ("deps", Kind::ObservedDeps),
            ("build", Kind::CargoBuild),
            (".fingerprint", Kind::CargoFingerprint),
        ] {
            c.add_cargo(profile.join(name), kind, source, project, target);
        }
    }
}
fn worktrees(repo: &Path, allowed: &[PathBuf], c: &mut Collector) {
    let out = match Command::new("/usr/bin/git")
        .env_clear()
        .env("HOME", &c.home)
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(repo)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()
    {
        Ok(out) if out.status.success() && out.stdout.len() <= 1024 * 1024 => out.stdout,
        _ => {
            c.skipped += 1;
            return;
        }
    };
    let main_checkout = out
        .split(|b| *b == 0)
        .find_map(|field| field.strip_prefix(b"worktree "))
        .map(|p| PathBuf::from(std::ffi::OsString::from_vec(p.to_vec())));
    for (index, record) in out
        .split(|b| *b == 0)
        .collect::<Vec<_>>()
        .split(|field| field.is_empty())
        .enumerate()
    {
        let Some(path) = record
            .iter()
            .find_map(|field| field.strip_prefix(b"worktree "))
        else {
            continue;
        };
        let path = PathBuf::from(std::ffi::OsString::from_vec(path.to_vec()));
        // Main checkout is scanned by normal bounded discovery.
        if index == 0 {
            continue;
        }
        c.protect(path.clone());
        if !allowed.iter().any(|root| path.starts_with(root)) {
            c.denied_worktrees.insert(path);
            c.skipped += 1;
            continue;
        }
        let locked = record
            .iter()
            .any(|f| *f == b"locked" || f.starts_with(b"locked "));
        if safe_dir(&path, &c.home, c.dev) {
            c.worktree_candidates.insert(
                path.clone(),
                WorktreeCandidate {
                    path: path.clone(),
                    repo: main_checkout.clone().unwrap_or_else(|| repo.into()),
                    locked,
                },
            );
        }
        if locked || !safe_dir(&path, &c.home, c.dev) {
            c.denied_worktrees.insert(path);
            c.skipped += 1;
            continue;
        }
        c.allowed_worktrees.insert(path.clone());
        // A custom target may be outside its linked checkout. Bind it to the
        // confirmed checkout too, rather than trusting only the target path.
        for candidate in c.paths.values_mut() {
            if let Some(markers) = &mut candidate.cargo
                && markers.project.starts_with(&path)
            {
                markers.worktree = Some(WorktreeMarkers {
                    repo: repo.into(),
                    checkout: path.clone(),
                });
            }
        }
        for entry in project_dirs(&path) {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => {
                    c.skipped += 1;
                    continue;
                }
            };
            let p = entry.path();
            if regular(&p.join("Cargo.toml")) && safe_dir(&p.join("target"), &c.home, c.dev) {
                let target = p.join("target");
                observed_target(p, &target, "linked worktree", c);
                for candidate in c.paths.values_mut() {
                    if let Some(markers) = &mut candidate.cargo
                        && markers.project == p
                        && markers.target == target
                    {
                        markers.worktree = Some(WorktreeMarkers {
                            repo: repo.into(),
                            checkout: path.clone(),
                        });
                    }
                }
            }
        }
    }
}
pub fn discover_with_reviews(
    home: &Path,
    roots: &str,
    config: &DiscoveryConfig,
) -> Result<(BTreeMap<PathBuf, Candidate>, usize, Vec<WorktreeCandidate>)> {
    let mut c = Collector {
        home: home.to_path_buf(),
        dev: home.metadata()?.dev(),
        paths: BTreeMap::new(),
        skipped: 0,
        protected: Vec::new(),
        invalid_targets: Vec::new(),
        uncertain: HashSet::new(),
        allowed_worktrees: HashSet::new(),
        denied_worktrees: HashSet::new(),
        worktree_candidates: BTreeMap::new(),
    };
    let mut allowed = Vec::new();
    for root in &config.worktree_roots {
        let path = relative(home, root)?;
        if safe_dir(&path, home, c.dev) {
            allowed.push(path);
        } else {
            c.skipped += 1;
        }
    }
    for mapping in &config.cargo_targets {
        let project = relative(home, &mapping.project)?;
        let target = relative(home, &mapping.target)?;
        // A mapped project under a linked checkout is protected even when its
        // target lives elsewhere. Git must later confirm that checkout.
        for ancestor in project.ancestors().take_while(|p| p.starts_with(home)) {
            if ancestor
                .join(".git")
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
            {
                c.uncertain.insert(ancestor.to_path_buf());
                c.protect(ancestor.to_path_buf());
            }
        }
        c.protect(target.clone());
        if !safe_dir(&project, home, c.dev)
            || !regular(&project.join("Cargo.toml"))
            || !safe_dir(&target, home, c.dev)
            || !cargo_tag(&target)
        {
            c.invalid_targets.push(target.clone());
        }
        observed_target(&project, &target, "custom Cargo target", &mut c);
    }
    c.add(
        home.join("Library/Caches/go-build"),
        Kind::GoBuild,
        "system cache",
    );
    c.add(
        home.join("Library/Caches/golangci-lint"),
        Kind::GoLint,
        "system cache",
    );
    if let Ok(dirs) = fs::read_dir(home.join("Library/Developer/Xcode/DerivedData")) {
        for dir in dirs.flatten() {
            c.add(
                dir.path().join("Build/Intermediates.noindex"),
                Kind::Xcode,
                "system cache",
            );
        }
    }
    let scanners: &[&dyn Scanner] = &[&CargoScanner, &NodeScanner];
    let mut repos = Vec::new();
    let mut repo_ids = HashSet::new();
    for line in roots
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let root = relative(home, line)?;
        if !root.exists() {
            continue;
        }
        ensure!(safe_dir(&root, home, c.dev), "invalid project root");
        // A configured root may start inside a linked checkout rather than at its .git file.
        for ancestor in root.ancestors().take_while(|p| p.starts_with(home)) {
            if ancestor
                .join(".git")
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
            {
                c.protect(ancestor.to_path_buf());
                c.uncertain.insert(ancestor.to_path_buf());
                if ancestor
                    .metadata()
                    .is_ok_and(|m| repo_ids.insert((m.dev(), m.ino())))
                {
                    repos.push(ancestor.to_path_buf());
                }
            }
        }
        for entry in project_dirs(&root) {
            let dir = match entry {
                Ok(e) => e,
                Err(_) => {
                    c.skipped += 1;
                    continue;
                }
            };
            let p = dir.path();
            let git = p.join(".git");
            if git.symlink_metadata().is_ok_and(|m| m.is_file()) {
                c.protect(p.to_path_buf());
                c.uncertain.insert(p.to_path_buf());
            }
            for scanner in scanners {
                scanner.scan(p, &mut c);
            }
            if git
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() || m.is_file())
                && p.metadata()
                    .is_ok_and(|m| repo_ids.insert((m.dev(), m.ino())))
                && (git.is_file() || git.join("worktrees").is_dir())
            {
                repos.push(p.to_path_buf());
            }
        }
    }
    if !allowed.is_empty() {
        for repo in repos {
            worktrees(&repo, &allowed, &mut c);
        }
    }
    Ok(c.finish())
}
#[cfg(test)]
pub fn discover_with_config(
    home: &Path,
    roots: &str,
    config: &DiscoveryConfig,
) -> Result<(BTreeMap<PathBuf, Candidate>, usize)> {
    let (paths, skipped, _) = discover_with_reviews(home, roots, config)?;
    Ok((paths, skipped))
}
#[cfg(test)]
pub fn discover(home: &Path, roots: &str) -> Result<(BTreeMap<PathBuf, Kind>, usize)> {
    let (paths, skipped) = discover_with_config(home, roots, &DiscoveryConfig::default())?;
    Ok((
        paths.into_iter().map(|(p, c)| (p, c.kind)).collect(),
        skipped,
    ))
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|c| c.is_ascii_hexdigit())
}

// Positive file and directory patterns only. A stray project file vetoes the entire move.
fn recognized(kind: Kind, depth: usize, dir: bool, name: &str) -> bool {
    match kind {
        Kind::GoBuild | Kind::GoLint => match (depth, dir) {
            (1, true) => hex(name, 2),
            (1, false) => matches!(name, "README" | "trim.txt"),
            (2, false) => name
                .rsplit_once('-')
                .is_some_and(|(id, s)| hex(id, 64) && matches!(s, "a" | "d")),
            _ => false,
        },
        Kind::RustIncremental | Kind::ObservedIncremental => match (depth, dir) {
            (1, true) => name.rsplit_once('-').is_some_and(|(_, id)| {
                id.len() >= 8 && id.bytes().all(|c| c.is_ascii_alphanumeric())
            }),
            (2, true) => name.starts_with("s-") && !name.ends_with("-working"),
            (2, false) => name.starts_with("s-") && name.ends_with(".lock"),
            (3, false) => {
                matches!(
                    name,
                    "dep-graph.bin" | "query-cache.bin" | "work-products.bin" | "metadata.rmeta"
                ) || name.ends_with(".o")
                    || name.ends_with(".pre-lto.bc")
            }
            _ => false,
        },
        Kind::Turbo => {
            depth == 1
                && !dir
                && [".tar.zst", "-meta.json"]
                    .iter()
                    .any(|suffix| name.strip_suffix(suffix).is_some_and(|id| hex(id, 16)))
        }
        Kind::Webpack => match (depth, dir) {
            (1, true) => ["client-", "server-", "edge-server-"]
                .iter()
                .any(|prefix| name.starts_with(prefix)),
            (2, false) => [".pack", ".pack.gz", ".pack.old", ".pack.gz.old"]
                .iter()
                .any(|s| {
                    name.strip_suffix(s)
                        .is_some_and(|v| v == "index" || v.parse::<u32>().is_ok())
                }),
            _ => false,
        },
        _ => false,
    }
}

fn artifact_name(name: &str) -> bool {
    let Some(base) = name
        .strip_prefix("lib")
        .and_then(|s| s.strip_suffix(".rlib").or_else(|| s.strip_suffix(".rmeta")))
    else {
        return false;
    };
    base.rsplit_once('-').is_some_and(|(crate_name, hash)| {
        !crate_name.is_empty()
            && crate_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && hash.len() == 16
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
    })
}
fn artifact_companion(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?.strip_prefix("lib")?;
    let base = name
        .strip_suffix(".rlib")
        .or_else(|| name.strip_suffix(".rmeta"))?;
    Some(path.with_file_name(format!("{base}.d")))
}
fn verify_worktree(markers: &CargoMarkers) -> Result<()> {
    let Some(worktree) = &markers.worktree else {
        return Ok(());
    };
    ensure!(
        worktree.repo.canonicalize()? == worktree.repo
            && worktree.checkout.canonicalize()? == worktree.checkout
            && markers.project.starts_with(&worktree.checkout),
        "linked worktree paths changed"
    );
    let out = Command::new("/usr/bin/git")
        .env_clear()
        .env("HOME", "/dev/null")
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(&worktree.repo)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()?;
    ensure!(
        out.status.success() && out.stdout.len() <= 1024 * 1024,
        "cannot verify linked worktree"
    );
    let expected = worktree.checkout.as_os_str().as_encoded_bytes();
    let records: Vec<_> = out.stdout.split(|b| *b == 0).collect();
    let valid = records
        .split(|field| field.is_empty())
        .skip(1)
        .any(|record| {
            record
                .iter()
                .any(|field| field.strip_prefix(b"worktree ") == Some(expected))
                && !record
                    .iter()
                    .any(|field| *field == b"locked" || field.starts_with(b"locked "))
        });
    ensure!(valid, "linked worktree changed or locked");
    Ok(())
}
fn hash_marker(path: &Path, fingerprint: &mut impl Hasher) -> Result<()> {
    let m = path.symlink_metadata()?;
    ensure!(m.is_file(), "Cargo marker is not a regular file");
    (
        m.dev(),
        m.ino(),
        m.mode(),
        m.uid(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
        .hash(fingerprint);
    Ok(())
}
pub fn measure(path: &Path, kind: Kind) -> Result<Cache> {
    let cargo = if kind == Kind::RustIncremental {
        let base = path.parent().context("missing profile")?;
        let target = base.parent().context("missing target")?;
        Some(CargoMarkers {
            project: target.parent().context("missing project")?.into(),
            target: target.into(),
            worktree: None,
        })
    } else {
        None
    };
    measure_inner(path, kind, &mut HashSet::new(), cargo)
}
pub fn measure_reporting(path: &Path, kind: Kind, seen: &mut HashSet<(u64, u64)>) -> Result<Cache> {
    if !kind.report_only() {
        return measure(path, kind);
    }
    measure_inner(path, kind, seen, None)
}
pub fn measure_candidate(
    path: &Path,
    candidate: &Candidate,
    seen: &mut HashSet<(u64, u64)>,
) -> Result<Cache> {
    if candidate.kind == Kind::CargoArtifactGroup {
        return measure_group(
            path,
            candidate
                .cargo
                .clone()
                .context("Cargo provenance unavailable")?,
        )
        .map(|v| v.0);
    }
    if candidate.cargo.is_some()
        && matches!(
            candidate.kind,
            Kind::RustIncremental | Kind::ObservedIncremental | Kind::CargoArtifact
        )
    {
        measure_inner(
            path,
            candidate.kind,
            &mut HashSet::new(),
            candidate.cargo.clone(),
        )
    } else {
        measure_reporting(path, candidate.kind, seen)
    }
}
pub fn remeasure(cache: &Cache) -> Result<Cache> {
    if cache.kind == Kind::CargoArtifactGroup {
        return measure_group(
            &cache.path,
            cache
                .cargo
                .clone()
                .context("Cargo provenance unavailable")?,
        )
        .map(|v| v.0);
    }
    measure_inner(
        &cache.path,
        cache.kind,
        &mut HashSet::new(),
        cache.cargo.clone(),
    )
}
// Group membership is recomputed under the profile lock. Only positively verified
// files enter the bounded snapshot; individual paths are never persisted.
pub fn measure_group(path: &Path, markers: CargoMarkers) -> Result<(Cache, Vec<Cache>)> {
    ensure!(
        path.canonicalize()? == path && path.file_name().is_some_and(|n| n == "deps"),
        "invalid dependency directory"
    );
    verify_worktree(&markers)?;
    let root = path.symlink_metadata()?;
    ensure!(root.is_dir(), "dependency directory disappeared");
    let mut paths = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(artifact_name) {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable();
    let mut file_markers = markers.clone();
    file_markers.worktree = None; // worktree checked once per group, not once per file
    let mut members = Vec::new();
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    (root.dev(), root.ino(), &markers.project, &markers.target).hash(&mut fingerprint);
    let mut bytes = 0u64;
    let mut newest = 0i64;
    for file in paths {
        let member = match measure_inner(
            &file,
            Kind::CargoArtifact,
            &mut HashSet::new(),
            Some(file_markers.clone()),
        ) {
            Ok(member) if member.verified && !member.external_links => member,
            _ => continue,
        };
        member.path.hash(&mut fingerprint);
        member.fingerprint.hash(&mut fingerprint);
        bytes = bytes
            .checked_add(member.bytes)
            .context("group size overflow")?;
        newest = newest.max(member.newest);
        members.push(member);
    }
    let group = Cache {
        path: path.into(),
        kind: Kind::CargoArtifactGroup,
        bytes,
        newest,
        inode: root.ino(),
        entries: members.len() as u64,
        verified: true,
        external_links: false,
        fingerprint: fingerprint.finish(),
        cargo: Some(markers),
    };
    Ok((group, members))
}
struct SeenTransaction<'a> {
    seen: &'a mut HashSet<(u64, u64)>,
    added: Vec<(u64, u64)>,
    committed: bool,
}
impl SeenTransaction<'_> {
    fn insert(&mut self, id: (u64, u64)) -> bool {
        if self.seen.insert(id) {
            self.added.push(id);
            true
        } else {
            false
        }
    }
}
impl Drop for SeenTransaction<'_> {
    fn drop(&mut self) {
        if !self.committed {
            for id in &self.added {
                self.seen.remove(id);
            }
        }
    }
}
fn measure_inner(
    path: &Path,
    kind: Kind,
    seen_files: &mut HashSet<(u64, u64)>,
    cargo: Option<CargoMarkers>,
) -> Result<Cache> {
    let mut seen = SeenTransaction {
        seen: seen_files,
        added: Vec::new(),
        committed: false,
    };
    ensure!(path.canonicalize()? == path, "path traverses a link");
    let root = path.symlink_metadata()?;
    ensure!(
        if kind == Kind::CargoArtifact {
            root.is_file()
        } else {
            root.is_dir()
        },
        "cache disappeared"
    );
    if let Some(markers) = &cargo {
        verify_worktree(markers)?;
        let profile = if kind == Kind::CargoArtifact {
            path.parent().and_then(Path::parent)
        } else {
            path.parent()
        }
        .context("missing profile")?;
        ensure!(
            markers.project.canonicalize()? == markers.project
                && markers.target.canonicalize()? == markers.target
                && profile.starts_with(&markers.target)
                && regular(&markers.project.join("Cargo.toml"))
                && cargo_tag(&markers.target)
                && regular(&profile.join(".cargo-lock")),
            "Cargo markers changed"
        );
        let rel = profile
            .strip_prefix(&markers.target)
            .context("profile outside target")?;
        ensure!(
            (1..=2).contains(&rel.components().count())
                && rel.components().all(|c| matches!(c, Component::Normal(_))),
            "unrecognized profile"
        );
        ensure!(
            if kind == Kind::CargoArtifact {
                path.parent()
                    .and_then(Path::file_name)
                    .is_some_and(|n| n == "deps")
            } else {
                path.file_name().is_some_and(|n| n == "incremental")
            },
            "unrecognized Cargo path"
        );
        ensure!(
            markers.target.metadata()?.dev() == root.dev()
                && markers.project.metadata()?.dev() == root.dev(),
            "Cargo markers on another filesystem"
        );
    } else if matches!(kind, Kind::RustIncremental | Kind::CargoArtifact) {
        anyhow::bail!("Cargo provenance unavailable");
    }
    let mut cache = Cache {
        path: path.into(),
        kind,
        bytes: 0,
        newest: 0,
        inode: root.ino(),
        entries: 0,
        verified: true,
        external_links: false,
        fingerprint: 0,
        cargo,
    };
    let mut links = HashMap::new();
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    root.dev().hash(&mut fingerprint);
    if let Some(markers) = &cache.cargo {
        let profile = if kind == Kind::CargoArtifact {
            path.parent().and_then(Path::parent)
        } else {
            path.parent()
        }
        .context("missing profile")?;
        hash_marker(&markers.project.join("Cargo.toml"), &mut fingerprint)?;
        hash_marker(&markers.target.join("CACHEDIR.TAG"), &mut fingerprint)?;
        hash_marker(&profile.join(".cargo-lock"), &mut fingerprint)?;
        if kind == Kind::CargoArtifact {
            use std::io::Read;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("invalid artifact name")?;
            ensure!(
                artifact_name(name) && root.nlink() == 1 && root.mode() & 0o111 == 0,
                "unsafe dependency artifact"
            );
            let companion = artifact_companion(path).context("missing dep-info")?;
            hash_marker(&companion, &mut fingerprint)?;
            let dep_info = companion.symlink_metadata()?;
            ensure!(dep_info.len() <= 2 * 1024 * 1024, "dep-info too large");
            use std::os::unix::fs::OpenOptionsExt;
            let dep_file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&companion)?;
            let opened = dep_file.metadata()?;
            ensure!(
                opened.dev() == dep_info.dev() && opened.ino() == dep_info.ino(),
                "dep-info changed"
            );
            let mut dep_bytes = Vec::new();
            dep_file
                .take(2 * 1024 * 1024 + 1)
                .read_to_end(&mut dep_bytes)?;
            ensure!(
                dep_bytes.len() <= 2 * 1024 * 1024
                    && dep_bytes.split(|b| *b == b'\n').any(|line| line
                        .strip_prefix(path.as_os_str().as_encoded_bytes())
                        .is_some_and(|tail| tail.starts_with(b":"))),
                "dep-info does not identify artifact"
            );
            hash_marker(&companion, &mut fingerprint)?;
            let mut header = [0u8; 8];
            let mut file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?;
            let opened = file.metadata()?;
            ensure!(
                opened.dev() == root.dev() && opened.ino() == root.ino(),
                "artifact changed"
            );
            file.read_exact(&mut header)?;
            ensure!(
                if name.ends_with(".rlib") {
                    &header == b"!<arch>\n"
                } else {
                    header.starts_with(b"rust\0\0\0")
                },
                "unrecognized dependency header"
            );
        }
    }
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    for entry in WalkDir::new(path)
        .follow_root_links(false)
        .same_file_system(true)
        .sort_by_file_name()
    {
        let entry = entry?;
        let meta = entry.metadata()?;
        ensure!(meta.dev() == root.dev(), "nested mount");
        entry.path().hash(&mut fingerprint);
        (
            meta.ino(),
            meta.mode(),
            meta.uid(),
            meta.nlink(),
            meta.len(),
            meta.blocks(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec(),
        )
            .hash(&mut fingerprint);
        cache.newest = cache.newest.max(meta.mtime()).max(meta.ctime());
        cache.entries += 1;
        cache.verified &= meta.uid() == uid && (meta.is_dir() || meta.is_file());
        if entry.depth() != 0 && cache.verified {
            cache.verified = entry
                .file_name()
                .to_str()
                .is_some_and(|name| recognized(kind, entry.depth(), meta.is_dir(), name));
        }
        if meta.is_file() {
            if kind.report_only() && kind != Kind::ObservedIncremental {
                if meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino())) {
                    cache.bytes += meta.blocks() * 512;
                }
                if meta.nlink() > 1 {
                    cache.external_links = true;
                }
                continue;
            }
            if meta.nlink() > 1 {
                let count = links.entry(meta.ino()).or_insert(meta.nlink());
                *count = count
                    .checked_sub(1)
                    .context("hard links changed during scan")?;
                if *count != 0 {
                    continue;
                }
            }
            cache.bytes += meta.blocks() * 512;
        }
    }
    cache.external_links |= links.values().any(|&remaining| remaining != 0);
    cache.verified &= !cache.external_links;
    cache.fingerprint = fingerprint.finish();
    seen.committed = true;
    Ok(cache)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cargo_fixtures;
