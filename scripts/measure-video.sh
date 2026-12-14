#!/bin/bash
# One measurement run on the real path: deploy the host with the given flags,
# receive without a window, print the viewer's summary and what the host's
# five-second lines add up to. Logs go to build/measure-LABEL.*.log.
#
#   scripts/measure-video.sh LABEL [host flags, e.g. --bitrate 20 --frame-streams]
#
#   SECONDS_RUN=60                        how long to receive
#   MACREMOTE_TEST_LOSS=20,10000,1000     lose 20% of the packets arriving here
#                                         during the first second of every ten
#
# Starting the viewer wakes the host Mac's display and moves its pointer to
# mid-screen once. The host is left running with the flags of the last run.
set -uo pipefail
source "$(dirname "$0")/common.sh"
require_peer

label="${1:?usage: measure-video.sh LABEL [host flags]}"
shift
"$ROOT/scripts/deploy-host.sh" --verbose "$@" >/dev/null 2>&1 || { echo "$label: deploy failed" >&2; exit 1; }
"$ROOT/scripts/run-viewer.sh" --headless "${SECONDS_RUN:-60}" >"$ROOT/build/measure-$label.viewer.log" 2>&1
LINES_BACK=4000 "$ROOT/scripts/host-log.sh" >"$ROOT/build/measure-$label.host.log" 2>/dev/null

echo "=== $label ($*)"
grep -E "^summary|no connection|could not be decoded" "$ROOT/build/measure-$label.viewer.log"
grep -E " fps " "$ROOT/build/measure-$label.viewer.log" | tail -1 | sed 's/^/last status: /'
# The last session in the host's log.
awk '/session started/ { lines = "" } { lines = lines $0 "\n" } END { printf "%s", lines }' \
  "$ROOT/build/measure-$label.host.log" | grep -E "Mbps \|" | awk '
  {
    for (i = 1; i <= NF; i++) {
      if ($i == "lost" && $(i + 2) == "repaired") { lost += $(i + 1); repaired += $(i + 3) }
      if ($i == "fragments") resent += $(i - 1)
      if ($i == "unsent,") unsent += $(i - 2)
      if ($i == "recoveries") recoveries += $(i - 1)
      if ($i == "of" && $(i + 2) == "packets,") { packets += $(i + 1); dropped += $(i + 1) * $(i - 1) / 100 }
    }
  }
  END {
    printf "host: viewer lost %d and repaired %d frames, %d fragments resent, %d frames unsent, %d recoveries, path lost %.2f%% of %d packets\n",
      lost, repaired, resent, unsent, recoveries, 100 * dropped / (packets ? packets : 1), packets
  }'
