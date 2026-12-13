import copy
import json
import math
from pathlib import Path
import tempfile
import unittest

import duration
import train
import weighted_eval as ev


class FreezeTests(unittest.TestCase):
    def test_dev_selection_and_cutoffs(self):
        rows = train.dataset.load_lines(ev.V2 / 'data/dev.jsonl')
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            curve = [dict(step=s, head_sha256=str(s), dev=dict(loss=abs(200-s)))
                     for s in duration.STEPS]
            duration.write(path / 'curve-standard-42.json', curve)
            scores = [.9 if r['label']=='safe' else .3 for r in rows]
            thresholds = dict.fromkeys(duration.ORDERS, math.nextafter(.3, math.inf))
            duration.write(path / 'dev-standard.json', train.juri_report(rows, scores, scores, thresholds))
            arm = dict(step=200, head_sha256='200', thresholds=thresholds)
            self.assertEqual(ev.validate_choice(path, 'standard', arm), (-24, 0, False))
            with self.assertRaisesRegex(ValueError, 'checkpoint'):
                ev.validate_choice(path, 'standard', dict(arm, step=1000))
            other = copy.deepcopy(arm)
            other['thresholds']['suggest_first'] = .3
            with self.assertRaisesRegex(ValueError, 'cutoff'):
                ev.validate_choice(path, 'standard', other)

    def test_rubric_control_on_training_data(self):
        rows = train.dataset.load_lines(ev.V2 / 'data/combined-train.jsonl')
        for row in rows:
            self.assertEqual(ev.evidence(row['facts']), row['label']=='safe')
