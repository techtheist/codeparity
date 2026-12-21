#!/usr/bin/env bash
# Exercise the public CLI, stdio protocol and benchmark harness on generated inputs.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --offline --bin codeparity
cargo build --locked --offline --release --example evaluate
export CODEPARITY_EVALUATE="${CARGO_TARGET_DIR:-$PWD/target}/release/examples/evaluate"
python=${PYTHON:-python3.14}
export PYTHONPATH="$PWD/eval/runner"
"$python" -B -m unittest discover -s eval/tests
"$python" -B eval/tests/comment_pipeline.py -v
"$python" -B eval/tests/review_pipeline.py -v
