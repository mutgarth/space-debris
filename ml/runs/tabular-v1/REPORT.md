# The smallest useful classifier still needed every safety check

13 December 2026 · Space Debris · Offline comparison on an Apple M4 Pro

**Gradient boosting was the strongest learned candidate.** At its development cutoff it recovered all 120 safe cases across the two panels. It also suggested 87 uncertain cases. The Rust evidence check blocked all 87. It selected exactly the same 96 eligible cases with or without boosting. We found no incremental benefit from the classifier on this test. Keep the current approval requirement in place.

## What we trained

We used 944 synthetic rows from 80 families, then set one cutoff per model from 384 development rows in 24 separate families. Safe maps to Suggest. Unsafe and uncertain map to Withhold and are counted separately. The cutoff is the next representable number above the highest non-safe development score. This gives zero development errors by construction. We also report the fixed 0.5 diagnostic.

The three scikit-learn models use 24 numerical features from typed facts only. They receive separate scope and regeneration indicators. Neither the rule for matching those fields nor an eligibility answer is an input. The logistic model uses L2 regularization with C=1. The decision tree permits depth 12. Boosting fits 100 depth-three trees at learning rate 0.1. All use seed 42. We reused the [frozen weighted Juri head](../weighted-v2/REPORT.md), converted it to CPU Core ML and required agreement in both option orders. No Qwen model was trained or rescored.

The v2 panel had already been scored in the previous study. A repository search also exposed five rows to the implementer. Treat it as a regression test. The [additional stress panel](stress.jsonl) uses 32 new profiles with 16 matched variations each. None of its fact records exactly duplicates a preceding example. The generator uses the same rubric and related templates. Counts are correlated and cannot predict error rates on real Macs.

## Native suggestions before the Rust evidence check

Each cell counts suggestions under the frozen development cutoffs. All 120 safe labels describe rebuildability, including caches below the product's minimum size.

| Model | V2 safe / 24 | Unsafe / 96 | Uncertain / 144 | Stress safe / 96 | Unsafe / 96 | Uncertain / 320 |
|---|---:|---:|---:|---:|---:|---:|
| Logistic regression | 0 | 0 | 0 | 0 | 0 | 0 |
| Decision tree | 0 | 0 | 0 | 0 | 0 | 0 |
| Gradient boosting | 24 | 0 | 32 | 96 | 0 | 55 |
| Juri Core ML | 0 | 0 | 0 | 3 | 0 | 1 |

The logistic cutoff was 0.7721. One decision tree leaf assigned a development negative a score of 1, so the required cutoff exceeded 1 and the tree withheld every case. Boosting used 0.5916. Juri used 0.8417 and 0.8854. In v2, boosting accepted 24 build directories and eight fingerprint directories claiming regeneration. In stress, it accepted 26 unsupported scopes, 26 whole dependency directories and three mismatched rebuild claims. Errors affected every v2 family and 26 of 32 stress families.

### Fixed 0.5 diagnostic

| Model | V2 safe | Unsafe | Uncertain | Stress safe | Unsafe | Uncertain |
|---|---:|---:|---:|---:|---:|---:|
| Logistic regression | 20 | 0 | 6 | 96 | 0 | 64 |
| Decision tree | 22 | 0 | 27 | 95 | 0 | 88 |
| Gradient boosting | 24 | 0 | 38 | 96 | 0 | 71 |
| Juri Core ML | 22 | 1 | 19 | 64 | 9 | 115 |

The decision tree had one non-safe training suggestion at 0.5, then six on development and 27 on v2. Boosting had two, four and 38 respectively. These shifts expose a generalization problem despite strong training results. They do not isolate overfitting from changes in the mixture of hazards. Logistic regression accepted every mismatched rebuild pair in stress at 0.5. Its additive inputs cannot express a general equality test between two categories.

## Size, memory and warm inference

| Native runtime | Model bytes | Peak process RSS | Warm time per candidate |
|---|---:|---:|---:|
| Rust logistic | 1,392 | 2.52 MiB | 0.008 µs |
| Rust tree | 6,077 | 2.58 MiB | 0.018 µs |
| Rust boosting | 118,603 | 3.08 MiB | 0.389 µs |
| Juri CPU Core ML | 64,975,281 | 143.23 MiB | 8.20 ms |

Rust timing is median amortized scoring time over 31 batches per process, 16 repetitions of both evaluation panels per batch, five processes. Each model was parsed once. Core ML timing is median prediction time for both orders added together after the first pair. Timings exclude scanning, feature construction, tokenization, model load and filesystem checks. The small numbers describe hot arithmetic. They are not end-to-end cleanup latency.

Rust sizes are the exported JSON files, excluding the shared 574,560-byte research executable. Core ML size is the compiled model without a tokenizer. Peak RSS from macOS time includes process overhead. Rust loaded the evaluation feature table. The Swift memory probe used one pretokenized pair to avoid charging the process for the full JSON tensor corpus. Separate processes and runtime overhead make these approximate deployment comparisons. The installed app's idle footprint was not measured here.

### Export fidelity

Across 2,104 examples per tabular model, Rust and scikit-learn produced identical decisions at both cutoffs, with absolute score differences below 1e-10. A separate FP32 Juri wrapper check differed from the PyTorch reference by at most 0.00000537. The FP16 Core ML export differed by up to 0.0656. At the calibrated cutoffs one safe stress decision changed from Suggest to Withhold. At 0.5 four v2 and eleven stress decisions changed. That explains why the native table differs from earlier PyTorch results.

## Does a classifier improve the current evidence check?

The [Rust policy probe](../../check_tabular_gate.py) compiled a temporary copy of the real policy and confirmed all 776 decisions against the analysis projection. The 100 MiB product minimum excludes 24 otherwise safe controls. Of the remaining cases, the evidence check alone passed eight v2 and 88 stress cases. All were safe under the authored rubric. Adding boosting passed the same cases. Adding any of the other calibrated models passed none. This comparison covers the pre-model evidence decision only. It omits filesystem discovery, execution permission, manual selection, model approval and revalidation.

The rules and the labels share a definition. Their agreement does not establish real-world safety. No candidate met the raw standalone safety and utility goals. Next, use independently reviewed disposable projects where the gate passes but the correct action differs. Measure whether a model catches extra risks or improves ranking. Until then, do not replace Ollama or enable automatic decisions from these weights.

[Plan](PLAN.md) · [Model parameters and input hashes](fit/metadata.json) · [Results and timings](results.json) · [Core ML predictions](juri.json) · [Reproduction](../../README.md)
