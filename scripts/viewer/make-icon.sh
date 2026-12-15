#!/bin/bash
# Draw MacControl's icon anew, after a change to
# crates/viewer/src/icon/artwork.rs. The result is tracked: building the app
# takes the file as it is.
#
#   scripts/viewer/make-icon.sh [FILE, by default scripts/viewer/MacControl.icns]
set -euo pipefail
source "$(dirname "$0")/../common.sh"

icon="${1:-$ROOT/scripts/viewer/MacControl.icns}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cargo run --quiet --locked --manifest-path "$ROOT/Cargo.toml" -p macremote-viewer --example draw-icon -- "$work/icon.iconset"
iconutil --convert icns --output "$icon" "$work/icon.iconset"
echo "drawn: $icon"
