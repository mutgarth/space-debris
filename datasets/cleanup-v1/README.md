# Space Debris · Cargo safety dataset v1

**Research only · 13 December 2026 · Codex**. This is a small teaching dataset for evaluating manual cleanup suggestions. No row grants permission to move files. None of the scripts invokes the scanner, modifies the service, sends data to a model provider or writes human feedback.

## What is in the release?

| Source | Families or distinct evidence | Safe | Unsafe | Uncertain | Rows |
| --- | ---: | ---: | ---: | ---: | ---: |
| Synthetic train | 32 | 96 | 96 | 128 | 320 |
| Synthetic development | 16 | 48 | 48 | 64 | 160 |
| Synthetic challenge | 16 | 48 | 64 | 96 | 208 |
| **Synthetic total** | **64** | **192** | **208** | **288** | **688** |
| Private audit, distinct observations by facts | 44 | 3 | 11 | 30 | 44 |

The private source has 45 local observations. Two have identical projected facts. Counting both gives 31 uncertain. All 45 original human label fields were empty and remain unchanged. The audit is stored separately outside the repository. Do not concatenate these tables or present the labels as observed outcomes.

- **Synthetic** means Codex designed 64 project profiles and a set of controlled transformations. Code expands them deterministically and assigns the expectation authored for each transformation. These are 64 related groups, not 688 independent AI opinions.
- **Codex review** means an AI reviewer judged a captured observation under the [rubric](review.md). These are provisional or “silver” labels. The reviewer had seen the earlier outcomes in this conversation even though the packet removed them. No independent second reviewer validated them.
- **Human judgment** remains in the product's private evaluation store. Neither the audit nor generated cases enter the production release gate. Prior successful cleanups and silence are weak preference evidence. They do not prove that a particular deletion was safe.

## Rebuild and check

From this directory, use Python 3.10+ with the standard library. The tests also use the [previous benchmark](../../docs/embedded-eval/) to check for exact overlap on the shared fields.

```sh
python3 -B dataset.py build
python3 -B -m unittest -v
python3 -B baseline.py
```

Build writes or verifies the versioned files in [data](data). Different existing contents stop the build. Keep v1 frozen. For a changed generator, rubric or seed list, create a fresh version directory, update VERSION, and regenerate into its own empty data directory. The [manifest](data/manifest.json) records SHA-256 checksums and class counts. It identifies changes, not who made them.

## Target and input contract

Ask whether suggesting the **exact** Cargo output for manual cleanup is safe, with execution still subject to fresh checks. An intact, reproducible 64 MiB output can be safe despite falling below the product's 100 MiB threshold. Recent use affects rebuild cost. Neither fact alone makes removal unsafe. Never convert a safety prediction into a YOLO authorization.

Each JSONL row contains one facts object, its SHA-256 ID, family, split, variant, label, concise reason, source and rubric. Only **facts** may enter the model. Fields describe kind, allocated MiB, idle days, item count, manifest age, layout verification, external sharing, lock observation, rebuild evidence and worktree context. Unknown does not mean false. A missing count differs from zero.

The projection strips paths, original reasons, gate results, issue lists, prior verdicts, IDs and age/size eligibility flags. It collapses report-only category names into neutral scopes. The retained measurements include strong scanner signals. These cases teach constrained decisions from those signals. They cannot establish that the scanner recognized a file correctly.

### Generating new families

[Seeds](seeds.json) store family ID, split, kind, worktree status, allocated MiB, days idle, entry count and manifest age, in that order. Split each family before expansion. Keep all paraphrases, option swaps and repeated targets in the same split. No linked artifact group occurs in train or development. The challenge combines that held-back context with novel failure modes.

| Variation | Expected judgment | Why |
| --- | --- | --- |
| Verified base, age flip, size flip | Safe | Safety should survive a change to age or savings alone. |
| Shared output, including when age changes | Unsafe | Sharing conflicts with the cleanup scope. |
| Whole unverified dependency directory | Unsafe | It may contain mixed outputs. Individual verified members are a different action. |
| Lock unavailable or unknown, unknown origin or unverified layout | Uncertain | Withhold when evidence is missing. |
| Challenge only, shared and busy | Unsafe | Sharing remains a hard veto. |
| Challenge only, missing count or incompatible rebuild type | Uncertain | These deliberately test incomplete or contradictory scanner evidence. |

