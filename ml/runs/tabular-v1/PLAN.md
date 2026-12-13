# Which local classifier can safely suggest Cargo cleanup?

13 December 2026 · Evaluation design recorded before training

Use exactly the 944 combined v1 and v2 training rows, the 384 v2 development cases and the previously scored 264 v2 evaluation examples. These last examples are regression data. A broad search also exposed five of them to the implementer. Do not use them for model selection. Retain the previous weighted Juri head unchanged as the neural baseline. No private data, service changes or cleanup.

Fit three fixed classifiers with seed 42. Give each the same numerical facts, including explicit missing/zero indicators and distinct scope and regeneration fields. No precomputed safety verdict or cross-field match. Score safe against unsafe plus uncertain. Report both 0.5 and the smallest representable score strictly above the maximum development negative. Use both orders for Juri, with its archived cutoffs. Compare numerical and threshold parity after export.

Add a separate synthetic stress panel with 32 new paired profiles, both cache kinds, linked and conventional contexts, single fact changes and unsupported regeneration claims. Guard against exact overlap. Record the panel before the runs. Count false suggestions by hazard and missed safe controls separately. Because the generator follows our rubric, these results cannot replace field validation.

An internal candidate needs safe suggestions, no unsafe or uncertain suggestions and faithful native decisions. Prefer a smaller and faster model only after those conditions hold. Any failure keeps the model out of live cleanup. No post-test tuning. Measure release Rust scoring on precomputed features and CPU Core ML on pretokenized inputs. Report warm inference, model bytes and whole-process peak RSS separately.
