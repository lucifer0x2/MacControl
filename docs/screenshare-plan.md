# MacControl screen sharing: implementation plan

Written 2026-12-03 as the working plan, with results added as they came. The
measurements were made between two Macs of the author's, called "the viewer Mac"
and "the host Mac" here; the raw logs hold addresses and are not in this repository.
Everything under "Established facts" was measured or checked that day; everything
under "Unverified" is an assumption that must be tested before code depends on it.

## Goal

A screen-sharing tool written in Rust, Mac to Mac on Apple silicon, that works
over the direct UDP path the research opened (see `tools/natprobe`).

Decisions the user has made:

- Language is Rust; the screen sharing is our own, not VNC.
- Video codec is HEVC, hardware encoded.
- First case to support: the remote user is **logged in and the screen is locked**.
  The viewer must show the lock screen so the user can type the password themself.
- When the path cannot keep up, lower the **resolution** (to 1080p, even 720p) and
  the **frame rate**, not only the bitrate.
- The viewer has a control in its top bar to choose the **maximum resolution**.

## Established facts

### Machines

| | Viewer Mac | Host Mac |
|---|---|---|
| macOS | 27.3 | 26.7.3 |
| Chip | Apple M5 | Apple M3 Pro |
| Display | 3840x2160 external | 3024x1964 Retina, built in |
| Xcode | Command Line Tools only, SDK 27.2 | Command Line Tools only |

- The two machines are on different networks and reach each other over ssh, which
  carries the signalling. The viewer Mac holds the code signing identity.
- A process started over ssh is **not in the Aqua GUI session**; that session
  exists as `gui/<uid>`.

### Network path

- The viewer side's NAT: endpoint-independent mapping, address+port dependent
  filtering. The host side's NAT: destination-dependent mapping, random ports.
  Neither router offers UPnP, NAT-PMP or PCP, and only one side has IPv6.
- A plain hole punch fails. A birthday punch (256 sockets on the host Mac, 2048
  probes from the viewer Mac) opens a direct path in about 5 s.
- Direct RTT is 11-16 ms under load. A relayed VPN path between the
  two takes 84-90 ms.
- Raw UDP at 40 Mbps for 90 s from the host Mac lost about 0.8%, evenly over time.
  There is no throttling after N seconds.
- The path **drops bursts**: about 420 packets sent within 8 ms lost about 60% of
  that burst, while 70 packets over 8 ms passed. Anything that sends a large frame
  in one go will lose packets.
- An idle mapping survived 90 s of silence and was dead after 150 s. Keepalives
  are required.

### What already exists

- `tools/natprobe` (Python, stdlib only): NAT classification, punch, bench, and
  `forward`, a TCP-over-UDP tunnel on the punched path with TLS 1.2 (pinned
  one-time certificate), delivery-rate pacing and fast loss recovery.
  Run from `tools/`:
  `/usr/bin/python3 -m natprobe forward --peer user@host --listen <local port> --target 127.0.0.1:<port on the host>`
- Measured through that tunnel with a video-like TCP source at 24 Mbps for 70 s:
  1 of 4200 frames more than 100 ms late, p95 frame delay about 13 ms.
  Scripts: `tools/videotest/`.
- Tests: `cd tools && /usr/bin/python3 -m unittest tests.test_tunnel` (19 tests).

### Crate versions (crates.io, 2026-12-03)

`objc2` 0.6.5, `block2` 0.6.2, `dispatch2` 0.3.1, and 0.3.2 for `objc2-foundation`,
`objc2-app-kit`, `objc2-screen-capture-kit`, `objc2-video-toolbox`, `objc2-core-media`,
`objc2-core-video`, `objc2-core-foundation`, `objc2-core-graphics`,
`objc2-av-foundation`, `objc2-quartz-core`. Read the generated docs in
`~/.cargo/registry/src` for exact signatures; do not write these APIs from memory.
`objc2-av-foundation` needs its `objc2-core-media` feature switched on, or
`enqueueSampleBuffer:` is missing; `objc2-io-kit` 0.3.2 supplies the power assertions.

## Unverified: test these first

Each of these decides structure. Do them as small throwaway programs before
building the real crates, and write the outcome into this file.

1. **Capture while locked.** Does ScreenCaptureKit keep delivering frames, showing
   the lock screen, on macOS 26.7.3 when the session is locked? `CGDisplayStream`
   is not available on this OS, so SCK is the only public route.
2. **Input while locked.** Do keyboard and mouse events posted with `CGEventPost`
   at the HID tap from an agent in the user's session reach the lock screen's
   password field? (Secure input blocks reading keys, not posting them, as far as
   I know.)
3. **HEVC low latency.** Does `VTCompressionSession` for HEVC on M3 Pro accept
   `EnableLowLatencyRateControl`, and long-term reference frames (LTR)? It was
   H.264-only when introduced; I do not know its current state.
4. **HEVC 4:4:4.** Can the M3 Pro hardware encoder produce 4:4:4, and can
   `AVSampleBufferDisplayLayer` on M5 show it? 4:2:0 blurs coloured text.
5. **Signing and TCC.** Does `codesign -s "<Local Code Signing identity>"` run
   without a keychain prompt, and does a grant for Screen Recording and
   Accessibility on the host Mac survive a rebuild signed the same way? (The
   certificate is self-signed and not trusted on the host Mac.)

### Spike outcomes (2026-12-03)

Method: one throwaway Rust binary, signed as `MacRemoteHost.app`
(`dev.macremote.host`), copied to `~/Applications/` on the host Mac and started either
over ssh (VideoToolbox needs no GUI session) or as a one-shot LaunchAgent with
`launchctl bootstrap gui/<uid> <plist>` (works from an ssh session; the
process then sees the session dictionary and `CGSSessionScreenIsLocked`).

3. **HEVC low latency: yes, with one behaviour to design around.** On M3 Pro
   (macOS 26.7.3) a hardware HEVC `VTCompressionSession` accepts
   `EnableLowLatencyRateControl`, and only in that mode accepts `EnableLTR`
   (`-12900` without it).
   - Low-latency mode holds the target rate tightly, also after changing
     `AverageBitRate` mid-stream (1080p60 noise: 3.5-3.8 Mbps at a 4 Mbps target,
     1.09 at 1 Mbps). It does so by **dropping frames**: the output handler is
     called with status 0 and no sample buffer (82 of 110 frames on incompressible
     noise; none on scrolling text). A forced keyframe can be dropped too and then
     comes out a few frames later (asked at 290, produced at 294), so "keyframe
     wanted" must stay set until a keyframe is actually produced.
   - The normal mode ignores `AverageBitRate` on hard content (20 Mbps at a 4 Mbps
     target) unless `DataRateLimits` is set; it has `ConstantBitRate`,
     `VBVMaxBitRate`, `SpatialAdaptiveQPLevel`, which low-latency mode lacks.
   - LTR: frames carry `RequireLTRAcknowledgementToken` now and then (frames 0,
     241, 292 in a 360-frame run). A frame encoded with `ForceLTRRefresh` and
     `AcknowledgedLTRTokens` came out as a non-sync frame with
     `ReferenceWasRefreshed = 1`. M1 does not need it (the tunnel is reliable and
     ordered); M2 can use it.
   - Encode time for 1080p is 2-9 ms per frame, one frame in, one frame out.
   - Decision for M1: low-latency mode.
4. **HEVC 4:4:4: yes on both ends.** The M3 Pro hardware encoder produces
   `general_profile_idc = 4`, `chroma_format_idc = 3` from `444v` input. In
   low-latency mode it silently encodes 4:2:0 unless `ProfileLevel` is set to the
   string `HEVC_Main444_AutoLevel` (listed as supported, no constant in the SDK
   headers). On M5 (macOS 27.3) `AVSampleBufferDisplayLayer` plays the stream:
   renderer status `Rendering`, no error, and `copyDisplayedPixelBuffer` returns a
   `&8v4` (4:4:4) buffer, against `&8v0` for the 4:2:0 stream. ScreenCaptureKit
   itself only delivers BGRA, `l10r`, `420v`, `420f`, so 4:4:4 means capturing BGRA
   and letting VideoToolbox convert.
5. **Signing: yes for the first half.** `codesign --force --sign "Local Code Signing"`
   runs in 0.05 s with no keychain prompt. The designated requirement is
   `identifier "dev.macremote.host" and certificate leaf = H"<hash>"`, which
   does not depend on the binary, and the host Mac accepts the bundle
   (`codesign --verify`: "satisfies its Designated Requirement") although the
   certificate is not trusted there. Whether the TCC grants survive a rebuild is
   recorded below with spikes 1 and 2.

1. **Capture while locked: yes.** With the host Mac locked, ScreenCaptureKit
   delivered complete frames at the configured 30 fps (310 in 10 s), and the saved
   frame shows the lock screen (clock, user picture, "Touch ID or Enter Password";
   the menu bar says "Your screen is being observed"). Two things to know:
   - While the display sleeps, `SCShareableContent` lists **no display at all**.
     Declaring user activity wakes it and the display is listed about 0.1 s later;
     the host does this on connect and retries for up to 5 s.
   - The lock screen's wallpaper is an animated aerial, so the "idle" lock screen
     is full-screen video at 30 fps. It is a load test by itself.
2. **Input while locked: the pointer works; typing at the password field is
   for the user to try.** After the user granted Accessibility the host
   reports `accessibility granted`, and with the screen locked a pointer event
   sent by the viewer moved the pointer to where it was asked (host log:
   `input check: pointer asked to 756,490 is at 756,490: events are
   delivered`). The host logs this check for the first pointer event of every
   session. Earlier state, kept for the record: the user enabled Screen Recording, but
   `CGPreflightPostEventAccess` and `AXIsProcessTrusted` still report `false` from
   inside `gui/<uid>`, and posted events are dropped (the pointer was asked to go to
   870,668 and stayed at 123,0). Accessibility for "MacRemote Host" has to be
   switched on (System Settings, Privacy & Security, Accessibility; add
   `~/Applications/MacRemoteHost.app` with "+" if it is not listed).
   Then test with the real viewer: move the pointer and type at the lock screen.
5. **Grants survive a rebuild: yes for Screen Recording.** The binary in the
   bundle was replaced several times (spike rebuild, real host, host with new
   options), each signed the same way, and capture kept working without a new
   prompt. Accessibility cannot be judged until it has been granted once.

