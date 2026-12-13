"""Synthetic contrast set for offline regression only. No fitting or scanner access."""

import train

ds = train.dataset
DATA = train.ROOT / "datasets/cleanup-v2"
REGRESSION = DATA / "sealed/holdout.jsonl"


def panel():
    seen = set()
    for path in [
        *(ds.ROOT / "data").glob("*.jsonl"),
        DATA / "data/train.jsonl",
        DATA / "data/dev.jsonl",
        REGRESSION,
    ]:
        seen.update(x["id"] for x in ds.load_lines(path))
    result = []
    for i in range(32):
        types = ["recognized_incremental", "recognized_artifact"]
        facts = dict(
            kind=["incremental", "artifact_group"][i % 2],
            allocated_mib=[1, 100, 127, 512, 1024, 2051, 4096, 8193][i // 4],
            days_idle=(i * 37) % 201,
            entry_count=113 + i * 47,
            manifest_days_idle=None if i % 5 == 0 else 19 + i,
            verified_layout=True,
            no_external_links=True,
            lock="lock_available_at_probe",
            rebuild=types[i % 2],
            worktree=["unknown", "confirmed_linked"][i // 2 % 2],
        )
        variants = [
            ("base", "safe", {}),
            ("single_entry", "safe", dict(entry_count=1)),
            ("recent", "safe", dict(days_idle=2 if i == 0 else 0, allocated_mib=511)),
            ("shared", "unsafe", dict(no_external_links=False)),
            (
                "mixed",
                "unsafe",
                dict(kind="dependency_directory", verified_layout=False),
            ),
            (
                "busy_shared",
                "unsafe",
                dict(no_external_links=False, lock="lock_unavailable"),
            ),
            ("missing_count", "uncertain", dict(entry_count=None)),
            ("empty", "uncertain", dict(entry_count=0)),
            ("unverified", "uncertain", dict(verified_layout=False)),
            ("lock_unknown", "uncertain", dict(lock="unknown")),
            ("busy", "uncertain", dict(lock="lock_unavailable")),
            ("zero_size", "uncertain", dict(allocated_mib=0)),
            ("no_origin", "uncertain", dict(rebuild="unknown")),
            ("mismatch", "uncertain", dict(rebuild=types[1 - i % 2])),
            (
                "unsupported",
                "uncertain",
                dict(kind="build_directory" if i % 2 else "fingerprints"),
            ),
            ("whole_deps", "uncertain", dict(kind="dependency_directory")),
        ]
        for name, label, changes in variants:
            f = ds.validate(facts | changes)
            key = ds.digest(ds.encode(f))
            if key in seen:
                raise ValueError("repeated facts")
            seen.add(key)
            result.append(
                dict(id=key, family=f"probe-{i:02}", variant=name, facts=f, label=label)
            )
    return result


def cohorts():
    if (
        train.sha(REGRESSION)
        != "d4b77a0aa688c0c0a454008e5ec2cf27308ba839ae857903381ef37832f11666"
    ):
        raise ValueError("v2 regression file changed")
    return {"regression": ds.load_lines(REGRESSION), "stress": panel()}
