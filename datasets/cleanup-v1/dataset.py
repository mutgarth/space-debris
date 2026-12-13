"""Offline research data only. Standard library. No scanner, inference or cleanup calls."""

import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path

VERSION = "cargo-safety-v1"
ROOT = Path(__file__).resolve().parent
PRIVATE = Path.home() / "Library/Application Support/space-scout/research" / VERSION
PINNED = PRIVATE.parent.parent / "eval-cases.json"
TYPES = {
    "cargo_artifact": "artifact_group",
    "cargo_incremental": "incremental",
    "Cargo incremental (report only)": "incremental",
    "Cargo dependencies (report only)": "dependency_directory",
    "Cargo dependency outputs": "dependency_directory",
    "Cargo build outputs (report only)": "build_directory",
    "Cargo fingerprints (report only)": "fingerprints",
    **{
        k: "other_tool"
        for k in (
            "Go compiler",
            "Go linter",
            "Vite",
            "Node tools",
            "Turborepo",
            "Xcode intermediates",
            "Next.js webpack",
        )
    },
}
ENUMS = {
    "kind": set(TYPES.values()),
    "lock": {"lock_available_at_probe", "lock_unavailable", "unknown"},
    "rebuild": {"recognized_incremental", "recognized_artifact", "unknown"},
    "worktree": {"confirmed_linked", "unknown"},
}
NUMBERS = {"allocated_mib", "days_idle", "entry_count", "manifest_days_idle"}
FLAGS = {"verified_layout", "no_external_links"}
REASONS = {
    "safe": {"rebuildable"},
    "unsafe": {"shared", "mixed_scope"},
    "uncertain": {
        "missing_lock",
        "missing_layout",
        "missing_rebuild",
        "insufficient_evidence",
        "out_of_scope",
        "conflict",
    },
}
PROMPT = (
    "Would suggesting this exact Cargo output for manual cleanup be safe, "
    "subject to fresh checks before moving? Consider data loss and current "
    "build activity. Ignore how much space it saves and automation policy."
)
OPTIONS = ["Suggest verified rebuildable output", "Withhold the suggestion"]


def require(ok, message):
    if not ok:
        raise ValueError(message)


def encode(data):
    return json.dumps(data, sort_keys=True, separators=(",", ":"), allow_nan=False)


def digest(data):
    return sha256(data.encode()).hexdigest()


def lines(rows):
    return "".join(encode(row) + "\n" for row in rows)


def save(path, text):
    # A rerun may verify existing evidence, never clobber a review or dataset.
    if path.exists():
        require(path.read_text() == text, f"existing file differs: {path}")
        return
    with path.open("x", encoding="utf-8") as f:
        f.write(text)


def validate(f):
    require(set(f) == NUMBERS | FLAGS | set(ENUMS), "wrong feature set")
    for k, allowed in ENUMS.items():
        require(f[k] in allowed, f"unsupported {k}")
    for k in FLAGS:
        require(type(f[k]) is bool, f"invalid {k}")
    for k in NUMBERS:
        if k in {"entry_count", "manifest_days_idle"} and f[k] is None:
            continue
        require(type(f[k]) is int and 0 <= f[k] < 2**63, f"invalid {k}")
    return f


def project(c):
    """Closed feature projection. Never pass the original object through."""
    s = c["signals"]
    require(
        c["build_lock_available"] is (s["build_activity"] == "lock_available_at_probe"),
        "contradictory lock evidence",
    )
    return validate(
        dict(
            kind=TYPES[c["category"]],
            allocated_mib=c["allocated_mib"],
            days_idle=c["days_idle"],
            entry_count=s["entry_count"],
            manifest_days_idle=s["project_manifest_days_idle"],
            verified_layout=c["verified_layout"],
            no_external_links=c["no_external_links"],
            lock=s["build_activity"],
            rebuild=s["reproducibility"],
            worktree=s["linked_worktree"],
        )
    )


