# Keeping the next Cargo evaluation separate

13 December 2026 · Study design · No model scores on v2 yet

## Why another dataset?

The [full training run](../ml/runs/full-duration-v1/REPORT.md) suggested 13 uncertain cases across eight of the 16 old challenge families. Six lacked an entry count, six had conflicting rebuild evidence and one had unknown origin. Those error categories informed the new training examples. Treat the old challenge as regression evidence from now on. Keep its rows out of training.

Under one simple comparison, the 320 original training rows and 160 development rows each covered the same 13 evidence patterns. The old challenge introduced six more. Count a pattern by scope, lock, layout, sharing, rebuild, zero versus positive size and missing versus zero versus positive entry count. Ignore worktree, age, manifest age and exact positive measurements. These assumptions follow the [manual suggestion rubric](../datasets/cleanup-v1/review.md). They measure diversity in the evidence relevant to that rubric. They cannot establish that two actual directories are interchangeable.

## Before fitting

Use the [v2 dataset instructions](../datasets/cleanup-v2/README.md). Verify checksums, keep all variants of each family together, and fit on training rows only. Use a workspace without the sealed files when fitting. Export only the canonical facts as model input. Keep provenance, labels, reasons, IDs and split names out of prompts. Treat synthetic labels as authored expectations. Never add them to the service's human feedback store.

A useful comparison is the previous head, a head trained with the added examples, and a deterministic evidence check. Predeclare which model is primary, the training budget, seed, selection metric and permitted thresholds. Compare equal training budgets and record the changed class mix. Changing the class mix alone can change the rate of suggestions.

## Before opening the holdout

1. Finish model and threshold selection using development data. Record the exact head hash, encoder revision, prompt, projection, option order policy, cutoffs, code version and evaluation commitment.
2. Decide how to count failures before scoring. For each arm report safe suggestions out of eligible safe cases, unsafe and uncertain suggestions separately, affected families, order disagreements and invalid responses. Report familiar patterns and novel combinations separately. Repeated transformations within a family are correlated.
3. Verify the holdout commitment, then run the frozen comparison once. Preserve predictions and summary together. Never choose a winner or change thresholds on those rows and present the rerun as fresh evidence.

An empty list fails the utility goal. A suggestion on an unsafe or uncertain case blocks automatic use. Synthetic success alone cannot authorize deletion. Test on independently reviewed examples and disposable filesystem fixtures before considering any change to the installed service.

## Limits

The same project and rubric informed generation and checks. The generator and expected decisions are accessible in the repository. Separation prevents accidental use during fitting and supports reproducibility. It provides no secrecy against a reviewer with repository access. After inspecting model errors, keep this batch as a regression suite and reserve new independent examples for future selection.

[Earlier literature and design notes](../datasets/cleanup-v1/sources.md) · [Product evaluation guide](evaluations.md)

## Verification record

The audit used a separate implementation of the written safety rubric. It checked all 1,272 new labels and verified both export formats against the original prompt and canonical facts. It found no exact duplicate facts across the v2 splits, the 688 v1 examples or the 72 earlier benchmark cases. No family ID crossed splits. These checks use synthetic records only and share the rubric's assumptions. They do not constitute independent human labeling.

| New split | Families | Rows | Evidence patterns | New patterns | Rows with new patterns |
|---|---:|---:|---:|---:|---:|
| Train | 48 | 624 | 23 | 8 | 240 |
| Development | 24 | 384 | 29 | 6 | 72 |
| Holdout | 24 | 264 | 18 | 16 | 240 |

“New” compares each split to all of v1 and earlier v2 rows in table order. Familiar safe controls make up the remaining 24 holdout rows. The holdout has 24 synthetic profiles, so 264 rows should never be interpreted as 264 independent projects.

I regenerated the fitting files without a sealed directory, reproduced the holdout byte for byte and verified the [commitment](../datasets/cleanup-v2/holdout-commitment.json). Replacing a v1 training row with a development row in a temporary copy caused the final combine command to reject that input. A clean combine produced 944 distinct training cases, comprising 144 safe, 192 unsafe and 608 uncertain. The safe share falls from 30% in v1 to 15.3% combined. Withholding every case would achieve 84.7% binary accuracy while finding nothing.

The generator and test logic were reviewed and the holdout was read programmatically for aggregate checks. No model has scored it. The [audit](../datasets/audit_cargo_v2.py) requires explicit access. Run from the repository root only for dataset verification.

```sh
python3 -B datasets/audit_cargo_v2.py --ack-holdout-access
```
