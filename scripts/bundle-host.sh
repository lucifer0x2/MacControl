#!/bin/bash
# Build the host, wrap it in MacRemoteHost.app and sign it.
#
# The signature's designated requirement is "this bundle identifier, signed by
# this certificate", so the Screen Recording and Accessibility grants on the
# host Mac stay valid across rebuilds as long as the identity stays the same.
set -euo pipefail
source "$(dirname "$0")/common.sh"

build_all
collect_licenses
make_app "$APP" "$ROOT/scripts/host/Info.plist" "$ROOT/target/release/macremote-host"
sign_app "$APP"
echo "bundled and signed: $APP"
codesign -d -r- "$APP" 2>&1 | grep '^designated' || true
