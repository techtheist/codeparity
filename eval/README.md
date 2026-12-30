# Evaluation

Run `bash eval/test.sh` after `cargo fetch --locked` to exercise the CLI, MCP and benchmark runner on generated inputs with Python 3.14. These tests need no external datasets or models.

| Directory | Contents |
| --- | --- |
| [runner](runner) | Benchmark selection, native worker and scoring |
| [fixtures](fixtures) | Pinned manifests, goals and generated static cases |
| [tests](tests) | Harness checks, CLI and MCP tests, optional live checks |
| [baselines](baselines) | Aggregate snapshots for comparisons |
| [studies](studies) | Results, limitations and [scenario references](studies/scenarios.md) and [behavior controls](studies/behavior.md) |
| [corpus](corpus) | [Development corpus setup and license boundaries](corpus/README.md) |
| [research](research) | [Historical model probes](research/README.md), [design review](research/design-review.md), [behavior links](research/behavior-links.md) and [code-first study](research/code-first.md) |
| [behavior](behavior/README.md) | Optional retrieval and analysis experiments, including the [GLiNER extractor](gliner) |

Keep detailed results, downloaded inputs and manual reviews local. Score generated controls separately from development inputs and independently reviewed cases.

To test a prepared CPU model and the live MCP cache, run `cargo build --offline --locked` and `python3.14 eval/tests/mcp_cache_live.py`. The [model setup](../docs/local-ai.md) is separate from the generated tests.

## Independent review

Keep new source families separate from the [development corpus](../docs/corpus.md), generated fixtures and previously inspected repositories. Freeze a representative sample of rule, path and line combinations before looking at the predictions. Include unflagged candidates and sample both positive and negative cases at their natural frequency. A site is positive if the rule's mismatch is present at that line. Two reviewers should judge the frozen sources independently and record their evidence privately. Use one license boundary per run.

Store the following inputs locally under `data/reviews/`. No source text or human judgments belong in the committed benchmarks.

- A manifest JSON array with `cohort` set to `independent`, original `source_id`, `revision`, `license`, `indexed_paths` (an array of confirmed eligible paths) and `report` (a relative filename) on each entry. Run `scan --no-dismissals --format json` on clean frozen checkouts with the same binary. Verify the checkout, rights and indexed paths before scoring.
- Two JSON sheets, each with `cohort` set to `independent`, a distinct `reviewer` ID and a `sites` array. Include the same `source_id`, `revision` and `license` plus `path`, `rule`, one-based `line` and `label` on every site. Labels are `yes`, `no` or `unknown`.

```sh
python3.14 -B eval/runner/independent.py data/reviews/sources.json data/reviews/first.json data/reviews/second.json
```

The [scorer](runner/independent.py) matches a rule at any cited current-file site. It reports site-level precision and recall among jointly decided sites. Disputes, missing reports, unconfirmed paths and undecided labels stay unknown. Undefined ratios are null. Report the unknown count alongside denominators. The script cannot verify reviewer independence or sampling quality. No independent accuracy estimate is available yet.

## Evaluate real changes

For whole repositories, see the [contradiction runner and results](studies/repositories.md). Use `bash scripts/eval.sh repositories --fetch --require-covered` to run the production checks.

The [v0.1 signal benchmark](studies/signals-v01.md) adds source-reviewed regression checks. Run `bash scripts/eval.sh repositories --v01` to grade them offline.

**[Full results and failure analysis](studies/analysis.md)** · [Before](baselines/full-before.json) · [Earlier baseline](baselines/full-baseline.json)

From the project root, install stable Rust and a C/C++ compiler, run `cargo fetch --locked` and use Python 3.14 for the harness. The runner builds the [native evaluator](runner/native.rs) offline and keeps one process per worker. It calls the same checks as `codeparity scan`. No models, repository hooks, upstream builds or tests run. Source files are cached. Findings are recomputed on every run.

