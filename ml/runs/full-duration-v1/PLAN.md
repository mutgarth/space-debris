# Does longer training help on the full Cargo dataset?

13 December 2026 · Recorded before training

## Fixed comparison

Use all 320 training rows from Cargo v1, including 128 uncertain examples. The 160 development rows and 208 challenge rows stay separate by family. Verify the existing manifest and encoder hashes. Use the pinned Juri checkpoint and train only its decision head. Keep both answer orders, full-batch AdamW, learning rate 0.0001, weight decay 0.01 and four CPU threads. Map unsafe and uncertain to Withhold, report them separately.

Reproduce the original seed 42 head hash at step 20. Compare steps 20, 200 and 1,000 on the same trajectory. Record a frozen baseline and monitor every 50 updates as well. Repeat with seeds 43 and 44 to assess sensitivity to dropout. Only seed 42 is eligible for the final evaluation.

## Overfitting and selection

Measure cross-entropy in evaluation mode without dropout over both orders for train and development. Also record safe, unsafe and uncertain suggestions at 0.5 requiring both orders, order disagreements and per-variant errors. Look for rising development loss while training loss falls and for widening safety gaps. Repeated synthetic templates may hide overfitting even if development loss falls.

Choose the earliest monitored checkpoint with the lowest development cross-entropy for seed 42, including step zero. Complete the curve to measure later deterioration. Restore that checkpoint. Set each order's cutoff strictly above the highest development unsafe or uncertain score, as in the original experiment. Zero development errors at those cutoffs follow by construction.

Freeze the choice and cutoffs before scoring the previously inspected challenge once. Report both 0.5 and the frozen cutoffs. Count errors by variant and affected family. Zero safe suggestions is a utility failure. Any unsafe or uncertain suggestion blocks automatic use. Even a perfect result needs new independent data before release. No service changes or real cleanup.
