# MacControl

Open-source remote desktop from one Mac to another, written in Rust. It shows and controls the other
Mac's screen over a direct, encrypted UDP path, also when both are behind NAT, with no relay server
and no account.

## At a glance

| | |
| --- | --- |
| What it is | Remote desktop: screen sharing, keyboard, pointer, text clipboard |
| Platforms | macOS 14 or later on Apple silicon, at both ends |
| Language | Rust, native macOS frameworks through `objc2`; no Electron, no web view |
| Video | HEVC in hardware (ScreenCaptureKit, VideoToolbox); resolution, frame rate and bitrate follow the network |
| Network | QUIC (`quinn`) on a UDP path opened with STUN and hole punching, including a birthday punch for one symmetric NAT |
| Security | TLS 1.3 with a certificate made for each session; ssh authenticates the two Macs to each other |
| Needs | ssh access to the Mac to be controlled, such as Remote Login or Tailscale SSH |
| Outside services | Public STUN servers, to learn each Mac's public address. No screen content goes through them |
| Status | Early. Used and measured by its author on one pair of Macs |
| License | MIT or Apache-2.0, at your choice |

The app, its crates and its bundle identifiers still carry the project's earlier name, **MacRemote**.

## Good for, and not for

Use it to work on your own Mac from another one when port forwarding is not possible and a relay is
too slow, including when that Mac's screen is locked, or to study NAT traversal, real-time pacing
and low-latency video in Rust.

It does not do the following:

- Windows, Linux, iOS or Intel Macs.
- Connect two networks that both have a symmetric NAT. There is no relay to fall back to.
- Sound, files, pictures on the clipboard, or more than one display.
- Reach a Mac that nobody has logged in to since it started.
- Speak VNC or RDP.

## Use

1. Put `MacRemote.app` on both Macs: from the Releases page, or built as below. It is not notarized,
   so macOS asks you to allow it under System Settings > Privacy & Security.
2. On the Mac to be controlled, open it and switch on **Allow this Mac to be controlled**. Allow
   MacRemote Host under Screen Recording and Accessibility, then switch it off and on once.
3. On the other Mac, open it, type `user@host` as you would for ssh, and connect. ssh must work
   without asking for a password; if Tailscale wants you to sign in, your browser opens.

The title bar has the maximum resolution and the clipboard: send, get, or keep both the same
automatically, which is off until you choose it.

On the command line the controlled Mac is managed with `macremote-host on`, `off` and `status`, inside
`~/Applications/MacRemoteHost.app/Contents/MacOS`.

## Build

Needs the Xcode Command Line Tools and Rust 1.85 or later.

```bash
cargo test --workspace
```

```bash
MACREMOTE_SIGN_IDENTITY=- scripts/build-release.sh
```

The second command leaves `MacRemote.app` in `build/` and the zip in `build/release/`. `-` signs without
a certificate; macOS then forgets both permissions with every new build. How to avoid that is in
[docs/releasing.md](docs/releasing.md).

## How it works

1. The viewer runs `macremote-host signal` on the other Mac over ssh. This channel carries only the
   set-up: what STUN says about each NAT, a certificate fingerprint and a one-time token.
2. Both sides open a UDP path. If one NAT picks a new port for every destination, that side opens 256
   sockets and the other probes random ports until one answers.
3. QUIC runs on that path, and ssh ends. The host captures, encodes and sends the screen; the viewer
   decodes it, shows it, and sends keys, pointer and clipboard back.

The host listens on no network port. While it is switched off, nothing runs.

## Repository map

| Path | Content |
| --- | --- |
| `crates/host` | `macremote-host`: capture, encoding, input injection, LaunchAgent |
| `crates/viewer` | `macremote-viewer`: window, decoding, input |
| `crates/transport` | STUN, hole punching, signalling, QUIC, packet pacing |
| `crates/proto` | Wire messages and frame assembly; no macOS code |
| `crates/clipboard` | Clipboard access for both sides |
| `tools/natprobe` | Python tool that classifies NATs and measures paths |
| `scripts` | Build, sign, deploy, measure |
| [docs/screenshare-plan.md](docs/screenshare-plan.md) | Design, measurements, and what has not been verified |
| [AGENTS.md](AGENTS.md) | Rules and commands for coding agents; useful to people as well |
| [PLAN.md](PLAN.md) | Requirements, milestones, open decisions |

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the
work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
