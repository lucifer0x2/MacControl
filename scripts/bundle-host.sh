#!/bin/bash
# Build the host, wrap it in MacRemoteHost.app and sign it.
#
# The signature's designated requirement is "this bundle identifier, signed by
# this certificate", so the Screen Recording and Accessibility grants on the
# host Mac stay valid across rebuilds as long as the identity stays the same.
set -euo pipefail
source "$(dirname "$0")/common.sh"

cargo build --release --manifest-path "$ROOT/Cargo.toml" -p macremote-host

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$ROOT/scripts/host/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/target/release/macremote-host" "$APP/Contents/MacOS/macremote-host"
codesign --force --sign "$SIGN_IDENTITY" "$APP"
codesign --verify --strict "$APP"
echo "bundled and signed: $APP"
codesign -d -r- "$APP" 2>&1 | grep '^designated'
