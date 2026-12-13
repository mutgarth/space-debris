# AI-assisted datasets · Reading notes and decisions

Consulted 13 December 2026. These sources motivate the method. None tested Space Debris or establishes the reliability of Codex as a cleanup reviewer. All local counts come from the [dataset](README.md) and experiments in this directory.

## Who labels the data?

- [Gilardi, Alizadeh and Kubli, ChatGPT Outperforms Crowd-Workers for Text-Annotation Tasks](https://arxiv.org/abs/2303.15056). Results on specific text annotation tasks support testing a model as a labeler. Transferring that result to irreversible filesystem actions would require separate evidence. We name the reviewer and retain an uncertain class.
- [Zheng et al., Judging LLM-as-a-Judge with MT-Bench and Chatbot Arena](https://arxiv.org/abs/2306.05685). Judge bias can involve answer position and self-preference. Hide previous verdicts, separate the labeler from the model under test, and repeat both option orders. A fresh reviewer should be given only the rubric and blind packet.
- [Hamel Husain, Using LLM-as-a-Judge For Evaluation](https://hamel.dev/blog/posts/llm-judge/) and [AI Evals FAQ](https://hamel.dev/blog/posts/evals-faq/). Start from concrete failures, compare automated judgments with domain review and keep refining the rubric. Our current human agreement is unknown. Prior lack of complaints cannot fill that gap.

## How should synthetic examples be created?

- [Long et al., On LLMs-Driven Synthetic Data Generation, Curation, and Evaluation](https://aclanthology.org/2024.findings-acl.658/). Treat generation, curation and evaluation as distinct activities. Space Debris uses separate seed profiles, validators and an offline diagnostic. They share assumptions, so the diagnostic cannot establish external validity.
- [Wang et al., Self-Instruct](https://arxiv.org/abs/2212.10560). Seed-based expansion and filtering informed our approach. We chose explicit transformations for a bounded task. The pipeline does not recursively ask a model to invent and grade its own examples.
- [Kaushik, Hovy and Lipton, Learning the Difference that Makes a Difference](https://arxiv.org/abs/1909.12434). Build paired examples that differ on one meaningful dimension. Change the sharing flag and expect the safety judgment to flip. Change age or size and expect safety to stay constant.
- [Ribeiro et al., Beyond Accuracy: Behavioral Testing of NLP Models with CheckList](https://arxiv.org/abs/2005.04118). Test capabilities individually. Missing evidence, shared outputs, conflicting facts and sensitivity to irrelevant changes deserve separate counts.

## What makes the comparison credible?

- [Lee et al., Deduplicating Training Data Makes Language Models Better](https://arxiv.org/abs/2107.06499). Duplicates and train/test overlap can distort estimates. We use exact projected evidence hashes, family splits and a previous-benchmark check. These do not catch all correlated targets.
- [Gebru et al., Datasheets for Datasets](https://arxiv.org/abs/1803.09010). The dataset card records motivation, sources, derivation, class mix, access boundaries, known limits and intended use. The manifest and checksums aid reproduction.
- [How To Use Decision Models for Evals](https://hamel.dev/blog/posts/decision-model-evals/) and [scikit-learn, tuning decision thresholds](https://scikit-learn.org/stable/modules/classification_threshold.html). Choose error costs before selecting a cutoff. Fit cutoffs on development data. Evaluate on separate targets and check calibration before interpreting a score as a probability. Here 0.5 is a fixed diagnostic choice.

## How to extend this study

1. Use an independent reviewer for all provisional positives and disagreements, plus a stratified sample of negatives and unknowns. Record the reviewer, prompt version, evidence version and review exposure. Do not silently relabel an old batch.
2. For difficult cases, construct a disposable filesystem example with a known rebuild procedure, before/after hashes of protected content and injected lock failures. Distinguish measured outcomes from Codex's expected outcome. Include real ambiguous proposals where the upstream checks passed. Do not weaken the production scanner.
3. For v2 ask Codex to propose new failure families from the error log. Review plausible facts, impossible combinations, expected changes and invariants separately before adding templates. Keep fault injection marked as such. Reject duplicate or unsupported rows.
4. Withhold changed versions of the same projects from training. Freeze the prompt, feature projection, model, option ordering policy and thresholds before a fresh evaluation. Keep uncertainty and invalid replies as separate columns. Compare against the deterministic policy alone.
5. The Juri [model card](https://huggingface.co/Aneurologic/afm-juri-lite-32m) describes sensitivity to option descriptions. Replay the [embedded model benchmark](../../docs/embedded-eval/README.md) after conversion. Neither a new teacher nor a new trained head gets execution rights from an offline experiment.
