# Behavioral evidence experiments

The experimental [Rust scanner](behavior/mod.rs) retrieves implementation and test evidence for documentation claims. It can also start from functions and suggest relevant documentation or tests. It writes a JSON report to stdout. Progress and model warnings go to stderr. No service, target repository setup, database or training step is required.

## Try it from the repository root

This runner is separate from the installed CLI. [Prepare the local models](#recreate-dependencies-on-another-machine) before running these examples. For a normal offline scan, see the [static scan guide](../../docs/scan.md).

```sh
cargo build --locked --offline --features research --bin codeparity-research --features research --bin codeparity-research
target/debug/codeparity-research scan ../project --limit 12 > .local/preview.json
target/debug/codeparity-research scan ../project --extractor both > .local/combined.json
```

The default extractor uses English rules. Choose `--extractor gliner` for GLiNER alone or `--extractor both` for independent proposals. All modes use MiniLM for retrieval. See the experimental clause mode below. Choose `--language rust`, `--language java` or `--language python` to restrict source discovery. Auto considers all three. The limit bounds sentences after discovery. The full method index is still built. A truncated run has `complete=false`. An operational failure exits nonzero. A completed scan with zero verified claims says nothing about consistency.

The [shared vocabulary](../../src/scenarios/signals.rs) includes 43 groups of related terms. During retrieval, the extra BM25 query has a weight of 0.25 and related line terms have a weight of 0.35 compared with an exact term. The source text, MiniLM query and extracted spans stay intact. The [code map](behavior/map.rs) also recognizes 24 function roles. These are suggestions for navigation. The [static checks](../../docs/scan.md) require explicit evidence.

## Protocol 1

To supply a trusted external plug-in, run `target/debug/codeparity-research scan /path/to/repo --plugin /absolute/path/to/executable`. The [host](extraction.rs) starts the selected executable once per scan, sends one JSON object on stdin and reads one JSON object from stdout. The plug-in runs with your user's permissions. The host never searches the scanned folder for executables.

A typical request includes the language, extractor, sentence limit and embedding device.

```json
{"protocol":1,"root":"/absolute/path","language":"auto","extractor":"rules","limit":20,"code_first":false,"symbols":[],"embedding_device":"cpu"}
```

A response has protocol 1, a boolean complete, a coverage object and arrays named claims, findings and errors. This prototype deliberately reports zero verified claims and emits no contradiction verdicts. The following conventions apply to the built-in scanner.

* A claim record holds a candidate sentence with its original source lines. Markup is normalized for retrieval. Line ranges are one-based and inclusive. A proposal has condition and outcome spans in normalized text. Offsets are Unicode code points starting at zero with exclusive ends. A missing field or proposal means unknown.
* Each sentence retains up to three methods per role. A proposal's evidence lists align by index with methods.code and methods.test. Within each method there are up to three line suggestions per field. Read these as candidate guards, effects, actions and assertions. Terms list exact overlaps. Related vocabulary and structural cues can still support suggestions with no exact terms.
* GLiNER uses a structured schema, batch size four and a record threshold of 0.3. Individual field scores may be lower. If there are multiple records, the one with the strongest weaker field wins, then the highest sum breaks ties. Overlap is flagged. These scores are uncalibrated. Rules and model outputs remain separate.
* The [index](behavior/index.rs) provides sentence and syntax boundaries. The [ranker](behavior/rank.rs) combines BM25 with [MiniLM embeddings](embedding.rs) and one-hop call hints. The complete sentence drives the initial shortlist. Attached JavaDoc and assertion hints can reorder it. The extracted fields rank individual evidence lines. Call names are ambiguous, line patterns miss multiline expressions, and a test can mention a condition without asserting its result.

The reader considers README.md, Markdown under docs/, JavaDoc and Python docstrings outside tests, and Rust, Java and Python bodies. In documentation-first mode it normally skips top-level `eval`, `scripts` and `examples` as implementation targets. Published Python entry points are an exception. It uses Git's tracked and nonignored paths when available and walks plain folders otherwise. File reads, embedding and extraction are local. The scanner neither compiles nor runs the target repository. The output may include private source lines. Keep reports local.

## Recreate dependencies on another machine

Use a trusted checkout, a current stable Rust toolchain, a C/C++ compiler and Git. Fetch the pinned Rust dependencies once. The build includes the Tree-sitter grammars.

```sh
cargo fetch --locked
cargo build --locked --offline --features research --bin codeparity-research
mkdir -p .local/models/all-MiniLM-L6-v2
```

Install ONNX Runtime with API 23 support. Set `ORT_DYLIB_PATH` to the absolute path of the trusted shared library or place it in the build checkout's `.local/lib` under the [platform name](../../src/inference/cpu.rs), such as `libonnxruntime.dylib` on macOS or `libonnxruntime.so` on Linux.

Stage the [pinned MiniLM export and tokenizer](#minilm-model-files) as `model.onnx` and `tokenizer.json` in `.local/models/all-MiniLM-L6-v2/` in the build checkout. Use the three-input, token-level variant with 384 hidden dimensions. Rust handles tokenization, embedding and ranking. This completes setup for rules, clauses and code-first scans.

Only `--extractor gliner` and `--extractor both` invoke the [GLiNER wrapper](../gliner/propose). It receives sentences through stdin and runs the local experiment using `eval/gliner/.venv`. Download `config.json`, `encoder_config/config.json`, `tokenizer.json`, `tokenizer_config.json` and `model.safetensors` from the [pinned model](https://huggingface.co/fastino/gliner2.5-multi-v1/tree/7b005274e82da37dcf1f5fd9d6a2ef413c6a004c) into `.local/models/multi`, preserving the subdirectory.

```sh
python3.14 -m venv eval/gliner/.venv
eval/gliner/.venv/bin/python -m pip install gliner2==2.2.0
```

## Conditional clauses and a short review list

Run the clause extractor and use `jq` to display the review list.

```sh
target/debug/codeparity-research scan ../project --extractor clauses > .local/scan.json
jq '.review' .local/scan.json
```

The clause mode preserves operators such as `only if`, `even when` and `unless` in the quote and a separate `relation` field. `subject` denotes a phrase associated with a predicate. It does not establish a sufficient condition. The scanner still selects one proposal per extractor per sentence. Compound cases can be missed or misread. The default remains `rules`.

All modes now use the nearest directly attached JavaDoc method as the first candidate where available. The parser prioritizes explicit returns outside nested closures for return claims in Java and Rust. The existing full-sentence search still supplies other candidates.

The Java path into the top-level `review` list requires a proposed condition and return outcome, JavaDoc attached to the method, an explicit return inside an if branch, and an AssertJ check on a call with matching class and method names. It also recognizes a member call on a final local holding the result. Python uses a separate path described below. The scanner records the receiver's constructor name, with no overload, package or reassignment analysis. Only enclosing if arms appear as guards. Earlier exits, lambda effects, state changes, argument equivalence, and assertion relevance need review. Each review includes excerpts, unresolved questions and zero-based indices into the full claims, methods and proposals. Source lines are one-based. No claim is automatically verified.

## MiniLM model files

The bundled scan uses [Xenova/all-MiniLM-L6-v2](https://huggingface.co/Xenova/all-MiniLM-L6-v2/tree/751bff37182d3f1213fa05d7196b954e230abad9). Use [onnx/model_quantized.onnx](https://huggingface.co/Xenova/all-MiniLM-L6-v2/blob/751bff37182d3f1213fa05d7196b954e230abad9/onnx/model_quantized.onnx) renamed to model.onnx, SHA-256 `afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1`. The tokenizer.json SHA-256 is `da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0`.

## Optional local analysis with a GPU

The Rust CLI can run a second pass over the review list. The [local session](../../src/inference/server.rs) starts a trusted llama.cpp server on loopback with a temporary key, requests constrained JSON and shuts the server down. The model and executable must already be present. No remote inference endpoint, download, API key from the user or repository code execution is involved. Use the same machine for the scan and analysis. Treat model output as untrusted review suggestions.

```sh
cargo build --locked --offline --features research --bin codeparity-research
target/debug/codeparity-research scan ../project --extractor clauses > .local/scan.json
target/debug/codeparity-research analyze .local/scan.json \
  --server /Applications/Ollama.app/Contents/Resources/llama-server \
  --model .local/models/Ternary-Bonsai-2-27B-Q2_0.gguf \
  --device metal --limit 2 > .local/suggestions.json
```

The example uses [Ternary Bonsai 2 27B Q2_0](https://huggingface.co/prism-ml/Ternary-Bonsai-2-27B-gguf/tree/839bd57023c1558945afea70a74fa83c054f35f9), a text-only deployment of the language weights. The 7,626,008,928-byte GGUF has SHA-256 `4f99aed01b8a877e153f9aa6569a4440fe17c59701cc0953e36d7f460549e70e`. Use a recent stock llama-server supporting Q2_0, the model architecture, structured responses, --reasoning, --ctx-checkpoints and --cache-ram. Tested with the executable bundled with Ollama on this machine. Paths are explicit and trusted.

* `--device metal` requests MTL0 and all model layers. `cpu` requests no GPU layers. `auto` uses runtime selection. The report records the requested device. Actual placement depends on the server. Keep logs private.
* Use `--independent` for separate document-to-implementation and document-to-assertion comparisons. This sends up to two prompts per review, reuses identical input pairs in memory and returns a reason for each side. A rejected side is marked unknown. The default joint mode sends one prompt per review. Neither mode can establish that the test actually executes a branch.
* The input is a scan report or the review array itself. The default limit is ten review items in input order. A zero limit or an empty list never starts inference. The fixed budget covers two simultaneous reviews, 4,096 context tokens per review and at most 160 generated tokens each. Inputs that exceed the context can fail. The limit counts inputs. It imposes no wall-clock deadline.
* Each assessment carries a zero-based review index, a suggested implementation comparison, an assertion comparison and a short reason. A rejected response carries a reason code. `verified` stays zero. Inspect the original excerpts for unsupported claims, omitted actions and mismatched conditions.
* `--extract` runs the earlier single-pair quote experiment instead. Supply a JSON array of strings, with two slots of 4,096 tokens. Repeated sentences are deduplicated before applying the limit. The response is keyed by sentence. Quotes must match the source uniquely and be disjoint.

## Optional Core ML embeddings

The scan and the analysis pass have separate device controls. `scan --embedding-device cpu` is the default. For the experimental `--embedding-device coreml` option, place [Xenova's floating-point ONNX export](https://huggingface.co/Xenova/all-MiniLM-L6-v2/blob/751bff37182d3f1213fa05d7196b954e230abad9/onnx/model.onnx) under .local/models/all-MiniLM-L6-v2/model-fp32.onnx next to the existing tokenizer and quantized CPU export. SHA-256 is `759c3cd2b7fe7e93933ad23c4c9181b7396442a2ed746ec7c1d46192c469c46e`.

This requests [Core ML through ONNX Runtime](https://onnxruntime.ai/docs/execution-providers/CoreML-ExecutionProvider.html) with MLProgram, CPUAndGPU and basic graph optimizations. Core ML decides placement and ONNX Runtime can run unsupported operators on CPU. An unavailable provider fails the explicit request. Compilation needs access to macOS temporary directories. The two modes use different numerical representations, so candidate order can change. The quantized export crashed during Core ML teardown in a local experiment. The floating-point export completed but was slower than the default in a whole-repository scan.

## Start with the code

```sh
cargo build --locked --offline --features research --bin codeparity-research
target/debug/codeparity-research scan ../project --code-first > .local/map.json
target/debug/codeparity-research scan ../project --code-first \
  --symbol validate_output_options --symbol select_for_reporting > .local/selection.json
target/debug/codeparity-research analyze .local/selection.json --describe --limit 2 \
  --model .local/models/Ternary-Bonsai-2-27B-Q2_0.gguf \
  --server /Applications/Ollama.app/Contents/Resources/llama-server --device metal
```

A code-first scan skips sentence extraction. It classifies functions using folder and file names, function names and calls. Each entry includes a component, a suggested role and the words behind that choice. Functions under example, evaluation, benchmark, fixture, research, experiment, script and similar folders are retained as support code. Only product candidates count toward `coverage.product_links`. Scope and role are heuristics. The map describes the supported languages and discovered folders only.

For Python, a `[project.scripts]` entry in the root `pyproject.toml` overrides the folder heuristic for its module in both scan modes. The module must resolve uniquely under the root or `src/`. Other files in the same folder keep their original classification. `published_module_functions` counts candidate functions in those modules, including local helpers. A test calling an imported local module through an alias can provide an assertion hint. The scanner does not execute imports or establish runtime identity.

* A documentation link is an attached docstring, JavaDoc or Rust doc comment, or a qualifying exact identifier in README.md or docs Markdown outside fences. An exact console command mention can link to its registered Python entry function. Normal comments are separate context.
* A test link is a call by a unique name, a matching Java constructor and AssertJ call, or an exact multiword Python string used in one implementation and passed to an assertion. A call can be incidental. Python can follow some imported calls assigned to variables and Java can follow final locals. An assertion hint still needs a reader to check the input and result. Rust macro assertions are not resolved.
* `both`, `doc_only`, `test_only` and `neither` describe links found. `unresolved_name` preserves ambiguity. The report separately records one-hop test hints and MiniLM's nearest matches. Similarity alone cannot establish coverage. Start with entries marked `neither` without indirect test hints. Inspect those suggestions before calling something a gap.
* The repeatable `--symbol` selects exact function names after indexing. `--limit` bounds displayed functions. Summary counts cover the selected set before that display limit. Large or empty bodies can be omitted from model inputs. Missing requested names or parse failures make the report incomplete. Generated files and dependencies are not exhaustively identified.
* A description is one candidate behavior per eligible function. `--describe` uses the code and attached notes, without the test or external document, to avoid leaking the expected answer. Output follows a constrained schema with a 240-token generation limit. A second check enforces keys, types, nonempty fields, length, comment status and membership of cited lines in the supplied code. Rejections and abstentions are explicit. The checks cannot establish semantic agreement, detect every wrong comment or verify that the cited statement proves the model's claim.
* Reports include code, string literals and comments. Keep them local. The output is deterministic only for the static parts of the scan. Model suggestions are always unverified.

Python files are read as UTF-8 and parsed with the bundled Tree-sitter grammar without importing repository modules. Indexing covers module and class functions, including async functions. The documentation-first scan also reads option rows with behavioral cues. A Python review can include a same-module helper that raises, its referenced collection literals and a test with an assertion on an imported function's assigned result. Imports, aliases, helpers, data flow and scope resolution are partial. Inspect the unresolved fields before relying on any link.
