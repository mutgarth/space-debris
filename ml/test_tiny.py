import copy
import unittest

import tiny
import train


class TinyTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.splits, _ = train.load_data()

    def test_selection_is_balanced_deterministic_and_family_disjoint(self):
        selected = {'train': tiny.select(self.splits['train'], 'train', 2),
                    'dev': tiny.select(self.splits['dev'], 'dev', 16)}
        for split in selected:
            count = 2 if split == 'train' else 16
            self.assertEqual(selected[split], tiny.select(list(reversed(self.splits[split])), split, count))
            self.assertEqual(len(selected[split]), 4 * count)
            self.assertEqual(sum(r['label'] == 'safe' for r in selected[split]), 2 * count)
            self.assertEqual(sum(r['label'] == 'unsafe' for r in selected[split]), 2 * count)
        self.assertEqual({r['family'] for r in selected['train']}, {'g01', 'g02'})
        self.assertEqual({r['family'] for r in selected['dev']}, {r['family'] for r in self.splits['dev']})
        self.assertFalse({r['family'] for r in selected['train']} & {r['family'] for r in selected['dev']})

    def test_rejects_wrong_split_and_corrupted_pairs(self):
        with self.assertRaisesRegex(ValueError, 'wrong or empty split'):
            tiny.select(self.splits['dev'], 'train')
        rows = copy.deepcopy(self.splits['train'])
        base = next(r for r in rows if r['family'] == 'g01' and r['variant'] == 'shared')
        base['facts']['days_idle'] += 1
        with self.assertRaisesRegex(ValueError, 'single shared-link flip'):
            tiny.select(rows, 'train')
        rows = copy.deepcopy(self.splits['train'])
        rows.append(copy.deepcopy(next(r for r in rows if r['family'] == 'g01' and r['variant'] == 'base')))
        with self.assertRaisesRegex(ValueError, 'duplicate variant'):
            tiny.select(rows, 'train')

    def test_report_retains_scores_margins_thresholds_and_order_flips(self):
        rows = tiny.select(self.splits['train'], 'train')
        first = [0.6, 0.4, 0.5, 0.6] * 2
        second = [0.4, 0.6, 0.7, 0.5] * 2
        r = tiny.report(rows, first, second)
        self.assertEqual(r['cases'][0]['score_suggest_first'], 0.6)
        self.assertEqual(r['cases'][0]['score_withhold_first'], 0.4)
        self.assertEqual(r['cases'][0]['facts'], rows[0]['facts'])
        self.assertAlmostEqual(r['pairs'][0]['safe_minus_unsafe']['suggest_first'], 0.2)
        self.assertFalse(r['pairs'][0]['safe_ranked_higher']['withhold_first'])
        self.assertFalse(r['pairs'][1]['safe_ranked_higher']['suggest_first'])
        self.assertTrue(r['cases'][0]['decisions']['half']['suggest_first'])
        self.assertFalse(r['cases'][0]['decisions']['half']['withhold_first'])
        self.assertGreater(r['decisions']['half']['decision_flips'], 0)
        self.assertTrue(r['cases'][2]['decisions']['half']['suggest_first'])
        self.assertFalse(r['cases'][2]['decisions']['historical_trained_head']['suggest_first'])
        with self.assertRaisesRegex(ValueError, 'invalid scores'):
            tiny.report(rows, [float('nan')] * 8, second)
        with self.assertRaisesRegex(ValueError, 'length mismatch'):
            tiny.report(rows, first[:-1], second)

    def test_historical_cutoffs_match_saved_run(self):
        import json
        result = json.loads((train.ROOT / 'ml/runs/cargo-v1-seed42/results.json').read_text())
        self.assertEqual(tiny.HISTORICAL_CUTOFFS, result['models']['trained_juri']['thresholds'])


if __name__ == '__main__':
    unittest.main()
