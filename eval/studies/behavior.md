# Reproduce the synthetic review controls

Build the [research runner](../behavior/README.md) and prepare its local model first.

```sh
python3 eval/tests/review_cases.py > .local/controls.json
target/debug/codeparity-research analyze .local/controls.json \
  --server /Applications/Ollama.app/Contents/Resources/llama-server \
  --model .local/models/Ternary-Bonsai-2-27B-Q2_0.gguf \
  --device metal --limit 18 > .local/results.json
python3 eval/tests/review_cases.py .local/results.json
```

These generated cases vary the comparison operator, result and assertion independently. Expected labels stay in the scorer. The examples share two templates, so treat the scores as regression checks. They cannot estimate precision on real projects.

## Optional probes

These two development probes run separately from the scanner. Outputs contain source text and must remain local.

* [qa_probe.py](../../eval/gliner/qa_probe.py) takes a directory with [deepset/minilm-uncased-squad2](https://huggingface.co/deepset/minilm-uncased-squad2/tree/934656cdda79824eabf503ed56e15c01ddbdbe3f) model.safetensors, vocab.txt, config.json, tokenizer_config.json and special_tokens_map.json, followed by one or more scan report paths. Run it with `eval/gliner/.venv/bin/python`. The model is CC BY 4.0. Its two questions select spans against a no-answer baseline. This checkpoint is separate from the retrieval encoder.
* The [Rust analyzer](../behavior/analyze.rs) supports `codeparity-research analyze sentences.json --extract --server /path/to/llama-server --model /path/to/model.gguf`. Supply a trusted llama-server executable, [Qwen3 1.7B Q4_K_M](https://huggingface.co/ggml-org/Qwen3-1.7B-GGUF/blob/daeb8e2d528a760970442092f6bf1e55c3b659eb/Qwen3-1.7B-Q4_K_M.gguf) and a JSON array of sentences. The analyzer starts an authenticated loopback-only offline process, disables thinking, requests structured output, rejects non-unique or overlapping quotes and stops the process. The original probe used llama-server commit 52f6e0247. Keep stderr logs local too.

For the clause evaluation, add `--sources clauses` after the three positional arguments to `eval/runner/behavior.py`.

## Checks

Run `bash scripts/test.sh --quick` for formatting, Clippy and the offline Rust tests. Use `bash scripts/test.sh --full` with MiniLM, ONNX Runtime and the [evaluation and corpus environments](../../docs/scan.md#test-pipeline) prepared. This adds the [local model integration tests](../behavior/tests.rs), [black-box evaluation](../../eval/test.sh) and [corpus checks](../../eval/corpus/test.sh). One integration test exercises mixed Rust and Java sources with a sentence budget.

[eval/runner/behavior.py](../../eval/runner/behavior.py) is an offline scorer separate from the scanner. The first reference file uses the existing behavioral retrieval tuples. Its companion file holds an aligned row per case with condition and outcome quotes followed by four line-number lists for a code guard, code effect, test setup and test assertion. Use null for unstated conditions and empty lists for missing anchors. Supply a directory of JSON reports named by repository.
