# Shared settings for the MacControl scripts. Source this file; do not run it.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# ssh destination of the host Mac. There is no default: set it in your shell.
PEER="${MACREMOTE_PEER:-}"
# "-" signs without a certificate; macOS then forgets the permissions with
# every new build.
SIGN_IDENTITY="${MACREMOTE_SIGN_IDENTITY:-Local Code Signing}"
# Where to look for the identity; empty for the usual keychains.
SIGN_KEYCHAIN="${MACREMOTE_SIGN_KEYCHAIN:-}"
APP="$ROOT/build/MacRemoteHost.app"
VIEWER_APP="$ROOT/build/MacControl.app"
# The apps inside it.
HELPERS="Contents/Helpers"
ICON="$ROOT/scripts/viewer/MacControl.icns"
LICENSES="$ROOT/build/Licenses"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
# Built with a newer SDK than the host's macOS, so pin the deployment target.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"

# For scripts that reach the host Mac: stop early when nobody said which one.
require_peer() {
  if [[ -z "$PEER" ]]; then
    echo "set MACREMOTE_PEER to the host Mac's ssh address, e.g. MACREMOTE_PEER=user@host" >&2
    exit 2
  fi
}

# Always the whole workspace: building one program alone would compile its
# dependencies once more, with fewer features than the tests and the other
# program need.
build_all() {
  cargo build --release --locked --workspace --manifest-path "$ROOT/Cargo.toml"
}

# The licenses that go into both apps: ours, and those of what is linked into
# the programs, which ask for their notice in every copy.
collect_licenses() {
  rm -rf "$LICENSES"
  mkdir -p "$LICENSES"
  "$ROOT/scripts/third-party-notices.py" "$LICENSES"
  cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$LICENSES/"
}

# make_app APP INFO_PLIST PROGRAM: an unsigned app around a release build, with
# what collect_licenses found.
make_app() {
  local app="$1" plist="$2" program="$3"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$plist" "$app/Contents/Info.plist"
  /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" \
    -c "Set :CFBundleVersion $VERSION" "$app/Contents/Info.plist"
  cp -R "$LICENSES" "$app/Contents/Resources/Licenses"
  # Debug symbols name the files on the machine that built it.
  strip -S -x -o "$app/Contents/MacOS/$(basename "$program")" "$program"
}

sign_app() {
  codesign --force --sign "$SIGN_IDENTITY" ${SIGN_KEYCHAIN:+--keychain "$SIGN_KEYCHAIN"} "$1"
  codesign --verify --strict "$1"
}

# check_viewer_app APP: it has both helpers, and every signature in it holds.
check_viewer_app() {
  local app="$1" helper
  for helper in MacRemoteHost.app MacControlWindow.app; do
    codesign --verify --strict "$app/$HELPERS/$helper"
  done
  codesign --verify --strict --deep "$app"
}
