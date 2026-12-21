#!/usr/bin/env bash
# Build a checkout-backed executable and expose it on the user's PATH.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
    "") profile=debug; cargo build --locked --bin codeparity ;;
    --release) profile=release; cargo build --locked --release --bin codeparity ;;
    *) echo "Usage: ./scripts/build.sh [--release]" >&2; exit 2 ;;
esac
target_dir=${CARGO_TARGET_DIR:-target}
target_dir=$(cd "$target_dir" && pwd -P)
binary="$target_dir/$profile/codeparity"
bin_dir=${CODEPARITY_BIN_DIR:-"$HOME/.local/bin"}
mkdir -p "$bin_dir"
bin_dir=$(cd "$bin_dir" && pwd -P)
dest="$bin_dir/codeparity"
# Replace the command, never the target of an existing symlink.
if [[ -d "$dest" && ! -L "$dest" ]]; then
    echo "Cannot replace directory $dest" >&2
    exit 1
fi
if [[ "$binary" != "$dest" ]]; then
    ln -sfn "$binary" "$dest"
fi
"$dest" --version
echo "$dest -> $binary"
if [[ "$(command -v codeparity || true)" != "$dest" ]]; then
    printf 'To use this build, put %s first on PATH.\n' "$bin_dir"
fi
