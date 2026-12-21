# Working on CodeParity

- Start with README.md. Update the relevant guide in docs/ when CLI behavior changes.
- Keep `scan` offline. Never execute code from the repository being scanned.
- Add a regression test for each fix. Treat missing or ambiguous evidence as unknown.
- Before committing, run `bash scripts/test.sh --quick` and `codeparity scan . --max-findings 0 --min-evidence-resolution 60`.
- For corpus changes, read docs/corpus.md. Keep generated tests, development data and independent reviews separate. Preserve source IDs and license boundaries.
