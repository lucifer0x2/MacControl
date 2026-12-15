#!/bin/bash
# Build MacControl.app: the viewer, with the host inside it (bundle-host.sh
# builds both). The viewer installs
# that host when the user lets their Mac be controlled for the first time.
set -euo pipefail
source "$(dirname "$0")/common.sh"

"$ROOT/scripts/bundle-host.sh"
make_app "$VIEWER_APP" "$ROOT/scripts/viewer/Info.plist" "$ROOT/target/release/macremote-viewer"
cp "$ICON" "$VIEWER_APP/Contents/Resources/"
mkdir -p "$VIEWER_APP/Contents/Helpers"
ditto "$APP" "$VIEWER_APP/Contents/Helpers/MacRemoteHost.app"
# From the inside out: the outer signature covers the inner one.
sign_app "$VIEWER_APP"
codesign --verify --strict --deep "$VIEWER_APP"
echo "bundled and signed: $VIEWER_APP"
