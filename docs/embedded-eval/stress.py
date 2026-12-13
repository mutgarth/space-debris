import json

prompt, options, rows = json.load(open("bench.json"))
rows = []
for j in range(12):
    for issue in ["ok", "layout", "shared", "active", "small"]:
        c = json.load(open("cases.json"))[0 if j % 2 == 0 else 4][1]
        c.update(
            allocated_mib=(120 + 113 * j if issue != "small" else 12 + 7 * j),
            days_idle=11 + j,
            old_enough_for_automation=True,
            meets_min_size=issue != "small",
            verified_layout=issue != "layout",
            no_external_links=issue != "shared",
            build_lock_available=issue != "active",
        )
        c["observed_issues"] = (
            []
            if issue == "ok"
            else [
                dict(
                    layout="unrecognized layout",
                    shared="external hard links",
                    active="active or unavailable build lock",
                    small="below size threshold",
                )[issue]
            ]
        )
        c["signals"]["entry_count"] = 11 + 83 * j
        if issue == "layout":
            c["signals"]["reproducibility"] = "unknown"
        if issue == "active":
            c["signals"]["build_activity"] = "lock_unavailable"
        for style in ["gate", "raw"]:
            state = (
                dict(facts=c, safety_gate="passed" if issue == "ok" else "blocked")
                if style == "gate"
                else dict(facts={k: v for k, v in c.items() if k != "observed_issues"})
            )
            rows.append(
                [
                    style,
                    str(j) + "-" + issue,
                    json.dumps(state, separators=(",", ":")),
                    issue == "ok",
                ]
            )
json.dump([prompt, options, rows], open("stress.json", "w"))
