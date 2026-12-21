# What does a three-source check establish?

**Proposed English pilot** · The scanner should find the code that determines an outcome, show which assertion addresses it and explain where the sources disagree. A reviewer should be able to check the result without trusting the model. The following trace is a manual development exercise.

## A test can find code through its output

The [corpus protocol](../corpus/README.md#L23) states that the initial verdict for each generated pair is null. The [test](../corpus/test_corpus.py#L56) reads the pair file and asserts that the field is null. It never calls the producer directly.

Follow the file name through [the test reader](../corpus/test_corpus.py#L25) and [the writer](../corpus/corpus.py#L45). The [write call](../corpus/corpus.py#L196) consumes [the result of candidates](../corpus/corpus.py#L181). The [yielded record](../corpus/corpus.py#L140) initializes the field to `None`. A different [review record](../corpus/corpus.py#L168) also initializes a verdict to `None`. A search for the field name and value alone would find both. The output path distinguishes the two. A reviewer can later assign a verdict without contradicting an initial-state rule.

### Hand check of five selected output properties

I compared each generated pair against its two original relation records. All 1,626 rows satisfied each of the five checks. Separately, I read the [documentation](../corpus/README.md#L23), [generator](../corpus/corpus.py#L131) and [assertions](../corpus/test_corpus.py#L56). The last two columns count explicit descriptions and direct assertions of the particular property.

| Selected property | Description | Test assertion |
| --- | --- | --- |
| Source languages differ | Across languages | Both languages compared |
| Both sources share the emitted subject ID | Joined by subject ID | Both subjects compared with the pair |
| Both sources share the emitted property | Joined by property | Both predicates compared with the pair |
| Each initial verdict is null | Initial value stated | Each verdict checked |
| Each `same_object` flag equals the result of comparing the two object IDs | Counts by object identity given, field rule implicit | The sample count uses the flag, no per-pair comparison with source IDs found |

Under that strict rubric, explicit documentation and direct assertions each cover **4 of 5** selected properties. The fifth has indirect evidence on both sides. This is a deliberately selected slice, with one reader. It estimates neither overall project coverage nor automated accuracy. All five output checks pass even though one lacks a direct assertion.

## What counts as a contradiction?

Two supported claims contradict when they apply to the same subject, property and feasible circumstances and cannot both hold there. For requirements, intersect the allowed outcomes. For an implementation, show an input satisfying the guards where its result violates the requirement. For a test, identify the assertion and the input it actually constrains. Keep the direction of conditions explicit. A necessary condition alone cannot establish sufficiency.

| Evidence | Report treatment |
| --- | --- |
| Equivalent claims with the same applicability | Group their support. Flag possible duplication separately only when useful. |
| Different values with disjoint versions, different lifecycle stages or allowed alternatives | Compatible. Preserve each scope. |
| The same case admits no common outcome | One conflict with the smallest supporting evidence and a distinguishing input or incompatible bounds. Include all relevant sources. |
| A plausible conflict depends on an inferred identity, unclear exception or unverified path | Review item stating the missing premise. A model score cannot certify it. |
| A document, assertion or implementation link was not located | Coverage gap. Distinguish a searched case from a skipped one. |

Apply the same rules to two documents. Three linked sources help explain a mismatch, but no majority vote selects a winner. A test and implementation may share a mistake. Agreement on one input establishes only that case.

## Coverage and consistency are separate

Freeze a list of observable behaviors for the supported code slice before looking for documents or tests. Identify each by output or operation, condition, scope and outcome being checked. Keep its identity stable when the expected value changes. Count each behavior once.

- **Documentation coverage** counts behaviors with a grounded description of that case divided by all eligible behaviors.
- **Assertion coverage** counts behaviors with an assertion constraining that case and outcome divided by the same denominator. A call or mention alone contributes nothing. This score cannot establish execution, line coverage or a passing test.
- **Three-source coverage** counts the intersection of those two sets over the same denominator. Record disagreements even when all three sources are linked. Report agreement and conflicts separately among comparable cases.
- **Reverse check** starts with documented obligations and reports those with no located implementation. A code-only inventory would hide them.

Print raw counts, the selection rule, unsupported files, unresolved links and deferred cases. If scanning stops before the inventory is complete, withhold the overall percentages. If linking stops later, show confirmed links as a lower bound against the frozen inventory. Never infer absent behavior from a failed search.

## Spend model time where it can change a finding

1. **Index once.** Store source spans, roles, typed observations and a small table of links with reasons. Follow exact symbol references, calls, output paths, read/write fields and assertions first. Retain the context of headings, conditions and overrides. Build a neighborhood on demand from these links.
2. **Find missing links.** Use a lexical index over names and surrounding text. Add vector retrieval over plausible candidates for paraphrases. Merge ranked lists, deduplicate and cap the work before scoring. Mask the disputed literal in the retrieval query while preserving it for comparison. Test whether adding terms from a linked assertion recovers a symbol the document never names.
3. **Check the cheap cases.** Compare normalized types, units, intervals, equality and supported branch outcomes. Keep overrides and scope checks. Group repeated evidence before generating model jobs.
4. **Queue individual questions.** Prioritize a missing premise that changes a verdict, especially when it affects several checks. Ask whether a passage supports a specific reading, or which of a few candidates it describes, including an explicit “none” option. When the evidence itself is missing, defer. Cache identical questions with their context, model and template versions. Batch similar lengths and cap total calls and elapsed time. Log work saved, deferred cases and warm and cold latency.
5. **Keep only justified links.** Save the assertion, relevant code span and documentation with their roles and uncertainty. Use suggestions for review. Keep a count of discarded candidates and sample them for missed links. A separate graph database or diagram is optional.

## Experiments informed by the papers

| Research | Experiment and limit |
| --- | --- |
| [Wang et al., requirements-to-code traceability](https://link.springer.com/article/10.1016/j.jksuci.2024.102118) and [Xue et al., code-search preprint](https://arxiv.org/abs/2611.20455) | Compare a strong lexical baseline, structural links and fused lexical/vector retrieval. Measure exact identifiers and paraphrases separately. Finding a relevant file still leaves the deciding branch to locate. |
| [Toradocu](https://star.inf.usi.ch/media/papers/2016-issta-goffi-toradocu.pdf) | Translate a narrow class of documented conditions into checkable predicates. Its Java comments already identify the method. Our Markdown pilot has to recover that link. |
| [Sainz et al., relation extraction via entailment](https://aclanthology.org/2021.emnlp-main.92/) | Test a passage against one verbalized relation at a time. Score support separately from cross-source compatibility. The reported task was textual relation extraction. |
| [GLiREL](https://aclanthology.org/2025.naacl-long.418/) and [Thomas et al., efficient relation extraction](https://aclanthology.org/2026.lrec-1.480/) | In dense paragraphs compare one pass over several candidate relations against cached single-relation checks. Include passages where none fits. Limit candidate pairs and measure rejection errors. |

The [saved local replay](README.md) found that changing the order of two options changed 9 of 16 Laya decisions. Use an optional slow model only if it reduces missed links or reviewer effort at a fixed time and false-alarm budget. The replay measures neither production speed nor general accuracy.

**First comparison.** Hand-label the deciding branch, equivalent implementations, relevant assertions and no-match cases before scoring. Compare structural and lexical retrieval alone, then add vectors, then selective verification. Use the same candidates to isolate the verification step. Track correct path in the top five, wrong selected links, unsupported promotions, abstentions, missed contradictions and review time. Include failures outside the shortlist. Keep repository families separate and score edited thresholds and renamed fields as stress tests. Add a graph traversal only if it recovers missed evidence beyond the direct links at acceptable cost.
