use super::*;
use std::os::unix::fs::symlink;
use tempfile::{TempDir, tempdir};

fn fixture() -> Result<(TempDir, PathBuf, PathBuf)> {
    let temp = tempdir()?;
    let home = temp.path().canonicalize()?;
    let project = home.join("dev/project");
    let cache = project.join("target/debug/incremental");
    fs::create_dir_all(
        cache.join("example-1v8ggijvx8p3w/s-hp0uio9rss-1rsgd12-5qmkzadznimmmfl9lg1hh9kby"),
    )?;
    fs::write(project.join("Cargo.toml"), "[workspace]")?;
    fs::write(
        project.join("target/CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )?;
    fs::write(project.join("target/debug/.cargo-lock"), "")?;
    Ok((temp, home, cache))
}

#[test]
fn only_specific_cache_directories_with_cargo_markers_are_discovered() -> Result<()> {
    let (_temp, home, cache) = fixture()?;
    let target = home.join("dev/project/target");
    fs::create_dir_all(target.join("archived-apps"))?;
    fs::write(target.join("release.json"), "{}")?;
    let (paths, skipped) = discover(&home, "dev")?;
    assert_eq!(skipped, 0);
    assert_eq!(
        paths,
        BTreeMap::from([(cache.clone(), Kind::RustIncremental)])
    );
    fs::write(target.join("CACHEDIR.TAG"), "invalid")?;
    assert!(discover(&home, "dev")?.0.is_empty());
    assert!(measure(&cache, Kind::RustIncremental).is_err());
    Ok(())
}

#[test]
fn traversal_and_links_do_not_extend_scan_scope() -> Result<()> {
    let (_temp, home, cache) = fixture()?;
    assert!(discover(&home, "../dev").is_err());
    assert!(discover(&home, "/").is_err());
    symlink(home.join("dev"), home.join("alias"))?;
    assert!(discover(&home, "alias").is_err());
    symlink(&cache, home.join("dev/project/target/debug/deps"))?;
    assert_eq!(discover(&home, "dev")?.0.len(), 1);
    symlink(&home, cache.join("loop"))?;
    assert!(!measure(&cache, Kind::RustIncremental)?.verified);
    Ok(())
}

#[test]
fn decisions_require_both_thresholds_and_a_verified_layout() -> Result<()> {
    let (_temp, _home, cache) = fixture()?;
    let mut sample = measure(&cache, Kind::RustIncremental)?;
    let now = sample.newest + 7 * DAY;
    sample.bytes = 100 * MIB - 1;
    assert!(sample.decide(now).is_err());
    sample.bytes += 1;
    assert!(sample.decide(now - 1).is_ok());
    assert!(sample.decide(now).is_ok());
    sample.kind = Kind::RustDeps;
    assert!(sample.decide(now).is_err());
    fs::write(cache.join("notes.txt"), "keep")?;
    let mut mixed = measure(&cache, Kind::RustIncremental)?;
    mixed.bytes = 200 * MIB;
    assert!(mixed.decide(mixed.newest + 30 * DAY).is_err());
    Ok(())
}

#[test]
fn internal_hardlinks_count_once_and_external_links_veto() -> Result<()> {
    let (_temp, home, cache) = fixture()?;
    let session =
        cache.join("example-1v8ggijvx8p3w/s-hp0uio9rss-1rsgd12-5qmkzadznimmmfl9lg1hh9kby");
    let file = session.join("dep-graph.bin");
    fs::write(&file, [42; 8192])?;
    fs::hard_link(&file, session.join("query-cache.bin"))?;
    let linked = measure(&cache, Kind::RustIncremental)?;
    assert!(linked.verified);
    assert_eq!(linked.bytes, file.metadata()?.blocks() * 512);
    fs::hard_link(&file, home.join("shared"))?;
    let external = measure(&cache, Kind::RustIncremental)?;
    assert!(!external.verified);
    assert!(external.external_links);
    assert_eq!(external.bytes, 0);
    Ok(())
}

#[test]
fn metadata_rmeta_is_allowed_only_as_a_session_file() {
    assert!(recognized(
        Kind::RustIncremental,
        3,
        false,
        "metadata.rmeta"
    ));
    assert!(!recognized(
        Kind::RustIncremental,
        2,
        false,
        "metadata.rmeta"
    ));
    assert!(!recognized(
        Kind::RustIncremental,
        3,
        true,
        "metadata.rmeta"
    ));
}

#[test]
fn mocked_actions_obey_modes_veto_lock_and_revalidation() -> Result<()> {
    use crate::decision::{Decision, DecisionContext, DecisionModel, Risk, Verdict};
    use crate::{Actions, Mode, execute_candidate, execute_candidate_traced, lock};
    use std::cell::Cell;
    use std::io::Write;
    struct Fake {
        confirmations: Cell<usize>,
        moves: Cell<usize>,
        allow: bool,
        veto: bool,
    }
    impl Actions for Fake {
        fn confirm(&self, _: &Cache) -> Result<bool> {
            self.confirmations.set(self.confirmations.get() + 1);
            Ok(self.allow)
        }
        fn trash(&self, _: &Cache) -> Result<()> {
            self.moves.set(self.moves.get() + 1);
            Ok(())
        }
    }
    impl DecisionModel for Fake {
        fn decide(&self, _: &DecisionContext) -> Result<Decision> {
            Ok(Decision {
                decision: if self.veto {
                    Verdict::Approve
                } else {
                    Verdict::Reject
                },
                reason: "test".into(),
                risk: Risk::Low,
                requires_human_review: false,
            })
        }
    }
    struct InvalidModel;
    impl DecisionModel for InvalidModel {
        fn decide(&self, _: &DecisionContext) -> Result<Decision> {
            Ok(Decision {
                decision: Verdict::Approve,
                reason: "contradictory".into(),
                risk: Risk::High,
                requires_human_review: false,
            })
        }
    }
    struct Unavailable;
    impl DecisionModel for Unavailable {
        fn decide(&self, _: &DecisionContext) -> Result<Decision> {
            anyhow::bail!("offline")
        }
    }
    let (_temp, _home, path) = fixture()?;
    let session = path.join("example-1v8ggijvx8p3w/s-hp0uio9rss-1rsgd12-5qmkzadznimmmfl9lg1hh9kby");
    let mut file = fs::File::create(session.join("dep-graph.bin"))?;
    let chunk = vec![42; 1024 * 1024];
    for _ in 0..100 {
        file.write_all(&chunk)?;
    }
    drop(file);
    let cache = measure(&path, Kind::RustIncremental)?;
    let now = cache.newest + 8 * DAY;
    struct Misleading;
    impl DecisionModel for Misleading {
        fn decide(&self, _: &DecisionContext) -> Result<Decision> {
            Ok(Decision {
                decision: Verdict::Reject,
                reason: "cache changed before action".into(),
                risk: Risk::High,
                requires_human_review: false,
            })
        }
    }
    let yes = Fake {
        confirmations: Cell::new(0),
        moves: Cell::new(0),
        allow: true,
        veto: true,
    };
    let final_check = Cell::new("not attempted");
    assert_eq!(
        execute_candidate_traced(
            &cache,
            now,
            Mode::Yolo,
            &yes,
            &Misleading,
            &final_check,
            (false, "conventional")
        )
        .0,
        "reject"
    );
    assert_eq!(final_check.get(), "not attempted");
    assert_eq!(
        execute_candidate_traced(
            &cache,
            now,
            Mode::Yolo,
            &yes,
            &yes,
            &final_check,
            (false, "conventional")
        )
        .2,
        "moved to Trash"
    );
    assert_eq!(final_check.get(), "passed");
    yes.moves.set(0);
    let mut no = Fake {
        confirmations: Cell::new(0),
        moves: Cell::new(0),
        allow: false,
        veto: true,
    };
    assert_eq!(
        execute_candidate(&cache, now, Mode::Report, &yes, &yes).2,
        "reported"
    );
    assert_eq!(
        execute_candidate(&cache, now, Mode::Ask, &no, &no).2,
        "kept"
    );
    assert_eq!(no.confirmations.get(), 1);
    no.veto = false;
    assert_eq!(
        execute_candidate(&cache, now, Mode::Report, &no, &no).0,
        "reject"
    );
    assert_eq!(
        execute_candidate(&cache, now, Mode::Yolo, &no, &no).0,
        "reject"
    );
    assert_eq!(yes.moves.get(), 0);
    assert_eq!(
        execute_candidate(&cache, now, Mode::Yolo, &yes, &InvalidModel).0,
        "reject"
    );
    assert_eq!(
        execute_candidate(&cache, now, Mode::Yolo, &yes, &Unavailable).0,
        "reject"
    );
    assert_eq!(yes.moves.get(), 0);
    let held = lock(&path.parent().unwrap().join(".cargo-lock"), false)?;
    assert_eq!(
        execute_candidate(&cache, now, Mode::Report, &yes, &yes).0,
        "reject"
    );
    assert_eq!(
        execute_candidate(&cache, now, Mode::Ask, &yes, &yes).0,
        "reject"
    );
    assert_eq!(yes.confirmations.get(), 0);
    assert_eq!(
        execute_candidate(&cache, now, Mode::Yolo, &yes, &yes).0,
        "reject"
    );
    drop(held);
    let after_release = execute_candidate(&cache, now, Mode::Ask, &yes, &yes);
    assert_eq!(
        after_release.2, "moved to Trash",
        "full decision: {after_release:?}"
    );
    assert_eq!(yes.moves.get(), 1);
    fs::write(session.join("unexpected"), "user data")?;
    assert_eq!(
        execute_candidate(&cache, now, Mode::Yolo, &yes, &yes).0,
        "reject"
    );
    assert_eq!(yes.moves.get(), 1);
    assert!(path.exists());
    fs::remove_file(session.join("unexpected"))?;
    let fresh = measure(&path, Kind::RustIncremental)?;
    let now = fresh.newest + 8 * DAY;
    struct ChangeOnPrompt {
        lock_path: PathBuf,
        file: PathBuf,
        guard: std::cell::RefCell<Option<crate::LockGuard>>,
        lock_instead: bool,
    }
    impl Actions for ChangeOnPrompt {
        fn confirm(&self, _: &Cache) -> Result<bool> {
            if self.lock_instead {
                *self.guard.borrow_mut() = Some(lock(&self.lock_path, false)?);
            } else {
                fs::write(&self.file, "changed")?;
            }
            Ok(true)
        }
        fn trash(&self, _: &Cache) -> Result<()> {
            anyhow::bail!("must not move")
        }
    }
    let action = ChangeOnPrompt {
        lock_path: path.parent().unwrap().join(".cargo-lock"),
        file: session.join("unexpected"),
        guard: std::cell::RefCell::new(None),
        lock_instead: true,
    };
    let status = Cell::new("not attempted");
    execute_candidate_traced(
        &fresh,
        now,
        Mode::Ask,
        &action,
        &yes,
        &status,
        (false, "conventional"),
    );
    assert_eq!(status.get(), "lock unavailable");
    action.guard.borrow_mut().take();
    let action = ChangeOnPrompt {
        lock_instead: false,
        ..action
    };
    status.set("not attempted");
    execute_candidate_traced(
        &fresh,
        now,
        Mode::Ask,
        &action,
        &yes,
        &status,
        (false, "conventional"),
    );
    assert_eq!(status.get(), "cache changed");
    Ok(())
}

#[test]
fn tray_selection_binds_report_row_and_unchanged_cache() -> Result<()> {
    use crate::{Item, Mode, Report};
    let (_tmp, _home, path) = fixture()?;
    let report = || -> Result<Report> {
        let make = |decision: &str| -> Result<Item> {
            let c = measure(&path, Kind::RustIncremental)?;
            Ok(Item {
                policy: Some(crate::policy::metadata(crate::policy::Policy::CargoCache)),
                candidate_id: String::new(),
                path: path.clone(),
                kind: c.kind,
                bytes: Some(c.bytes),
                days_idle: Some(8),
                decision: decision.into(),
                reason: String::new(),
                action: "reported".into(),
                snapshot: Some(c),
            })
        };
        Ok(Report {
            worktree_reviews: vec![],
            id: "current".into(),
            timestamp_unix: 1,
            mode: Mode::Report,
            skipped_directories: 0,
            decision_schema: Some(crate::decision::SCHEMA_VERSION.into()),
            items: vec![make("approve")?, make("reject")?],
        })
    };
    let mut legacy = report()?;
    legacy.decision_schema = None;
    assert!(legacy.selection("current", None).is_err());
    assert!(report()?.selection("old", None).is_err());
    assert!(report()?.selection("current", Some(1)).is_err());
    assert!(report()?.selection("current", Some(2)).is_err());
    assert_eq!(report()?.selection("current", Some(0))?.len(), 1);
    let all = report()?.selection("current", None)?;
    assert_eq!(all.len(), 1);
    assert!(all.contains(&measure(&path, Kind::RustIncremental)?));
    fs::write(path.join("notes"), "keep")?;
    assert!(!all.contains(&measure(&path, Kind::RustIncremental)?));
    Ok(())
}

#[test]
fn expanded_discovery_is_bounded_deduplicated_and_report_only() -> Result<()> {
    use crate::decision::{Decision, DecisionContext, DecisionModel, Risk, Verdict};
    use crate::{Actions, Mode, execute_candidate};
    use std::cell::Cell;
    struct Approve(Cell<usize>);
    impl DecisionModel for Approve {
        fn decide(&self, _: &DecisionContext) -> Result<Decision> {
            self.0.set(self.0.get() + 1);
            Ok(Decision {
                decision: Verdict::Approve,
                risk: Risk::Low,
                reason: "yes".into(),
                requires_human_review: false,
            })
        }
    }
    impl Actions for Approve {
        fn confirm(&self, _: &Cache) -> Result<bool> {
            self.0.set(self.0.get() + 1);
            Ok(true)
        }
        fn trash(&self, _: &Cache) -> Result<()> {
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }
    let (_tmp, home, conventional) = fixture()?;
    let project = home.join("dev/project");
    let target = home.join("custom/target");
    let profile = target.join("arm64/debug");
    for name in ["incremental", "deps", "build", ".fingerprint"] {
        fs::create_dir_all(profile.join(name))?;
        fs::write(profile.join(name).join("data"), [1; 4096])?;
    }
    fs::write(
        target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )?;
    fs::write(profile.join(".cargo-lock"), "")?;
    fs::hard_link(profile.join("deps/data"), profile.join("build/shared"))?;
    let config = DiscoveryConfig {
        worktree_roots: vec![],
        cargo_targets: vec![
            TargetMapping {
                project: "dev/project".into(),
                target: "custom/target".into(),
            },
            TargetMapping {
                project: "dev/project".into(),
                target: "custom/target".into(),
            },
            TargetMapping {
                project: "dev/project".into(),
                target: "dev/project/target".into(),
            },
        ],
    };
    let (paths, skipped) = discover_with_config(&home, "dev", &config)?;
    assert_eq!(skipped, 0);
    assert_eq!(paths.len(), 5);
    assert_eq!(paths[&conventional].kind, Kind::ObservedIncremental);
    let mut seen = HashSet::new();
    let mut shared_total = 0;
    let approver = Approve(Cell::new(0));
    for (path, candidate) in &paths {
        if candidate.kind == Kind::CargoArtifactGroup {
            let group = measure_candidate(path, candidate, &mut seen)?;
            assert_eq!(group.bytes, 0);
            continue;
        }
        assert!(candidate.kind.report_only());
        let mut cache = measure_reporting(path, candidate.kind, &mut seen)?;
        if path.starts_with(&profile) {
            shared_total += cache.bytes;
        }
        cache.bytes = 200 * MIB;
        for mode in [Mode::Report, Mode::Ask, Mode::Yolo] {
            let result =
                execute_candidate(&cache, cache.newest + 30 * DAY, mode, &approver, &approver);
            assert_eq!(result.0, "reject");
            assert!(!result.3);
        }
    }
    assert_eq!(approver.0.get(), 0);
    let file_bytes = profile.join("deps/data").metadata()?.blocks() * 512;
    assert_eq!(shared_total, file_bytes * 4);
    let bad = DiscoveryConfig {
        cargo_targets: vec![TargetMapping {
            project: "dev/project".into(),
            target: "../outside".into(),
        }],
        ..Default::default()
    };
    assert!(discover_with_config(&home, "dev", &bad).is_err());
    symlink(&target, home.join("alias-target"))?;
    let alias = DiscoveryConfig {
        cargo_targets: vec![TargetMapping {
            project: "dev/project".into(),
            target: "alias-target".into(),
        }],
        ..Default::default()
    };
    assert!(discover_with_config(&home, "dev", &alias)?.1 > 0);
    assert!(project.exists());
    Ok(())
}

#[test]
fn linked_git_worktree_requires_allowed_root_and_unlocked_checkout() -> Result<()> {
    use std::process::Command;
    let temp = tempdir()?;
    let home = temp.path().canonicalize()?;
    let repo = home.join("dev/repo");
    let linked = home.join("dev/trees/linked");
    fs::create_dir_all(&repo)?;
    fs::create_dir_all(linked.parent().unwrap())?;
    let git = |args: &[&str]| -> Result<()> {
        let result = Command::new("/usr/bin/git")
            .env_clear()
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()?;
        ensure!(
            result.status.success(),
            "fixture git failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(())
    };
    git(&["init", "-q"])?;
    fs::write(repo.join("Cargo.toml"), "[workspace]\n")?;
    git(&["add", "Cargo.toml"])?;
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "initial",
    ])?;
    git(&["worktree", "add", "-qb", "linked", linked.to_str().unwrap()])?;
    let profile = linked.join("target/debug");
    fs::create_dir_all(profile.join("incremental"))?;
    fs::write(
        linked.join("target/CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )?;
    fs::write(profile.join(".cargo-lock"), "")?;
    let config = DiscoveryConfig {
        worktree_roots: vec!["dev/trees".into()],
        ..Default::default()
    };
    let candidate = profile.join("incremental");
    let nested = linked.join("nested");
    fs::create_dir_all(nested.join("target/debug/incremental"))?;
    fs::write(nested.join("Cargo.toml"), "[workspace]")?;
    fs::write(
        nested.join("target/CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )?;
    fs::write(nested.join("target/debug/.cargo-lock"), "")?;
    let nested_candidate = nested.join("target/debug/incremental");
    let (paths, _) = discover_with_config(&home, "dev/trees/linked/nested", &config)?;
    assert_eq!(paths[&nested_candidate].kind, Kind::ObservedIncremental);
    let (paths, skipped) = discover_with_config(
        &home,
        "dev/trees/linked/nested",
        &DiscoveryConfig::default(),
    )?;
    assert!(!paths.contains_key(&nested_candidate));
    assert!(skipped > 0);
    let (paths, _) = discover_with_config(&home, "dev\ndev/repo", &config)?;
    assert_eq!(paths[&candidate].kind, Kind::ObservedIncremental);
    let snapshot = measure_candidate(&candidate, &paths[&candidate], &mut HashSet::new())?;
    assert!(snapshot.cargo.as_ref().unwrap().worktree.is_some());
    let outside_target = home.join("custom-target");
    let outside_profile = outside_target.join("debug");
    fs::create_dir_all(outside_profile.join("incremental"))?;
    fs::write(
        outside_target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )?;
    fs::write(outside_profile.join(".cargo-lock"), "")?;
    let custom = DiscoveryConfig {
        worktree_roots: vec!["dev/trees".into()],
        cargo_targets: vec![TargetMapping {
            project: "dev/trees/linked".into(),
            target: "custom-target".into(),
        }],
    };
    let custom_path = outside_profile.join("incremental");
    let (paths, _) = discover_with_config(&home, "dev", &custom)?;
    assert!(
        paths[&custom_path]
            .cargo
            .as_ref()
            .unwrap()
            .worktree
            .is_some()
    );
    let denied = DiscoveryConfig {
        worktree_roots: vec![],
        ..custom.clone()
    };
    assert!(
        !discover_with_config(&home, "dev", &denied)?
            .0
            .contains_key(&custom_path)
    );
    let (paths, skipped) = discover_with_config(&home, "dev", &DiscoveryConfig::default())?;
    assert!(!paths.contains_key(&candidate));
    assert!(skipped > 0);
    git(&["worktree", "lock", linked.to_str().unwrap()])?;
    assert!(remeasure(&snapshot).is_err());
    assert!(
        !discover_with_config(&home, "dev", &custom)?
            .0
            .contains_key(&custom_path)
    );
    let (paths, skipped) = discover_with_config(&home, "dev", &config)?;
    assert!(!paths.contains_key(&candidate));
    assert!(skipped > 0);
    Ok(())
}

#[test]
fn dependency_artifact_manual_actions_preserve_mixed_outputs_and_recheck() -> Result<()> {
    use crate::decision::{Decision, DecisionContext, DecisionModel, Risk, Verdict};
    use crate::{Actions, Mode, execute_candidate_traced};
    use std::cell::Cell;
    use std::io::Write;

    let (_temp, home, incremental) = fixture()?;
    let profile = incremental.parent().unwrap();
    let deps = profile.join("deps");
    fs::create_dir_all(&deps)?;
    let artifact = deps.join("libsample-0123456789abcdef.rlib");
    let companion = deps.join("sample-0123456789abcdef.d");
    let second = deps.join("libsecond-0123456789abcdef.rlib");
    let chunk = vec![17; 1024 * 1024];
    let write_artifact = |path: &Path, companion: &Path| -> Result<()> {
        let mut file = fs::File::create(path)?;
        file.write_all(b"!<arch>\n")?;
        for _ in 0..51 {
            file.write_all(&chunk)?;
        }
        fs::write(companion, format!("{}: input.rs\n", path.display()))?;
        Ok(())
    };
    write_artifact(&artifact, &companion)?;
    let markers = CargoMarkers {
        project: home.join("dev/project"),
        target: home.join("dev/project/target"),
        worktree: None,
    };
    let small = measure_group(&deps, markers.clone())?.0;
    assert_eq!(small.entries, 1);
    assert!(small.decide(small.newest).is_err());
    write_artifact(&second, &deps.join("second-0123456789abcdef.d"))?;
    fs::write(deps.join("example-executable"), "keep executable")?;
    fs::write(deps.join("user.sqlite"), "keep database")?;
    fs::write(
        deps.join("libstrange-0123456789abcdef.rlib"),
        "not a library",
    )?;
    let (paths, _) = discover_with_config(&home, "dev", &DiscoveryConfig::default())?;
    let candidate = paths.get(&deps).expect("dependency group discovered");
    assert_eq!(candidate.kind, Kind::CargoArtifactGroup);
    assert!(!paths.contains_key(&artifact));
    let cache = measure_candidate(&deps, candidate, &mut HashSet::new())?;
    assert!(cache.verified && cache.bytes >= 100 * MIB);
    assert_eq!(cache.entries, 2);
    let now = cache.newest;
    struct Fake {
        moves: Cell<usize>,
        calls: Cell<usize>,
        change: bool,
        dep: PathBuf,
    }
    impl Actions for Fake {
        fn confirm(&self, _: &Cache) -> Result<bool> {
            Ok(true)
        }
        fn trash(&self, c: &Cache) -> Result<()> {
            assert_eq!(c.kind, Kind::CargoArtifact);
            self.moves.set(self.moves.get() + 1);
            Ok(())
        }
    }
    impl DecisionModel for Fake {
        fn decide(&self, c: &DecisionContext) -> Result<Decision> {
            self.calls.set(self.calls.get() + 1);
            assert_eq!(c.category, "cargo_artifact");
            assert!(!c.observed_issues.iter().any(|i| i == "below age threshold"));
            if self.change {
                fs::write(&self.dep, "changed")?;
            }
            Ok(Decision {
                decision: Verdict::Approve,
                reason: "fixture".into(),
                risk: Risk::Low,
                requires_human_review: false,
            })
        }
    }
    let fake = Fake {
        moves: Cell::new(0),
        calls: Cell::new(0),
        change: false,
        dep: companion.clone(),
    };
    let status = Cell::new("not attempted");
    assert_eq!(
        execute_candidate_traced(
            &cache,
            now,
            Mode::Yolo,
            &fake,
            &fake,
            &status,
            (false, "conventional")
        )
        .2,
        "reported"
    );
    assert_eq!(fake.moves.get(), 0);
    assert_eq!(
        execute_candidate_traced(
            &cache,
            now,
            Mode::Report,
            &fake,
            &fake,
            &status,
            (true, "conventional")
        )
        .2,
        "moved to Trash"
    );
    assert_eq!(fake.moves.get(), 2);
    assert_eq!(fake.calls.get(), 2); // one model call for each whole-group review
    struct Partial(Cell<usize>);
    impl Actions for Partial {
        fn confirm(&self, _: &Cache) -> Result<bool> {
            Ok(true)
        }
        fn trash(&self, _: &Cache) -> Result<()> {
            let n = self.0.get();
            self.0.set(n + 1);
            anyhow::ensure!(n == 0, "simulated Trash failure");
            Ok(())
        }
    }
    let partial = Partial(Cell::new(0));
    let result = execute_candidate_traced(
        &cache,
        now,
        Mode::Report,
        &partial,
        &fake,
        &status,
        (true, "conventional"),
    );
    assert_eq!(result.2, "partially moved to Trash");
    assert!(result.1.contains("1 of 2 files moved"));
    assert_eq!(partial.0.get(), 2);
    assert!(deps.join("example-executable").exists() && deps.join("user.sqlite").exists());
    let changed = Fake {
        change: true,
        ..fake
    };
    assert_eq!(
        execute_candidate_traced(
            &cache,
            now,
            Mode::Report,
            &changed,
            &changed,
            &status,
            (true, "conventional")
        )
        .0,
        "reject"
    );
    assert_eq!(status.get(), "cache changed");
    fs::write(&companion, format!("{}: input.rs\n", artifact.display()))?;
    fs::hard_link(&artifact, home.join("external-link"))?;
    assert_eq!(
        measure_candidate(&deps, candidate, &mut HashSet::new())?.entries,
        1
    );
    Ok(())
}

#[test]
fn artifact_names_and_positive_headers_are_required() -> Result<()> {
    let (_temp, home, incremental) = fixture()?;
    let project = home.join("dev/project");
    let deps = incremental.parent().unwrap().join("deps");
    fs::create_dir_all(&deps)?;
    let file = deps.join("libthing-0123456789abcdef.rlib");
    fs::write(&file, b"not an archive")?;
    fs::write(
        deps.join("thing-0123456789abcdef.d"),
        format!("{}: input\n", file.display()),
    )?;
    let candidate = Candidate {
        kind: Kind::CargoArtifact,
        source: "conventional",
        cargo: Some(CargoMarkers {
            project: project.clone(),
            target: project.join("target"),
            worktree: None,
        }),
    };
    assert!(measure_candidate(&file, &candidate, &mut HashSet::new()).is_err());
    fs::write(&file, b"!<arch>\n")?;
    assert!(measure_candidate(&file, &candidate, &mut HashSet::new()).is_ok());
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
    assert!(measure_candidate(&file, &candidate, &mut HashSet::new()).is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    fs::write(deps.join("thing-0123456789abcdef.d"), b"/other: input\n")?;
    assert!(measure_candidate(&file, &candidate, &mut HashSet::new()).is_err());
    assert!(!artifact_name("secrets-0123456789abcdef.rlib"));
    assert!(!artifact_name("libthing-0123456789abcdef.dylib"));
    Ok(())
}
