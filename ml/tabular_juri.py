"""Replay frozen weighted Juri on the same two panels and measure native CPU scoring."""

import json
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import torch
from safetensors.torch import load_file
import native_probe as probe
import tabular_stress
import train

run = train.ROOT / "ml/runs/weighted-v2"
meta = json.loads((run / "freeze.json").read_text())["heads"]["weighted"]
orders = ["suggest_first", "withhold_first"]


def benchmark(model_dir, work):
    torch.set_num_threads(4)
    model = probe.load_model(model_dir)
    path = run / "head-weighted.safetensors"
    probe.require(train.sha(path) == meta["head_file_sha256"], "changed head")
    model.model.head.load_state_dict(load_file(str(path)))
    panels = tabular_stress.cohorts()
    cases = panels["regression"] + panels["stress"]
    expected = json.loads((run / "evaluation.json").read_text())["models"]["weighted"][
        "cases"
    ]
    ref = train.scores(model.model.head, train.extract(model, cases))
    for i, old in enumerate(expected):
        probe.require(
            cases[i]["id"] == old["id"]
            and all(
                abs(old["score_" + k] - ref[j][i]) < 1e-5 for j, k in enumerate(orders)
            ),
            "prior mismatch",
        )
    batch = []
    for row in cases:
        for j in (0, 1):
            args = probe.sample(
                model,
                train.dataset.PROMPT,
                train.dataset.OPTIONS,
                train.dataset.encode(row["facts"]),
                j,
            )
            batch.append([a.flatten().tolist() for a in args])
    probe.convert(probe.Wrapper(model.model).eval(), args, work)
    subprocess.run(["swiftc", "-O", probe.SWIFT, "-o", "measure"], cwd=work, check=True)
    subprocess.run(["./measure", "--compile"], cwd=work, check=True)

    def measure(inputs):
        (work / "tensors.json").write_text(json.dumps(inputs))
        proc = subprocess.run(
            ["/usr/bin/time", "-l", "./measure"],
            cwd=work,
            check=True,
            text=True,
            capture_output=True,
        )
        lines = proc.stdout.splitlines()
        result = [line.split() for line in lines[1:]]
        probe.require(
            len(result) == len(inputs)
            and all(
                int(x[0]) == i and 0 <= float(x[1]) <= 1 for i, x in enumerate(result)
            ),
            "invalid native output",
        )
        rss = next(
            int(x.split()[0])
            for x in proc.stderr.splitlines()
            if "maximum resident" in x
        )
        return result, rss, float(lines[0].split()[1])

    # Avoid charging the Swift process for the large, pre-tokenized evaluation corpus.
    _, rss, load_ms = measure(batch[:2])
    preds, _, _ = measure(batch)
    times = [float(a[2]) + float(b[2]) for a, b in zip(preds[2::2], preds[3::2])]
    thresholds = [meta["thresholds"][k] for k in orders]
    rows = []
    for i, r in enumerate(cases):
        scores = [float(preds[2 * i + j][1]) for j in range(2)]
        rows.append(dict(id=r["id"], torch=[x[i] for x in ref], native=scores))
    return dict(
        head_sha256=meta["head_file_sha256"],
        thresholds=thresholds,
        model_bytes=sum(
            p.stat().st_size for p in (work / "Juri.mlmodelc").rglob("*") if p.is_file()
        ),
        peak_rss_bytes=rss,
        load_ms=load_ms,
        median_ns=statistics.median(times) * 1e6,
        p95_ns=sorted(times)[int(0.95 * len(times))] * 1e6,
        cases=rows,
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        data = benchmark(Path(sys.argv[1]), Path(tmp))
    with Path(sys.argv[2]).open("x") as stream:
        json.dump(data, stream, allow_nan=False)
