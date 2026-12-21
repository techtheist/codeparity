# Scenario research

The implementations and generated tests are original. These references informed the scenario selection.

- [docsync](https://github.com/Dvorinka/docsync) covers runtime pins, environment names, build commands and API routes.
- [Docverity](https://github.com/deveshagarwal/docverity) covers command references, option coverage and counts within prose.
- [DriftGuard](https://github.com/mahimathacker/driftguard) checks SDK compatibility and broken snippets.
- [READU](https://github.com/sola-st/readu) provides historical documentation inconsistencies. Its [pinned inventory](https://github.com/sola-st/readu/blob/db14b6ff99a2d80ec68700a7dbf7022131f21f27/data/analysis/READU_tp.md) inspired guide checks. The [Ollama citation](https://github.com/ollama/ollama/blob/66fb8575ced090a969c9529c88ee57a8df1259c2/docs/windows.md#L57) is a development case. The pinned source locates the link at line 57, while the inventory lists 33.
- [docdiff](https://github.com/StevenBock/docdiff#scopes) uses explicit links and scoped ownership. Historical acknowledgements are outside this implementation.
- [Repowise](https://github.com/repowise-dev/repowise/blob/main/docs/layers/DOC_DRIFT.md) informed the historical symbol and repair checks.
- [agnix](https://agent-sh.github.io/agnix/docs/rules/generated/xp-004/) and [Scavi](https://github.com/hsr88/scavi) informed comparisons across agent instructions.
- [Ratchet](https://github.com/itsthecsguy/ratchet) and [Gortex](https://github.com/zzet/gortex/blob/main/docs/features.md) inspired comparison with CI.
- [Docs Sync Audit](https://awesome-copilot.github.com/skill/docs-sync-audit/) inspired tracing documented configuration to consumers.
- [pydoclint](https://github.com/jsh9/pydoclint) and [Ruff](https://docs.astral.sh/ruff/rules/docstring-extraneous-returns/) informed the Python contract checks.
- [Doc Detective](https://github.com/doc-detective/doc-detective) inspired multi-step example checks.

Promising follow-ups include workspace selectors, nested subcommands, SDK re-exports, explicit cross-directory settings links and distinguishing a lost comparison from a verified repair across revisions. Keep synthetic regressions separate from independently reviewed changes.
