import json
from pathlib import Path
import tempfile
import unittest
import subprocess
import sys
import dataset as ds
import baseline


class DatasetTest(unittest.TestCase):
    def setUp(self):
        self.rows = ds.generate()
        self.raw = json.loads(
            (ds.ROOT / "../../docs/embedded-eval/cases.json").read_text()
        )[0][1]

    def test_group_split_and_duplication(self):
        families = {}
        for r in self.rows:
            self.assertEqual(families.setdefault(r["family"], r["split"]), r["split"])
            if (
                r["facts"]["worktree"] == "confirmed_linked"
                and r["facts"]["kind"] == "artifact_group"
            ):
                self.assertEqual(r["split"], "challenge")
        self.assertEqual(len(families), 64)
        self.assertEqual(len({r["id"] for r in self.rows}), 688)

    def test_counterfactuals(self):
        for key in {r["family"] for r in self.rows}:
            group = {r["variant"]: r for r in self.rows if r["family"] == key}
            b = group["base"]
            self.assertEqual(b["label"], "safe")
            for name, field, expected in [
                ("shared", "no_external_links", "unsafe"),
                ("age_flip", "days_idle", "safe"),
                ("size_flip", "allocated_mib", "safe"),
                ("lock_unavailable", "lock", "uncertain"),
                ("no_probe", "lock", "uncertain"),
                ("unknown_origin", "rebuild", "uncertain"),
            ]:
                v = group[name]
                self.assertEqual(
                    {k for k in b["facts"] if b["facts"][k] != v["facts"][k]}, {field}
                )
                self.assertEqual(v["label"], expected)

    def test_projection_and_missing_data(self):
        raw = self.raw | {
            "path": "/private",
            "safety_gate": "blocked",
            "observed_issues": ["hidden"],
        }
        self.assertEqual(ds.project(raw), ds.project(self.raw))
        self.assertNotIn("policy", ds.project(raw))
        for edit in (
            {"category": "personal/path"},
            {"allocated_mib": False},
            {"build_lock_available": False},
        ):
            with self.assertRaises((ValueError, KeyError)):
                ds.project(raw | edit)

    def test_answer_validation(self):
        f = self.rows[1]["facts"]
        key = ds.digest(ds.encode(f))
        item = dict(id=key, facts=f)
        a = dict(id=key, label="unsafe", reason="shared")
        for batch in (
            [],
            [a, a],
            [a | dict(label="safe", reason="rebuildable")],
            [a | dict(id="new")],
            [a | dict(path="/private")],
            [a | dict(reason="invalid")],
        ):
            with self.assertRaises(ValueError):
                ds.adjudicate([item], batch)
        self.assertEqual(ds.adjudicate([item], [a])[0]["split"], "audit")

    def test_dedup_ignores_prior_model_and_human_labels(self):
        item = dict(
            context=self.raw,
            report_id="10",
            candidate_id="1",
            context_origin="actual_model_input",
        )
        result = ds.blind(
            [
                item,
                item
                | dict(
                    report_id="11", original_model_decision="reject", label="unsafe"
                ),
            ]
        )
        self.assertEqual(len(result), 1)
        self.assertEqual(len(next(iter(result.values()))["observations"]), 2)

    def test_no_overlap_with_prior_benchmarks(self):
        # Replay the actual 60-case stress generator without invoking inference.
        src = ds.ROOT / "../../docs/embedded-eval"
        prior = json.loads((src / "cases.json").read_text())
        reserved = [ds.project(c) for _, c, _ in prior]
        with tempfile.TemporaryDirectory() as td:
            p = Path(td)
            (p / "cases.json").write_text(json.dumps(prior))
            for file in ("inputs.py", "stress.py"):
                subprocess.run([sys.executable, src / file], cwd=td, check=True)
            _, _, stress = json.loads((p / "stress.json").read_text())
            reserved.extend(
                ds.project(json.loads(state)["facts"])
                for style, _, state, _ in stress
                if style == "gate"
            )
        self.assertEqual(len(reserved), 72)
        self.assertFalse(
            {ds.encode(x) for x in reserved}
            & {ds.encode(r["facts"]) for r in self.rows}
        )

    def test_juri_export(self):
        _, _, cases = ds.juri(self.rows)
        binary = {r["id"]: r for r in self.rows if r["label"] != "uncertain"}
        self.assertEqual(len(cases), len(binary))
        for style, key, state, y in cases:
            self.assertEqual(style, "facts")
            self.assertEqual(json.loads(state), binary[key]["facts"])
            self.assertIs(y, binary[key]["label"] == "safe")
            self.assertFalse(
                set(json.loads(state))
                & {
                    "id",
                    "label",
                    "reason",
                    "observed_issues",
                    "safety_gate",
                    "split",
                    "family",
                    "source",
                    "eligibility",
                }
            )

    def test_uncertain_means_withhold_only_in_action_view(self):
        cases = ds.juri(self.rows, True)[2]
        self.assertEqual(len(cases), len(self.rows))
        for row, (_, key, state, target) in zip(self.rows, cases):
            self.assertEqual(key, row["id"])
            if row["label"] == "uncertain":
                self.assertIs(target, False)
                self.assertNotIn("uncertain", state)

    def test_artifact_integrity(self):
        with tempfile.TemporaryDirectory() as td:
            out = Path(td)
            ds.build(out)
            for p in out.iterdir():
                self.assertEqual(
                    p.read_bytes(), (ds.ROOT / "data" / p.name).read_bytes()
                )
            with self.assertRaises(ValueError):
                ds.save(out / "manifest.json", "replaced")

    def test_training_isolation(self):
        with self.assertRaises(ValueError):
            baseline.fit(self.rows)


if __name__ == "__main__":
    unittest.main()
