# Model-free repository checks

Run `codeparity scan .` for an offline check. For CI, use [a Git scan](review.md#pull-requests-and-commits) to inspect changed files or [a scan with a complete baseline](review.md#static-filters-and-evidence) to compare finding fingerprints. Keep reports outside the target. These [Rust checks](../src/scenarios) are shared by scan, review and MCP. They never run a documented command, load the target's packages or invoke an LLM.

The rules below emit **review leads**. A local mismatch can reflect an older release, another workspace or a deployment override. Positive links show what matched. A resolved name or target only establishes a location. Silence may mean a comparison was unsupported.

## P0 · Repository consistency

| Rule | Evidence and scope |
| --- | --- |
| `doc-link-missing` | A relative Markdown link or image names an unresolved local file or directory. Check the target before checking a heading or line number. |
| `doc-path-missing` | A path in backticks does not resolve beside the guide or from the repository root. A specific export finding takes precedence. |
| `agent-include-missing` | A literal at-sign include in agent instructions points to an unavailable Markdown, MDC or text file. Confirm how the client resolves imports. |
| `agent-empty-glob` | None of the simple Cursor or Windsurf frontmatter globs matches a visible file in the scanned workspace. Check generated or ignored files. |
| `agent-lockfile` | An explicit package manager instruction differs from the sole npm, pnpm, Yarn or Bun lockfile in that directory. Only its filename matters. |
| `agent-tool-conflict` | Instructions in the same directory scope explicitly allow and deny the same named tool. Check client applicability and precedence. |
| `doc-symbol-removed` | A backticked Markdown name survives a Git change. One matching declaration existed in changed base files and no indexed source at the tip mentions its final name. Check for a replacement, a generated API or an external dependency. |
| `agent-instruction-conflict` | Two instruction files in the same directory scope specify different package managers or task commands, or one explicitly forbids what the other prescribes. |
| `agent-ci-command` | A root instruction specifies a different package manager from literal GitHub Actions steps, or explicitly names a CI task that differs from the workflow. Check whether local and CI workflows intentionally differ. |
| `env-no-consumer` | A guide and an example template both name a setting. There is a Python entry point or another literal lookup in scope, and no indexed production lookup for this key. Check for external consumers. |
| `env-detached-reader` | A key appears in the guide, template and Python code. No static import path connects the single detected Python entry point to a reader. Check plugins, worker processes and other entry points. |

Relative links resolve from the document directory. The scanner checks simple filenames with extensions, selected standard filenames and directories with a trailing slash. It skips URLs, absolute paths, escapes above the root, symlinks and common output directories. Prose paths need a slash and an explicit location cue or an existing parent. Creation instructions and external examples can make them ambiguous. A Git scan can cite a deleted or renamed target at the base revision even if the guide is unchanged.

For symbol history use `codeparity scan . --commit HEAD` or [compare two revisions](review.md). The check uses only that pair of snapshots. It recognizes named declarations in Python, Rust, Go, Java, JavaScript and TypeScript. A rename suggestion requires a unique new declaration in the corresponding file with matching owner, kind and identical declaration text apart from the name. A surviving mention anywhere in indexed code suppresses the result, even in a comment. An ordinary working-tree scan needs no Git history.

Instructions come from AGENTS.md, CLAUDE.md, GEMINI.md, root Copilot instructions and explicitly global Cursor and Windsurf rules. The analyzer compares simple directives such as “Run `make test`.” It keeps nested policies separate and skips ambiguous commands, matrix workflows, conditional steps and custom working directories. Environment checks use the nearest template within the package. Dynamic lookups and import patterns can prevent comparison. A missing link never establishes that a key is safe to remove.

## P1 · Contracts, walkthroughs and suggested edits

| Rule | Evidence and scope |
| --- | --- |
| `cli-undocumented-flag` | A recognized public long option is absent from a reference that lists other options. |
| `cli-undocumented-subcommand` | A command list names at least one known subcommand but omits another. |
| `cli-undocumented-value` | An explicit choices or values list for a flag omits a declared alternative. A recognized clap value alias counts for its canonical choice. |
| `guide-http-path` | An API list names a path that does not resolve in a sibling FastAPI application. |
| `http-route-undocumented` | A visible route is absent from the guide's endpoint inventory. Check whether that guide intends to cover the entire public service. |
| `python-doc-param-missing` | A parameter list documents some arguments but omits another named argument. |
| `python-doc-return-missing` | An annotated function returns a value without a return section in its structured docstring. |
| `python-doc-return-extra` | The docstring names a result type but the unannotated function has no value-returning statement. |
| `python-doc-yield-missing` | A generator with structured documentation has neither a yield section nor a return section. |
| `python-doc-yield-extra` | The docstring describes yields but the function itself contains no yield. |
| `python-doc-yield-type` | A simple documented yield type differs from the element annotation on an iterator or generator. |
| `python-doc-raises-missing` | An explicit built-in exception has no corresponding exception section or prose mention of raising. |
| `python-doc-param-type` | A simple type in a Google, NumPy or Sphinx parameter field differs from its Python annotation. |
| `python-doc-return-type` | A simple documented return type differs from its annotation. Generator results are skipped. |
| `python-doc-raises` | A function explicitly raises a recognized built-in exception absent from its documented exception list. Verify public behavior. The rule skips broad or unknown exception lists, try blocks and context managers. |
| `guide-script-path` | A shell walkthrough invokes a missing Python, Node or Bun script and exactly one script with that filename is indexed below the current directory. Check for a generated script before changing the path. |

The CLI inventory looks for headings such as “Commands”, “Options” and “CLI reference” in a package README or dedicated CLI guide. It recognizes simple clap derive declarations and literal argparse calls in one registered Python console entry point. Explicitly hidden options, ambiguous aliases and dynamic values can prevent comparison. The API inventory looks for headings such as “API reference”, “Routes” and “Endpoints” beside one standalone FastAPI application. Router mounts, dynamic paths and multiple applications can prevent comparison. Short examples alone do not imply a complete reference.

Docstring completeness checks require structured fields. They skip decorated functions, stubs, variadic signatures, exception handlers and context managers. Nested function returns and yields belong to the nested function. A missing section is a review lead because documentation conventions vary.

For a nested guide without a directory change, an indexed script path relative to the repository root is also accepted. Within a shell fence, a literal directory change updates the working directory for later script, package and build commands. A new fence resets it. Dynamic directory changes stop the comparison. The analyzer never executes the walkthrough.

Where a single replacement is supported by evidence, the report includes a suggestion for review. Supported cases include symbol renames, CI commands, package manager pins, script paths and Python types. JSON `suggestions` contain the path, line, one-based Unicode code point columns (end exclusive), original text and replacement. SARIF exposes these as `fixes`. Verify the source still matches and rerun the check after editing. CodeParity never applies edits to the target.

## Commands and build instructions

| Rule | What to check |
| --- | --- |
| `rust-command-conflict` | The example combines two options marked mutually exclusive by clap. |
| `rust-command-requires` | A long option needs a companion argument missing from the example. |
| `rust-command-choice` | A literal value is outside a recognized ValueEnum, including supported aliases. |
| `rust-command-range` | A number is outside the declared integer range. |
| `rust-command-flag` | A long option does not resolve on the named command. |
| `rust-command-subcommand` | The first command name does not match a variant in a simple subcommand enum. |
| `package-script` | A literal npm, pnpm, yarn or bun run command names a script absent from the package's scripts map. |
| `package-manager` | An install or CI command differs from the explicit packageManager pin. Check for intentionally supported alternatives. |
| `build-target` | A make or just task does not resolve among literal local recipes. Dynamic target definitions can prevent comparison. |

Clap checks use the default Cargo executable and an unambiguous derive parser. An explicit `default-run` matching the package can disambiguate additional named binaries with distinct source paths. Environment fallbacks preserve flag names, while environment-dependent default values remain unknown. The checks support single-line fenced shell examples, one subcommand level, global options and simple flattened argument groups. They skip shell expansion, short flags and ambiguous bindings. Build task examples can also use inline code. They resolve against a sibling manifest or one level above a docs folder. Check the intended working directory.

## Configuration, guides and HTTP

| Rule | What to check |
| --- | --- |
| `runtime-requirement` | Simple Node, Python or Go support requirements and selected versions have no common version. Check the package manifest, guide, Dockerfile, version file or setup action. Dynamic matrices and multiple pins in a single file are skipped. |
| `env-template-key` | A literal environment read has a unique near match in an example template, or Python directly indexes a key omitted from the template. A deployment may supply it. Unused keys alone cause no alert. |
| `python-field-default` | A sibling guide or table describes a different default for a uniquely resolved Pydantic field. |
| `python-field-choice` | A documented value falls outside an explicit, single-type Literal declaration. |
| `guide-list-count` | An explicit count such as “Three modes” precedes a flat list of a different length. Nested, mixed and partial lists are skipped. |
| `doc-heading-reference` | A local Markdown link points to an unrecognized heading in an indexed guide. Uncertain renderer behavior can suppress a missing-anchor lead. |
| `guide-http-method` | A literal request or explicit localhost curl method differs from a unique sibling FastAPI route at the same path. |
| `guide-http-status` | A request written as `POST /orders -> 201` differs from the route's explicit success status. |
| `openapi-success-status` | An OpenAPI 3 operation's sole explicit success response differs from its FastAPI decorator. Wildcards, default responses and multiple success codes are skipped. |

## SDK examples

Fenced JavaScript and TypeScript examples resolve relative imports or literal local package entries. Checks skip ambiguous modules and unsupported export patterns. These rules use syntax trees. Full TypeScript compilation, dependency resolution and overload inference remain outside scope.

| Rule | What to check |
| --- | --- |
| `sdk-import` | The example's named or default import does not resolve among explicit exports. |
| `sdk-call-kind` | An example calls a class without new or constructs an arrow function. |
| `sdk-call-arity` | A TypeScript example supplies too many or too few arguments for a simple signature. |
| `sdk-argument-type` | A literal string, number or boolean differs from the corresponding TypeScript primitive annotation. |

## Explicit documentation ownership

A standalone source comment can point to a root-relative Markdown file. A name after the path starts a region. The next directive ends it. A link without a region covers the whole file. Use the language's line comment syntax.

```python
# @doc docs/billing.md #rates
rate = 3
# @doc -
other = 2
```

| Rule | What to check |
| --- | --- |
| `doc-owner-target` | A linked path does not resolve from the repository root. |
| `doc-owner-mixed` | The same document is linked to both a region and the whole source file. |
| `doc-owner-change` | A linked region changed in paired Git snapshots while the guide remained untouched. Confirm whether an update is necessary. |

Use `codeparity scan . --base origin/main --head HEAD` or `--commit HEAD` for the last rule. It needs an existing, parseable source file in both revisions with stable ownership markers. Changes to blank lines or just the ownership map do not trigger it. Editing a document does not certify its correctness.

## Inputs

The scanner adds named metadata to the cache key and change scope. This includes package.json, Cargo.toml, pyproject.toml, go.mod, Dockerfile, Makefile, justfile, Justfile, .nvmrc, .node-version, .python-version, .env.example, .env.sample and root .github/workflows YAML. Editor rules are read directly under .cursor/rules (*.mdc) and .windsurf/rules (*.md). Environment checks compare key names only. Discovery does not select live .env files. Metadata stays separate from the primary source counts. Keep scan evidence private.
