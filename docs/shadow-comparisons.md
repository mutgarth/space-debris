# Comparing gradient boosting with Qwen

The [trained classifier](../ml/runs/tabular-v1/REPORT.md) runs locally inside Rust. It gets the numeric and categorical facts observed for Cargo artifact groups and incremental caches where the primary model ran. Worktree deletion, blocked candidates and other cache categories are outside this comparison. The scanner saves the real report before scoring. No second Ollama request, Python runtime or new background job is required.

The [scorer](../src/shadow.rs) embeds the 118,603-byte [export](../ml/runs/tabular-v1/fit/gradient_boosting.json) and suggests at or above 0.5916053882146061. The score is a model output with no calibrated safety guarantee. The [comparison](../src/comparison.rs) treats primary Approve as a suggestion and Review or Reject as withholding. It retains the original verdict. Unavailable results are counted separately and never form a pair. The classifier cannot approve or veto actions in any mode. Filesystem checks, user selection and automation rules still apply.

## Inspect a disagreement

1. Run `space-debris shadow-report`. The first line covers the latest recorded scan. History includes repeated observations and may span multiple versions. Disagreement lines include both model names and the report and candidate IDs.
2. For a current case, run `space-debris eval-capture <report-id> <candidate-id>` before the next scan replaces the report. Use the [review workflow](evaluations.md) to obtain an independent judgment. An older ID cannot be substituted into a fresh report.
3. Prioritize suggestions that the primary withheld. Also sample agreements and cases blocked by Rust. Record whether the evidence supports rebuilding the cache, whether a build was active and what remains unknown.
4. Run `space-debris shadow-replay` for an offline comparison against the rolling decisions.json. It does not call either the scanner or Ollama, rerun current eligibility checks, or append results. Replays can overlap live observations. Never add the totals together.

Both commands are read-only. The private file `~/Library/Application Support/space-scout/shadow-comparisons.json` retains up to 500 primary attempts, with scan and candidate IDs, versions, bounded facts, verdict, score, cutoff and suggestion. It excludes paths and free-text reasons. The scanner atomically replaces it under the scan lock. A damaged file causes a warning and stays untouched. Check the latest report ID against latest.json if logging failed. The normal decision log rotates separately.

## First local run on 13 December 2026

| Observation | Pairs | Primary approvals | Boosting suggestions | Disagreements |
| --- | ---: | ---: | ---: | ---: |
| Before activation, Cargo policy v1 replay | 43 | 43 | 43 | 0 |
| Direct report scan, policy v2 | 3 | 3 | 3 | 0 |
| Same machine through launchd, policy v2 | 3 | 3 | 3 | 0 |

The replay covered 12 report IDs and nine distinct contexts. The two live scans repeated three contexts. Each scan saw 46 candidates. Rust excluded 28 report-only candidates, 14 below 100 MiB and one with external hard links. Three artifact groups totaled 2,194 MiB and had zero full days idle. No files moved. Those bytes describe suggested cache size, with no measurement of space recovered.

All paired results were approvals from qwen2.5:3b. A classifier that always suggests would obtain the same agreement here. Before considering replacement, evaluate held-back and ambiguous cases with independent labels and separate repeated inputs, policy versions and model versions. Keep the cutoff frozen for that evaluation.
