#!/bin/bash
# Build what a release consists of, in build/release: MacControl.app for Apple
# silicon as a zip, and its checksum. The version is the one in Cargo.toml.
# The same on a developer's Mac as in .github/workflows/release.yml.
#
#   MACREMOTE_SIGN_IDENTITY=-   sign without a certificate
set -euo pipefail
source "$(dirname "$0")/common.sh"

if [[ -z "${CI:-}" ]]; then
  # Messages of a panic name source files; leave the builder's home out.
  export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$ROOT=. --remap-path-prefix=$HOME=~"
fi
"$ROOT/scripts/bundle-viewer.sh"

out="$ROOT/build/release"
name="MacControl-$VERSION-arm64.zip"
rm -rf "$out"
mkdir -p "$out"
# ditto keeps the signature; zip would not keep all of it.
ditto -c -k --keepParent "$VIEWER_APP" "$out/$name"
# What users will unpack, not what it was made from.
unpacked="$(mktemp -d)"
trap 'rm -rf "$unpacked"' EXIT
ditto -x -k "$out/$name" "$unpacked"
check_viewer_app "$unpacked/$(basename "$VIEWER_APP")"
(cd "$out" && shasum -a 256 "$name" >"$name.sha256")
echo "release $VERSION: $out/$name"
