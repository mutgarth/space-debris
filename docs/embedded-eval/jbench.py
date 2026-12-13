import json, torch, time, sys
from juri import Juri

torch.set_num_threads(2)
m = Juri.load(".", device="cpu")
prompt, opts, items = json.load(
    open(sys.argv[1] if len(sys.argv) > 1 else "bench.json")
)
for style, name, state, y in items:
    for i in range(2):
        q = {
            "route": dict(
                type="choice",
                instructions=prompt,
                options={str(k): opts[k] for k in (i, 1 - i)},
            )
        }
        t = time.perf_counter()
        r = m.ask(state, q)["route"]["probabilities"]["0"]
        print(style, name, int(y), i, r, (time.perf_counter() - t) * 1000, sep="\t")
