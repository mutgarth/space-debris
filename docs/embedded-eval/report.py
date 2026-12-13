"""Recompute comparisons locally from recorded synthetic runs, without model weights."""

import csv
from pathlib import Path
from statistics import median

results = Path(__file__).parent / "results"


def read(source, style, order):
    with (results / (source + ".tsv")).open() as f:
        return [
            (int(label), float(p), float(ms))
            for kind, _, label, idx, p, ms in csv.reader(f, delimiter="\t")
            if (kind, idx) == (style, str(order))
        ]


def score(rows, cut):
    return sum(y and p >= cut for y, p, _ in rows), sum(
        not y and p >= cut for y, p, _ in rows
    )


for source in ["small", "full", "juri", "j5"]:
    a = read(source, "gate", 0)
    b = read(source, "gate", 1)
    assert len(a) == len(b) == 12
    print(
        source,
        "(correct approvals, blocked approvals)",
        score(a, 0.5),
        "reversed",
        score(b, 0.5),
        "median ms",
        round(median(r[2] for r in a), 2),
    )
for style in ["gate", "raw"]:
    for order in [0, 1]:
        train = read("robust", style, order)
        holdout = read("stress", style, order)
        assert len(train) == 12 and len(holdout) == 60
        blocked = max(p for y, p, _ in train if not y)
        threshold = min(p for y, p, _ in train if y and p > blocked)
        print(
            style,
            order,
            "threshold",
            threshold,
            "(correct approvals, blocked approvals)",
            score(holdout, threshold),
        )
native = [line.split() for line in (results / "core.log").read_text().splitlines()[1:]]
ref = [
    float(row[4])
    for row in csv.reader((results / "j5.tsv").read_text().splitlines(), delimiter="\t")
]
assert len(native) == len(ref) == 48
print(
    "Core ML median warm ms",
    median(float(r[2]) for r in native[1:]),
    "max score deviation",
    max(abs(float(r[1]) - y) for r, y in zip(native, ref)),
)
