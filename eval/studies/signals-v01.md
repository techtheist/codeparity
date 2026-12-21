# v0.1 repository regressions · 17 December 2026

The [production checks](../../docs/scan.md#repository-checks) found **16 additional discrepancies at specific source locations** on the same five snapshots. Ten are direct disagreements and six need review. The [regression file](../fixtures/signals-v01.json) now covers 23 additional findings, four quiet controls and five agreements. All 32 passed. The original ten targets remain seven direct disagreements and three review leads.

## Run the regression checks

Use the [offline environment](../../docs/scan.md#run). Add `--fetch` on the first run of each repository command. The archives stay outside this checkout.

```sh
bash scripts/eval.sh repositories --v01
bash scripts/eval.sh repositories --v01 --repo react --package
bash scripts/eval.sh --full --require-fixes --require-checks --compare eval/baselines/baseline-full-v01.json
bash scripts/eval.sh scenarios
bash scripts/test.sh --full
```

The [goals](../fixtures/signals-v01.json) pin the source revision, scope and minimum outcome for each [original target](../fixtures/repositories.json). A direct hit must stay direct. An original review lead can become a direct hit. For the additional findings the runner requires the recorded kind, rule, subject, terms and all specified locations in a single finding. The implementation may live in another file. Agreement controls need an actual link at both sites and no alert by that rule at the claim. The flag description and value share a line, so two separate evidence roles are required. A quiet control requires a parsed comment attached to the specified target and no alert by the named rule on that claim line. Incomplete scans fail. `--repo` restricts the gate to a subset.

These goals are development regressions selected after reading the detector's output. The two additional default checks share underlying settings with original targets. Never add them to a count of independent defects. The four quiet controls were chosen after inspecting mistakes. Use a separate, independently labeled sample to estimate precision and recall.

## New evidence

| Pinned source | What the two sides say | Outcome |
|---|---|---|
| [Cog agent instructions](https://github.com/replicate/cog/blob/ee8ae12ccf7dc01ae7b9106ff2b85af454e261a2/AGENTS.md#L69), [contributor guide](https://github.com/replicate/cog/blob/ee8ae12ccf7dc01ae7b9106ff2b85af454e261a2/CONTRIBUTING.md#L144-L151) and [task definition](https://github.com/replicate/cog/blob/ee8ae12ccf7dc01ae7b9106ff2b85af454e261a2/mise.toml#L350-L365) | Both guides name tox for the same Python task. The contributor guide also promises Python 3.10 through 3.13. The task invokes Nox with 3.13 selected. The all-versions task has a separate name. | 3 direct |
| [Ollama value tests](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/fs/gguf/keyvalue_test.go#L29-L95) and [conversion comments](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/fs/gguf/keyvalue.go#L42-L84) | For unmatched types the signed integer, unsigned integer and float checks expect zero. The string check expects an empty string. All four failure messages say 42. The conversion comments support the guards. | 4 direct |
| [Ollama partial download test](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/server/internal/client/ollama/registry_test.go#L918-L952) | The cache lookup requires a missing-file error but the failure text says nil. The test checks five written bytes and two cached bytes while the messages say three and five respectively. | 3 direct |
| [Ollama build example](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/README.md#L16-L19) | The build writes `ollama-bench`. The next line launches `./bench`, which could refer to a different executable. | 1 lead |
| AutoGPT [crawl](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/blocks/firecrawl/crawl.py#L52-L114), [scrape](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/blocks/firecrawl/scrape.py#L52-L109) and [company lookup](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/blocks/hubspot/company.py#L25-L75) | Both Firecrawl blocks declare `json_data` and yield `json`. The company lookup yields `search_company` while the schema lists `company` and `status`. The [standard execution path](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/data/block.py#L514-L530) checks emitted names through [field lookup](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/data/block.py#L178-L200). Confirm the affected branches and runtime schema before changing callers. | 3 leads |
| [AutoGPT conditional output](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/blocks/branching.py#L32-L110) | The false branch promises the first input if its override is absent. The selection expression uses the second input. The embedded test supplies both overrides, so it cannot settle the fallback. | 1 lead |
| [AutoGPT image command](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/components/image_gen/image_gen.py#L66-L86) | The schema marks size optional and the docstring specifies 256. The method requires size. The [command wrapper](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/command/command.py#L63-L71) forwards arguments. Confirm whether a caller inserts a default. | 1 lead |

These are development checks selected after inspecting source. Several cover repeated messages, documentation for the same task or sibling implementations. Count them as evidence locations. The test diagnostics describe what a failure would print. We did not run any upstream tests, builds or services.

## Replay against the preceding build

| Scope | Comparisons before → after | Findings before → after | New direct | New leads |
|---|---:|---:|---:|---:|
| pyflow | 2,270 → 2,270 | 9 → 9 | 0 | 0 |
| Cog | 33 → 36 | 1 → 4 | 3 | 0 |
| aghub | 35 → 35 | 1 → 1 | 0 | 0 |
| Ollama | 11 → 32 | 5 → 13 | 7 | 1 |
| AutoGPT | 707 → 1,443 | 50 → 55 | 0 | 5 |
| **Five full repositories** | **3,056 → 3,816** | **66 → 82** | **10** | **6** |
| React compiler package, separate | 13 → 13 | 2 → 2 | 0 | 0 |

Each original finding was retained. The offline CLI reproduced the complete finding lists on all six scopes. Of the 760 additional comparisons, 730 were checks of individual output names. No new ranking or precision result follows from that volume. Inference was off. The five full repositories retained 10,525 eligible pairs. The separate React package retained 767.

[Generated cases](../fixtures/static-cases.jsonl) cover repairs and ambiguity. The five pinned agreements check a matched integer, an unmatched boolean, the true branch fallback, a declared company output and an optional argument with a Python default. The [earlier replay](#original-expansion--16-december-2026) follows for comparison.

## Original expansion · 16 December 2026

The first expansion found **7 additional source-backed discrepancies** across the five pinned projects. Five are stale Python parameter descriptions. Two are additional places where previously known defaults disagree. One previous false alarm disappeared. The original ten targets remain at **7 direct disagreements and 3 review leads**.

| Repository | Eligible pairs before → now | Comparisons before → now | Findings before → now | Original targets | Added checks passed |
|---|---:|---:|---:|---|---|
| pyflow | 4,342 → 6,224 | 2,269 → 2,270 | 9 → 9 | 1 lead | — |
| cog | 388 → 666 | 33 → 33 | 1 → 1 | 1 lead | — |
| aghub | 611 → 1,007 | 35 → 35 | 1 → 1 | 1 lead | — |
| Ollama | 62 → 99 | 10 → 11 | 4 → 5 | 4 direct | 1 direct |
| AutoGPT | 1,424 → 2,529 | 659 → 707 | 45 → 50 | 3 direct | 1 direct, 5 leads, 4 quiet |
| **Five full repositories** | **6,827 → 10,525** | **3,006 → 3,056** | **60 → 66** | **7 direct, 3 leads** | **11/11** |
| React compiler package, separate | 612 → 767 | 13 → 13 | 2 → 2 | 1 lead | — |

The cached five-repository replay took 7.18 seconds with three workers. React took 0.88 seconds. The React run covers the compiler package's `src` and `docs` excluding test fixtures. The [full React tree has known parse failures](repositories.md#react-follow-up). The release binary's offline quick review reproduced all 50 AutoGPT fingerprints and 2,529 eligible pairs.

Eligible pairs are deduplicated, bounded snippets that qualify for optional model review. This count grew by 54.2% across the five repositories. Inference was disabled. The 66 static findings include 49 outside the original and additional positive checks. Those 49 have no verdict here. Candidate count, alert volume and timing are diagnostics. The runner gates evidence and outcomes.

## What changed in the pinned sources' audit

| Location | Verified mismatch | Suggested repair |
|---|---|---|
| [Ollama bench flag](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/bench.go#L280-L299) | The help names `benchstat` as the default. The registered value is `markdown` and validation accepts it. | Derive help from the registered default and include all three accepted formats. |
| [AutoGPT load test](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/load-tests/graph-execution-load-test.js#L22-L45) | With `DURATION` unset, setup reports `2m` while the main stage takes `5m`. | Share the resolved duration between stage and log. Keep the ramp times separate. |
| [AutoGPT rewind](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/components/action_history/model.py#L92-L97) | `number_of_cycles` is documented. The signature takes `number_of_episodes`. | Describe the accepted keyword and confirm what one step rewinds. |
| [AutoGPT schema validation](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/models/json_schema.py#L89-L98) | An argument named `schema` is documented. The instance method takes only `object` from the caller. | Describe the schema as the receiver. |
| [AutoGPT command listing](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/original_autogpt/autogpt/agents/prompt_strategies/one_shot.py#L237-L244) | The description mentions `agent`. Callers supply `commands`. | Document the list that the function formats. |
| [AutoGPT OS information](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/original_autogpt/autogpt/agents/prompt_strategies/one_shot.py#L220-L227) | The docs list `config` for a method taking only `self`. | Remove the obsolete caller argument. |
| [AutoGPT browser component](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/components/web/selenium.py#L256-L264) | The docs list `config`. The only explicit input is `url`. | Keep the URL description and remove the extra argument. |

The five parameter cases remain review leads because signature matching alone cannot establish intent. No upstream checkout was changed.

### False alarms and future work

- Three parameter labels in [nested callback documentation](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/models/config.py#L166-L220) belong to callbacks. One fired before expansion and two fired during development. The parser now respects the outer section's indentation.
- [A calendar reminder](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/backend/blocks/google/calendar.py#L339) stores 24 hours as 1,440 minutes. The scanner abstains when an identifier names a duration or prose describes conversion ambiguously.
- On the historical replay, a warning sentinel was replaced inside a function with exactly the documented parser. A guarded reassignment now triggers abstention. Cosmetic trailing ellipses are skipped too.
- The historical replay took 24.52 seconds. **6/6 targeted fixes cleared**. Of 3,984 rows, 3,712 completed, 125 were skipped and 147 were incomplete. CoDoC gained nine compared rows and six flagged rows versus [the previous baseline](../baselines/full-baseline.json), with no increase in alerts cleared on edited lines. Repeated snapshots can contain the same stale description. These rows stay exploratory.
- [Generated scenarios](../fixtures/static-cases.jsonl) cover invented flags, unsupported CLI choices, stale example keywords, optional JavaScript defaults, changed units, moved test paths and reversed boundary conditions. Repairs and ambiguity controls are tested separately from upstream evidence.

Next measure which of the top ranked pairs are useful at a fixed review budget on unseen projects. The current results establish broader candidate coverage and preservation of known findings. They leave ranking quality and generalization open.

Environment used for this run was Python 3.14.6, tree-sitter 0.27.0 and tree-sitter-language-pack 2.2.0. The runner's source digest was `312b0a6ca5d6c5dcc429c79149753777458059e269868a0b23a9e2270aa35195`. Reports with source excerpts remain local under `.local/eval/`.
