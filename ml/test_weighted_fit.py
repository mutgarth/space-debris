from pathlib import Path
import shutil
import tempfile
import unittest
from unittest import mock

import duration
import train
import weighted_fit


class WeightedFitTest(unittest.TestCase):
    def test_pinned_inputs_and_combined_membership(self):
        rows, info = weighted_fit.load_data()
        self.assertEqual((len(rows['train']), len(rows['dev'])), (944, 384))
        self.assertEqual(info['counts']['train'], {'safe': 144, 'unsafe': 192, 'uncertain': 608})
        self.assertEqual(sum(weighted_fit.action_weights(rows['train'])), 944.0)
        self.assertTrue(all(r['split'] == 'train' for r in rows['train']))

    def test_rejects_changed_combined_file(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            v1, v2 = root / 'v1', root / 'v2'
            for src, dst, names in (
                (train.DATASET, v1, ('dataset.py', 'seeds.json', 'data/manifest.json', 'data/train.jsonl')),
                (weighted_fit.V2, v2, ('dataset.py', 'data/manifest.json', 'data/train.jsonl',
                                      'data/dev.jsonl', 'data/combined-train.jsonl')),
            ):
                for name in names:
                    (dst / name).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(src / name, dst / name)
            with (v2 / 'data/combined-train.jsonl').open('ab') as f:
                f.write(b'\n')
            with mock.patch.object(train, 'DATASET', v1), mock.patch.object(weighted_fit, 'V2', v2):
                with self.assertRaisesRegex(ValueError, 'membership'):
                    weighted_fit.load_data()

    def test_weight_balances_actions_instead_of_positions(self):
        rows = [{'label': x} for x in ('safe', 'unsafe', 'uncertain', 'uncertain')]
        weights = weighted_fit.action_weights(rows)
        self.assertAlmostEqual(weights[0], sum(weights[1:]))
        self.assertEqual(train.option_targets(rows), [[0, 1], [1, 0], [1, 0], [1, 0]])
        self.assertEqual(len(weights), len(rows))
        with self.assertRaises(ValueError):
            weighted_fit.action_weights([{'label': 'safe'}])

    def test_rejects_duplicate_ids_and_shared_family(self):
        a = [{'id': 'a', 'family': 'one'}]
        with self.assertRaisesRegex(ValueError, 'family'):
            weighted_fit.validate_separation(a, [{'id': 'b', 'family': 'one'}])
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            weighted_fit.validate_separation(a, [{'id': 'a', 'family': 'two'}])

    def test_checkpoint_and_arm_ties(self):
        curve = [{'step': s, 'dev': {'loss': loss}} for s, loss in [(20, .2), (50, .2), (0, .3)]]
        self.assertEqual(duration.select(curve)['step'], 20)
        arms = {'standard': {'safe_dual_suggestions': 2, 'dev_loss': .3},
                'weighted': {'safe_dual_suggestions': 3, 'dev_loss': .9}}
        self.assertEqual(weighted_fit.select_arm(arms), 'weighted')
        arms['weighted']['safe_dual_suggestions'] = 2
        self.assertEqual(weighted_fit.select_arm(arms), 'standard')
        arms['weighted']['dev_loss'] = .3
        self.assertEqual(weighted_fit.select_arm(arms), 'standard')
        arms['weighted']['dev_loss'] = .2
        self.assertEqual(weighted_fit.select_arm(arms), 'weighted')

    def test_calibration_rejects_development_negatives_at_each_order(self):
        rows = [dict(id=str(i), label=label, variant='base', family=str(i))
                for i, label in enumerate(('safe', 'unsafe', 'uncertain'))]
        scores = ([.9, .4, .5], [.8, .6, .3])
        thresholds = {order: train.cutoff(rows, values) for order, values in zip(duration.ORDERS, scores)}
        report = train.juri_report(rows, *scores, thresholds)
        self.assertEqual(report['suggest_first']['safety_failures'], 0)
        self.assertEqual(report['withhold_first']['safety_failures'], 0)
        self.assertEqual(report['dual_agreement']['by_label']['safe']['suggested'], 1)


if __name__ == '__main__':
    unittest.main()
