# Does balancing actions recover more safe suggestions?

13 December 2026 · Fixed before fitting or model access to the holdout

## Comparison

Fit Juri Lite's 443,137 head parameters on the same 944 synthetic training rows for both arms. Use only the 384 v2 development rows for selection. Keep the encoder, prompt and both answer orders from the [prior experiment](../full-duration-v1/PLAN.md). Compare uniform example weights with inverse-frequency binary action weights. Each safe example receives 944 / (2 × 144) and each unsafe or uncertain example 944 / (2 × 800). Use the same weight for both orders. Weighting option positions would have no effect because we swap the options.

Each arm gets 1,000 full-batch AdamW updates, learning rate 0.0001, weight decay 0.01 and four CPU threads. Pair the dropout seeds 42, 43 and 44. Use 42 for the primary comparison. Use 43 and 44 to check sensitivity only. Record training and development cross-entropy without dropout or class weights and decision counts at 0.5 at initialization, step 20 and every 50 steps. Check for rising development loss as training loss falls, separation of the curves and declining safe recovery. Low average loss can coexist with a useless model.

## Frozen decision

Within each primary arm restore the earliest checkpoint minimizing unweighted development loss. Each order must score strictly above its highest development unsafe or uncertain score. Choose the arm recovering more safe development rows under that rule. Break ties by lower development loss, then favor standard. Zero unsafe and uncertain development suggestions follow by construction. A result of zero safe suggestions fails utility.

Freeze both arms, weights, thresholds, selection, prompt, code and this plan before evaluating. Compare both arms and the previously archived 1,000-step v1 head with its own archived cutoffs in a single pass. Include a deterministic positive-evidence check that mirrors the rubric as a consistency control. It cannot demonstrate independent predictive performance.

## Evaluation boundary

The v2 commitment SHA-256 is `aa6b6f33f37ce9c830a34ce513ccfd06754ab4fedc4687684d5d8da50757ac26`. It was checked for integrity and novelty during dataset construction. No model has scored it before this experiment. Keep all 264 evaluation rows out of fitting and tuning. No post-test threshold adjustments or reselection.

For the two neural arms and prior baseline, report 0.5 and frozen thresholds, suggestions by label and variant, affected families and order disagreements. Invalid scores fail the evaluation. Separate the 24 familiar safe controls from the 240 novel hazardous or ambiguous combinations. This design tests rejection of unfamiliar hazards. It cannot establish recovery of unfamiliar safe cases. Any unsafe or uncertain suggestion blocks automatic use. Even perfect synthetic scores require independent evidence before deployment. No service changes.
