# How much evidence does one passage provide?

Research note · 15 December 2026 · Local replay and proposed experiments

**First test a frozen verifier on one side of a proposed relation.** The compiler needs to know whether the passage actually asserts the relation between the indicated mentions. Even perfect agreement on entity IDs leaves that question open. Cache each answer before joining claims. Compare the two supported claims only after establishing identity, scope, modality, time and whether the property must agree.

## What the saved results already tell us

Run `python3.14 eval/research/replay.py` from the project root after the [offline corpus build](../corpus/README.md#reproduce-the-development-corpus). It reads the saved English [pair scores](probe.tsv), [binary choices](typed.tsv) and the REDFM pair index. No model download, inference, training or review labels are needed. The two hand-written probes are stress tests. The index supplies workload counts only.

### A higher contradiction threshold cannot solve the observed errors

Each cell counts flagged cases in the order **conflict / compatible / unknown**, out of **5 / 9 / 1**. Aggregate the two directional contradiction scores, then flag at 0.80 as in the [original probe](design-review.md). The minimum requires both scores to clear the cutoff.

| Model | Maximum | Mean | Minimum |
| --- | --- | --- | --- |
| Tasksource DeBERTa v3 small | 5 / 3 / 1 | 5 / 2 / 0 | 5 / 2 / 0 |
| Laya English int4 | 5 / 5 / 1 | 3 / 2 / 0 | 3 / 2 / 0 |

With the maximum, the lowest score among conflicts is 0.927625 for Tasksource and 0.879285 for Laya. **For each model a compatible pair and the unknown outrank that conflict.** No cutoff on that score retains all five while excluding those two. Averaging or requiring agreement loses Laya's shared-value and negation cases. Keep directional disagreement as a review signal. An unflagged unknown still needs an explicit abstention. Passage-to-claim entailment is directional and should never be symmetrized this way.

### Repeating the choice needs a one-pass control

At 0.5, reversing Laya's options changes 9 of 16 decisions. Align both scores to the same answer before averaging. For a matched review budget, rank each method by distance from 0.5 and keep seven, the number on which the orders agree.

| Method | Correct on all 16 | Correct among seven retained |
| --- | ---: | ---: |
| Yes first | 12 | 7 |
| Yes last | 9 | 4 |
| Mean of both orders | 12 | 7 |
| Require agreement | — | 6 |

Seven retained means nine deferred. The eight pairs of related statements are too few to pick an order or threshold. The result justifies comparing a single fixed order with double scoring at matched coverage and measured cost. The [Fast Models, Slow Evidence preprint](https://arxiv.org/abs/2610.02267) independently reports order sensitivity in agent tasks. Its rates do not transfer here.

### Reuse support scores before comparing pairs

| REDFM development slice | Pairs | Side occurrences | Distinct relation IDs | Passage IDs | Reusable share |
| --- | ---: | ---: | ---: | ---: | ---: |
| All | 1,626 | 3,252 | 1,742 | 985 | 46.4% |
| Different object IDs, a subset | 410 | 820 | 355 | 219 | 56.7% |

Count one query per side and fixed template. The saving assumes identical model inputs whenever a side recurs. Key the cache by source ID, revision and context hash, ordered endpoint offsets, predicate, language, template, tokenizer, model and preprocessing versions. Invalidate on inherited context changes. Keep the score and original evidence offsets together. Pair-specific judgments still need both sides. These counts say nothing about elapsed time, independent sample size or conflict prevalence.

## Which research transfers?

| Evidence | Experiment suggested here | Limit |
| --- | --- | --- |
| [Sainz et al., EMNLP 2021](https://aclanthology.org/2021.emnlp-main.92/) verbalize relations as hypotheses and report 63 F1 zero-shot and 69 with 16 examples per relation on TACRED. | Use a fluent, reviewed template per predicate and language with the ordered mentions. Score the original passage as premise and keep all three NLI scores. | TACRED type constraints, negative labels and model sizes differ. Missing REDFM edges remain unlabeled. |
| [Rosenman et al., EMNLP 2020](https://aclanthology.org/2020.emnlp-main.302/) find classifiers can detect a relation and compatible entity types yet attach the wrong arguments. [Poliak et al., 2018](https://aclanthology.org/S18-2023/) diagnose hypothesis-only shortcuts. | Collect reviewed distractor pairs in passages containing multiple plausible mentions. Compare full evidence with hypothesis-only and evidence-deletion controls. | A score that survives deletion warrants inspection. Alternate evidence may remain. Modified inputs stay in a separate stress suite. |
| [GLiREL, NAACL 2025](https://aclanthology.org/2025.naacl-long.418/) scores many labels and entity pairs per encoder pass. [Thomas et al., LREC 2026](https://aclanthology.org/2026.lrec-1.480/) find AlignRE with description or prototype rejection competitive when the correct label is withheld. | Time a joint relation proposer on dense passages with fixed mentions. Compare against cached NLI on the same candidates. Test whether it can abstain when no offered label fits. | Pair scoring grows quadratically in mentions. Withholding a label is a simulated challenge. Verify language coverage and checkpoint rights before use. |
| [Varshney et al., 2022](https://aclanthology.org/2022.repl4nlp-1.23/) learn when NLI predictions are likely wrong. [Kamath et al., ACL 2020](https://aclanthology.org/2020.acl-main.503/) find value in out-of-domain errors for selective QA. | After collecting independent labels, try a small error predictor using the frozen encoder's existing scores. | A confidence estimate can still fail on a new publisher or language. Compare error at equal coverage. |

## A compact model with a benchmark trap

Compare [MiniLMv2-L6](https://huggingface.co/MoritzLaurer/multilingual-MiniLMv2-L6-mnli-xnli) against [mDeBERTa v3 base](https://huggingface.co/MoritzLaurer/mDeBERTa-v3-base-mnli-xnli) as a stronger reference. The [MiniLM configuration](https://huggingface.co/MoritzLaurer/multilingual-MiniLMv2-L6-mnli-xnli/blob/main/config.json) gives six layers and width 384. Its 250,002 × 384 token embedding alone holds about 96 million weights. Measure peak resident memory and CPU latency locally. Read each pinned checkpoint's label mapping and retain neutral.

**Both cards name XNLI development as fine-tuning data.** Even the unanimous subset in this project overlaps their training. Exclude it from independent evaluation, model selection and calibration for these checkpoints. Keep the official test untouched and respect the [corpus terms](../corpus/README.md#sources-and-use). [Shihab et al., LUHME 2026, Table 1](https://aclanthology.org/2026.luhme-1.19.pdf) report 71.3% mean accuracy for MiniLM and 80.8% for mDeBERTa on XNLI test, with identical predictions across all 15 languages on only 21.9% and 38.9% of items respectively. Unanimity measures consistency, including unanimous mistakes. Measure pairwise flips on independently verified translations separately from accuracy on independently authored passages.

## Proposed experiment and stopping rule

1. Finish the [blinded 24-pair audit](../corpus/README.md#spend-review-time-on-the-missing-labels) without showing scores. Use it to identify failure modes only. If scope dominates, prioritize explicit scope extraction. If unsupported predicates recur, test the verifier. Keep independent manual judgments outside regenerated data.
2. Freeze separate fitting, calibration and blind families before tuning. Group editions, translations, shared entities and near duplicates. Include fresh publishers, later dates and complete unflagged passages. Preserve source IDs and evidence offsets for scoring, and hide privileged link IDs from predictors. Count distinct sides separately from pairs.
3. Hold candidate mentions fixed across rules, frozen MiniLM and mDeBERTa. Compare a local sentence with the source block including heading and qualifiers, recording truncation. Use a single template per run. Keep a second paraphrase as a measured extra pass. Separately assess span and candidate recall with rules and localized GLiNER so a verifier cannot hide missed mentions.
4. Rank by entailment score, then compare the margin over the stronger of neutral and contradiction. If reviewed errors recur, fit a regularized logistic classifier to independent support judgments using the two entailment logit differences, truncation and missing-context indicators. Keep unclear cases separate and count any promoted as unresolved. Fit on training families only. Choose thresholds on calibration families. A positive scalar temperature can change confidence but preserves the winning class and binary margin ordering. [Cross-lingual calibration work](https://aclanthology.org/2022.emnlp-main.170/) also cautions about complex structured outputs.
5. On blind families report supported, unsupported and unclear counts among retained outputs, coverage, supported recall, missed findings from complete passages, review minutes, warm CPU p50/p95 and peak memory. Break down by language, predicate and source with family-level intervals. Prefer the cheaper method unless the extra model reduces unsupported promotions or review time at matched supported recall without increasing unresolved promotions or missed conflicts. If the data cannot distinguish them, leave the choice open.

The experiment ends at review prioritization. Only explicit premises and deterministic checks can justify a definitive finding.
