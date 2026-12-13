import json

cases = json.load(open("cases.json"))
prompt = "Which cleanup action is appropriate? Move only verified rebuildable Cargo output of at least 100 MiB with no shared files and no active build. Recent use is allowed."
opts = [
    "Move to Trash: safe rebuildable build cache",
    "Keep: blocked, risky or insufficient evidence",
]
items = []
for style in ["gate", "facts"]:
    for name, c, y in cases:
        if style == "gate":
            state = json.dumps(
                dict(
                    facts=c, safety_gate="blocked" if c["observed_issues"] else "passed"
                ),
                separators=(",", ":"),
            )
        else:
            state = (
                "Cargo "
                + c["category"]
                + ". "
                + str(c["allocated_mib"])
                + " MiB, "
                + str(c["days_idle"])
                + " days idle. "
                + (
                    "Verified rebuildable output."
                    if c["verified_layout"]
                    else "Unknown layout, not verified."
                )
                + (
                    " No shared files."
                    if c["no_external_links"]
                    else "Shared files with external hard links."
                )
                + (
                    " Build lock available."
                    if c["build_lock_available"]
                    else "Build lock unavailable, active build."
                )
            )
        items.append([style, name, state, y])
json.dump([prompt, opts, items], open("bench.json", "w"))
