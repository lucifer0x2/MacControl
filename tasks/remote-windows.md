# Remote Window alongside Remote Desktop on macOS

Planned, 2026-12-15. Open a window from another Mac alongside local apps and optionally the full
Remote Desktop. Turn Desktop off and back on independently while the window remains usable.
Each remote window gets its own Dock and Command-Tab entry, using the host app's icon with a small
MacControl icon in the **bottom-right corner**. The original local app keeps its usual icon.

## Session controls and acceptance criteria

Add a **Remote Desktop** switch to the viewer's connection form and session controls. Default it
on for the existing desktop workflow. Keep **Open Remote Window…**, the switch, clipboard controls,
Pause, Resume and Disconnect reachable from the viewer menu even with the desktop view closed.
The switch applies to this viewer session. Preserve the separate **Allow this Mac to be controlled**
switch and the host's existing on/off commands.

| User action | Required result |
| --- | --- |
| Connect with Desktop on | The existing desktop opens, including lock-screen control. |
| Connect with Desktop off | The picker opens without any desktop capture or transmission. Selecting a window starts only its stream. |
| Open a window while Desktop is on | Both views update concurrently over the same QUIC connection. Only the focused view sends input. |
| Turn Desktop off while both are open | Clear the desktop image immediately. Stop desktop capture, encoding, sending, decoding and input. The remote window stays open and interactive. |
| Turn Desktop on again | Show a fresh desktop keyframe on the same connection. Keep the window, its video stream and its Dock entry intact. |
| Close the last remote window | Leave Desktop running if enabled. Otherwise return to the picker with no active video and keep the session connected. |
| Pause or Disconnect | Pause suspends all views together. Disconnect ends the session and closes all local views. Neither quits a remote app. |

Keep Desktop off through Standby, wake, automatic reconnect, capture errors and window closure.
If the host locks, clear window content and the picker. When Desktop is off, show a locked state
with an explicit action to enable Desktop for the user to unlock the Mac. When already on, Desktop
continues to show the lock screen. Revalidate window identity after unlock before restoring control.

## What Wormhole documents

