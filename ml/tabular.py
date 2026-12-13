#!/usr/bin/env python3
"""Train reproducible, research-only tabular baselines on the pinned fitting splits."""
import argparse
import json
import math
import platform
from pathlib import Path
import sys

import numpy as np
import scipy
import sklearn
from sklearn.ensemble import GradientBoostingClassifier
from sklearn.linear_model import LogisticRegression
from sklearn.tree import DecisionTreeClassifier

import train
import weighted_fit

NUMERIC = (('allocated_mib', 1024.0), ('days_idle', 365.0),
           ('entry_count', 100.0), ('manifest_days_idle', 365.0))
OPTIONAL = {'entry_count', 'manifest_days_idle'}
FLAGS = ('verified_layout', 'no_external_links')
CATEGORIES = {
    'kind': ('artifact_group', 'incremental', 'dependency_directory', 'build_directory', 'fingerprints', 'other_tool'),
    'lock': ('lock_available_at_probe', 'lock_unavailable', 'unknown'),
    'rebuild': ('recognized_incremental', 'recognized_artifact', 'unknown'),
    'worktree': ('confirmed_linked', 'unknown'),
}
FEATURE_NAMES = tuple(
    name for key, _ in NUMERIC for name in ((key, key + '_missing') if key in OPTIONAL else (key,))
) + FLAGS + tuple(f'{key}={value}' for key, values in CATEGORIES.items() for value in values) + ('allocated_mib_zero', 'entry_count_zero')


def vectorize(facts):
    """Closed, explicit projection from typed v1 facts; never use row metadata."""
    train.dataset.validate(facts)
    values = []
    for key, scale in NUMERIC:
        value = facts[key]
        values.append(0.0 if value is None else value / scale)
        if key in OPTIONAL:
            values.append(float(value is None))
    values.extend(float(facts[key]) for key in FLAGS)
    for key, choices in CATEGORIES.items():
        values.extend(float(facts[key] == choice) for choice in choices)
    values.extend((float(facts['allocated_mib'] == 0), float(facts['entry_count'] == 0)))
    return values


def matrix(rows):
    return np.asarray([vectorize(row['facts']) for row in rows], dtype=np.float64)


def models():
    # Fixed before training: no tuning or model selection on development data.
    return {
        'logistic': LogisticRegression(solver='lbfgs', C=1.0, max_iter=2000, random_state=42),
        'decision_tree': DecisionTreeClassifier(max_depth=12, min_samples_leaf=1, random_state=42),
        'gradient_boosting': GradientBoostingClassifier(n_estimators=100, learning_rate=0.1,
                                                         max_depth=3, random_state=42),
    }


def export_tree(estimator, classifier=False):
    t = estimator.tree_
    nodes = []
    for i in range(t.node_count):
        if t.children_left[i] == -1:
            value = float(t.value[i, 0, 1] / sum(t.value[i, 0])) if classifier else float(t.value[i, 0, 0])
            nodes.append({'value': value})
        else:
            nodes.append({'feature': int(t.feature[i]), 'threshold': float(t.threshold[i]),
                          'left': int(t.children_left[i]), 'right': int(t.children_right[i])})
    return nodes


def export_model(name, model, threshold):
    data = {'schema_version': 1, 'model_type': name, 'feature_names': list(FEATURE_NAMES),
            'threshold': threshold}
    if name == 'logistic':
        data.update(intercept=float(model.intercept_[0]), coefficients=model.coef_[0].tolist())
    elif name == 'decision_tree':
        data['nodes'] = export_tree(model, classifier=True)
    elif name == 'gradient_boosting':
        data.update(initial_raw_score=float(model._raw_predict_init(np.zeros((1, len(FEATURE_NAMES))))[0, 0]),
                    learning_rate=float(model.learning_rate),
                    trees=[export_tree(estimator[0]) for estimator in model.estimators_])
    else:
        raise ValueError('unknown model')
    return data


def sigmoid(value):
    if value >= 0:
        return 1.0 / (1.0 + math.exp(-value))
    e = math.exp(value)
    return e / (1.0 + e)


def exported_score(model, features):
    """Reference for native inference; sklearn trees cast feature inputs to float32."""
    def tree(nodes):
        i = 0
        while 'value' not in nodes[i]:
            n = nodes[i]
            i = n['left'] if float(np.float32(features[n['feature']])) <= n['threshold'] else n['right']
        return nodes[i]['value']

    if model['model_type'] == 'logistic':
        return sigmoid(model['intercept'] + sum(a * b for a, b in zip(model['coefficients'], features)))
    if model['model_type'] == 'decision_tree':
        return tree(model['nodes'])
    if model['model_type'] == 'gradient_boosting':
        value = model['initial_raw_score']
        for nodes in model['trees']:
            value += model['learning_rate'] * tree(nodes)
        return sigmoid(value)
    raise ValueError('unknown model')


def write(path, obj):
    path.write_text(json.dumps(obj, indent=2, sort_keys=True, allow_nan=False) + '\n')


def run(out):
    if out.exists():
        raise ValueError('output directory must not exist')
    rows, data_info = weighted_fit.load_data()
    features = {split: matrix(data) for split, data in rows.items()}
    targets = np.asarray([r['label'] == 'safe' for r in rows['train']], dtype=int)
    out.mkdir(parents=True, exist_ok=False)
    metadata = {'purpose': 'research_only_no_promotion', 'seed': 42, 'dataset': data_info,
                'features': {'names': list(FEATURE_NAMES), 'numeric_divisors': dict(NUMERIC),
                             'optional_null_value': 0, 'optional_missing_indicators': sorted(OPTIONAL),
                             'categories': CATEGORIES},
                'threshold_rule': 'nextafter(maximum development non-safe score, positive infinity)',
                'versions': {'python': sys.version, 'platform': platform.platform(),
                             'numpy': np.__version__, 'scipy': scipy.__version__, 'sklearn': sklearn.__version__},
                'source_sha256': {'tabular.py': train.sha(Path(__file__))}, 'models': {}}
    for name, model in models().items():
        model.fit(features['train'], targets)
        scores = {split: model.predict_proba(x)[:, 1].tolist() for split, x in features.items()}
        threshold = train.cutoff(rows['dev'], scores['dev'])
        exported = export_model(name, model, threshold)
        write(out / f'{name}.json', exported)
        for split in ('train', 'dev'):
            write(out / f'{name}-{split}.json', train.logistic_report(rows[split], scores[split], threshold))
        metadata['models'][name] = {'parameters': model.get_params(), 'threshold': threshold,
                                    'model_file': f'{name}.json',
                                    'model_sha256': train.sha(out / f'{name}.json')}
    write(out / 'metadata.json', metadata)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output-dir', type=Path, required=True)
    args = parser.parse_args()
    run(args.output_dir)
