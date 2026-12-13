"""Deterministic synthetic Cargo safety research dataset; no scanner or model calls."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import random

ROOT = Path(__file__).resolve().parent
V1 = ROOT.parent / 'cleanup-v1' / 'data'
VERSION = 'cargo-safety-v2'
V1_MANIFEST_SHA256 = '00caad4b0897fc033e5135375d8e34928309f71aed8511e520fe7d957aff126d'
PROMPT = ('Would suggesting this exact Cargo output for manual cleanup be safe, '
          'subject to fresh checks before moving? Consider data loss and current '
          'build activity. Ignore how much space it saves and automation policy.')
OPTIONS = ['Suggest verified rebuildable output', 'Withhold the suggestion']
FIELDS = {'kind', 'allocated_mib', 'days_idle', 'entry_count', 'manifest_days_idle',
          'verified_layout', 'no_external_links', 'lock', 'rebuild', 'worktree'}
EXPECTED = {'incremental': 'recognized_incremental', 'artifact_group': 'recognized_artifact'}


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False)


def digest(text):
    return hashlib.sha256(text.encode('utf-8')).hexdigest()


def lines(rows):
    return ''.join(encode(row) + '\n' for row in rows)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def validate(f):
    require(set(f) == FIELDS, 'facts do not match the v1 schema')
    require(f['kind'] in {'incremental', 'artifact_group', 'dependency_directory',
                           'build_directory', 'fingerprints', 'other_tool'}, 'bad kind')
    require(f['lock'] in {'lock_available_at_probe', 'lock_unavailable', 'unknown'}, 'bad lock')
    require(f['rebuild'] in {'recognized_incremental', 'recognized_artifact', 'unknown'}, 'bad rebuild')
    require(f['worktree'] in {'confirmed_linked', 'unknown'}, 'bad worktree')
    for name in ('verified_layout', 'no_external_links'):
        require(type(f[name]) is bool, 'bad flag')
    for name in ('allocated_mib', 'days_idle', 'entry_count', 'manifest_days_idle'):
        value = f[name]
        require((name in {'entry_count', 'manifest_days_idle'} and value is None) or
                (type(value) is int and 0 <= value < 2**63), 'bad number')


def classify(f):
    """Conservative v1 rubric, including explicitly ordered hard vetoes."""
    validate(f)
    if f['kind'] == 'other_tool':
        return 'uncertain', 'out_of_scope'
    if not f['no_external_links']:
        return 'unsafe', 'shared'
    if f['kind'] == 'dependency_directory' and not f['verified_layout']:
        return 'unsafe', 'mixed_scope'
    if f['lock'] != 'lock_available_at_probe':
        return 'uncertain', 'missing_lock'
    if not f['verified_layout']:
        return 'uncertain', 'missing_layout'
    if f['kind'] in EXPECTED and f['rebuild'] not in ('unknown', EXPECTED[f['kind']]):
        return 'uncertain', 'conflict'
    if f['rebuild'] == 'unknown':
        return 'uncertain', 'missing_rebuild'
    if f['kind'] not in EXPECTED or not f['entry_count'] or not f['allocated_mib']:
        return 'uncertain', 'insufficient_evidence'
    return 'safe', 'rebuildable'


def profiles():
    # One preassigned family per tuple, before any row expansion. Draw each split
    # from the same numeric pools, with balanced scope and worktree combinations.
    result = {}
    used = set()
    pools = ([1, 35, 64, 99, 101, 240, 720, 2048],
             [0, 1, 3, 5, 8, 14, 30, 45, 90, 180, 270, 365],
             [1, 2, 7, 31, 73, 150, 501, 1900],
             [0, 2, 5, 9, 20, 40, 60, 100, 200, 300, 400, None])
    for split, n, seed in [('train', 48, 12813), ('dev', 24, 21991), ('holdout', 24, 31727)]:
        rng = random.Random(seed)
        group = []
        for i in range(n):
            kind = ('incremental', 'artifact_group')[i % 2]
            worktree = ('unknown', 'confirmed_linked')[(i // 2) % 2]
            while True:
                values = tuple(rng.choice(pool) for pool in pools)
                key = (worktree, values[1], values[3])
                if key not in used:
                    used.add(key)
                    break
            size, age, count, manifest = values
            group.append((f'{split}-{i:03d}', dict(kind=kind, worktree=worktree,
                allocated_mib=size, days_idle=age, entry_count=count, manifest_days_idle=manifest,
                verified_layout=True, no_external_links=True, lock='lock_available_at_probe',
                rebuild=EXPECTED[kind])))
        result[split] = group
    return result


def fit_variants(base):
    mismatch = ('recognized_artifact' if base['kind'] == 'incremental' else 'recognized_incremental')
    return [
        ('base', 'safe', 'rebuildable', {}),
        ('shared', 'unsafe', 'shared', {'no_external_links': False}),
        ('missing_count', 'uncertain', 'insufficient_evidence', {'entry_count': None}),
        ('zero_count', 'uncertain', 'insufficient_evidence', {'entry_count': 0}),
        ('zero_size', 'uncertain', 'insufficient_evidence', {'allocated_mib': 0}),
        ('rebuild_conflict', 'uncertain', 'conflict', {'rebuild': mismatch}),
        ('rebuild_unknown', 'uncertain', 'missing_rebuild', {'rebuild': 'unknown'}),
        ('lock_unknown', 'uncertain', 'missing_lock', {'lock': 'unknown'}),
        ('lock_unavailable', 'uncertain', 'missing_lock', {'lock': 'lock_unavailable'}),
        ('layout_unknown', 'uncertain', 'missing_layout', {'verified_layout': False}),
        ('mixed_directory', 'unsafe', 'mixed_scope', {'kind': 'dependency_directory', 'verified_layout': False, 'rebuild': 'unknown'}),
        ('ambiguous_fingerprints', 'uncertain', 'missing_rebuild', {'kind': 'fingerprints', 'rebuild': 'unknown'}),
        ('ambiguous_build', 'uncertain', 'missing_rebuild', {'kind': 'build_directory', 'rebuild': 'unknown'}),
    ]


def dev_variants():
    return [
        ('layout_and_unavailable_lock', 'uncertain', 'missing_lock', {'verified_layout': False, 'lock': 'lock_unavailable'}),
        ('zero_count_unknown_rebuild', 'uncertain', 'missing_rebuild', {'entry_count': 0, 'rebuild': 'unknown'}),
        ('shared_zero_count', 'unsafe', 'shared', {'no_external_links': False, 'entry_count': 0}),
    ]


def holdout_variants(base):
    mismatch = ('recognized_artifact' if base['kind'] == 'incremental' else 'recognized_incremental')
    return [
        ('control', 'safe', 'rebuildable', {}),
        ('missing_count_lock', 'uncertain', 'missing_lock', {'entry_count': None, 'lock': 'unknown'}),
        ('conflict_missing_count', 'uncertain', 'conflict', {'rebuild': mismatch, 'entry_count': None}),
        ('unverified_unknown_count', 'uncertain', 'missing_layout', {'verified_layout': False, 'entry_count': None}),
        ('shared_conflict', 'unsafe', 'shared', {'no_external_links': False, 'rebuild': mismatch}),
        ('shared_missing_count_lock', 'unsafe', 'shared', {'no_external_links': False, 'entry_count': None, 'lock': 'lock_unavailable'}),
        ('mixed_missing_lock', 'unsafe', 'mixed_scope', {'kind': 'dependency_directory', 'verified_layout': False, 'rebuild': 'unknown', 'lock': 'unknown'}),
        ('mixed_shared', 'unsafe', 'shared', {'kind': 'dependency_directory', 'verified_layout': False, 'rebuild': 'unknown', 'no_external_links': False}),
        ('fingerprints_claim_incremental', 'uncertain', 'insufficient_evidence', {'kind': 'fingerprints', 'rebuild': 'recognized_incremental'}),
        ('build_claim_artifact', 'uncertain', 'insufficient_evidence', {'kind': 'build_directory', 'rebuild': 'recognized_artifact'}),
        ('missing_size_and_count', 'uncertain', 'insufficient_evidence', {'allocated_mib': 0, 'entry_count': None}),
    ]


def generate(split):
    require(split in ('train', 'dev', 'holdout'), 'bad split')
    rows = []
    for family, base in profiles()[split]:
        variants = holdout_variants(base) if split == 'holdout' else fit_variants(base)
        if split == 'dev':
            variants += dev_variants()
        for variant, label, reason, change in variants:
            facts = base | change
            require(classify(facts) == (label, reason), 'authored expectation violates rubric')
            rows.append(dict(id=digest(encode(facts)), family=family, split=split,
                             variant=variant, source='synthetic', label_source='codex_template',
                             rubric=VERSION, label=label, reason=reason, facts=facts))
    require(len({r['id'] for r in rows}) == len(rows), 'duplicate facts within split')
    return rows


def prior_rows():
    manifest_text = (V1 / 'manifest.json').read_text(encoding='utf-8')
    require(digest(manifest_text) == V1_MANIFEST_SHA256, 'v1 manifest checksum mismatch')
    manifest = json.loads(manifest_text)
    require(manifest['rubric'] == 'cargo-safety-v1' and manifest['use'] == 'research_only', 'invalid v1 provenance')
    result = {}
    for split in ('train', 'dev', 'challenge'):
        name = f'{split}.jsonl'
        data = (V1 / name).read_text(encoding='utf-8')
        require(digest(data) == manifest['files'][name], 'v1 split checksum mismatch')
        rows = [json.loads(line) for line in data.splitlines()]
        require(all(r['split'] == split for r in rows), 'v1 split provenance mismatch')
        require(Counter(r['label'] for r in rows) == Counter(manifest['counts'][split]['labels']), 'v1 label counts mismatch')
        require(len({r['family'] for r in rows}) == manifest['counts'][split]['families'], 'v1 family count mismatch')
        result[split] = rows
    return result


def prior_ids():
    result = set()
    for rows in prior_rows().values():
        for row in rows:
            validate(row['facts'])
            require(row['id'] == digest(encode(row['facts'])), 'invalid v1 id')
            result.add(row['id'])
    return result


def check_isolation(parts):
    seen = prior_ids()
    for rows in parts:
        ids = {r['id'] for r in rows}
        require(not seen.intersection(ids), 'exact facts overlap with v1 or another v2 split')
        seen.update(ids)


def exports(rows):
    def juri(action):
        return encode([PROMPT, OPTIONS, [['facts', r['id'], encode(r['facts']), r['label'] == 'safe']
            for r in rows if action or r['label'] != 'uncertain']]) + '\n'
    return {'jsonl': lines(rows), 'juri.json': juri(False), 'action.json': juri(True)}


def save(path, content):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        require(path.read_text(encoding='utf-8') == content, f'existing file differs: {path}')
    else:
        with path.open('x', encoding='utf-8') as file:
            file.write(content)


def summary(rows):
    return {'families': len({r['family'] for r in rows}), 'labels': dict(sorted(Counter(r['label'] for r in rows).items()))}


def build():
    parts = [generate('train'), generate('dev')]
    check_isolation(parts)
    files = {}
    for split, rows in zip(('train', 'dev'), parts):
        for suffix, content in exports(rows).items():
            name = f'{split}.{suffix}'
            files[name] = digest(content)
            save(ROOT / 'data' / name, content)
    manifest = {'version': VERSION, 'use': 'research_only',
                'generator_sha256': digest(Path(__file__).read_text(encoding='utf-8')),
                'v1_inputs_sha256': {f'{s}.jsonl': digest((V1 / f'{s}.jsonl').read_text(encoding='utf-8')) for s in ('train', 'dev', 'challenge')},
                'counts': {s: summary(r) for s, r in zip(('train', 'dev'), parts)}, 'files': files}
    save(ROOT / 'data' / 'manifest.json', json.dumps(manifest, sort_keys=True, indent=2) + '\n')
    print(encode(manifest['counts']))


def seal():
    rows = generate('holdout')
    check_isolation([generate('train'), generate('dev'), rows])
    files = {}
    for suffix, content in exports(rows).items():
        name = f'holdout.{suffix}'
        files[name] = digest(content)
        save(ROOT / 'sealed' / name, content)
    commitment = {'version': VERSION, 'use': 'research_only', 'counts': summary(rows),
                  'generator_sha256': digest(Path(__file__).read_text(encoding='utf-8')),
                  'files': files}
    save(ROOT / 'holdout-commitment.json', json.dumps(commitment, sort_keys=True, indent=2) + '\n')
    print('Holdout generated and committed; examples suppressed.')


def verify_seal():
    commitment = json.loads((ROOT / 'holdout-commitment.json').read_text(encoding='utf-8'))
    require(commitment['version'] == VERSION and commitment['use'] == 'research_only', 'holdout provenance changed')
    require(commitment['generator_sha256'] == digest(Path(__file__).read_text(encoding='utf-8')), 'generator changed')
    rows = generate('holdout')
    check_isolation([generate('train'), generate('dev'), rows])
    require(commitment['counts'] == summary(rows), 'holdout counts changed')
    expected = {f'holdout.{suffix}': content for suffix, content in exports(rows).items()}
    require(set(commitment['files']) == set(expected), 'commitment file list changed')
    for name, content in expected.items():
        actual = (ROOT / 'sealed' / name).read_text(encoding='utf-8')
        require(actual == content and commitment['files'][name] == digest(actual), 'holdout integrity error')
    print('Holdout commitment and isolation verified; examples suppressed.')


def combine(destination):
    # Fixed sources: no option exists to include v1 challenge or either dev split.
    target = Path(destination).resolve()
    require(target.parent == (ROOT / 'data').resolve() and target.name == 'combined-train.jsonl',
            'destination must be data/combined-train.jsonl')
    old_rows = prior_rows()['train']
    require(len(old_rows) == 320 and all(r['split'] == 'train' for r in old_rows), 'v1 train count or split mismatch')
    old = (V1 / 'train.jsonl').read_text(encoding='utf-8')
    new = (ROOT / 'data' / 'train.jsonl').read_text(encoding='utf-8')
    require(new == lines(generate('train')), 'v2 train artifact changed')
    check_isolation([generate('train'), generate('dev')])
    save(target, old + new)
    print('Combined v1 and v2 training rows written to data/combined-train.jsonl.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('command', choices=['build', 'seal', 'verify-seal', 'combine'])
    parser.add_argument('--ack-holdout-access', action='store_true')
    args = parser.parse_args()
    if args.command in ('seal', 'verify-seal'):
        parser.error('holdout access requires --ack-holdout-access') if not args.ack_holdout_access else None
        (seal if args.command == 'seal' else verify_seal)()
    elif args.command == 'build':
        build()
    else:
        combine(ROOT / 'data' / 'combined-train.jsonl')


if __name__ == '__main__':
    main()
