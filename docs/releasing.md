# Releasing

A release is one zip with `MacControl.app` for Apple silicon. The app is the viewer and carries two
others in `Contents/Helpers`: the host, which its switch "Allow this Mac to be controlled" installs to
`~/Applications`, and `MacControlWindow.app`, which it opens once for every remote window. All three are
signed, from the inside out, and the script checks them again in the finished zip.

The icon is drawn by `scripts/viewer/make-icon.sh`, which writes `scripts/viewer/MacControl.icns`.

## Making one

1. Change `version` in the root `Cargo.toml` and run `cargo check`, so that `Cargo.lock` follows.
2. Merge that into `main` and push.

`.github/workflows/release.yml` then tests, builds, and publishes `v<version>` on GitHub. A version
that has been released already is built but not published again. *Run workflow* on GitHub does the
same; on another branch it only builds, and the zip is an artifact of the run.

On a Mac, `scripts/build-release.sh` makes the same files in `build/release`, signed with the identity in its
keychain. That is the way to release while GitHub has no macOS runner for the workflow. On a clean checkout of `main`:

```
scripts/build-release.sh
gh release create v<version> build/release/* --target "$(git rev-parse origin/main)" \
  --title "MacControl v<version>" --notes-file <notes> --generate-notes
```

A run of the workflow that comes later finds the version released and publishes nothing.

## Signing

macOS ties Screen Recording and Accessibility to the signing certificate. For the permissions to
survive an update, every release has to be signed with the same one. Two repository secrets:

| Secret | Content |
| --- | --- |
| `SIGNING_CERTIFICATE` | the certificate with its private key as a `.p12` file, in base64 |
| `SIGNING_CERTIFICATE_PASSWORD` | the password given when exporting it |

Export the identity from Keychain Access (My Certificates, Export), then
`base64 -i certificate.p12 | gh secret set SIGNING_CERTIFICATE`. A self-signed certificate will do.
Without the secrets the workflow signs ad hoc and warns: users then have to grant both permissions
again after every update.

The app is not notarized, which needs a paid Apple developer account. macOS therefore blocks it at
the first start until the user allows it under System Settings > Privacy & Security.

## Licenses

Both apps carry `Contents/Resources/Licenses`: our two licenses, the notices of every crate linked into
the programs, and those of Rust's standard library. `scripts/third-party-notices.py` collects them
from cargo's sources at every build and fails when a crate has no license text. The text then goes
into `scripts/notices`, taken from the crate's repository, with an entry in `SUPPLIED`.

## The cache

The workflow keeps cargo's downloads and `target/` between runs. Measured on a developer's Mac: 106 s
from nothing, 25 s with the cache. Three things make it work:

- It runs on `main`, not on tags. A cache saved by a run for one tag cannot be read by the next
  tag's run.
- The key holds the Rust version and a hash of `Cargo.lock`, because GitHub never writes an existing
  cache again. After a change the newest older cache is the starting point.
- Tests and build both use the release profile and the whole workspace. Building one program alone
  selects other features and compiles the dependencies a second time.

`CARGO_INCREMENTAL` stays off: it saved 15 s more, but makes the compiler optimise less, in the
very programs that are released.
