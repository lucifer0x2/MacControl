# MacControl

Open-source remote desktop from one Mac to another, written in Rust. It shows and controls the other
Mac's screen over a direct, encrypted UDP path, also when both are behind NAT, with no relay server
and no account.

## At a glance

| | |
| --- | --- |
| What it is | Remote desktop: screen sharing, keyboard, pointer, text clipboard. Also a single window of the other Mac, next to the desktop or without it; see [Remote windows](#remote-windows) |
| Platforms | macOS 14 or later on Apple silicon, at both ends |
| Language | Rust, native macOS frameworks through `objc2`; no Electron, no web view |
| Video | HEVC in hardware (ScreenCaptureKit, VideoToolbox); resolution, frame rate and bitrate follow the network |
| Network | QUIC (`quinn`) on a UDP path opened with STUN and hole punching, including a birthday punch for one symmetric NAT |
| Security | TLS 1.3 with a certificate made for each session; ssh authenticates the two Macs to each other |
| Needs | ssh access to the Mac to be controlled, and outgoing UDP on both networks; see [Network requirements](#network-requirements) |
| Outside services | Public STUN servers, to learn each Mac's public address. No screen content goes through them |
| Status | Early. Used and measured by its author on one pair of Macs |
| License | MIT or Apache-2.0, at your choice |

The part that runs on the controlled Mac, **MacRemote Host**, the crates and the bundle identifiers still carry
the project's earlier name: macOS ties the permissions to it. Version 0.2.0 was released as MacRemote.

## What it looks like

The main window connects to another Mac and lets this one be controlled:

![The main window: an address field with a Connect button, and below it the switch "Allow this Mac to be controlled"](docs/images/main-window.png)

Connected to a Mac whose screen is locked. The title bar shows size, frame rate, bitrate and delay, then
the clipboard button and the maximum resolution. The picture is from before version 0.2, which added the
button for pausing and the name MacControl:

![The lock screen of the other Mac in the app's window, at 3024×1964 and 57 frames per second](docs/images/connected.jpg)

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

1. Put `MacControl.app` on both Macs: from the Releases page, or built as below. It is not notarized,
   so macOS asks you to allow it under System Settings > Privacy & Security.
2. On the Mac to be controlled, open it and switch on **Allow this Mac to be controlled**. Allow
   MacRemote Host under Screen Recording and Accessibility, then switch it off and on once.
3. On the other Mac, open it, type `user@host` as you would for ssh, and connect. ssh must work
   without asking for a password; if Tailscale wants you to sign in, your browser opens.

The title bar has the maximum resolution and the clipboard: send, get, or keep both the same
automatically, which is off until you choose it.

To leave for a while without giving up the connection, choose **Pause and Lock Host** or **Pause** from the
pause button in the title bar. The video stops, nothing you type or copy goes over, and both displays may
go to sleep while the two Macs stay awake. **Resume** goes on at once over the same connection; a locked
host stays locked until you type its password. Closing the lid, a Mac that sleeps, or another network ends
the connection, and you connect again. Both Macs need a version that can pause.

### Remote windows

> [!NOTE]
> New and not in a release yet. It has been tested on one Mac with synthetic windows, not between two Macs.

Open one window of the other Mac as a window of its own here, with that app's icon, marked with a small
MacControl icon, in the Dock and in ⌘Tab. Both Macs need a version that knows how.

- Choose **Open Remote Window…** from the session button or the Session menu, search by app or title and
  open one. With **Remote Desktop** switched off, in the form or in the same menu, the list is in the main
  window and nothing of the desktop is captured or sent. The switch works at any time, over the same
  connection, and leaves an open remote window alone.
- It is the real window over there: opening it here, switching to it or clicking in it brings it to the front
  on the other Mac, and resizing resizes it. The clipboard is that of the whole Mac.
- ⌘Q and the red button only close the view here. ⌘H, ⌥⌘H, ⌘M and ⌘` stay here too, and so does ⌘Q with
  any other modifier, which does nothing. All other shortcuts go to the window; ⌘W closes it there.
- Dialogs and menus of the app are not in the picture yet. While one is open the window says so and takes no
  keys; switch Remote Desktop on to answer it.
- When the other Mac is locked, the window is blank until somebody unlocks it. Remote Desktop, switched on by
  you, shows the lock screen.
- One window at a time, from the main display and the current Space. Minimized, hidden and full-screen
  windows, password managers and windows without a title are not offered.

On the command line the controlled Mac is managed with `macremote-host on`, `off` and `status`, inside
`~/Applications/MacRemoteHost.app/Contents/MacOS`.

## Network requirements

| | |
| --- | --- |
| ssh | From the viewing Mac to the controlled one, with a key or Tailscale SSH. It only sets the connection up |
| UDP | Outgoing UDP over IPv4 on both networks. There is no fallback to TCP, so a network that lets only web traffic through does not work, nor one whose sign-in page is still waiting |
| Router | Nothing to set up: no port forwarding, UPnP, NAT-PMP or PCP. At most one of the two networks may have a symmetric NAT |
| Bandwidth | Upload at the controlled Mac and download at the viewing one, as below |

The picture follows what the network carries, between 1 and 40 Mbps:

| Picture | Used from |
| --- | --- |
| Native resolution, 60 fps | 12 Mbps |
| 1440p, 60 fps | 8 Mbps |
| 1080p, 60 fps | 5 Mbps |
| 1080p, 30 fps | 3 Mbps |
| 720p, 30 fps | 1.5 Mbps |
| 720p, 15 fps | 1 Mbps |

A connection starts at 15 Mbps and adapts within seconds. These are upper limits for a moving picture;
a still screen takes next to nothing.

## Direct path and Tailscale compared

Measured on 2026-12-14 between two Macs in different homes, both on Wi-Fi. MacControl opened a direct path
between these two networks. Tailscale 1.104.7 did not and used its relay in Hong Kong throughout.

The two routers, which decide this:

| | Viewing Mac's network | Controlled Mac's network |
| --- | --- | --- |
| Public port of a socket | The same for every destination | **A new random one for every destination** (symmetric NAT) |
| UPnP, NAT-PMP, PCP | None | None |
| IPv6 | No | Yes |
| Plain hole punching with STUN | Fails between these two | Fails between these two |

Both ways carried the same traffic over the same transport (QUIC, video-like frames at 30 fps):

| | Direct: STUN and birthday punch | Tailscale through its relay |
| --- | --- | --- |
| Round trip, at 12 Mbps | **24 ms** | 124 ms |
| Frame delay, 95 of 100 frames within | **21 ms** | 72 ms |
| Frames more than 100 ms late | **0.2%** | 2.2% |
| Round trip, at 24 Mbps | **28 ms** | 367 ms |
| Frame delay at 24 Mbps, median | **34 ms** | 252 ms |
| Frames more than 100 ms late, at 24 Mbps | **27%** | 90% |
| Packets lost | 0.02–0.05% | 0.06–0.10% |
| Time to open the path | 3.6 s | **1.8 s** |

Frame delay is what a frame took beyond the quickest one, so it comes on top of the way through the
network. Figures are medians of five runs of 20 s at 12 Mbps and three of 15 s at 24 Mbps, taken in turn.

Read this as one example, not as a verdict on Tailscale. Where its own hole punching succeeds, or a
router offers UPnP or NAT-PMP, Tailscale connects directly as well and this difference goes away. It also
does far more than carry a screen. The figures are for these two networks on one afternoon.

The direct path on its own, between the same Macs on 2026-12-03, with plain UDP:

| Load | Received | Lost | Round trip, median |
| --- | --- | --- | --- |
| 20 Mbps for 5 minutes | 19.9 Mbps | 1.15% | 15 ms |
| 40 Mbps for 90 seconds | 40.1 Mbps | 0.80% | 17 ms |

How to repeat the comparison is in [docs/screenshare-plan.md](docs/screenshare-plan.md), under "Direct path
and Tailscale compared".

## Security, and public networks

The connection is safe to use on a network you do not trust, such as a café's: whoever shares it can
neither read the screen nor type, and cannot pose as either Mac. Everything after the set-up runs in
TLS 1.3. The certificate is made for the one session, its fingerprint and a one-time token travel over
ssh, and the viewer accepts no other certificate. The host opens no network port of its own.

> [!WARNING]
> That covers the connection, not everything around it:
>
> - **ssh on the controlled Mac.** With Remote Login on, anybody on the same network can try to log in.
>   Take a Mac to a public network only with Tailscale SSH in place of Remote Login, or with password
>   login switched off in `sshd`.
> - **The controlled Mac is in plain view.** Its display lights up and shows what you do, its keyboard
>   works, and **it stays unlocked when you disconnect**. Lock it first, from its Apple menu or with
>   Pause and Lock Host, and see that the window says it is locked.
> - **The first ssh connection.** Make it at home and check the host key. MacControl refuses a Mac that
>   ssh does not know yet, unless your ssh configuration says otherwise.
> - **What the network still sees:** the public addresses of both Macs, and when and how much they send.
>   The STUN servers see the addresses too.
> - **Opening the path can look like a port scan:** up to 2048 small packets to one address within four
>   seconds. A company network may block that or ask questions.
>
> Nobody has reviewed the security of this project independently.

## Build

Needs the Xcode Command Line Tools and Rust 1.88 or later.

```bash
cargo test --workspace
```

```bash
MACREMOTE_SIGN_IDENTITY=- scripts/build-release.sh
```

The second command leaves `MacControl.app` in `build/` and the zip in `build/release/`. `-` signs without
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
| `crates/viewer` | `macremote-viewer`: window, decoding, input; `macremote-window`: one remote window |
| `crates/e2e` | Tests that run host and viewer together |
| `crates/transport` | STUN, hole punching, signalling, QUIC, packet pacing |
| `crates/proto` | Wire messages and frame assembly; no macOS code |
| `crates/clipboard` | Clipboard access for both sides |
| `tools/natprobe` | Python tool that classifies NATs and measures paths |
| `scripts` | Build, sign, deploy, measure |
| [docs/screenshare-plan.md](docs/screenshare-plan.md) | Design, measurements, and what has not been verified |
| [docs/remote-windows.md](docs/remote-windows.md) | The same for remote windows |
| [AGENTS.md](AGENTS.md) | Rules and commands for coding agents; useful to people as well |
| [PLAN.md](PLAN.md) | Requirements, milestones, open decisions |

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. The notices of the libraries in the released app are inside it, in
`Contents/Resources/Licenses`.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the
work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
