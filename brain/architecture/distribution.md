# Distribution

## CI

The toolchain is pinned: `rust-toolchain.toml` for CI (rustup on the runners
honours it) and `.mise.toml` for local work, both on the same version with
clippy and rustfmt, so a lint new in one release never fails CI only. Bump
both together, with `crates/mobile/rust-toolchain.toml`, which the app's
build hook reads ([mobile.md](mobile.md)).

`.github/workflows/ci.yml` runs on pull requests and pushes to `master`, on
x86_64 and aarch64 Linux, aarch64 macOS and x86_64 Windows: clippy with
`-D warnings` (pedantic, from `[workspace.lints]`) and the tests through
`cargo nextest run`, all `--locked`, with the dependencies cached by
`Swatinem/rust-cache` and debug info off. On x86_64 Linux the tests run under
`scripts/coverage.sh --check` instead: line coverage under 98% fails the build
([testing.md](testing.md)). Coverage is measured on Linux, so code behind
`#[cfg(not(unix))]` is built and tested by the Windows job but never counted.
A `lint` job runs `cargo fmt --all --check` and shellchecks `scripts/*.sh`.
`android-test` analyzes and tests the Flutter app and `android-apk` builds its
arm64 APK ([mobile.md](mobile.md)); `wheel` builds the manylinux wheel in
debug, through sccache. The app's release APKs, signed with its release key,
come from `mise run apk-release`, which refuses to build without that key.
The key never leaves the machine that holds it, so the APKs are built and
attached there: `mise run apk-publish` checks each is release-signed and of
the app's version, then uploads them as `wyrmyon-X.Y.Z-android-<abi>.apk`
with `SHA256SUMS.android` to the GitHub release the workflow made.
`scripts/release.sh` sets the app's version to the release's, its build
number `major * 10000 + minor * 100 + patch`, so each ABI's version code
(`abi * 1000 + build`) grows from one release to the next.

The repository lives on GitHub (`github.com/MarcDownHQ/wyrmyon`), where CI and
releases run on GitHub-hosted runners. Forgejo (`git.arzaroth.com/Arzaroth/wyrmyon`)
keeps a read-only pull mirror with Actions off.

## Platforms

Releases target x86_64 and aarch64 on Linux (static musl), macOS and Windows.
The Linux binaries are statically linked against musl, so one binary runs on
any distribution, old glibc ones and Alpine included. The x86_64 one runs on
any x86-64 CPU: Rust targets the x86-64 baseline, and the C its dependencies
build (ring, blake3) is held to it too (see the release workflow below). The code is the same
everywhere except:

- File modes: Unix keeps the permission bits of sent files and applies the
  received ones; elsewhere a file is sent as `0o644` (`0o444` if read-only)
  and received with the platform's defaults.
- The partial-transfer cache: `%LOCALAPPDATA%\wyrmyon\partial` on Windows
  ([features/resume.md](../features/resume.md)).
- Received names: on Windows a file or zip entry name Windows cannot hold is
  refused ([features/files.md](../features/files.md)).
- `ssh invite --user` is refused off Unix, and the musl binaries' lookup
  generally misses LDAP accounts
  ([features/wormhole-shim.md](../features/wormhole-shim.md)).
- Tests that need a pty, Unix permissions, symlinks or the Python servers
  (the interop suite) run on Unix only ([testing.md](testing.md)).

## Release artefacts

| Artefact | For | Built by |
| --- | --- | --- |
| `wyrmyon-vX.Y.Z-<target>.tar.gz` (`.zip` on Windows) | every target | `scripts/package.sh` |
| `wyrmyon_X.Y.Z_{amd64,arm64}.deb`, `wyrmyon-X.Y.Z-1.{x86_64,aarch64}.rpm` | Debian, Ubuntu, Fedora, RHEL, openSUSE... | nfpm, `packaging/nfpm.yaml` |
| `wyrmyon-bin-X.Y.Z-1-{x86_64,aarch64}.pkg.tar.zst` | Arch (`pacman -U` on the downloaded file) | makepkg, `packaging/arch/wyrmyon-bin` |
| `wyrmyon-vX.Y.Z-pkgbuild.tar.gz` | the AUR, later | `scripts/arch.sh` |
| `wyrmyon-vX.Y.Z-<target>.msi` | Windows x64 and arm64 | WiX 5, `packaging/windows/wyrmyon.wxs` |
| `SHA256SUMS` | the install scripts, anyone checking | the workflow |
| `wyrmyon-X.Y.Z-android-{arm64-v8a,armeabi-v7a,x86_64}.apk`, `SHA256SUMS.android` | Android 10 and newer | `mise run apk-release` and `apk-publish`, on the keystore's machine |

