# Release CodeParity

The [test workflow](workflows/test.yml) checks pushes and pull requests. It runs Rust formatting, Clippy, offline Rust tests, generated CLI and MCP tests, and an offline installation exercise. Local model files and the research corpus stay outside CI.

## Prepare a version

1. Choose a version such as `0.1.0`. Update the package version in `Cargo.toml`, refresh `Cargo.lock` with `cargo check --offline` and review the lockfile diff.
2. Add a `## v<version>` section to [CHANGELOG.md](../CHANGELOG.md). Describe the user-visible changes, compatibility requirements and migration steps.
3. Run `bash scripts/test.sh --quick`, `bash eval/test.sh` and `bash scripts/release/test.sh` after `cargo fetch --locked`. Use Node.js 20+, npm and Python 3.14. The release exercise substitutes local files for network downloads and discards its test archive.
4. Push the reviewed commit. The workflows must be on the default branch for manual dispatch. Confirm the repository permits Actions to write releases. This publish-then-build flow requires release assets to remain writable after publication. If immutable releases are enabled, move the build and upload before publication.

## Draft and publish

In **Actions → Draft release → Run workflow**, select the branch and enter the version without `v`. The [draft workflow](workflows/draft-release.yml) repeats the tests, checks the version and creates a draft targeting the tested SHA. It prepends the changelog section to GitHub's generated notes. Use a stable version in the form `MAJOR.MINOR.PATCH`.

Review the draft, target and notes under **Releases**. Publish the draft as the latest release in the GitHub UI. Publication triggers the [release workflow](workflows/release.yml). Wait for the upload to complete before announcing the release. The [Unix](../install.sh) and [Windows](../install.ps1) installers resolve the latest release once per run and fetch both the binary and its checksum from that tag.

The release workflow tests the tagged commit, builds on six native runners, checks each relocated binary and attaches the executables, SHA-256 files, both installers and one npm tarball. Linux uses Ubuntu 24.04 with glibc. Run a clean installation on each supported platform before advertising compatibility. There is no OS code signing or notarization configured. The installer checksums detect corruption and rely on the same GitHub release for their authenticity.

If a job fails, retry the failed jobs. For a rebuild before npm publication, run **Actions → Release** with the published tag including `v`. A new build can change binary hashes. After npm publication, use a new version for changes so the existing launcher's pinned hashes stay valid.

## Publish the npm launcher

The GitHub release tarball works directly with `npx --package`. Registry publication is separate. Confirm ownership of the npm name `codeparity`, the distribution license and required third-party notices before distributing publicly. Use an authenticated npm session from a clean directory.

```sh
version=0.1.0
gh release download "v$version" --repo techtheist/codeparity --pattern "codeparity-$version.tgz"
tar -tzf "codeparity-$version.tgz"
npm publish "./codeparity-$version.tgz" --access public --tag latest
npx --yes "codeparity@$version" --version
```

The archive should contain only `package.json` and `codeparity.cjs`. The launcher forwards arguments, standard streams, exit status and signals to the native executable. It downloads no model weights itself.
