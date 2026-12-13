"""Offline diagnostic. Fit a small binary classifier and expose its abstention failures."""

import math
from collections import Counter
from dataset import ROOT, encode, load_lines, require, validate


# One-hot evidence. Exclude identifiers, size, age, group, labels and reasons.
def features(f):
    validate(f)
    return [
        1.0,
        float(f["verified_layout"]),
        float(f["no_external_links"]),
        float(f["lock"] == "lock_available_at_probe"),
        float(f["lock"] == "lock_unavailable"),
        float(f["rebuild"] == "recognized_artifact"),
        float(f["rebuild"] == "recognized_incremental"),
        float(f["kind"] == "incremental"),
        float(f["kind"] == "artifact_group"),
        float(f["kind"] == "dependency_directory"),
        float(f["entry_count"] is not None),
    ]


def predict(w, x):
    return 1 / (1 + math.exp(-sum(a * b for a, b in zip(w, x))))


def fit(rows, include_uncertain=False):
    require(
        all(r["split"] == "train" and r["source"] == "synthetic" for r in rows),
        "wrong training source",
    )
    samples = [
        (features(r["facts"]), int(r["label"] == "safe"))
        for r in rows
        if include_uncertain or r["label"] != "uncertain"
    ]
    w = [0.0] * len(samples[0][0])
    for _ in range(300):
        grad = [0.0] * len(w)
        for x, y in samples:
            err = predict(w, x) - y
            for i, v in enumerate(x):
                grad[i] += v * err
        for i in range(len(w)):
            w[i] -= 0.5 * (grad[i] / len(samples) + (0.005 * w[i] if i else 0))
    return w


def evaluate(w, rows):
    report = {}
    for label in ["safe", "unsafe", "uncertain"]:
        part = [r for r in rows if r["label"] == label]
        report[label] = dict(
            n=len(part),
            suggested=sum(predict(w, features(r["facts"])) >= 0.5 for r in part),
        )
    return report


if __name__ == "__main__":
    data = ROOT / "data"
    for name, include in (("binary", False), ("action", True)):
        w = fit(load_lines(data / "train.jsonl"), include)
        for split in ("dev", "challenge"):
            rows = load_lines(data / (split + ".jsonl"))
            print(name, split, encode(evaluate(w, rows)))
            if split == "challenge":
                print(
                    "uncertain suggestions",
                    Counter(
                        r["variant"]
                        for r in rows
                        if r["label"] == "uncertain"
                        and predict(w, features(r["facts"])) >= 0.5
                    ),
                )