If 1 or 2 fails, stop and report to the user with what was observed. The fallback
options (a `LoginWindow` agent plus root daemon, or private APIs) change the
project, so they are the user's call.

## Milestones

| | Content | Status |
|---|---|---|
| M1 | Host and viewer in Rust for the "logged in, locked" case, HEVC, adaptive resolution and frame rate, maximum-resolution control. | done: accepted by the user on 2026-12-03, see "M1 acceptance" |
| M2a | The transport in Rust: STUN, birthday punch, signalling over ssh, encryption, pacing, loss recovery. | built, see "Rust transport" |
| M2b | Video as datagrams with selective resend and LTR instead of an ordered stream. | built and measured, off by default (`--datagram-video`): see "Video as datagrams" |
| M2c | Video on a QUIC stream per frame: QUIC resends, the viewer skips ahead with a recovery frame. | built and measured, off by default (`--frame-streams`), recommended as the default: see "A stream per frame" |
| M2d | Standby: pause without giving up the connection, and resume on it. | done 2026-12-15, see "Standby and Resume" |
| M3 | Login window (nobody logged in): root LaunchDaemon holding the connection plus a LaunchAgent limited to the `LoginWindow` session. | later |
| M4 | Lid closed without a display (virtual display), audio, several displays. The clipboard is done, see "Clipboard". | later |

Using the Python tunnel in M1 is **my proposal, not a user decision**. The reason:
it is already measured on this path, and it lets M1 answer the risky macOS
questions first. Both Rust programs then speak plain TCP to `127.0.0.1`, and the
tunnel supplies encryption and pacing. If the user wants the Rust transport first,
swap M1 and M2.

## M1 design

### Layout

```
Cargo.toml                 workspace
rustfmt.toml               120 columns
crates/transport/          the direct path and QUIC on it; see "Rust transport"
crates/clipboard/          the Mac's clipboard for both sides; see "Clipboard"
crates/proto/              wire messages and framing, no macOS code
  src/message.rs           message types
  src/video/               video as datagrams: fragments, the viewer's assembler, the host's memory of sent frames;
                           on a stream per frame: header.rs, the viewer's sequencer (sequencer/: slots, lateness, mending)
  src/codec.rs             byte layout, encode and decode (tests in codec/tests.rs)
  src/framing.rs           whole messages on a byte stream
crates/host/               binary macremote-host (runs on the host Mac)
  src/main.rs              the commands: on, off, status, signal, or run the host
  src/args.rs              the host's options, also checked by `on` (unit tested)
  src/serve.rs             the host itself: permission report, accept loop, status file
  src/agent.rs             the LaunchAgent: install, start, stop, remove; agent/plist.rs: its property list
  src/control.rs           what `on`, `off` and `status` print; status_file.rs: what the running host reports;
                           other_host.rs: stopping a host that launchd does not run
  src/shutdown.rs          on SIGTERM or Ctrl-C the session's connection is closed before exit
  src/session.rs           one viewer connection: wiring of the parts below, adaptation loop
  src/session/io.rs        the connection's threads, what the reader leaves for the loop
  src/session/user_side.rs input and clipboard messages, and that none crosses a pause; typing.rs: the input thread
  src/session/standby.rs   the pause itself: the answer to the viewer, the wait, what it cost the path
  src/session/clipboard.rs the host's clipboard for one viewer; coming.rs: keeps a paste behind its text
  src/capture.rs           ScreenCaptureKit stream, reconfigure on resolution change; capture/gate.rs: its end
  src/encoder.rs           VideoToolbox HEVC session, forced keyframes
  src/encoder/output.rs    frame bytes and parameter sets out of a sample buffer
  src/encoder/request.rs   forced key and recovery frames until one comes out; options.rs: per-frame options
  src/session/video.rs     encoder output to the wire, answers to the viewer's loss reports; outgoing.rs: the writer thread
  src/input.rs             CGEvent injection
  src/adapt.rs             bitrate, resolution and frame-rate controller (pure logic, tests in adapt/tests.rs)
  src/sendq.rs             outgoing queue and its backlog age (pure logic, unit tested)
  src/display.rs           which display is the main one and its size, read by a fresh process
  src/session/picture.rs   keeps the capture going when the system stops it or the main display changes
  src/lock.rs              lock state, locking the screen; power.rs: waking the display, keeping it or the Mac awake
  src/cf.rs, src/log.rs    CoreFoundation helpers, log lines
crates/viewer/             binary macremote-viewer (runs on the viewer Mac)
  src/main.rs              argument parsing
  src/app.rs               NSApplication, window, delegate
  src/app/ui.rs            what the main thread holds; switching between the form and the video
  src/app/connect.rs       the form for the host's address, with the recent hosts and the last error
  src/app/chrome.rs        the window, title-bar pop-up and status text, menus (Disconnect, Edit)
  src/app/session_menu.rs  pause, resume, disconnect; clipboard_menu.rs; pull_down.rs: what both are made of
  src/app/standby.rs       what the window shows during a pause
  src/recent.rs            hosts connected to before (unit tested)
  src/display.rs           AVSampleBufferDisplayLayer, building CMSampleBuffers
  src/input.rs             the content view: NSEvent capture, mapping to proto messages
  src/net.rs               which connection there is; net/serve.rs: one connection and its threads;
                           net/standby.rs: pausing it; net/receive.rs: stream and datagrams in; net/frames.rs: streams
                           per frame in; net/decode.rs: the decoder thread, decode/queue.rs: what waits for it;
                           net/outbox.rs: the way to one host; net/target.rs: which host is wanted;
                           net/route.rs: ssh and the check of a typed address; net/signin.rs: sending the user to
                           the browser when Tailscale wants a sign-in
  src/display/check.rs     decoder without a picture, for the viewer without a window
  src/awake.rs             keeps this Mac awake during a pause
  src/stats.rs             frame delay measurement, feedback (pure logic, unit tested)
scripts/
  common.sh                peer, signing identity (override with MACREMOTE_* variables)
  bundle-host.sh           build, assemble MacRemoteHost.app, sign
  deploy-host.sh           bundle, rsync to the host Mac, run `macremote-host on` there
  host-log.sh              tail the host's log over ssh
  run-viewer.sh            build and run the viewer; the window asks for the host unless MACREMOTE_PEER is set
  pathtest.sh              measure the transport alone on the real path
  measure-video.sh         one run of host and windowless viewer, with a summary of delays and pauses
  bundle-viewer.sh         MacControl.app: the viewer with the host inside it
  build-release.sh         what a release consists of; ci/: steps only the build machine needs
  host/, viewer/           Info.plist of each app
```

Keep each file near 100-200 lines; split when one passes 250 (the user's global
rule). `adapt.rs` and `proto` must have unit tests because they are pure logic.

### Wire protocol (over one TCP connection)

Length-prefixed binary messages: `u32` length, `u8` type, body. Suggested types:

| Direction | Message | Body |
|---|---|---|
| host -> viewer | `Hello` | protocol version, native width and height, lock state |
| host -> viewer | `VideoConfig` | width, height, fps, HEVC parameter sets (VPS, SPS, PPS) |
| host -> viewer | `VideoFrame` | frame number, capture time in microseconds, keyframe flag, HEVC data |
| host -> viewer | `State` | lock state changed, current bitrate (for the status text) |
| viewer -> host | `Input` | key (macOS virtual keycode, down or up, modifier flags), pointer (x and y as 0..1 of the display, buttons held, click count), scroll (dx, dy, pixels or lines) |
| viewer -> host | `MaxResolution` | `auto`, `native`, `1440`, `1080`, `720`, plus the viewer's video area in pixels |
| viewer -> host | `Feedback` | every 250 ms: frames received, frame delay over the lowest delay seen (p50, p95, max), bytes received |
| viewer -> host | `RequestKeyframe` | none |

Both ends are Macs, so sending macOS virtual keycodes avoids a key mapping table.

### Host

- Runs as a LaunchAgent in `gui/<uid>`, from an `.app` bundle (`LSUIElement`) so TCC
  has a bundle identifier to attach the grants to. Listens on `127.0.0.1:<port>`.
- **Capture:** one `SCStream` on the main display, pixel format a bi-planar YCbCr
  that the encoder takes without conversion, `minimumFrameInterval` from the
  current fps, output size from the current rung. SCK only delivers frames when
  the screen changes; send nothing when it does not.
- **Encode:** hardware HEVC, real time, no frame reordering, no periodic keyframes
  (keyframe only at start, on resolution change, on `RequestKeyframe`). Cap the size
  of a single frame; the path drops bursts. A new rung means a new session and a new
  `VideoConfig`.
- **Input:** post CGEvents at the HID tap. Needs the Accessibility grant.
- **Lock:** on connect, declare user activity so a sleeping display wakes. Report
  lock state to the viewer. The lock test itself is item 1 and 2 above.

### Adaptive resolution and frame rate

Signals: the viewer's `Feedback` (frame delay above its own minimum; the clocks of
the two machines are not synchronised, so only the excess is meaningful) and, on
the host, how long frames wait unsent in the socket.

Starting values, to be tuned against `tools/videotest` and real use:

- Bitrate: multiply by 0.8 when p95 frame delay exceeds 80 ms or the unsent backlog
  exceeds 150 ms of video; multiply by 1.08 after 3 s without either. Clamp to
  1-40 Mbps.
- Rungs, highest first, each with the lowest bitrate it is used at:

  | Rung | Lowest bitrate |
  |---|---|
  | native (3024x1964) at 60 fps | 12 Mbps |
  | 1440 at 60 fps | 8 Mbps |
  | 1080 at 60 fps | 5 Mbps |
  | 1080 at 30 fps | 3 Mbps |
  | 720 at 30 fps | 1.5 Mbps |
  | 720 at 15 fps | below that |

- Step down after 1 s under a rung's bitrate; step up after 5 s above the next
  rung's bitrate times 1.2. The viewer's `MaxResolution` is a ceiling on the rung.
- "1080" means height at most 1080 with the display's aspect ratio and even
  dimensions (3024x1964 becomes 1664x1080).

### Viewer

- AppKit through `objc2-app-kit`. One window whose content layer is an
  `AVSampleBufferDisplayLayer`; enqueue each frame as a `CMSampleBuffer` marked to
  display immediately. It decodes in hardware and needs no decoder code.
- **Top bar:** an `NSPopUpButton` in a titlebar accessory with Auto, Native, 1440p,
  1080p, 720p, sending `MaxResolution`. Next to it a status text: current
  resolution, fps, bitrate, frame delay, lock state.
