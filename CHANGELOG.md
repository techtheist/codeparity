# CodeParity releases

## v0.1.1

- Dismiss individual illustrative paths with a reason and share the register through Git. Repeated targets on one line stay ambiguous. Use `scan --no-dismissals` for an audit or a complete baseline.
- Limit `scan`, `review`, `dismiss` and the MCP launcher to tracked working files with `--tracked-only`. Existing working-tree commands still include eligible ignored and untracked files.
- Check more clap examples in packages with a default binary and environment fallbacks. Keep claim coverage stable across Git scopes and point partial dismissals at the surviving guide in SARIF.
- Invalid output flag combinations now exit 2. Prompt changes invalidate model answers. Existing unfiltered baselines still use finding fingerprints.
- Give chat models more room to specify inputs and check incomplete assignments before reporting a conflict.
- Stage binaries, checksums, installers and the npm archive together on a draft with signed build provenance.

## v0.1.0

- Run `codeparity scan .` for an offline check of documentation, agent instructions, commands, configuration, code and tests.
- Focus on a Git change with `--base` or `--commit`. Export findings as JSON, Markdown, HTML or SARIF.
- Set a [CI gate](docs/ci-gate.md) with `--max-findings` and `--min-evidence-resolution`.
- Use [local AI review](docs/local-ai.md) with a running OpenAI-compatible server, managed GPU inference or Laya on CPU. Choose a server with `--endpoint` and a model with `--model`.
- Connect an MCP client over standard input and output with `codeparity mcp --root /path/to/project`.

The first release targets macOS, glibc Linux and Windows on x64 and ARM64. AI reviews need a compatible local runtime and may download model weights. Findings identify evidence to check and can miss issues.
