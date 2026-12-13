"""Check a research head against CPU Core ML in a disposable build. No release export."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import tempfile

import numpy as np
import torch
from safetensors.torch import load_file

from checkpoint import load_model

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "datasets/cleanup-v1/data"
SWIFT = ROOT / "docs/embedded-eval/measure.swift"
N = 224


def require(ok, message):
    if not ok:
        raise ValueError(message)


# Fixed two-option port of the ModernBERT architecture in docs/embedded-eval/convert.py.
class Wrapper(torch.nn.Module):
    def __init__(self, encoder):
        super().__init__()
        self.model = encoder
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
        for i, layer in enumerate(e.layers):
            q, k, v = (
                layer.attn.Wqkv(layer.attn_norm(h))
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
            h = h + layer.attn.Wo(z.transpose(0, 1).reshape(1, N, 384))
            h = h + layer.mlp(layer.mlp_norm(h))
        x = pool @ e.final_norm(h)[0]
        return self.model.head(x.reshape(2, 1152)).reshape(2)


def sample(model, prompt, opts, state, order):
    ids, positions, spans = model._sequence(
        prompt, state, [opts[order], opts[1 - order]]
    )
    require(len(ids) <= N, "Core ML probe refuses overlong input")
    mask = torch.zeros(N)
    mask[len(ids) :] = -10000.0
    pool = torch.zeros(6, N)
    for k, (start, end) in enumerate(spans):
        pool[3 * k, positions[k]] = 1.0
        pool[3 * k + 1, start:end] = 1.0 / (end - start)
        pool[3 * k + 2, 0] = 1.0
    return (
        torch.tensor(
            [ids + [model.tok.pad_token_id] * (N - len(ids))], dtype=torch.int32
        ),
        mask,
        pool,
    )


def convert(model, example, folder):
    import coremltools as ct

    with torch.no_grad():
        traced = torch.jit.trace(model, example, check_trace=False)
    package = ct.convert(
        traced,
        inputs=[
            ct.TensorType(
                name=name,
                shape=t.shape,
                dtype=np.int32 if name == "ids" else np.float32,
            )
            for name, t in zip(["ids", "mask", "pool"], example)
        ],
        outputs=[ct.TensorType(name="logits", dtype=np.float32)],
        minimum_deployment_target=ct.target.macOS14,
        compute_precision=ct.precision.FLOAT16,
        skip_model_load=True,
    )
    package.save(str(folder / "Juri.mlpackage"))


def native_scores(folder):
    subprocess.run(
        ["swiftc", "-O", str(SWIFT), "-o", "measure"], cwd=folder, check=True
    )
    subprocess.run(["./measure", "--compile"], cwd=folder, check=True)
    output = subprocess.check_output(["./measure"], cwd=folder, text=True).splitlines()
    latency = []
    predictions = []
    for line in output[1:]:
        idx, p, ms = line.split()
        require(
            int(idx) == len(predictions) and 0 <= float(p) <= 1, "invalid prediction"
        )
        predictions.append(float(p))
        latency.append(float(ms))
    return predictions, dict(
        load_ms=float(output[0].split()[1]),
        warm_median_ms=statistics.median(latency[1:]),
        compiled_bytes=sum(
            p.stat().st_size
            for p in (folder / "Juri.mlmodelc").rglob("*")
            if p.is_file()
        ),
    )


def probe(directory, run, folder):
    torch.set_num_threads(4)
    checkpoint = run / "head.safetensors"
    metadata = json.loads((run / "metadata.json").read_text())
    require(
        hashlib.sha256(checkpoint.read_bytes()).hexdigest()
        == metadata["head_file_sha256"],
        "changed trained weights",
    )
    record = json.loads((run / "results.json").read_text())["models"]["trained_juri"]
    cases = {r["id"]: r for r in record["challenge"]["cases"]}
    thresholds = [record["thresholds"][k] for k in ("suggest_first", "withhold_first")]
    m = load_model(directory)
    m.model.head.load_state_dict(load_file(str(checkpoint)), strict=True)
    net = Wrapper(m.model).eval()
    path = DATA / "challenge.action.json"
    require(
        hashlib.sha256(path.read_bytes()).hexdigest()
        == "f422457e3b163f74936c7355f959f33f50879b4a13077441720aac06f6581a26",
        "unexpected challenge split",
    )
    prompt, options, rows = json.loads(path.read_text())
    tensors = []
    ref = []
    keys = []
    err = 0.0
    with torch.no_grad():
        for _, key, state, _ in rows:
            for order in (0, 1):
                args = sample(m, prompt, options, state, order)
                p = float(net(*args).softmax(0)[order])
                question = {
                    "route": dict(
                        type="choice",
                        instructions=prompt,
                        options={str(k): options[k] for k in (order, 1 - order)},
                    )
                }
                gold = m.ask(state, question)["route"]["probabilities"]["0"]
                require(
                    math.isfinite(p) and abs(gold - p) < 1e-4, "FP32 wrapper mismatch"
                )
                expected = cases[key][
                    ("score_suggest_first", "score_withhold_first")[order]
                ]
                require(
                    abs(gold - expected) < 1e-4,
                    "saved evaluation does not match reloaded weights",
                )
                err = max(err, abs(gold - p))
                ref.append(gold)
                keys.append((key, order))
                tensors.append([a.flatten().tolist() for a in args])
    (folder / "tensors.json").write_text(json.dumps(tensors))
    convert(net, args, folder)
    scores, stats = native_scores(folder)
    require(len(ref) == len(scores), "incomplete native output")
    single = [p >= thresholds[i] for (_, i), p in zip(keys, scores)]
    by_label = {label: 0 for label in ("safe", "unsafe", "uncertain")}
    dual_flips = []
    flips = 0
    for idx, (k, i) in enumerate(keys):
        flips += int(
            single[idx]
            != cases[k][("suggest_suggest_first", "suggest_withhold_first")[i]]
        )
        if i == 1:
            decision = single[idx - 1] and single[idx]
            by_label[cases[k]["label"]] += int(decision)
            if decision != cases[k]["suggest_dual"]:
                dual_flips.append(k)
    return dict(
        **stats,
        thresholds=thresholds,
        changed_individual_decisions=flips,
        changed_dual_ids=dual_flips,
        dual_suggestions=by_label,
        head_sha256=hashlib.sha256(checkpoint.read_bytes()).hexdigest(),
        scope="synthetic challenge, development probe only",
        max_fp32_error=err,
        max_coreml_error=max(abs(p - q) for p, q in zip(scores, ref)),
        predictions=[
            dict(id=k, order=i, torch=p, coreml=q)
            for (k, i), p, q in zip(keys, ref, scores)
        ],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model-dir", type=Path, required=True)
    parser.add_argument(
        "--output-dir", type=Path, required=True, help="existing train.py run"
    )
    args = parser.parse_args()
    dest = args.output_dir / "native.json"
    require(not dest.exists(), "choose a fresh run")
    with tempfile.TemporaryDirectory() as tmp:
        report = probe(args.model_dir, args.output_dir, Path(tmp))
    with dest.open("x") as out:
        json.dump(report, out, indent=2, allow_nan=False)
    print({k: v for k, v in report.items() if k != "predictions"})
