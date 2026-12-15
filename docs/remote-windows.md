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
| host → viewer | `WindowTitle` (in the envelope) | The window's title: once the view is open, then when it changes, read once a second. Only the newest waits to be sent. |
| viewer → host | `ListMenus { request }` (in the envelope) | Answered by `Menus { request, menus }`: the app's menu bar without the Apple menu and the app's own, at most 1500 items and four levels. |
| viewer → host | `PressMenu { request, path, title }` (in the envelope) | Chooses the item at `path` if it still has `title`. Answered by `MenuPressed { request, outcome }`: done, refused with a reason as for input, or changed. |
| both | `View { view, generation, message }` | The envelope. Holds only messages about one view: `VideoConfig`, `VideoFrame`, `MaxResolution`, `Feedback`, `RequestKeyframe`, `Resend`, `Recover`, `Confirm`, `Input` (Desktop), `WindowInput` (windows) and the window messages above. Never nested. |

`WindowInput { geometry, event }` has its own events: keys, pointer, and scroll with the pointer's
position and the phase of a gesture. Positions are 0..1 across the window's frame, origin top-left.

Frames outside the ordered stream start with the same six bytes (`view`, `generation`), as a
datagram and as a stream per frame. Every view numbers its frames from 0 in every generation.

Names are cut to 256 bytes at a character, lists to 200 windows. Titles, names, icons and content
are never logged, on either side, also not in `Debug` output.

## Life of a view

- The viewer wants a state, the host follows it. Rapid toggles end in the last state asked for.
- **Stop**: the viewer clears the picture and drops the generation at once, without waiting. The host
  lets go of keys and buttons held for the view, drops what still waits for it (a resize or menus queued
  behind a paste into another view) and stops what is under way for it, stops capture, encoder and send
  queue work, gives up frames on their way and then sends `ViewStopped`. Other views do not notice, and
  the viewer forgets buttons held in the view, as the local window does.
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
- A window is raised by making it the main one, `AXRaise`, and making its app frontmost. Some apps have
  no `AXRaise` (System Settings): their window still comes forward with the app.

## Input into a window

Events go through the same HID tap as Desktop's, because input methods such as OpenUnikey see only
those. Immediately before each one the host checks: the screen is not locked; view and
generation are current; the window exists; for keys, its app is in front and the window has the
focus; for the pointer, the geometry is current and the window is the topmost one at that point. A
press, and scrolling that begins, may first raise the window and then check again. What fails a check is
dropped, never sent elsewhere. Releases of what this view holds are always carried out.

The last question sees everything that changed before it. For a key it is where a key would go now: the
element with the keyboard's focus, asked of the system, and its app and window, or a menu that has
opened; where that element names no window, the app's window with the focus, asked right after. For the
pointer it is the window that the window server has at that point, or else the order of the windows as
it is then. Between the last check and the delivery another window can still take the focus; that gap
is measured, not closed.

An open dialog makes the window view-only until it is gone, as the viewer does not show it. The same
goes for an open menu, except that Escape and clicks inside the window still work and close it. The
viewer says so and offers Desktop for both. When another window takes the host's keyboard while this
view has the focus, as after ⌘N, keys are refused and the viewer says that a click brings the window
back; the host does not raise it by itself.

Text must not arrive with holes in it: a command with letters missing and its Return is another
command. Keys wait while the app is slow. Once one has to be given up, so is every key after it until
the user has stopped typing for a moment, and the viewer says that the last keys were not typed.

The viewer takes pointer input only once the picture on screen has the geometry the host reported.

Scrolling on a trackpad goes as a gesture, as AppKit reports it: it may begin (fingers rest), begins,
goes on and ends or is cancelled. The app then keeps scrolling what the gesture began over; without the
gesture, System Settings scrolled its other pane as well. The host's Mac adds its own momentum once a
gesture has ended, as it does for its own trackpad, so the viewer leaves out its own, which would come
on top. Only scrolling that goes on is added up while the input thread is behind. The end of a gesture is
a release: carried out also when late, and the host cancels a gesture that the view lets go of. A
wheel's scrolling has no gesture and each event stands alone.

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
- A resize that the host can only partly carry out, as when the other screen has less room, leaves the
  window here at the size the user gave it; the picture is fitted into it in its own shape. A window that
  the app makes larger than asked is taken on, and so is any change the host's window makes by itself.

## The app's menus

- The host reads the menus of the window's app through Accessibility, on the input thread with a limit
  of 1.5 s, and leaves out the Apple menu and the app's own: About, Hide, Services and Quit belong to the
  other Mac. Indices count separators too, so a path leads to the same item when it is chosen.
- The local window shows them as pull-downs on the trailing side of its title bar. It asks for them when
  the view starts, when the window gets the focus, when a menu opens and after every choice; what comes
  while a menu is open is shown once it has closed. Enabled and checked items are as the app last said.
- A choice is sent only for the window with the focus. One made in a window without it waits up to a
  second for the focus, which the window asks for. The host refuses it unless that view has the focus,
  raises the window if the app types into another one, as for a click, refuses it behind a dialog, an open
  menu or a locked screen, and chooses it only if the item at the path still has the title. Anything but
  done is a beep here, and the menus are asked for again.
- Shortcuts are not shown in these menus: they reach the app as keys, as before.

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

### On a virtual Mac behind two NATs, 2026-12-15

