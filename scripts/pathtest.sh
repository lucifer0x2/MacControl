#!/bin/bash
# Measure the transport on the real path with video-like traffic: build the
# test tool, copy it to the host Mac, open the direct path and have the host
# Mac send frames for a while. Needs neither the host nor the viewer.
#
#   scripts/pathtest.sh [--mbps 12] [--fps 30] [--seconds 20] [--scene 6] [--pace 60] [--cc ceiling|cubic|bbr]
#                       [--stun HOST:PORT,HOST:PORT]
#
# Prefix with MACREMOTE_PACER_TRACE=1 to see the sending side's pacer once a second.
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_peer

cargo build --release --manifest-path "$ROOT/Cargo.toml" -p macremote-transport
remote_dir="/tmp/macremote-pathtest"
ssh -o BatchMode=yes "$PEER" "mkdir -p $remote_dir"
rsync -a "$ROOT/target/release/macremote-pathtest" "$PEER:$remote_dir/"
remote="$remote_dir/macremote-pathtest"
if [ -n "${MACREMOTE_PACER_TRACE:-}" ]; then remote="MACREMOTE_PACER_TRACE=1 $remote"; fi
exec "$ROOT/target/release/macremote-pathtest" offer --peer "$PEER" --remote "$remote" "$@"
