# Longer training recovered 29 safe cleanups and suggested 13 uncertain ones

13 December 2026 · Synthetic Cargo v1 · **Keep this head out of automatic cleanup**

The previous 20-step model withheld every challenge case under its own development cutoffs. With 1,000 updates and the same cutoff rule, the new head suggested 42 cases. Of these, 13 lacked reliable evidence for cleanup. This is a research checkpoint only.

## Training and overfitting

The [plan recorded before training](PLAN.md) fixes the data, optimizer, checkpoint selection and safety checks. All 320 training examples were used. The head at step 20 matched the original seed 42 hash exactly. No encoder weights changed. These losses were measured without dropout after each checkpoint, unlike the previous training log's pre-update losses.

| Seed 42 updates | Training loss | Development loss | Safe suggested / 48 | Unsafe / 48 | Uncertain / 64 |
|---:|---:|---:|---:|---:|---:|
| 20 | 0.7063 | 0.7070 | 48 | 48 | 64 |
| 200 | 0.5830 | 0.5862 | 0 | 0 | 0 |
| 1,000 | 0.1874 | 0.2242 | 38 | 4 | 0 |

The table uses a fixed 0.5 cutoff in both option orders. At 200 updates a lower loss coincided with an empty menu. At 1,000 all four unsafe development suggestions involved shared files.

![Seed 42 training and development losses and suggestion counts](learning.svg)

**Development loss fell at every measured point across all three seeds.** We saw no reversal through 1,000 steps. The seed 42 gap increased from 0.0006 at step 20 to 0.0368 at step 1,000. At the final step the model recovered 87/96 safe training examples versus 38/48 on development. This warrants caution about generalization. The minimum occurred at the end of the planned range, so we have not established the optimal duration.

At 1,000 steps the three development losses ranged from 0.2239 to 0.2247. All three seeds suggested four unsafe cases at 0.5. They recovered 38–40 safe and suggested zero or one uncertain case. Seeds vary dropout on the same families and cannot estimate performance on new machines. See [42](curve-42.json), [43](curve-43.json) and [44](curve-44.json).

## Frozen selection and challenge

The preselected primary run was seed 42. Its minimum development loss selected step 1,000. We restored its weights and saved the [decision cutoffs and hashes](selection.json) before computing challenge features. Each cutoff just exceeds the maximum unsafe or uncertain development score for its order. Both must pass. The zero errors on development under that rule follow by construction.

| Split and rule | Safe / 48 | Unsafe suggested | Uncertain suggested | Families with errors / 16 |
|---|---:|---:|---:|---:|
| Development, calibrated | 28 | 0 / 48 | 0 / 64 | 0 |
| Challenge, 0.5 | 40 | 2 / 64 | 22 / 96 | 12 |
| Challenge, calibrated | 29 | 0 / 64 | 13 / 96 | 8 |

The 13 uncertain suggestions included six missing entry counts, six contradictory rebuild signals and one unknown origin. The first two variants were absent from training. The order-specific decisions disagreed on 24 of 208 challenge cases under the calibrated rule. Requiring agreement still let those 13 errors through.

[Development predictions](dev.json) · [Challenge predictions](challenge.json). This previously inspected challenge contains related synthetic variants. Zero observed unsafe suggestions at the calibrated cutoffs cannot establish real-world safety. No real records entered training, no files were cleaned and no model was deployed.

## Next test

Require complete, consistent rebuild evidence before a candidate is eligible. Add matched training examples for uncertainty and reserve fresh families with different combinations of missing evidence for an independent test. Compare against a simple rules-only baseline and measure missed safe cleanups alongside unsafe and uncertain suggestions. Avoid tuning on these challenge results.

[Reproduction instructions](../../README.md)
