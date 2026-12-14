#!/bin/bash
# Build and sign the host, copy MacRemoteHost.app to the other Mac and turn
# remote control on there with `macremote-host on`, which (re)starts the host
# as a LaunchAgent in that Mac's GUI session.
#
#   scripts/deploy-host.sh [host options, e.g. --verbose, --bitrate 12, --chroma444, --frame-streams]
#
# The host does not listen on the network. It waits on a Unix socket in
# ~/.macremote for the viewer's signalling, which arrives over ssh.
#
# The first run needs the user to allow "MacRemote Host" under Screen Recording
# and Accessibility in System Settings on the host Mac.
set -euo pipefail
source "$(dirname "$0")/common.sh"
require_peer

"$ROOT/scripts/bundle-host.sh"

remote() { ssh -o BatchMode=yes "$PEER" "$@"; }
remote 'mkdir -p "$HOME/Applications"'
rsync -a --delete "$APP" "$PEER:Applications/"
# The options become words of a remote shell command, so quote each.
options=""
for arg in "$@"; do
  options+=" $(printf '%q' "$arg")"
done
remote "\"\$HOME/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host\" on$options"
remote 'tail -n 3 "$HOME/Library/Logs/MacRemoteHost.log"'
