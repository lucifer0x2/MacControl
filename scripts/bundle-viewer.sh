#!/bin/bash
# Build MacControl.app: the viewer, with two helpers inside it. One is the host
# (bundle-host.sh builds all programs), which the viewer installs when the user
# lets their Mac be controlled for the first time. The other shows a remote
# window; the viewer opens it once for every window.
set -euo pipefail
source "$(dirname "$0")/common.sh"

"$ROOT/scripts/bundle-host.sh"
make_app "$VIEWER_APP" "$ROOT/scripts/viewer/Info.plist" "$ROOT/target/release/macremote-viewer"
cp "$ICON" "$VIEWER_APP/Contents/Resources/"
mkdir -p "$VIEWER_APP/$HELPERS"
ditto "$APP" "$VIEWER_APP/$HELPERS/MacRemoteHost.app"
window="$VIEWER_APP/$HELPERS/MacControlWindow.app"
make_app "$window" "$ROOT/scripts/window/Info.plist" "$ROOT/target/release/macremote-window"
cp "$ICON" "$window/Contents/Resources/"
# From the inside out: the outer signature covers the inner ones.
sign_app "$window"
sign_app "$VIEWER_APP"
check_viewer_app "$VIEWER_APP"
echo "bundled and signed: $VIEWER_APP"
