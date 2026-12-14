#!/bin/bash
# Show the host's log from the other Mac. Pass -f to follow it.
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_peer
ssh -o BatchMode=yes "$PEER" "tail -n ${LINES_BACK:-40} ${1:-} \"\$HOME/Library/Logs/MacRemoteHost.log\""
