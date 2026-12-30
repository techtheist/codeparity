# Scans, reports and MCP

Use an [installed command or a trusted source build](../README.md#installation). The Rust executable includes the [Tree-sitter grammars](../src/scenarios/discovery.rs) for Rust, Python, Go, Java, JavaScript and TypeScript. Static scans, reviews and MCP requests share the same checks. They need no Python interpreter or grammar downloads. Review reads target files without executing their code, hooks or tests. Treat all report text as untrusted input.

## One-shot use

Use `scan` for static analysis of a working tree or Git change. Use [local AI review](local-ai.md) to check selected evidence pairs as well. Both commands share the source index, report formats and working-tree history.

```sh
codeparity scan ../project
codeparity scan ../project --format text > ../scan.txt
```

Static scans always run offline. By default eligible ignored and untracked files can enter the cache and model queue. Use [tracked working files](scan.md#tracked-working-files) for a narrower scope. The MCP launcher accepts the same `--tracked-only` flag. Use `--refresh` to rebuild the index. Write output outside the target to avoid indexing previous Markdown reports.

## Pull requests and commits

Both commands support the same Git selectors. Run from a trusted repository root with local Git history. Pass a PR's actual tip and target refs or commit SHAs. For a CI merge checkout, use the source branch SHA as `--head`. Make sure both histories are available through the common ancestor.

```sh
codeparity scan . --base origin/main
codeparity scan . --base origin/main --head HEAD --format sarif
codeparity review . --base origin/main --head feature --limit 40 --format markdown
codeparity scan . --commit HEAD --format text
codeparity scan . --commit HEAD~2 --commit HEAD~1,HEAD --format json
```

`--base` uses the merge base of the supplied refs, with `HEAD` as the default tip. `--commit` compares a commit with its first parent, or the empty tree for a root commit. Multiple commits get separate reports in the requested order. Each AI-assisted review has its own budget. JSON returns an array for multiple reports. SARIF uses separate runs. Each report records resolved revisions, paths and indexed counts in `scope`.

The [Git reader](../src/revisions.rs) uses NUL-delimited path records and raw Git blobs. It creates a private temporary snapshot without switching branches or reading dirty working files. It skips symlinks and submodules. It requires UTF-8 paths and limits each snapshot to 150,000 regular files and 512 MiB of materialized contents. Oversize files retain the scanner's existing 4 MiB exclusion. No patch headers, diff prefixes or hunk fragments enter the language parser.

The analyzer checks the full tip to retain unchanged counterpart evidence, then reports findings with at least one site in a changed file. It also filters model pairs before ranking. Changed claim or implementation lines get a bonus. For renames the comparison uses the prior filename. Trimmed lines reduce noise from indentation shifts. Changes over 50,000 combined lines can lose the line bonus. File scope remains intact. For [removed symbols](static-scenarios.md), the primary location is the surviving guide. The historical declaration records its base revision and original path, including deleted files. A possible rename can include a proposed edit to the guide. Empty diffs return no findings or eligible pairs.

**Scope is file-based.** A pre-existing issue in a reformatted file can still appear. An alert is not proof the PR introduced it. Coverage and parse errors describe the whole snapshot. Use `scope.indexed_changes` to see how many changed paths reached the scanner. This operation runs locally and never posts review comments.


## Static filters and evidence

```sh
codeparity scan ../base --no-dismissals --format json > base.json
codeparity scan ../head --baseline base.json --new-only --format sarif > delta.sarif
codeparity scan . --changed src/app.py --changed README.md --format json
codeparity scan . --comment-map --links --format json > ../evidence.json
```

- `--baseline` accepts a complete, unfiltered working-tree report from `scan` or `review` (`review/1`). Choose the same project and CodeParity version. It labels static findings as `new` or `existing` in JSON and sets the corresponding SARIF baseline state. Model assessments are excluded.
- `scan`, `review` and MCP honor [dismissed path references](scan.md#dismiss-an-illustrative-path). Use `scan --no-dismissals` for an unfiltered baseline.
- `--new-only` requires a baseline and hides known fingerprints. A value can change without changing the fingerprint. Use the Git selectors or `--changed` when reviewing edits to existing issues.
- `--changed` selects findings citing an exact repository-relative path. Repeat it for additional paths. In a Git scan, these filters narrow the findings already selected by revision. Coverage and ranked evidence still describe the original scan scope. Filtered reports and Git scans cannot replace the previous complete working-tree baseline.
- `--comment-map` includes the source text and attachment ranges of indexed comments. `--links` includes individual positive links. Either requires `--format json` and rebuilds the index to collect detailed evidence. These fields cover the entire indexed snapshot, even when findings are filtered. Keep the resulting files private.

## Quick stdout

Both `scan` and `review` print a compact summary with simple headings and aligned text columns in terminals, pipes and redirected files. The summary aims for about 1,000 tokens and retains the explanation and source locations for each of the top ten findings. Model leads share one verification reminder at the end of the findings shown. For the top ten, CodeParity prioritizes direct disagreements, then review leads, then model leads. New findings take priority within each category. It displays the selected items together by file. A direct disagreement compares explicit declarations. Review and model leads need judgment. Incomplete scans report errors and exit nonzero. Zero findings can also mean no supported comparison ran.

| Goal | Command |
|---|---|
| Read the summary | `codeparity scan .` |
| Read every finding | `codeparity scan . --full` |
| Save a checklist and print a summary | `codeparity scan . --output ../report.md` |
| Include local model analysis | `codeparity review . --full` |
| Use JSON in a script | `codeparity scan . --format json` |
| Print findings by file and scenario | `codeparity scan . --format text` |

**Reviewing the checklist.** Search by rule name or snapshot and item ID. Each entry includes a checkbox, explanation and source locations. Static scenarios keep their own next steps. If the checklist includes model leads, one reminder covers all of them. Check the evidence under the same version, input and deployment conditions, record your conclusion and mark the item complete. For a later scan use a new filename. Static fingerprints help match recurring findings, though values can change within a fingerprint. The original source and model text are untrusted evidence.

`--full` only changes how much detail is displayed. `--all` changes the model inspection budget. `--output` (or `-o`) writes the entire checklist to a new file, including when combined with `--full`. It leaves stdout short and refuses to overwrite a previous review. Keep exports private and outside the scanned tree. Only interactive Markdown and text reviews show progress automatically. To opt in for other formats, use `--progress plain` or `--progress json`.

For automation, `codeparity scan . --commit HEAD --format json` writes one `review/1` report to stdout with `analysis.status` set to `skipped`.

### Reading coverage

The inventory counts named functions and methods in successfully parsed Python, Rust, Java, Go, JavaScript and TypeScript files. It separates recognized test cases and support code such as fixtures, scripts, examples and nested helpers. Published Python commands can bring a script into product scope. Each bar shows a matched count over its eligible population. An empty denominator reads `n/a`. The scanner never runs the target project's tests.

| Measure | What counts |
|---|---|
| Documentation | Attached documentation or a Markdown reference by name in backticks or a call |
| Matched tests | An active test calling a function linked by name, owner or import. Python test files require a unique, unshadowed import. Rust method calls cannot link to free functions |
| Assertion hints | A direct test call inside a recognized check or a simple check of its result |
| Indirect assertions | Product functions whose calls or results reach a check through a Python helper, divided by all product functions |
| Docs + tests and Docs + assertions | Functions with documentation and the corresponding test evidence |
| Code comments | Functions with attached ordinary comments, counted separately from documentation |
| Public API docs and usage examples | Apparently public functions with linked documentation or a recognized call example, respectively |
| Behavior descriptions | Functions with explicit exits such as returns or raises and a behavioral cue in linked prose, among functions with those exits |
| Claims compared | Distinct compared claim lines, including CLI and API examples, divided by the union of those sites and eligible local comment pairs. Multiple checks on one line count once. The denominator includes eligible claim sites across the snapshot before Git filtering and model input deduplication |
| Evidence resolution | Product functions outside the unresolved name group |
| Negative test hints | Functions with an explicit raise or throw linked to a recognized failure check, among functions with those statements |
| Boundary test hints | Simple numeric comparisons on the first parameter with a matching asserted input at the threshold |

When comparing revisions, check which functions entered or left the inventory. Moving code into experiments or evaluation changes the denominator. In Rust, returning an error value or propagating one with `?` does not count as a raise or throw. A Rust-only inventory can therefore show `n/a` for negative test hints even when tests exercise error paths.

**Evidence combinations** partition the product functions into both links, documentation only, test links only, neither found and unresolved names. An ambiguous name without either link falls into the last group. A matched call may be setup code. An unlinked function may be exercised indirectly. The full report lists source locations, possible indirect links, coverage checks, unresolved comments and maintenance leads such as skipped tests and broken local Markdown links. These leads stay separate from disagreement counts. Recorded agreements also exclude links that only locate a declaration or line.

### How to read Python test links

A direct link needs a unique declaration. The scanner follows absolute and package-relative imports, renamed modules and members, and up to four explicit re-export steps. It can resolve a method on an imported class, on a constructor call or on a local assigned once from that constructor. A duplicate module, shadowed alias or reassigned receiver can leave the call unresolved. In Markdown, qualify ambiguous names with the module and class, for example `health.Inventory.resolve`. A bare method name may have many owners.

Consider a test that calls `check_total(total(order))`. If the helper asserts its parameter, the function that computes the total gets a direct test link and an indirect assertion. If the helper calls and checks the function internally, both observations are indirect. An unrelated assertion inside the helper can explain why a test has no visible assertion without implying it checked the product result.

The scanner follows up to three helper calls and visits at most 64 bodies per active test. It recognizes functions and methods in test files, local helpers and imports from test directories or modules named helpers or testutils. It skips decorated helpers and stops on cycles. Dynamic dispatch, fixture injection and arbitrary data flow may remain unresolved. These are static hints about possible calls.

In JSON, `health.delegated_assertions` records test-to-helper paths. Each function's `indirect_tests` and `indirect_assertions` retain the call, ordered helper sites and any check site. The older `indirect` list points to possible callers in directly tested product code. Helper evidence cannot increase direct assertion, boundary or negative-test counts. A function may have both direct and indirect evidence. The full checklist shows a representative path for each category.

### Tracking progress

Run `codeparity scan .` again after editing the checkout. CLI `scan` and `review` share one local baseline per canonical directory. The first complete run establishes it. Subsequent runs show count changes, percentage-point changes and movement between evidence groups. The progress section omits unchanged coverage rows. The full checklist identifies the functions that moved and flags changes worth inspecting, including lost test links. Opposite moves can leave totals unchanged. New or renamed functions affect totals. Only unique pairs of path and qualified name can show movement.

Static findings match by fingerprint. A finding that disappears may have lost its evidence. Verify the fix before closing it. Model leads depend on inference settings and stay outside the comparison. For automation, `--format json` exposes `health.metrics`, `health.product_links`, `health.functions` and `progress` with the previous values, transitions and fingerprint changes.

The history file in the local cache stores counts, fingerprints and hashes of symbol identities and evidence. Clearing that history starts a new baseline. A successful working-tree report replaces the previous baseline even on a syntax cache hit. Incomplete scans, failed exports, MCP requests and Git revision reports leave it intact. For revisions, the function inventory covers the snapshot and findings follow the selected changes.

## Findings by file

`scan` and `review` group results locally without model calls. Each file appears once per snapshot. Within a file, each distinct combination of confidence level and rule gets one heading. A cross-file issue appears under the first static evidence path or the model's claim path. Citations in the same file use line numbers. Other citations include the path.

```text
guide.md
  Review · guide-script-path
    f1  L10,11 (example) ↔ scripts/run.py:1 (possible script) — Check the working directory.
    f2  L25 (example) ↔ scripts/build.py:1 (possible script) — Check the script path.
  Model lead
    a3  L36 (claim) ↔ src/limits.py:8 (code) — For count=0, expected rejection, got acceptance.
```

The default Markdown summary selects up to ten items before grouping. Use `--full` for every checklist item, `--format text` for a compact list or `--format html` for collapsible file sections. Static disagreements, review leads and model suggestions stay separate. Sharing a file or rule does not establish that two findings have the same cause.

JSON and MCP return a `file_groups` index over the original `findings` and `analysis.assessments`. SARIF includes the index under each run's `properties` and keeps all static results. The example above has this index.

```json
[{"path":"guide.md","scenarios":[
  {"kind":"review","rule":"guide-script-path","ids":["f1","f2"]},
  {"kind":"model_lead","rule":"model-lead","ids":["a3"]}
]}]
```

IDs are one-based positions within a snapshot. For example, `a3` is the third assessment even if the first two were agreements or unknowns. Markdown prefixes IDs with the snapshot number. Use static fingerprints for comparisons across runs. Scripts using the former model grouping pass should drop `--merge-limit` or MCP's `merge_limit` and read `file_groups` in place of `final_review`.

## Harness configuration

Start one stdio process for a trusted workspace. Replace the two absolute paths. Set [local AI options](local-ai.md) on the launcher. Use `--quick` to disable model calls.

```json
{
  "mcpServers": {
    "codeparity": {
      "command": "/absolute/path/to/codeparity",
      "args": ["mcp", "--root", "/absolute/path/to/workspace", "--offline", "--limit", "4"]
    }
  }
}
```

By default, each MCP `review_repository` call advances through uncached evidence, even if the workspace has no changes. Check `analysis.newly_reviewed`, `skipped_cached`, `covered` and `remaining` for the current model. Once exhausted, subsequent calls return zero new assessments. `{"resume":false}` replays the top page. `{"refresh":true}` recomputes it. The MCP launcher still accepts `mcp --quick` to disable inference for all clients. Requests can set `{"quick":true}` to skip inference for one call. Cached answers survive server restarts. Editing a file invalidates all pairs that cite it. Pairs citing only unchanged files remain reusable.

The launcher may fix a PR scope using `codeparity mcp --root /path/to/repo --base origin/main --head HEAD` or specify one `--commit`. The server resolves those refs at review time. A caller cannot switch the root, revisions or backend. With a finite launcher deadline, MCP callers may shorten it and cannot disable it. Start with `--all` for unlimited review, or use a bounded launcher for predictable response sizes.

The server starts without loading a parser or a model. It accepts newline-delimited JSON-RPC on stdin, handles calls sequentially and exits at EOF. Use [MCP initialization](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) and [tool discovery](https://modelcontextprotocol.io/specification/2025-11-25/server/tools). The launcher fixes the root, executable, device, download policy and maximum budget. A caller may lower the budget or request a refresh. A quick-only server always skips inference.

| Tool | Arguments | Output |
| --- | --- | --- |
| `model_status` | Empty object | Selected endpoint and model, or managed device, memory and paths. Does not load weights. |
| `review_repository` | Optional `quick`, `limit`, `budget_seconds`, `resume`, `refresh`, `locale` | Returns the report and file groups for the requested page in structured content and text. |

For [progress notifications](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/progress), include a progress token in the request.

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"review_repository","arguments":{"limit":2,"locale":"en"},"_meta":{"progressToken":"review-2"}}}
```

Reports go to stdout. Automatic progress appears only for interactive text or Markdown reviews when stdout and stderr are both terminals. Setting the `CI` environment variable suppresses it even if the value is empty. Use `--progress plain` for a line per update on stderr, `--progress json` for one JSON event per line or `--progress off` to silence progress. MCP progress with a token works even with stderr progress off. Percentages describe stages and completed items. They do not estimate time remaining. CodeParity does not implement mid-call MCP cancellation.

## Local cache and hashes

Run `codeparity doctor` to see the resolved cache and model directories. In a JSON scan or review, read `cache.directory` and `cache.models`. Set `CODEPARITY_HOME` to an absolute private directory outside the repository to use its `cache/` and `models/` subdirectories.

| Platform | Cache | Model weights |
|---|---|---|
| macOS | `~/Library/Caches/codeparity` | `~/Library/Application Support/codeparity/models` |
| Linux | `$XDG_CACHE_HOME/codeparity` or `~/.cache/codeparity` | `$XDG_DATA_HOME/codeparity/models` or `~/.local/share/codeparity/models` |

The following paths are relative to the cache directory.

| Path | Contents |
|---|---|
| `reports/<root-hash>.json` | Latest reusable static index, findings, coverage, ranked evidence pairs and source excerpts. `file_hashes` maps each file cited by a candidate pair to the SHA-256 of its complete indexed text. The index key appears as `cache.snapshot` in the report. |
| `assessments/<pair-hash>.json` | One validated answer with label, cited line, short reason, model and device. Chat model leads also include the proposed counterexample. A separate `.retry` marker defers a rejected answer until unseen pairs have had a turn. |
| `history/<root-hash>.json` | Previous complete working-tree baseline with counts, static fingerprints and hashes of function identities, code, documentation and test evidence. |
| `*.lock` | Coordination for cache maintenance, installation, inference or publishing a project baseline. |

The default root hash is the SHA-256 of the canonical workspace path. Tracked working files use a separate index and history key. Git index filenames append the SHA-256 of the revision scope. Each assessment filename hashes the exact evidence pair and both file hashes together with the workspace and inference settings. Changing either cited file invalidates its affected pairs, including edits outside the snippet. Unrelated answers remain reusable. A classifier revision or a change to the embedded review prompt starts a fresh set of assessments. Old entries may remain on disk. Progress is calculated from matching answers each run.

Keep the cache private. It contains source text and paths even though filenames are hashed. Exclude it from CI artifacts. With CodeParity stopped, clearing `assessments/` resets model progress and clearing `history/` resets the comparison baseline. Model weights are stored separately. Removing them requires importing or downloading them again.

### Automatic cleanup

At command startup, CodeParity removes recognized generated files last modified more than **60 days** ago. Set `CODEPARITY_CACHE_RETENTION_DAYS` to a nonnegative number of days. The global `--cache-retention-days` flag overrides it for one launch. Zero disables age-based cleanup. Run `codeparity doctor` to see the effective `cache_retention_days` value.

```sh
export CODEPARITY_CACHE_RETENTION_DAYS=90
codeparity scan . --cache-retention-days 30
codeparity review . --cache-retention-days 0
```

Expiry covers saved reports, history baselines, assessments, retry markers, legacy merge results, unused project locks, legacy worker sources and old managed grammar archives. Reading an answer does not renew its modification time. Expired assessments become eligible for review again. Expired baselines make the next complete scan a first scan. The model weights, installed libraries, Python environments, user reports and unrelated files are preserved. Cleanup skips symlinks and is best effort. An active scan or review can defer it to the next launch. An idle MCP server does not block cleanup.

## Cross-file evidence

The same production rules run for `scan`, `review` and MCP. See [repository checks and extension points](scan.md#repository-checks). History checks require a Git scope.

The [English vocabulary](../src/scenarios/signals.rs) prioritizes related words in a comment and its code. For example, a comment about expiration can match an identifier containing `ttl`. Overlap can raise priority by one point. It cannot generate a finding. The [v0.1 replay](../eval/studies/signals-v01.md) counts eligible pairs using this policy with inference disabled.

## Reading a review

- `complete` and `errors` describe the deterministic scan. Findings do not cause failure. Check `analysis.status` separately if a CI job requires inference. A missing accelerator or rejected answer leaves the static results usable.
- `findings` follow the [static rules](scan.md#what-each-rule-compares). `review` items merit inspection. A missing reference alone does not establish a defect. SARIF places model output under run properties, separate from rule results.
- `analysis.eligible` counts distinct ranked pairs within the size and English cue filters. Adjacent comments on the same target form one group. The ranker prioritizes conditional language, boundary terms and differing numbers. Larger targets and unsupported claims can be omitted. `reviewed` counts validated assessments, including unknowns. `deferred` includes rejected outputs. `model_leads` counts suggested conflicts. A valid citation establishes location only. Verify the reasoning against the full source before acting.
- The index key includes analyzed file contents, the [build fingerprint](../scripts/build.rs), locale and freshly evaluated contract results. See [continuing a review](local-ai.md#continuing-a-review) for model cache invalidation.
