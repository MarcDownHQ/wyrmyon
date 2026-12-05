---
name: release
description: Cut a wyrmyon release, the whole shebang - docs sweep (CHANGELOG, README, brain, wire identifiers), then the version bump, gate, commit, annotated tag and push, then watch the Release workflow until the GitHub release and its packages are out. Use when the user says "cut a release", "release", "tag vX.Y.Z", or "the whole release shebang".
---

# Release shebang

Everything between "the code is on master" and "users can install it". Pushing
the tag is what builds and publishes the release, so there is no undo once
step 3 runs: a bad tag means a new patch release.

## 0. What a release publishes

The GitHub release only: archives for six targets, .deb, .rpm and Arch
packages, the rendered PKGBUILDs, MSIs and `SHA256SUMS` from the workflow,
then the Android APKs and `SHA256SUMS.android` from step 4b; the install scripts
are read from `master`. PyPI, Homebrew and the AUR are deferred (ROADMAP,
Later). The pipeline is in `brain/architecture/distribution.md`; pull
requests that touch packaging already ran all of it but the publishing.

## 1. Pre-flight

- On `master`, working tree clean, level with `origin/master` (GitHub).
  Stash unrelated dirty files and restore them afterwards.
- Anything still on a feature branch is not in this release: finish it first
  (the **feature-treatment** skill) or leave it out on purpose.
- Last version: `git describe --tags --abbrev=0` (tags are `vX.Y.Z`; before the
  first release there is none). Pick the next semver: minor for a new command,
  transport or user-visible behaviour, patch for fix-only. While on 0.x, a
  change that breaks talking to older wyrmyon peers is a minor bump that says
  so in the changelog.

## 2. Docs sweep (review against `git diff v<last>..HEAD`)

- **CHANGELOG.md `[Unreleased]`** covers every user-visible change since the
  last tag. Entries are added per branch, so this is a completeness check
  against `git log v<last>..HEAD --oneline`. That section becomes the release
  notes verbatim.
- **README.md**: usage, install commands, the status line.
- **brain/**: every doc a change made wrong is fixed (the **brain** skill has
  the checklist). The features and architecture indexes list what shipped.
- **Wire identifiers**: `git diff v<last>..HEAD` touching the `app_versions`
  key, `iroh-v1`, the ALPN or the HKDF labels needs a changelog line on
  compatibility with older peers.
- **Dependencies**: `git diff v<last>..HEAD -- '*Cargo.toml'`. A new dependency
  must build on every release target (anything linking C is the risk).
- Commit the sweep as `[master] docs(release): ...`.

## 3. Cut it

```bash
scripts/release.sh <x.y.z> --dry-run   # shows the changelog section it will release
scripts/release.sh <x.y.z>
```

It refuses unless on a clean `master` level with `origin/master`, with
something under `[Unreleased]` and no `v<x.y.z>` tag yet. It moves
`[Unreleased]` into `## [x.y.z] - <UTC date>`, sets the workspace version
(and `Cargo.lock`) and the PKGBUILDs' `pkgver`, runs the gate, checks `wyrm --version` prints
`wyrmyon x.y.z`, then commits `[master] chore(release): x.y.z`, creates the
annotated tag `vx.y.z` and pushes both to `origin`; a failed gate undoes the
bump. The GitHub mirror syncs on commit; confirm the tag reached GitHub
(`gh api repos/MarcDownHQ/wyrmyon/git/refs/tags/vx.y.z`) before watching for the
workflow.

## 4. Watch the Release workflow

```bash
run=$(gh run list -R MarcDownHQ/wyrmyon --workflow Release --event push --branch v<x.y.z> --limit 1 --json databaseId --jq '.[0].databaseId')
gh run watch "$run" -R MarcDownHQ/wyrmyon --exit-status
gh release view v<x.y.z> -R MarcDownHQ/wyrmyon --json assets --jq '.assets[].name'
```

Read a failing job with `gh run view "$run" --log-failed`. A re-run executes
the workflow files and the code at the tag, so it only helps with a transient
failure (a runner, the network): `gh run rerun "$run" --failed`. Anything
else is fixed on `master` and shipped as the next patch release; never move
or reuse a tag. The release job runs last, after every package was installed
and checked, so a failed run leaves nothing public: the dead tag just stays
unreleased.

## 4b. Attach the Android APKs

Once the release exists, on the machine with the app's keystore
(`apps/mobile/android/key.properties`), from the tag:

```bash
git switch --detach v<x.y.z>
mise run apk-release     # signed, one per ABI; refuses without the keystore
mise run apk-publish     # refuses debug-signed or wrongly versioned APKs
git switch master
gh release view v<x.y.z> -R MarcDownHQ/wyrmyon --json assets --jq '.assets[].name' | grep android
```

## 5. Verify it installs

```bash
h=$(mktemp -d); curl -fsSL https://raw.githubusercontent.com/MarcDownHQ/wyrmyon/master/scripts/install.sh \
  | HOME=$h sh -s -- --version v<x.y.z> && "$h/.local/bin/wyrm" --version; rm -rf "${h:?}"
```

## Done when

The tag is pushed, the GitHub release has its archives, packages and APKs, a
throwaway install reports the new version, and `CHANGELOG.md` has a dated
section for it. Report the version and the release URL.
