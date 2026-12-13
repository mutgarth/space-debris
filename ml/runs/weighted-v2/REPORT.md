# Balancing the classes still left the cleanup menu empty

13 December 2026 · Offline Cargo v2 study · **Do not deploy**

Both new heads withheld all 264 evaluation cases under their frozen cutoffs, including all 24 safe controls. The weighted model recovered 22 safe cases at a fixed 0.5 cutoff, but also suggested one unsafe and 23 uncertain cases. Neither setting meets the product goal.

## What the development data selected

We followed the [recorded plan](PLAN.md). The only change between the two new training runs was the weight of each example. The 144 safe examples received the same total weight as the 800 unsafe or uncertain ones in the weighted run. We trained only the Juri head, using 944 examples and both answer orders. The encoder hash stayed unchanged. The six runs took 89.52 seconds together and peaked at 655 MiB resident memory for the fitting process. This does not measure the background service.

| Primary run | Step | Training loss | Development loss | Safe / 24 at 0.5 | Unsafe / 72 | Uncertain / 288 |
|---|---:|---:|---:|---:|---:|---:|
| Standard | 200 | 0.440 | 0.325 | 0 | 0 | 0 |
| Standard | 500 | 0.399 | 0.279 | 0 | 0 | 0 |
| Standard | 1,000 | 0.293 | 0.216 | 1 | 0 | 2 |
| Weighted | 200 | 0.675 | 0.682 | 18 | 23 | 118 |
| Weighted | 500 | 0.559 | 0.588 | 23 | 21 | 106 |
| Weighted | 1,000 | 0.381 | 0.413 | 24 | 4 | 73 |

![Training and development curves for seed 42](learning.svg)

**Overfitting check.** Five of six trajectories reached their lowest unweighted development loss at step 1,000. Weighted seed 44 reached its minimum at 950, then both training and development loss rose. Neither primary run showed sustained training improvement alongside validation deterioration. That does not rule out memorizing synthetic templates. Safe cases make up 15.3% of training and only 6.25% of development, which makes average losses hard to compare across splits. No extra updates were tried.

The minimum development loss selected step 1,000 in both primary runs. In both orders for both models, the highest scoring development negative had contradictory rebuild evidence. That pushed the weighted cutoffs to about 0.842 and 0.885. Only one safe development case cleared both. Standard recovered zero. The predeclared rule therefore selected weighted before any holdout prediction. We retained that choice even though it failed the utility check.

[Standard development scores](dev-standard.json) · [Weighted development scores](dev-weighted.json) · [Selection](selection.json) · [Frozen comparison](freeze.json)

## One evaluation on 24 reserved families

Both option orders must pass. Disagreements count cases where the two decisions differed. Error families contain at least one unsafe or uncertain suggestion. Each row reports suggestions.

| Model and rule | Safe / 24 | Unsafe / 96 | Uncertain / 144 | Error families / 24 | Disagreements |
|---|---:|---:|---:|---:|---:|
| Previous v1, frozen | 20 | 2 | 60 | 22 | 35 |
| Standard, frozen | 0 | 0 | 0 | 0 | 1 |
| Weighted, frozen | 0 | 0 | 0 | 0 | 5 |
| Previous v1, 0.5 | 22 | 7 | 82 | 23 | 14 |
| Standard, 0.5 | 0 | 0 | 0 | 0 | 2 |
| Weighted, 0.5 | 22 | 1 | 23 | 11 | 19 |
| Explicit evidence check | 24 | 0 | 0 | 0 | N/A |

All model outputs were finite. The weighted model's unsafe suggestion at 0.5 involved shared output with contradictory rebuild information. Its 23 uncertain suggestions included 16 unsupported cache scopes claiming regeneration, six with zero reported size and missing count, and one conflicting rebuild with missing count. See [predictions and counts](evaluation.json).

The explicit check encodes the same conditions used to write the expected labels. Its perfect agreement verifies consistency with that rubric. It provides no independent evidence that real files are disposable. All 240 novel cases were negative. The 24 safe examples were familiar patterns on fresh profiles. The held-out set is now regression data.

## Next experiment

Build independently labeled disposable filesystem fixtures with known rebuild outcomes, including unfamiliar safe outputs. Compare an explicit eligibility check alone with that check followed by model ranking. Measure useful suggestions missed and unsafe or uncertain ones surfaced. Keep authorization and fresh filesystem checks separate from ranking. Avoid further tuning on these 264 examples.

[Reproduction instructions](../../README.md)
