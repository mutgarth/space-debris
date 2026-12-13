# Juri Cargo safety research

This is an offline experiment, not a cleanup policy or a deployable model. It trains only the 443,137-parameter head of the pinned pretrained AFM Juri Lite 32M checkpoint. Its synthetic labels and already-inspected challenge set do not establish real-world safety. No result authorizes cleanup or overrides existing safeguards. See [the dataset description](../datasets/cleanup-v1/README.md) and [embedded evaluation](../docs/embedded-eval/README.md).

## Run

Use a disposable Python 3.12 environment with the versions in `requirements.txt` and a separately obtained local checkpoint verified by `checkpoint.py`. Training does not download models. `fetch.py` is a separate optional checkpoint bootstrap; inspect it before use. Run from the repository root, with a fresh output path:

```sh
python -B ml/train.py --model-dir /absolute/path/to/model --output-dir /absolute/path/to/new-output
python -B -m unittest discover -s ml -p 'test_train.py' -v
```

Defaults are seed 42, 20 full-batch AdamW epochs, learning rate 0.0001, weight decay 0.01 and four CPU threads. Command-line flags can change the first three. Exact reproducibility across machines or dependency versions is not guaranteed; the metadata records versions, inputs and settings. Direct dependencies are pinned; this is not a hash-locked transitive environment. The output directory must not already exist. The checkpoint loader verifies every pinned file before executing its source; the trainer checks the pinned dataset manifest, its contents, source and seeds. Do not modify those files in place.

Only canonical JSON serialization of the approved facts, the fixed instruction, and the option descriptions enter the encoder. It caches the input to the real head for both option orders while the encoder is frozen and in evaluation mode, under `no_grad`. Training remaps the target to the option position. Safe means suggest; unsafe and uncertain both mean withhold. Before and after training, the encoder state is hashed and compared.

The frozen Juri, trained Juri and two existing logistic controls are compared. Each cutoff is the smallest Python float above the highest development score for an unsafe or uncertain case; a score at or above its cutoff suggests. Juri has one cutoff per order. This dev-set rule gives no guarantee for held-out data. Training and cutoffs are completed before challenge features are computed. The challenge set has been inspected during previous research and is not an independent release test.

`results.json` contains per-case Suggest scores, decisions and separate safe, unsafe and uncertain counts on dev and challenge. Juri also reports option-order decision flips and a conservative decision requiring both orders to pass. Coverage is the fraction suggested; safety failures count both unsafe and uncertain suggestions. Logistic controls use their existing features and optimizer, with the same development cutoff rule. `head.safetensors` contains only the trained head's unprefixed state dictionary. `metadata.json` records hashes, versions, the training loss and configuration; the head is not promoted or installed. Output files can include synthetic IDs and labels but no private audit records.

## Reproduce the first run

[Read the results and limitations](runs/cargo-v1-seed42/REPORT.md). The first experiment recovered no safe candidates. Keep the research head out of the service.

From the repository root with Python 3.12 and uv, use a new working directory outside the repository.

```sh
work=$(mktemp -d)
uv venv --python 3.12 "$work/venv"
py="$work/venv/bin/python"
uv pip install --python "$py" -r ml/requirements.txt
"$py" ml/fetch.py "$work/model"
"$py" ml/train.py --model-dir "$work/model" --output-dir "$work/run"
```

The optional macOS probe needs Swift and Core ML. It reads that run, builds in a temporary directory, checks both option orders against PyTorch and writes native.json once. It never installs a model.

```sh
uv pip install --python "$py" -r ml/requirements.txt coremltools==9.0
"$py" ml/native_probe.py --model-dir "$work/model" --output-dir "$work/run"
```

## Can Juri learn one safety signal?

[Read the matched-pair experiment](runs/tiny-cargo-v1/REPORT.md). Using the environment and model above, run from the repository root with fresh output paths.

```sh
"$py" ml/tiny.py --model-dir "$work/model" --output-dir "$work/tiny"
"$py" ml/runs/tiny-cargo-v1/replay.py "$work/model" "$work/full-dev.json"
"$py" -m unittest discover -s ml
```

