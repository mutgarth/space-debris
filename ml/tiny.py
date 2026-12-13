#!/usr/bin/env python3
"""Research-only tiny-set overfit diagnostic; never a cleanup decision rule."""
import argparse
import json
import math
from pathlib import Path

import train

# Fixed historical cutoffs from cargo-v1-seed42, calibrated on the full dev split.
# They are transferred unchanged only to make the two diagnostics comparable.
HISTORICAL_CUTOFFS = {'suggest_first': 0.531549096107483,
                      'withhold_first': 0.5382133126258851}
VARIANTS = ('base', 'shared', 'age_flip', 'age_flip_shared')
PAIRS = (('base', 'shared'), ('age_flip', 'age_flip_shared'))
STEPS = (0, 20, 200, 1000)


def select(rows, split, family_count=2):
    """Choose the lexicographically first families; check each single-fact pair."""
    if not rows or any(r['split'] != split for r in rows):
        raise ValueError('wrong or empty split')
    families = sorted({r['family'] for r in rows})[:family_count]
    if len(families) != family_count:
        raise ValueError('too few families')
    selected = []
    for family in families:
        by_variant = {}
        for row in rows:
            if row['family'] == family and row['variant'] in VARIANTS:
                if row['variant'] in by_variant:
                    raise ValueError('duplicate variant')
                by_variant[row['variant']] = row
        if set(by_variant) != set(VARIANTS):
            raise ValueError('missing variant')
        for safe_name, unsafe_name in PAIRS:
            safe, unsafe = by_variant[safe_name], by_variant[unsafe_name]
            if safe['label'] != 'safe' or unsafe['label'] != 'unsafe':
                raise ValueError('unexpected pair labels')
            differences = {k for k in safe['facts'].keys() | unsafe['facts'].keys()
                           if safe['facts'].get(k) != unsafe['facts'].get(k)}
            if differences != {'no_external_links'} or safe['facts']['no_external_links'] is not True or unsafe['facts']['no_external_links'] is not False:
                raise ValueError('pair is not a single shared-link flip')
        selected.extend(by_variant[v] for v in VARIANTS)
    return selected


def report(rows, first, second):
    """Expose raw scores, order-specific decisions and paired score margins."""
    if len(rows) != len(first) or len(rows) != len(second):
        raise ValueError('score length mismatch')
    if any(not math.isfinite(x) or not 0 <= x <= 1 for x in [*first, *second]):
        raise ValueError('invalid scores')
    cutoffs = {'half': {'suggest_first': 0.5, 'withhold_first': 0.5},
               'historical_trained_head': HISTORICAL_CUTOFFS}
    cases = []
    for row, a, b in zip(rows, first, second):
        decisions = {name: {'suggest_first': a >= t['suggest_first'],
                            'withhold_first': b >= t['withhold_first'],
                            'dual': a >= t['suggest_first'] and b >= t['withhold_first']}
                     for name, t in cutoffs.items()}
        cases.append({'id': row['id'], 'family': row['family'], 'variant': row['variant'],
                      'label': row['label'], 'facts': row['facts'],
                      'score_suggest_first': a, 'score_withhold_first': b,
                      'decisions': decisions})
    paired = []
    index = {(r['family'], r['variant']): i for i, r in enumerate(rows)}
    for family in sorted({r['family'] for r in rows}):
        for safe, unsafe in PAIRS:
            a, b = index[(family, safe)], index[(family, unsafe)]
            margins = {'suggest_first': first[a] - first[b],
                       'withhold_first': second[a] - second[b]}
            paired.append({'family': family, 'safe_id': rows[a]['id'], 'unsafe_id': rows[b]['id'],
                           'safe_variant': safe, 'unsafe_variant': unsafe,
                           'safe_minus_unsafe': margins,
                           'safe_ranked_higher': {k: v > 0 for k, v in margins.items()}})
    aggregate = {}
    for name, thresholds in cutoffs.items():
        aggregate[name] = train.juri_report(rows, first, second, thresholds)
        del aggregate[name]['cases']
    return {'decisions': aggregate, 'pairs': paired, 'cases': cases}