- Capture keys and pointer in the content view and send `Input`. System shortcuts
  such as Cmd-Tab are out of scope for M1.

### Build, sign, deploy

- Build on the viewer Mac (both machines are arm64). Set `MACOSX_DEPLOYMENT_TARGET`
  so a binary built with SDK 27.2 runs on macOS 26.
- `scripts/deploy-host.sh`: build release, assemble `MacRemoteHost.app`, sign with
  the local identity, `rsync` to the host Mac, and run `macremote-host on` there,
  which writes the LaunchAgent plist and bootstraps it (see "Remote control on
  and off").
- Start the tunnel for the session, for example local 7001 to port 7000 on the host Mac,
  then run the viewer against `127.0.0.1:7001`.

## M1 as built (2026-12-03)

State: the code is written, `cargo test` (37 tests) and `cargo clippy -D warnings`
pass. Video works end to end: with the host Mac locked, the viewer on the viewer Mac
showed the lock screen at 3024x1964 through the Python tunnel, and the stream
stepped down and up the ladder on its own. **Not done:** input (waits for the
Accessibility grant, see spike 2), the lock test with the user typing the
password, and a check of the maximum-resolution control by eye.

**Decision by the user, 2026-12-03: replace the Python tunnel with Rust now**,
instead of finishing M1 on it. So the next work is M2's transport. The
measurements that led there are under "First runs on the real host" below.

How to run (as of the Rust transport, which replaced the tunnel the same day):

```
scripts/deploy-host.sh        # build and sign the host, copy it to the host Mac and turn it on there
scripts/run-viewer.sh         # build and run the viewer; its window asks for the host's address
macremote-host on|off|status  # on the host Mac, inside MacRemoteHost.app/Contents/MacOS
scripts/host-log.sh -f        # the host's log: one line every 5 s with size, rates, drops, delay, path
scripts/pathtest.sh           # measure the transport alone with video-like traffic
scripts/measure-video.sh L    # deploy, receive 60 s without a window, summarise delays and pauses
```

Where it differs from the design above, and why:

- **`Auto` versus `Native`.** Both allow the native size, so `Auto` was given a
  meaning of its own: no more pixels than the viewer's window shows. The viewer
  sends its video area with `MaxResolution` (at start, after a resize, on a
  change of the pop-up) and the host picks the smallest of 720, 1080, 1440 that
  still covers it. A change of the setting takes effect at once, on the best
  allowed rung the current bitrate reaches.
- **Start bitrate 15 Mbps**, so a session starts on the native rung (the plan
  gave no start value; the tunnel carried 24 Mbps in the earlier measurement).
  One bitrate cut is followed by a 500 ms hold so that it can show in the
  signals before the next; increases come once a second.
  The congestion signal is the median delay over 50 ms, not p95 over 80 ms
  (see "First runs on the real host").
- **Frames are skipped before encoding** when more than 300 ms of video waits
  unsent on the host. Over an ordered stream a queued frame cannot be dropped
  later without a keyframe, so this is how the frame rate gives way first.
  The host's socket send buffer is set to 128 KB so that a slow path shows up
  in that queue.
- **Encoder mode** is the low-latency rate control from spike 3. Its frame
  drops are counted and logged. A keyframe request stays pending until a
  keyframe comes out, and when the screen is still (ScreenCaptureKit sends
  nothing then) the last picture is encoded again to produce it.
- **Every keyframe is preceded by a `VideoConfig`**, so the viewer can start at
  any keyframe and a new size needs no extra signalling.
- **The cap on single-frame size is not implemented.** Low-latency mode has no
  `VBVMaxBitRate`, and `DataRateLimits` there is untested. In M1 the tunnel
  paces what it sends, so a large keyframe costs delay, not loss; M2 sends
  datagrams itself and needs this solved.
- **4:4:4 is behind `--chroma444`** (`scripts/deploy-host.sh --chroma444`), off
  by default until its cost at the native size has been measured.
- **Cursor.** The host's cursor is part of the picture and the viewer hides its
  own over the video while connected; `--keep-cursor` shows both.
- **Keys.** Every key the viewer window receives goes to the host, Command
  shortcuts included (Cmd-Q, Cmd-W), so the viewer is closed with its window
  button or its menu. Shortcuts macOS takes first (Cmd-Tab, Spotlight) do not
  reach it, as planned.
- **Decoding has its own thread** in the viewer. On the reader thread the
  decoder's start-up (about 240 ms) delayed the arrival timestamps of the
  following frames and looked like congestion.

### First runs on the real host (2026-12-03)

All with the host Mac locked, so the content was the animated lock screen.
`scripts/deploy-host.sh --verbose` logs every feedback message; `--bitrate N`
holds a bitrate instead of adapting.

- **The Python tunnel is the weak part.** At a fixed 12 Mbps its agent on
  the host Mac sat at 99% of one core while the host was capturing and encoding,
  and the frame delay climbed from 20 ms to 1.3-2.4 s over about 10 s, fell back
  when the host started skipping frames, and climbed again. In another run it
  carried 24 Mbps for 20 s at a 21-25 ms median and then collapsed the same way;
  later it collapsed at 6 Mbps. Its own report showed up to 31% of packets resent
  and dozens of timeouts in the bad stretches. The reference test
  (`tools/videotest/run_video_test.sh`, 12 Mbps, host idle) run in between was
  fine: p50 6-10 ms, p95 18-38 ms once settled. Why the tunnel does worse with
  the real host than with the reference source was not found.
- **The tunnel's TCP leg hides the backlog.** macOS grows a loopback receive
  buffer up to 4 MB (`net.inet.tcp.autorcvbufmax`), so seconds of video can sit
  between the host and the tunnel before the host's own queue shows anything.
  The host's backlog signal stayed at 0-90 ms while the viewer saw 1 s.
- **p95 is the wrong congestion signal over a resending tunnel.** Single frames
  are 40-170 ms late all the time without a queue building; with p95 > 80 ms the
  stream walked down to 720p at 15 fps and 1 Mbps within 40 s on a path that was
  fine. The controller now uses the median (> 50 ms) and ignores feedback
  covering fewer than 3 frames. It also raises the bitrate by 2% instead of 8%
  when close to the rate that last caused congestion.
- **Over-cutting while a queue drains (fixed with the Rust transport).** After a
  collapse the delay stays high for seconds while the backlog empties, and the
  controller kept cutting 20% every 500 ms: 40 Mbps to 1.4 Mbps in 5 s, then a
  slow climb. `adapt.rs` now skips a cut when the congestion reading (the larger
  of median delay and host backlog) is at least 10 ms under the previous one;
  tests in `adapt/drain_tests.rs`.
- A frame's delay rises with its size even on a good path (about 20 ms median at
  12 Mbps and 30 fps), because the tunnel paces the packets of one frame out.
- `scripts/run-viewer.sh` first probed the tunnel's port with `nc`, which opened
  real sessions on the host; it now waits for the tunnel's "forwarding" line.
- `crates/host/src/encoder.rs` (283 lines) and `capture.rs` (253) were over the
  250-line mark; session set-up moved to `encoder/session.rs` and the
  shareable-content query to `capture/content.rs` (now 208 and 211 lines).

## Rust transport (2026-12-03)

State: built and in use. `crates/transport` replaces `tools/natprobe forward`;
host and viewer no longer speak TCP at all. 90 unit tests and
`cargo clippy --workspace --all-targets -- -D warnings` pass. With the host Mac
locked, a viewer without a window (`scripts/run-viewer.sh --headless 90`)
received the lock screen for 85 s at 30 fps: after a lossy first five seconds
(2.8% lost, median delay 49 ms) it ran 20 s at 1440p and then at 3024x1964 with
19-27 Mbps, at a median frame delay of 11-32 ms per five seconds, until a loss
episode in the last five (329 ms). A pointer event it sent arrived. The Python
package stays in `tools/` as the reference and for raw-path experiments; no
script uses it any more.

### How a connection is made

1. The viewer runs `ssh <peer> "$HOME/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host" signal`.
   That command only joins its standard input and output to the Unix socket
   `~/.macremote/signal.sock` (directory mode 0700), on which the host, running
   as the LaunchAgent, waits. The host listens on no network port. Nothing but
   signalling passes through ssh, and it ends once the direct path is up.
2. Signalling is one line of text per message (`crates/transport/src/signal.rs`):
   the viewer sends a nonce and a token, the host the SHA-256 of a certificate it
   has just made; both report what STUN says about their NAT.
3. The side whose NAT maps per destination opens 256 sockets towards the other
   side's public address; the other side sends up to 2048 probes to random ports
   of its public IP, 2 ms apart, and stops at the first answer. Typical: the
   whole connection, STUN included, is up 3.3-5 s after the viewer starts.
   If both NATs keep one port per socket, the same exchange runs with one known
   socket (written and unit tested, not tried on a real pair of such NATs).
4. QUIC (`quinn` 0.11) runs on the punched socket: the host is the server, the
   viewer accepts only the certificate with the signalled fingerprint and then
   presents its token on the one two-way stream. Host and viewer read and write
   that stream with blocking calls from their existing threads.

Keepalives go every 2 s (the mapping dies after 90-150 s of silence); a silent
connection is dropped after 8 s. A viewer that quits closes the connection, so
the host's session ends at once.

### The two things that had to be checked about quinn

- **It runs on an existing UDP socket: yes.** `Endpoint::new` takes a
  `std::net::UdpSocket`; `Endpoint::new_with_abstract_socket` takes our own
  wrapper around it, which is what is used.
