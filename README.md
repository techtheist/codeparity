<h1 align="center">CodeParity</h1>

<p align="center">
  <a href="https://github.com/techtheist/codeparity/actions/workflows/test.yml"><img src="https://github.com/techtheist/codeparity/actions/workflows/test.yml/badge.svg?branch=main" alt="Test CodeParity"></a>
  <a href="https://github.com/techtheist/codeparity/actions/workflows/release.yml"><img src="https://github.com/techtheist/codeparity/actions/workflows/release.yml/badge.svg" alt="Release"></a>
</p>

<p align="center">
  <img src="assets/icon.svg" width="112" height="112" alt="CodeParity">
</p>

***Keep your docs, tests and code in sync.***

You rename a command and the tests pass. The README still tells everyone to run the old command. CodeParity helps you catch mistakes like this before a teammate or coding agent follows the wrong instructions.

## How it works

CodeParity runs [scenario checks](docs/static-scenarios.md) across your repository. It compares documented defaults with code, checks agent instructions against CI, and flags broken examples. Each finding points to the relevant files and lines.

[Coverage scores](docs/review.md#reading-coverage) show how many functions have matching docs, tests or assertions. Scan again after a change to see what improved and which issues are new.

Scans work offline. They need no AI model and never run your code or tests.

## Installation

### Run with npx

With Node.js 20 or newer, run this from your repository root.

```sh
npx codeparity@latest scan .
```

### Install the binary

Run the same command to install or update to the latest release.

**macOS and Linux (glibc)**

```sh
curl -fsSL https://raw.githubusercontent.com/techtheist/codeparity/main/install.sh | sh
```

**Windows** (PowerShell)

```powershell
irm https://raw.githubusercontent.com/techtheist/codeparity/main/install.ps1 | iex
```

## Usage

```sh
codeparity scan .                       # Scan the working tree
codeparity scan . --base origin/main    # Review changes on your branch
codeparity scan . --output ../report.md # Save a Markdown checklist
codeparity review .                     # Scan the working tree, with local AI
codeparity doctor                       # Show diagnostic information
```

**Privacy** — The working tree can include ignored and untracked files. CodeParity caches selected source excerpts locally. Use `codeparity scan . --tracked-only` or `codeparity review . --tracked-only` from a Git root to include only tracked working files, including local edits. [See scope and limitations](docs/scan.md#tracked-working-files).

By default, `review` looks for a running local chat server and sends it selected code and comments. Check `codeparity doctor` to see which model it will use, or run `codeparity review . --cpu` to use Laya directly.

The terminal shows up to ten findings. Use `--full` to see them all, or `--format json` to process the results in a script.

If a guide mentions a hypothetical folder, [dismiss that reference](docs/scan.md#dismiss-an-illustrative-path) with its ID and a reason. Commit the dismissal file to share the decision with CI.

CodeParity [checks its own pull requests](docs/ci-gate.md) with a CI gate that requires zero findings and at least 60% evidence resolution.

```sh
codeparity scan . --max-findings 0 --min-evidence-resolution 60
```

## Explore further

- [Local AI review](docs/local-ai.md) with Ollama, vLLM, LM Studio or Laya on CPU.
- [MCP setup](docs/review.md#harness-configuration) to run checks from your coding assistant.
- [CI guide](docs/scan.md#compare-two-revisions) to report new findings against a baseline.
- [Evaluations](eval/README.md) to see how CodeParity performs on real changes and generated cases.
- See the [test guide](docs/scan.md#test-pipeline) to run the offline suite.

## Tech stack

Built in Rust

## License

[MIT](https://github.com/techtheist/codeparity/blob/main/LICENSE)