A Tart guest with macOS 26.6.2 as the host, unlocked, with both permissions, behind the sibling vnet lab:
this Mac behind an easy NAT, the guest behind a hard one, the delay, jitter, rate and loss of the direct
path measured on 2026-12-14, STUN of the lab's own (`--stun`). The viewer ran headless on this Mac.

- **Path**: birthday punch and QUIC as between the real Macs, round trip 22 ms. With Desktop off the host
  started no capture at all.
- **`window-check.sh`**: capture by window number, the Accessibility window by its number, raising in
  about 55 ms, sheets and dialogs making the window view-only, an open menu refusing keys but not a click
  inside, covered windows refusing clicks, minimised, hidden, closed and full-screen windows told apart.
- **A window through the lab** (`macremote-viewer --headless 50 --no-desktop --window NAME --keys 20
  --toggles 8`): first picture 600 ms after it was asked for, Desktop's 107 to 285 ms. Eight toggles of
  Desktop: the window never started again, and no picture of Desktop came after it was off. A click and
  20 keys all reached the window that was open, none its twin. The new title came after a rename.
- **Delivery under load** (`window-check.sh --deliver`, every core busy): without anybody taking the
  focus 1800 of 1800 events reached the target; in another run 1241 of 1242, one scroll being reported
  with the number of a window behind. From the last check to the event in the app took 12 to 16 ms at
  the median and up to 98 ms. Whoever takes the focus in that time gets the event: a twin window that
  takes it every 37 ms or every second, or another app every 211 ms, got a key within the first 1 to
  67 events. The gap is that of a busy virtual Mac; how long it is on real hardware is not known.

### Scrolling and raising on the virtual Mac, 2026-12-15

The user's trial with the GUI viewer showed System Settings scrolling back and forth, in both of its
panes, and a window that took no input once it was behind another. Measured in the guest with a probe
signed as the host, which posted what the host posts and read the panes' scroll bars:

- `AXRaise` on System Settings' window answers "action unsupported", and the host gave up before making
  the app frontmost, which alone brings the window forward (in about 120 ms). Every press and every
  start of a view then failed as "Ambiguous".
- 40 pixel scrolls without a phase over the sidebar moved the sidebar and, by 2.6% of its range, the
  other pane. The same as a gesture moved the sidebar alone.
- After a gesture ends, the guest adds momentum from the speed of its last events: none after a pause
  of 200 ms, about 200 points after ten-point steps every 8 ms, about 400 when the last five came at
  once. Momentum posted on top of that did not replace it. A touch (`MayBegin`) stops it.
- With the fix, `macremote-viewer --headless 12 --no-desktop --window Settings --scroll 0.16,0.57,30`
  against System Settings behind a Finder window: System Settings came to the front when the view
  started, the sidebar scrolled (0 to 0.87 of its range) and the other pane did not move. Not yet tried
  with the user's own trackpad.

### Review of the branch, 2026-12-15

A review found input that could still reach the wrong place, and a Desktop that kept its old size:

- Keys: the last question was only which app had the keyboard, so another window of the same app or a
  menu that opened after the app was asked got the key. In the fake Mac's focus-theft test (30 000
  events) 139 events went astray before the last question: 35 keys into another window of the app, 31
  into a menu, the rest after a process was replaced with its windows kept, which a real Mac does not
  do. With where-keys-go as the last question, and a fresh window order where the window server cannot
  say what is at a point, none do; about 155 still go astray in the gap after it.
- Desktop in a views session took its size from `ViewStarted` only: after the host's main display
  changed, clicks landed by the old size. The viewer now takes the size of a `Hello` while Desktop runs.
- Also fixed: a maximum resolution sent with a view was lost when its source took longer than a tick
  to find; a still window was captured again every second when its first picture came before the
  session heard that the capture had begun; a resize queued behind a paste into Desktop resized a
  window whose view had closed; the first press after a lock that came in mid-drag was taken for the
  rest of that drag. Each has a test that failed before.
- Not tried on a real Mac yet: where-keys-go asks Accessibility for the focused element, which apps
  answer in their own ways; the guest was locked.

### Not checked

- On a physical Mac: the gap after the last check (`window-check.sh --deliver`, with `STEAL_MS` and
  `THIEF_MS` for how often the focus is taken), resizing through a session, locking with a window open.
- Between the two real Macs: the rest of the task's verification plan. Vietnamese Telex, Standby, the
  window program on this Mac with its Dock entry and badge.
- A signature with the real certificate, and Gatekeeper with the nested app from a downloaded zip.

### Known limits

- Keys travel as key codes, as in Desktop: with different keyboard layouts a shortcut can mean another one.
- An app that takes 100 ms to answer keeps up with 10 keys a second, not with 25; the end is then cut off.
- A still focused view keeps the others from rising past about 15 Mbps.
- With `--datagram-video`, a frame that takes as long to send as the viewer waits (600 ms) is never shown.
- A legacy session can still lose the last picture of a screen that goes still while the path is behind,
  as before. Views sessions do not.
- A new title reaches the window up to a second after the host's changed.
- Whether an item is enabled is what the app said when the menus were read; apps decide again when it is
  chosen. Menus whose items an app makes only as they open are empty.
- The host's momentum follows how fast a gesture's last events reached it: after a stall that delivers
  them at once, it scrolls further than the user's own Mac would have.
- Desktop still posts scrolling without a gesture (`Input` of protocol 5). Whether it moves two panes of
  System Settings there too was not tried.
