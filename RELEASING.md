# Releasing adrs

This document describes the automated release flow for adrs maintainers,
how to verify a complete release, and how to recover from failures.

## Automated release flow

Releases are fully automated via two tools:

1. **release-plz** -- opens a "Release PR" on every push to `main` that bumps
   `Cargo.toml` versions and updates each crate's `CHANGELOG.md`
   (`crates/adrs/CHANGELOG.md`, `crates/adrs-core/CHANGELOG.md`) based on
   conventional commits. The root `CHANGELOG.md` is just a pointer to those
   two files and is not updated by release-plz. Merging that PR triggers
   step 2.

2. **cargo-dist** -- when `release-plz` merges its PR it also pushes a version
   tag (e.g. `v0.7.4`). The tag triggers `.github/workflows/release.yml`, which
   uses `cargo-dist` to build all platform artifacts, upload them, and publish
   the GitHub Release. BrewTestBot then bumps the homebrew-core formula.

### End-to-end flow

```
push commits to main
  -> release-plz runs (release-plz.yml)
  -> release-plz opens/updates a "Release PR"

maintainer merges the Release PR
  -> release-plz pushes a version tag (requires COMMITTER_TOKEN)
  -> release.yml, docker.yml and book.yml trigger on the tag

release.yml jobs:
  plan          -- runs `dist plan` (computes targets/manifest; does NOT create
                   the release)
  build-local-artifacts  -- builds per-platform binaries (5 targets)
  build-global-artifacts -- builds installers (shell, powershell) and checksums
  host          -- uploads artifacts and creates the GitHub Release ONCE, with all
                   artifacts attached. Sole release creator. Idempotent: a re-run
                   uploads to the existing release instead of failing (#283).
  verify-release -- confirms the published release has its full asset set + a valid
                   checksum; re-drafts and fails if incomplete (#285)
  attest        -- runs after verify-release. Attests the files this run built
                   (the same bytes host uploaded). Read-only contents access.
  sign-packslip -- runs after verify-release. Signs packslip.sigstore.json for
                   the archives (https://packslip.dev). Read-only contents
                   access and no attestations permission.
  publish-packslip -- uploads packslip.sigstore.json to the release
  verify-attestations -- confirms the bundle is on the release and all five archives
                   carry this workflow's attestation for the tag; fails
                   without drafting
  announce      -- no-op placeholder; runs only after verify-release and
                   verify-attestations succeed
  cleanup-on-failure -- drafts the release if any build OR host job fails
                   (#242, #281). A packslip failure leaves the release public
                   without a bundle and skips announce; re-run the failed jobs.
```

