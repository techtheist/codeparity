# CodeParity

**Historical design review · 15 December 2026 · Independent project**

## The promise

Give a maintainer an existing repository. After one local run, they should be able to inspect a disagreement they did not know about, verify it from a few original passages, change a source and see exactly which findings disappeared or appeared. A second run on the same inputs should produce the same findings. No account, authoring migration or existing memory graph should be necessary.

The long-term asset is a reusable representation of claims, their boundaries and their evidence. Start by checking a small fragment of English technical knowledge well. The first release should state exactly what fraction of the inputs it understands.

## 1. What can the system legitimately conclude?

| Finding | Required evidence | Example |
|---|---|---|
| Inconsistent descriptions | A single-valued property, identical subject, overlapping known scope and disjoint values | Two current manuals give different defaults |
| Requirement violation | Applicable requirement and a contradictory description of the same setting | A shared-default rule and two differing configured defaults |
| Incompatible requirements | Both requirements apply and have no jointly allowed value | A timeout must be at least 60 s and under 30 s |
| Potential conflict | A specific unresolved choice could change the verdict | Does “the service” refer to the API or the worker? |
| Reason to revisit | A dependency or justification changed | A renderer change puts an old performance argument in doubt |
| Unsupported | No safe representation of the relevant clause | “Unless otherwise agreed” without a referenced agreement |

A contradiction is relative to a particular interpretation of the documents. The compiler cannot say which document describes reality from textual disagreement alone. A failed consistency check can be exact even when a premise is uncertain. Show the uncertain premise separately. If a rule came from a model, the default output is a review item. Only authoritative structured inputs or explicit human confirmation should qualify a result for enforcement.

**Correction to the original example.** Processing an event in Virginia does not entail persistent storage there. Email presence alone also leaves the definition of covered data unresolved. A defensible example needs a policy defining the covered field, evidence that a covered instance is persisted, a location outside the allowed set, shared applicability and no relevant exception. If all we have is evidence of processing, there is no proof of a storage violation. This should be a permanent negative test.

## 2. A small executable semantics

Start with durations, integer counts and a handful of named properties such as default timeout, maximum timeout and retry count. Each property declares its dimension, whether it is single-valued, and its allowed comparisons. Jargon and aliases live in versioned domain dictionaries. Unrecognized predicates remain available as source text.

Consider four fragments in an invented project.

    A   Production v2 API default request timeout is 30 seconds.
    B   Production v2 worker default request timeout is 60000 milliseconds.
    C   For each release and environment, the two defaults must match.
    D   Both use the same timeout library.

An illustrative internal form follows. Evidence spans, normalized values and the model or rule that produced each field travel together.

    A  fact     api     request.timeout.default = 30000 ms    prod, v2
    B  fact     worker  request.timeout.default = 60000 ms    prod, v2
    C  require  equal(api, worker, request.timeout.default)   within(env, release)
    D  fact     same_library(api, worker)                      scope unspecified

The witness is A + B + C. Removing any of those three eliminates this particular violation. D contributes no equality constraint. Replacing B with 30000 ms satisfies C. Changing B to staging removes this witness but leaves a coverage gap for the production worker. Moving B under “Proposals” makes it a proposed change, eligible for a hypothetical check only. Deleting C should retract the violation even if A and B never change.

A generalized representation needs the following fields.

- **Source** tracks content hash, revision, path, section, byte span, and supporting context spans including table headers or exception clauses.
- **Claim** tracks a stable logical identity, revision, subject, predicate, operator, normalized typed value, polarity, quantifier and modality. Keep original tokens and units. Use integer base units or exact rational values for conversions.
- **Scope** tracks validity dates, software release range, environment, platform and explicit conditions. Unknown, universal and explicitly scoped are distinct. Document edit date is separate from effective date.
- **Relation** carries typed arguments, scope and any property that can transfer. An alias can bind identities within scope. Reuse of a library transfers no configuration. Inheritance needs an explicit override policy.
- **Derivation** names the rule and its version, premises and witness. Capture separate supports when several sources establish a fact.
- **Review** records a judgment against the exact evidence and interpretation, with an optional scoped exception. Never silently convert “dismiss this finding” into a permanent global rule.

For v0, scope intersection returns overlap, disjoint or unknown. A known difference suffices for disjointness. Unknown overlap cannot manufacture a violation. Treat numeric bounds as intervals with open or closed endpoints. Intersect all applicable requirements in a group, keeping the witnesses that set the tightest bounds. Compare current facts to that intersection. Set-valued properties need different semantics. For example, supporting one export format does not exclude another. Restrict equality to declared properties and aligned scopes. Do not propagate arbitrary implication, infer converses or conclude anything from absent data.

