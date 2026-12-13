//! End-to-end safety checks using only disposable, offline Cargo projects.
use super::*;
use crate::decision::{Decision, DecisionContext, DecisionModel, Risk, Verdict};
use crate::{Actions, Mode, execute_candidate_traced, lock};
use std::cell::Cell;
use std::io::Write;
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    home: PathBuf,
    project: PathBuf,
    target: PathBuf,
}
impl Fixture {
    fn new() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().canonicalize()?;
        let project = home.join("dev/project");
        fs::create_dir_all(project.join("src"))?;
        fs::write(
            project.join("Cargo.toml"),
            "[workspace]\nmembers = [\".\"]\nresolver = \"2\"\n[package]\nname = \"fixture_app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )?;
        fs::write(
            project.join("src/main.rs"),
            "fn main() { println!(\"fixture works\"); }\n",
        )?;
        let target = project.join("target");
        let fixture = Self {
            _temp: temp,
            home,
            project,
            target,
        };
        fixture.run_cargo("check", &fixture.target)?;
        Ok(fixture)
    }
    fn build(&self, target: &Path) -> Result<()> {
        self.run_cargo("build", target)
    }
    fn run_cargo(&self, command: &str, target: &Path) -> Result<()> {
        let output = Command::new(env!("CARGO"))
            .current_dir(&self.project)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env("CARGO_INCREMENTAL", "1")
            .args([command, "--offline", "--target-dir"])
            .arg(target)
            .output()?;
        ensure!(
            output.status.success(),
            "fixture build failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }
    fn snapshot(&self, path: &Path, config: &DiscoveryConfig) -> Result<(Cache, &'static str)> {
        let (candidates, _) = discover_with_config(&self.home, "dev", config)?;
        let candidate = candidates
            .get(path)
            .context("real Cargo output was not discovered")?;
        Ok((
            measure_candidate(path, candidate, &mut HashSet::new())?,
            candidate.source,
        ))
    }
}

struct Fake<'a> {
    expected: &'a Path,
    destination: &'a Path,
    calls: Cell<usize>,
    moves: Cell<usize>,
    verdict: Verdict,
    change: Option<&'a Path>,
}
impl DecisionModel for Fake<'_> {
    fn decide(&self, _: &DecisionContext) -> Result<Decision> {
        self.calls.set(self.calls.get() + 1);
        if let Some(path) = self.change {
            fs::write(path, "changed after review began")?;
        }
        Ok(Decision {
            decision: self.verdict,
            risk: Risk::Low,
            reason: "disposable fixture".into(),
            requires_human_review: false,
        })
    }
}
impl Actions for Fake<'_> {
    fn confirm(&self, _: &Cache) -> Result<bool> {
        Ok(true)
    }
    fn trash(&self, cache: &Cache) -> Result<()> {
        ensure!(
            cache.path == self.expected && cache.kind == Kind::RustIncremental,
            "unexpected cleanup path"
        );
        ensure!(!self.destination.exists(), "fixture sink already occupied");
        fs::rename(&cache.path, self.destination)?;
        self.moves.set(self.moves.get() + 1);
        Ok(())
    }
}
fn act(cache: &Cache, source: &str, fake: &Fake<'_>) -> (String, String, String, bool) {
    execute_candidate_traced(
        cache,
        cache.newest,
        Mode::Report,
        fake,
        fake,
        &Cell::new("not attempted"),
        (true, source),
    )
}

