#!/usr/bin/env python3
"""Offline research: fit the pretrained Juri head on synthetic Cargo safety data."""
import argparse
import hashlib
import json
import math
import os
import random
import sys
from collections import Counter
from pathlib import Path

os.environ['HF_HUB_OFFLINE'] = '1'
os.environ['TRANSFORMERS_OFFLINE'] = '1'
os.environ['TOKENIZERS_PARALLELISM'] = 'false'
ROOT = Path(__file__).resolve().parents[1]
DATASET = ROOT / 'datasets' / 'cleanup-v1'
sys.path.insert(0, str(DATASET))
import dataset
import baseline

MANIFEST_SHA256 = '00caad4b0897fc033e5135375d8e34928309f71aed8511e520fe7d957aff126d'


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def load_data():
    folder = DATASET / 'data'
    manifest_path = folder / 'manifest.json'
    if sha(manifest_path) != MANIFEST_SHA256:
        raise ValueError('dataset manifest checksum mismatch')
    manifest = json.loads(manifest_path.read_text())
    if manifest['rubric'] != dataset.VERSION or manifest['use'] != 'research_only':
        raise ValueError('unexpected dataset provenance')
    if sha(DATASET / 'dataset.py') != manifest['generator_sha256'] or sha(DATASET / 'seeds.json') != manifest['seed_sha256']:
        raise ValueError('dataset generator or seed checksum mismatch')
    for name, expected in manifest['files'].items():
        if Path(name).name != name or sha(folder / name) != expected:
            raise ValueError(f'dataset checksum mismatch: {name}')
    splits = {}
    families, ids = set(), set()
    for split in ('train', 'dev', 'challenge'):
        rows = dataset.load_lines(folder / (split + '.jsonl'))
        family_set = {r['family'] for r in rows}
        if families & family_set:
            raise ValueError('family overlap')
        families |= family_set
        if Counter(r['label'] for r in rows) != Counter(manifest['counts'][split]['labels']) or len(family_set) != manifest['counts'][split]['families']:
            raise ValueError('dataset counts mismatch')
        for r in rows:
            if r['split'] != split or r['source'] != 'synthetic' or r['label_source'] != 'codex_template' or r['rubric'] != dataset.VERSION:
                raise ValueError('unexpected row provenance')
            dataset.check_label(r['facts'], r['label'], r['reason'])
            if r['id'] != dataset.digest(dataset.encode(r['facts'])) or r['id'] in ids:
                raise ValueError('duplicate or changed facts')
            ids.add(r['id'])
        if json.loads((folder / (split + '.action.json')).read_text()) != dataset.juri(rows, True):
            raise ValueError('action export mismatch')
        splits[split] = rows
    return splits, manifest


def cutoff(rows, scores):
    """Lowest cutoff that withholds all development non-safe rows, including uncertain."""
    negatives = [s for r, s in zip(rows, scores) if r['label'] != 'safe']
    if len(scores) != len(rows) or not negatives or not all(math.isfinite(s) and 0 <= s <= 1 for s in scores):
        raise ValueError('invalid development scores')
    return math.nextafter(max(negatives), math.inf)


def stats(rows, decisions):
    if len(rows) != len(decisions):
        raise ValueError('decision length mismatch')
    by_label = {}
    for label in ('safe', 'unsafe', 'uncertain'):
        n = sum(r['label'] == label for r in rows)
        yes = sum(d for r, d in zip(rows, decisions) if r['label'] == label)
        by_label[label] = {'n': n, 'suggested': yes}
    n = len(rows)
    return {'by_label': by_label, 'safety_failures': by_label['unsafe']['suggested'] + by_label['uncertain']['suggested'],
            'safe_recall': by_label['safe']['suggested'] / by_label['safe']['n'] if by_label['safe']['n'] else None,
            'coverage': sum(decisions) / n if n else None,
            'suggestions_by_variant': dict(sorted(Counter(r['variant'] for r, d in zip(rows, decisions) if d).items()))}