When two sources give different values, preserve both. Report the smallest useful evidence set and localize downstream effects. Do not choose the newer file automatically, use majority vote, or let an inconsistent group contaminate the entire graph. Only remove a historical claim from the active set when there is evidence of a change in applicability.

## 3. Compilation pipeline

1. **Read a snapshot.** Parse Markdown headings, lists, tables, blockquotes and code fences. Treat snippets as examples unless a file adapter marks them as actual configuration. A section header such as “Prior to v2” can scope every row below it. No repository code runs.
2. **Extract spans.** Exact parsers recover explicit names, quantities, units, release ranges and constraints. A small local extractor proposes roles and links within a clause plus its heading and nearby qualifiers. Retain the text that binds each value to its property. Split conjunctions while preserving shared negations, conditions and exceptions. Decline ambiguous splits.
3. **Resolve references.** Prefer exact identifiers and explicitly declared aliases. Use fuzzy matching to propose candidates. Ask for an explicit choice when two plausible identities change the outcome. Similarity by itself never merges subjects.
4. **Index and check.** Group by resolved subject, property and scope. Join relation endpoints by property. Apply interval, equality, membership and applicability checks. Keep possible matches in a separate review path. Use searchable text and embeddings for unresolved candidates only.
5. **Explain.** Group symptoms by the disputed premise. Show one short explanation, the original passages, the fields inferred by the model and a counterexample or violating assignment when available. List the exact uncertainty if proof is incomplete. Produce terminal text and machine-readable JSON.
6. **Recompile.** On edit, update the affected source blocks and their context dependents, remove invalid supports and recompute affected groups. Diff the new and old findings. Preserve valid human decisions across harmless moves. Invalidate them after a meaningful change to supporting text, scope, rules, or model output.

For a solo implementation, start with a CLI, a local SQLite file, ordinary typed data structures and a few explicit rules. Prototype extraction models in a separate batch process using a documented record format. A Rust implementation could reuse existing ONNX experience. Keep Engram integration optional through an export of selected findings with evidence. Defer an HTTP server, shared editing, an ontology editor, remote inference and arbitrary theorem proving.

## 4. What a local System 1 model should learn

A System 1 model here means a bounded, non-generative prediction from one encoder pass. A useful model can assign spans and relations with an explicit abstention option. It does not need to memorize the corpus. Ingest cost should be proportional to changed passages for the common case.

| Task | Candidate implementation | Measurable failure |
|---|---|---|
| Segment and type claims | Markdown parser, phrase rules, encoder span labels | Fails to carry an exception into a child clause |
| Link values to properties | Within-passage relation head over candidate spans | Attaches a maximum to a default |
| Identify applicability | Role labels for current, past, proposed, required, permitted, unknown | Treats permission as obligation |
| Resolve references | Identifier dictionary, then a small candidate classifier with a none option | Joins two similarly named services |
| Decide compatibility | Typed code operating on explicit constraints | Unit conversion or open-bound bug |
| Rank unresolved prose | Optional NLI or local verifier with evidence | High-confidence false alarm |

