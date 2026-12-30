# Gate a pull request with CodeParity

CodeParity checks its own repository on every push and pull request. The [test workflow](../.github/workflows/test.yml) requires a complete scan, **zero static findings** and **at least 60% evidence resolution**. Run the same check from a repository root.

```sh
codeparity scan . --max-findings 0 --min-evidence-resolution 60
```

The scan prints its usual report, then writes the gate result to stderr. An example from CodeParity’s own scan looks like this.

```text
CI gate passed · findings 0 (max 0) · evidence resolution 67.12% (345/514) (min 60%)
```

## Choose what blocks a change

You can use either threshold alone. Without thresholds, a complete scan exits successfully even when it finds issues.

| Option | What it checks |
| --- | --- |
| `--max-findings 0` | Count every static disagreement and review lead in the report, including findings beyond the ten shown in the summary. |
| `--min-evidence-resolution 60` | Require at least 60% of product functions to fall outside the unresolved-name group. The threshold is a whole percentage from 0 to 100. |

**Resolution measures ambiguity.** Suppose two modules each define `open`. A bare reference to `open` could mean either one. A doc comment attached to one declaration can resolve that function. A uniquely named function also counts as resolved even if it has no linked docs or tests. Read [documentation and test coverage](review.md#reading-coverage) separately.

The gate compares exact counts before rounding. Three resolved functions out of five pass a 60% minimum. If the scanner finds no product functions, resolution is unavailable and a requested minimum fails. Omit that threshold for a documentation-only repository.

## Add it to GitHub Actions

After checkout and [installation](../README.md#installation), add this step to an existing job.

```yaml
- name: CodeParity CI gate
  run: codeparity scan . --max-findings 0 --min-evidence-resolution 60
```

CodeParity itself uses the following command after fetching locked dependencies. This tests the scanner built from the same checkout as the change under review.

```sh
cargo run --quiet --locked --offline --bin codeparity -- \
  scan . --max-findings 0 --min-evidence-resolution 60
```

A nonzero exit fails the step. To block merges, make the job a required status check in your repository rules. The full working-tree scan needs no Git history, model or previous scan.

## Share reviewed exceptions

For intentional paths in documentation, [dismiss individual references](scan.md#dismiss-an-illustrative-path) and commit `.codeparity/dismissals.toml`. Review changes to this file alongside the docs. A fresh checkout applies the same decisions without a saved report or cache. Git comparisons use the file from the selected tip.

The gate counts a finding whenever any of its references remain active. Dismissals leave evidence resolution unchanged. A malformed file fails the scan. Add `--no-dismissals` to the gate to count every selected finding.

## Start with an existing backlog

If the repository already has findings, save a complete JSON report on the base branch. After switching to the proposed change, check only new finding fingerprints. Use the same CodeParity version for both scans.

```sh
# On the base branch
codeparity scan . --no-dismissals --format json > ../base.json

# On the proposed branch
codeparity scan . --baseline ../base.json --new-only --max-findings 0
```

**Individual mentions and baselines.** `--new-only` compares grouped finding fingerprints. If the baseline contains a dismissed tutorial path, a new production mention of that same path in the same guide can share its fingerprint and stay hidden. Use a full gate or `--changed` without `--new-only` when every active mention must count. Use the same `--tracked-only` setting for both scans.

For a [Git comparison](review.md#pull-requests-and-commits), `--base origin/main` selects findings touching changed files, including existing issues. Finding filters leave resolution scoped to the whole target snapshot. With multiple commits, each report must pass separately.

## Diagnose a failure

| Exit code | Meaning |
| --- | --- |
| 0 | The scan completed and all requested thresholds passed. |
| 1 | The scan was incomplete or an operation failed. Check the errors before interpreting the scores. |
| 2 | The CLI rejected the arguments, such as a percentage above 100, `--links` without JSON, or `--full` with JSON. |
| 3 | The scan completed and at least one threshold failed. |

Use `--full` to inspect every finding. A review lead needs human judgment. For low resolution, inspect functions whose `links` value is `unresolved_name` in `health.functions`. Add a precise reference, attached documentation or a test that clearly identifies the function.

```sh
codeparity scan . --format json | jq -r '
  .health.functions[] | select(.links == "unresolved_name") |
  [.path, .line, .symbol] | @tsv'
```

A threshold failure still produces the requested report. Redirect `--format json` or `--format sarif` to a file to preserve the exit code and keep diagnostics separate. Keep reports private because they can include source text.
