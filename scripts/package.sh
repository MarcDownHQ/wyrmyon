#!/usr/bin/env bash
# Usage: scripts/package.sh <target> <x.y.z>
#
# Packages the wyrmyon binary cargo built for <target>
# (target/<target>/release) into target/dist: an archive for every target, and
# on Linux a .deb and an .rpm (needs nfpm on PATH). The archive holds the
# binary under both its names, the man pages, the shell completions, the
# README, the changelog and the licence.
#
# WYRMYON_XTASK names an already built xtask to run instead of compiling one.

set -euo pipefail

target="${1:-}"
version="${2:-}"
if [[ -z $target || ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+].*)?$ ]]; then
  echo "usage: scripts/package.sh <target> <x.y.z>" >&2
  exit 2
fi

cd "$(dirname "$(readlink -f "$0")")/.."

bin="target/$target/release"
name="wyrmyon-v$version-$target"
stage="target/stage/$name"
dist="target/dist"

exe=""
[[ $target == *windows* ]] && exe=".exe"
if [[ ! -f $bin/wyrmyon$exe ]]; then
  echo "package: $bin/wyrmyon$exe is missing: build it first" >&2
  exit 1
fi

rm -rf "$stage"
mkdir -p "$stage" "$dist"
if [[ -n ${WYRMYON_XTASK:-} ]]; then
  "$WYRMYON_XTASK" assets "$stage"
else
  cargo run -q --locked -p wyrmyon-xtask -- assets "$stage"
fi
cp README.md CHANGELOG.md LICENSE "$stage/"
cp "$bin/wyrmyon$exe" "$stage/"
if [[ -n $exe ]]; then
  cp "$bin/wyrmyon$exe" "$stage/wyrm$exe"
else
  ln -s wyrmyon "$stage/wyrm"
fi

case "$target" in
*windows*)
  rm -f "$dist/$name.zip"
  (cd target/stage && 7z a -tzip -bso0 -bsp0 "../dist/$name.zip" "$name")
  ;;
*)
  tar -czf "$dist/$name.tar.gz" -C target/stage "$name"
  ;;
esac

if [[ $target == *linux* ]]; then
  case "$target" in
  x86_64-*) arch=amd64 ;;
  aarch64-*) arch=arm64 ;;
  *)
    echo "package: no package architecture for $target" >&2
    exit 1
    ;;
  esac
  root="$PWD"
  rm -rf "$stage/man-gz"
  cp -R "$stage/man" "$stage/man-gz"
  gzip -9n "$stage"/man-gz/*.1
  for format in deb rpm; do
    (cd "$stage" && ARCH="$arch" VERSION="$version" \
      nfpm package --config "$root/packaging/nfpm.yaml" --packager "$format" --target "$root/$dist/")
  done
fi

rm -rf "$stage/man-gz"
ls -l "$dist"