Note: a CI/workflow-only change merged to `main` does NOT trigger a release
(release-plz only cuts a release for crate version bumps, #287). To validate a
pipeline change end-to-end, bundle it with a crate change, or push the next
version normally -- the fixed workflow runs on the next tag.

### Releasing a different version

release-plz publishes on every push to `main`: any crate version in
`Cargo.toml` that is not yet on crates.io is published and tagged at once.
So never bump `[workspace.package] version` on `main` to steer a release.
v0.14.0 went out that way, before the Release PR and its changelog merged.

To release a different version than the Release PR proposes (for example a
minor instead of a patch), change it on the Release PR's own branch:

```sh
git fetch origin <release-plz-branch>
git checkout <release-plz-branch>
release-plz set-version 0.15.0   # workspace version, Cargo.lock and changelog headings
git commit -am "chore: release v0.15.0"
git push
```

A commit that is not from a bot makes release-plz close that PR and open a
new one on the next push to `main`, so merge the edited PR before anything
else lands.

### Target platforms

cargo-dist builds for five targets (configured in `dist-workspace.toml`):

- `aarch64-apple-darwin` (Apple Silicon Mac)
- `x86_64-apple-darwin` (Intel Mac)
- `aarch64-unknown-linux-gnu` (Linux ARM64)
- `x86_64-unknown-linux-gnu` (Linux x86-64)
- `x86_64-pc-windows-msvc` (Windows x86-64)

## Changelog classification

`cliff.toml` puts commits with a conventional-commit `!` marker or a
`BREAKING CHANGE:` footer under Breaking Changes and prefixes each entry
with `**BREAKING:**`. Breaking commits are protected from skip rules,
including dependency bumps.

Non-breaking commits with an explicit `(security)` scope, such as
`fix(security): reject unsafe paths` (case insensitive), or whose subject
or body contains an advisory identifier starting with
`RUSTSEC-`, `CVE-`, or `GHSA-`, appear under Security. These rules run before
generic fix rules and dependency skip rules. Routine `chore(deps)` and
`chore(deps-dev)` bumps remain omitted. Security fixes that also break the
API appear under Breaking Changes.

release-plz builds each crate's changelog from commits that touch that crate's
directory. Commits that only change the workspace-root `Cargo.toml` and
`Cargo.lock` are absent from both crate changelogs, even when the Security
parser matches. A repository-wide preview does not reveal this omission.

Before merging a changelog configuration change, preview each crate with
git-cliff 2.x. Use each crate's published tag as the range baseline:

```bash
# Preview a specific release range without changing the changelog files:
git cliff v0.12.1..HEAD --tag v0.13.0 --include-path 'crates/adrs/**'
git cliff adrs-core-v0.12.1..HEAD --tag adrs-core-v0.13.0 --include-path 'crates/adrs-core/**'
```

Check that breaking commits are marked and that dependency security fixes
appear by name. release-plz regenerates its release PR after the corrected
configuration reaches `main`. Review the regenerated per-crate changelogs
before merging that PR.

### Root-only security fixes

A security fix that changes only the workspace-root `Cargo.toml` or
`Cargo.lock` needs a hand-written entry in each crate that ships the changed
dependency. Add it on `main`, not on the release PR branch:

1. In each affected crate's `CHANGELOG.md`, add a `### Security` entry under
   `## [Unreleased]` that names the advisory ID and the fix. Create the
   `## [Unreleased]` heading below the file header if it is missing.
2. Commit the entry as `docs(changelog): ...`. `cliff.toml` skips those
   commits, so the entry is not listed a second time.

release-plz keeps the `## [Unreleased]` heading and inserts each new release
section after it, so the hand-written entries end up in the next release
section and survive every regeneration of the release PR. Commits pushed to
the release PR branch do not survive: when the branch has a commit from
someone other than the release-plz bot, release-plz closes that PR on the next
push to `main` and opens a new one without the commit.

The `Changelog (root-only security fixes)` CI job runs
`.github/scripts/check-root-security-changelog.py`. For each crate it checks
the commits since the crate's last release tag that name an advisory
(`RUSTSEC-`, `CVE-`, `GHSA-`) or use the `security` scope, touch no crate
directory, and change a locked version or `[workspace.dependencies]` entry the
crate depends on outside dev-dependencies. It fails when the crate's
`CHANGELOG.md` does not contain each advisory ID the commit names (or, for a
commit that names none, its subject). Routine dependency bumps name no
advisory, so they need no entry and stay out of the changelogs. Run it locally
with:

```bash
python3 .github/scripts/check-root-security-changelog.py
```

A security fix that touches a crate directory is listed in that crate's
changelog by `cliff.toml`. The check does not require another crate that
depends on it to repeat the entry.

To preview the release PR's changelogs, including `## [Unreleased]` entries,
run `release-plz update` in a scratch clone and read the crate changelogs:

```bash
git clone --quiet . /tmp/adrs-preview && cd /tmp/adrs-preview
release-plz update
git diff -- crates/*/CHANGELOG.md
```

## Verifying a complete release

A complete release produces the following artifacts attached to the GitHub Release:

- Five platform archives (one per target above), unversioned names: `adrs-<target>.tar.xz`
  for the four Linux/macOS targets, `adrs-x86_64-pc-windows-msvc.zip` for Windows
- One SHA256 checksum file per archive: `<archive-name>.sha256`
- A combined checksum file: `sha256.sum`
- Shell installer: `adrs-installer.sh`
- PowerShell installer: `adrs-installer.ps1`
- Source archive and checksum: `source.tar.gz`, `source.tar.gz.sha256`
- `dist-manifest.json`: the dist manifest for the release

Homebrew is handled outside this pipeline: adrs lives in homebrew-core
(Homebrew/homebrew-core#290715). BrewTestBot picks up new GitHub releases
automatically (v0.9.0 was bumped within about five hours); if a bump does not
appear, run `brew bump-formula-pr adrs`. The old personal tap redirects to
homebrew-core via `tap_migrations.json` in `joshrotenberg/homebrew-brew`.

To verify:

```bash
# Check the GitHub Release page
gh release view v<VERSION> --repo joshrotenberg/adrs

# List all attached assets
gh release view v<VERSION> --repo joshrotenberg/adrs --json assets --jq '[.assets[].name] | sort'

# Verify the homebrew-core formula was autobumped (may take a few hours)
gh api 'repos/Homebrew/homebrew-core/commits?path=Formula/a/adrs.rb&per_page=1' --jq '.[0].commit.message'
```

`verify-release` (`.github/workflows/release.yml`) fails the release if there
are fewer than 14 assets (5 archives + 5 checksums + 2 installers +
`sha256.sum` + `dist-manifest.json`). A typical release has 17 assets, once
the source archive, its checksum and `packslip.sigstore.json` are included.
(Releases up to v0.9.0 also attached `adrs.rb`; the formula moved to
homebrew-core.)

`verify-attestations` fails if `packslip.sigstore.json` is missing, if the release
does not have exactly five archives, or if any archive lacks an attestation
from `release.yml` for that tag. It does not re-check the bundle's signature;
the packslip action does that before upload. It never drafts the release, because
the release is complete without the bundle and attestations. Re-run it after a Sigstore or API outage.

To check provenance and the packslip by hand:

```bash
gh attestation verify adrs-x86_64-unknown-linux-gnu.tar.xz --repo joshrotenberg/adrs \
  --signer-workflow joshrotenberg/adrs/.github/workflows/release.yml \
  --source-ref refs/tags/v<VERSION>
packslip verify packslip.sigstore.json --artifact adrs-x86_64-unknown-linux-gnu.tar.xz
```

## Required secrets

The release workflow requires two secrets configured in the repository settings:

| Secret | Purpose |
|--------|---------|
| `COMMITTER_TOKEN` | A GitHub PAT with `repo` scope. Used by release-plz to push the version tag (GITHUB_TOKEN actions don't trigger other workflows). |
| `CARGO_REGISTRY_TOKEN` | An API token from crates.io. Used by release-plz to publish updated crates (`adrs-core` and `adrs`) to crates.io. |

Both secrets must be set at `https://github.com/joshrotenberg/adrs/settings/secrets/actions`.

## Recovery: incomplete release (missing artifacts)

If the release workflow fails mid-run, the `cleanup-on-failure` job converts the
GitHub Release to a draft so an incomplete release is never publicly visible (it
fires on any build OR host failure). The `verify-release` job additionally
re-drafts and fails if the published release is missing assets. See #242, #281, #285.

To recover:

1. Investigate the failed job in the Actions tab.
2. Fix the root cause (e.g. a dependency issue, a flaky runner).
3. Re-run the failed jobs from the Actions UI ("Re-run failed jobs"). The
   "Create GitHub Release" step is idempotent (#283): a re-run uploads artifacts
   to the existing/drafted release and un-drafts it, instead of failing with
   "a release with the same tag name already exists".

   If `verify-release` is the job that failed, re-run the `host` job instead.
   `verify-release` re-drafts the release when it fails, and only `host`
   publishes it. "Re-run failed jobs" skips `host`, so `verify-release` can pass
   while the release stays a draft. Re-running `host` also re-runs the jobs
   after it.
4. Once all jobs pass (including `verify-release` and `verify-attestations`),
   confirm the release artifacts. `verify-attestations` reads the release with a
   read-only token, which cannot see a draft, so it only passes once the
   release is published.

If a re-run fails with `HTTP 403: Resource not accessible by integration`, the
re-run got a restricted `GITHUB_TOKEN` (a known GitHub re-run quirk). Recover
manually with your own `gh` auth instead: download the run's built artifacts and
attach the same files `host` does.

```bash
# Collect the release files, without the per-job manifests
gh run download <run-id> --repo joshrotenberg/adrs -p 'artifacts-*' -D /tmp/rel
cd /tmp/rel && mkdir release
find artifacts-* -type f ! -name '*-dist-manifest.json' -exec cp {} release/ \;
ls release | wc -l  # 16

# If the release does not exist yet:
gh release create v<VERSION> --repo joshrotenberg/adrs --verify-tag \
  --title "adrs <VERSION>" --notes-file <notes> release/*

# If a (drafted) release already exists:
gh release upload v<VERSION> --repo joshrotenberg/adrs --clobber release/*
gh release edit v<VERSION> --repo joshrotenberg/adrs --draft=false
```

A release attached by hand gets no attestations or bundle. Re-running the
signing jobs alone cannot add them: they need `verify-release`, which runs
only after `host` succeeds. Once the 403 clears, use "Re-run failed jobs".
`host` re-uploads this run's files with `--clobber` (the same bytes, because
the build jobs do not re-run), and `verify-release`, `attest`, `sign-packslip`,
`publish-packslip` and `verify-attestations` run after it. Do not use
"Re-run all jobs": it rebuilds the archives and replaces the published files
and checksums.

If you need to delete and recreate a broken release entirely:

```bash
# Delete the broken release (keeps the tag)
gh release delete v<VERSION> --repo joshrotenberg/adrs --yes

# Optionally delete the tag if you need to re-tag
git push --delete origin v<VERSION>

# Then re-push the tag to re-trigger the release workflow
git tag v<VERSION> <commit-sha>
git push origin v<VERSION>
```

## Recovery: stuck release-plz PR

release-plz opens a single "Release PR" per workspace version. It updates
the PR in place on each push to `main`. Common issues:

### PR not opening or not updating

- Check the `release-plz.yml` workflow run logs for errors.
- Verify the `COMMITTER_TOKEN` secret is set and not expired.
- Check that `CARGO_REGISTRY_TOKEN` is valid (release-plz validates it on dry-run).

### PR has a merge conflict

release-plz manages `Cargo.toml` version fields and the per-crate
`CHANGELOG.md` files. If another PR touching those files merges while the
release-plz PR is open, close the release-plz PR and let release-plz open a
fresh one on the next push to `main` (or trigger `release-plz.yml` via
`workflow_dispatch`).

### Clippy or CI failure blocking the release PR

The release PR goes through the same CI checks as any other PR. If CI is
red, fix the issue in a separate PR, merge it to `main`, and then let
release-plz update its PR (or close and re-open it via `workflow_dispatch`).

See issue #221 (clippy 1.96 fix) and PR #212 for a real example of a blocked
release PR and its resolution.

### Manual version bump (skip release-plz)

If you need to release without release-plz (e.g. emergency patch):

1. Update `version` in the workspace root `Cargo.toml`: `[workspace.package] version` and the `adrs-core` entry in `[workspace.dependencies]`. The crates inherit the version with `version.workspace = true`.
2. Update the per-crate `CHANGELOG.md` files manually (`crates/adrs/CHANGELOG.md`,
   `crates/adrs-core/CHANGELOG.md`).
3. Commit and push to `main`.
4. Push the tag manually:

   ```bash
   git tag v<VERSION>
   git push origin v<VERSION>
   ```

5. Monitor the release workflow.
