#!/bin/sh
# Install or update CodeParity on macOS or Linux. Run via sh or curl | sh.
set -eu

fail() {
  echo "CodeParity: $*" >&2
  exit 1
}

download() {
  curl -q -fsSL --proto '=https' --proto-redir '=https' --retry 3 "$1" -o "$2"
}

install_codeparity() {
  case "$(uname -s)" in
    Darwin) os=darwin ;;
    Linux) os=linux ;;
    *) fail "Supported platforms are macOS and Linux. Use install.ps1 on Windows." ;;
  esac
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    x86_64|amd64) arch=x64 ;;
    *) fail "Unsupported processor: $(uname -m)" ;;
  esac

  bin=${CODEPARITY_BIN_DIR:-"$HOME/.local/bin"}
  mkdir -p "$bin"
  dest="$bin/codeparity"
  [ ! -d "$dest" ] || fail "Cannot replace directory $dest"
  stage=$(mktemp -d "$bin/.codeparity.XXXXXXXX")
  trap 'rm -f "$stage/release.json" "$stage/checksum" "$stage/codeparity"; rmdir "$stage"' EXIT

  # Resolve once so a new release cannot change the tag between downloads.
  repo=techtheist/codeparity
  download "https://api.github.com/repos/$repo/releases/latest" "$stage/release.json" ||
    fail "Could not fetch the latest GitHub release."
  tag=$(sed -nE 's/.*"tag_name"[[:space:]]*:[[:space:]]*"(v[0-9]+\.[0-9]+\.[0-9]+)".*/\1/p' "$stage/release.json")
  [ -n "$tag" ] || fail "Expected a stable release tag (vMAJOR.MINOR.PATCH)."
  asset="codeparity-$os-$arch"
  url="https://github.com/$repo/releases/download/$tag/$asset"
  echo "Downloading $asset ($tag)"
  download "$url.sha256" "$stage/checksum" || fail "Checksum unavailable for $asset ($tag)."
  download "$url" "$stage/codeparity" || fail "Binary unavailable for $asset ($tag)."
  expected=$(awk 'NR == 1 {print $1}' "$stage/checksum")
  if command -v sha256sum >/dev/null; then
    digest=$(sha256sum "$stage/codeparity")
  else
    digest=$(shasum -a 256 "$stage/codeparity")
  fi
  [ "${digest%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset."

  chmod 755 "$stage/codeparity"
  version=$("$stage/codeparity" --version) || fail "The new binary could not start."
  [ "$version" = "codeparity ${tag#v}" ] || fail "Unexpected version for $tag: $version"
  # Replace the command itself, including a symlink to a development build.
  mv -f "$stage/codeparity" "$dest"
  echo "Installed $version at $dest"
  if [ "$(command -v codeparity || true)" != "$dest" ]; then
    echo "Put $bin first on PATH to use this installation."
  fi
}

install_codeparity
