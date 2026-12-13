"""Independent replay of this specific experiment, with all development variants."""
import json
import sys
from pathlib import Path

import torch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1]))
import checkpoint
import train


def replay(model_dir, run):
    torch.set_num_threads(4)
    torch.use_deterministic_algorithms(True)
    torch.manual_seed(42)
    model = checkpoint.load_model(model_dir)
    model.model.enc.requires_grad_(False)
    rows, _ = train.load_data()
    fit = [r for r in rows['train'] if r['family'] in ('g01', 'g02')
           and r['variant'] in ('base', 'shared', 'age_flip', 'age_flip_shared')]
    x = train.extract(model, fit).flatten(0, 1)
    y = torch.tensor([int((r['label'] == 'unsafe') ^ reverse)
                      for r in fit for reverse in (False, True)])
    dev = rows['dev']
    z = train.extract(model, dev)
    head = model.model.head
    opt = torch.optim.AdamW(head.parameters(), lr=0.0001, weight_decay=0.01)
    result = {}
    for step in range(1001):
        if step in (0, 20, 200, 1000):
            stage = run['stages'][str(step)]
            if train.state_hash(head) != stage['head_sha256']:
                raise ValueError(f'Head mismatch at step {step}')
            a, b = train.scores(head, z)
            scores = {r['id']: [u, v] for r, u, v in zip(dev, a, b)}
            for case in stage['dev']['cases']:
                if scores[case['id']] != [case['score_suggest_first'], case['score_withhold_first']]:
                    raise ValueError(f'Score mismatch at step {step}')
            counts = {}
            for name, thresholds in run['thresholds'].items():
                lower = (thresholds, thresholds) if name == 'half' else (
                    thresholds['suggest_first'], thresholds['withhold_first'])
                counts[name] = {label: sum(u >= lower[0] and v >= lower[1]
                                           for r, u, v in zip(dev, a, b) if r['label'] == label)
                                for label in ('safe', 'unsafe', 'uncertain')}
            result[str(step)] = {'suggestions': counts, 'scores_by_id': scores}
        if step < 1000:
            head.train()
            opt.zero_grad()
            torch.nn.functional.cross_entropy(head(x).view(-1, 2), y).backward()
            opt.step()
    return result


if __name__ == '__main__':
    reference = json.loads((HERE / 'results.json').read_text())
    output = replay(Path(sys.argv[1]), reference)
    with Path(sys.argv[2]).open('x') as stream:
        json.dump(output, stream, indent=2, allow_nan=False)
