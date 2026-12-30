#!/usr/bin/env bash
# Exercise actual archives offline, using one host binary as a fixture for other architectures.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --locked --offline --release --bin codeparity
root=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
work=$(cd "$work" && pwd -P)
export HOME="$work/home" CODEPARITY_BIN_DIR="$work/bin" CODEPARITY_HOME="$work/cache"
mkdir -p "$HOME" "$work/bin" "$work/target/release"
cp Cargo.toml CHANGELOG.md LICENSE install.sh install.ps1 "$work"
cp -R scripts "$work"
cp target/release/codeparity "$work/target/release"
cd "$work"
version=$(./target/release/codeparity --version | awk '{print $2}')
export RELEASE_TAG="v$version"
bash scripts/release/notes.sh "$RELEASE_TAG" > "$work/notes.md"
test -s "$work/notes.md"
if bash scripts/release/notes.sh v0.0.9999; then exit 1; fi
echo '## v0.0.9999' >> CHANGELOG.md
if bash scripts/release/notes.sh v0.0.9999; then exit 1; fi
asset=$(node -p '"codeparity-" + process.platform + "-" + process.arch')
export FIXTURES="$work/target/distribution/v$version"
node scripts/release/package.cjs native "v$version" "$asset"
cat > bin/curl <<'STUB'
#!/bin/sh
set -eu
while [ "$1" != "-o" ]; do url=$1; shift; done
if [ "$url" = "https://api.github.com/repos/techtheist/codeparity/releases/latest" ]; then
    printf '{"tag_name": "%s"}\n' "$RELEASE_TAG" > "$2"
    exit 0
fi
test "$url" = "https://github.com/techtheist/codeparity/releases/download/$RELEASE_TAG/${url##*/}"
cp "$FIXTURES/${url##*/}" "$2"
STUB
chmod +x bin/curl
export PATH="$work/bin:$PATH"
ln -s "$work/target/release/codeparity" bin/codeparity
sh < install.sh
test ! -L bin/codeparity
cmp bin/codeparity "$root/target/release/codeparity"
sh install.sh
# Failed upgrades must leave the installed command intact.
if RELEASE_TAG=v9.8.7 sh install.sh; then exit 1; fi
if RELEASE_TAG=v1.2.3-rc.1 sh install.sh; then exit 1; fi
echo damaged > "$FIXTURES/$asset.sha256"
if sh install.sh; then exit 1; fi
cmp bin/codeparity target/release/codeparity

# Simulate a later release on all four Unix targets, without a version pin.
(
    new_release="$work/new-release"
    mkdir "$new_release"
    cat > bin/uname <<'STUB'
#!/bin/sh
case "$1" in
    -s) echo "$TEST_OS" ;;
    -m) echo "$TEST_ARCH" ;;
    *) exit 1 ;;
esac
STUB
    chmod +x bin/uname
    while read -r TEST_OS TEST_ARCH expected; do
        export TEST_OS TEST_ARCH
        printf '#!/bin/sh\necho "codeparity 9.8.7"\n# %s\n' "$expected" > "$new_release/$expected"
        (cd "$new_release" && shasum -a 256 "$expected" > "$expected.sha256")
        RELEASE_TAG=v9.8.7 FIXTURES="$new_release" sh install.sh
        cmp bin/codeparity "$new_release/$expected"
    done <<'PLATFORMS'
Darwin arm64 codeparity-darwin-arm64
Darwin x86_64 codeparity-darwin-x64
Linux aarch64 codeparity-linux-arm64
Linux x86_64 codeparity-linux-x64
PLATFORMS
    rm -f bin/uname
)

for name in codeparity-{darwin,linux}-{arm64,x64} codeparity-win32-{arm64,x64}.exe; do
    if [[ "$name" != "$asset" ]]; then echo fixture > "$FIXTURES/$name"; fi
    (cd "$FIXTURES" && shasum -a 256 "$name" > "$name.sha256")
done
node scripts/release/package.cjs npm "v$version"
cmp install.sh "$FIXTURES/install.sh"
cmp install.ps1 "$FIXTURES/install.ps1"
cat > mock.cjs <<'STUB'
const fs = require('node:fs');
global.fetch = async url => {
  const asset = 'codeparity-' + process.platform + '-' + process.arch;
  const expected = 'https://github.com/techtheist/codeparity/releases/download/' +
    process.env.RELEASE_TAG + '/' + asset;
  if (url !== expected) throw new Error('Unexpected URL: ' + url);
  return new Response(fs.readFileSync(process.env.FIXTURES + '/' + asset));
};
STUB
launch() {
    npx --offline --yes --package="$FIXTURES/codeparity-$version.tgz" codeparity "$@"
}
export npm_config_cache="$work/npm-cache"
archive="$FIXTURES/codeparity-$version.tgz"
tar -xOf "$archive" package/LICENSE | cmp LICENSE -
tar -xOf "$archive" package/package.json | node -e '
  const manifest = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
  const assert = require("node:assert/strict");
  assert.equal(manifest.name, "codeparity");
  assert.equal("v" + manifest.version, process.env.RELEASE_TAG);
  assert.equal(manifest.repository.url, "git+https://github.com/techtheist/codeparity.git");
  assert.equal(manifest.license, "MIT");
'
npm publish "$archive" --dry-run --offline --access public --ignore-scripts
NODE_OPTIONS="--require=$work/mock.cjs" launch --version | grep -Fx "codeparity $version"
# The verified cache must support a second invocation with downloads disabled.
echo "global.fetch = () => { throw new Error('unexpected download'); }" > mock.cjs
NODE_OPTIONS="--require=$work/mock.cjs" launch scan bin --format json > report.json
node -e 'JSON.parse(require("node:fs").readFileSync("report.json"))'
