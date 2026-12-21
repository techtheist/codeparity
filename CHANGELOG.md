# CodeParity releases

## v0.1.0

- Run `codeparity scan .` for an offline check of documentation, agent instructions, commands, configuration, code and tests.
- Focus on a Git change with `--base` or `--commit`. Export findings as JSON, Markdown, HTML or SARIF.
- Set a [CI gate](docs/ci-gate.md) with `--max-findings` and `--min-evidence-resolution`.
- Use [local AI review](docs/local-ai.md) with a running OpenAI-compatible server, managed GPU inference or Laya on CPU. Choose a server with `--endpoint` and a model with `--model`.
- Connect an MCP client over standard input and output with `codeparity mcp --root /path/to/project`.

The first release targets macOS, glibc Linux and Windows on x64 and ARM64. AI reviews need a compatible local runtime and may download model weights. Findings identify evidence to check and can miss issues.
