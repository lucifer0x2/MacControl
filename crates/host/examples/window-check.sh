#!/bin/bash
# Try on this Mac what controlling a window rests on, with the permissions of
# the host app:
#
#   scripts/bundle-host.sh
#   crates/host/examples/window-check.sh build/MacRemoteHost.app
#   crates/host/examples/window-check.sh build/MacRemoteHost.app --deliver
#
# Opens the test app with two windows on the same spot and then apart, puts a
# sheet, a dialog, a menu and panels in the way, and runs `macremote-host
# window-check` on it each time. That posts no events. Results differ while the
# screen is locked, so do this unlocked. Given the program itself instead of the
# app it runs with the permissions of the terminal.
#
# With --deliver it posts real events instead, into the test windows, while one
# of them and a second test app take the focus again and again and the Mac is
# busy. The pointer moves and clicks by itself meanwhile: leave mouse and
# keyboard alone. It ends at the first event that is not where it should be.
# STEAL_MS and THIEF_MS set how often the focus is taken (default 37 and 211;
# 0 for never).
#
# On a Mac without Rust, give it a test app built elsewhere:
#   TEST_WINDOWS=path/to/test_windows window-check.sh path/to/MacRemoteHost.app
set -euo pipefail
host="${1:?usage: window-check.sh path/to/MacRemoteHost.app [--deliver]}"
mode="${2:-}"
root="$(cd "$(dirname "$0")/../../.." && pwd)"
[[ "$host" == /* ]] || host="$PWD/$host"
work="$(mktemp -d)"
started=()
finish() {
  # KEEP_LOGS=folder keeps what the test apps saw.
  if [[ -n "${KEEP_LOGS:-}" ]]; then cp "$work"/*.out "$KEEP_LOGS"/ 2>/dev/null || true; fi
  if ((${#started[@]})); then
    kill "${started[@]}" 2>/dev/null || true
    wait "${started[@]}" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap finish EXIT

test_windows="${TEST_WINDOWS:-}"
if [[ -z "$test_windows" ]]; then
  (cd "$root" && cargo build --release --locked -p macremote-host --example test_windows)
  test_windows="$root/target/release/examples/test_windows"
fi

# start NAME same|apart FD: a test app that reads its commands from FD and
# writes to NAME.out; its pid is in $app.
start() {
  mkfifo "$work/$1"
  "$test_windows" "$2" <"$work/$1" >"$work/$1.out" &
  app=$!
  started+=("$app")
  eval "exec $3>\"\$work/$1\""
  sleep 1.5
}
tell() { echo "$1" >&3; sleep 0.5; }
# run ARGUMENTS: the host's own check.
run() {
  if [[ "$host" == *.app ]]; then
    : >"$work/seen"; : >"$work/problems"
    open -n -g -W "$host" --stdout "$work/seen" --stderr "$work/problems" --args window-check "$@"
    cat "$work/seen" "$work/problems"
  else
    "$host" window-check "$@" || true
  fi
}
check() { echo; echo "=== $1"; run "$app"; }

if [[ "$mode" == --deliver ]]; then
  read -rp "Leave mouse and keyboard alone until it is done. Return to start: "
  start thief same 4
  start target same 3
  for _ in $(seq "$(sysctl -n hw.ncpu)"); do yes >/dev/null & started+=("$!"); done
  # How often the target's other window and the second app take the focus,
  # in ms; 0 for never.
  steal() { if [[ "$2" == 0 ]]; then echo "steal 0 0"; else echo "steal $1 $2"; fi; }
  steal 2 "${STEAL_MS:-37}" >&3
  steal 1 "${THIEF_MS:-211}" >&4
  run "$app" "$work/target.out" "$work/thief.out"
  echo "steal 0 0" >&3
  echo "steal 0 0" >&4
  exit
fi

for variant in same apart; do
  start "$variant" "$variant" 3
  check "two windows, $variant"
  tell "sheet 1"; check "$variant, a sheet on the first window"; tell "unsheet 1"
  tell "dialog"; check "$variant, an app-modal dialog"; tell "undialog"
  tell "menu"; check "$variant, an open menu"; tell "unmenu"
  tell "popup"; check "$variant, a panel on the level of menus that is none"; tell "unpopup"
  tell "panel"; check "$variant, a floating panel over both"; tell "unpanel"
  tell "state"
  (sleep 1.5; echo "close 2" >&3; echo "minimise 1" >&3) &
  echo; echo "=== $variant, the second window closed (its app no longer has it) and the first minimised (it has)"
  run "$app" out-of-sight
  echo; echo "=== what the test app saw"; cat "$work/$variant.out"
  exec 3>&-
  wait "$app" || true
done

# The display goes to another Space and back for this.
start spaces apart 3
tell "front 1"; tell "fullscreen 1"; sleep 2
check "the first window in full screen: both have to say true for it"
(sleep 2; echo "front 2" >&3) &
echo; echo "=== the first window in full screen on another Space: its app still has it"
run "$app" out-of-sight
tell "front 1"; sleep 1; tell "fullscreen 1"; sleep 2
(sleep 1.5; echo "hide" >&3) &
echo; echo "=== both windows hidden with their app, which still has them"
run "$app" out-of-sight
exec 3>&-
wait "$app" || true
