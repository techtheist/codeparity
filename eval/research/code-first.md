# Finding the tests and documentation behind code

Design investigation · 15 December 2026 · English prose, Python and Rust source files

**Recommendation.** Start at an observable behavior. Record what the code reads, decides and emits. Look for tests that constrain that outcome and documentation that describes it. Also search in reverse from documented obligations. An obligation with no implementation cannot be discovered by starting from existing code alone.

## What Graphify found here

I ran [Graphify 0.9.130](https://pypi.org/project/graphifyy/0.9.130/) in a temporary environment on copies of the 11 project source files, preserving their relative paths. The command was `graphify extract . --code-only`. No documentation, corpus data or semantic backend was included. These observations describe one export.

- The output had 79 nodes, 150 edges, 48 call links and eight communities. Four of seven test methods had direct calls to functions in `corpus.py`. The remaining three called the local `rows()` reader. This is an accurate distinction between direct and indirect checks.
- [Four assertions](../corpus/test_corpus.py#L18) exercise different inputs of `vote_tier`. Graphify emitted one call edge with other call sites in `also_seen`. Its JSON omitted the tested threshold and expected tier. Read each source location to recover the individual cases.
- The export contained neither the pair file key nor the null assertion. A separate Tree-sitter Python query matched all five literal `rows(...)` keys used by the three snapshot tests to corresponding `write(...)` calls. This works here because both helpers share a root and suffix convention. Examine those definitions before generalizing the match.
- The query found two initializations of `verdict=None` and two null assertions. The pair file and review template distinguish them. The file link identifies the producer. The field and assertion identify what is checked. Confirm inputs and revision separately before claiming that a saved artifact came from the current code.

The two techniques complement each other. Use Graphify for comparison or accept an existing export through an optional adapter. Retain tool version, source locations, repeated sites and the distinction between extracted and inferred edges. Reject stale locations. Keep the native CLI usable without a Python runtime.

## How much should folder names matter?

I chose a primary source file for each of ten existing documentation passages and ranked all 11 code files. The target was the file that implements the described operation or runs the named experiment. Other files can also be relevant. These are hand-picked development examples with explicit filenames in some passages.

| Ranking rule | Target first | Target in first three |
| --- | ---: | ---: |
| Shared words weighted by rarity | 7/10 | 10/10 |
| Same ranking, restricted to the document folder | 7/10 | 7/10 |
| Shared words plus a same-folder bonus | 7/10 | 10/10 |
| Shared words plus folder and filename bonuses | 8/10 | 10/10 |

The folder bonus moved the NLI workload calculation to the top for [the results table](README.md#L39). It also pushed a Rust probe above `corpus.py` for [the TyDi offset description](../corpus/README.md#L21), solely because the probe and protocol shared a folder at the time. Restricting by folder removed the correct producer for all three corpus protocol queries. No embeddings or neural reranker were tested. These numbers justify retaining candidates outside the folder. They cannot establish the best ranking weights.

<details>
<summary>Probe recipe and targets</summary>

The original queries were full Markdown lines, including links, from the pre-release layout. They paired the README and [corpus protocol](../corpus/README.md) with `corpus.py`, the [design review](design-review.md) with `probe.rs` and `typed.rs`, the local GLiNER study with `scope.py` and `quant.py`, and the [NLI study](README.md) with `replay.py`. The historical line positions and folder scores do not apply to the reorganized tree.

Split lowercase-to-uppercase transitions, lowercase and take distinct ASCII letter sequences of at least three characters. For each shared word sum ln(12 / (1 + number of code files containing the word)). Divide by the square root of the product of the two vocabulary sizes. Award 0.1 for a shared non-root parent directory and 0.1 for any filename stem token in the query, when enabled. Break ties by relative path. The hard restriction uses the exact parent including the root. These provisional constants were used for illustration.
</details>

## Candidate selection when names differ

1. **Start with a concrete effect.** Index a public operation, a serialized field, a return case or a configuration default. Record the enclosing symbol, guard, effective overrides, source span and component. A helper can implement several behaviors. A whole file is too coarse for grading coverage.
2. **Trace both sides.** Follow calls, imports, routes, schemas, reader/writer pairs and assertions. Include English from test names, assertion messages, nearby comments and headings. A test can supply the missing vocabulary between a public promise and an internal name. Keep the original phrases and reasons for every proposed alias.
3. **Rank several independent routes.** Preserve exact links. Merge short lexical and embedding rankings by reciprocal rank. Include one repository-wide retrieval route for displaced docs and shared utilities. Rank by subject, operation and conditions before comparing values. Mask only the disputed value, retaining meaningful numbers such as version identifiers.
4. **Use context as a tie breaker.** Give package names, distinctive path segments, filename stems, linked pages and heading paths separate features. Discount common directory names and repeated mentions of the same token. Learn path correspondences from resolved links within the repository. A rename or change in inherited headings invalidates contextual matches.
5. **Reject tempting wrong answers.** Compare against another component with the same operation and against no match. Defer when only similarity or proximity supports the link, when a close rival changes the verdict or when a decisive guard is unresolved. Before promotion require evidence tying the same operation, field and applicable case together. Use the slower verifier only on a specific remaining question. Keep model-only interpretations available for review.

Evaluate on unseen projects with direct identifiers, paraphrases, stale values, misleading folders, shared helpers and missing matches. Include moved files and shuffled directories as separate stress tests. Report candidate recall at five, wrong accepted links, deferred cases, user review effort and cold and warm latency. Measure changes from structural links, filenames, paths, vectors and verification separately.

## Tool choices

Counts below describe the maintainers' catalogs at review time. A grammar can cover a configuration format. Capabilities vary within each language.

| Tool | What to reuse or evaluate |
| --- | --- |
| [Tree-sitter Rust queries](https://docs.rs/tree-sitter/latest/tree_sitter/struct.Query.html) and [Python grammar](https://docs.rs/tree-sitter-python/latest/tree_sitter_python/) | Bundle a small pinned set for offline operation. Use source ranges and language-specific queries for guards, outputs and assertions. Keep the Rust probe files visible as research. |
| [Xberg Tree-sitter Language Pack](https://github.com/xberg-io/tree-sitter-language-pack) | Broadest parser catalog reviewed, 426 grammars. Rust API, symbols and configurable parser downloads. Evaluate selective prefetch for extra languages. Test individual capabilities before advertising support. |
| [Codebase Memory MCP](https://github.com/DeusData/codebase-memory-mcp#language-support) | Broadest complete indexer reviewed, 165 grammar directories. Compare its separate syntactic and type-aware resolution stages. The CLI also brings its own coordination daemon. |
| [Graphify](https://docs.graphify.com/open-source/features/languages) | About 40 languages per [the distribution](https://pypi.org/project/graphifyy/). Local code-only mode and explicit link origins. Prefer an optional JSON import. The tested wheel declares Apache-2.0 and requires Python 3.11.5 to below 3.15. |
| [Code Review Graph](https://github.com/tirth8205/code-review-graph) | Study test discovery, framework mappings and configurable extraction. Verify the actual assertions behind any proposed test link. |
| [SCIP](https://github.com/scip-code/scip) | Read existing semantic indexes for definitions, references and implementations when available. Match revisions first. Avoid requiring a project build. |
| [GitLab Knowledge Graph](https://gitlab-org.gitlab.io/rust/knowledge-graph/architecture/overview/) | Study separation of Rust parsing, language-specific resolution and persistence. |

Track support separately for parsing, symbol extraction, cross-file resolution, behavior extraction and assertion interpretation. A missing capability is a coverage limitation. It must never produce a missing-test warning.
