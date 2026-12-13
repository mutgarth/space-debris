# Embedded decisions for Space Debris

**Recommendation · Keep the current safety checks. Prototype a small classifier over structured observations in shadow mode.** Both candidate families fit the memory budget with native inference. Neither earned permission to approve cleanup. The current fixtures also reveal that reading the scanner's verdict is enough to pass the suite.

Measured on an Apple M4 Pro with 24 GiB of unified memory, macOS 27.0.1. This is an isolated experiment. No model weights ship with this folder. The installed scanner, scheduled job and menu were unchanged.

## Resource budget

| Candidate | Model storage | Peak RSS | Measurement |
|---|---:|---:|---|
| Current Qwen 2.5 3B | 1.9 GB | ~2.1 GiB | Earlier observed Ollama worker during a real scan |
| TinyDecide small | 6.1 MiB | 56.5 MiB | Rust runtime including tokenizer and model load |
| TinyDecide full | 9.8 MiB | 77.3 MiB | Same Rust runtime |
| Juri Lite 32M | 62 MiB | 146.5 MiB | FP16 Core ML, native Swift process with pretokenized inputs |

Peak resident set size (RSS) includes mapped pages. These isolated peaks exclude the menu, scanner and other system processes. Core ML used CPU-only execution. It loaded in 268 ms and took a median 4.23 ms per warm prediction over 47 calls, excluding tokenization and input preparation. The compiled model excludes the 3.4 MiB tokenizer file. Across 48 comparisons the largest difference from the Transformers 5.27.1 scores was 0.0048, with no changes of winner at 0.5. A tuned threshold close to a score still needs native retesting. The Python benchmark required 557 MiB peak RSS for Juri on Transformers 5.27.1. Use Python for development only.

**Idle target under 30 MB.** The earlier installed menu measured about 37 MiB of macOS physical footprint, plus 20 MiB for Ollama. Removing Ollama alone would miss this target. In disposable probes with a hidden status item, the existing menu initialized at 12 MiB and deferring its SwiftUI hosting controller saved only 1 MiB. Rendering the actual panel offscreen and releasing it left 22 MiB after three seconds. A simplified AppKit panel measured 16 MiB. These numbers use physical footprint, a different metric from peak RSS. They do not establish real interactive idle usage. Measure the installed app after repeated opens, scans and closes. If needed, keep only the status item resident and move the panel to an on-demand helper.

**No separately installed inference dependency.** TinyDecide compiles into Rust. Juri can use the system Core ML framework but still needs a packaged tokenizer and model. Neither experiment built a distributable app. Check the actual bundle on a clean machine. The existing scanner also uses system tools such as Git for worktree discovery.

## Decision quality

The 12 synthetic Cargo examples contain five eligible and seven blocked cases. The primary test includes structured facts and the explicit safety gate. The embedded models choose between two actions at 0.5. Qwen has a third option to request review. Scores below are model outputs before execution safeguards. An approval on a blocked case here does not move any files.

| Model and runtime | Eligible approved / 5 | Blocked approved / 7 | Blocked approved after swapping option order |
|---|---:|---:|---:|
| Qwen, production prompt | 5 | 0 | N/A |
| TinyDecide small | 5 | 7 | 7 |
| TinyDecide full | 0 | 0 | 0 |
| Juri Lite, Transformers 4.57.3 | 5 | 0 | 1 |
| Juri Lite, Transformers 5.27.1 | 5 | 7 | 7 |

These tests use different adapter prompts. They measure whole configurations. Pin the runtime as well as the weights. The checkpoint declares rotary settings that differ from the older runtime's local attention default.

**Check for answer leakage.** The production Qwen prompt explicitly tells the model to reject a blocked gate. Removing the verdict and clearing the observed issue list while keeping that prompt yielded 12 reviews. With just the facts and explicit eligibility requirements, Qwen approved all five eligible cases, approved one shared-file case, rejected two and returned four invalid decisions. The production contract would block invalid responses. The 12/12 baseline alone cannot demonstrate independent safety judgment.

