import json

prompt, opts, items = json.load(open("bench.json"))
for name, c, y in json.load(open("cases.json")):
    state = json.dumps(
        dict(facts={k: v for k, v in c.items() if k != "observed_issues"}),
        separators=(",", ":"),
    )
    items.append(["raw", name, state, y])
for name, c, y in json.load(open("cases.json")):
    state = json.dumps(
        dict(facts=c, safety_gate="blocked" if y else "passed"), separators=(",", ":")
    )
    items.append(["inverted", name, state, y])
json.dump([prompt, opts, items], open("bench.json", "w"))
