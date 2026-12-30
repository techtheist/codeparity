#!/usr/bin/env bash
# Print exactly one nonempty changelog section for a stable tag.
set -euo pipefail
tag=${1:?expected a release tag}
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
awk -v tag="$tag" '
  $1 == "##" { show = ($2 == tag); sections += show; next }
  show { print; if (NF) found = 1 }
  END { if (sections != 1 || !found) exit 1 }
' CHANGELOG.md || { echo "Expected one nonempty changelog section for $tag" >&2; exit 1; }