- **Its pacing does not cope with this path: no, replaced.** The grounds, from
  strongest to weakest:
  - quinn's pacer (read in `quinn-proto`'s `connection/pacing.rs`) releases at
    least 10 packets at once, waits on an ordinary timer until its bucket is
    full again, and keeps no credit for a timer that fires late. On macOS
    ordinary timers do fire late: on the host Mac a 1 ms sleep took 1.5 ms in a
    LaunchAgent (`ProcessType Interactive`) and 9 ms in a process started over
    ssh (2 ms: 3 and 18 ms); through tokio, 1 ms became 3 ms and 18 ms. Neither
    a QoS class nor `task_policy_set` with latency tier 0 changed that.
  - Cubic and BBR on quinn's own pacing were compared in runs made before the
    test's sender was fixed (see "A mistake worth remembering"), so their delay
    figures cannot be trusted. Their counts can: at 12 Mbps Cubic saw 95
    congestion events in 20 s and held its window near 60 kB; BBR without a
    limit lost 3%.
  - With our pacer underneath and the sender fixed, one 20 s run each at
    12 Mbps: Cubic median 7 ms, p95 21 ms, p99 96 ms; BBR lost 5.1% (median
    17 ms); our controller median 8.5 ms, p95 22 ms, p99 61 ms. One run each is
    thin evidence; `--cc cubic` and `--cc bbr` remain for repeating it.

  What is used instead:
  - **A pacer of our own under QUIC** (`pacer.rs`): QUIC hands each packet to a
    queue of 32, and one thread sends them one by one, each spaced by its size
    over the pacing rate (60 Mbps by default, `--pace` on the host).
  - **That thread has the time-constraint (real-time) policy** (`realtime.rs`).
    With it, a wait ends 12-30 microseconds after its deadline on the host Mac
    both in a LaunchAgent and over ssh, at about 5% of one core for 5000
    wake-ups a second. This is the finding that made even pacing possible
    without the busy loop the Python tunnel needed (99% of a core).
  - **A controller that does not back off on scattered loss**
    (`congestion.rs`): it opens QUIC's window fully, which also switches quinn's
    own pacer off, and lowers our pacing rate by 20% only after a 100 ms round
    that lost more than 10%, never below 1.5 times what was delivered in the
    last second, and raises it 5% per round afterwards. What may be in flight is
    bounded by a 256 kB send window, which is also what makes a slow path show
    up as backlog in the host's own queue (no hidden buffer as with the TCP leg).

### Measurements

`scripts/pathtest.sh` (frames from the host Mac at 30 fps, sizes 0.6-1.4 of the
mean, one frame six times larger every 5 s; delay is the excess over the lowest
seen; pacing 50 Mbps, the default before it became 60):

| Setting | Median | p95 | Over 100 ms | Lost |
|---|---|---|---|---|
| 12 Mbps, 30 s | 8 ms | 28 ms | 3 of 900 frames | 0.8% |
| 15 Mbps, 20 s | 9 ms | 36 ms | 2 of 600 | 0.1% |
| 24 Mbps, no large frames, three runs of 12-15 s | 16-17 ms | 32-43 ms | none | 0.05-0.2% |
| 24 Mbps, large frames, two runs of 15 s | 20 and 39 ms | 66 and 96 ms | 3 and 18 of 450 | 0.06 and 1.6% |
| 24 Mbps, large frames, one run of 30 s | 62 ms | 152 ms | 140 of 900 | 2.1% |

The last row is the limit of what was tried: a source that does not adapt, with
600 kB frames, fell behind for most of that run. The same setting did well in
the two shorter runs, so results at 24 Mbps depend on what the path is doing.

For comparison, the Python tunnel's reference run at 12 Mbps with an idle host:
median 6-10 ms, p95 18-38 ms; with the real host encoding it collapsed to 1-2 s.

What the path itself does (same day, peer to local):

- Loss does not follow the rate. Sending without pause at a pacing rate of 20,
  30, 40, 50 and 70 Mbps lost 0.19, 0.02, 0.56, 0.76 and 0.32%; at about 90 Mbps
  (window-limited) 0.05-1.4%.
- Back-to-back bursts of full-size packets, 40 bursts each: sizes 1 to 16
  arrived whole 38-40 times of 40; 32 packets 34 times, 64 packets 36 times.
  Local to peer every burst arrived whole.
- Loss comes in episodes of about a second, roughly once or twice a minute in
  these runs. Over an ordered stream such an episode costs a few hundred
  milliseconds of delay (329 ms and 376 ms seen with the real host) because
  every lost packet holds back what follows until it has been sent again.

A mistake worth remembering: the first pathtest runs showed a 20-25 ms median
whatever was changed, because the test's own sender used `thread::sleep` in a
process started over ssh and sent its frames in clumps. Check "sender late" in
the report before believing a delay figure.

### Video as datagrams with LTR (M2b)

Built on 2026-12-03 at the user's request; see the section "Video as
datagrams" further down for the design and what the measurements say. In
short: it works, it is better after an outage and not better under partial
loss, so the ordered stream stays the default.

### A stream per frame (M2c)

Built on 2026-12-03 as the next step the datagram measurements pointed to; see
"A stream per frame" further down. In short: the best delay tail of the three
ways, the same pause after an outage as the ordered stream, recommended as the
default but not yet switched.

### M1 acceptance (2026-12-03)

One session of 3 min 46 s in the real viewer window, the host Mac locked at the
start. The user's verdict: unlocking worked and it was fairly good to use.
From the host's log of that session:

- The screen was unlocked 7 s after the session started. The user typed the
  password in the viewer; this session typed nothing.
- The maximum-resolution control: 1080p gave 1664x1080, 720p gave 1110x720 at
  30 fps, Auto (window 2035 px high) went back to 3024x1964, each within a
  millisecond of the viewer's message.
- Over the session: 18-58 frames a second sent, 0.1-15 Mbps, median frame
  delay 2-14 ms in 39 of 44 five-second lines; the other five 19-97 ms. Loss
  0-2.1% per line; the pacing rate left 60 Mbps once (53 Mbps). No frame was
  skipped or dropped by the encoder.
- The stream stepped down by itself once (3024x1964 to 1440p after a line
  with 81 ms). Stepping back up by itself was seen in the headless runs, not in
  this session, because the user changed the ceiling soon after.

Seen in that log and fixed afterwards: when the screen is quiet the encoder
sends far less than its target (1-5 Mbps against 40), and the controller kept
raising the target because nothing went wrong. The target then said nothing
about what the path carries, and the next full-screen change was encoded at up
to 40 Mbps (97 ms and 53 ms lines after such changes). Now, above the start
bitrate of 15 Mbps, the target rises only while the encoder's output over the
last second is at least half of it (`adapt.rs`, `session/usage.rs`, tests in
`adapt/idle_tests.rs`). Below 15 Mbps it still rises on a quiet screen, so the
picture gets its full size back after trouble without waiting for movement.
Checked on the real host with the unlocked, still desktop: the target stayed at
15.0 Mbps for 40 s over 0.01-0.7 Mbps of video. That a busy stream still raises
its target is covered by unit tests only; it was not run again on the animated
lock screen, because that would mean locking the host Mac.

### Not done or not verified

- `scripts/deploy-host.sh` once left the host stopped: it started the
  LaunchAgent while the old one was still going down, the start failed, and the
  script reported nothing. It now waits for the old service to be gone, retries
  the start and exits with an error if launchd does not list the host. The
  failure was seen once in eight deploys and the fix has run once. That logic
  now lives in `macremote-host on` (`crates/host/src/agent.rs`).

- The cap on single-frame size is still not implemented. A large keyframe is
  paced out at 60 Mbps (600 kB take 80 ms), which costs delay, not loss. With
  video as datagrams it costs more: about 500 fragments that all have to
  arrive.
- 60 Mbps as the pacing rate is a choice, not a measured optimum: loss did not
  differ between 20 and 70 Mbps.
- IPv6, and a pair of NATs that both map per destination (the punch then
  reports that no direct path is possible).

### Layout of `crates/transport`

```
src/lib.rs            offer() for the viewer, answer() for the host
src/signal.rs         signalling messages; signal/channel.rs: a channel with time limits
src/ssh.rs            viewer side: the command on the host Mac, over ssh; ssh/signin.rs: Tailscale's sign-in check
src/local.rs          host side: the Unix socket and the relay that `signal` runs; local/claim.rs: one host per socket
src/stun.rs, nat.rs   STUN binding requests; classifying the NAT from the answers
src/probe.rs          the punch packets
src/punch.rs          the prober; punch/opener.rs: the side with many sockets
src/path.rs           roles and order of the punch
src/secure.rs         one-time certificate, fingerprint pinning, token
src/quic.rs           QUIC endpoint on the punched socket, serve() and dial()
src/pacer.rs          the paced socket under QUIC; pacer/trace.rs: MACREMOTE_PACER_TRACE=1;
                      pacer/testloss.rs: MACREMOTE_TEST_LOSS, added loss for measurements, and
                      after a 100% episode when the first packet came
src/realtime.rs       precise waits on a time-constraint thread
src/congestion.rs     the pacing-rate controller
src/conn.rs           blocking reader, writer and handle for host and viewer
src/datagram.rs       unreliable datagrams next to the stream
src/frames.rs         a one-way stream per frame, abandoning and stopping; frames/receive.rs: the receiving end
src/bulk.rs           large data nobody waits for (the clipboard), served after everything else
src/bin/pathtest.rs   macremote-pathtest, used by scripts/pathtest.sh
```

## Video as datagrams (M2b, 2026-12-03)

State: built, 136 unit tests and two hardware tests pass, run on the real pair
in about 25 sessions. **Off by default.** `scripts/deploy-host.sh --datagram-video`
switches it on; the viewer takes whichever the host sends.

### Design

- A frame is cut into fragments of one QUIC datagram each
  (`proto/src/video/fragment.rs`). Every fragment repeats the frame's header:
  number, kind (key, recovery, delta), the number of the frame its chain starts
  at, capture time, whether the host wants it confirmed. A key frame's bytes
  start with its `VideoConfig`.
- The viewer's `Assembler` (`proto/src/video/assembler.rs`, pure logic) puts
  frames together and hands them to the decoder in order. It asks for missing
  fragments again (`Resend`: a hole at once, the end of a frame once a later
  frame shows up or after 15 ms of silence, a frame lost whole as a whole) and
  repeats a request after a round trip plus a quarter.
- It gives a frame up, and with it every frame built on it, when nothing of it
  has arrived for six such repeats (at least 250 ms), when it is 600 ms old,
  or when three frames in a row were lost whole. It then sends `Recover`.
- The host keeps the last second of frames (`proto/src/video/sent.rs`) to
  answer `Resend`; resent fragments go out before new ones. On `Recover` the
  encoder makes the next frame from a long-term reference the viewer has
  confirmed (`ForceLTRRefresh`), or a key frame when it has none. The viewer
  confirms a frame (`Confirm`) only after its decoder took it.
- `host/src/encoder/request.rs` keeps a key or recovery request pending until
  such a frame really comes out, as before for key frames.
- Protocol version 2: `Feedback` carries frames lost and repaired, and there
  are the three new messages. A version 1 viewer is refused.

### What was checked

