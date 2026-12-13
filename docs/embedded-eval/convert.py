import torch, json, numpy as np, juri

torch.set_num_threads(3)
m = juri.Juri.load(".", device="cpu")
prompt, opts, items = json.load(open("bench.json"))
N = 224


class Wrapper(torch.nn.Module):
    def __init__(self):
        super().__init__()
        self.model = m.model
        f = (
            torch.arange(N, dtype=torch.float32)[:, None]
            * (160000.0 ** (-torch.arange(32) / 32))[None, :]
        )
        self.cos = f.cos().repeat(1, 2)
        self.sin = f.sin().repeat(1, 2)
        idx = torch.arange(N)
        self.local = ((idx[None, :] - idx[:, None]).abs() > 64).float() * (-10000.0)

    def forward(self, ids, mask, pool):
        e = self.model.enc
        h = e.embeddings(ids)
        for i, l in enumerate(e.layers):
            q, k, v = (
                l.attn.Wqkv(l.attn_norm(h))
                .reshape(N, 3, 6, 64)
                .permute(1, 2, 0, 3)
                .unbind(0)
            )

            def rot(x):
                return (
                    x * self.cos
                    + torch.cat([-x[:, :, 32:], x[:, :, :32]], dim=-1) * self.sin
                )

            a = (rot(q) @ rot(k).transpose(1, 2)) * 0.125 + mask
            if i % 3:
                a = a + self.local
            z = torch.softmax(a, dim=-1) @ v
            h = h + l.attn.Wo(z.transpose(0, 1).reshape(1, N, 384))
            h = h + l.mlp(l.mlp_norm(h))
        x = pool @ e.final_norm(h)[0]
        return self.model.head(x.reshape(2, 1152)).reshape(2)


model = Wrapper().eval()


def sample(state, i):
    ids, pos, spans = m._sequence(prompt, state, [opts[i], opts[1 - i]])
    assert len(ids) <= N
    mask = torch.zeros(N)
    mask[len(ids) :] = -10000.0
    pool = torch.zeros(6, N)
    for k, (a, b) in enumerate(spans):
        pool[3 * k, pos[k]] = 1.0
        pool[3 * k + 1, a:b] = 1.0 / (b - a)
        pool[3 * k + 2, 0] = 1.0
    return torch.tensor([ids + [50283] * (N - len(ids))], dtype=torch.int32), mask, pool


with torch.no_grad():
    data = []
    ref = []
    check = []
    for form, name, state, y in items:
        for i in range(2):
            args = sample(state, i)
            prob = float(model(*args).softmax(0)[i])
            check.append(prob)
            data.append([a.flatten().tolist() for a in args])
    ref = [float(x.split("\t")[4]) for x in open("results/j5.tsv")]
    assert len(check) == len(ref) == 48, (
        "Run inputs.py first to restore the original 48 rows"
    )
    assert max(abs(a - b) for a, b in zip(check, ref)) < 1e-4, "Reference mismatch"
    print("maxerr", max(abs(a - b) for a, b in zip(check, ref)), flush=True)
    json.dump(data, open("tensors.json", "w"))
    tr = torch.jit.trace(model, args, check_trace=False)
import coremltools as ct

model = ct.convert(
    tr,
    inputs=[
        ct.TensorType(
            name=name, shape=a.shape, dtype=np.int32 if name == "ids" else np.float32
        )
        for name, a in zip(["ids", "mask", "pool"], args)
    ],
    outputs=[ct.TensorType(name="logits", dtype=np.float32)],
    minimum_deployment_target=ct.target.macOS14,
    compute_precision=ct.precision.FLOAT16,
    skip_model_load=True,
)
model.save("Juri.mlpackage")
