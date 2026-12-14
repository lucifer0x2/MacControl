#!/bin/bash
# Build and run the viewer. It signals to the host Mac over ssh, opens the
# direct UDP path itself and connects through it; nothing else has to run.
#
#   scripts/run-viewer.sh [viewer arguments, e.g. --keep-cursor, --headless 30]
#
# The window asks for the host's address. With MACREMOTE_PEER set it connects
# there at once; --headless has no window to ask in, so it needs that or --peer.
set -euo pipefail
source "$(dirname "$0")/common.sh"

cargo build --release --manifest-path "$ROOT/Cargo.toml" -p macremote-viewer
peer=()
if [[ -n "$PEER" ]]; then peer=(--peer "$PEER"); fi
exec "$ROOT/target/release/macremote-viewer" ${peer[@]+"${peer[@]}"} "$@"
