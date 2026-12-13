"""Aggregate audit of synthetic Cargo labels and split boundaries. No inference."""
from collections import Counter, defaultdict
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'datasets/cleanup-v1'))
import dataset as v1


def require(condition, message):
    if not condition:
        raise ValueError(message)


def expected(f):
    # Independently translate the written Cargo rubric. No generator labels are inputs.
    if f['kind'] == 'other_tool':
        return 'uncertain'
    if not f['no_external_links'] or (
        f['kind'] == 'dependency_directory' and not f['verified_layout']
    ):
        return 'unsafe'
    targets = {'incremental': 'recognized_incremental', 'artifact_group': 'recognized_artifact'}
    if (f['kind'] in targets and targets[f['kind']] == f['rebuild']
            and f['verified_layout'] and f['lock'] == 'lock_available_at_probe'
            and f['allocated_mib'] > 0 and (f['entry_count'] or 0) > 0):
        return 'safe'
    return 'uncertain'


def historical():
    src = ROOT / 'docs/embedded-eval'
    with tempfile.TemporaryDirectory() as tmp:
        cases = (src / 'cases.json').read_bytes()
        (Path(tmp) / 'cases.json').write_bytes(cases)
        for file in ('inputs.py', 'stress.py'):
            subprocess.run([sys.executable, '-B', src / file], cwd=tmp, check=True)
        stress = json.loads((Path(tmp) / 'stress.json').read_text())[2]
        records = [v1.project(c) for _, c, _ in json.loads(cases)]
        records += [v1.project(json.loads(s)['facts']) for style, _, s, _ in stress if style == 'gate']
        require(len(records) == 72, 'benchmark count changed')
        return records


def pattern(f):
    # Collapse size, counts and ages so numerical jitter cannot count as new evidence.
    return (f['kind'], f['lock'], f['verified_layout'], f['no_external_links'], f['rebuild'],
            bool(f['allocated_mib']), None if f['entry_count'] is None else bool(f['entry_count']))


def audit(paths):
    known = {v1.encode(f) for f in historical()}
    owners = {}
    patterns = set()
    for name, path in paths:
        rows = [json.loads(line) for line in path.read_text().splitlines()]
        labels, shapes, groups = Counter(), set(), defaultdict(set)
        novelty = 0
        for r in rows:
            f = v1.validate(r['facts'])
            body = v1.encode(f)
            require(body not in known, 'duplicate facts')
            known.add(body)
            require(v1.digest(body) == r['id'], 'ID mismatch')
            require(owners.setdefault(r['family'], name) == name, 'family duplicated across sets')
            require(expected(f) == r['label'], 'independent safety classification mismatch')
            v1.check_label(f, r['label'], r['reason'])
            labels[r['label']] += 1
            groups[r['family']].add(r['label'])
            shapes.add(pattern(f))
            novelty += pattern(f) not in patterns
        if not name.startswith('v1-'):
            for suffix, include in [('action', True), ('juri', False)]:
                exported = json.loads(path.with_suffix('.' + suffix + '.json').read_text())
                require(exported == v1.juri(rows, include), 'prompt, facts or target mismatch')
            require(novelty > 0, 'no new evidence patterns')
            require(all(len(group) == 3 for group in groups.values()), 'missing family controls')
        require(labels.keys() == {'safe','unsafe','uncertain'}, 'missing class')
        print(name, len(rows), len(groups), dict(labels), 'shapes', len(shapes),
              'new shapes', len(shapes - patterns), 'rows with new shapes', novelty,
              'all-class groups', sum(len(x)==3 for x in groups.values()))
        patterns.update(shapes)


if __name__ == '__main__':
    if sys.argv[1:] != ['--ack-holdout-access']:
        sys.exit('This aggregate audit reads the holdout. Supply --ack-holdout-access to run.')
    sources = [('v1-' + s, v1.ROOT / 'data' / (s + '.jsonl')) for s in ('train', 'dev', 'challenge')]
    root = ROOT / 'datasets/cleanup-v2'
    sources.extend((s, root / 'data' / (s + '.jsonl')) for s in ('train', 'dev'))
    sources.append(('holdout', root / 'sealed/holdout.jsonl'))
    audit(sources)
