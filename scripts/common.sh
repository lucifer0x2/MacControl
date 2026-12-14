# Shared settings for the MacRemote scripts. Source this file; do not run it.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# ssh destination of the host Mac. There is no default: set it in your shell.
PEER="${MACREMOTE_PEER:-}"
SIGN_IDENTITY="${MACREMOTE_SIGN_IDENTITY:-Local Code Signing}"
APP="$ROOT/build/MacRemoteHost.app"
# Built with a newer SDK than the host's macOS, so pin the deployment target.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"

# For scripts that reach the host Mac: stop early when nobody said which one.
require_peer() {
  if [[ -z "$PEER" ]]; then
    echo "set MACREMOTE_PEER to the host Mac's ssh address, e.g. MACREMOTE_PEER=user@host" >&2
    exit 2
  fi
}
