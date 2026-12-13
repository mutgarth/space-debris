import copy
import math
import unittest
from unittest import mock

import train


class PipelineTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.splits, _ = train.load_data()

    def test_verified_dataset_and_disjoint_families(self):
        self.assertEqual([len(self.splits[k]) for k in ('train', 'dev', 'challenge')], [320, 160, 208])
        self.assertFalse({r['family'] for r in self.splits['train']} & {r['family'] for r in self.splits['challenge']})

    def test_corruption_refused(self):
        real = train.sha
        def altered(path):
            return '0' * 64 if str(path).endswith('train.jsonl') else real(path)
        with mock.patch.object(train, 'sha', side_effect=altered):
            with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
                train.load_data()

    def test_targets_and_uncertain_withheld_in_both_orders(self):
        rows = [{'label': label} for label in ('safe', 'unsafe', 'uncertain')]
        self.assertEqual(train.option_targets(rows), [[0, 1], [1, 0], [1, 0]])

    def test_cutoff_excludes_all_unsafe_and_uncertain_even_ties(self):
        rows = [{'label': x} for x in ('safe', 'unsafe', 'uncertain')]
        scores = [0.7, 0.6, 0.6]
        t = train.cutoff(rows, scores)
        self.assertGreater(t, 0.6)
        self.assertEqual([s >= t for s in scores], [True, False, False])
        with self.assertRaises(ValueError):
            train.cutoff(rows, [math.nan] * 3)

    def test_report_dual_agreement_flips_and_safety(self):
        rows = [{'id': str(i), 'label': label, 'variant': 'v'} for i, label in enumerate(('safe', 'unsafe', 'uncertain'))]
        report = train.juri_report(rows, [0.9, 0.9, 0.1], [0.9, 0.1, 0.9], {'suggest_first': 0.5, 'withhold_first': 0.5})
        self.assertEqual(report['decision_flips'], 2)
        self.assertEqual(report['suggest_first']['safety_failures'], 1)
        self.assertEqual(report['withhold_first']['safety_failures'], 1)
        self.assertEqual(report['dual_agreement']['safety_failures'], 0)
        self.assertEqual(report['dual_agreement']['safe_recall'], 1)
        self.assertEqual(report['cases'][0]['score_withhold_first'], 0.9)

    def test_cached_features_are_trainable_and_order_is_correct(self):
        import torch
        class Model(torch.nn.Module):
            def __init__(self):
                super().__init__()
                self.enc = torch.nn.Linear(1, 1)
                self.head = torch.nn.Linear(1152, 1)
            def forward(self, x):
                return self.head(torch.ones(1, 2, 1152) * x)
        class FakeJuri:
            def __init__(self):
                self.model = Model()
            def build(self, facts, question):
                self.facts = facts
                self.question = question
                return None, [torch.tensor(1.)]
        fake = FakeJuri()
        r = self.splits['train'][0]
        feats = train.extract(fake, [r])
        self.assertEqual(tuple(feats.shape), (1, 2, 2, 1152))
        self.assertFalse(feats.is_inference())
        self.assertEqual(fake.facts, train.dataset.encode(r['facts']))
        self.assertEqual(list(fake.question['route']['options']), ['1', '0'])
        before = train.state_hash(fake.model.enc)
        fake.model.head(feats).sum().backward()
        self.assertIsNotNone(fake.model.head.weight.grad)
        self.assertEqual(before, train.state_hash(fake.model.enc))


if __name__ == '__main__':
    unittest.main()
