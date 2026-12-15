# Remote windows: design

How one QUIC connection carries Desktop and a remote window side by side. The requirements, the
acceptance criteria and the verification plan are in [the task](../tasks/remote-windows.md); this
file holds the decisions behind the code. What was measured or tried is under "Results".

## Terms

- **View**: one picture with its own capture, encoder, video numbering, decoder and feedback.
  `view: u16`; 0 is Desktop, the viewer numbers windows from 1 and never reuses a number within a
  connection.
- **Generation**: `u32`, chosen by the viewer, rises with every start of a view. A stopped view that
  starts again has a higher one. Everything that belongs to a view carries both numbers, and either
  side drops what does not match the current pair.
- **Views session**: both ends said `views=1` while signalling. Otherwise it is a **legacy session**,
  which stays byte for byte what protocol 5 was: the host captures the display at once, no envelope.
- **Handle**: `u64`, random, names a window for one connection only. Never a window ID or a title.
- **Geometry**: `u32`, counts the sizes a window has had within one generation.

## Signalling

`offer` and `answer` get a field `views=1`; a missing field reads as 0, and an old decoder skips it.
`transport::Options` says whether views are required (Desktop starts off). If they are and the
answer lacks them, `offer` fails with its own error before STUN and the punch, and the viewer offers
Desktop as an explicit choice. `Connection` tells both sides whether the session has views.
`Hello.version` is 6 in a views session and stays 5 in a legacy one.

## Messages of a views session

| Direction | Message | Meaning |
| --- | --- | --- |
| viewer → host | `StartView { view, generation, source, cap, view_width, view_height }` | `source` is Desktop or a window handle. A generation not above the highest seen for the view is ignored. |
| viewer → host | `StopView { view, generation }` | Stops that generation and any older one. Always answered, also when nothing ran. |
| viewer → host | `FocusView(Option<(view, generation)>)` | Who may send input. Anything else that sends input is ignored. |
| viewer → host | `ListWindows { request }` | Answered by `Windows { request, locked, windows }`. |
| viewer → host | `ResizeWindow` (in the envelope) | Asks for a size in points, with a request number. |
| host → viewer | `ViewStarted { view, generation, width, height }` | The source is valid and its capture runs. |
| host → viewer | `ViewStopped { view, generation, reason }` | Nothing of this generation follows. Reasons: asked, source closed, locked, not available, no permission, capture failed, encoder failed. |
| host → viewer | `WindowState` (in the envelope) | Geometry, size in points and pixels, the first frame number of that geometry, whether the window can be controlled and if not why, the answered resize request. |
| host → viewer | `AppIcon` (in the envelope) | PNG, at most 128 KiB and 256 × 256 pixels, checked on both sides. |
| both | `View { view, generation, message }` | The envelope. Holds only messages about one view: `VideoConfig`, `VideoFrame`, `MaxResolution`, `Feedback`, `RequestKeyframe`, `Resend`, `Recover`, `Confirm`, `Input` (Desktop), `WindowInput` (windows) and the three above. Never nested. |

`WindowInput { geometry, event }` has its own events: keys, pointer, and scroll with the pointer's
position. Positions are 0..1 across the window's frame, origin top-left.

Frames outside the ordered stream start with the same six bytes (`view`, `generation`), as a
datagram and as a stream per frame. Every view numbers its frames from 0 in every generation.

Names are cut to 256 bytes at a character, lists to 200 windows. Titles, names, icons and content
are never logged, on either side, also not in `Debug` output.

## Life of a view

- The viewer wants a state, the host follows it. Rapid toggles end in the last state asked for.
- **Stop**: the viewer clears the picture and drops the generation at once, without waiting. The host
  lets go of keys and buttons held for the view, stops capture, encoder and send queue work, gives up
  frames on their way and then sends `ViewStopped`. Other views do not notice.
- **Lock**: the host stops window views with the reason "locked" and answers lists with an empty one.
  Desktop goes on and shows the lock screen. After the unlock the viewer asks for the window again
  with a new generation, and the host validates the handle anew. Desktop is never turned on by itself.
- **Pause**: the host stops every view; after `Resume` the viewer starts again those that were wanted.
- **Reconnect**: handles die with the connection. Desktop comes back if it was on. A remote window
  is closed and the picker shown: matching it by title would be a guess.
- A second encoder or capture that fails stops only its own view.

## Bandwidth

There is one path, so there is one rate controller. It is fed the worst delay and backlog and the
sum of what the encoders used. Its bitrate is shared out: the focused view gets 70%, the rest 30%;
one view alone gets all of it. Every view picks its own picture size from its share and its own
maximum resolution. The send queue serves the focused view first and keeps the order within a view.

## Windows on the host

- Listed: standard windows (layer 0) of regular apps, on screen, with a title, on the main display.
  Left out: MacControl itself, system UI, password managers and Keychain Access (by bundle ID).
- A handle stands for window ID, process ID and the process's start time, all checked again when it is
  opened, after an unlock and before every input event.
