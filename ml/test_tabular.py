import copy
import json
import math
from pathlib import Path
import tempfile
import unittest
from importlib.util import find_spec

if find_spec("sklearn") is None:
    raise unittest.SkipTest("Install ml/tabular-requirements.txt for the separate tabular study")

import numpy as np

import tabular
import weighted_fit


class TabularTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows, _ = weighted_fit.load_data()
        cls.x = {split: tabular.matrix(data) for split, data in cls.rows.items()}
        cls.y = np.asarray([r['label'] == 'safe' for r in cls.rows['train']], dtype=int)

    def test_closed_projection_and_missing_zero(self):
        row = copy.deepcopy(self.rows['train'][0])
        original = tabular.matrix([row])
        row.update(label='unsafe', reason='arbitrary', rubric='changed', family='changed',
                   id='changed', variant='changed', split='changed')
        np.testing.assert_array_equal(original, tabular.matrix([row]))
        self.assertEqual(len(tabular.FEATURE_NAMES), 24)
        self.assertFalse(any('match' in name or 'gate' in name or 'rubric' in name for name in tabular.FEATURE_NAMES))
        values = []
        for count in (None, 0, 1):
            facts = dict(row['facts'], entry_count=count)
            v = dict(zip(tabular.FEATURE_NAMES, tabular.vectorize(facts)))
            values.append((v['entry_count'], v['entry_count_missing'], v['entry_count_zero']))
        self.assertEqual(values, [(0, 1, 0), (0, 0, 1), (.01, 0, 0)])
        with self.assertRaises(ValueError):
            tabular.vectorize(dict(row['facts'], label='safe'))

    def test_independent_categorical_fields(self):
        facts = dict(self.rows['train'][0]['facts'], kind='incremental', rebuild='recognized_artifact')
        v = dict(zip(tabular.FEATURE_NAMES, tabular.vectorize(facts)))
        self.assertEqual(v['kind=incremental'], 1)
        self.assertEqual(v['rebuild=recognized_artifact'], 1)
        self.assertEqual(v['rebuild=recognized_incremental'], 0)

    def test_portable_scores_match_sklearn_and_calibration(self):
        for name, model in tabular.models().items():
            with self.subTest(model=name):
                model.fit(self.x['train'], self.y)
                predictions = model.predict_proba(self.x['dev'])[:, 1]
                threshold = tabular.train.cutoff(self.rows['dev'], predictions.tolist())
                export = json.loads(json.dumps(tabular.export_model(name, model, threshold)))
                actual = np.array([tabular.exported_score(export, x) for x in self.x['dev']])
                np.testing.assert_allclose(actual, predictions, rtol=1e-12, atol=1e-15)
                self.assertTrue(all(s < threshold for r, s in zip(self.rows['dev'], predictions) if r['label'] != 'safe'))
                self.assertEqual(threshold, math.nextafter(max(s for r, s in zip(self.rows['dev'], predictions)
                                                                if r['label'] != 'safe'), math.inf))

    def test_deterministic_output_and_refuse_overwrite(self):
        with tempfile.TemporaryDirectory() as folder:
            one, two = Path(folder) / 'one', Path(folder) / 'two'
            tabular.run(one)
            tabular.run(two)
            for name in tabular.models():
                for suffix in ('.json', '-train.json', '-dev.json'):
                    self.assertEqual((one / (name + suffix)).read_bytes(), (two / (name + suffix)).read_bytes())
                cases = json.loads((one / (name + '-dev.json')).read_text())['cases']
                self.assertEqual([case['id'] for case in cases], [r['id'] for r in self.rows['dev']])
            self.assertEqual(json.loads((one / 'metadata.json').read_text()), json.loads((two / 'metadata.json').read_text()))
            with self.assertRaisesRegex(ValueError, 'must not exist'):
                tabular.run(one)


if __name__ == '__main__':
    unittest.main()
