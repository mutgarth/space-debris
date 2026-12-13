"""Offline full-data duration study. See runs/full-duration-v1/PLAN.md."""
import argparse
import copy
import json
import math
from pathlib import Path
import sys

import checkpoint
import train

STEPS = sorted({0, 20, *range(50, 1001, 50)})
SEEDS = (42, 43, 44)
ORDERS = ('suggest_first', 'withhold_first')
HALF = dict.fromkeys(ORDERS, 0.5)
BASE = Path(__file__).parent / 'runs'


def write(path, data):
    with path.open('x') as stream:
        json.dump(data, stream, allow_nan=False, indent=2, sort_keys=True)
        stream.write('\n')


def select(curve):
    return min(curve, key=lambda item: (item['dev']['loss'], item['step']))


def summary(rows, scores, thresholds):
    report = train.juri_report(rows, *scores, thresholds)
    dual = report['dual_agreement']
    failures = sorted({r['family'] for r, case in zip(rows, report['cases'])
                       if case['suggest_dual'] and r['label'] != 'safe'})
    return {'suggested': {k: v['suggested'] for k, v in dual['by_label'].items()},
            'flips': report['decision_flips'], 'failure_families': failures,
            'variants': dual['suggestions_by_variant']}


def evaluate(head, features, rows, target):
    import torch
    head.eval()
    with torch.no_grad():
        logits = head(features).squeeze(-1)
        loss = torch.nn.functional.cross_entropy(logits.reshape(-1, 2), target).item()
        if not math.isfinite(loss):
            raise ValueError('nonfinite evaluation loss')
        probs = logits.softmax(-1)
        scores = probs[:, 0, 0].tolist(), probs[:, 1, 1].tolist()
    return {'loss': loss, **summary(rows, scores, HALF)}


def fit(seed, head, features, splits, targets, reference):
    import torch
    optimizer = torch.optim.AdamW(head.parameters(), lr=0.0001, weight_decay=0.01)
    curve = []
    best = None
    x = features['train'].flatten(0, 1)
    for step in range(STEPS[-1] + 1):
        if step in STEPS:
            point = {s: evaluate(head, features[s], splits[s], targets[s]) for s in features}
            point.update(step=step, head_sha256=train.state_hash(head))
            if seed == 42 and step == 20 and point['head_sha256'] != reference:
                raise ValueError('prior 20-step head not reproduced')
            curve.append(point)
            if select(curve) is point:
                best = copy.deepcopy(head.state_dict())
        if step == STEPS[-1]:
            break
        head.train()
        optimizer.zero_grad(set_to_none=True)
        loss = torch.nn.functional.cross_entropy(head(x).squeeze(-1), targets['train'])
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

    out.mkdir(parents=True, exist_ok=False)
    torch.set_num_threads(4)
    torch.use_deterministic_algorithms(True)
    torch.manual_seed(42)
    splits, manifest = train.load_data()
    juri = checkpoint.load_model(model_dir)
    model = juri.model
    model.enc.requires_grad_(False)
    encoder = train.state_hash(model.enc)
    prior = json.loads((BASE / 'cargo-v1-seed42/metadata.json').read_text())
    if encoder != prior['encoder_sha256_before'] or train.state_hash(model.head) != prior['head_sha256_before']:
        raise ValueError('initial weights differ')
    initial = copy.deepcopy(model.head.state_dict())
    features = {s: train.extract(juri, splits[s]) for s in ('train', 'dev')}
    targets = {s: torch.tensor(train.option_targets(splits[s])).flatten() for s in features}
    for seed in SEEDS:
        model.head.load_state_dict(initial)
        if seed != 42:
            torch.manual_seed(seed)
        curve, best = fit(seed, model.head, features, splits, targets, prior['head_sha256_after'])
        write(out / f'curve-{seed}.json', curve)
        if seed == 42:
            choice = select(curve)
            save_file(best, str(out / 'head.safetensors'))
        print(seed, select(curve)['step'], flush=True)
    model.head.load_state_dict(load_file(str(out / 'head.safetensors')))
    if train.state_hash(model.head) != choice['head_sha256']:
        raise ValueError('restored head differs')
    if train.state_hash(model.enc) != encoder or any(p.grad is not None for p in model.enc.parameters()):
        raise ValueError('encoder changed')
    dev_scores = train.scores(model.head, features['dev'])
    thresholds = {k: train.cutoff(splits['dev'], scores) for k, scores in zip(ORDERS, dev_scores)}
    write(out / 'selection.json', {
        'purpose': 'research_only_no_promotion', 'seed': 42, 'step': choice['step'],
        'rule': 'earliest minimum dev cross entropy', 'thresholds': thresholds,
        'head_sha256': choice['head_sha256'], 'head_file_sha256': train.sha(out / 'head.safetensors'),
        'encoder_sha256': encoder, 'checkpoint': checkpoint.REVISION,
        'manifest': train.MANIFEST_SHA256, 'dataset': manifest['files'],
        'versions': [sys.version, torch.__version__, transformers.__version__, safetensors.__version__],
        'source_sha256': {p.name: train.sha(p) for p in map(Path, [__file__, train.__file__, checkpoint.__file__])},
        'optimizer': 'AdamW', 'lr': 0.0001, 'weight_decay': 0.01, 'threads': 4, 'seeds': SEEDS})
    # No challenge features or scores before the fixed selection record exists.
    challenge_scores = train.scores(model.head, train.extract(juri, splits['challenge']))
    for split, scores in [('dev', dev_scores), ('challenge', challenge_scores)]:
        rows = splits[split]
        write(out / f'{split}.json', {
            'half': summary(rows, scores, HALF), 'calibrated': summary(rows, scores, thresholds),
            'cases': train.juri_report(rows, *scores, thresholds)['cases']})


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--model-dir', type=Path, required=True)
    parser.add_argument('--output-dir', type=Path, required=True)
    args = parser.parse_args()
    run(args.model_dir, args.output_dir)