```sh
# On a fresh machine, download and verify the default sample with curl.
bash scripts/eval.sh --fetch --prepare-only --jobs 6

# Repeat offline after each change.
bash scripts/eval.sh --require-fixes --require-checks --compare eval/baselines/v0.1.1-default.json
bash scripts/eval.sh scenarios
bash scripts/eval.sh --suite fixes
bash scripts/eval.sh --suite icpc --suite codoc --limit 20

# Prepare and run more rows, then replay offline.
bash scripts/eval.sh --fetch --full --suite pybughive
bash scripts/eval.sh --full --suite pybughive

# All 3,984 development rows. The initial fetch can take longer than five minutes.
bash scripts/eval.sh --fetch --full --prepare-only
bash scripts/eval.sh --full --require-fixes --require-checks --compare eval/baselines/v0.1.1-full.json
bash scripts/eval.sh --full --review .local/eval/inspect.md
```

Use `--require-fixes` to fail when any selected reference mismatch escapes detection or persists after the fix. This is the regression gate for the six development cases. Keep exploratory alert counts advisory. The optional `--review` Markdown lists only exploratory findings that both cite an edited line and disappear after the change. It links to the original evidence and the later revision. Give it a fresh output path on each run.

Use `--jobs 1` for serial execution. Four workers are the default, with at most six concurrent transfers. Within each suite we order rows by SHA-256 of `suite/id` before applying the limit. A smaller run is a prefix of a larger one. Skipped rows keep their slots. Changing which rows are available cannot silently substitute easier cases.

## Rust migration checks

The migration used a fresh run of the previous engine on the same inputs. All 3,984 historical records matched after excluding elapsed time, including 125 skips and 147 errors. The six targeted fixes, eight paired checks and 300 generated repairs passed. Across five pinned projects, the 160 findings, 10,689 ordered review inputs and 36,430 comment records matched. Independent comment records were compared by location. These checks measure compatibility on development inputs. They do not estimate precision on new projects.

With cached inputs and four workers, the final Rust replay spent 17.64 seconds scanning, compared with 44.82 seconds for the previous engine on this Mac. This excludes model inference and initial downloads. The linked baselines below retain their original timings.

The [generated fixtures](fixtures/static-cases.jsonl) store the old reports for 545 synthetic repositories. Run `cargo test --offline --locked --lib scenarios::parity` to replay them. Keep generated controls separate from reviewed repositories and the development corpus.

## v0.1.1 development results

The [default replay](baselines/v0.1.1-default.json) and [full replay](baselines/v0.1.1-full.json) use the same input digests as the historical runs below. These counts describe cases. One case can contain several alerts. The runner evaluates raw rules before CLI dismissal filtering.

| Suite | Selected | Complete | Skipped | Incomplete | Compared | Flagged | Gone on edit |
|---|---:|---:|---:|---:|---:|---:|---:|
| Default | 1,230 | 1,109 | 100 | 21 | 671 | 210 | 23 |
| Full | 3,984 | 3,712 | 125 | 147 | 2,343 | 774 | 79 |

Both runs cleared 6/6 targeted fixes. Paired checks passed 7/7 on the default sample and 8/8 on the full sample. The separate generated stress suite cleared 300/300 repairs.

The full replay flagged 525 more cases than the December 16 baseline. CoDocBench accounted for 453 of the increase, DogBench 47 and PyBugHive 25. Missing parameter documentation appeared in 330 complete CoDocBench cases and missing exception documentation in 292, with overlap possible. Of the 49 flagged DogBench cases, 44 included a missing Markdown link. The runner inspects selected files, so missing targets can reflect incomplete repository context. The pre-patch replay also flagged 774 cases. These counts cannot establish how often a real user would consider the alerts useful.

## Historical development baseline, December 2026

The default is **300 rows per suite**, capped at its available size. With four workers and verified local inputs the [default replay](baselines/baseline-300.json) took **7.59 s** including 6.42 s scanning. The [full replay](baselines/baseline-full-v01.json) took **24.14 s** including 22.43 s scanning. These times exclude initial downloads.

