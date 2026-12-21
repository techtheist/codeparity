# How to obtain trustworthy multilingual evidence

## Use a reference only for the question it answers

**Start with the evidence for each claim.** A reader may know the correct answer and still accept a relation that the text never states. Label what a passage says separately from whether two statements can both apply. A publisher can certify a change without telling us whether any current document is stale.

| Development input | Retain first | What it can test |
| --- | --- | --- |
| REDFM, 7 languages | 4,772 relations with at least three yes votes, no dissent and exact endpoint spans | Finding mentions, linking proposed subjects and objects, proposing relations |
| TyDiQA-GoldP, 9 languages | 3,794 questions with all supplied answer positions exact | Locating evidence in the original language when a question and answer-bearing passage are supplied |
| XNLI, 15 languages | 1,393 underlying pairs with five agreeing votes, rendered 15 ways | Whether a judgment survives translation across ten genres, including conversation, fiction, travel and government |
| [EU correction](correction.json), 3 editions | One publisher-declared replacement affecting six references | Direction of change, date normalization and limited application of the update |

All inputs are development material. There are 21 languages in the union. The first two collections draw on Wikipedia, so the number of independent domains is small. REDFM and TyDi span subjects such as geography, sports and culture. XNLI hypotheses were elicited for the task. None of these counts measures the prevalence of naturally occurring contradictions.

## What the build checks

Paths below are relative to `data/processed/`. Each JSONL row retains a source ID. Spans use zero-based Unicode code points with exclusive ends.

- **redfm/relations.jsonl** contains 6,336 relations from 2,558 passages covering 824 article IDs. All endpoint strings match. Keep 711 two-vote positives, 839 split votes and 14 one-vote holds separate. The predicate is a proposed relation and may have no explicit wording. Missing relations are unlabeled. Use the original vote counts to change the threshold in a sensitivity analysis.
- **tydi/questions.jsonl** preserves all supplied offsets. Of 8,754 answer annotations, 6,488 match exactly. For 2,143 mismatches the answer occurs exactly once, so we log its position as a repair. Another 123 mismatches have multiple occurrences, so the position stays null. The most uncertain answer determines the question tier. Score 1,204 repaired questions separately and withhold 79 ambiguous ones. Multiple references can repeat the same answer.
- **xnli-noncommercial/dev.jsonl** retains the supplied label and all five source votes. In this archive 178 of 2,490 underlying pairs have fewer than three votes for the supplied label. Keep these cases out of a strict reference set. Group all translations by pair and all hypotheses on one premise by prompt. There are 830 prompts. The official test split inside the archive is unused.
- **redfm/pairs.jsonl** joins high-agreement rows by subject ID and property across languages. Of 1,626 combinations, 1,216 share an object ID and 410 have different IDs across 87 groups. The initial verdict is null throughout. The IDs are privileged information for finding candidates. Hide them when testing entity linking.

## Two useful failure cases

1. In REDFM Arabic document 1782534-0, The Hague is explicitly described as the Dutch capital. Chinese 1061276-0 places a museum in Amsterdam, in the Netherlands. Both records have three positive votes for P36, but the Chinese passage supplies location alone. Treat the second predicate as unsupported by the passage. External knowledge cannot fill in the missing words for an entailment test.
2. German 768072-0 and Spanish 375977-0 both credit two directors for Titan A.E. Cross-pairing one director against the other produces a difference that the sources themselves resolve. The property admits multiple values.

These are exploratory readings. Exclude these two subject–property groups from the audit. The examples show why a single label for the whole pipeline obscures the cause of a bad alert.

## Spend review time on the missing labels

1. The deterministic **redfm/review-template.jsonl** samples 12 different-object and 12 same-object cases, one per subject–property group. It hides votes, identifiers of linked entities, and the sampler's decision. It exposes the proposed mentions and relation because this is a verification task. Use copies under `data/reviews/`. Keep the sample ID stable.
2. For each side, ask a reader fluent in that language to mark whether the passage asserts the proposed relation. Record `yes`, `no` or `unclear` in supported and copy the shortest original quote that justifies it into evidence. If no such quote exists, document the missing premise. A bilingual adjudicator can compare independent readings. Machine translation can assist navigation.
3. Check identity, overlapping scope and whether the predicate requires a single value. Mark each yes, no or unclear. Record a verdict of `unsupported`, `compatible`, `incompatible`, `superseded` or `unknown` with a short reason. A replacement requires explicit evidence of order and scope. A conflict requires supported incompatible claims under the same applicable conditions.
4. Have a second reader independently check every proposed conflict and a random sample of the rest. Retain disagreement and abstain where evidence is missing. If a language has no competent reviewer, leave that case open. Record review minutes, unsupported rate, uncertainty and label agreement by language and relation.
5. This balanced sample finds failure modes. To estimate actual precision, independently sample alerts from untouched documents at their natural frequency. To estimate misses, review a small randomly chosen set of complete passages including unflagged ones. Report denominators and intervals by source family. Even zero errors in 24 independent random cases would give a one-sided 95% upper error bound of about 12% under a binomial model. This sample is deliberately enriched.