- **A recovery frame decodes without the frames before it.** Hardware test on
  the viewer Mac (`cargo test -p macremote-host -- --ignored hw_`): encode 90
  pictures, drop frames 60 to 62, ask for recovery; a decoder that never saw
  them decodes the recovery frame and all after it to within 0.63 of 255 of
  the source. A decoder that only skips frame 60 fails with -12909 on the
  next frame, so frames after a gap must never be fed to it. Sizes there
  (720p, synthetic): key frame 15.7 kB, recovery 4.3 kB, ordinary 3.2 kB.
- **Across the two Macs.** The viewer without a window now decodes every frame
  with a VideoToolbox session and counts refusals. In all sessions, with up
  to 69 recoveries in one, it reported "refused 0": recovery frames from the
  M3 Pro's encoder decode on the M5, also across changes of resolution.
- On the real host at 20 Mbps and native size a recovery frame was about 160
  fragments against 70 to 100 for an ordinary frame.
- Not checked: the window's `AVSampleBufferDisplayLayer` with recovery frames
  by eye; ordinary desktop use, where frames are a few fragments; 4:4:4;
  reconnecting; how often the M3 Pro's encoder hands out tokens (on the M5:
  on every frame, as long as each is confirmed).

### Measurements

`scripts/measure-video.sh`, 60 s each, the lock screen at a fixed 20 Mbps and
3024x1964, datagram and stream runs in turn. Loss was added on the viewer's
socket (`MACREMOTE_TEST_LOSS`, see `transport/src/pacer/testloss.rs`) so that
both modes meet the same loss; the path's own loss comes on top. "Pauses" are
gaps of more than 100 ms between two frames.

20% of packets lost for one second in every ten:

| Mode | Delay p95 | p99 | Worst | Pauses (in all) | Longest | Frames lost |
|---|---|---|---|---|---|---|
| datagrams | 164 ms | 242 ms | 320 ms | 24 (3.5 s) | 377 ms | 11 |
| datagrams | 179 ms | 284 ms | 452 ms | 12 (1.8 s) | 540 ms | 12 |
| stream | 90 ms | 122 ms | 167 ms | 10 (1.1 s) | 132 ms | 0 |
| stream | 84 ms | 134 ms | 170 ms | 3 (0.4 s) | 144 ms | 0 |

Two stream runs half an hour earlier under the same added loss were worse
(worst 488 and 644 ms, 1.7 and 2.5 s of pauses), so the path's state matters
as much as the mode. Datagram runs never beat the stream runs next to them.

Every packet lost for 300 ms in every ten seconds:

| Mode | Delay p95 | p99 | Worst | Pauses (in all) | Longest | Frames lost |
|---|---|---|---|---|---|---|
| datagrams | 44 ms | 159 ms | 223 ms | 13 (3.4 s) | 472 ms | 62 |
| datagrams | 32 ms | 74 ms | 191 ms | 9 (2.7 s) | 435 ms | 61 |
| stream | 122 ms | 441 ms | 500 ms | 12 (3.2 s) | 509 ms | 0 |
| stream | 91 ms | 424 ms | 540 ms | 6 (2.4 s) | 558 ms | 0 |

No added loss, adapting, 40 s each on a quiet path (0.06% and 0.13% lost):
datagrams p95 32 ms, worst 62 ms; stream p95 29 ms, worst 94 ms.

What this says:

- **After an outage datagrams are better.** The viewer skips what it missed
  and shows a recovery frame; the stream delivers the missed 300 ms late and
  takes about half a second to catch up. The picture stands still about as
  long either way.
- **Under partial loss with large frames they are not.** A 20 Mbps frame is 70
  fragments, at 20% loss nearly every frame needs repair, and QUIC's own
  resending does that better than the resending written here: it is driven by
  acknowledgements, ours by a timer, and ours sent about 45% more than was
  missing because a request is repeated while its answer still waits in the
  host's queue.
- The path itself was worse than in the morning: round trip 19 to 31 ms
  (11 to 16 then), and real outages with the round trip at 200 and 860 ms.

### Faults found by running it

- The viewer's datagram thread wrote its requests to the stream itself and
  stood still whenever that write waited: up to 3.7 s without a picture. All
  writes now go through a writer thread (`viewer/src/net.rs`), which also
  takes input events off the user-interface thread's hands.
- Giving a frame up after 100 ms was far too early at a 25 ms round trip: 69
  recoveries and 385 lost frames in one minute. The waits now follow the
  round trip (`assembler/timing.rs`).

### If this is taken further

The measured weakness is the hand-written resending. Two ways on:

1. Keep datagrams and repair the resending: the host drops a request for a
   fragment that is still queued or left less than a round trip ago, and the
   viewer notices a lost answer from the answers that overtake it.
2. One QUIC stream per frame instead of datagrams: QUIC resends within each
   frame as it does today, the send window still pushes back on the host, and
   the viewer can still drop frames and ask for recovery. This is the
   recommendation; the assembler's ordering and recovery logic carries over,
   the fragment and resend code goes. Built and measured: see "A stream per
   frame".

## A stream per frame (2026-12-03)

State: built, 161 unit tests pass, measured on the real pair (below).
**Off by default.** `scripts/deploy-host.sh --frame-streams` switches it on; the
viewer takes whichever of the three ways the host uses.

### Design

- Each frame goes on a one-way QUIC stream of its own
  (`transport/src/frames.rs`): a 21-byte `StreamHeader` (the datagram mode's
  `FrameInfo` plus the body length, `proto/src/video/header.rs`), then the
  frame; a key frame's bytes start with its `VideoConfig`. QUIC resends what
  is lost inside a stream. None of our own resending code is used.
- Every stream has a priority of its own, older frames first, all below the
  two-way stream's 0: an older frame's bytes and repairs go out before a newer
  frame's, and input and control messages never wait behind video.
- `FrameStreams::send` blocks while the connection's send window is full, as
  a write on the one stream does, so the age of the host's send queue stays
  its congestion signal. `abandon_below(n)` resets every stream below `n`,
  also those already written in full and waiting for acknowledgement.
- The viewer's `Sequencer` (`proto/src/video/sequencer.rs`, pure logic; chain
  mending in `sequencer/mend.rs`) hands frames to the decoder in an order it
  can take. The give-up rule:
  - A whole delta frame that follows the last one shown is always shown.
  - A whole key or recovery frame is shown at once when the frames before it
    are not ready; their streams are stopped.
  - A reset stream, a gap in the numbers or a stream that does not read as a
    frame breaks the chain: what builds on it is dropped and `Recover` sent.
  - Lateness, not repair, decides giving up: when the oldest wanted frame, or
    a frame just shown, is `behind_ms` past its capture time (measured against
    the quickest recent frame, `sequencer/baseline.rs`), the viewer sends
    `Recover` and keeps showing in-order frames until the answer replaces
    them. `behind_ms` is `(150 + 2 * rtt)` clamped to 200..600 ms, so 200 ms
    on this path; `MACREMOTE_BEHIND_MS` overrides it for tuning runs.
  - `Recover` goes out at most once per `recover_repeat_ms` (200 ms here). A
    key or recovery frame is never given up for being late. Nothing is asked
    before the first stream, since the host may be sending another way.
- The host on `Recover` in this mode (`session/video.rs`, `skip_ahead`): when
  the newest key or recovery frame is older than what the viewer asks from,
  the encoder makes a recovery frame and delta frames are held back until it
  comes out; every stream below it is reset and the queue emptied of older
  frames (counted as "frames unsent"). Otherwise only what is older than the
  newest restart is let go.
- The viewer allows 512 incoming one-way streams, the host none. The viewer
  has a third receiving thread (`viewer/src/net/frames.rs`).
  `MACREMOTE_TRACE_VIDEO=1` makes it say what it asks for and where it stands
  when the picture stops.

### What quinn does here (read in quinn 0.11.12, quinn-proto 0.11.19)

- The send window is connection-wide: `StreamsState::write_limit` is
  `send_window - buffered_data` summed over all streams, and a reset gives a
  stream's share back at once. So the host's backlog signal works as before.
- A stream's share shrinks only as its acknowledged prefix grows. With one
  stream per frame a lost packet in frame N no longer holds the window for N+1.
- Streams are served by priority from a heap; equal priorities take turns
  packet by packet. Hence one priority per frame.
- `STOP_SENDING` does not reset the sender's stream: quinn only makes later
  writes fail, and a stream already finished and dropped keeps resending its
  lost packets. `frames.rs` (`watch_over`) holds each written stream until
  `stopped()` resolves or it is abandoned, and resets it.
- Dropping a `SendStream` finishes it, which would deliver a cut-short frame
  as if it were whole; an abandoned write is reset explicitly.
- `accept_uni` reports every stream up to the highest one seen, in order,
  also those nothing has arrived of. The sequencer relies on that to see gaps.
- The probe timeout runs from the last ack-eliciting packet and doubles. With
  the 256 kB window full after about 100 ms of a 20 Mbps outage, probes go out
  roughly 50, 150 and 350 ms later.

### Measurements

`scripts/measure-video.sh`, 60 s each, the host Mac locked at 3024x1964, the
three modes in turn (stream, datagrams, a stream per frame, then the reverse),
2026-12-03 08:16-09:01Z. Added loss as in "Video as datagrams"; "path loss" is
what the host's QUIC counted, added loss included. Every one of the 36 runs
said "refused 0".

20% of packets lost for one second in every ten, fixed 20 Mbps:

| Mode | Delay p95 | p99 | Worst | Pauses (in all) | Longest | Frames lost | Path loss |
|---|---|---|---|---|---|---|---|
| stream | 118 ms | 205 ms | 270 ms | 6 (0.7 s) | 158 ms | 0 | 2.3% |
| datagrams | 97 ms | 152 ms | 199 ms | 10 (1.2 s) | 159 ms | 0 | 2.4% |
| per frame | 82 ms | 128 ms | 191 ms | 8 (1.0 s) | 140 ms | 0 | 2.5% |
| per frame | 135 ms | 187 ms | 227 ms | 38 (5.5 s) | 324 ms | 90 | 5.5% |
| datagrams | 108 ms | 179 ms | 337 ms | 8 (1.0 s) | 222 ms | 0 | 2.3% |
| stream | 111 ms | 190 ms | 258 ms | 9 (1.1 s) | 165 ms | 0 | 2.2% |
| stream | 102 ms | 154 ms | 222 ms | 2 (0.2 s) | 121 ms | 0 | 2.2% |
| datagrams | 143 ms | 198 ms | 293 ms | 7 (1.2 s) | 430 ms | 10 | 2.3% |
| per frame | 81 ms | 125 ms | 183 ms | 4 (0.5 s) | 121 ms | 0 | 2.1% |

