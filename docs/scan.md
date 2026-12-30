# Static scans for reviewers and CI

Run `codeparity scan` to check a working tree offline. It uses the Tree-sitter grammars built into the executable. It never loads a model or runs the project’s code, hooks or tests.

## Run

[Install CodeParity](../README.md#installation) and point it at the repository to inspect.

```sh
codeparity scan ../project
codeparity scan ../project --format json > current.json
codeparity scan ../project --format sarif > findings.sarif
```

To review a pull request, run `codeparity scan . --base origin/main --head HEAD` at the repository root. The [Git comparison](review.md#pull-requests-and-commits) shows findings touching changed files. You can also [compare a checkout against a saved report](#compare-two-revisions) or [set a CI gate](ci-gate.md).

## Tracked working files

By default the scanner walks eligible files on disk, including files that Git ignores. It does not need a Git repository. The local index can store source excerpts even when inference is disabled.

```sh
codeparity scan . --tracked-only
codeparity review . --tracked-only --cpu --offline
codeparity mcp --root . --tracked-only --quick
```

Run these commands at a Git repository root. This mode asks local Git for regular filenames from the index, then reads current working files. Unstaged edits and newly staged files are included. Git-ignored files that were already tracked remain eligible. Untracked files, symlinks and submodules are excluded. The normal size and directory exclusions still apply. A reference to an untracked file can therefore be reported as missing. A failed Git query or unresolved index conflict stops the scan.

The scope applies to auxiliary inputs and `.codeparity/dismissals.toml`. Use `dismiss --tracked-only` to select IDs from this view. The command updates the local register, which must be added to Git before a tracked-only scan applies it. JSON marks this scope with `tracked_only: true`. It has separate working-tree history and requires a baseline with the same setting. Git revision scans already read committed objects and reject this flag. MCP clients cannot widen the scope chosen by the launcher.

## Dismiss an illustrative path

A guide may ask readers to open a folder in a fictional project. When a `doc-path-missing` finding is intentional, copy the **dismiss ID** next to its line. Replace the example ID below with yours.

```sh
codeparity scan . --full
codeparity dismiss 918e1bf2d3ac --reason "Folder belongs to the tutorial project"
codeparity scan .
```

Pass several IDs before `--reason` to dismiss them together. Use `--root ../project` when running `dismiss` from another directory. The command rescans the working tree offline and writes only if every ID matches one active reference and the scan completes.

Commit `.codeparity/dismissals.toml` to share the exceptions. Each entry identifies the guide, target, rule and a hash that includes the source line and its enclosing Markdown `#` headings. Inserting lines above the reference preserves the ID. Changing the wording, target or heading brings it back for review. Another mention of the same folder stays visible. Identical lines under identical headings and repeated mentions of the same target on one line are ambiguous and receive no ID. Different targets on the same line can still be dismissed separately.

Remove an entry to undo it. A complete working-tree scan flags unused entries so you can remove them before the same text returns. Run `codeparity scan . --no-dismissals` to inspect all references without editing the file. Only inline path findings support dismissal. Broken Markdown links still report normally.

In JSON, look for `dismiss_id` on evidence locations, `dismissed` for matched entries and lines, and `unused_dismissals` for unmatched entries. Reports with applied dismissals are filtered and leave local history unchanged. Use `--no-dismissals` to save an unfiltered baseline.

## Trace comments to code

```sh
codeparity scan ../project --format json --comment-map --links > comments.json
```

The rules always run. The optional JSON map includes the original text of every recognized comment token or docstring, including ones with no checkable claim. Keep it local. Each record has a repository-relative path, one-based inclusive `line` and `end_line`, placement and a target. A target records its syntax kind, line range and enclosing name when available. The declaration line points to the name even when attributes or annotations precede it. Consecutive line comments have separate records. A null target means the attachment could not be established. Like `links`, this map covers the whole scan even when findings are filtered.

The parser uses syntax ownership for Rust docs and Python docstrings, the preceding statement for trailing comments and an adjacent same-indentation target for leading comments. Ordinary detached comments stay unresolved. A trailing note on an opening brace can refer to a guard. Placement is a heuristic. Comments may describe surrounding logic, a past revision or an intended change. Attachment totals include non-behavioral comments and do not measure behavioral coverage.

The scanner compares narrow English forms. For example, a comment saying “When n >= 7” and a guard using `n > 7` disagree at 7. A guard using `n > 6` agrees for integers. Such evidence is a review lead. We have not established that 7 is reachable, or that the comment states the intended requirement.

## Test pipeline

Install the Rust components with `rustup component add clippy rustfmt` and run `bash scripts/test.sh --quick` from the checkout. The same command runs in [GitHub Actions](../.github/workflows/test.yml) before the [CI gate](ci-gate.md). This Rust-only suite checks formatting, Clippy, the build and offline tests, including generated scenarios and model-free CLI checks.

To enable the [pre-commit hook](../.githooks/pre-commit) in a fresh clone, run these commands from the project root.

```sh
cargo fetch --locked
git config --local core.hooksPath .githooks
```

The hook runs `bash scripts/test.sh --lint` on the staged files. It checks Rust formatting and treats Clippy warnings as errors across all targets, including the research runner. Unstaged edits stay untouched. Run the same command directly to lint your working tree.

Use `bash scripts/test.sh --full` when the [model assets](../eval/behavior/README.md#recreate-dependencies-on-another-machine) and [development corpus](../eval/corpus/README.md#reproduce-the-development-corpus) are present. It adds local model tests, black-box CLI checks from [eval](../eval/test.sh) and [corpus checks](../eval/corpus/test.sh). The evaluation scripts use `python3.14` by default or the interpreter selected with `PYTHON`. The corpus scripts use `eval/corpus/.venv`. For example, a [generated change](../eval/tests/comment_pipeline.py) plants four new mismatches, moves an existing issue and then restores the original contracts. The test checks JSON baselines, changed-file filtering and SARIF locations.

Neither test mode needs a network connection after setup. Independent review is still required to estimate precision and recall on real changes.

## Tracing a missed comparison

Start with the input that names the contract. [Discovery](../src/scenarios/discovery.rs) reads eligible files and parses source before the checks run. The checks collect evidence across files before deciding whether a target is unique.

| Symptom | Where to inspect |
|---|---|
| A Python example has no result comparison | [Concrete cases](../src/scenarios/python/cases.rs) join typed arguments to eligible functions and trace the selected branch. Check whether the claim cites a unique declaration. |
| A documented Python import uses an old file name | [Package references](../src/scenarios/repository/references.rs) index relative exports and require evidence of a replacement for the missing path. |
| A script example names a missing module | [Script references](../src/scenarios/repository/references.rs) collect sibling imports and exports and look for independent use of the proposed replacement. |
| A JavaScript or TypeScript example has no matching SDK signature | [SDK checks](../src/scenarios/syntax/sdk.rs) index explicit exports, locate the module and compare the example with that module's declarations. |
| A CLI flag appears on several Rust subcommands | [Numeric checks](../src/scenarios/syntax/cli/numeric.rs) collect literal field facts and check unique unqualified flags. For scoped examples, [CLI checks](../src/scenarios/syntax/cli.rs) index command owners and resolve flattened options within the selected command. |
| A documented default has several possible sources | [Defaults](../src/scenarios/repository/defaults.rs) collect supported environment fallbacks and require a single claim and a single implementation in the same scope. |
| A Rust reference has several possible owners | [Rust references](../src/scenarios/syntax/references.rs) group declarations and references by source scope and check the collected evidence after the last file. |

## Compare two revisions

Run the same CodeParity version against two checkouts of the same project, or retrieve a previous complete JSON report as the baseline. Write outputs outside the target. The commands below work in a local CI runner with a prepared environment.

```sh
set -eu
tool=codeparity
"$tool" scan ../base --no-dismissals --format json > base.json
"$tool" scan ../head --format json > head.json
"$tool" scan ../head --baseline base.json --new-only --format sarif > new.sarif
"$tool" scan ../head --baseline base.json --changed src/settings.rs --full
```

The last command selects findings that cite the file anywhere in their evidence. Repeat `--changed` for multiple exact repository-relative paths. The comparison still indexes the full tree so an unchanged test can explain a changed implementation. By default, a complete scan exits successfully even with findings. Incomplete parsing or an operational error exits nonzero. Use [`scan` with thresholds](ci-gate.md) to fail CI on findings or low evidence resolution.

JSON `review/1` includes `complete`, `errors`, `coverage`, `health` and `findings`. Add `--links` to include individual agreements. Filters affect findings only. Each finding has a subject, message, rule, fingerprint and one-based evidence locations. `disagreement` identifies a direct static mismatch. `review` needs confirmation of ownership, reachability or meaning. A missing link alone never establishes a runtime failure. SARIF represents these levels as warning and note and includes related locations. Treat report content as untrusted repository data.

Fingerprints group by rule, subject and scope. Moving lines preserves identity. Changing a value inside an existing finding can retain its identity, as can another occurrence of the same issue. Use `--changed` without `--new-only` to review these. Renaming a file can introduce a new identity. Only complete unfiltered JSON reports qualify as baselines. The caller must choose the correct project and CodeParity version.

## What each rule compares

See [static repository scenarios](static-scenarios.md) for checks covering agent instructions, CI, Python docstrings, walkthroughs, commands, environment templates, runtime pins, SDK examples, API responses, Python settings, headings and explicit documentation ownership.

| Rule | Evidence and limits |
| --- | --- |
| linked-count | A number and exact top-level collection name in the same sentence as a relative JSON link. Supports digits and English zero through twenty-five. |
| doc-line-reference | Check relative Markdown line links against files already indexed. Flag single lines that are blank or Markdown fence markers, and references that extend past the file. Cite the last available line for an overrun. Historical references can be valid for another revision. A link means the location passed these checks, without verifying the text there. |
| python-case-result | Trace a concrete call through a small Python function and compare the result with documentation, examples and test assertions. One case can have several witnesses. See [case evidence](#concrete-python-cases). |
| rust-option-default, rust-option-range | Compare numeric claims in Rustdoc help or a Markdown sentence starting with a backticked long option against literal clap derive fields. Convert an exclusive integer upper bound to the last allowed value. A guide in the package root or its docs folder can use a unique flag or qualify it with the program and subcommand, as in `codeparity review --limit` in the [local AI guide](local-ai.md#deep-inspection-budgets). Skip conditional defaults, custom parsers and unsupported attributes. Nested commands, overrides and deployment scope require review. |
| cli-entry | Match a shell example in fenced Markdown or an HTML code block to a Python console script and top-level function. This row counts links, including repeated examples. |
| cli-flag | Compare long options from those examples with literal argparse declarations. Skip subparsers and dynamic registrations. A missing flag is a lead because options can be delegated. |
| cli-serve | An English comment promises to launch a localhost service. Check whether a bare command omits an opt-in server flag, the serving branch returns, and the default path prints a hint. Only the explicit `--serve` pattern is recognized. |
| cli-choice | A registered Python console script, literal subparser, first string positional with finite choices and the first argument of a Markdown example. Does not simulate application preprocessing. |
| overlay-guard | Literal TOML written by a test, passed as a file list to an imported loader, followed by a success assertion. Joins by loader name to an overlay branch and a helper that subtracts allowed keys and raises. Module resolution, data transformations and reachability need review. |
| comment-value | A numeric default, limit, capacity, threshold, interval or unit-bearing comment next to a literal assignment or small product. Normalize explicit duration and binary byte units using the identifier suffix. Skip ambiguous or incompatible dimensions. |
| comment-epoch | An explicit UTC timestamp in a Unix-seconds comment compared to the adjacent integer. |
| comment-param | Javadoc or JSDoc param, arg and argument tags, Python Sphinx fields, Google-style argument and keyword lists and NumPy parameter sections against a readable signature. Includes functions assigned to a JS or TS variable. Skips ambiguous destructuring, variadic signatures and nested Sphinx properties. |
| comment-param-default | A Python parameter description with a numeric, boolean or simple quoted default, or a JSDoc optional parameter with a numeric or boolean default. Compare with the signature literal. Skip nested callback fields, simple guarded rewrites, computed defaults, None sentinels, incompatible types and recognized conditional wording. Check whether a wrapper changes behavior. |
| comment-return | An unconditional literal return claim and a function with one boolean, null, undefined or None return. |
| comment-return-boundary | Compare an English boolean promise about a named parameter to a single returned numeric comparison. Check integer witnesses and respect the direction of “if” and “only if”. |
| comment-digest-filter | An explicit uniqueness promise in a Python docstring and a filtered line sequence passed to a returned hashlib digest. Check intended normalization and which inputs should be equivalent. |
| comment-condition | A standalone if, when or while comparison and a guard on the same variable. Report a distinguishing integer input. Compound guards are excluded. |
| cli-help-default | An explicit default or fallback in brackets or parentheses in Python argparse help and the literal default in that call. Includes module code, main guards and nested functions. Computed values are excluded. |
| cli-help-choices | Check explicit choices listed at the end of Python help text against literal argparse choices. Only an advertised unsupported value produces a lead. |
| doc-example-keyword, doc-example-arguments | Check a single-line Python doctest call against its owning top-level function. Flag unknown keywords, missing required arguments, duplicate assignments and extra positional values. Skip decorated functions, foreign calls, expected tracebacks and keyword unpacking. Positional unpacking prevents an argument count check. Examples are parsed without execution. |
| rust-doc-link | Unqualified snake_case Rustdoc links and the documented declaration. For inner module docs, also check explicit same-module crate or self paths when a single related public re-export shares the name's first and last words. Skip unresolved public globs for this check. An absent token is a review lead. Generated symbols, external items and explicit reference definitions need manual confirmation. |
| rust-member | Backticked type and member references in line comments with a local type declaration. Looks for the member token in the enclosing Rust source tree. A same-named identifier can hide a stale link. Generated or trait-provided members can look missing. |
| rust-default | Numeric defaults in Markdown environment tables, a local Rust environment read forwarded to a helper, one numeric fallback and a test assertion for absent input. The fallback may be transformed before return. |
| tauri-arguments | Literal invocations with static object keys, a unique Tauri registration and a matching Rust signature. Assumes default camel case. Skips dynamic objects and treats common injected types and options as optional. |
| spring-path | Literal Spring controller and method routes against required path variables, including explicit aliases. Skips dynamic routes, optional bindings and most custom annotations. |

## Concrete Python cases

The [case checker](../src/scenarios/python/cases.rs) groups expectations by source file, function and typed argument values. For example, a guide can link to a function declaration and say that `rank(7)` returns `"high"`. A nearby Python comment, a single-line doctest with a literal output, a plain equality assertion or a unittest `assertEqual` can describe the same case. The checker also recognizes a linked two-count claim when both parameter names and the shared unit are explicit.

To see how a changed branch and assertion can still disagree with the original documentation, look for `python-case-result` in the [generated controls](../eval/fixtures/static-cases.jsonl). Run `cargo test --locked --offline --lib scenarios::parity::parity` to [replay](../src/scenarios/parity.rs) the generated repositories and compare their full reports, including evidence and fingerprints.

The checker follows scalar literals, parameter reads, chained comparisons, short-circuit conditions, if statements, literal defaults, conditional returns and up to three same-module calls in return position. It also handles a single-argument `int()` on integers or signed decimal strings of up to 18 ASCII digits when the module has no detected rebinding. It requires short, undecorated module functions with unambiguous bindings. Cross-file result comparisons require a direct import that resolves to one indexed module. Absolute imports search the root, src folder and test directory. Relative imports use the importing package. [Helper paths](review.md#how-to-read-python-test-links) provide separate coverage hints. Unknown values, unsupported statements on the chosen path and incompatible result types stop the comparison. A static trace cannot establish that a test ran or that an import resolves the same way at runtime.

## Behavioral checks

These checks produce review leads. The [behavior checker](../src/scenarios/python/behavior.rs) reads short English claims in Python docstrings and immediately preceding comments on eligible module functions. The [case tracer](../src/scenarios/python/cases.rs) also joins concrete calls in tests, examples and linked Markdown. The [API checker](../src/scenarios/python/routes.rs) compares declarations. They run offline in scan, review and MCP. No target code runs.

| Rule | What the evidence establishes |
|---|---|
| python-compound-condition | Search for a counterexample to a boolean promise such as “Returns true only if active and paid.” Respect the direction of if, only if and if and only if. Try at most 64 combinations over at most four inputs. No witness leaves the question open. |
| python-sentinel-result | Trace a single argument of `None` or the empty string when a claim explicitly names that parameter and a literal result. For example, “Returns 0 when value is None.” |
| python-range-endpoint | Try the endpoints and neighboring integers for a boolean claim such as “Returns true if n is between 1 and 5, inclusive.” Requires explicit inclusive or exclusive wording. Distinguishes if, only if and if and only if. |
| python-duplicate-keys | Compare a promise to reject duplicate keys or keep their first value against a direct return of `dict(pairs)`. Check whether repeated keys can reach the function. Custom handlers and shadowed constructors are skipped. |
| python-exception | Compare a conditional promise such as “Raises ValueError if n < 0” with a concrete return on that path. |
| python-case-exception | Trace an explicit raise or return against a call described by a guide, assertion or a single call inside pytest.raises or self.assertRaises. Different exception types can be related by inheritance, so the checker abstains on that difference. |
| python-effective-default | Follow a literal sentinel through a single guarded assignment and a direct return or same-name keyword forward. Compare the resulting argument with a documented default. |
| python-state-transition | Check a boolean guard over state or status. Also trace a promise such as “Transitions from 'ready' to 'running' on 'start'” through a function taking state and event. |
| python-config-precedence | Compare explicit environment and configuration priority with a two-source dictionary merge or nested lookups for the same literal key. |
| python-side-effect | Locate an explicit input mutation or file operation under a read-only promise. Conditional blocks and unknown calls can hide other effects. |
| python-order | Check ascending or descending order against a direct sorted call with a known reverse flag. Skip custom keys. |
| python-uniqueness | Check an explicit uniqueness promise against a collection constructor. A duplicate-preserving operation requires confirmation that duplicates can reach it. |
| python-attempts | Count a simple range loop or a retry loop with a returning call and one continuing exception handler. Three retries allow four attempts including the initial call. |
| python-timeout | Compare seconds or milliseconds with a literal integer timeout on a requests or httpx call. This checks the configured argument alone. |
| python-platform-result | Compare a claim scoped to Linux, Windows, macOS or a Python minor version with an explicit sys.platform or sys.version_info[:2] branch. |
| document-case-result | Compare same-typed results from different Markdown files linked to the same declaration for the same typed inputs, even when the function body cannot be traced. Check deployment and version scope. |
| openapi-query-required | Match a unique literal FastAPI method and route to a sibling openapi.json (OpenAPI 3). Compare explicit query requiredness with scalar handler parameters and literal defaults. Skip references, ambiguous routes, inherited parameters and dynamic declarations. |

The existing `python-case-result` rule also follows same-module helper calls and compares imported test assertions. These checks cover specific forms. Unsupported frameworks, dynamic dispatch, arbitrary state machines, implicit middleware and general side-effect analysis remain open. See [generated controls and repairs](../eval/fixtures/static-cases.jsonl). The controls are development tests and cannot establish precision or recall on new projects.

## Repository checks

See [v0.1 regression goals and examples](../eval/studies/signals-v01.md). [CLI checks](../src/scenarios/python/cli.rs) and [default checks](../src/scenarios/repository/defaults.rs) cover CLI help, examples and setup logs. [Generated scenarios](../eval/fixtures/static-cases.jsonl) exercise broken, corrected and ambiguous versions.

The [repository checks](../src/scenarios/repository/mod.rs) read Markdown and local metadata, index explicit relative exports and resolve script references. The [Python checks](../src/scenarios/python/mod.rs) index declarations. The [syntax checks](../src/scenarios/syntax/mod.rs) reuse parsed trees across languages. Go discovery reads non-test sources for standard flag registrations and sibling sources beside option tables for constants. It separately indexes Go tests that import testing and contain Errorf or Fatalf calls. General Go comment mapping remains unsupported. The [review command](../src/inspect.rs) includes the same passes and hashes auxiliary inputs such as mise.toml before reusing cached results.

| Rule | Evidence and scope |
|---|---|
| go-flag-default | Compare a README flag or option table with one standard Go flag registration in a sibling main package. Handle simple constants, literal strings, booleans, numbers and some duration expressions. Ignore required markers, duplicate registrations, test files and computed defaults. Build tags, shadowed identifiers and later transformations still need inspection. |
| go-help-default | Compare literal string, integer or boolean defaults against the help on the same standard flag registration in a Go main package. This also works without a README. |
| go-test-diagnostic | Compare a Go test guard with its single Errorf or Fatalf call. Require the same observed variable, a literal expectation in the message and a simple inequality or negated errors.Is check. A mismatch concerns the diagnostic. It says nothing about whether a test passed. |
| go-build-example | In a fenced shell example, check a single Go source built with an explicit output name followed immediately by an invocation using the source stem. Another executable might already exist. |
| mise-test-runner, mise-python-versions | Resolve a documented mise task against a literal run command in the adjacent mise.toml. Compare explicit tox or Nox claims and a stated Python version range with a single Nox interpreter selection. Skip templated, compound and delegated commands. |
| block-output-name | Compare literal names yielded by an async Python block with fields of its explicitly registered local BlockSchema. Exclude error outputs, custom block types, nested generators and ambiguous schemas. Runtime mappings and reachable branches need review. |
| schema-field-fallback | A field description names a fallback input. Require a None default, named input reads, an explicit None check and a yield using the selected variable. Check any transformations before deciding which behavior is intended. |
| command-optional | Compare a command decorator's explicit optional JSONSchema parameter with its Python signature. Include a literal docstring default if present. A wrapper might supply the missing argument. |
| scenario-status-default | Compare a setup log labeled duration with a unique exported script or stage duration using the same environment fallback. Skip multiple matching stages, computed times and unrelated logs. |
| scenario-duration | Match a Markdown heading to one JavaScript or TypeScript script, then compare an explicit default to the exported options duration or stage fallback with DURATION unset. Ramp stages and logs are separate. |
| env-default | Compare an environment table with a unique top-level Python os.getenv, os.environ.get or JS/TS process.env fallback in the same directory. Compare compatible numbers, booleans, times and explicit decimal or binary byte units only. |
| document-default | Compare two sibling guides for an explicit environment variable or flag. A difference is a review lead because deployment scope can vary. |
| instruction-test-path, instruction-step | Check competing test paths for the same runner (pytest, Jest, Vitest, Mocha, Node, Go, Bun or Deno), or numbered and bulleted steps under a common heading with the same destination suffix. Require one resolving alternative. Check agents, Claude, Gemini, root Copilot instructions and nearby Makefiles. Working directories and generated paths remain uncertain. |
| python-export-path | Match an unresolved documented Python filename to a unique package export and definition. Return a lead with all three locations. |
| script-export-path | For a documented module under a matching heading, consider a nearby JS or TS function or class export whose multiword name differs in one word. Require an independent named relative import. Treat it as a proposed rename. |

To extend numeric and default rules, add a claim extractor and an implementation extractor keyed by the same rule, owner and property in [defaults.rs](../src/scenarios/repository/defaults.rs). Keep identities, units, evidence and unsupported forms explicit. Add path and export rules in [references.rs](../src/scenarios/repository/references.rs). Emit links for supported agreements and separate review leads from direct disagreements. Add positive, corrected and ambiguous cases as Rust tests alongside the scenario. Register new checks in their module and include any additional inputs in the review cache key.

The reader walks UTF-8 Markdown, Python, Rust, Java, selected Go, TypeScript, JS and MJS files up to 4 MiB each, with limited metadata reads. When Python console scripts resolve, it also checks code blocks in `index.html` and `docs/index.html`. These extra pages and metadata files are outside the primary file counts. The reader admits root Copilot instructions, Cursor and Windsurf rules, workflow YAML and [specific metadata files](static-scenarios.md#inputs). Otherwise it excludes hidden directories, data, common generated and vendor folders, virtual environments and file symlinks. It does not apply Git ignore rules. Use a clean checkout. File counts describe inputs read. Comparison counts describe only the narrow patterns recognized. Zero findings does not certify correctness.

See [Reading coverage](review.md#reading-coverage) for function counts, unresolved names and test links. A link helps you find evidence. It cannot tell you whether a test ran.