## Scaling beyond encyclopedias

**First collect published corrections.** Start with a few dozen independently issued notices across public policy, statistics releases and editorial corrections. For each recover the original passage, correction, revised passage and untouched neighboring clause where available. Record the publisher, stable document and clause IDs, revision dates, language, old and new values, exact spans and rights. Accept a replacement automatically only when an explicit old/new marker scopes an unambiguous change and the old and revised texts both round-trip. Missing originals remain notice-only examples. The EU fixture comes from indexed notices because direct access did not yield the full documents. It certifies the direction of replacement only.

**Find natural stale references.** Search independently maintained texts for the old and new values. Check whether the reference describes the same clause, reporting period and version. A historical quotation can be correct. Only a passage that purports to describe the updated rule can be stale. Treat routine changes over time as controls and keep unverifiable cases open.

**Use structured releases as weak supervision.** Match sports results or statistical bulletins to official tables by event, metric, participants, units, period, geography and revision. Require a unique matching cell and explicit supporting text. Distinguish an annual rate from a monthly change and preliminary values from revisions. Audit a random sample per matching rule and language before expansion. Use models to prioritize disagreements. Never use the producing model as its own judge.

**Freeze by family before training.** Group corrections, editions, translations, quotations and near duplicates together. The current family keys are minimum groupings within each source. Before splitting, merge overlapping entities and passages across collections, including cross-language article IDs, and hold out entire publishers, language groups and later dates. Use train splits only after checking rights and contamination. Keep synthetic changes in a separate stress suite. Compare native and translated results independently.

## Sources and use

- [REDFM dataset](https://huggingface.co/datasets/Babelscape/REDFM) and [Huguet Cabot et al., 2023](https://aclanthology.org/2023.acl-long.237/). CC BY-SA 4.0 per dataset card. The processed format retains vote counts and adds tiers, groupings and links.
- [TyDi QA](https://github.com/google-research-datasets/tydiqa) and [GoldP mirror](https://huggingface.co/datasets/google-research-datasets/tydiqa). The mirror lists Apache 2.0. Check underlying Wikipedia text attribution and reuse terms separately before distribution. Changes include recorded offset repairs.
- [XNLI](https://github.com/facebookresearch/XNLI), [paper](https://aclanthology.org/D18-1269/) and [CC BY-NC 4.0 terms](https://github.com/facebookresearch/XNLI/blob/main/LICENSE). Keep this evaluation isolated from commercial use. Do not silently combine it into training exports.
- [Official Journal L 2024/90330](https://eur-lex.europa.eu/eli/reg/2024/1252/corrigendum/2024-06-03/oj/eng). The linked fixture lists all three edition URLs. Dates are normalized for extraction research.

The project records checksums and derived counts. Local raw and processed corpora are excluded from version control. Review permissions for each intended use before publishing data or training a distributed model.

## Reproduce the development corpus

The [corpus experiment](corpus.py) uses Python 3.14 and curl. On a fresh checkout, prepare its environment and fetch the inputs once.

```sh
python3.14 -m venv eval/corpus/.venv
eval/corpus/.venv/bin/python -m pip install -r eval/corpus/requirements.txt
eval/corpus/.venv/bin/python eval/corpus/corpus.py fetch
```

Run the build and tests offline from the project root.

```sh
eval/corpus/.venv/bin/python -B eval/corpus/corpus.py verify
eval/corpus/.venv/bin/python -B eval/corpus/corpus.py build
bash eval/corpus/test.sh
```

Fetch downloads missing files from [pinned sources](sources.json). Verify and build work offline and check all nine SHA-256 digests. Build regenerates files under `data/processed/` and its local `inventory.json`. Save human annotations outside that directory. Use these inputs locally for development only. XNLI has noncommercial terms. See [credits and limitations](#sources-and-use).

## Where to resume

1. Copy `data/processed/redfm/review-template.jsonl` to a fresh file under `data/reviews/` for each independent reviewer. The 24 pairs still need judgments.
2. Check whether both passages support the proposed relation before comparing values. Log unsupported links and ambiguous scopes separately. Use the correction fixture to test the direction and boundaries of a replacement.
3. Measure the failure mix before choosing a model. A public result requires a new blind sample, independent of this development material.