In the second per-frame run the path lost 2 to 9% of packets on its own, also
in the five-second spans without added loss; in every other run those spans
were near 0%. It is the only run of the three modes with a cascade: 11
recoveries, each a frame of 175 to 225 kB (twice a delta frame) that needed
the same repairs, so the frames after it were late again.

Every packet lost for 300 ms in every ten seconds, fixed 20 Mbps:

| Mode | Delay p95 | p99 | Worst | Pauses (in all) | Longest | Frames lost |
|---|---|---|---|---|---|---|
| stream | 93 ms | 476 ms | 740 ms | 11 (3.5 s) | 705 ms | 0 |
| datagrams | 42 ms | 109 ms | 145 ms | 10 (2.6 s) | 459 ms | 50 |
| per frame | 37 ms | 88 ms | 267 ms | 11 (3.2 s) | 657 ms | 54 |
| per frame | 34 ms | 88 ms | 212 ms | 6 (2.2 s) | 484 ms | 41 |
| datagrams | 53 ms | 117 ms | 201 ms | 13 (3.2 s) | 404 ms | 61 |
| stream | 88 ms | 474 ms | 528 ms | 8 (3.0 s) | 541 ms | 0 |
| stream | 40 ms | 516 ms | 604 ms | 5 (2.9 s) | 619 ms | 0 |
| datagrams | 29 ms | 44 ms | 107 ms | 6 (2.1 s) | 437 ms | 46 |
| per frame | 34 ms | 76 ms | 358 ms | 5 (2.4 s) | 697 ms | 51 |

Pacing held at 10 Mbps (`--pace 10`), adapting from 15 Mbps, no added loss:

| Mode | Delay p95 | p99 | Worst | Pauses (in all) | Longest | Frames lost |
|---|---|---|---|---|---|---|
| stream | 66 ms | 454 ms | 642 ms | 4 (0.5 s) | 132 ms | 0 |
| datagrams | 80 ms | 397 ms | 521 ms | 7 (1.0 s) | 306 ms | 0 |
| per frame | 75 ms | 144 ms | 205 ms | 4 (0.6 s) | 202 ms | 28 |
| stream | 111 ms | 401 ms | 630 ms | 1 (0.1 s) | 127 ms | 0 |
| datagrams | 104 ms | 402 ms | 552 ms | 5 (0.7 s) | 156 ms | 0 |
| per frame | 60 ms | 151 ms | 206 ms | 8 (1.1 s) | 289 ms | 32 |

No added loss, two runs per mode fixed at 20 Mbps and two adapting: p95 29 to
62 ms and worst 66 to 215 ms in every mode, apart from single pauses of 400
and 514 ms in two datagram runs and a worst of 790 ms in one adapting stream
run, events on the path itself. The stream per frame never asked for a
recovery in these four runs.

### Why the picture stands still after an outage

For the third round of outages the test-loss hook printed when the first packet
arrived after each outage, and the viewer when a frame came after a pause:

- Ordered stream: the first packet came 51 to 150 ms after the outage ended.
  The send window (256 kB) is full after about 100 ms of a 20 Mbps outage, the
  host then has nothing it may send, and the path's return is only noticed
  when QUIC's probe timeout fires; it doubles with every probe.
- Datagrams: 0 to 13 ms. They are not held by the send window, so packets
  are on the wire when the path returns.
- Stream per frame: 2 ms twice, when the viewer had asked to skip ahead
  during the outage (a frame was half there, so it knew it was waiting) and
  the host was still sending the recovery frame as the path returned. The
  picture stood still 377 and 383 ms. Once the recovery frame had gone out
  whole into the outage and the host fell silent again: 115 ms, a pause of
  532 ms. Twice the outage fell between two frames, so the viewer had nothing
  to wait for and did not ask: 27 and 66 ms, and since the viewer asked only
  once the old frames came, pauses of 385 and 697 ms.

### What this says

- **The delay tail is the best of the three.** Under partial loss the worst
  frame was the lowest in all three rounds (183 to 227 ms against 222 to 270
  for the stream and 199 to 337 for datagrams). After outages its p99 (76 to
  88 ms) is that of datagrams; the stream's is 474 to 516 ms. Under a path
  slower than the bitrate it kept p99 near 150 ms where both others reached
  400 ms, by skipping two or three times while the rate control stepped down.
- **The picture stands still about as long as with the stream after an
  outage**, longer than with datagrams. The cause is that the host falls
  silent once the send window is full and notices the path's return only by
  the probe timeout; the sequencer's rule adds to it only when the outage
  falls between two frames.
- **Skipping can cascade on a path that keeps losing.** One run in three under
  20% loss, on a path that also lost a few percent on its own.
- **The rate control still sees congestion.** With pacing held at 10 Mbps it
  stepped down to 1664x1080 and held 6.5 to 9 Mbps, as with the stream; the
  viewer skipped two or three times in the first 1.5 s, while the bitrate was
  still above what the path carried, and never after. In the adapting runs without added loss the
  target moved as in the other modes. What was not tried: a path that stays
  congested while the bitrate cannot go lower.
- Recommendation: **make the stream per frame the default**. Its delay was
  never worse than the ordered stream's and its tail after outages is that of
  datagrams; it keeps QUIC's resending and needs none of our own. Its two
  weak spots, the pause after an outage and the cascade, have causes that
  were seen in the traces. Not switched: the host still defaults to the
  ordered stream until the user decides.

### If this is taken further

1. Keep the path busy while the send window is full. Two ways, not built:
   - A small datagram every 10 to 20 ms while the host's writer waits for the
     window, so that the path's return is noticed by acknowledgement instead
     of the probe timeout. It helps the ordered stream as well. Datagrams are
     not held by the send window, and the congestion window here is left open
     (`congestion.rs`), so they go out: the datagram runs saw their first
     packet 0 to 13 ms after each outage. The viewer already ignores a
     datagram that is not a fragment. This is the recommended next step.
   - The host skips ahead by itself when its backlog passes 150 to 200 ms:
     resets what is on its way and makes a recovery frame, without waiting for
     the viewer, which also covers outages in both directions. On its own it
     does not help when the recovery frame goes out whole before the path
     returns (the 115 ms case above), and it could add skips under heavy
     partial loss.
2. Damp the cascade: after a recovery, wait longer than `behind_ms` before
   asking again, for instance twice as long for a few seconds.

### Not verified

- `behind_ms` of 200 ms is reasoned, not tuned; only one value was run.
- That older-first priorities behave as read in quinn: no test, only the source.
- The window's `AVSampleBufferDisplayLayer` with this mode, reconnecting, 4:4:4,
  ordinary desktop use with small frames.
- Outages in both directions: the test hook loses only what arrives at the
  viewer, so the viewer's request to skip ahead always reached the host.
- A path that stays congested at the lowest bitrate, where skipping and the
  rate control might work against each other.

## Remote control on and off; choosing the host (2026-12-03)

Asked for by the user before more features: the host Mac turns being
controlled on and off from a command line that ships in the app, and the
viewer asks for the host's address instead of having it fixed in a script.

### On the host Mac

The binary inside `MacRemoteHost.app/Contents/MacOS/macremote-host` is the
command line. The permissions belong to the app, so `on` refuses to run from a
copy outside an app bundle.

- `macremote-host on [options]` checks the options (`args.rs`), writes
  `~/Library/LaunchAgents/dev.macremote.host.plist` for that binary and those
  options, replaces a running host, and waits until launchd runs it. It then
  prints the pid and the permissions the new host reported.
- `macremote-host off` stops the host and removes the plist: nothing listens,
  any session ends at once, and it stays off after the next login. The user
  chose this over a host that keeps running and refuses.
- `macremote-host status` says on or off, the options, Screen Recording and
  Accessibility, and who is connected since when. The command runs with the
  terminal's permissions, not the app's, so the running host writes these to
  `~/.macremote/host-status` (`status_file.rs`) when it starts and when a
  viewer comes or goes.
- There is one host per signalling socket: it holds a lock next to the socket
  for as long as it lives (`transport/src/local/claim.rs`), and another that is
  started there ends at once. Before, a host opened like any app, as macOS does
  itself with "Quit & Reopen" after a permission is granted, took the socket from the
  agent's unnoticed: `status` had no details, its sessions were not in the log,
  and `off` left it running. The agent's host goes first: it stops one that was
  started by hand and takes its place. `off` stops both, and `status` names the
  one viewers reach. Hosts from before 2026-12-14 hold no lock, so they are not
  noticed; a new host still takes the socket from them.
- A viewer that reaches a Mac where it is off is told "remote control is off
  on this Mac; turn it on there with `macremote-host on`".
- A stopped host (SIGTERM from launchd, or Ctrl-C) closes the session's
  connection before it exits (`shutdown.rs`). Before, the viewer looked at a
  still picture for 5 to 10 s until its idle timeout; now it learns within
  the 1.6 s that `off` takes over ssh.
- `scripts/deploy-host.sh` copies the app and runs `on`; the plist template
  in `scripts/host/` is gone.

### In the viewer

- Without `--peer` (and without `MACREMOTE_PEER`) the window shows a form:
  the address (`user@host` or an ssh config name), the hosts connected to
  before (`~/Library/Application Support/MacRemote/recent-hosts`, newest
  first, eight at most), and a Connect button that Return also presses.
- A typed address is checked first (`net/route.rs`, `check_peer`): no spaces,
  not starting with a dash, and ssh gets it after `--`. A first attempt that
  fails returns to the form with the reason; when ssh itself failed (exit
  status 255) the reason is ssh's own last line, such as "Could not resolve
  hostname". An address is added to the recent hosts only once the host
  answered. A connection that drops later is retried as before.
- The application menu has Disconnect, which returns to the form; an Edit
  menu lets the address be pasted. While the video has the keyboard every
  Command key still goes to the host.
- `--peer` and `--headless` work as before, so the measurement scripts do not
  change; `run-viewer.sh` passes `--peer` only when `MACREMOTE_PEER` is set or
  for `--headless`.

### What was checked on the real pair