The replay independently repeats optimization and compares exact head hashes and scores with the archived run. Differences in numerical libraries or hardware can break that exact match. Both scripts write only research measurements.

## Full training duration study

[Plan](runs/full-duration-v1/PLAN.md) · [Results and learning curves](runs/full-duration-v1/REPORT.md)

Using the Python environment and verified checkpoint above, run from the repository root. The output directory must be new.

```sh
"$py" ml/duration.py --model-dir "$work/model" --output-dir "$work/duration"
"$py" -m unittest discover -s ml
```

This experiment checks exact reproduction of the archived step 20 head on the pinned runtime. It may stop on hardware or library versions that produce different floating-point results. It writes three curves, one research head, its selection record and predictions for development and challenge. The archived plot can be regenerated with `python3 ml/runs/full-duration-v1/plot.py`.

## Cargo v2 weighting study

[Recorded plan](runs/weighted-v2/PLAN.md) · [Results](runs/weighted-v2/REPORT.md) · [Evaluation protocol](../docs/cargo-v2-evaluation.md)

Use the pinned environment and verified model from the setup above. Run from the repository root. The fitting command requires the exact combined train file generated by the v2 dataset command. It only reads training and development examples. The freeze command checks both arms and records file hashes without opening the holdout.

```sh
"$py" datasets/cleanup-v2/dataset.py combine
"$py" ml/weighted_fit.py --model-dir "$work/model" --output-dir "$work/comparison"
"$py" ml/weighted_eval.py freeze --run "$work/comparison"
"$py" -m unittest discover -s ml
```

The following command opens the holdout and scores both frozen heads and the previous v1 baseline. It refuses to overwrite an evaluation. Replays are regression checks. Use a fresh, independently reserved set for future selection claims.

```sh
"$py" ml/weighted_eval.py evaluate --run "$work/comparison" --model-dir "$work/model" --ack-holdout-access
```

The archived plot can be regenerated with `python3 ml/runs/weighted-v2/plot.py`. All weights here are research artifacts. The running service does not read them.

## Comparing small Rust classifiers with Juri

[Read the comparison](runs/tabular-v1/REPORT.md) and [study design](runs/tabular-v1/PLAN.md). The new classifiers run offline in a separate benchmark executable. The scanner does not load these models.

On macOS, run from the repository root with the existing v1 and v2 datasets, including the combined training file. The comparison reads the previously evaluated v2 holdout as regression data. The following uses the archived Juri scores so a neural runtime is optional.

```sh
work=$(mktemp -d)
uv venv --python 3.12 "$work/env"
py="$work/env/bin/python"
uv pip install --python "$py" -r ml/tabular-requirements.txt
SPACE_SCOUT_HOLDOUT_ACCESS=1 "$py" -B -m unittest discover -s ml -p 'test_tabular*.py'
"$py" -B ml/tabular.py --output-dir "$work/fit"
cargo build --release --locked --manifest-path ml/tabular-native/Cargo.toml --target-dir "$work/target"
"$py" -B ml/tabular_compare.py "$work" "$work/target/release/cargo-classifier-bench" ml/runs/tabular-v1/juri.json
"$py" -B ml/check_tabular_gate.py
```

The comparison refits each classifier and checks exact parameter reproduction. It benchmarks only verified local exports. Per-case tabular scores are keyed by facts digest with reference and native predictions in that order. The Rust check needs the app's locked dependencies available offline. The results file is written once in the working directory.

To rerun the neural baseline with Swift and Core ML, use a separate environment and the frozen weighted head. The fetch command downloads the pinned base checkpoint. Supply the resulting juri.json to the comparison in a fresh run.

```sh
uv venv --python 3.12 "$work/neural"
neural="$work/neural/bin/python"
uv pip install --python "$neural" -r ml/requirements.txt coremltools==9.0
"$neural" -B ml/fetch.py "$work/model"
"$neural" -B ml/tabular_juri.py "$work/model" "$work/juri.json"
```
