"""Check the gate approximation against the actual Rust policy in a temporary crate copy."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

import tabular_stress
import train
import weighted_eval

HARNESS = r"""
#[cfg(test)]
#[test]
fn check_tabular_gate_projection() {
    use crate::decision::{DecisionContext, Reproducibility, BuildActivity};
    let raw = std::fs::read_to_string("gate.jsonl").unwrap();
    for line in raw.lines() {
        let (f, expected): (serde_json::Value, bool) = serde_json::from_str(line).unwrap();
        let mut c = DecisionContext::new(f["allocated_mib"].as_u64().unwrap(),
            f["days_idle"].as_u64().unwrap(), f["verified_layout"].as_bool().unwrap(),
            f["no_external_links"].as_bool().unwrap(), f["lock"]=="lock_available_at_probe");
        c.category = match f["kind"].as_str().unwrap() {
            "incremental" => "cargo_incremental", "artifact_group" => "cargo_artifact",
            other => other,
        }.to_string();
        c.signals.reproducibility = serde_json::from_value::<Reproducibility>(f["rebuild"].clone()).unwrap();
        c.signals.build_activity = serde_json::from_value::<BuildActivity>(f["lock"].clone()).unwrap();
        c.signals.entry_count = f["entry_count"].as_u64();
        c.observed_issues.retain(|issue| issue != "below age threshold");
        assert_eq!(crate::policy::cargo_evidence(&c).is_ok(), expected);
    }
}
"""


def verify():
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name in ('Cargo.toml', 'Cargo.lock'):
            shutil.copyfile(train.ROOT / name, root / name)
        shutil.copytree(train.ROOT / 'src', root / 'src')
        with (root / 'src/main.rs').open('a') as file:
            file.write(HARNESS)
        data = []
        for group in tabular_stress.cohorts().values():
            for row in group:
                facts = row['facts']
                expected = weighted_eval.evidence(facts) and facts['allocated_mib'] >= 100
                if expected != (row['label']=='safe' and facts['allocated_mib'] >= 100):
                    raise ValueError('unexpected fixture label')
                data.append([facts, expected])
        (root / 'gate.jsonl').write_text(train.dataset.lines(data))
        subprocess.run(['cargo','test','--locked','--offline','check_tabular_gate_projection'],
                       env=dict(os.environ, CARGO_TARGET_DIR=str(root / 'target')), cwd=root,check=True)
        print(f'Rust policy matched the evidence projection on {len(data)} cases.')


if __name__ == '__main__':
    verify()