`on` over ssh with the permissions kept; `status` while a viewer was
connected; `off` during a session (the viewer saw the close at once and its
reconnects got the "off" message); `on` with a misspelled option and from a
copy outside the app (both refused). In the window, driven through the
accessibility tree: an address with a space, a host that does not resolve, a
host with remote control off (each shown in the form), a good address (video
at 34 fps), Disconnect, and Quit (the host logged the end of the session
within a second). Unit tests: 172 in the workspace.

Not checked: the form by eye, a host behind an ssh config alias, an ssh key
that is refused, and `on` run in the host Mac's own Terminal on a machine
where the permissions were never granted (the prompts should come from the
host process, as before).

## Tailscale sign-in and sleeping displays (2026-12-14)

Two reasons why a viewer could not connect, both reported by the user.

### Tailscale SSH wants a sign-in

- With Tailscale SSH in "check mode" the server lets ssh in only after the user
  has signed in again in a browser, every 12 hours by default. ssh prints the
  address on standard error and waits in silence; the viewer gave up after its
  15 s limit for the host's first answer.
- `transport/src/ssh/signin.rs` reads that message. The time limit stops while
  the sign-in is open (`Hold` in `signal/channel.rs`), for five minutes at most,
  and Disconnect ends the wait at once.
- The viewer opens the address in the default browser and says so in its status
  text. Only `https://login.tailscale.com/` is ever opened, because the text
  comes from the other machine. A control server of one's own is not recognised.
- An attempt opens one tab. If it ends with the sign-in still open, the viewer
  returns to the form instead of trying again, also after a lost connection:
  every attempt gets a new address and would open another tab.
- `--headless` and `pathtest` wait the same way; the address is in ssh's output.

### The main display is replaced while the host runs

- When a Mac's only lit display, an external one, sleeps, macOS puts a virtual
  display with a new ID in its place and takes it away when the real one wakes.
- In a process that was running by then `CGDisplayCopyDisplayMode` returns
  nothing for the new main display, so every session ended with "cannot read
  the main display's size" until the host was restarted. Measured in two
  processes across the change, one of them with a reconfiguration callback and
  a run loop: no mode in either, while `CGMainDisplayID` and `CGDisplayBounds`
  stayed right. A process started afterwards reads the mode.
- So the host asks a fresh copy of itself (`macremote-host display-size`, see
  `display.rs`). It also wakes the display as soon as a viewer signals, seconds
  before the session looks at it, and during a session it starts the capture
  again when another display becomes the main one, with a new `Hello` if the
  size differs.

### What was checked

On the real pair: the failure reproduced with the earlier host; the new host
reached while the virtual display stood in (the real one woke 2 s before the
session began, video at 3840x2160, a pointer event arrived). With a stand-in
for ssh that prints Tailscale's lines: the viewer waited 20 s and then
connected, and the window opened the default browser within a second. Unit
tests: 180 in the workspace.

