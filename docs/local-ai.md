# Local AI review

Use `codeparity scan .` for static checks. It never contacts a model server. Use `codeparity review .` to also compare English claims in docs and comments with the code they describe. Each comparison is an evidence pair. Model suggestions are leads for you to check and stay separate from static findings.

## Start here

```sh
codeparity doctor
codeparity review . --limit 2
```

Check `selected` in the doctor's JSON before reviewing private code. If you already run a compatible local server, CodeParity can use it directly. Otherwise it tries a managed GPU model, then Laya on CPU. A managed review may download weights on first use.

| Goal | Command |
| --- | --- |
| Use automatic selection | `codeparity review .` |
| Choose a running server | `codeparity review . --endpoint http://localhost:11434/v1` |
| Use Laya without a server | `codeparity review . --cpu` |
| Use the managed GPU model | `codeparity review . --device metal` or `--device cuda` |
| Review every eligible pair | `codeparity review . --all` |
| Review every pair on CPU and show the full checklist | `codeparity review . --cpu --all --full` |
| Only use installed Laya assets | `codeparity review . --cpu --offline` |

**File selection.** A working-tree review can send snippets from ignored and untracked files to the selected local service. Use `codeparity review . --tracked-only` or launch `codeparity mcp --root . --tracked-only` to limit the [working files](scan.md#tracked-working-files). Inspect private edits before enabling inference.

**Where your code goes.** A server review sends the selected claim, file references, numbered source lines and any supporting context to the local process. A local process can log or forward requests. Use a trusted server with a local model. Pin the endpoint and model if several services are running. Use `--cpu` to keep classification inside CodeParity. `--offline` prevents CodeParity from downloading weights. It still allows loopback requests and cannot control a separate server's network use.

## Connect a running server

Start your server with a chat model available. Installing the application alone may leave its API stopped or its model list empty. Automatic discovery checks `GET /v1/models` on IPv4 loopback in this order.

| Server | Base URL |
| --- | --- |
| [Ollama](https://docs.ollama.com/api/openai-compatibility) | `http://localhost:11434/v1` |
| [vLLM](https://docs.vllm.ai/en/stable/serving/online_serving/openai_compatible_server/) | `http://localhost:8000/v1` |
| [LM Studio](https://lmstudio.ai/docs/developer/openai-compat) | `http://localhost:1234/v1` |
| Other compatible server | `http://localhost:8080/v1` |

CodeParity picks the first server with a candidate and uses the first candidate in server order. It skips common embedding, reranking, speech and cloud model names. This is a name filter. A model list cannot establish chat support or where a server runs inference.

To choose a model, check `listed_models` and copy the exact ID. Replace `my-chat-model` below with that ID.

```sh
codeparity doctor --endpoint http://localhost:8000/v1
codeparity review . --endpoint http://localhost:8000/v1 --model my-chat-model
```

- `--endpoint` alone discovers models on that server. Supply an HTTP loopback address with a port. The trailing `/v1` is optional. `localhost` maps to `127.0.0.1`. For an IPv6 listener use `http://[::1]:8000/v1`.
- `--model` alone searches the default ports for that exact ID. Supplying both flags skips discovery, which also works for servers without a model list. In that case `doctor` shows the configured choice. Run a short review to test inference.
- Once a server is selected, a failed chat request leaves the static report available. CodeParity does not retry your evidence on another service.
- `--cpu`, a pinned device, `--memory-mib` or `--server` select managed inference and bypass endpoint discovery. Configure hardware and memory for a separately running server in that application.

### Save your settings

Set these variables in the shell or the [MCP launcher](review.md#harness-configuration). Command-line values take precedence. Omit the model variable to let the server list its models.

```sh
export CODEPARITY_ENDPOINT=http://localhost:8000/v1
export CODEPARITY_MODEL=my-chat-model
codeparity review .
```

In PowerShell use `$env:CODEPARITY_ENDPOINT = "http://localhost:8000/v1"` and `$env:CODEPARITY_MODEL = "my-chat-model"`.

For a server requiring authentication, set `CODEPARITY_API_KEY` privately and configure an explicit endpoint. CodeParity uses a bearer token only for that endpoint. It never sends the key during automatic port discovery. Redirects and HTTP proxies are disabled. Keep credentials out of URLs, scripts and reports.

### Use the same settings with MCP

Pass the options to the launcher or set the environment variables in your MCP client.

```sh
codeparity mcp --root /absolute/path/to/project --endpoint http://localhost:8000/v1 --model my-chat-model
codeparity mcp --root /absolute/path/to/project --cpu --offline
```

The client can ask `model_status` for the selected model. It cannot change the endpoint or model in a tool call. Use `mcp --quick` for static checks only.

### What the API needs to support

CodeParity sends a non-streaming `POST /v1/chat/completions` with the model ID and system and user messages. It asks for JSON matching a schema. On HTTP 400 or 422 it retries with JSON object mode, then plain chat with JSON instructions. It remembers the accepted format for the batch. The same local [validation rules](../src/inference/policy.rs) apply in every mode. Invalid answers count as rejected and never become cached assessments.

## Laya on CPU

```sh
codeparity doctor --cpu
codeparity review . --cpu --limit 4
```

`--cpu` is shorthand for `--device cpu`. Laya English int4 is a small classifier. It compares a claim with a single citable statement in both answer orders. It returns `unknown` when the citation is ambiguous, the input exceeds 512 tokens or either order falls below 0.80 confidence. It requires an estimated 1,280 MiB of usable memory.

Laya needs the model, tokenizer and a trusted ONNX Runtime library supporting API 23. The first online CPU review can fetch the model and tokenizer. Install the runtime separately. Check `onnx_runtime.path` or `onnx_runtime.error` in `doctor --cpu`. The check locates the file without loading it.

Set `ORT_DYLIB_PATH` to the absolute path of the library if discovery fails. Typical filenames are `libonnxruntime.dylib`, `libonnxruntime.so` and `onnxruntime.dll`. The [loader](../src/inference/cpu.rs) checks the build checkout’s `.local/lib` for development builds, then common system library directories. The launcher symlink created by `scripts/build.sh` works from any directory. Packaged binaries skip the checkout lookup.

## Managed GPU review

```sh
codeparity review . --device metal
codeparity review . --device cuda --server /absolute/path/to/llama-server
```

`--server` takes an executable path. Use `--endpoint` for an already running HTTP service. CodeParity starts a private authenticated llama-server with [Ternary Bonsai 2 27B](https://huggingface.co/prism-ml/Ternary-Bonsai-2-27B-gguf). It needs Q2_0 support, structured output, the `--reasoning off` and `--reasoning-budget 0` options and a 9,065 MiB memory budget. The default search checks the macOS Ollama bundle, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin` and `~/.local/bin`. The Ollama daemon can stay closed.

Automatic managed selection can fall back to Laya if the GPU model cannot run. An explicit device stays pinned. `--memory-mib` caps the estimate for managed models. It does not enforce a process memory limit. For example, `codeparity review . --memory-mib 3000 --offline` allows the CPU model if enough RAM is available.

On macOS, Metal reserves the larger of 4,096 MiB or wired memory plus 1,024 MiB. It can try Bonsai while other applications occupy compressed memory. The CPU estimate also includes the physical memory used by the compressor in its reserve. Metal uses the smallest of its remaining RAM estimate, the server figure and any user cap. A pinned GPU still has to fit. Under pressure, swapping may slow the system and model loading can still fail.

In `doctor` and MCP `model_status`, `gpu_free_mib` comes from llama-server. The top-level `budget_mib` applies to the selected device. When an accelerator is detected, `gpu_check` retains its budget, limiting factor, weight presence, requirement and shortfall even after CPU fallback. The check does not load weights.

## Provision managed models offline

The [catalog](../src/models.rs) pins file sizes and SHA-256 checksums, including [Laya's ONNX export and tokenizer](https://huggingface.co/techtheist/laya-onnx/tree/6ca7822091b315d260f5cb7bfa82f6acc94bbffc/en). Supply `laya-en-int4/model.onnx` and `laya-en-int4/tokenizer.json` under `CODEPARITY_MODEL_SOURCE` or the build checkout's `.local/models`. The app can also import a matching existing Laya pair from `ENGRAM_CACHE` or `~/.cache/engram`. It copies verified files into its own model directory. A verification marker avoids repeated multi-gigabyte reads while size and modification time stay unchanged. See [local storage](review.md#local-cache-and-hashes) for the platform paths.

## Deep inspection budgets

By default each `codeparity review .` checks up to **24 new pairs** and starts inference batches for up to **240 seconds** after model startup. Run the same command again to continue. If the first two runs each validate 24 answers, the second report shows 48 reviewed pairs, including the earlier findings. The normal summary displays the first ten findings. Use `--full` or `--format json` to see all current findings.

```sh
codeparity review . --limit 150 --budget-seconds 600
codeparity review . --limit 150 --budget-seconds 0
codeparity review . --all --budget-seconds 90
codeparity review . --all
codeparity review . --limit 24 --full
```

`--all` removes both limits unless you set a time budget. It visits every distinct eligible pair. Eligibility still requires supported source, a resolved attachment and bounded model input. `--limit N` accepts values above 100. Use `scan` to disable inference. Zero seconds disables the timer. A large uncapped review can run for hours.

The soft timer starts after managed model startup or before the first endpoint request. A running request can finish after the deadline. Managed GPU startup has its own five-minute window. CodeParity sends one pair at a time to external servers and Laya. Managed GPU reviews use batches of two after the first pair.

### Continuing a review

CodeParity saves validated answers after each batch in the [local cache](review.md#local-cache-and-hashes). If interrupted, repeat the command. The CLI includes every matching assessment in the current scope and spends its pair budget on unseen evidence before retrying rejected answers. The `--resume` flag is optional. `--refresh` rebuilds the index and recomputes the requested top page. Add `--all` to refresh every eligible pair.

Endpoint answers are cached separately by normalized base URL and model ID. If you replace the weights behind the same ID, run `--refresh --all`. Each pair also depends on the full contents of both cited files. Editing either invalidates that pair. Unrelated answers remain reusable.

## Reading the result

A complete batch can leave pairs for the next run. In `--format json`, check `analysis.model`, `device` and `endpoint` for the selected route. `reviewed` includes validated unknowns. `newly_reviewed`, `cache_hits`, `remaining`, `budget_deferred` and `rejected` explain the counts. A failed model leaves the static findings usable. Check `analysis.failures` and `analysis.reason` for details.

A chat model conflict must supply a specific input and distinct expected and actual outcomes under the same conditions. The JSON assessment stores them in `counterexample.input`, `counterexample.expected` and `counterexample.actual`. The input can use up to 128 characters to describe relevant conditions, including environment and state. Each outcome can use up to 40 characters. CodeParity checks for literal values. It treats incomplete assignments and unrecognized bare names in simple assignment lists as `unknown`. Quote string values to distinguish them from names in the evidence. These checks cannot prove the model supplied every relevant condition.

A one-way boolean promise also constrains the outcome. For example, “returns true only if n is positive” allows a positive n to produce false. For a supported single-argument Python function with an integer comparison, CodeParity can supply up to six static results at and around the threshold. The tracer can also veto a proposed outcome that disagrees with a supported literal input. No repository code runs. A well-formed example can still be wrong, especially when the snippet omits definitions or delegates work.

For short comment targets inside a function, CodeParity can include up to four preceding and ten following lines within that function. The additional source is limited to 1,100 bytes within a combined 3,000-byte code budget. Only the target lines can be cited. Standalone declarations and complete one-line functions do not borrow lines from neighboring functions. Markdown links to code keep their own evidence ranges.

### How candidates are ranked

[Ranking](../src/ranking.rs) scores the specificity of the claim, shared and related vocabulary, symbol references, numeric differences, opposite terms, boundaries, control flow, snippet length, cross-file links and supporting rule leads. Test paths get a modest penalty. Each selected file and symbol reduces the priority of its remaining candidates. Stable path and line ordering break ties. The score selects what to read and never determines a verdict. The model receives the evidence without the score.

Inspect `analysis.ranking` in JSON for the position and signed contribution of each factor, even in a static scan. A scan previews up to 24 ranked pairs and skips inference. This preview limit leaves all static findings available.

Model review also considers explicit Markdown claims naming a Python file and a single function in backticks, together with corroborated path and document leads. CodeParity pairs one source line with a bounded snippet from one destination file. It ranks these alongside attached comments under the same budget. The model may return unknown. A model suggestion never upgrades a static lead or changes the benchmark verdict. For a cross-file assessment, `path` and `line` locate the claim, while `code_path` and `code_line` locate supporting evidence. For same-file comments the latter path defaults to `path`.