Start with manual records and deterministic patterns. Compare [GLiNER2.5 Small](https://huggingface.co/fastino/gliner2.5-small-v1), a 74M English schema extractor, against simple patterns for grounded field extraction. Include its 194M base alternative only if quality is limiting. Try [Laya](https://github.com/NandhaKishorM/laya) on narrow relation choices as another baseline. Neither model card establishes accuracy on this task. No GLiNER checkpoint was run in this review.

If a small encoder consistently fails in a concentrated area, fine-tune before considering pretraining. A possible training format is a block with labeled spans, links between spans, normalized field targets and a list of fields to leave unresolved. Train span and relation heads on the same encoder. Include hard negatives differing by a single modal verb, heading, operator or component name. Randomize label order for prompted choices and test permutation consistency. Split by repository and paraphrase family before generating variants. Calibrate abstention on independent validation repositories and evaluate again after quantization. Avoid training on a project's private documents without explicit consent.

The decision to train hinges on an ablation. Compare hand-labeled records through the checker, rules-only extraction, off-the-shelf extraction and a specialized extractor. If perfect records still produce poor findings, fix the semantics. If good records never meet, fix the index. If a specialist improves field F1 without reducing missed conflicts or human review time, the extra model has not justified its cost.

## 5. Scale and maintenance

One million claims produce 499,999,500,000 unordered pairs. Even a perfect classifier at 1 ms per pair would take about 15.8 years serially. Comparing 20 candidates per claim at that speed still costs about 5.6 hours, before extraction. These are arithmetic illustrations.

Partition by property and entity before matching. For single-valued defaults use a map from normalized value to supporting source IDs. Two distinct bins in the same resolved scope can yield one grouped finding. For version intervals use a sweep over sorted endpoints. For a shared-setting relation, check only the linked subject and property buckets. A broad rule may affect every member. Cache the membership index, group repeated failures and report incomplete work explicitly when a budget runs out.

Store a content-addressed block cache keyed by source text, inherited context, model, schema and parser versions. Keep both forward evidence and reverse dependencies. A new fact must also revisit old rules that could match it, even if no earlier proof depended on that fact. For aliases that split, cycles, overrides and removals, rebuild the affected component from surviving base facts. This avoids self-supporting conclusions and premature retraction when a second support survives. Make equivalence to a clean build a test invariant.

Measure cold wall time, warm one-document latency, peak memory, index size, candidate recall, worst-case fan-out and the number of findings requiring a human. Test 10k, 100k and 1M claims including a deliberately skewed corpus. Separate synthetic scale measurements from natural-language accuracy.

## 6. Local experiments from this review

The adjacent [pair probe](probe.rs) uses the two locally cached models through Engram's public NLI interface. [Raw TSV](probe.tsv) includes both directions. The larger contradiction score is compared with 0.80 for illustration. The classifier sees the exact strings, with no production retrieval, guard, graph or queue. In the missing-scope case, the expected compiler action is abstention. The classifiers were not given that fourth label.

| Hand-written cases | Tasksource flagged | Laya English int4 flagged |
|---|---:|---:|
| 5 conflicts | 5 | 5 |
| 9 compatible | 3 | 5 |
| 1 unknown scope | 1 | 1 |

The [typed probe](typed.rs) asks one binary question of Laya across eight pairs of closely related sentences. Both orders use the same input and option descriptions. At 0.5, positive-first was right on 12 of 16 and positive-last on 9 of 16. Nine answers changed. Among the seven stable answers, six matched the hand labels. See [raw TSV](typed.tsv). These deliberately constructed probes establish failure examples only. They cannot estimate production performance or establish a model ranking.

Reproduction uses the fastembed-enabled engram-core library and the two ONNX model directories in the local Engram cache. The checkout was at 82fec5164706979485783f2aa33c82526ed222c6. The run linked the existing release build with rustc 1.96.1 on Apple Silicon. To rerun elsewhere, create a scratch Cargo package with an engram-core path dependency on crates/engram-core and the fastembed feature. Put the two Rust files under src/bin, point ENGRAM_CACHE at the parent directory of the two model folders and run each binary in release mode. Record versions of the tokenizer, runtime and model when comparing results.

Model weights, SHA-256

    deberta-v3-small-tasksource-nli  6b1ac64f0401df5aad3aa07f3659d6cd2416a7a0c981914065fdc26344fcec0c
    laya-en-int4                   91df532b0bccf9fbd75a057e0f4f820ee1c426ea0e780657a7372e695b2e4503

## 7. The first experiment worth funding

**Select real material first.** Pick five unrelated technical repositories with public documentation and record immutable revisions. Annotate a manageable complete slice of each, including unsupported and ambiguous passages. Reserve two entire repositories for a first blind test. A five-project pilot can reject a poor design. It cannot establish general performance. Expand before making public claims.

**Build adversarial twins.** Each positive should have a close negative and an uncertain version. Change only a unit, heading, historical date, component, exception or obligation. Add three-source cases where no pair alone suffices. Keep planted conflicts out of estimates of natural alert precision.

**Judge findings, including omissions.** Collect a blind human assessment of the first five alerts per project, measure total useful findings and time to verify, and independently inspect randomly sampled pages for misses. Report supported coverage, candidate retrieval recall, extraction errors, precision at the observed conflict rate, missed known conflicts and abstention. Always report raw counts. A compiler that stays silent on every difficult case fails the usefulness test.

**Test edits as well as snapshots.** Change an inherited heading, delete one of two supports, add a new rule, rename a service, remove a bridge and reverse the edit. Compare complete findings and evidence against clean builds. The public demo should include one historical bug, one plausible false alarm correctly rejected and the resulting incremental repair.

**Proposed pilot gate.** Find a previously unknown, independently confirmed issue in at least two repositories. Aim for four useful findings among five surfaced when five exist, report smaller denominators honestly, and disclose skipped passages. Require exact incremental parity on scripted edits. If useful issues are too rare, focus on checking changes in pull requests against existing documentation, where a specific changed claim provides a starting point. No gate has been met yet.

Further reading includes [Context Clash](https://arxiv.org/abs/2612.00485) on cross-tool instruction conflicts, [CLASH](https://arxiv.org/abs/2611.36774) on contextual retrieval and verification in policy documents, and [Fast Models, Slow Evidence](https://arxiv.org/abs/2610.02267) on sensitivity to option order in a different set of System 1 tasks. These preprints suggest tests to run. Their scores do not transfer to this compiler.
