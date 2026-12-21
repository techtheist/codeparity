# Repository contradiction results · 16 December 2026

**Production located all ten development targets.** Seven produced a direct disagreement and three produced a corroborated review lead. The original audit scored zero on these cases. The intermediate experiment had four direct hits, two leads and four misses. The ten targets and grading criteria are unchanged. A sixth repository, React, is reported separately below.

See the [v0.1 expansion and current results](signals-v01.md) for the additional source checks, false-alarm controls and `--v01` regression gate. The tables below preserve the original run.

## Reproduce

Use the [audit environment](../../docs/scan.md#run) and run these commands from the project root.

```sh
bash scripts/eval.sh repositories --fetch --require-covered
bash scripts/eval.sh repositories
bash scripts/eval.sh repositories --repo react --package --fetch
bash scripts/eval.sh repositories --repo pyflow --repo aghub --jobs 2
```

The first command fetches missing pinned GitHub archives with curl and runs the production detector. The React command fetches one additional archive. Once cached, omit `--fetch` for offline runs. The default cache is the system temporary directory under `codeparity-repositories`. Choose a persistent directory with `--cache` on each invocation if desired. The runner rejects in-project caches. It checks SHA-256 on every run, extracts regular files into fresh temporary directories, skips links and cleans up each tree. Re-fetching may be necessary if the OS clears the cache. If an upstream archive changes, verify its provenance before updating the pin. Original files retain upstream licenses. No repository code or hooks execute.

The [manifest](../fixtures/repositories.json) keeps full commits, archive hashes, source IDs, fact terms and accepted line locations. The [runner](../runner/repositories.py) calls the same engine as the CLI once per tree with its normal [file and parser limits](../../docs/scan.md#what-each-rule-compares). The checks live in the [default comparisons](../../src/scenarios/repository/defaults.rs) and [path resolution](../../src/scenarios/repository/references.rs) modules shared with CLI and MCP. They receive no benchmark labels. The legacy `--trial` option is accepted for compatibility and now runs the same production checks.

The local JSON under `.local/eval/` records input IDs, verdicts, matching fingerprints, findings, comparison counts, timings and versions. Keep it private because messages can include excerpts. Use `--output` for a new path. A normal run exits successfully when all scans complete. Use `--require-covered` to fail on any miss or `--require-all` to require direct hits for every selected case. The latter currently fails on the three review leads. Missing files, checksum failures and incomplete scans cannot earn a pass.

## What counts

I selected three historical agent instructions from [When Instruction Files Go Stale](https://arxiv.org/html/2611.09802v1) and seven implementation disagreements from [READU's accepted alerts](https://github.com/sola-st/readu/blob/db14b6ff99a2d80ec68700a7dbf7022131f21f27/data/analysis/READU_tp.md). I checked the cited claims and the competing evidence in each pinned tree. I excluded omissions, cosmetic changes, recommendations, external dependencies and isolated missing references. The seeded coding tasks from the instruction study are outside this evaluation. Nothing here describes current HEAD.

A **hit** requires a single disagreement finding with the expected terms and a citation in every evidence group. A **review** must meet the same evidence test but the detector expresses uncertainty. A **miss** includes silence or an unrelated finding. The grader is a deterministic approximation. Equivalent paraphrases and other valid citations can fail, and matching terms alone cannot check direction. I checked the matched locations manually. The scores measure recovery on this selected development set. Repository-wide precision and recall remain unknown.

| Snapshot | Files read | Comparisons | Other findings | Original | Experiment | Production |
|---|---:|---:|---:|---|---|---|
| pyflow | 2,015 | 2,269 | 8 | Miss | Review | Review |
| cog | 184 | 33 | 0 | Miss | Miss | Review |
| aghub | 687 | 35 | 0 | Miss | Review | Review |
| ollama | 49 | 10 | 0 | 4 misses | 4 hits | 4 hits |
| AutoGPT | 991 | 659 | 42 | 3 misses | 3 misses | 3 hits |

The production replay took 6.115 seconds with three workers, including local verification and extraction. A repeat took 6.096 seconds and reproduced every non-timing field. All 50 earlier findings survived unchanged. The 10 new findings each matched a different target. The [historical replay](analysis.md) took 24.79 seconds. Its six graded fixes still passed and the aggregate case, comparison and edit metrics were unchanged. The other 50 repository alerts are outside the target denominator. The model is disabled during these benchmarks.

## React follow-up

The first scan of the pinned React revision was incomplete. There were 903 parser errors, including JavaScript files using Flow syntax. The initial package-only scan missed the target. I then used the case to develop the import and export check. It is now development material.

The [guide](https://github.com/facebook/react/blob/870cccd656bc0188c04ef8b53e8f7f1b78d486d9/compiler/packages/babel-plugin-react-compiler/docs/passes/48-validateNoImpureValuesInRender.md#L4) points to `ValidateNoImpureValuesInRender.ts`. The [export](https://github.com/facebook/react/blob/870cccd656bc0188c04ef8b53e8f7f1b78d486d9/compiler/packages/babel-plugin-react-compiler/src/Validation/ValidateNoImpureFunctionsInRender.ts#L23) and [named import](https://github.com/facebook/react/blob/870cccd656bc0188c04ef8b53e8f7f1b78d486d9/compiler/packages/babel-plugin-react-compiler/src/Entrypoint/Pipeline.ts#L99) agree on `ValidateNoImpureFunctionsInRender.ts`. This is a likely rename. The scanner cannot establish that the two symbols have the same intended behavior.

- `--repo react --package` extracts only the compiler package's src and docs directories, excluding `__tests__` fixtures. The scan completed in 0.723 seconds on 57 Markdown and 136 TypeScript files. One target returned a review lead.
- `--repo react` scans the whole archive. It found the same evidence but still exited nonzero with 903 parser errors. The grader records incomplete. Neither React result is pooled with the original ten cases.

## Evidence and diagnosis

### Ollama · four direct hits

The old reader skipped Go. The production detector reads the [option table](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/README.md#L54-L69) and checks same-directory Go standard library [flag registrations](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/bench.go#L269-L284). It requires a unique registration, ignores test files and skips unsupported expressions.

| Option | Documentation | Registered default |
|---|---|---|
| `-epochs` | 1 | 6 |
| `-max-tokens` | 0, unlimited | 200 |
| `-format` | benchstat | markdown |
| `-p` | Short story request | A different, longer [named prompt constant](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/bench.go#L44) |

The [format explanation](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/README.md#L73-L75) already agrees with the code. The stale table and even the Go help text disagree with that default. The prompt case requires citations for the table, registration and constant. Six comparable matching rows stayed quiet. The timeout expression and blank image cell were outside the check. An initial false alarm treated a required model name as a literal default. The [validation branch](https://github.com/ollama/ollama/blob/d7fd72193fbf113ddf97411fc404be3962f33584/cmd/bench/bench.go#L302-L306) confirms that an empty value prevents the benchmark from running. The detector now uses the Go syntax tree, skips required markers and ignores commented-out declarations. Build constraints, custom flag parsers and alternate commands need further testing.

### PyFlow and AGHub · two review leads

- **PyFlow.** [AGENTS.md](https://github.com/ZJU-PL/pyflow/blob/0128cfd98dccabf86b82d37e0ca956e1ed8852ba/AGENTS.md#L28) directs pytest to `tests/ifds`. The [Makefile](https://github.com/ZJU-PL/pyflow/blob/0128cfd98dccabf86b82d37e0ca956e1ed8852ba/Makefile#L34-L35) runs `tests/analysis/ifds`, corroborated by [the checker guide](https://github.com/ZJU-PL/pyflow/blob/0128cfd98dccabf86b82d37e0ca956e1ed8852ba/src/pyflow/checker/README.md#L46-L52). The detector found the two invocations and verified that only the second destination resolves.
- **AGHub.** The [Claude instructions](https://github.com/AkaraChen/aghub/blob/2a846f29fb144c9e738f1c79a4a9f17c2f5d0c19/CLAUDE.md#L93-L100) and [agent instructions](https://github.com/AkaraChen/aghub/blob/2a846f29fb144c9e738f1c79a4a9f17c2f5d0c19/AGENTS.md#L99-L107) describe the same procedure but place agent modules under different crates. The [actual module declarations](https://github.com/AkaraChen/aghub/blob/2a846f29fb144c9e738f1c79a4a9f17c2f5d0c19/crates/agents/src/agents/mod.rs#L1-L12) live under `crates/agents`. Comparing only filenames was ambiguous because another step edits a registry file also named `mod.rs`. The detector checks heading, parent folder and filename.

The detector deliberately returns leads for these cases. Generated paths, aliases, skipped symlinks and different working directories can all invalidate a path-only conclusion. Check these conditions before recommending edits automatically.

### Cog and AutoGPT · one review lead and three direct hits

- **Cog.** [AGENTS.md](https://github.com/replicate/cog/blob/ee8ae12ccf7dc01ae7b9106ff2b85af454e261a2/AGENTS.md#L317) points to `python/cog/base_predictor.py`. The [package export](https://github.com/replicate/cog/blob/ee8ae12ccf7dc01ae7b9106ff2b85af454e261a2/python/cog/__init__.py#L33) and [class declaration](https://github.com/replicate/cog/blob/ee8ae12ccf7dc01ae7b9106ff2b85af454e261a2/python/cog/predictor.py#L142) place `BasePredictor` in `python/cog/predictor.py`. The detector normalizes the filename stem, follows a unique relative re-export, and verifies the declaration. The intended role still needs review.
- **AutoGPT.** The [scenario guide](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/load-tests/README.md#L159-L199) gives the [core API](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/load-tests/core-api-load-test.js#L10-L14) 10 seconds, [graph execution](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/load-tests/graph-execution-load-test.js#L20-L24) 2 minutes and [comprehensive platform](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/load-tests/scenarios/comprehensive-platform-load-test.js#L24-L28) 2 minutes. Each script defaults its main stage to 5 minutes without an environment override, plus 1 minute each for ramp-up and ramp-down. The [graph status log](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/autogpt_platform/backend/load-tests/graph-execution-load-test.js#L45) still reports 2 minutes. The new rule resolves each Markdown section to its specific script, extracts the active stage fallback, normalizes duration units and keeps examples with overrides separate. Comparing all numbers in the same file would mix up stage lengths, virtual users and explicit overrides.

### A useful finding outside the score

The shipped detector caught a [different AutoGPT contradiction](https://github.com/Significant-Gravitas/AutoGPT/blob/50689218edea4599db8ca638270eadea99924bf9/classic/forge/forge/components/image_gen/image_gen.py#L219-L233). The image-size parameter defaults to 512 in the Python signature and 256 in its docstring. It also spotted a [PyFlow parameter mismatch](https://github.com/ZJU-PL/pyflow/blob/0128cfd98dccabf86b82d37e0ca956e1ed8852ba/src/pyflow/analysis/alias/kcfa/_pythonstan/analysis/pointer/kcfa/analysis.py#L27-L32) between `config` and `analysis_config`. These were discovered after scanning. Adding them to the reference set would inflate recovery. The other alerts remain ungraded.

## Next evaluation

Freeze this development set. Collect independent positives and reviewed matching claims from new repositories before estimating generalization. Report per-repository results alongside per-case counts because seven targets come from two tables or sections. For a coding assistant, also measure whether verified guidance reduces wrong commands and improves task completion under the same model and budget.
