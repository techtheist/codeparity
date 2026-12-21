#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --offline --release --example evaluate
export CODEPARITY_EVALUATE="${CARGO_TARGET_DIR:-$PWD/target}/release/examples/evaluate"
case ${1:-} in
  scenarios|repositories) runner="$1"; shift ;;
  *) runner=run ;;
esac
exec "${PYTHON:-python3.14}" -B "eval/runner/$runner.py" "$@"
