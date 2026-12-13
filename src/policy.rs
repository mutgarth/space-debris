//! Immutable built-in policy registry. A model cannot grant execution rights.
use crate::{Mode, scan::Kind};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    CargoCache,
    GitWorktree,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Permissions {
    pub shadow: bool,
    pub manual: bool,
    pub automatic: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    pub id: &'static str,
    pub version: &'static str,
    pub origin: &'static str,
    pub permissions: Permissions,
}
pub fn definition(policy: Policy) -> &'static Definition {
    static CARGO: Definition = Definition {
        id: "cargo-cache",
        version: "2",
        origin: "builtin",
        permissions: Permissions {
            shadow: true,
            manual: true,
            automatic: true,
        },
    };
    static GIT: Definition = Definition {
        id: "git-worktree",
        version: "1",
        origin: "builtin",
        permissions: Permissions {
            shadow: true,
            manual: false,
            automatic: false,
        },
    };
    match policy {
        Policy::CargoCache => &CARGO,
        Policy::GitWorktree => &GIT,
    }
}
/// This local check can only veto a request. Passing it still requires model
/// approval, mode authorization and a fresh filesystem check under Cargo's lock.
pub fn cargo_evidence(c: &crate::decision::DecisionContext) -> Result<(), &'static str> {
    use crate::decision::{BuildActivity, Reproducibility};
    if !c.verified_layout || !c.no_external_links {
        return Err("unverified layout or shared files");
    }
    if !c.build_lock_available || c.signals.build_activity != BuildActivity::LockAvailableAtProbe {
        return Err("missing or inconsistent build lock evidence");
    }
    if !matches!(
        (c.category.as_str(), &c.signals.reproducibility),
        ("cargo_incremental", Reproducibility::RecognizedIncremental)
            | ("cargo_artifact", Reproducibility::RecognizedArtifact)
    ) {
        return Err("unknown or conflicting Cargo rebuild evidence");
    }
    if !matches!(c.signals.entry_count, Some(1..)) {
        return Err("missing or empty Cargo output count");
    }
    if c.allocated_mib < 100 || !c.meets_min_size || !c.observed_issues.is_empty() {
        return Err("insufficient size or unresolved safety issues");
    }
    Ok(())
}

pub fn cargo_manual_only(mode: Mode, manual: bool, kind: Kind, source: &str, days: u64) -> bool {
    !manual
        && mode != Mode::Report
        && (kind != Kind::RustIncremental || source != "conventional" || days < 7)
}
pub fn permits_execution(policy: Policy, manual: bool) -> bool {
    let p = definition(policy).permissions;
    if manual { p.manual } else { p.automatic }
}
pub fn cargo_can_move(manual: bool, mode: Mode, kind: Kind, source: &str, days: u64) -> bool {
    if !matches!(
        kind,
        Kind::RustIncremental | Kind::ObservedIncremental | Kind::CargoArtifactGroup
    ) {
        return false;
    }
    if manual {
        return permits_execution(Policy::CargoCache, true);
    }
    mode != Mode::Report
        && permits_execution(Policy::CargoCache, false)
        && !cargo_manual_only(mode, false, kind, source, days)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_requires_complete_matching_signals() {
        use crate::decision::{BuildActivity, DecisionContext, Reproducibility};
        let mut c = DecisionContext::new(100, 7, true, true, true);
        assert!(cargo_evidence(&c).is_err());
        c.signals.entry_count = Some(0);
        assert!(cargo_evidence(&c).is_err());
        c.signals.entry_count = Some(1);
        assert!(cargo_evidence(&c).is_ok());
        c.category = "cargo_artifact".into();
        assert!(cargo_evidence(&c).is_err());
        c.signals.reproducibility = Reproducibility::RecognizedArtifact;
        assert!(cargo_evidence(&c).is_ok());
        c.signals.build_activity = BuildActivity::Unknown;
        assert!(cargo_evidence(&c).is_err());
        c.signals.build_activity = BuildActivity::LockAvailableAtProbe;
        c.no_external_links = false;
        assert!(cargo_evidence(&c).is_err());
        c.no_external_links = true;
        c.allocated_mib = 99;
        assert!(cargo_evidence(&c).is_err());
        c.allocated_mib = 100;
        c.observed_issues.push("unexpected evidence".into());
        assert!(cargo_evidence(&c).is_err());
    }

    #[test]
    fn worktree_policy_never_grants_execution() {
        let p = definition(Policy::GitWorktree);
        assert_eq!(
            (p.id, p.version, p.origin),
            ("git-worktree", "1", "builtin")
        );
        assert!(p.permissions.shadow);
        assert!(!permits_execution(Policy::GitWorktree, true));
        assert!(!permits_execution(Policy::GitWorktree, false));
        for mode in [Mode::Report, Mode::Ask, Mode::Yolo] {
            for kind in [
                Kind::RustIncremental,
                Kind::ObservedIncremental,
                Kind::CargoArtifactGroup,
                Kind::CargoBuild,
            ] {
                let allowed = cargo_can_move(false, mode, kind, "conventional", 30);
                assert_eq!(
                    allowed,
                    mode != Mode::Report && kind == Kind::RustIncremental
                );
            }
        }
        assert!(!cargo_can_move(
            false,
            Mode::Yolo,
            Kind::RustIncremental,
            "custom Cargo target",
            30
        ));
        assert!(!cargo_can_move(
            false,
            Mode::Yolo,
            Kind::RustIncremental,
            "conventional",
            6
        ));
        assert!(cargo_can_move(
            true,
            Mode::Report,
            Kind::CargoArtifactGroup,
            "custom Cargo target",
            0
        ));
        assert!(!cargo_can_move(
            true,
            Mode::Report,
            Kind::CargoBuild,
            "conventional",
            30
        ));
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub id: String,
    pub version: String,
    pub origin: String,
    pub permissions: Permissions,
}
pub fn metadata(policy: Policy) -> Metadata {
    let d = definition(policy);
    Metadata {
        id: d.id.into(),
        version: d.version.into(),
        origin: d.origin.into(),
        permissions: d.permissions,
    }
}

pub fn cargo_metadata(kind: Kind) -> Option<Metadata> {
    matches!(
        kind,
        Kind::RustIncremental
            | Kind::RustDeps
            | Kind::CargoArtifact
            | Kind::CargoArtifactGroup
            | Kind::ObservedIncremental
            | Kind::ObservedDeps
            | Kind::CargoBuild
            | Kind::CargoFingerprint
    )
    .then(|| metadata(Policy::CargoCache))
}
