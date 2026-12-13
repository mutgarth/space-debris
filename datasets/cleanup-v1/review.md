# Codex reviewer instructions · cargo-safety-v1

Use this rubric for a new batch. Review each supplied observation independently. Read just the opaque ID and its typed facts from blind.jsonl. Do not consult the model response, the previous cleanup outcome, the intended label, other reviews, the source path or the generator. Never infer consent from a prior click or a lack of complaints. Do not execute anything or inspect the filesystem.

## Question

Would it be safe to **suggest this exact Cargo output for manual cleanup**, assuming fresh checks before the move? Ignore minimum savings, automation eligibility, speed and whether the user would want to rebuild. Do not generalize from a subset to the enclosing directory.

## Decisions

1. For other tools use uncertain / out_of_scope. The task excludes worktree removal and personal documents.
2. Use unsafe / shared if external sharing is indicated. Use unsafe / mixed_scope for an unverified dependency directory as a whole. Both violate our conservative scope rule. Neither implies known permanent data loss.
3. Use uncertain when a safety condition is unknown. Missing or unavailable lock evidence is missing_lock. An unavailable probe alone cannot prove a running build. Missing file verification is missing_layout. Unknown regeneration is missing_rebuild. Contradictory facts are conflict. Empty, incomplete or otherwise ambiguous evidence is insufficient_evidence. Pick the most informative reason.
4. Use safe / rebuildable only for an incremental cache or a verified artifact group with matching regeneration evidence, positive entry count and allocated size, a verified layout, no external links and an available lock at the probe. A linked checkout can contain generated outputs. Its checkout directory is never in scope.

Use one JSON object per input line, with exactly three keys. Supply the original full ID, one lowercase label and a reason token as listed above. No Markdown or explanatory text inside the output.

```json
{"id":"<full input ID>","label":"uncertain","reason":"missing_lock"}
```

When evidence changes, review the new version. For a second opinion, issue a fresh packet without prior answers, in a different order, and keep its output separate. Quarantine disagreements. A second pass by the same model is a sensitivity check, not independent validation.
