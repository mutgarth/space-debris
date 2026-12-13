"""Run diagnostic models against the private audit only. Never fit to local data."""

from collections import Counter
import json
import sys

from baseline import evaluate, fit
from dataset import (
    PRIVATE,
    ROOT,
    VERSION,
    digest,
    encode,
    load_lines,
    require,
    adjudicate,
)


def inspect(folder):
    index = folder / "index.jsonl"
    require(digest(index.read_text()) == folder.name, "wrong snapshot")
    rows = load_lines(folder / "audit.jsonl")
    require(len(rows) == len(load_lines(index)), "coverage mismatch")
    require(
        rows == adjudicate(load_lines(index), load_lines(folder / "codex.jsonl")),
        "changed audit",
    )
    provenance = folder / "provenance.json"
    if provenance.exists():
        info = json.loads(provenance.read_text())
        require(info["rubric"] == VERSION, "wrong review version")
        for path in (
            index,
            folder / "blind.jsonl",
            folder / "codex.jsonl",
            folder / "audit.jsonl",
            ROOT / "review.md",
        ):
            require(
                info["sources"][path.name] == digest(path.read_text()),
                "changed " + path.name,
            )
    print(
        "Evidence", len(rows), "observations", sum(len(r["observations"]) for r in rows)
    )
    print("Reasons", encode(Counter(r["reason"] for r in rows)))
    # The older reconstructed cases include other tools. Keep them outside Cargo metrics.
    cargo = [r for r in rows if r["facts"]["kind"] != "other_tool"]
    for mode in ("binary", "action"):
        w = fit(load_lines(ROOT / "data/train.jsonl"), mode == "action")
        print("Cargo", mode, encode(evaluate(w, cargo)))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Pass the private snapshot digest")
    folder = PRIVATE / sys.argv[1]
    require(folder.parent == PRIVATE, "expected one digest")
    inspect(folder)