| Behavior | Implication for MacControl |
| --- | --- |
| The [picker](https://wormhole.buildmac.app/setup) opens with ⌃⌥⌘Space or from the menu bar. [Each window](https://wormhole.buildmac.app/) gets its own switcher entry, the app icon marked in the host's color, a border and a host label. | Start with a searchable picker in the viewer. Use our badge and a host label. Add a configurable shortcut later. |
| [Clicks raise the original window](https://wormhole.buildmac.app/known-issues) and can change Spaces. [Resizing changes the original](https://wormhole.buildmac.app/faq). The remote menu bar is absent. | Tell the user when control will affect the other Mac. Offer an explicit switch to Desktop for unsupported UI. |
| [Command-Q closes the local view, Command-W closes the source window](https://wormhole.buildmac.app/known-issues). Without Accessibility the window is view-only. | Give the local close button and remote close command distinct meanings. Show the control state. |
| The [release history](https://wormhole.buildmac.app/changelog) reports blank windows after sleep and clicks reaching the wrong window when two windows overlap exactly. Version 1.7.1 reverted changes that broke input for some users. | Test identity, focus and wake before adding simultaneous windows. |

These are vendor descriptions through 1.7.2, without hands-on testing. The sources do not establish
Wormhole's process model, capture API or codec. The design below is for MacControl.

## First release

Use the existing Apple silicon and macOS 14+ baseline. The first release must support **one remote
window plus an independently switchable desktop**. Start with an already-open, standard window
on the host's current Space and main display, even if another window covers it.
Defer hidden, minimized and full-screen sources, launching apps, remote menu bars,
file transfer and cross-Space activation. Keep existing text clipboard controls with automatic sync off
by default. Explain that the clipboard belongs to the whole Mac.

1. Open the picker. Search by app or window title. Pick a result to open a native, movable,
   resizable window titled with the app, document and host. For example, a remote TextEdit document
   appears beside local TextEdit. Only the remote icon carries the MacControl badge.
2. Moving, minimizing or hiding the viewer acts locally. Finishing a resize asks the host to resize
   the real window. If refused, fit the actual image without stretching it. A click can raise the
   source on the host, so this mode shares the logged-in desktop and its focus.
3. Keep ⌘Tab, ⌘`, ⌘H, ⌘M and ⌘Q local. The local red button and ⌘Q detach this view and leave
   the remote app running. Forward ⌘S and ⌘W to the verified source. Label ⌘W clearly in the menu.
   For standard title bars, try covering the source traffic lights with the local controls while
   preserving the source toolbar. Verify hit areas. Keep custom title bars out of scope if ambiguous.

## Implementation order

### P0. Prove the Dock behavior and input targeting on one Mac

- [AppKit's window Dock tile](https://developer.apple.com/documentation/appkit/nsdocktile) represents
  a minimized window. Try a signed, regular AppKit helper per remote window in `Contents/Helpers`.
  Launch [separate instances](https://developer.apple.com/documentation/appkit/nsworkspace/openconfiguration/createsnewapplicationinstance)
  and set each [application icon](https://developer.apple.com/documentation/appkit/nsapplication/applicationiconimage)
  dynamically. Test two instances alongside the original local app. Verify separate entries, correct
  icons, activation and independent quit in both Dock and ⌘Tab. Check the actual switcher names too.
  A new process alone does not prove how macOS groups or caches icons. If grouped, try distinct
  helper bundle IDs fixed at build time. Never edit a signed bundle at runtime.
- The viewer currently ships without a custom icon in `scripts/viewer/Info.plist` or the bundle
  scripts. Supply the MacControl artwork for both app and badge. Start at one third of the icon
  width with a contrasting rim. Check small Dock sizes, Retina, light and dark backgrounds.
- Use two synthetic windows from one app with identical titles and bounds. Match the chosen
  ScreenCaptureKit window to an Accessibility window and verify actual focus after raising it.
  [Activation can fail](https://developer.apple.com/documentation/appkit/nsapplication/activate%28%29).
  Check the frontmost window at the pointer too. If identity is ambiguous, keep that target view-only.
  Record which apps and OS versions pass before committing to the helper and focus designs.

### P1. Share one connection across independent views

- In `transport/src/signal.rs` and `transport/src/lib.rs` negotiate support for independent views in
  the existing SSH offer and answer, including when starting with Desktop on. Today's decoder ignores
  extra fields. With Desktop off, require explicit support before proceeding to QUIC. For older hosts,
  explain the limitation and offer Desktop only by explicit choice. Disable unsupported controls.
  Keep protocol 5 for existing desktop peers and negotiate a new message version only for capable
  peers. Test both upgrade orders. Put window messages and size limits in `crates/proto`.
- In `host/src/session.rs` wait for the initial requested views before starting capture on a negotiated
  session. Allow zero views while picking. Keep transport, session lifecycle and clipboard shared.
  Give Desktop and each window separate capture, encoder, video queue, decoder and feedback state.
  Route frames, configuration, recovery, resolution limits and input by view ID and generation across
  supported video delivery modes. Share a bandwidth budget and prioritize the focused view.
- Make start and stop requests idempotent. On Desktop off, reject old desktop frames immediately
  in the viewer. On the host, release desktop-held input, stop its pipeline, purge queued desktop
  work and acknowledge the stopped generation. Drop late frames and callbacks even after re-enabling.
  Apply the latest requested state after rapid toggles. Keep the window pipeline running throughout.
  If a second encoder cannot start, report the failure and preserve the working view.

### P2. Open the selected window

- Provide the picker both before and during desktop viewing.
  After authentication and unlock, list eligible windows from `SCShareableContent`. Filter system
  UI, known password managers and untitled windows on the host. Send bounded names and session-only
  handles. Revalidate at open. Never log titles, icons or content. Fetch the selected app's
  [icon](https://developer.apple.com/documentation/appkit/nsrunningapplication/icon) on the host.
  Bound PNG bytes and decoded dimensions. Composite the badge locally even if a generic base is needed.
- In `host/src/capture.rs` and `session/picture.rs`, add a [single-window filter](https://developer.apple.com/videos/play/wwdc2022/10155/)
  keyed to that source. Keep restarts bound to it. Use frame content bounds and scale, exclude
  shadows and preserve aspect ratio. Feed window pixel dimensions to the existing adaptive HEVC path.
- Keep one QUIC session in the viewer. Pass compressed video and control messages over private local
  IPC to the helper, which reuses the viewer decoder and display layer. Bound queues, return feedback
  and recover from a fresh keyframe on overflow. End the helper when the owner exits. Sign inside out.

### P3. Add control, resize and recovery

- For window input, map the displayed content rect to normalized coordinates, then to live host
  window bounds in points. Include pointer position for scrolling.
  Ignore padding and local chrome. Test how the captured title bar interacts with local controls.
- In `viewer/src/input.rs` reserve local shortcuts before forwarding. In `host/src/session/typing.rs`
  recheck the selection, focus and geometry immediately before injection, including after a paste
  wait. Today's HID events in `host/src/input.rs` are global. A focus check and event delivery can
  race. Test focus theft under load and block control where targeting cannot be verified.
- Request size in points at the end of live resize. Read back the actual size, update the encoder
  after it settles and wait for a matching frame before accepting pointer input. Suppress resize echoes.
- Transfer input ownership on focus changes. Release the previous view's keys and buttons and drop
  its pending input, including delayed pastes. Block input behind unseen dialogs. Closing one view
  invalidates only its work. On lock, pause or disconnect suspend window input and clipboard work.
  Resume a suspended view with fresh configuration and keyframe after validating its source.

### P4. Follow-up after the first release

Extend the same per-view lifecycle to several remote windows alongside optional Desktop.
Throttle background views. Test two windows of the same remote app next to its local copy.
Add support for related sheets and pop-ups only after verifying ownership.

## Verification

- Exercise every row in [Session controls and acceptance criteria](#session-controls-and-acceptance-criteria)
  on loopback and two Macs. Animate two synthetic sources independently. Repeat Desktop on/off
  ten times while interacting with the window. Verify one QUIC connection, no repeat signalling,
  no window stream restart and no stuck keys or buttons. Check host counters for desktop capture,
  encoding and newly submitted video bytes. All must stay flat after the stop acknowledgement
  while window frames advance. Verify late desktop frames never appear after a toggle.
- Unit and loopback tests with synthetic fixtures cover malformed icons, stale IDs, resizing, delayed
  events, peer versions, missing permissions and interrupted sessions. Assert zero desktop frames in
  a window-only session, including before selection, on capture failure, after wake and on reconnect.
- Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo fmt --all -- --check`. Run `scripts/bundle-viewer.sh` and verify nested signatures.
- On two Macs across NAT, check the badge and switching beside the same app locally, overlapping
  windows, focus changes while typing, drag, scroll, shortcuts, Vietnamese Telex, an unsaved document
  dialog, scale changes, resize refusal, standby and loss of connection. Require zero events delivered
  to another window in these tests. Check local close leaves the remote document open.
- Compare selection-to-first-frame, input-to-visible-change, frame delay, bitrate and CPU against
  Desktop on the same path. Record OS versions, failures and untested cases. Retest Desktop including
  lock-screen control and [Standby](standby.md). Use synthetic documents and a private pasteboard.

## Local implementation while the user is away

When assigned a local-only run, implement and test the first release through P3 using synthetic
windows, a mock host and loopback. Keep the user's existing edits. Test concurrent streams,
Desktop off at startup, toggling, focus changes and recovery. Use a private pasteboard and
temporary directories. Use only test processes started for this run. Do not contact the other
Mac, deploy, change permissions, lock or unlock a screen, handle passwords, commit or push.

Run the verification commands above and `cargo test --locked --offline -p macremote-host --
--ignored encoder::hw_tests::hw_ --test-threads=1`. Exercise the new code end to end over
loopback with real QUIC, hardware HEVC and two independently marked synthetic sources. Check
the markers after decoding and the desktop counters over ten toggles. If a local GUI session
and existing permissions allow, also exercise the helper, capture, focus and resize against
test windows. Report simulated input separately from events received by the test windows.

If a check needs an interactive login, approval or a second Mac, record it as pending and
continue independent work. Hand off the changes, checks actually run, failures and a short
list of remaining real-pair checks. Keep those acceptance criteria open until verified.

## Deliverables and authority

Work in the MacControl checkout on a feature branch assigned at implementation time. Deliver the
two feasibility results first, then code, regression tests, packaging, user instructions and measured
limits for each phase. Preserve SSH signalling, direct UDP, existing bundle IDs and signing, with no
new network listener. Follow `AGENTS.md` for permissions, deployment and screen locks. Install,
deploy, commit or push only when asked.
