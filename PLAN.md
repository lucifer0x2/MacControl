# MacControl — plan

Short index of what is required and what is open. The design, the measurements and their limits are
in `docs/screenshare-plan.md`.

## Goal

Control one Mac from another on Apple silicon, over a direct UDP path between two NATed networks,
written in Rust with our own screen sharing (not VNC).

## Requirements decided by the user

- HEVC, hardware encoded.
- First case: the remote user is logged in and the screen is locked. The viewer shows the lock
  screen and the user types the password themself.
- When the path cannot keep up, lower the resolution (1080p, even 720p) and the frame rate, not only
  the bitrate.
- The viewer's top bar has a control for the maximum resolution.
- Remote Desktop and Remote Window can run together. The user can turn off Desktop and keep
  using remote windows. Each remote window appears as a local app with the original app icon
  and a small MacControl icon in the bottom-right corner.
- Remote control is turned on and off from a command line inside the host app; `off` stops the host
  and it stays off after the next login.
- The viewer asks for the host's address. Its form also turns remote control of this Mac on and off.
- The clipboard can be sent, fetched, or kept the same on both Macs automatically; automatic is off
  by default.
- GitHub builds the releases, with the caching the user knows from another project: `target/` is kept
  and the workflow runs on `main`.

## Milestones

| | Content | Status |
| --- | --- | --- |
| M1 | Host and viewer for the logged-in, locked case; HEVC; adaptation; resolution control | accepted 2026-12-03 |
| M2a | Transport in Rust: STUN, birthday punch, signalling over ssh, QUIC, pacing | in use |
| M2b | Video as datagrams with selective resend (`--datagram-video`) | built, off by default |
| M2c | A QUIC stream per frame (`--frame-streams`) | built, off by default |
| M2d | [Standby and Resume](tasks/standby.md) keep the direct connection while screens are locked and displays are off | done 2026-12-15 |
| M3 | Login window, nobody logged in | later |
| M4 | Lid closed without a display, audio, several displays | later |
| M5 | [Windows and Linux support](tasks/cross-platform.md), starting with a Windows viewer for a Mac host | planned |
| Remote windows | [Remote Window alongside Desktop](tasks/remote-windows.md), with an independent Desktop switch | P0 to P3 built, menus in the title bar; tested over loopback and on a virtual Mac; [next](tasks/remote-windows-next.md) |

## Acceptance criteria

- M1 (met): with the host Mac logged in and locked, the user opens the viewer, sees the lock screen,
  types the password and continues working; the top-bar control limits the resolution; under load the
  stream steps down and back up instead of stalling.
- M2d (met): after both displays have slept for five minutes with the host locked, Resume shows
  the lock screen over the same QUIC connection without repeating signalling, STUN or birthday punch.
- Every change: the unit tests, clippy and the format check in `AGENTS.md` pass.
- M3 and M4 have no acceptance criteria yet; agree on them with the user before starting.
- M5: verify each viewer and host pairing in the [platform matrix](tasks/cross-platform.md#platform-matrix).
  The first new pairing must control a Mac from Windows over the existing direct path.
- Remote windows: start with Desktop off or open a window alongside Desktop. Turn Desktop off and
  back on without reconnecting or interrupting the window. Verify the host stops desktop capture
  and transmission while off, the badged Dock and Command-Tab entries and correct input targeting.
  See the [verification plan](tasks/remote-windows.md#verification).

## Open decisions

1. Make the stream per frame (M2c) the default? Recommended by the measurements, not switched.
2. Keep the path busy while the send window is full, to shorten the pause after an outage
   (a small datagram every 10–20 ms is the recommended next step).
3. Rename the rest from MacRemote to MacControl: crates, binaries, bundle identifiers, variables and
   `MacRemoteHost.app`? The app itself was renamed on 2026-12-15. A new bundle identifier means granting Screen
   Recording and Accessibility again, and viewers look for the host under its present path.
4. Pause by itself when the viewer's Mac is locked or its window minimized, and end a standby after some
   time? Neither is built.

## Known gaps

- Two NATs that both map per destination cannot connect directly, and there is no relay to fall back
  to. A pair of NATs that both keep one port is unit tested only.
- The path is IPv4 only.
- The size of a single frame is not capped.
- The clipboard carries text up to 1 MB, no pictures, files or formatting.
- The released app is not notarized by Apple.