def juri_report(rows, first, second, thresholds):
    a = [s >= thresholds['suggest_first'] for s in first]
    b = [s >= thresholds['withhold_first'] for s in second]
    cases = [{'id': r['id'], 'label': r['label'], 'variant': r['variant'],
              'score_suggest_first': x, 'score_withhold_first': y,
              'suggest_suggest_first': p, 'suggest_withhold_first': q, 'suggest_dual': p and q}
             for r, x, y, p, q in zip(rows, first, second, a, b)]
    return {'suggest_first': stats(rows, a), 'withhold_first': stats(rows, b),
            'dual_agreement': stats(rows, [x and y for x, y in zip(a, b)]),
            'decision_flips': sum(x != y for x, y in zip(a, b)), 'cases': cases}


def logistic_report(rows, scores, threshold):
    decisions = [s >= threshold for s in scores]
    return {'metrics': stats(rows, decisions), 'cases': [
        {'id': r['id'], 'label': r['label'], 'variant': r['variant'], 'score': s, 'suggest': d}
        for r, s, d in zip(rows, scores, decisions)]}


def option_targets(rows):
    """Option positions for Suggest-first, then Withhold-first."""
    return [[0, 1] if r['label'] == 'safe' else [1, 0] for r in rows]


def state_hash(module):
    h = hashlib.sha256()
    for name, value in sorted(module.state_dict().items()):
        t = value.detach().cpu().contiguous()
        h.update(name.encode() + b'\0' + str(t.dtype).encode() + b'\0' + str(tuple(t.shape)).encode() + b'\0')
        h.update(t.numpy().tobytes())
    return h.hexdigest()


def extract(juri, rows):
    import torch
    captured = []
    def hook(_module, inputs):
        captured.append(inputs[0].detach().clone())
    handle = juri.model.head.register_forward_pre_hook(hook)
    features = []
    try:
        juri.model.eval()
        with torch.no_grad():
            for row in rows:
                pair = []
                for order in (0, 1):
                    question = {'route': {'type': 'choice', 'instructions': dataset.PROMPT,
                                          'options': {str(k): dataset.OPTIONS[k] for k in (order, 1-order)}}}
                    _, args = juri.build(dataset.encode(row['facts']), question)
                    count = len(captured)
                    juri.model(*args)
                    if len(captured) != count + 1 or captured[-1].shape != (1, 2, 1152):
                        raise ValueError('unexpected head feature shape')
                    pair.append(captured.pop().squeeze(0))
                features.append(torch.stack(pair))
    finally:
        handle.remove()
    return torch.stack(features)


