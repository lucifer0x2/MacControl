#!/bin/bash
# On a build machine: put the signing certificate into a keychain of its own
# and tell the later steps about it. Without one the release is signed ad hoc.
#
#   SIGNING_CERTIFICATE            a .p12 file, base64
#   SIGNING_CERTIFICATE_PASSWORD   its password
set -euo pipefail

if [[ -z "${SIGNING_CERTIFICATE:-}" ]]; then
  echo "::warning::No SIGNING_CERTIFICATE secret: signing ad hoc, so users must grant the permissions again after every update."
  echo "MACREMOTE_SIGN_IDENTITY=-" >>"$GITHUB_ENV"
  exit 0
fi

keychain="$RUNNER_TEMP/signing.keychain-db"
certificate="$RUNNER_TEMP/signing.p12"
password="$(openssl rand -hex 24)"
trap 'rm -f "$certificate"' EXIT
(umask 077 && base64 --decode <<<"$SIGNING_CERTIFICATE" >"$certificate")

security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$certificate" -k "$keychain" -f pkcs12 -P "${SIGNING_CERTIFICATE_PASSWORD:-}" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null

# By hash: a certificate of one's own is trusted by nobody here, and codesign
# takes it all the same when told exactly which one.
identity="$(security find-identity -p codesigning "$keychain" | awk '/^ *1\)/ { print $2; exit }')"
if [[ -z "$identity" ]]; then
  echo "::error::SIGNING_CERTIFICATE holds no identity for code signing."
  exit 1
fi
{
  echo "MACREMOTE_SIGN_IDENTITY=$identity"
  echo "MACREMOTE_SIGN_KEYCHAIN=$keychain"
} >>"$GITHUB_ENV"