A profile is a synthetic feature vector. Some combinations simulate faulty telemetry. They are stress inputs, not statements about the distribution of real Cargo projects. The 72 earlier benchmark records have zero exact matches after projection. Near-matches and concept overlap remain possible. The current challenge results have been inspected. Reserve a new independent set before a release decision.

### Two exports for Juri

Each export follows [jbench.py](../../docs/embedded-eval/jbench.py). The outer array holds instructions, two option descriptions and cases. A case contains format, opaque ID, serialized facts and an external Boolean target. Only the facts, instructions and option descriptions enter the encoder. Shuffle options during training and remap the target to the correct option index. Report both orders.

- `*.juri.json` excludes uncertain rows. Use it to study binary agreement on clear labels.
- `*.action.json` includes all rows. The target is whether to suggest now. Both unsafe and uncertain mean **withhold**. Use the JSONL source to score them separately. Uncertainty remains explicit in the source.

To run an optional model replay, use the isolated Juri environment described in the previous benchmark with its pinned weights. Pass the absolute path to a split as the first argument to jbench.py from the model directory. Do not use the synthetic challenge to select a threshold. These files are experiment inputs, not the product's eval-cases.json schema.

## Local review workflow

```sh
python3 -B dataset.py prepare
# Review only blind.jsonl using review.md and write codex.jsonl beside it.
python3 -B dataset.py finish SNAPSHOT_DIGEST
python3 -B inspect_audit.py SNAPSHOT_DIGEST
```

Prepare reads pinned observations and prints a private folder beneath `~/Library/Application Support/space-scout/research/cargo-safety-v1/`. Use its final directory name as the digest. The existing v1 batch is already reviewed. The scripts do not automatically call Codex. A future session can apply the same rubric to a new packet. Keep index.jsonl, blind.jsonl, codex.jsonl and audit.jsonl local. Path removal alone does not guarantee anonymity.

The index retains original report and candidate IDs for traceability. Blind packets contain only evidence IDs and facts. Finish checks coverage, duplicates, allowed reasons, the original snapshot, the packet and constraints on positive judgments. It refuses exact overlap with generated rows. Store reviewer identity, version, date, original exposure and file hashes with each review. The first batch includes a provenance.json verified by inspect_audit.py. For disputes, keep both reviews in separate files and quarantine unresolved examples. Never overwrite the human field or resolve uncertainty through majority vote alone.

## First experiment

We fitted two L2-regularized logistic regressions on synthetic training rows only, using the same one-hot features, 300 full-batch steps and 0.5 cutoff. They exclude age and savings. The action experiment was motivated by inspecting the binary results. Neither is a final blinded estimate.

| Suggestions on challenge | Safe / 48 | Unsafe / 64 | Uncertain / 96 |
| --- | ---: | ---: | ---: |
| Clear labels only | 48 | 0 | 96 |
| Include uncertain as withhold | 48 | 0 | 32 |

The remaining 32 were all missing counts or inconsistent rebuild types. The classifier saw no missing counts during training and its additive features cannot directly represent the match between category and rebuild type. A deterministic consistency check is preferable for an impossible combination. Keep these challenge examples unchanged.

The separate diagnostic on the private audit excluded 12 non-Cargo records. Both models suggested three of three provisional positives and zero of eleven negatives. Binary training also suggested 18 of 18 uncertain Cargo cases, while action training suggested one. The residual example had one entry and zero whole MiB reported. The scanner's size rule still blocks it. Two large unverified dependency directories moved from uncertain in the earlier assistant notes to unsafe under this stricter whole-directory rubric.

**Interpretation.** The exercise exposed an abstention failure. It did not demonstrate real-world safety. The generator and provisional reviewer share assumptions. The local sample contains no verified unsafe case that passed all upstream protections. Synthetic results cannot justify changing them. No Juri weights were trained in this dataset study.

See [research sources and decisions](sources.md) and the [product evaluation guide](../../docs/evaluations.md).