#[test]
fn real_cargo_incremental_cleanup_revalidates_and_rebuilds() -> Result<()> {
    let fixture = Fixture::new()?;
    let incremental = fixture.target.join("debug/incremental");
    let (initial, _) = fixture.snapshot(&incremental, &DiscoveryConfig::default())?;
    assert!(
        initial.verified && !initial.external_links,
        "real cargo check cache should be eligible by layout: {initial:?}"
    );
    let binary_target = fixture.home.join("binary-target");
    fixture.build(&binary_target)?;
    // Keep the Cargo-generated files intact. Padding in a recognized session object makes
    // the safety threshold reachable without consuming 100 MiB of source or dependencies.
    let session = fs::read_dir(&incremental)?
        .next()
        .context("no crate session")??
        .path();
    let session = fs::read_dir(session)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .context("no completed incremental session")?;
    let padding = session.join("fixture-padding.o");
    let mut file = fs::File::create(&padding)?;
    let chunk = vec![0x5au8; 1024 * 1024];
    for _ in 0..101 {
        file.write_all(&chunk)?;
    }
    file.sync_all()?;
    drop(file);
    let (cache, source) = fixture.snapshot(&incremental, &DiscoveryConfig::default())?;
    assert!(cache.verified && cache.bytes >= 100 * MIB, "{cache:?}");
    let destination = fixture.home.join("disposable-moved-incremental");
    let fake = |verdict, change| Fake {
        expected: &incremental,
        destination: &destination,
        calls: Cell::new(0),
        moves: Cell::new(0),
        verdict,
        change,
    };

    let held = lock(&fixture.target.join("debug/.cargo-lock"), false)?;
    let judge = fake(Verdict::Approve, None);
    let result = act(&cache, source, &judge);
    assert_eq!(result.0, "reject");
    assert!(result.1.contains("build lock unavailable"));
    assert_eq!(judge.calls.get(), 0);
    drop(held);

    let judge = fake(Verdict::Reject, None);
    assert_eq!(act(&cache, source, &judge).0, "reject");
    assert_eq!((judge.calls.get(), judge.moves.get()), (1, 0));

    let unexpected = incremental.join("user-notes.txt");
    let judge = fake(Verdict::Approve, Some(&unexpected));
    let changed = act(&cache, source, &judge);
    assert_eq!(changed.0, "reject");
    assert!(changed.1.contains("changed"));
    assert_eq!(judge.moves.get(), 0);
    let (mixed, _) = fixture.snapshot(&incremental, &DiscoveryConfig::default())?;
    assert!(!mixed.verified && mixed.decide(mixed.newest).is_err());
    fs::remove_file(&unexpected)?;

    let linked = fixture.home.join("protected-hardlink");
    fs::hard_link(session.join("dep-graph.bin"), &linked)?;
    let (linked_cache, _) = fixture.snapshot(&incremental, &DiscoveryConfig::default())?;
    assert!(linked_cache.external_links && linked_cache.bytes >= 100 * MIB);
    assert!(
        linked_cache
            .decide(linked_cache.newest)
            .unwrap_err()
            .to_string()
            .contains("hard links")
    );
    fs::remove_file(&linked)?;

    let (fresh, source) = fixture.snapshot(&incremental, &DiscoveryConfig::default())?;
    let protected_paths = [
        fixture.project.join("Cargo.toml"),
        fixture.project.join("Cargo.lock"),
        fixture.project.join("src/main.rs"),
        binary_target.join("debug/fixture_app"),
        fixture.target.join("CACHEDIR.TAG"),
    ];
    let protected: Vec<_> = protected_paths
        .iter()
        .map(fs::read)
        .collect::<std::io::Result<_>>()?;
    let judge = fake(Verdict::Approve, None);
    let moved = act(&fresh, source, &judge);
    assert_eq!(moved.2, "moved to Trash", "{moved:?}");
    assert_eq!((judge.calls.get(), judge.moves.get()), (1, 1));
    assert!(!incremental.exists() && destination.is_dir());
    for (path, contents) in protected_paths.iter().zip(&protected) {
        assert_eq!(&fs::read(path)?, contents);
    }
    // Force a real recompilation rather than accepting Cargo's fresh-artifact fast path.
    fs::write(
        fixture.project.join("src/main.rs"),
        "fn main() { println!(\"fixture works\"); }\n// rebuild\n",
    )?;
    fixture.build(&fixture.target)?;
    let output = Command::new(fixture.target.join("debug/fixture_app")).output()?;
    assert!(output.status.success());
    assert_eq!(output.stdout, b"fixture works\n");
    assert!(incremental.is_dir());
    Ok(())
}

#[test]
fn real_cargo_custom_target_has_explicit_provenance() -> Result<()> {
    let fixture = Fixture::new()?;
    let target = fixture.home.join("custom-target");
    fixture.build(&target)?;
    let path = target.join("debug/incremental");
    let config = DiscoveryConfig {
        worktree_roots: vec![],
        cargo_targets: vec![TargetMapping {
            project: "dev/project".into(),
            target: "custom-target".into(),
        }],
    };
    let (cache, source) = fixture.snapshot(&path, &config)?;
    assert_eq!(source, "custom Cargo target");
    assert_eq!(cache.kind, Kind::ObservedIncremental);
    assert!(
        cache
            .cargo
            .as_ref()
            .is_some_and(|c| c.project == fixture.project && c.target == target)
    );
    if cache.external_links {
        assert!(!cache.verified && cache.decide(cache.newest).is_err());
    }

    Ok(())
}