| Suite | Selected | Complete | Skipped | Incomplete | Compared | Flagged | Gone on edit |
|---|---:|---:|---:|---:|---:|---:|---:|
| fixes | 6 | 6 | 0 | 0 | 6 | 6 | 6 |
| icpc | 300 | 283 | 11 | 6 | 146 | 22 | 6 |
| codoc | 300 | 287 | 0 | 13 | 153 | 33 | 4 |
| dogbench | 175 | 106 | 68 | 1 | 19 | 2 | — |
| defects4j | 300 | 287 | 13 | 0 | 213 | 1 | 0 |
| pybughive | 149 | 140 | 8 | 1 | 70 | 20 | 1 |
| **Default** | **1,230** | **1,109** | **100** | **21** | **607** | **84** | **17** |
| **Full** | **3,984** | **3,712** | **125** | **147** | **2,196** | **249** | **41** |

**Scored checks.** Both runs cleared all six targeted fixes. The new [paired development checks](fixtures/checks.json) passed 7/7 by default and 8/8 in the full replay. `--require-checks` fails on an empty selection of checks, a changed file hash, an incomplete scan or a wrong outcome. Both revisions must show the expected rule and exact comment and implementation sites. The four coordinated renames require matching links and silence at those sites. Three persistent mismatches require alerts on both sides. One repair requires an alert followed by a matching link. These checks were chosen during development. Two of them share the same pandas revision.

