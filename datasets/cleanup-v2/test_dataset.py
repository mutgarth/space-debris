import contextlib
import io
import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import dataset as ds


def signature(f):
    """Structure only; ignore project-specific numeric measurements."""
    count = 'missing' if f['entry_count'] is None else 'zero' if f['entry_count'] == 0 else 'positive'
    size = 'zero' if f['allocated_mib'] == 0 else 'positive'
    return (f['kind'], f['verified_layout'], f['no_external_links'], f['lock'], f['rebuild'], count, size)


class FittingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.train, cls.dev = ds.generate('train'), ds.generate('dev')

    def test_group_isolation_and_v1_overlap(self):
        ds.check_isolation([self.train, self.dev])
        self.assertFalse({r['family'] for r in self.train} & {r['family'] for r in self.dev})
        for part, expected in ((self.train, 48), (self.dev, 24)):
            self.assertEqual(len({r['family'] for r in part}), expected)
            self.assertTrue(all(r['id'] == ds.digest(ds.encode(r['facts'])) for r in part))

    def test_matched_pairs_and_provenance(self):
        for part in (self.train, self.dev):
            families = {r['family'] for r in part}
            for family in families:
                rows = {r['variant']: r for r in part if r['family'] == family}
                base = rows['base']
                for variant, field, label in [('shared', 'no_external_links', 'unsafe'),
                        ('missing_count', 'entry_count', 'uncertain'), ('rebuild_conflict', 'rebuild', 'uncertain'),
                        ('lock_unknown', 'lock', 'uncertain'), ('layout_unknown', 'verified_layout', 'uncertain')]:
                    row = rows[variant]
                    self.assertEqual({k for k in ds.FIELDS if row['facts'][k] != base['facts'][k]}, {field})
                    self.assertEqual(row['label'], label)
                self.assertEqual({r['source'] for r in rows.values()}, {'synthetic'})
                self.assertEqual({r['label_source'] for r in rows.values()}, {'codex_template'})
                self.assertEqual({r['rubric'] for r in rows.values()}, {ds.VERSION})

    def test_dev_only_structures(self):
        prior = [r for rows in ds.prior_rows().values() for r in rows] + self.train
        old_signatures = {signature(r['facts']) for r in prior}
        novel = [r for r in self.dev if r['variant'] in {x[0] for x in ds.dev_variants()}]
        self.assertEqual(len(novel), 72)
        self.assertTrue(all(signature(r['facts']) not in old_signatures for r in novel))

    def test_rejects_tampered_v1_training_and_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shutil.copytree(ds.V1, root / 'v1')
            with patch.object(ds, 'V1', root / 'v1'), patch.object(ds, 'ROOT', root / 'v2'):
                (root / 'v2' / 'data').mkdir(parents=True)
                (root / 'v2' / 'data' / 'train.jsonl').write_text(ds.lines(self.train))
                train = root / 'v1' / 'train.jsonl'
                original = train.read_text()
                rows = [json.loads(x) for x in original.splitlines()]
                rows[0]['label'] = 'unsafe'
                train.write_text(ds.lines(rows))
                with self.assertRaisesRegex(ValueError, 'checksum'):
                    ds.combine(root / 'v2' / 'data' / 'combined-train.jsonl')
                rows[0]['split'] = 'dev'
                train.write_text(ds.lines(rows))
                with self.assertRaisesRegex(ValueError, 'checksum'):
                    ds.combine(root / 'v2' / 'data' / 'combined-train.jsonl')
                manifest = root / 'v1' / 'manifest.json'
                altered = json.loads(manifest.read_text())
                altered['files']['train.jsonl'] = ds.digest(train.read_text())
                manifest.write_text(json.dumps(altered))
                with self.assertRaisesRegex(ValueError, 'manifest checksum'):
                    ds.combine(root / 'v2' / 'data' / 'combined-train.jsonl')

    def test_hard_vetoes_and_safe_requirements(self):
        f = self.train[0]['facts']
        self.assertEqual(ds.classify(f), ('safe', 'rebuildable'))
        self.assertEqual(ds.classify(f | {'no_external_links': False, 'lock': 'unknown', 'entry_count': None}), ('unsafe', 'shared'))
        self.assertEqual(ds.classify(f | {'kind': 'dependency_directory', 'verified_layout': False, 'lock': 'unknown'}), ('unsafe', 'mixed_scope'))
        self.assertEqual(ds.classify(f | {'kind': 'dependency_directory', 'verified_layout': False, 'no_external_links': False}), ('unsafe', 'shared'))
        for change in ({'entry_count': None}, {'entry_count': 0}, {'allocated_mib': 0},
                       {'lock': 'unknown'}, {'verified_layout': False}, {'rebuild': 'unknown'}):
            self.assertEqual(ds.classify(f | change)[0], 'uncertain')
        self.assertEqual(ds.classify(f | {'manifest_days_idle': None})[0], 'safe')
        self.assertEqual(ds.classify(f | {'days_idle': 0, 'allocated_mib': 1})[0], 'safe')
        self.assertEqual(ds.classify(f | {'kind': 'fingerprints', 'rebuild': 'recognized_incremental'})[0], 'uncertain')
        self.assertEqual(ds.classify(f | {'kind': 'other_tool', 'no_external_links': False})[0], 'uncertain')

    def test_export_contains_only_facts(self):
        for part in (self.train, self.dev):
            files = ds.exports(part)
            for name in ('juri.json', 'action.json'):
                prompt, options, cases = json.loads(files[name])
                self.assertEqual((prompt, options), (ds.PROMPT, ds.OPTIONS))
                by_id = {r['id']: r for r in part}
                for style, key, state, target in cases:
                    self.assertEqual(style, 'facts')
                    self.assertEqual(json.loads(state), by_id[key]['facts'])
                    self.assertEqual(set(json.loads(state)), ds.FIELDS)
                    self.assertIs(target, by_id[key]['label'] == 'safe')
                self.assertEqual(len(cases), sum(name == 'action.json' or r['label'] != 'uncertain' for r in part))

    def test_regeneration_and_combine_do_not_read_sealed(self):
        original = Path.read_text
        def guarded(path, *a, **kw):
            if 'sealed' in path.parts:
                raise AssertionError('fitting accessed sealed files')
            return original(path, *a, **kw)
        with tempfile.TemporaryDirectory() as tmp, patch.object(Path, 'read_text', guarded):
            root = Path(tmp)
            with patch.object(ds, 'ROOT', root), contextlib.redirect_stdout(io.StringIO()):
                ds.build()
                for name in ('train.jsonl', 'train.juri.json', 'train.action.json', 'dev.jsonl', 'dev.juri.json', 'dev.action.json', 'manifest.json'):
                    self.assertEqual((root / 'data' / name).read_bytes(), (Path(__file__).parent / 'data' / name).read_bytes())
                ds.combine(root / 'data' / 'combined-train.jsonl')
                combined = [json.loads(x) for x in (root / 'data' / 'combined-train.jsonl').read_text().splitlines()]
                self.assertEqual(len(combined), len(self.train) + len((ds.V1 / 'train.jsonl').read_text().splitlines()))
                self.assertEqual({r['split'] for r in combined}, {'train'})
                with self.assertRaises(ValueError):
                    ds.combine(root / 'outside.jsonl')

    def test_sealed_commands_require_opt_in(self):
        for command in ('seal', 'verify-seal'):
            result = subprocess.run([sys.executable, '-B', str(Path(ds.__file__)), command], capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn('--ack-holdout-access', result.stderr)
            self.assertEqual(result.stdout, '')


@unittest.skipUnless(os.environ.get('SPACE_SCOUT_HOLDOUT_ACCESS') == '1', 'holdout audit requires explicit opt-in')
class HoldoutTests(unittest.TestCase):
    def test_commitment_and_novel_structures(self):
        with contextlib.redirect_stdout(io.StringIO()):
            ds.verify_seal()
        prior = []
        for split in ('train', 'dev', 'challenge'):
            prior += [json.loads(x) for x in (ds.V1 / f'{split}.jsonl').read_text().splitlines()]
        prior += ds.generate('train') + ds.generate('dev')
        signatures = {signature(r['facts']) for r in prior}
        holdout = ds.generate('holdout')
        self.assertTrue(all(signature(r['facts']) not in signatures for r in holdout if r['variant'] != 'control'))
        self.assertEqual({r['label'] for r in holdout}, {'safe', 'unsafe', 'uncertain'})


if __name__ == '__main__':
    unittest.main()