Every archive and Linux package carries both binaries, a man page per binary
and subcommand, and bash, zsh and fish completions (PowerShell and elvish in
the archives too), generated from the clap definition by
`cargo run -p wyrmyon-xtask -- assets DIR`; the MSI holds the binaries, the
README and the licence. The .deb and .rpm get the man pages gzipped, and the
licence where each expects it (`/usr/share/doc/wyrmyon/copyright`,
`/usr/share/licenses/wyrmyon/LICENSE`). `wyrm` is a symlink to `wyrmyon`
everywhere but Windows, where it is a second copy. The packages put the man
pages and completions where each distribution looks for them (zsh's are in
`vendor-completions` on Debian, `site-functions` elsewhere).

The release key (ed25519, fingerprint `D399CF355EE4767B49F8C76E76B59B8342D88151`, public half in
`packaging/wyrmyon.asc` and attached to each release as
`wyrmyon-release-key.asc`) signs what a package manager can check: the
`checksums` job signs the RPMs in place (`rpmsign`), writes a binary
`<pkg>.sig` beside each Arch package, then sums everything and signs
`SHA256SUMS` into `SHA256SUMS.asc`. The private key and its passphrase are
the `WYRMYON_GPG_KEY` and `WYRMYON_GPG_PASSPHRASE` secrets; the job checks
the imported key against the fingerprint pinned in the workflow, fails a tag
release without them, and leaves a pull request's artefacts unsigned when
they are absent. `verify-linux` checks `SHA256SUMS.asc` with gpg, the RPM with
`rpm -K` on Fedora and each `.sig` with `pacman-key --verify` on Arch. With
the key trusted (`pacman-key --add`, `--lsign-key`), `pacman -U` takes the
package's URL, since it fetches `<url>.sig` beside it. The .deb is not signed:
apt does not check a local package's signature. The key itself is kept
outside the repository, in the maintainer's `~/.config/wyrm`.

