# Release CodeParity

The [test workflow](workflows/test.yml) checks pushes and pull requests. It runs Rust formatting, Clippy, offline Rust tests, generated CLI and MCP tests, and an offline installation exercise. Local model files and the research corpus stay outside CI.

## Prepare a version

1. Choose a version such as `0.1.1`. Update the package version in `Cargo.toml`, refresh `Cargo.lock` with `cargo check --offline` and review the lockfile diff.
2. Add a `## v<version>` section to [CHANGELOG.md](../CHANGELOG.md). Describe the user-visible changes, compatibility requirements and migration steps.
3. Run `bash scripts/test.sh --quick`, `bash eval/test.sh` and `bash scripts/release/test.sh` after `cargo fetch --locked`. Use Node.js 20+, npm and Python 3.14. The release exercise substitutes local files for network downloads and discards its test archive.
4. Push the reviewed commit. The workflows must be on the default branch for manual dispatch. The draft job needs release write access and permission to create GitHub artifact attestations. The publication job uses read access and npm trusted publishing.

## Draft and publish

In **Actions → Draft release → Run workflow**, select the reviewed branch and enter the version without `v`. The [draft workflow](workflows/draft-release.yml) checks the version, requires one nonempty changelog section, repeats the tests and builds all six native binaries. It checks each relocated binary, verifies the checksums, packages the npm launcher, checks that npm has not published the version and signs provenance for the assets.

Check the draft's target SHA, notes, six binaries, six SHA-256 files, two installers and npm archive before publication. Publish the complete draft as the latest stable release in the GitHub UI. Publication triggers the [release workflow](workflows/release.yml). It verifies the tagged source, the draft workflow's attestations for the installers and npm archive, and every binary and checksum against the signed archive. Wait for npm publication before announcing.

To verify a downloaded binary with the [GitHub CLI](https://cli.github.com/manual/gh_attestation_verify), supply the tested commit SHA and the appropriate filename.

```sh
gh attestation verify codeparity-linux-x64 --repo techtheist/codeparity \
  --signer-workflow techtheist/codeparity/.github/workflows/draft-release.yml \
  --source-digest "$TESTED_SHA" --deny-self-hosted-runners
```

[GitHub artifact attestations](https://github.com/actions/attest) sign build provenance. The direct installers check checksums on the same release. Native OS code signing and notarization require separate credentials. Linux builds use Ubuntu 24.04 with glibc. Test a clean installation on each supported platform before advertising compatibility.

## Configure npm once

As a maintainer signed in to npm, authorize this repository's [release workflow](workflows/release.yml) before publishing the next GitHub release. Use a current npm CLI and approve the prompt with two-factor authentication.

```sh
npm trust github codeparity --repo techtheist/codeparity --file release.yml --allow-publish
npm trust list codeparity
```

If the publisher already exists, verify it allows direct publishing. The equivalent [npm trusted publisher](https://docs.npmjs.com/trusted-publishers/) settings are GitHub Actions, owner `techtheist`, repository `codeparity`, workflow filename `release.yml`, no environment and permission to run `npm publish`. No npm token or GitHub secret is needed.

## Automatic npm publication

Only the published release event runs `publish-npm`. The job uses GitHub OIDC and publishes with provenance. It verifies that the tag is still the latest GitHub release and checks the uploaded tarball's signed provenance, package name, version and repository before publishing it to npm as `latest`. The launcher downloads the binary for that exact version and verifies it against the hashes in the tarball.

Check both commands report the expected version.

```sh
npm view codeparity@latest version
npx --yes codeparity@latest --version
```

## Retry a release

- Before publication, retry failed build jobs. If an upload left an incomplete draft, inspect and remove that draft before running the draft workflow again. Never publish a partial set.
- If npm authorization failed, correct the trusted publisher settings and re-run the failed publication job. It only verifies and publishes the existing assets.
- If npm already shows the version, verify installation. Leave published assets intact and choose a new version for changes.
