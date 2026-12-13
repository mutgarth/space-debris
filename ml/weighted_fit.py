"""Offline, development-only comparison of standard and action-weighted Juri heads."""
import argparse
import copy
from collections import Counter
import json
import math
from pathlib import Path
import sys

import checkpoint
import duration
import train

V2 = train.ROOT / 'datasets' / 'cleanup-v2'
V2_MANIFEST_SHA256 = 'd9793e7c07e22a4fcd4f057bb4a5277fa6b6de2f989450058a31c0762c6b13c8'
ARMS = ('standard', 'weighted')


def _manifest(path, expected):
    if train.sha(path) != expected:
        raise ValueError('dataset manifest checksum mismatch')
    return json.loads(path.read_text())


def _checked_file(folder, manifest, name):
    if train.sha(folder / name) != manifest['files'][name]:
        raise ValueError(f'dataset checksum mismatch: {name}')


def _validate_rows(rows, split, rubric, counts):
    if (Counter(r['label'] for r in rows) != Counter(counts['labels']) or
            len({r['family'] for r in rows}) != counts['families']):
        raise ValueError('dataset counts mismatch')
    for row in rows:
        if (row['split'] != split or row['rubric'] != rubric or
                row['source'] != 'synthetic' or row['label_source'] != 'codex_template'):
            raise ValueError('unexpected row provenance')
        train.dataset.check_label(row['facts'], row['label'], row['reason'])
        if row['id'] != train.dataset.digest(train.dataset.encode(row['facts'])):
            raise ValueError('changed facts')


def validate_separation(train_rows, dev_rows):
    if {r['family'] for r in train_rows} & {r['family'] for r in dev_rows}:
        raise ValueError('family overlap')
    ids = [r['id'] for r in train_rows + dev_rows]
    if len(ids) != len(set(ids)):
        raise ValueError('duplicate facts')


def load_data():
    """Verify fitting inputs without reading either old challenge or sealed files."""
    v1folder, v2folder = train.DATASET / 'data', V2 / 'data'
    v1 = _manifest(v1folder / 'manifest.json', train.MANIFEST_SHA256)
    v2 = _manifest(v2folder / 'manifest.json', V2_MANIFEST_SHA256)
    if (v1['rubric'] != train.dataset.VERSION or v1['use'] != 'research_only' or
            v2['version'] != 'cargo-safety-v2' or v2['use'] != 'research_only'):
        raise ValueError('unexpected dataset provenance')
    if (train.sha(train.DATASET / 'dataset.py') != v1['generator_sha256'] or
            train.sha(train.DATASET / 'seeds.json') != v1['seed_sha256'] or
            train.sha(V2 / 'dataset.py') != v2['generator_sha256']):
        raise ValueError('dataset source checksum mismatch')
    _checked_file(v1folder, v1, 'train.jsonl')
    for name in ('train.jsonl', 'dev.jsonl'):
        _checked_file(v2folder, v2, name)
    if v2['v1_inputs_sha256']['train.jsonl'] != v1['files']['train.jsonl']:
        raise ValueError('v1 input mismatch')
    a = (v1folder / 'train.jsonl').read_bytes()
    b = (v2folder / 'train.jsonl').read_bytes()
    combined = (v2folder / 'combined-train.jsonl').read_bytes()
    if combined != a + b:
        raise ValueError('combined training membership mismatch')
    v1rows = train.dataset.load_lines(v1folder / 'train.jsonl')
    v2rows = train.dataset.load_lines(v2folder / 'train.jsonl')
    dev = train.dataset.load_lines(v2folder / 'dev.jsonl')
    _validate_rows(v1rows, 'train', train.dataset.VERSION, v1['counts']['train'])
    for rows, split in ((v2rows, 'train'), (dev, 'dev')):
        _validate_rows(rows, split, v2['version'], v2['counts'][split])
    rows = v1rows + v2rows
    validate_separation(rows, dev)
    if len(rows) != 944 or len(dev) != 384 or Counter(r['label'] for r in rows) != {'safe': 144, 'unsafe': 192, 'uncertain': 608}:
        raise ValueError('unexpected fitting cohort')
    return {'train': rows, 'dev': dev}, {
        'v1_manifest_sha256': train.MANIFEST_SHA256, 'v2_manifest_sha256': V2_MANIFEST_SHA256,
        'v1_train_sha256': train.sha(v1folder / 'train.jsonl'),
        'v2_train_sha256': train.sha(v2folder / 'train.jsonl'),
        'combined_train_sha256': train.sha(v2folder / 'combined-train.jsonl'),
        'v2_dev_sha256': train.sha(v2folder / 'dev.jsonl'),
        'counts': {s: dict(Counter(r['label'] for r in rs)) for s, rs in [('train', rows), ('dev', dev)]}}


def action_weights(rows):
    """Equal total weight for Suggest and Withhold, repeated over both orders."""
    safe = sum(r['label'] == 'safe' for r in rows)
    other = len(rows) - safe
    if not safe or not other:
        raise ValueError('both action classes required')
    return [len(rows) / (2 * (safe if r['label'] == 'safe' else other)) for r in rows]


def select_arm(arms):
    return min(ARMS, key=lambda name: (-arms[name]['safe_dual_suggestions'],
                                       arms[name]['dev_loss'], ARMS.index(name)))


