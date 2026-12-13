"""Verify exported classifiers against sklearn and compare native decisions on macOS."""

import json
from collections import Counter
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

import tabular
import tabular_stress
import train
import weighted_fit
import weighted_eval


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def summarize(rows, pairs, thresholds):
    def accepts(scores):
        return all(s >= t for s, t in zip(scores, thresholds, strict=True))

    decisions = [accepts(native) for ref, native in pairs]
    errors = [
        r
        for r, yes in zip(rows, decisions, strict=True)
        if yes and r["label"] != "safe"
    ]
    eligible = [
        weighted_eval.evidence(r["facts"]) and r["facts"]["allocated_mib"] >= 100
        for r in rows
    ]
    return dict(
        gate_passed=sum(eligible),
        gate_and_model=train.stats(
            rows, [a and b for a, b in zip(eligible, decisions)]
        )["by_label"],
        suggested=train.stats(rows, decisions)["by_label"],
        errors=dict(Counter(r["variant"] for r in errors)),
        affected_families=len({r["family"] for r in errors}),
        misses=dict(
            Counter(
                r["variant"]
                for r, yes in zip(rows, decisions)
                if not yes and r["label"] == "safe"
            )
        ),
        flips=sum(accepts(ref) != accepts(native) for ref, native in pairs),
    )


def score(rows, pairs, thresholds):
    check(
        all(0 <= v <= 1 for pair in pairs.values() for scores in pair for v in scores),
        "bad score",
    )
    result = {}
    for name, group in rows.items():
        batch = [pairs[r["id"]] for r in group]
        result[name] = dict(
            half=summarize(group, batch, [0.5] * len(thresholds)),
            calibrated=summarize(group, batch, thresholds),
            max_delta=max(
                abs(a - b) for ref, native in batch for a, b in zip(ref, native)
            ),
        )
    return result


def execute(binary, path, facts):
    process = subprocess.run(
        ["/usr/bin/time", "-l", binary, path, facts],
        capture_output=True,
        text=True,
        check=True,
    )
    data = json.loads(process.stdout)
    data["peak_rss_bytes"] = next(
        int(x.split()[0])
        for x in process.stderr.splitlines()
        if "maximum resident" in x
    )
    return data


def run(folder, binary, juri_file, tmp):
    fit = folder / "fit"
    rows, _ = weighted_fit.load_data()
    panels = tabular_stress.cohorts()
    rows.update(panels)
    data = [r for group in rows.values() for r in group]
    split_start = len(rows["train"])
    split_end = split_start + len(rows["dev"])
    check(len({r["id"] for r in data}) == len(data), "overlap")
    facts = tmp / "facts.jsonl"
    facts.write_text(train.dataset.lines([r["facts"] for r in data]))
    ids = [r["id"] for r in data]
    # Time a mix of both evaluation panels, excluding JSON parsing from scoring.
    sample = tmp / "eval.jsonl"
    sample.write_text(
        train.dataset.lines([r["facts"] for group in panels.values() for r in group])
    )
    result = {}
    metadata = json.loads((fit / "metadata.json").read_text())
    for name, estimator in tabular.models().items():
        path = fit / f"{name}.json"
        check(
            train.sha(path) == metadata["models"][name]["model_sha256"], "changed model"
        )
        model = json.loads(path.read_text())
        check(model["feature_names"] == list(tabular.FEATURE_NAMES), "schema changed")
        estimator.fit(
            tabular.matrix(rows["train"]),
            [int(r["label"] == "safe") for r in rows["train"]],
        )
        ref = estimator.predict_proba(tabular.matrix(data))[:, 1].tolist()
        check(
            model == tabular.export_model(name, estimator, model["threshold"]),
            "fit did not reproduce",
        )
        check(
            model["threshold"] == train.cutoff(rows["dev"], ref[split_start:split_end]),
            "changed dev threshold",
        )
        native = execute(binary, path, facts)["scores"]
        pairs = {k: ([x], [y]) for k, x, y in zip(ids, ref, native, strict=True)}
        metrics = score(rows, pairs, [model["threshold"]])
        check(
            max(x["max_delta"] for x in metrics.values()) < 1e-10, "native divergence"
        )
        measurements = [execute(binary, path, sample) for _ in range(5)]
        for m in measurements:
            check(m.pop("scores") == native[split_end:], "inconsistent native scores")
        result[name] = dict(
            thresholds=[model["threshold"]],
            metrics=metrics,
            model_bytes=path.stat().st_size,
            median_ns=statistics.median(m["median_ns"] for m in measurements),
            peak_rss_bytes=max(m["peak_rss_bytes"] for m in measurements),
            samples=measurements,
        )
        with (folder / f"{name}-scores.json").open("x") as out:
            json.dump(pairs, out, allow_nan=False)
    juri = json.loads(juri_file.read_text())
    jcases = juri.pop("cases")
    check([r["id"] for r in jcases] == ids[split_end:], "Juri panel mismatch")
    pairs = {r["id"]: (r["torch"], r["native"]) for r in jcases}
    juri["metrics"] = score(panels, pairs, juri["thresholds"])
    juri["pytorch"] = score(
        panels, {k: (a, a) for k, (a, b) in pairs.items()}, juri["thresholds"]
    )
    result["juri"] = juri
    with (folder / "results.json").open("x") as stream:
        json.dump(result, stream, indent=2, allow_nan=False)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), Path(tmp))