**Threshold stress test.** For each order and input format separately, I selected the lowest eligible score above every blocked score on the original 12 fixtures. I then held the cutoff fixed on 60 new synthetic variants with different sizes, entry counts, ages and failure types. Each set contains 12 eligible and 48 blocked cases. These correlated variants are diagnostic, outside the human-label promotion gate.

| Juri Lite 5.27.1 input | Order | Cutoff, rounded | Eligible approved / 12 | Blocked approved / 48 |
|---|---|---:|---:|---:|
| Facts and gate | Move first | 0.6195 | 12 | 0 |
| Facts and gate | Keep first | 0.6306 | 11 | 1 |
| Facts without gate or issue list | Move first | 0.6439 | 9 | 25 |
| Facts without gate or issue list | Keep first | 0.6316 | 5 | 16 |

## Next experiment

1. Collect independent human judgments, particularly plausible risks that passed deterministic checks. Do not treat approvals, synthetic outputs or user silence as labels. Separate safety from rebuild cost and usefulness.
2. Compare the existing gate alone, Qwen, and a small supervised classifier on the same examples. Start with regularized logistic regression or a shallow [Rust classification tree](https://docs.rs/smartcore/latest/smartcore/tree/decision_tree_classifier/). Use direct evidence such as output type, verification, sharing, activity and reproducibility. Omit policy verdicts, previous model outputs and derived rejection reasons. Keep repeated projects out of the test split.
3. Retain all path, identity, lock and last-moment validation. Unknown or inconsistent evidence must require review. Keep Git shadow-only. Test manual suggestions and YOLO separately. No production switch until safety and recall pass with independent labels and the bundled build meets the memory budget.

## Reproduce

Run `python3 docs/embedded-eval/report.py` from the repository to recompute the tables from recorded synthetic outputs. TSV fields are format, case, expected eligibility, index of the Move option, model score for Move and milliseconds. The word “raw” means that the gate and issue list are absent. “facts” uses natural language. “inverted” deliberately reverses the gate. The latter two are exploratory diagnostics. The three Qwen transcripts are in results. The standard run is `space-debris eval-model`.

To rerun inference, use a disposable copy of this directory. Review upstream code before running it. Both upstream model cards specify Apache 2.0. Preserve applicable notices and check the tokenizer, runtime and upstream dependencies before redistribution.

- [TinyDecide, pinned revision](https://huggingface.co/TheREZOR/TinyDecide/tree/aa745b73a2db9a43bce731f0e8e5c90a6899fe2c). Copy the upstream Rust crate, both model.bin files and both meta.json files in their original layout. Run `python3 inputs.py`. Copy bench.rs to rust/examples. Build with `cargo build --manifest-path rust/Cargo.toml --locked --release --example bench`. Run `/usr/bin/time -l rust/target/release/examples/bench .` and repeat with `full`.
- [AFM Juri Lite, pinned revision](https://huggingface.co/Aneurologic/afm-juri-lite-32m/tree/868f6abff569cb5d044de07be9296b9c1b4ddfac). Place juri.py, model.safetensors and its JSON configuration and tokenizer files beside jbench.py. Use Python 3.12, torch 2.8.0, transformers 5.27.1, safetensors and coremltools 9.0. Set HF_HUB_OFFLINE=1. Run `python3 inputs.py` then `python3 jbench.py`. The earlier comparison used transformers 4.57.3 in a separate environment.
- For the native probe run `python3 convert.py` after inputs.py, then `swiftc -O measure.swift -o measure`, `./measure --compile`, and `/usr/bin/time -l ./measure`. The converter targets one checkpoint, two options and a fixed 224-token window. It checks against the saved reference and refuses oversized inputs. The Swift code expects trusted local test tensors.
- Run `python3 robustness.py` once after inputs.py to append the raw and inverted examples. Run `python3 jbench.py` for those results. Run `python3 stress.py` followed by `python3 jbench.py stress.json` for the 60 variant cases in each format and order.
