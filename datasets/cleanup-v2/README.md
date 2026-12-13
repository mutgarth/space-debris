# Cargo safety synthetic dataset v2

Research only. This expansion addresses missing counts, contradictory rebuild evidence, and ambiguous Cargo cache scopes observed in the [v1 experiment](../../ml/runs/full-duration-v1/REPORT.md). It is a synthetic teaching dataset, not evidence of safe deletion, authorization, production eligibility, scanner correctness, or performance on real machines. Nothing here trains or scores a model, inspects the user's files, or performs cleanup.

## Contents and provenance

The generator assigns independent synthetic project profiles to train, development, and holdout **before** expanding each into related variants. Do not treat rows within a family as independent observations. All facts follow the frozen [v1 schema and rubric](../cleanup-v1/review.md). Labels are authored template expectations, not human reviews or observations. Unknown values remain distinct from false and zero. The sole safe decision is a verified, reproducible incremental cache or artifact group with a matching rebuild type, a positive count and size, no external sharing, and an available lock. Sharing and unverified whole dependency directories are unsafe vetoes even alongside missing or contradictory evidence. Other insufficient or conflicting evidence is uncertain. As in v1, the action export maps both unsafe and uncertain to withhold; the JSONL retains their distinction.

| Split | Families | Safe | Unsafe | Uncertain | Rows |
| --- | ---: | ---: | ---: | ---: | ---: |
| Train | 48 | 48 | 96 | 480 | 624 |
| Development | 24 | 24 | 72 | 288 | 384 |
| Holdout | 24 | 24 | 96 | 144 | 264 |

The deliberately low safe prevalence (about 8% of training rows and 6% of development rows) can reward always withholding. Report safe recovery as well as unsafe and uncertain suggestions, and do not interpret aggregate accuracy alone. The holdout also has an artificial class mix. All outcomes are hypothetical and labels inherit the authors' assumptions.

Train and development include matched safe and negative counterfactuals, both worktree contexts, and overlapping numeric ranges. Three development-only combinations provide a generalization check beyond training patterns. The independent holdout adds combinations and structural cache hazards whose normalized evidence patterns are absent from every v1 split and v2 train/development; it also contains safe controls. Distinct profiles come from common numeric pools, without split-specific size or age ranges. Exact projected facts are checked against all v1 splits and across v2 splits; this does not eliminate conceptual or near overlap. These controlled families are not a sample of real-world prevalence and cannot establish generalization to unknown machines.

`data/` contains the fitting splits, a manifest of hashes and counts, and v1 input hashes. `sealed/` contains the holdout JSONL and Juri exports. `holdout-commitment.json` commits to their SHA-256 hashes and the generator, and records aggregate counts. The holdout and generator are local, readable plaintext: directory separation and the explicit command flag are workflow safeguards, not encryption, access control, or independent proof of creation time. Keep the holdout out of exploration, fitting, prompt design, checkpoint selection, threshold selection, and iteration. If its results influence those decisions, consider it spent and reserve another independent test. No holdout examples need to be printed for integrity checks.

## Rebuild, verify and combine

Python 3.10+ and the standard library are sufficient. From this directory:

```sh
python3 -B dataset.py build
python3 -B -m unittest -v
python3 -B dataset.py combine
```

`build` creates the train/development exports or verifies identical existing files; it refuses to overwrite changed artifacts. The default tests verify the same outputs, schema, labels, family isolation, facts-only exports, checksums, tamper rejection and unsafe vetoes. They deliberately skip the holdout audit. Neither fitting command nor the default tests open `sealed/`.

`combine` writes `data/combined-train.jsonl`, containing exactly the pinned v1 train followed by v2 train. It refuses a changed output. It reads the v1 train, dev, and challenge files solely to verify the frozen manifest and check exact overlap; it never adds dev or the old challenge to the result. The v1 manifest digest is pinned to the value in [ml/train.py](../../ml/train.py). Split hashes, counts, and provenance are checked before any v1 training rows are used. The combined output preserves each row's original source, rubric and family fields. For model input, serialize **only** `facts` exactly as in the v1 Juri exports; never encode label, reason, ID, family, variant, split, or provenance. The combined JSONL is an input for a future fitting pipeline, not itself a Juri export or a training run.

When holdout access is explicitly appropriate, the following verify or deterministically generate the sealed artifacts without printing examples:

```sh
python3 -B dataset.py verify-seal --ack-holdout-access
SPACE_SCOUT_HOLDOUT_ACCESS=1 python3 -B -m unittest -v
# Only needed if the sealed artifacts are missing:
python3 -B dataset.py seal --ack-holdout-access
```

The opt-in test checks the commitment, all split overlaps, and structural novelty against v1 and fitting data. Tests and verification use the visible generator, so these are reproducibility and separation checks rather than independent label review. Hashes detect changes relative to the committed files; they do not independently authenticate their author or date. As with v1, change the generator or assumptions in a new version rather than replacing this release.