Not checked: a real Tailscale check from request to acceptance (the wording of
the request is from a real one, that of the acceptance from memory of
Tailscale's documentation; if it differs the connection still goes on), and a
display that changes in the middle of a session.

## Clipboard (2026-12-14)

- The viewer's title bar has a clipboard button: send, get, and "Sync Automatically", which is off
  at every start and outlasts a lost connection.
- `crates/clipboard` is one thread per side that owns the pasteboard. It polls the change count
  every 400 ms while watching, as macOS has no notification for a copy. What it writes itself is not
  a change, so nothing goes back and forth. What was copied before watching began is not sent.
- What a password manager marks as concealed or transient (nspasteboard.org) is never sent
  automatically, only when the user presses Send. The marks and the change count are looked at again
  after the read: macOS can hold a read until the user answers, and gives what is there by then.
- For the same reason everything that is asked of the clipboard says what it is for: the connection,
  and for what happens by itself also the setting it comes from. Whether that still holds is looked
  at before a read, after it and before the clipboard is replaced, on both Macs. So nothing is read,
  sent or replaced for a host that is gone, or by itself after the user switched that off.
- The viewer takes text from the host only when it asked for it, once per request, or sync is on.
- Messages: `RequestClipboard` and `WatchClipboard` to the host on the ordered stream; `Clipboard`
  either way and `NoClipboard` with the reason back, apart from it (`transport/src/bulk.rs`). At most
  1 MB of text (`MAX_CLIPBOARD_LEN`); a longer one is an invalid message, and neither it nor what comes
  after it is taken in that session.
- The text goes in parts of 32 KB, each on a QUIC stream of its own with the lowest priority, the next
  once the one before it was acknowledged. Priority alone is not enough: the send window is shared by
  all streams, and a text that fills it blocks the writes of the others.
- Input can now overtake the text, so the viewer announces it on the ordered stream
  (`ClipboardComing`), and the host holds a key pressed with Command, and the input after it, until the
  text is on the clipboard, for at most 5 seconds. Paste from a menu with the mouse is not held.
- Protocol version 4. A new viewer accepts hosts from version 2 on and leaves the button disabled
  before version 4; an older viewer refuses a version 4 host. Version 3, with the text on the ordered
  stream, was never released.

Checked on the real pair, with version 3, a second, temporary host and pasteboards of their own: send,
get, both directions automatically, nothing while it is off, no echo, and a version 2 host. The host read the
real clipboard (macOS 26.7.3) without a prompt from macOS. Not checked: text near the limit on the
real path, and a Mac where macOS does ask. For version 4 see the next section.

## What one session leaves to the next, and what holds up what (2026-12-14)

From a second review of the branch; all seven findings held.

- The decoder thread outlives the connections, and every host numbers its frames from 0. What waits for
  it belongs to one connection and goes with it, and what it says about a frame goes to the host that
  sent it or to nobody (`viewer/src/net/decode/queue.rs`).
- A decoder that is 300 ms behind jumps to the newest key or recovery frame that waits. Without one it
  goes on in order and asks for a key frame, at most every 2 seconds. Beyond 48 MB everything that waits
  is dropped. The window's layer takes frames without waiting, so this is for when it stands still.
- Disconnect and Connect only hang up, on the main thread; the reader thread waits for the closing packet
  to leave. From then on nothing that still waits reaches the old host or this Mac's clipboard.
- The threads that receive video look at their clocks every 5 ms only while the assembler or the
  sequencer waits for something (`waiting()`), otherwise every 250 ms. The one for datagrams ends when
  the host turns out to send its video another way. No change of the protocol was needed for it.

Measured on one Mac over loopback: the viewer's network code against a stand-in for the host, both ends
pacing at 10 Mbps, two runs each, before (commit e960f64) and after:

| | before | after |
| --- | --- | --- |
| Longest delay of input while 1 MB of text is sent | 928 and 959 ms | 28 and 28 ms |
| Time for that text | 933 and 963 ms | 900 and 902 ms |
| `disconnect()` holds the main thread for | 201 and 202 ms | 0.1 ms or less |
| Wakeups per second, connected, still picture | 335 and 335 | 18 and 18 |

The text takes a round trip for each 32 KB, so on a fast path it is slower than before.

On the real pair (direct path, round trip 17 to 22 ms, the host locked, 3024x1964 at 58 fps), against a
temporary second host with a pasteboard of its own, one run:

- 1 MB took 0.94 s to the host and 0.86 s back. The pointer on the host was at most 13 ms later than at its
  quickest during the first second after Send (median 3 ms), as before it; the host skipped no frame, its
  backlog stayed at 0 ms and the viewer lost nothing.
- A key with Command pressed 140 ms after Send, and the pointer move after it, were done 1 ms after the
  text was on the clipboard; a move just before the key was done at once.
- Automatic both ways, and nothing either way after switching it off. `disconnect()` in the middle of 1 MB
  returned at once and left the host's clipboard as it was; connecting again worked.

Not checked: Paste in an app on an unlocked host, a Mac where macOS asks, the window, and battery life.

## The switch for this Mac (2026-12-14)

The form's lower part turns the host on this Mac on and off and shows what `macremote-host status`
says: missing permissions, who is connected. `viewer/src/this_mac.rs` runs the host's command line; the
released app carries the host in `Contents/Helpers` and installs it to `~/Applications` when it is
switched on and differs from the one there, or the one there does not run. The copy is made in a
directory of its own next to it. "Off" is shown only when no host is installed or its command line says so: a host that
still runs after being switched off shows as on, so that it can be turned off, and when the command
line cannot be asked the form says that and why. `macremote-host on` from the switch uses no options, so
options given on the command line before are gone after switching off and on.

Checked: the switch in the window against a stand-in for the command line, and the installation in a
unit test. Not checked: the switch with the real host, and the first start on a Mac without permissions.

## Direct path and Tailscale compared (2026-12-14)

Question: what does the direct path gain over the relay Tailscale falls back to between these two
networks? The results are in the README; this is how they were made.

- Same tool, transport and traffic both ways: `macremote-pathtest`, 30 fps, one frame in 150 six times
  larger, the controlled Mac sending. `--window 1024` on both, because the app's 256 kB send window
  allows only about 17 Mbps at a 125 ms round trip and would have held the relay back.
- Through Tailscale both ends have to learn their addresses inside the VPN. A STUN server on one
  Mac's Tailscale address does that, and the ordinary set-up then meets there:

  ```
  cd tools && /usr/bin/python3 -m natprobe.stunserver <tailscale address> 13478 13479
  scripts/pathtest.sh --window 1024 --mbps 12 --seconds 20 --stun <address>:13478,<address>:13479
  scripts/pathtest.sh --window 1024 --mbps 12 --seconds 20
  ```

- Router facts come from `tailscale netcheck` on both Macs (`MappingVariesByDestIP`, `PortMapping`, IPv6)
  and from `natprobe run` on 2026-12-03 for the failed plain punch.
- `tailscale ping` before, between and after: 50 of 50 through the relay in Hong Kong, 79-204 ms, median
  97 ms. On 2026-12-03 most were 84-90 ms.

Medians, with the lowest and highest run in brackets:

| | Direct | Tailscale |
|---|---|---|
| 12 Mbps, 5 runs: round trip | 23.8 ms (23.6-24.4) | 123.7 ms (120.8-124.7) |
| frame delay p50 | 8.3 ms (6.7-9.6) | 9.4 ms (8.9-11.7) |
| frame delay p95 | 20.8 ms (16.6-35.5) | 71.9 ms (35.0-79.8) |
| frame delay p99, worst | 74.5, 201 ms | 119.8, 247 ms |
| 24 Mbps, 3 runs: round trip | 27.5 ms (26.4-28.7) | 366.5 ms (352.8-369.6) |
| frame delay p50 | 33.5 ms (28.4-77.1) | 251.8 ms (234.7-253.1) |
| frame delay p95 | 182 ms (156-200) | 285 ms (256-341) |

- Three more rounds at 12 Mbps ran while programs were being compiled on the viewing Mac and are left
  out. They were worse for Tailscale (p95 up to 160 ms), so leaving them out is in its favour. Other
  programs kept that Mac busy during all runs, which touches both ways alike.
- At 24 Mbps neither way is comfortable with the large window: the direct path had 27% of frames more
  than 100 ms late, against 1 of 4200 over 70 s on 2026-12-03 with the Python tunnel.
- The direct round trip was 24 ms, against 11-16 ms on 2026-12-03. Not looked into.
- Not measured: Tailscale with a direct connection of its own, and the real app through Tailscale.

## Standby and Resume (2026-12-14)

The user leaves for a while: both displays may sleep, the host can be locked, and the direct path stays,
so that coming back needs no ssh, STUN, birthday punch or handshake. The task is `tasks/standby.md`.

### Design

- Protocol version 5: `Pause` (with or without locking) and `Resume` to the host, answered with `Paused`
  and `Resumed`, all on the ordered stream. Each waits for the answer to the one before. A new viewer
  still takes hosts from version 2 on and leaves Pause disabled before version 5; an older viewer
  refuses a version 5 host, so both Macs have to be updated.
- Only the ordered stream keeps its order, so `Paused` says what came before it elsewhere: the number of
  the first video frame after the pause, and how many clipboard messages the host had begun to send. The
  viewer drops whatever is below these, also when it arrives after `Resumed`. In the other direction the
  host counts the texts that were announced (`ClipboardComing`) before `Resume`.
- Viewer: the pause closes the outbox, the way to the host that everything which has to wait for something
  holds on to. What is sent through it later is lost, and the resume opens a new one. The decoder thread
  takes the picture away itself, after the one it may be working on.
- Host: the reader thread stops input and clipboard at once, drops what still waits and lets go of every
  key and button. The loop then stops capture and encoder, locks if asked to, and answers. Nothing is sent
  in the pause but a `State` when the screen is locked or unlocked. On `Resume` it wakes the display and
  goes the way of a lost capture: the display's size is read again, and the new encoder session starts
  with its parameter sets and a key frame. Keys are now let go at the end of every session too.
- Sleep: both sides hold `PreventUserIdleSystemSleep` in the pause and the host lets go of
  `PreventUserIdleDisplaySleep`. Both end with the pause or the connection, and with the process.
- The keep-alives are QUIC's own, every 2 s from both ends.
- Locking uses `SACLockScreenImmediate` of the private `login.framework`, as there is no public call. The
  screen counts as locked only when `CGSSessionScreenIsLocked` says so within 3 s; otherwise the viewer shows
  in orange that the host is not locked. The pause goes on all the same.
- A connection that ends in the pause is not opened again by itself: that would wake the host's display
  and show its screen while nobody is there. The viewer returns to the form and says why.
- The pause is no proof that the path carries more, so the bitrate is kept and has to be proven again.

A review of the branch found eight places where this did not hold, most of them in the moment between two
steps. What follows from it:

- `Resumed` means that the capture runs, not that it was tried: while the display is not there yet the host
  goes on trying every 2 s, and the viewer stays at "Resuming…" without giving keys and pointer back.
  There is no time limit; Disconnect works meanwhile.
- The host answers `Pause` only after the input thread has finished the event it was at and let go of
  everything. Closing a capture waits for the picture that is just being handed to the encoder
  (`capture/gate.rs`): after a pause and a resume it would have passed for a new one.
- A text and what it belongs to are settled under one lock, the one a pause takes too: on the host the
  text's number and its stretch between two pauses, on the viewer the message's number and the outbox.
- Nothing on the clipboard's thread keeps a session's stretch alive. macOS can hold that thread up in a
  read for minutes, and a text waiting behind it would have been put on the clipboard after the session.
- That the host could not lock its screen is also said to a user who resumes before the host has answered:
  while it resumes, and in the title bar for 3 s afterwards.
- A connection lost while resuming leaves this Mac's cursor visible until there is a host again.

Not closed: a text whose writing to the clipboard has begun when the pause comes is still written. That is
one call to macOS, and it counts as before the pause.

Found on the way: after a failed first attempt the viewer showed the error and tried again every three
seconds all the same, also with a Tailscale sign-in left open. `Target::holds` did not know that the host
had been given up. Fixed.

### What was checked

Host and viewer on one Mac over loopback, with a local STUN server, a stand-in for ssh, pasteboards of
their own and drawn pictures instead of the screen; the rest is the real code, hardware encoder included.

| | Result |
| --- | --- |
| Pause and resume three times, in each of the three ways video can travel | no frame in the pause, none lost, no recovery asked for |
| From Resume to the first new picture | 75 to 108 ms, most of it the loop's tick and the drawing |
| 310 s of standby | the same connection; 308 packets and 10.6 KB sent, 10.6 KB received, about 34 bytes/s each way |
| 1 MB of text under way in both directions when the pause begins, 8 times | all 16 dropped; the next text arrived within 4 ms each way |
| Clipboard sync on, something copied on both Macs in the pause | neither passed on; sync went on afterwards |
| The host stopped, or killed, in the pause | one message and no new attempt; `pmset -g assertions` lists neither process |
| The window | form, video, pause, resume, failed lock and disconnect, rendered from the real window |

Once more after the fixes of the review, in the same way, with locking and posting of input replaced by log
lines as well. The pictures carry a mark that says which capture drew them, read from the decoded picture:

| | Result |
| --- | --- |
| Pause and resume three times, in each of the three ways video can travel; in the second pause a picture is held up on its way to the encoder for 0.7 s | no picture in the pause, after it only those of the new capture, none lost or refused |
| From Resume to the first new picture | 124 to 134 ms |
| The capture does not start after Resume for 6 s | three tries, the viewer stays at "Resuming…", then goes on over the same connection; Disconnect works meanwhile |
| Two keys and a button held, the pause in the 50 ms in which the input thread looks at its first event | all three let go 83 ms before `Paused`; a key sent in the pause is never pressed |
| The lock fails, and the user resumes before that is known | the warning is in the window while it resumes and in the title bar after it |
| A read of the host's clipboard held up as by a question from macOS, with a text waiting behind it, across the end of the session and across a pause | the text is not written; the next one is |
| 1 MB under way both ways when the pause begins, 8 times; sync on with copies on both Macs in the pause | nothing crosses; sync goes on afterwards |
| 310 s of standby | the same connection; 307 packets and 10.6 KB sent; both hold only `PreventUserIdleSystemSleep` |
| The connection lost while resuming, in the real window | this Mac's cursor stays visible, and is hidden again once there is a host; without the fix it was hidden |

Unit tests cover delayed messages, the failed lock, hosts that cannot pause, and the end of the connection
in every state. Undoing each of 18 parts of the design in a copy made a test fail for 17; the other only ends
the polling of the host's clipboard, of which nothing is told anyway.

On the real pair, across both NATs, with the new host installed (macOS 27.3, both permissions kept) and a
viewer without a window driven by a script. The host's screen was locked before and stayed so; its display is
3840x2160, the video went on the ordered stream at 58 fps:

| | Result |
| --- | --- |
| Pause for 5 s, 30 s and 966 s | the same connection each time, no signalling, STUN or punch; no frame lost or refused |
| The host's display in the longest one | off for 15 min 42 s by itself, woken by Resume |
| From Resume to the first new picture | 202, 494 and 511 ms, the last with the display asleep |
| Traffic in 966 s | 957 packets and 33.0 KB sent, 33.2 KB received, about 34 bytes/s each way |
| What keeps the host awake | `PreventUserIdleSystemSleep` in the pause, neither of the two after the session |
| Frame delay after the longest pause | median 8 ms, p95 49 ms, worst 233 ms; before it p95 was 12 ms |

Then with the window, the user having unlocked the host. What arrives there was read from the event counters of
its window server:

| | Result |
| --- | --- |
| Pause and Lock Host on an unlocked Mac | locked for real, `locked: true, lock_failed: false`; Resume showed the lock screen and the user unlocked it |
| Keys, pointer and clicks after Resume | done; a key sent through the window was pressed and released once |
| A key sent in the pause | not done, nor after Resume; no key or button was left held |
| Both displays asleep, the host locked by Pause and Lock Host (the user's trial, 2026-12-15) | a pause of 1532 s, the host's display off for 25 min and the viewer's for 20 min 49 s; Resume went on over the same connection, 52 KB each way in the pause |
| Disconnect from standby | the window went to the form, the host ended the session, neither Mac was kept awake, nothing connected again by itself; Connect worked afterwards |

A second viewer that connects meanwhile waits 15 s and then says "no answer from the other side": the host
serves one at a time, a paused one too, and says nothing to the next.

### Not checked

- A screen that macOS does not lock when asked: only with a stand-in.
- That the Macs go to sleep as usual afterwards; only that nothing is held any more.
- Keys held down at the moment of the pause on a real host.
- A real capture that does not start after Resume: only with a stand-in for the capture.

To repeat it on the real pair, choose Pause and Lock Host, wait, and Resume. The host's log then has
`Paused {…}` and `resumed after … of standby` with the packets and bytes of the pause, and no line about
signalling or a direct path in between. The viewer prints `resumed: the first picture came after … ms`.

## Order of work and what "done" means

1. Spikes 1-5 above; results written into this file.
2. `proto` with round-trip tests.
3. Host capture and encode, checked by logging frame sizes and rates on the host Mac.
4. Viewer shows the stream through the tunnel.
5. Input.
6. Adaptation and the maximum-resolution control; `adapt.rs` unit tested, then a
   run with the path loaded to see rungs change.
7. The lock test with the user.

M1 is done when, with the host Mac logged in and locked, the user opens the viewer
on the viewer Mac, sees the lock screen, types the password, and continues working;
the top-bar control limits resolution; and under load the stream steps down and
back up instead of stalling.

## Limits on what a session may do

- It cannot grant Screen Recording or Accessibility, and must not type the user's
  password. Ask the user to do both. The existing Screen Sharing tunnel (from
  `tools/`: `/usr/bin/python3 -m natprobe forward --peer user@host --listen 5901 --target 127.0.0.1:5900`,
  then `vnc://localhost:5901`) works at the lock screen and is the way back in
  if a test leaves the host Mac locked.
- Tell the user before locking or unlocking the host Mac's screen.
