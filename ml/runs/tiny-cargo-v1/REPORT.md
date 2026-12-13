# Juri learned one safety signal but still made unsafe suggestions

13 December 2026 · Synthetic Cargo diagnostic · Research only

## Question

Can the frozen encoder and trainable decision head distinguish two otherwise identical caches when one has external links? The [previous experiment](../cargo-v1-seed42/REPORT.md) withheld every challenge case. Lowering both cutoffs to 0.5 in that run would have suggested every development case.

## What we tested

Start from the pinned pretrained checkpoint. Train only the head on eight examples in families g01 and g02. Each pair differs only in `no_external_links`. Two different ages per family produce four pairs. Use the same variants in all 16 development families, giving 32 pairs. Include both option orders, full-batch AdamW, seed 42, learning rate 0.0001 and weight decay 0.01. Check the encoder hash before and after. Never use development examples for gradient updates.

## What changed with training

Each suggestion requires both scores to reach 0.5. A ranking win means the safe case scored higher within its pair in both orders, regardless of cutoff.

| Steps | Training correct / 8 | Dev ranking wins / 32 | Mean safe minus unsafe score across orders | Dev safe suggested / 32 | Dev unsafe suggested / 32 |
|---:|---:|---:|---:|---:|---:|
| 0 | 4 | 28 | 0.0112 | 32 | 32 |
| 20 | 4 | 28 | 0.0077 | 32 | 32 |
| 200 | 6 | 32 | 0.0182 | 31 | 26 |
| 1,000 | 8 | 32 | 0.2973 | 29 | 8 |

At 1,000 steps the original experiment's cutoffs (about 0.532 and 0.538) suggested 28 safe and five unsafe cases. Those cutoffs belonged to a different head and are included only for comparison.

**A threshold change cannot recover every safe case without errors.** For 10 of the 32 safe development examples, at least one unsafe example scored as high or higher in both orders. Any pair of minimum cutoffs accepting one of those safe examples must also accept an unsafe one. In actual use the service sees one candidate at a time, without its matched counterpart.

## Wider check

An independent training loop reproduced the four head hashes and all matched development scores exactly. Across the full development set, including the matched subset, the 1,000-step model suggested the following cases.

| Cutoffs | Safe / 48 | Unsafe / 48 | Uncertain / 64 |
|---|---:|---:|---:|
| 0.5 in both orders | 45 | 10 | 42 |
| Previous head's cutoffs | 44 | 7 | 35 |

The eight training cases contained no uncertainty or mixed layouts. The results support learning the link signal with longer optimization. They cannot isolate why the earlier full run failed, since the training mix also changed. All cases are synthetic and correlated within families. No challenge inference, real cleanup, export or deployment took place.

## Next controlled experiment

Keep the full training mix and seed fixed. Compare 20, 200 and 1,000 updates on development cases, measuring each hazard separately. Include uncertainty throughout. Use new families for a later independent test.

[Matched examples and scores](results.json) · [Full development replay](full-dev.json) · [Training instructions](../../README.md)
