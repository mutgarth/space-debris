# Juri missed all 48 safe Cargo cleanups

13 December 2026 · Offline research · **Do not ship**

Fine-tuning reduced training loss from 0.8365 to 0.7108. Under our conservative development cutoffs the trained model withheld every challenge case. A service using this decision would show an empty list even when useful cleanup opportunities exist.

## Suggestions on 208 synthetic challenge cases

| Model | Safe / 48 | Unsafe / 64 | Uncertain / 96 |
|---|---:|---:|---:|
| Original Juri | 0 | 0 | 0 |
| Fine-tuned Juri | 0 | 0 | 0 |
| Logistic regression trained on safe and unsafe | 0 | 0 | 0 |
| Logistic regression trained to withhold uncertainty | 48 | 0 | 32 |

Only the safe column should contain suggestions. The last model suggested every case with missing entry counts (16) or conflicting rebuild evidence (16). The challenge includes 16 families with correlated variants. We previously examined these synthetic cases. They cannot establish real-world error rates.

## Method

We used [Cargo v1](../../../datasets/cleanup-v1/README.md) and the [pinned checkpoint](https://huggingface.co/Aneurologic/afm-juri-lite-32m/tree/868f6abff569cb5d044de07be9296b9c1b4ddfac). Training used 320 synthetic examples and both option orders. Only the 443,137 head parameters trained. Encoder checksums matched before and after. No personal audit examples entered training or evaluation.

For each order, we required a score strictly above the highest unsafe or uncertain score among 160 development cases. Both orders had to pass. The trained cutoffs were approximately 0.531549 and 0.538213. Use the full precision in [results.json](results.json). On development, both versions of Juri recovered zero safe cases under this rule. On challenge, reversing options changed three individual decisions for original Juri and zero for trained Juri. Agreement alone says little when every answer is Withhold.

## Local cost and native check

On an M4 Pro with 24 GB, the second CPU training and evaluation run took 16.98 seconds and peaked at 605 MiB resident memory via macOS `/usr/bin/time -l`. Two runs with seed 42 produced identical head and result files. See [settings and hashes](metadata.json).

A disposable FP16 conversion with Core ML Tools 9.0 and the Swift CPU probe measured 64,975,281 compiled bytes, 846 ms load and 4.27 ms median warm prediction per order, excluding tokenization and tensor setup. These numbers do not measure running service memory. Across 416 order-specific predictions, the maximum absolute probability difference from PyTorch was 0.002113 and zero decisions changed. See [native predictions](native.json). This verifies only this challenge and these cutoffs. We kept the research head locally and discarded the converted model.

## Next experiment

Check that the head can learn a tiny balanced training subset, then inspect development scores on matched examples where only one safety fact changes. Test explicit checks for missing counts and inconsistent rebuild evidence. Track safe cases recovered alongside unsafe and uncertain suggestions. Reserve fresh families for the next evaluation before considering any deployment.

[Reproduction instructions](../../README.md)
