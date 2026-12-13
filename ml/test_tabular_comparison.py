import unittest
from importlib.util import find_spec

if find_spec("sklearn") is None:
    raise unittest.SkipTest("Install ml/tabular-requirements.txt for the separate tabular study")
import os

import tabular_compare as tc
import tabular_stress as stress


class ComparisonTests(unittest.TestCase):
    def test_order_disagreement_and_threshold_parity(self):
        rows = [dict(id="u", family="a", variant="busy", label="uncertain",
                     facts=stress.train.dataset.load_lines(stress.DATA/"data/dev.jsonl")[0]["facts"])]
        pairs = [([.9, .4],[.7, .7])]
        summary = tc.summarize(rows, pairs, [.7, .7])
        self.assertEqual(summary["flips"], 1)
        self.assertEqual(summary["errors"], {"busy": 1})
        self.assertEqual(summary["affected_families"], 1)

    def test_invalid_scores_fail_closed(self):
        with self.assertRaises(ValueError):
            tc.score({}, {"x": ([.5], [float("nan")])}, [.5])

    @unittest.skipUnless(os.environ.get("SPACE_SCOUT_HOLDOUT_ACCESS") == "1", "v2 regression audit")
    def test_stress_projection_matches_saved_rows(self):
        path = stress.train.ROOT / "ml/runs/tabular-v1/stress.jsonl"
        self.assertEqual(stress.train.dataset.load_lines(path), stress.panel())


if __name__ == "__main__":
    unittest.main()