The Arch side has two PKGBUILDs: `wyrmyon` builds from the release's source
tarball (with `!lto`: makepkg's LTO flags turn ring's C objects into GCC
bitcode that Rust's lld cannot link), `wyrmyon-bin` repackages the musl
tarballs. The committed copies keep `sha256sums=('SKIP')`, since a PKGBUILD
cannot checksum the tarball it lives in; the release attaches rendered copies
with real sums and their `.SRCINFO`, ready for the AUR, and the `-bin`
packages built from them.

On Windows the emblem is the binaries' icon: `crates/cli/build.rs` compiles
`assets/wyrmyon.ico` (16 to 256 px, built by `scripts/qr-logo.py`) into
`wyrmyon.exe` and `wyrm.exe` with `winresource` when the target is Windows,
and the MSI shows it in Installed apps (`ARPPRODUCTICON`).

The MSI is per-user and unsigned (SmartScreen warns): it installs into
`%LOCALAPPDATA%\Programs\wyrmyon`, the directory `install.ps1` uses, and adds
it to the user PATH, both undone on uninstall. It records its ProductCode
and install directory under `HKCU\Software\wyrmyon`, which is how `wyrm --update` tells an MSI
install from a scripted one in the same directory
([features/update.md](../features/update.md)).

macOS gets the tarballs and `install.sh`. A `.pkg` or `.dmg` would need a
Developer ID signature and notarization to open without a Gatekeeper
warning; a tarball fetched with curl carries no quarantine flag, so the
install script works unsigned.

## Install scripts

`scripts/install.sh` (Linux, macOS) and `scripts/install.ps1` (Windows) are
fetched from the repository and download the archive for the machine from the
latest release (or `--version` / `WYRMYON_VERSION`), checked against
`SHA256SUMS`. `install.sh` installs into `~/.local/bin` (or `--dir`), with the
man pages and completions under `~/.local/share` and `~/.config/fish`;
`install.ps1` into `%LOCALAPPDATA%\Programs\wyrmyon`, added to the user PATH.
`WYRMYON_DOWNLOAD_BASE` points both at another location, a directory or a
`file://` URL, which is how the workflow tests them. On Windows, a running
`wyrm.exe` is renamed aside rather than overwritten, and the PATH entry is
written to the registry as `REG_EXPAND_SZ` so the user's other `%VAR%`
entries survive. Both add a `wormhole` link to wyrmyon when no other
`wormhole` is on PATH; the packages and the MSI never ship one
([features/wormhole-shim.md](../features/wormhole-shim.md)).

A copy installed this way, or unpacked from an archive, updates itself with
`wyrm --update`, which reads the same assets: the archive for the machine's
target triple, binaries in its `wyrmyon-vX.Y.Z-<target>/` directory. The
packages are left to their package managers
([features/update.md](../features/update.md)).

## The release workflow

`.github/workflows/release.yml`, on a `vX.Y.Z` tag (or `workflow_dispatch`
for an existing tag):

1. **build**, per target on a native runner (x86_64 macOS is cross-built on
   the arm64 one and its tests run under Rosetta): checks the tag matches the workspace
   version, runs the tests for the target, builds `wyrmyon` alone (`wyrm` is
   the same program: a symlink, or a copy on Windows), checks `--version`, and
   runs `scripts/package.sh` with the xtask the tests built
   (`WYRMYON_XTASK`), then WiX on Windows. On x86_64 Linux the C
   code is compiled with `-march=x86-64` (`CFLAGS_x86_64_unknown_linux_musl`),
   since the Ubuntu 26.04 runner (amd64v3 packages) builds C for x86-64-v3,
   and the tests and the `--version` check run in release mode under
   `qemu-x86_64 -cpu qemu64`, a near-baseline CPU, so an instruction past it
   on a tested path fails them with SIGILL. The test executables are built
   without LTO, which would add some 20 minutes; the binary they start is the one that
   ships, LTO included (it runs on the runner's own CPU: qemu's user mode does
   not follow a child process). The arm64 macOS job then runs `install.sh` on
   its own archive and passes on that archive's checksum line: a separate job
   would wait for a second macOS runner, which GitHub sometimes never provides.
   On a pull request, arm64 macOS and x86_64 Windows skip the tests, which
   `ci.yml` runs there on the same pull request; a tag runs them here.
2. **arch-source** and **arch**, each in an `archlinux` container:
   `scripts/arch.sh source` against GitHub's tarball of the tag, alongside the
   builds, and `scripts/arch.sh bin` once the Linux archives exist.
3. **checksums**: `SHA256SUMS` over everything, refused unless it holds the
   exact line of the archive `install.sh` installed on macOS.
4. **verify**: the `.deb` on Debian 11, the `.rpm` on Fedora (after
   `rpm --import` of the release key, as a user must: from Fedora 45, rpm 6
   refuses a package it cannot check; an unsigned pull-request build goes
   in with `--nosignature`), the Arch
   package (x86_64, there is no arm64 Arch image), `install.sh` on Linux
   (macOS did it in step 1), `install.ps1` and an MSI install and uninstall on Windows, on both
   architectures where a runner exists.
5. **release**: a draft GitHub release with every file, its notes taken from
   the version's `CHANGELOG.md` section (refused if there is none), then
   published, so `releases/latest` never points at a half-uploaded release.

Pull requests that touch packaging run steps 1 to 4 (with the source PKGBUILD
built from `git archive HEAD`), so the pipeline is tested before a tag needs
it. One run per tag or pull request at a time: a newer push cancels a pull
request's older run. A failed tag run is fixed on `master` and shipped as the next patch: a
re-run builds the tag's own files.

`scripts/release.sh X.Y.Z` cuts a release: it dates the `[Unreleased]`
changelog section, bumps the version in the workspace and the PKGBUILDs, runs
the gate, checks `wyrm --version`, commits, tags and pushes master and the
tag atomically ([the release skill](../../.claude/skills/release/SKILL.md)).

## Not yet published

PyPI wheels, a Homebrew formula and the AUR. The PyPI groundwork stays:
`pyproject.toml` builds the wheels with **maturin** (`bindings = "bin"`), and
CI builds the x86_64 manylinux wheel on every pull request and checks it
carries both binaries; the publishing workflows were removed in commit
`7a0a02a` and need the trusted publisher registered under both workflow
names. The crates are not published to crates.io (`publish = false`) and
depend on each other by path only, so the version lives once, in the
workspace `Cargo.toml`. The package name is always `wyrmyon`; `wyrm` is taken
on crates.io and PyPI.

## Sources

- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)
- [.github/workflows/release.yml](../../.github/workflows/release.yml)
- [scripts/package.sh](../../scripts/package.sh)
- [scripts/arch.sh](../../scripts/arch.sh)
- [scripts/install.sh](../../scripts/install.sh)
- [scripts/install.ps1](../../scripts/install.ps1)
- [packaging/nfpm.yaml](../../packaging/nfpm.yaml)
- [packaging/arch/wyrmyon/PKGBUILD](../../packaging/arch/wyrmyon/PKGBUILD)
- [packaging/arch/wyrmyon-bin/PKGBUILD](../../packaging/arch/wyrmyon-bin/PKGBUILD)
- [packaging/windows/wyrmyon.wxs](../../packaging/windows/wyrmyon.wxs), [crates/cli/build.rs](../../crates/cli/build.rs)
- [crates/xtask/src/main.rs](../../crates/xtask/src/main.rs)
- [pyproject.toml](../../pyproject.toml)
- [scripts/release.sh](../../scripts/release.sh)
- [crates/cli/src/zipdir.rs](../../crates/cli/src/zipdir.rs)
- [rust-toolchain.toml](../../rust-toolchain.toml)
- [.mise.toml](../../.mise.toml)
- [Cargo.toml](../../Cargo.toml)
- [crates/cli/Cargo.toml](../../crates/cli/Cargo.toml)
