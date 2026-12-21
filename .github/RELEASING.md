# Release CodeParity

The [test workflow](workflows/test.yml) checks pushes and pull requests. It runs Rust formatting, Clippy, offline Rust tests, generated CLI and MCP tests, and an offline installation exercise. Local model files and the research corpus stay outside CI.

## Prepare a version

1. Choose a version such as `0.1.1`. Update the package version in `Cargo.toml`, refresh `Cargo.lock` with `cargo check --offline` and review the lockfile diff.
2. Add a `## v<version>` section to [CHANGELOG.md](../CHANGELOG.md). Describe the user-visible changes, compatibility requirements and migration steps.
3. Run `bash scripts/test.sh --quick`, `bash eval/test.sh` and `bash scripts/release/test.sh` after `cargo fetch --locked`. Use Node.js 20+, npm and Python 3.14. The release exercise substitutes local files for network downloads and discards its test archive.
4. Push the reviewed commit. The workflows must be on the default branch for manual dispatch. Confirm the repository permits Actions to write releases. This publish-then-build flow requires release assets to remain writable after publication. If immutable releases are enabled, move the build and upload before publication.

## Draft and publish

In **Actions → Draft release → Run workflow**, select the branch and enter the version without `v`. The [draft workflow](workflows/draft-release.yml) repeats the tests, checks the version and creates a draft targeting the tested SHA. It prepends the changelog section to GitHub's generated notes. Use a stable version in the form `MAJOR.MINOR.PATCH`.

Review the draft, target and notes under **Releases**. Publish the draft as the latest release in the GitHub UI. Publication triggers the [release workflow](workflows/release.yml). Wait for the full workflow, including npm publication, before announcing the release. The [Unix](../install.sh) and [Windows](../install.ps1) installers resolve the latest release once per run and fetch both the binary and its checksum from that tag.

The release workflow tests the tagged commit, builds on six native runners, checks each relocated binary and attaches the executables, SHA-256 files, both installers and one npm tarball. Linux uses Ubuntu 24.04 with glibc. Run a clean installation on each supported platform before advertising compatibility. There is no OS code signing or notarization configured. The installer checksums detect corruption and rely on the same GitHub release for their authenticity.

## Configure npm once

As a maintainer signed in to npm, authorize this repository's [release workflow](workflows/release.yml) before publishing the next GitHub release. Use a current npm CLI and approve the prompt with two-factor authentication.

```sh
npm trust github codeparity --repo techtheist/codeparity --file release.yml --allow-publish
npm trust list codeparity
```

If the publisher already exists, verify it allows direct publishing. The equivalent [npm trusted publisher](https://docs.npmjs.com/trusted-publishers/) settings are GitHub Actions, owner `techtheist`, repository `codeparity`, workflow filename `release.yml`, no environment and permission to run `npm publish`. No npm token or GitHub secret is needed.

## Automatic npm publication

Only the published release event runs `publish-npm`. The job uses GitHub OIDC and publishes with provenance. It verifies that the tag is still the latest GitHub release and checks the uploaded tarball's SHA-256 digest, package name, version and repository before publishing it to npm as `latest`. The launcher downloads the binary for that exact version and verifies it against the hashes in the tarball.

Check both commands report the expected version.

```sh
npm view codeparity@latest version
npx --yes codeparity@latest --version
```

## Retry a release

- If a job fails, use **Re-run failed jobs** on the original release run. If npm authorization failed, correct the trusted publisher settings first. Retrying just the publish job reuses the uploaded archive.
- If npm already shows the version, verify the installation and leave its binaries in place. The workflow refuses to overwrite assets pinned by a published npm version.
- **Actions → Release → Run workflow** rebuilds and uploads assets only for a version that has not reached npm. It skips npm publication. Rebuilding can change hashes, so a previous publish job cannot safely reuse a different archive. Use a new version for changes after publication.