def fit(head, features, rows, targets, arm, seed):
    import torch
    torch.manual_seed(seed)
    optimizer = torch.optim.AdamW(head.parameters(), lr=0.0001, weight_decay=0.01)
    weights = torch.tensor(action_weights(rows['train']), dtype=features['train'].dtype).repeat_interleave(2)
    x = features['train'].flatten(0, 1)
    curve, best = [], None
    for step in range(duration.STEPS[-1] + 1):
        if step in duration.STEPS:
            point = {s: duration.evaluate(head, features[s], rows[s], targets[s]) for s in ('train', 'dev')}
            point.update(step=step, head_sha256=train.state_hash(head))
            curve.append(point)
            if seed == 42 and duration.select(curve) is point:
                best = copy.deepcopy(head.state_dict())
        if step == duration.STEPS[-1]:
            break
        head.train()
        optimizer.zero_grad(set_to_none=True)
        losses = torch.nn.functional.cross_entropy(head(x).squeeze(-1), targets['train'], reduction='none')
        loss = losses.mean() if arm == 'standard' else (losses * weights).mean()
        if not torch.isfinite(loss):
            raise ValueError('nonfinite training loss')
        loss.backward()
        optimizer.step()
    return curve, best


def run(model_dir, out):
    import torch
    import transformers
    import safetensors
    from safetensors.torch import save_file, load_file

    if out.exists():
        raise ValueError('output directory must not exist')
    torch.set_num_threads(4)
    torch.use_deterministic_algorithms(True)
    torch.manual_seed(42)
    rows, data_info = load_data()
    hashes = checkpoint.verify_model(model_dir)
    juri = checkpoint.load_model(model_dir)
    model = juri.model
    model.enc.requires_grad_(False)
    if any(p.requires_grad for p in model.enc.parameters()) or not all(p.requires_grad for p in model.head.parameters()):
        raise ValueError('encoder/head freeze failure')
    encoder, head_initial = train.state_hash(model.enc), train.state_hash(model.head)
    prior = json.loads((duration.BASE / 'cargo-v1-seed42/metadata.json').read_text())
    if encoder != prior['encoder_sha256_before'] or head_initial != prior['head_sha256_before']:
        raise ValueError('initial weights differ')
    initial = copy.deepcopy(model.head.state_dict())
    features = {s: train.extract(juri, rows[s]) for s in ('train', 'dev')}
    targets = {s: torch.tensor(train.option_targets(rows[s]), dtype=torch.long).flatten() for s in features}
    out.mkdir(parents=True, exist_ok=False)
    arms = {}
    for arm in ARMS:
        for seed in duration.SEEDS:
            model.head.load_state_dict(initial)
            curve, best = fit(model.head, features, rows, targets, arm, seed)
            duration.write(out / f'curve-{arm}-{seed}.json', curve)
            if seed == 42:
                choice = duration.select(curve)
                path = out / f'head-{arm}.safetensors'
                save_file(best, str(path))
                model.head.load_state_dict(load_file(str(path)))
                if train.state_hash(model.head) != choice['head_sha256']:
                    raise ValueError('restored head differs')
                scores = train.scores(model.head, features['dev'])
                thresholds = {k: train.cutoff(rows['dev'], score) for k, score in zip(duration.ORDERS, scores)}
                report = train.juri_report(rows['dev'], *scores, thresholds)
                dev = {'half': duration.summary(rows['dev'], scores, duration.HALF),
                       'calibrated': duration.summary(rows['dev'], scores, thresholds), 'cases': report['cases']}
                duration.write(out / f'dev-{arm}.json', dev)
                arms[arm] = {'step': choice['step'], 'dev_loss': choice['dev']['loss'],
                             'safe_dual_suggestions': report['dual_agreement']['by_label']['safe']['suggested'],
                             'thresholds': thresholds, 'head_sha256': choice['head_sha256'],
                             'head_file': path.name, 'head_file_sha256': train.sha(path),
                             'dev_file_sha256': train.sha(out / f'dev-{arm}.json')}
            print(arm, seed, duration.select(curve)['step'], flush=True)
    if train.state_hash(model.enc) != encoder or any(p.grad is not None for p in model.enc.parameters()):
        raise ValueError('encoder changed')
    duration.write(out / 'selection.json', {
        'purpose': 'research_only_no_promotion', 'primary_arm': select_arm(arms), 'arms': arms,
        'seed': 42, 'seeds': duration.SEEDS, 'steps': duration.STEPS,
        'checkpoint_rule': 'earliest minimum unweighted development cross entropy',
        'arm_rule': 'most calibrated dual safe development suggestions, then lower development cross entropy, then standard',
        'threshold_rule': 'nextafter maximum development non-safe score toward positive infinity, separately for each option order',
        'encoder_sha256': encoder, 'initial_head_sha256': head_initial,
        'checkpoint_revision': checkpoint.REVISION, 'checkpoint_hashes': hashes, 'dataset': data_info,
        'prompt': train.dataset.PROMPT, 'options': train.dataset.OPTIONS,
        'projection': 'canonical JSON serialization of facts only',
        'source_sha256': {p.name: train.sha(p) for p in map(Path, [__file__, duration.__file__, train.__file__, checkpoint.__file__])},
        'optimizer': 'AdamW', 'learning_rate': 0.0001, 'weight_decay': 0.01,
        'weighted_loss': 'per-row inverse binary action frequency, repeated for both orders; mean over orders and rows',
        'action_weights': dict(zip(('safe', 'non_safe'), (len(rows['train']) / (2 * 144), len(rows['train']) / (2 * 800)))),
        'threads': 4, 'versions': [sys.version, torch.__version__, transformers.__version__, safetensors.__version__]})


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--model-dir', type=Path, required=True)
    parser.add_argument('--output-dir', type=Path, required=True)
    args = parser.parse_args()
    run(args.model_dir, args.output_dir)