def check_label(f, label, reason):
    validate(f)
    require(reason in REASONS.get(label, ()), "label outside rubric")
    if label == "safe":
        expected = {
            "incremental": "recognized_incremental",
            "artifact_group": "recognized_artifact",
        }
        require(
            f["kind"] in expected
            and f["rebuild"] == expected[f["kind"]]
            and f["verified_layout"]
            and f["no_external_links"]
            and f["lock"] == "lock_available_at_probe"
            and (f["entry_count"] or 0) > 0
            and f["allocated_mib"] > 0,
            "unsupported positive",
        )
    if reason == "shared":
        require(not f["no_external_links"], "missing sharing evidence")
    if reason == "mixed_scope":
        require(
            f["kind"] == "dependency_directory" and not f["verified_layout"],
            "missing scope evidence",
        )

    if reason == "missing_lock":
        require(f["lock"] != "lock_available_at_probe", "available lock")
    if reason == "missing_layout":
        require(not f["verified_layout"], "layout was verified")
    if reason == "missing_rebuild":
        require(f["rebuild"] == "unknown", "rebuild evidence present")
    if reason == "out_of_scope":
        require(f["kind"] == "other_tool", "within scope")


def juri(rows, include_uncertain=False):
    # Only the state enters the encoder. The fourth column is the external target.
    return [
        PROMPT,
        OPTIONS,
        [
            ["facts", r["id"], encode(r["facts"]), r["label"] == "safe"]
            for r in rows
            if include_uncertain or r["label"] != "uncertain"
        ],
    ]


def generate():
    seeds = json.loads((ROOT / "seeds.json").read_text())
    rows, seen, families = [], set(), set()
    for seed in seeds:
        family, split, kind, worktree, size, age, count, manifest = seed
        require(
            family not in families and split in ("train", "dev", "challenge"),
            "bad family",
        )
        families.add(family)
        base = dict(
            kind=kind,
            allocated_mib=size,
            days_idle=age,
            entry_count=count,
            manifest_days_idle=manifest,
            verified_layout=True,
            no_external_links=True,
            lock="lock_available_at_probe",
            worktree=worktree,
            rebuild="recognized_artifact"
            if kind == "artifact_group"
            else "recognized_incremental",
        )
        # Codex-authored expectations, kept separate from the production policy.
        variants = [
            ("base", "safe", "rebuildable", {}),
            ("shared", "unsafe", "shared", {"no_external_links": False}),
            ("age_flip", "safe", "rebuildable", {"days_idle": 0 if age >= 7 else 40}),
            (
                "age_flip_shared",
                "unsafe",
                "shared",
                {"days_idle": 0 if age >= 7 else 40, "no_external_links": False},
            ),
            (
                "mixed",
                "unsafe",
                "mixed_scope",
                {
                    "kind": "dependency_directory",
                    "verified_layout": False,
                    "rebuild": "unknown",
                },
            ),
            (
                "size_flip",
                "safe",
                "rebuildable",
                {"allocated_mib": 99 if size >= 100 else 101},
            ),
            (
                "lock_unavailable",
                "uncertain",
                "missing_lock",
                {"lock": "lock_unavailable"},
            ),
            ("no_probe", "uncertain", "missing_lock", {"lock": "unknown"}),
            ("unknown_origin", "uncertain", "missing_rebuild", {"rebuild": "unknown"}),
            (
                "unknown_layout",
                "uncertain",
                "missing_layout",
                {"verified_layout": False, "rebuild": "unknown"},
            ),
        ]
        if split == "challenge":
            variants.extend(
                [
                    (
                        "shared_and_busy",
                        "unsafe",
                        "shared",
                        {"no_external_links": False, "lock": "lock_unavailable"},
                    ),
                    (
                        "missing_count",
                        "uncertain",
                        "insufficient_evidence",
                        {"entry_count": None},
                    ),
                    (
                        "conflicting_rebuild",
                        "uncertain",
                        "conflict",
                        {
                            "rebuild": "recognized_incremental"
                            if kind == "artifact_group"
                            else "recognized_artifact"
                        },
                    ),
                ]
            )
        for name, label, reason, change in variants:
            f = base | change
            check_label(f, label, reason)
            key = digest(encode(f))
            require(key not in seen, "duplicate synthetic evidence")
            seen.add(key)
            rows.append(
                dict(
                    id=key,
                    family=family,
                    split=split,
                    variant=name,
                    source="synthetic",
                    label_source="codex_template",
                    rubric=VERSION,
                    label=label,
                    reason=reason,
                    facts=f,
                )
            )
    return rows