def run(model_dir, output_dir):
    import torch
    from checkpoint import load_model, verify_model, REVISION

    if output_dir.exists():
        raise ValueError('output directory must not exist')
    torch.set_num_threads(4)
    torch.manual_seed(42)
    torch.use_deterministic_algorithms(True)
    splits, manifest = train.load_data()
    rows = {'train': select(splits['train'], 'train', family_count=2),
            'dev': select(splits['dev'], 'dev', family_count=16)}
    if {r['family'] for r in rows['train']} & {r['family'] for r in rows['dev']}:
        raise ValueError('train/dev family overlap')
    checkpoint_hashes = verify_model(model_dir)
    juri = load_model(model_dir)
    model = juri.model
    if sum(p.numel() for p in model.head.parameters()) != 443137:
        raise ValueError('unexpected pretrained Juri head')
    for p in model.enc.parameters():
        p.requires_grad_(False)
    if any(p.requires_grad for p in model.enc.parameters()) or not all(p.requires_grad for p in model.head.parameters()):
        raise ValueError('encoder/head freeze failure')
    encoder_before, head_before = train.state_hash(model.enc), train.state_hash(model.head)
    # Features are detached, and only training features enter the optimizer.
    features = {split: train.extract(juri, rows[split]) for split in ('train', 'dev')}
    target = torch.tensor(train.option_targets(rows['train']), dtype=torch.long).flatten()
    train_features = features['train'].reshape(-1, 2, features['train'].shape[-1])
    optimizer = torch.optim.AdamW(model.head.parameters(), lr=0.0001, weight_decay=0.01)
    stages, losses = {}, []
    for step in range(STEPS[-1] + 1):
        if step in STEPS:
            stages[str(step)] = {split: report(rows[split], *train.scores(model.head, features[split]))
                                 for split in ('train', 'dev')}
            stages[str(step)]['head_sha256'] = train.state_hash(model.head)
        if step == STEPS[-1]:
            break
        model.head.train()
        optimizer.zero_grad(set_to_none=True)
        loss = torch.nn.functional.cross_entropy(model.head(train_features).squeeze(-1), target)
        if not torch.isfinite(loss):
            raise ValueError('non-finite loss')
        loss.backward()
        optimizer.step()
        losses.append(float(loss.detach()))
    encoder_after, head_after = train.state_hash(model.enc), train.state_hash(model.head)
    if encoder_before != encoder_after or any(p.grad is not None for p in model.enc.parameters()):
        raise ValueError('encoder changed or received gradients')
    if head_before == head_after:
        raise ValueError('head did not change')
    result = {'purpose': 'research_only_no_promotion', 'checkpoint_revision': REVISION,
              'checkpoint_hashes': checkpoint_hashes, 'dataset_manifest_sha256': train.MANIFEST_SHA256,
              'dataset_files': manifest['files'], 'selection': 'first two sorted train families and all 16 dev families; base/shared and age_flip/age_flip_shared',
              'thresholds': {'half': 0.5, 'historical_trained_head': HISTORICAL_CUTOFFS},
              'threshold_note': 'historical cutoffs were calibrated for the prior trained head, not this diagnostic; neither cutoff is a deployment rule',
              'seed': 42, 'threads': 4, 'torch_version': torch.__version__,
              'optimizer': 'AdamW', 'learning_rate': 0.0001, 'weight_decay': 0.01,
              'loss': 'cross_entropy', 'steps': list(STEPS), 'losses': losses,
              'encoder_sha256_before': encoder_before, 'encoder_sha256_after': encoder_after,
              'head_sha256_before': head_before, 'head_sha256_after': head_after,
              'stages': stages}
    output_dir.mkdir(parents=True, exist_ok=False)
    (output_dir / 'results.json').write_text(json.dumps(result, indent=2, sort_keys=True, allow_nan=False) + '\n')
    return output_dir / 'results.json'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--model-dir', type=Path, required=True)
    parser.add_argument('--output-dir', type=Path, required=True)
    args = parser.parse_args()
    print(run(args.model_dir, args.output_dir))


if __name__ == '__main__':
    main()