def scores(head, features):
    import torch
    head.eval()
    with torch.no_grad():
        logits = head(features).squeeze(-1)
        probs = logits.softmax(-1)
    return probs[:, 0, 0].tolist(), probs[:, 1, 1].tolist()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--model-dir', type=Path, required=True)
    parser.add_argument('--output-dir', type=Path, required=True)
    parser.add_argument('--epochs', type=int, default=20)
    parser.add_argument('--learning-rate', type=float, default=0.0001)
    parser.add_argument('--seed', type=int, default=42)
    args = parser.parse_args()
    if args.output_dir.exists():
        parser.error('output directory must not exist')
    if not 1 <= args.epochs <= 100 or not 0 < args.learning_rate <= 0.01:
        parser.error('invalid training parameters')
    import torch
    from safetensors.torch import save_file
    from checkpoint import load_model, verify_model, REVISION
    torch.set_num_threads(4)
    torch.manual_seed(args.seed)
    random.seed(args.seed)
    torch.use_deterministic_algorithms(True)
    splits, manifest = load_data()
    hashes = verify_model(args.model_dir)
    juri = load_model(args.model_dir)
    model = juri.model
    if sum(p.numel() for p in model.head.parameters()) != 443137:
        raise ValueError('unexpected pretrained Juri head')
    for p in model.enc.parameters():
        p.requires_grad_(False)
    if any(p.requires_grad for p in model.enc.parameters()) or not all(p.requires_grad for p in model.head.parameters()):
        raise ValueError('encoder/head freeze failure')
    encoder_before = state_hash(model.enc)
    head_before = state_hash(model.head)
    # Challenge features and scores are computed only after training and calibration.
    train_f = extract(juri, splits['train'])
    dev_f = extract(juri, splits['dev'])
    frozen_dev = scores(model.head, dev_f)
    frozen_thresholds = dict(zip(('suggest_first', 'withhold_first'), (cutoff(splits['dev'], x) for x in frozen_dev)))
    initial_head = {k: v.detach().clone() for k, v in model.head.state_dict().items()}
    # Each example is seen in both orders; safe selects Suggest, every other class Withhold.
    target = torch.tensor(option_targets(splits['train']), dtype=torch.long).flatten()
    train_f = train_f.reshape(-1, 2, train_f.shape[-1])
    optimizer = torch.optim.AdamW(model.head.parameters(), lr=args.learning_rate, weight_decay=0.01)
    losses = []
    for _ in range(args.epochs):
        model.enc.eval()
        model.head.train()
        optimizer.zero_grad(set_to_none=True)
        loss = torch.nn.functional.cross_entropy(model.head(train_f).squeeze(-1), target)
        loss.backward()
        optimizer.step()
        losses.append(float(loss.detach()))
    model.head.eval()
    if state_hash(model.enc) != encoder_before:
        raise ValueError('encoder changed during training')
    trained_head_hash = state_hash(model.head)
    if trained_head_hash == head_before:
        raise ValueError('head did not change')
    trained_dev = scores(model.head, dev_f)
    trained_thresholds = dict(zip(('suggest_first', 'withhold_first'), (cutoff(splits['dev'], x) for x in trained_dev)))
    controls = {}
    for name, include in (('binary_logistic', False), ('action_logistic', True)):
        weights = baseline.fit(splits['train'], include)
        dev = [baseline.predict(weights, baseline.features(r['facts'])) for r in splits['dev']]
        controls[name] = {'weights': weights, 'threshold': cutoff(splits['dev'], dev), 'dev_scores': dev}
    # No challenge scores have been used for training, tuning or threshold selection.
    challenge_f = extract(juri, splits['challenge'])
    trained_challenge = scores(model.head, challenge_f)
    trained_state = {k: v.detach().clone().contiguous() for k, v in model.head.state_dict().items()}
    model.head.load_state_dict(initial_head)
    frozen_challenge = scores(model.head, challenge_f)
    model.head.load_state_dict(trained_state)
    results = {'models': {}}
    for name, threshold, dev, challenge in (
        ('frozen_juri', frozen_thresholds, frozen_dev, frozen_challenge),
        ('trained_juri', trained_thresholds, trained_dev, trained_challenge)):
        results['models'][name] = {'thresholds': threshold,
            'dev': juri_report(splits['dev'], *dev, threshold),
            'challenge': juri_report(splits['challenge'], *challenge, threshold)}
    for name, item in controls.items():
        challenge = [baseline.predict(item['weights'], baseline.features(r['facts'])) for r in splits['challenge']]
        results['models'][name] = {'threshold': item['threshold'], 'weights': item['weights'],
            'dev': logistic_report(splits['dev'], item['dev_scores'], item['threshold']),
            'challenge': logistic_report(splits['challenge'], challenge, item['threshold'])}
    import transformers, safetensors
    metadata = {'purpose': 'research_only_no_promotion', 'checkpoint_revision': REVISION,
        'checkpoint_hashes': hashes, 'dataset_manifest_sha256': MANIFEST_SHA256,
        'dataset_files': manifest['files'], 'encoder_sha256_before': encoder_before,
        'encoder_sha256_after': state_hash(model.enc), 'head_sha256_before': head_before,
        'head_sha256_after': trained_head_hash, 'head_parameters': 443137,
        'epochs': args.epochs, 'learning_rate': args.learning_rate, 'seed': args.seed,
        'optimizer': 'AdamW', 'weight_decay': 0.01, 'loss': 'cross_entropy', 'losses': losses,
        'threads': 4, 'torch_version': torch.__version__, 'transformers_version': transformers.__version__,
        'safetensors_version': safetensors.__version__, 'python_version': sys.version,
        'threshold_rule': 'smallest representable float above maximum development unsafe or uncertain score; >= cutoff suggests'}
    args.output_dir.mkdir(parents=True, exist_ok=False)
    save_file(trained_state, str(args.output_dir / 'head.safetensors'))
    metadata['head_file_sha256'] = sha(args.output_dir / 'head.safetensors')
    for name, value in (('metadata.json', metadata), ('results.json', results)):
        (args.output_dir / name).write_text(json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + '\n')
    print(json.dumps({'output': str(args.output_dir), 'head_sha256': metadata['head_file_sha256']}))

if __name__ == '__main__':
    main()
