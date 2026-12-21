# Full audit evaluation · 16 December 2026

**Run the full development set on each rule change.** With the local cache prepared, four workers replayed 3,984 rows in 23.43 seconds. A repeat took 23.35 seconds and reproduced every case result apart from timings. Preparing the remaining source files took 443.65 seconds on the successful fetch after an interrupted transfer. Allow more time for first-time setup.

```sh
bash scripts/eval.sh --full --require-fixes --compare eval/baselines/full-baseline.json
```

The [old detector](../baselines/full-before.json) and [updated detector](../baselines/full-baseline.json) used the same runner, input digest and four workers. The old detector took 23.59 seconds. Results below measure static rules on selected files. Neither run used an LLM. The evaluation includes all development rows and excludes CoDocBench's test partition and DogBench's private tasks.

## What changed

| Measure | Before | After |
|---|---:|---:|
| Cases completing every required scan | 3,712 | 3,712 |
| Cases with at least one comparison on either side | 1,320 | 2,185 |
| Pairs with comparison evidence on an edited old line | 261 | 719 |
| Cases with any initial alert | 211 | 238 |
| Initial findings across those cases | 5,273 | 469 |
| Cases where the same alert cited an edit and disappeared | 27 | 40 |
| Targeted development fixes detected and cleared | 3/6 | 6/6 |

A larger number of files received checks while a smaller number of repetitive alerts reached reviewers. The six reference cases guided development and are now regression tests. Counts on unreviewed cases do not establish detection accuracy.

| Suite | Selected | Complete | Any comparison, before → after | Compared on edit, before → after | Alert on edit and gone, after |
|---|---:|---:|---:|---:|---:|
| Targeted fixes | 6 | 6 | 4 → 6 | 3 → 6 | 6 |
| ICPC | 500 | 476 | 239 → 239 | 28 → 28 | 7 |
| CoDocBench | 2,300 | 2,164 | 438 → 1,242 | 185 → 638 | 26 |
| DogBench | 175 | 106 | 11 → 19 | Single snapshot | — |
| Defects4J | 854 | 820 | 609 → 609 | 44 → 44 | 0 |
| PyBugHive | 149 | 140 | 19 → 70 | 1 → 3 | 1 |

## What went wrong

**One parser mistake dominated the report.** CCXT accounted for 5,042 of the 5,273 old alerts. In 5,034 of those cases the cited line had a bracketed field or nested property form. The previous Sphinx pattern could backtrack and read a type as an argument. The new parser requires the terminating colon, handles simple optional names and skips compound properties. CCXT produced 14 alerts afterward. Repeated snapshots of related files make these counts highly correlated.

**Attachment did not guarantee a comparison.** A variable can hold an arrow function. Python CLI registration can happen outside a function. Rust inner module docs can link directly to a local re-export. These now have separate checks with tests for ambiguous signatures, nonlocal destinations and public globs. The Rust check requires a related export and still reports a review lead. Both revisions of Open-R1 also passed a repository-context check covering all seven supported files. The old revision produced one CLI default finding and the repaired revision produced none.

**Common docstring layouts were missing.** Of 2,300 CoDocBench training rows, 734 old docstrings contained an Args heading or an underlined Parameters heading. The new rules recognize Google and NumPy parameter sections and compare explicit numeric and boolean defaults with literal signature values. They abstain on dynamic defaults, property getter argument lists, historical descriptions and ambiguous syntax. Reviewing candidate changes exposed false matches on a return-section heading and wrapped prose. Both have regression tests.

**File-level hits can be unrelated to the task.** For a separate CoDocBench check, 2,159 complete rows had an in-bounds old code range and a matching function name in a def statement within its first four lines. Of 177 flagged files, 28 had an alert whose first evidence line fell inside that function range. Of 26 cases with an edited and disappearing alert, 17 had such an alert inside the range. This location test is approximate. It does not certify the interpretation of a change.

## What a reviewer gets

Use `--review .local/eval/changes.md` on a full run with a fresh filename. The filtered list has 42 findings across 34 exploratory cases, excluding the six targeted fixes. It includes original evidence and links to later revisions. Check the meaning of the change before adding a label.

- [Rich, train-1769](https://github.com/Textualize/rich/commit/e7ff0dac77d404907eed7c2a3c772739a52b52ae) documented a 0.05-second update period while two signatures specified 0.025. The later revision set both documentation and code to 0.1. The comparison establishes a prior mismatch but cannot determine the intended value.
- [RStudio, ICPC 379](https://github.com/rstudio/rstudio/commit/a660ce37d615fcd516d0b29d9a187bb4a22ae008) updated a parameter tag to match the constructor's existing argument. This is a useful documentation repair.
- [Chainer, train-233](https://github.com/chainer/chainer/commit/667636cdb36ea4b63678383632255389aa72888e) removed both a parameter and its misspelled documentation. Disappearance alone cannot distinguish removal from correction.

## Remaining gaps and priorities

1. **Measure real precision and misses.** Independently review alerts sampled at their natural frequency, and sample complete unflagged changes as well. Group repeated files and revisions by repository. Keep these development cases out of that holdout. Do not train on the review queue or score it as ground truth.
2. **Recover relevant context.** Defects4J provided 820 completed cases yet only 44 had comparisons on an edited line. A behavioral bug may require a test assertion and a specific execution path. Prioritize the changed symbol, callers, related tests and linked documentation before spending model time. DogBench likewise needs broader documentation context. Of 52 abstention tasks, only 26 completed, so zero alerts in that subset is weak evidence.
3. **Expose input loss.** There were 125 skips, including 51 unsupported DogBench inputs, 26 SVN cases, 36 unavailable sources or commits and 12 cases lacking an eligible modified file. Another 147 were incomplete. Of these, 88 involved syntax or indentation errors, 55 had discovery exclusions and four had decoding errors. Keep original bytes and distinguish language-version problems from malformed snapshots before attempting repairs.
4. **Use selective verification for semantic claims.** The current rules found 449 parameter-name issues, 18 parameter-default issues, one CLI default and one Rustdoc link. General prose, reachability and delegated behavior remain mostly outside this baseline. Route those to review with cited evidence and an explicit unknown outcome. Keep `--require-fixes` as the narrow deterministic gate.