- Capture uses ScreenCaptureKit's filter for a single window without its shadow. Frames whose content
  size is not that of the current geometry are dropped, so nothing is shown stretched or padded.
- The Accessibility window is found by its window ID (`_AXUIElementGetWindow`, looked up at runtime).
  Where that is missing, by process, title and bounds if exactly one window matches. Otherwise the
  window is view-only.

## Input into a window

Events go through the same HID tap as Desktop's, because input methods such as OpenUnikey see only
those. Immediately before each one the host checks: the screen is not locked; view and
generation are current; the window exists; for keys, its app is in front and the window has the
focus; for the pointer, the geometry is current and the window is the topmost one at that point. A
press may first raise the window and then checks again. What fails a check is dropped, never sent
elsewhere. Releases of what this view holds are always carried out. Between the last check and the
delivery another window can still take the focus; that gap is measured, not closed.

An open dialog makes the window view-only until it is gone, as the viewer does not show it. The same
goes for an open menu, except that Escape and clicks inside the window still work and close it. The
viewer says so and offers Desktop for both. When another window takes the host's keyboard while this
view has the focus, as after ⌘N, keys are refused and the viewer says that a click brings the window
back; the host does not raise it by itself.

Text must not arrive with holes in it: a command with letters missing and its Return is another
command. Keys wait while the app is slow. Once one has to be given up, so is every key after it until
the user has stopped typing for a moment, and the viewer says that the last keys were not typed.

The viewer takes pointer input only once the picture on screen has the geometry the host reported.

## The local window

- A helper app per remote window, `MacControlWindow.app` in `Contents/Helpers`, program
  `macremote-window`, bundle identifier `dev.macremote.viewer.window`. It shows the app's icon with the
  MacControl badge. It has no network access of its own.
- The viewer talks to it over a Unix socket in a directory of mode 0700 made for that helper, with a
  one-time token, and checks the peer's user ID. Queues are bounded; after an overflow the helper gets
  nothing until the next key frame. The helper ends when the socket does.
- ⌘Q and the red button detach. ⌘Tab, ⌘\`, ⇧⌘\`, ⌘H, ⌥⌘H and ⌘M stay local. ⌘Q with further modifiers
  never goes to the host, where it would quit the app or log the user out; it does nothing. Other
  shortcuts go to the window, ⌘W closes it on the host and the menu says so.
- All helpers share one bundle name. Each sets the name that the Dock and ⌘Tab show at runtime, through
  the private `_LSSetApplicationInformationItem`, looked up at runtime as browsers do. Without it every
  entry would be called "MacControl Window".
- Names from the host are cleaned of control, bidirectional and line-separator characters, and each part
  of a title is isolated, so that a document's name cannot pose as the app or the host.

## Code

- `crates/proto`: messages and limits. `crates/transport`: the capability and a lane per view.
- `crates/host`: `session` runs any number of views; everything it needs from macOS is behind one
  trait, so that the loopback tests run the real session, encoder and QUIC with synthetic sources.
- `crates/viewer`: `net` keeps a stream state per view; the helper is a second program of the crate.
- `crates/e2e`: tests only, the one place that depends on host and viewer both.

## Results, 2026-12-15

Tried on one Mac with a locked screen (macOS 26.7.3), without Screen Recording or Accessibility for
the programs under test. The real session, encoder, QUIC and viewer ran over loopback with synthetic
windows. No window ever received a real event from us.

- **Dock**: one signed helper with one bundle identifier, started once per window, gets its own process,
  name and Dock entry; quitting one leaves the others. Other apps that ask macOS for its icon see
  MacControl's. The icon as the Dock and ⌘Tab draw it was not seen.
- **Keys** stay on the HID tap: `CGEventPostToPid` posts after the taps that input methods use.
- **Loopback, real encoder, debug build**: ten Desktop toggles in each video way left the window's frames
  without a gap and Desktop's counters flat after each stop. Start to first Desktop frame 33 to 40 ms,
  stop to answer 10 to 16 ms, resize to first frame 276 to 321 ms, 150 ms of it settling.

### Not checked

- On an unlocked Mac: real capture, the Accessibility lookup, raising, focus, dialogs, menus, resizing,
  event delivery and the gap after the last check. `crates/host/examples/window-check.sh` does that with
  windows of its own; with `--deliver` it also posts events into them.
- Between two Macs: everything in the task's verification plan. Vietnamese Telex, Standby, NAT.
- A signature with the real certificate, and Gatekeeper with the nested app from a downloaded zip.

### Known limits

- Keys travel as key codes, as in Desktop: with different keyboard layouts a shortcut can mean another one.
- An app that takes 100 ms to answer keeps up with 10 keys a second, not with 25; the end is then cut off.
- A still focused view keeps the others from rising past about 15 Mbps.
- With `--datagram-video`, a frame that takes as long to send as the viewer waits (600 ms) is never shown.
- A legacy session can still lose the last picture of a screen that goes still while the path is behind,
  as before. Views sessions do not.
- The title of an open window does not follow the host's.