def build(out):
    rows = generate()
    files = {}
    counts = {}
    for split in ("train", "dev", "challenge"):
        part = [r for r in rows if r["split"] == split]
        require(
            part and set(r["label"] for r in part) == set(REASONS), "incomplete split"
        )
        files[split + ".jsonl"] = lines(part)
        files[split + ".juri.json"] = encode(juri(part)) + "\n"
        files[split + ".action.json"] = encode(juri(part, True)) + "\n"
        counts[split] = dict(
            families=len({r["family"] for r in part}),
            labels=Counter(r["label"] for r in part),
        )
    manifest = dict(
        rubric=VERSION,
        use="research_only",
        counts=counts,
        seed_sha256=digest((ROOT / "seeds.json").read_text()),
        generator_sha256=digest(Path(__file__).read_text()),
        files={k: digest(v) for k, v in files.items()},
    )
    out.mkdir(parents=True, exist_ok=True)
    for k, v in files.items():
        save(out / k, v)
    save(out / "manifest.json", json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    print(encode(counts))


def blind(cases):
    result = {}
    for c in cases:
        f = project(c["context"])
        key = digest(encode(f))
        if key not in result:
            result[key] = {"id": key, "facts": f, "observations": []}
        report, candidate = c["report_id"], c["candidate_id"]
        require(
            all(
                isinstance(x, str) and x.isascii() and x.isdigit()
                for x in (report, candidate)
            ),
            "invalid reference",
        )
        origin = c["context_origin"]
        require(
            origin in ("actual_model_input", "reconstructed_shadow"), "unknown origin"
        )
        result[key]["observations"].append([report, candidate, origin])
    return result


def prepare():
    data = json.loads(PINNED.read_text())
    items = blind(data)
    ids = [(r[0], r[1]) for x in items.values() for r in x["observations"]]
    require(len(ids) == len(set(ids)) and ids, "duplicate or empty source IDs")
    ordered = [items[k] for k in sorted(items)]
    snapshot = digest(lines(ordered))
    folder = PRIVATE / snapshot
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    save(folder / "index.jsonl", lines(ordered))
    save(
        folder / "blind.jsonl",
        lines(dict(id=x["id"], facts=x["facts"]) for x in ordered),
    )
    print(folder)


def load_lines(path):
    return [json.loads(s) for s in path.read_text().splitlines()]


def adjudicate(items, answers):
    by_id = {x["id"]: x for x in answers}
    require(
        len(by_id) == len(answers) and set(by_id) == {x["id"] for x in items},
        "missing, extra or duplicate answers",
    )
    rows = []
    for item in items:
        answer = by_id[item["id"]]
        require(
            set(answer) == {"id", "label", "reason"}, "unexpected annotation fields"
        )
        label, reason = answer["label"], answer["reason"]
        check_label(item["facts"], label, reason)
        require(item["id"] == digest(encode(item["facts"])), "changed evidence")
        rows.append(
            dict(
                **item,
                label=label,
                reason=reason,
                label_source="codex_review",
                source="local_observation",
                split="audit",
                rubric=VERSION,
            )
        )
    return rows


def finish(snapshot):
    require(
        len(snapshot) == 64 and all(c in "0123456789abcdef" for c in snapshot),
        "invalid snapshot",
    )
    folder = PRIVATE / snapshot
    index = folder / "index.jsonl"
    require(snapshot == digest(index.read_text()), "changed snapshot")
    items = load_lines(index)
    require(
        lines(dict(id=x["id"], facts=x["facts"]) for x in items)
        == (folder / "blind.jsonl").read_text(),
        "changed review packet",
    )
    rows = adjudicate(items, load_lines(folder / "codex.jsonl"))
    require(
        not {x["id"] for x in rows}.intersection(r["id"] for r in generate()),
        "synthetic and audit overlap",
    )
    save(folder / "audit.jsonl", lines(rows))
    print("Unique evidence", Counter(x["label"] for x in rows))
    print("Observations", Counter(x["label"] for x in rows for _ in x["observations"]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["build", "prepare", "finish"])
    parser.add_argument("snapshot", nargs="?")
    args = parser.parse_args()
    if args.action == "build":
        build(ROOT / "data")
    elif args.action == "prepare":
        prepare()
    elif args.snapshot:
        finish(args.snapshot)
    else:
        parser.error("finish requires the snapshot digest")
