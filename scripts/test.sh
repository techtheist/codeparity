#!/usr/bin/env bash
# The default suite is offline after cargo fetch --locked.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:---quick}
case "$mode" in
    --lint|--quick|--full) ;;
    *) echo 'Usage: bash scripts/test.sh [--lint|--quick|--full]' >&2; exit 2 ;;
esac
cargo fmt --all --check
cargo clippy --locked --offline --workspace --all-targets --features research -- -D warnings
if [[ "$mode" == --lint ]]; then
    exit 0
elif [[ "$mode" == --full ]]; then
    cargo test --locked --offline --features research -- --include-ignored
    bash eval/test.sh
    bash eval/corpus/test.sh
else
    cargo test --locked --offline --features research
fi