**What improved.** On identical default inputs, coverage of edited lines rose from 119 to 121 cases. Flagged cases rose from 82 to 84 and cases with an edited alert that disappeared stayed at 17. The new review leads include [a typed default in Datasets](https://github.com/huggingface/datasets/blob/ad41f328b1b6ac23edff43dfb4d952815332f800/src/datasets/dataset_dict.py#L390-L423) and [two pandas defaults beside forwarded keywords](https://github.com/pandas-dev/pandas/blob/f862b52e752e7f9003ca754179dec7503fccfffa/pandas/tseries/index.py#L2027-L2096). They are present on both revisions. Repeated snapshots can contain the same issue.

On the same full inputs, edited-line coverage went from 723 to 729 cases and disappearing alerts from 40 to 41 cases. In CoDocBench train-253, the [old decoder](https://github.com/tensorflow/models/blob/1635e56144ad4289faa7441f20c4b27a02e41dac/research/deep_speech/decoder.py#L33-L41) documented a blank index of 0 while its signature used 28. The [revision](https://github.com/tensorflow/models/blob/d90f5580d932b801ea3a9715d0dee00fc58ab55a/research/deep_speech/decoder.py#L30-L36) aligned the docs to 28. A second argument disappeared entirely. Only the corrected default earns the repair check.

**Generated stress test.** `bash scripts/eval.sh scenarios` runs 10 documentation formats × 6 Python signature shapes × 5 literal pairs. It improved from 100/300 to 300/300 in development. Each case needs a localized alert on the stale version, a positive link at the same sites after repair and no remaining alerts. This separate command exits nonzero on any miss and supports `--limit` and `--output`. The variants exercise the same rule repeatedly. Keep them separate from historical results and estimates of accuracy on unseen projects.

## Original sample baseline, 2026-12-16

The [saved summary](baselines/baseline.json) includes the sample digest, environment, code digest, timings, rule counts and six verdicts. On this machine the default run spent 1.04 s preparing inputs and 3.63 s scanning. A second run took 4.66 s total. One worker took 13.98 s with identical counts. The initial file downloads with six workers took about 94 s across two batches after the inventories were present. Network speed varies. Use `--limit 128 --compare eval/baselines/baseline.json` to replay this earlier sample.

| Suite | Selected | Complete | Skipped | Incomplete | Compared | Flagged | Touched |
|---|---:|---:|---:|---:|---:|---:|---:|
| fixes | 6 | 6 | 0 | 0 | 4 | 3 | 3 |
| icpc | 128 | 122 | 4 | 2 | 67 | 9 | 3 |
| codoc | 128 | 123 | 0 | 5 | 23 | 9 | 1 |
| dogbench | 128 | 80 | 47 | 1 | 9 | 2 | — |
| defects4j | 128 | 124 | 4 | 0 | 85 | 1 | 0 |
| pybughive | 128 | 121 | 7 | 0 | 18 | 5 | 1 |
| **Total** | **646** | **576** | **62** | **8** | **206** | **29** | **8** |

- **Complete** requires every selected file to be indexed without errors. Unsupported or unavailable sources are skipped. Parse, encoding and discovery problems leave the case incomplete.
- **Compared** counts complete cases with at least one rule comparison on either revision. **Flagged** counts cases with a finding in the first snapshot. A whole-file alert may concern another function.
- **Touched** counts pairs where a finding cites a replaced or deleted line in the old file, using Python's line-based SequenceMatcher. Pure insertions do not qualify. The JSON also counts individual findings whose fingerprints disappeared across revisions. A rename can change a fingerprint.
- **Compared on edit** (`compared_on_edit`) counts pairs with an old finding or positive link citing a replaced or deleted line. Some rules emit only findings, so it measures recorded evidence. **Gone on edit** (`gone_on_edit`) requires the same finding to cite an edit and disappear. DogBench has a single snapshot and cannot contribute to either measurement.
- **Cleared** applies only to [the six targeted fixes](fixtures/fixes.json). The rule must cite both the expected comment and implementation lines in the specified file. Neither that match nor its fingerprint may persist after the fix. The three Java cases cleared. The Python CLI, JavaScript arrow function and Rust module documentation cases were missed.

These are selected development checks. A code edit, a documentation update or a real bug alone does not establish a contradiction. A quiet scan may mean the relevant comparison never ran. Do not interpret the table as precision, recall or official upstream benchmark scores.

## Inputs and scope

[Source URLs and checksums](fixtures/sources.json) pin the inventories. Each pair uses a single complete file at its original relative path per revision. For multiple candidates the runner prefers production files over recognized tests, breaking ties in upstream order. This trades repository-wide context for a fast replay.

| Suite | Rows | Selection |
|---|---:|---|
| fixes | 6 | Parent and fix SHAs, exact expected locations and both file hashes. |
| [icpc](https://github.com/USI-INF-Software/ICPC2019-code-comment-inconsistencies) | 500 | Resolve the tagged commit through its patch. Compare a supported modified file at the first parent and commit. |
| [codoc](https://github.com/kunpai/codocbench) | 2,300 | Training rows only. Use both supplied SHAs and the original file path. Preserve the function and one-based source row. Leave the test partition untouched. |
| [dogbench](https://github.com/Promptless/dogbench) | 175 | Public development inputs only. Inspect a supported changed code file at head when available, alongside the first changed Markdown file at base, falling back to the base README for code changes. Skip tasks with neither supported input. This single snapshot uses path hints. Report patch and abstention groups separately. |
| [defects4j](https://github.com/rjust/defects4j) | 854 | Active bug IDs and source patch paths at the upstream buggy and fixed revisions. Skip SVN-only Chart rows. These are upstream snapshots, without Defects4J's additional checkout transformations. |
| [pybughive](https://github.com/pybughive/pybughive) | 149 | One modified Python file at the recorded parent and fix for each issue where available. |

## Results and reproducibility

Detailed reports go to `.local/eval/` by default. Use `--output .local/eval/run-name.json` to choose a fresh filename. Use `--summary .local/eval/reference.json` to save just the aggregate baseline. Compare either format with `--compare` using the same suites and limit. It rejects a changed input digest, including changed availability. The timings exclude interpreter startup and writing JSON. Compare wall times with the same job count.

`details[suite]` holds source IDs, URLs, file hashes, findings with evidence locations, status and errors. Keep source files and detailed results private. Put independent reviews in `data/reviews/`. The generated runner tests in [test_eval.py](tests/test_eval.py) run in the offline test pipeline and never enter the benchmark.

`data/eval/raw/` holds upstream archives and indexes. `data/eval/blobs/` holds content-addressed downloads. The local index records hashes on first download for dynamic sources. The six fixes have independent pinned hashes. Reruns verify cached bytes. Missing URLs and oversized transfers above 8 MiB are recorded as unavailable and retried on the next explicit fetch. The scanner also applies its [normal file exclusions and 4 MiB limit](../docs/scan.md). Keep the original project and dataset terms with each input, including [DogBench's dataset terms](https://github.com/Promptless/dogbench/blob/main/DATASET_LICENSE.md). Do not redistribute the cache.

The command exits nonzero on operational errors, a suite with no completed cases or an incomplete targeted fix. Use `--strict` to also fail on any skip or incomplete row. Findings and metric changes are reported for review. The default sample includes known gaps, so strict mode currently fails.
