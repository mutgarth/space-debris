"""Freeze development decisions before the one-time paired Cargo v2 evaluation."""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path

import checkpoint
import duration
import train

ML = Path(__file__).resolve().parent
V2 = ML.parent / 'datasets/cleanup-v2'
V1_RUN = ML / 'runs/full-duration-v1'
PLAN = ML / 'runs/weighted-v2/PLAN.md'
COMMITMENT = 'aa6b6f33f37ce9c830a34ce513ccfd06754ab4fedc4687684d5d8da50757ac26'
ARMS = ('standard', 'weighted')


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def read(path):
    return json.loads(path.read_bytes())


def evidence(f):
    rebuild = {'incremental': 'recognized_incremental', 'artifact_group': 'recognized_artifact'}
    return (f['kind'] in rebuild and f['rebuild'] == rebuild[f['kind']]
            and f['verified_layout'] and f['no_external_links']
            and f['lock'] == 'lock_available_at_probe'
            and (f['entry_count'] or 0) > 0 and f['allocated_mib'] > 0)


def validate_choice(run, name, arm):
    curve = read(run / f'curve-{name}-42.json')
    require([p['step'] for p in curve] == duration.STEPS, 'incomplete training trajectory')
    best = min(curve, key=lambda p: (p['dev']['loss'], p['step']))
    require(best['step'] == arm['step'] and best['head_sha256'] == arm['head_sha256'],
            'wrong checkpoint')
    cases = read(run / f'dev-{name}.json')['cases']
    labels = {r['id']: r['label'] for r in train.dataset.load_lines(V2 / 'data/dev.jsonl')}
    require(len(cases) == len(labels) == 384 and {c['id'] for c in cases} == set(labels),
            'development data mismatch')
    for order in duration.ORDERS:
        scores = [c['score_' + order] for c in cases]
        require(all(0 <= p <= 1 for p in scores), 'invalid development score')
        maximum = max(p for p, c in zip(scores, cases) if labels[c['id']] != 'safe')
        require(arm['thresholds'][order] == math.nextafter(maximum, math.inf), 'wrong cutoff')
    recovered = sum(all(c['score_' + k] >= arm['thresholds'][k] for k in duration.ORDERS)
                    for c in cases if labels[c['id']] == 'safe')
    return (-recovered, best['dev']['loss'], name != 'standard')


def record(run):
    selection = read(run / 'selection.json')
    require(selection['seed'] == 42 and selection['checkpoint_revision'] == checkpoint.REVISION,
            'unexpected seed or checkpoint')
    require(selection['prompt'] == train.dataset.PROMPT and selection['options'] == train.dataset.OPTIONS,
            'prompt changed')
    for name in ('weighted_fit.py', 'train.py', 'duration.py', 'checkpoint.py'):
        require(train.sha(ML / name) == selection['source_sha256'][name], 'fitting code changed')
    require(train.sha(V2 / 'data/dev.jsonl') == selection['dataset']['v2_dev_sha256'],
            'development set changed')
    arms = selection['arms']
    for name in ARMS:
        require(train.sha(run / f'dev-{name}.json') == arms[name]['dev_file_sha256'],
                'development predictions changed')
    require(set(arms) == set(ARMS), 'unexpected arms')
    ranking = {n: validate_choice(run, n, arms[n]) for n in ARMS}
    require(min(ranking, key=ranking.get) == selection['primary_arm'], 'wrong selection')
    prior = read(V1_RUN / 'selection.json')
    require(prior['encoder_sha256'] == selection['encoder_sha256'], 'encoder mismatch')
    heads = {'prior': prior, **arms}
    for name, item in heads.items():
        require(train.sha(weight_path(run, name)) == item['head_file_sha256'], 'head mismatch')
    require(train.sha(V2 / 'holdout-commitment.json') == COMMITMENT, 'commitment changed')
    files = ['selection.json'] + [f'dev-{n}.json' for n in ARMS]
    files += [f'curve-{n}-{s}.json' for n in ARMS for s in duration.SEEDS]
    sources = ['weighted_fit.py', 'weighted_eval.py', 'duration.py', 'train.py',
               'checkpoint.py', 'checkpoint.json', '../datasets/cleanup-v1/dataset.py']
    return {'primary_arm': selection['primary_arm'], 'plan_sha256': train.sha(PLAN),
            'commitment_sha256': COMMITMENT, 'prompt': train.dataset.PROMPT,
            'options': train.dataset.OPTIONS, 'orders': list(duration.ORDERS),
            'checkpoint': checkpoint.REVISION, 'encoder_sha256': selection['encoder_sha256'],
            'sources': {n: train.sha(ML / n) for n in sources},
            'fitting': {n: train.sha(run / n) for n in files},
            'heads': {n: {k: h[k] for k in ('thresholds', 'head_sha256', 'head_file_sha256')}
                      for n, h in heads.items()}}


def weight_path(run, name):
    return V1_RUN / 'head.safetensors' if name == 'prior' else run / f'head-{name}.safetensors'


def evaluate(run, model_dir):
    import torch
    from safetensors.torch import load_file
    frozen = read(run / 'freeze.json')
    require(record(run) == frozen, 'frozen experiment changed')
    require(not (run / 'evaluation.json').exists(), 'evaluation already recorded')
    torch.set_num_threads(4)
    torch.use_deterministic_algorithms(True)
    juri = checkpoint.load_model(model_dir)
    require(train.state_hash(juri.model.enc) == frozen['encoder_sha256'], 'encoder mismatch')
    # No access to sealed files before the checks above.
    commitment = read(V2 / 'holdout-commitment.json')
    raw = (V2 / 'sealed/holdout.jsonl').read_bytes()
    require(hashlib.sha256(raw).hexdigest() == commitment['files']['holdout.jsonl'], 'changed holdout')
    rows = [json.loads(line) for line in raw.splitlines()]
    require(len(rows) == 264 and all(r['split'] == 'holdout' for r in rows), 'wrong split')
    features = train.extract(juri, rows)
    report = {'freeze_sha256': train.sha(run / 'freeze.json'), 'primary_arm': frozen['primary_arm'],
              'labels': dict(Counter(r['label'] for r in rows)), 'models': {}}
    for name, meta in frozen['heads'].items():
        head = juri.model.head
        head.load_state_dict(load_file(str(weight_path(run, name))))
        require(train.state_hash(head) == meta['head_sha256'], 'state mismatch')
        scores = train.scores(head, features)
        require(all(len(order) == len(rows) and all(0 <= p <= 1 for p in order) for order in scores),
                'missing or invalid predictions')
        report['models'][name] = {
            'half': duration.summary(rows, scores, duration.HALF),
            'calibrated': duration.summary(rows, scores, meta['thresholds']),
            'cases': train.juri_report(rows, *scores, meta['thresholds'])['cases']}
    report['rubric_control'] = train.stats(rows, [evidence(r['facts']) for r in rows])
    duration.write(run / 'evaluation.json', report)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('command', choices=['freeze', 'evaluate'])
    parser.add_argument('--run', type=Path, required=True)
    parser.add_argument('--model-dir', type=Path)
    parser.add_argument('--ack-holdout-access', action='store_true')
    args = parser.parse_args()
    if args.command == 'freeze':
        duration.write(args.run / 'freeze.json', record(args.run))
    elif args.ack_holdout_access and args.model_dir:
        evaluate(args.run, args.model_dir)
    else:
        parser.error('evaluation requires --model-dir and --ack-holdout-access')
