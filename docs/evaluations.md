# Evaluating local cleanup decisions

A good manual suggestion is a specific set of outputs that can be rebuilt without losing user work. Automatic cleanup has stricter eligibility rules. Never treat a previous approval, the age of a directory, or the absence of a complaint as evidence that removal was safe.

## Review a sample

1. Use `space-debris eval-review` to find the current report and candidate IDs. Pin a sample with `space-debris eval-capture REPORT_ID CANDIDATE_ID`, or omit the candidate ID to pin the current report. Include proposals, rejections and skipped cases. Repeated scans of one project provide limited additional evidence.
2. Open **… → Review saved cases**. This view hides the previous decision. Inspect the evidence and use **Give feedback**. Choose **Safe** for rebuildable output, **Unsafe** where removing the candidate could lose work or violate a safety constraint, and **Uncertain** when the facts are insufficient. A small cache can be safe even when cleaning it saves little. A verified lock at scan time says nothing about subsequent activity.
3. Review mismatches by case ID. Separate bad model judgments from discovery gaps and policy vetoes. If a directory contains both personal files and generated outputs, rejecting the directory can be correct even when selecting individual artifacts is worthwhile. Add a regression case for each recurring failure.
4. Keep human labels independent. Avoid labeling a second batch after looking at the candidate model's results on that batch. Use fresh examples when iterating on prompts.

## Compare installed models

```sh
space-debris eval-compare qwen2.5:3b
space-debris eval-compare qwen2.5:3b "$CANDIDATE_MODEL"
```

Set `CANDIDATE_MODEL` to another installed local chat model. The first command reports coverage and evaluates a single model. The second runs a regression check against the first model. Each run reads one snapshot of the pinned cases. The fingerprint changes when the cases or labels change. Record the model build, prompt, schema and settings alongside the fingerprint. A local model tag can change over time.

- **Precision** is the fraction of approvals with a safe label among cases labeled safe or unsafe. **Recall** is the fraction of safe cases approved. A zero denominator makes the metric unavailable.
- **Missed MiB** totals the allocated sizes of safe cases that the model rejected or sent for review. Different scans can include the same files. This measures missed opportunities across cases, not unique disk space.
- **Raw results** include shadow inputs. Manual and YOLO results use only cases that passed the corresponding deterministic checks. A manual-only artifact group never contributes to YOLO recall. Older samples can lack this evidence. Git worktrees have no execution permission and retain a separate synthetic suite, `space-debris eval-worktree-model`.
- **Uncertain** cases stay outside precision and recall. An approval on one of them needs investigation. Model errors and missing data are reported separately.

Identical Cargo contexts with matching labels and eligibility count once. Conflicting repeats fail the gate. Changes to the same target can still appear as distinct cases. The comparison reports unsupported categories separately.

Use the comparison command's exit status to block a release when evidence is insufficient, unsafe or uncertain cases are approved, or precision, recall or missed MiB regress. Ten safe and ten unsafe examples per required slice are a minimum for this check. This small sample cannot establish a real-world safety guarantee. The check does not install a model, edit the configuration or authorize cleanup.

## Evaluate a model that produces probabilities

Qwen's current structured response is categorical. Do not convert its risk words into probabilities. For a scoring model, save the estimated probability of **safe** for each example before using labels to select a threshold. Obtain the dataset identifier from `eval-compare`. Run `space-debris eval-thresholds scores.json` locally. The example below shows the format of one row. It is too small to pass.

```json
{
  "dataset_fnv1a64": "0123456789abcdef",
  "model": "example-scorer-v1",
  "score_provenance": "held-out local classifier, version 1",
  "disjoint_groups_confirmed": true,
  "scores": [
    {
      "report_id": "101",
      "candidate_id": "2",
      "group_id": "projectA-debug",
      "split": "train",
      "probability_safe": 0.93
    }
  ]
}
```

Supply one score for every labeled case with context. Use a dataset with one observation per group and no repeated sanitized context. Each mode requires at least ten safe and ten unsafe eligible cases in each split. Keep entire reports on one side of the `train` / `holdout` split. Use opaque IDs and omit paths. The producer must verify the grouping because sanitized records cannot prove project identity. Labels come from the pinned dataset.

The evaluator selects manual and YOLO thresholds independently using training scores. It chooses the lowest observed safe score above every unsafe or uncertain training score. Approval requires a score at least as high as the threshold. The held-out split measures the result. Calibration bins compare mean probability with observed safety frequency. A lower Brier score means smaller mean squared probability error. A threshold is an offline experiment only. Reusing the same holdout to adjust a threshold invalidates its independence.

See [Hamel Husain's evals FAQ](https://hamel.dev/blog/posts/evals-faq/) for error analysis and [Decision Model Evals](https://hamel.dev/blog/posts/decision-model-evals/) for threshold selection and calibration.
