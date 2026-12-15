# Remote windows — next session

Handoff written 2026-12-15. Continue [Remote windows](remote-windows.md) on `feat/remote-windows`.
The design is in [docs/remote-windows.md](../docs/remote-windows.md); what was done and checked is in
the last entries of [the log](../docs/agents/LOG.md). Machine-specific notes (the test VM, its account,
the lab's rules, when to ask for the real second Mac) are in the untracked `CLAUDE.local.md`, which a
session in this checkout loads by itself. Talk to the user in Vietnamese; write the repo in English.

## State at handoff

- Updated 2026-12-15 at the user's stop: everything below, the scrolling gestures, raising System
  Settings and the review's six fixes are committed and pushed on `feat/remote-windows` (two commits
  beyond `main`). Commit only when the user asks; check `git config user.email` first, no AI attribution.
- 858 unit tests and all 54 `hw_` end-to-end tests pass, clippy and format clean. Built since P0 to P3:
  - `--stun HOST:PORT,HOST:PORT` for host and viewer, for networks with their own STUN servers.
  - The title of an open window follows the host's (`WindowTitle`).
  - A headless window probe: `macremote-viewer --headless S --no-desktop --window NAME [--keys N]
    [--toggles N]`, in `crates/viewer/src/headless/`.
  - The app's menus in the local window's title bar: `ListMenus`, `Menus`, `PressMenu`, `MenuPressed`.
    Host: `crates/host/src/window/menus.rs` (Accessibility), `session/window_input/menus.rs` (checks).
    Viewer: `crates/viewer/src/window/menubar.rs`. Design under "The app's menus".
  - A resize that the host carries out only in part keeps the local window's size
    (`crates/viewer/src/window/fit.rs`), so a zoomed window no longer shrinks back.
  - `window-check.sh`: `TEST_WINDOWS` (prebuilt test app), `STEAL_MS`/`THIEF_MS`, `KEEP_LOGS`, and a
    `Mac` per window for the out-of-sight check.
  - `crates/e2e` finds the window program in Cargo 1.100's test layout.
- Tried on the Tart guest (macOS 26.6.2) behind the vnet lab: results under "On a virtual Mac behind
  two NATs" in the design. The GUI viewer on this Mac showed Desktop, the picker, the window program and
  the title-bar menus with TextEdit's real items.
- Decided by the user: keep the remote window's black corners and its second title bar as they are.

## Open, in order

0. **Found at the stop, not fixed** (details in the log's last entries):
   - The picker lists the title-bar buttons that macOS 26 draws as a window of their own (66 × 20 points,
     titled "Window") as a window. Leave out windows that lie inside a larger window of the same app.
   - System Settings was missing from one list on the guest, taken while its display changed size; ask
     the user whether Refresh brings it back before looking further.
   - Opening MacRemoteHost.app from Finder while the LaunchAgent runs shows "is not open anymore"
     (Launch Services error -600). Proposed: `LSBackgroundOnly` instead of `LSUIElement`, tried with
     `open` on the guest; whether permission prompts still appear on a Mac without grants is unknown.
   - MacControl's switch turns the host on without options, so on the guest it drops the lab's `--stun`.
   - Where-keys-go against real apps (step 1) is not tried yet.
   - State of the machines: the guest has `/Applications/MacControl.app` and the host it carries in
     `~/Applications`, on with the lab's `--stun`; this Mac has `/Applications/MacControl.app`, its host
     off at the user's request.

1. **The user's trial.** Their first report (2026-12-15): scrolling went back and forth in both panes of
   System Settings, and a window behind others took no input. Both fixed and tried on the guest with the
   headless probe (see the log). Still to hear, with the new build: scrolling with their own trackpad,
   opening a window with a real click on Open, title-bar menu items (Edit › Select All, Format › Make
   Rich Text, Format › Font › Bold) and zooming the window. Fix what they find.
   After the review (see the log), keys are checked last by the system's focused element: on the
   unlocked guest, type with the headless probe (`--keys`) into TextEdit, System Settings' search field
   and Terminal, and confirm in the host log that no key is refused as another window or a menu.
2. **Bringing the window program forward.** After an Open pressed through Accessibility the window landed
   in Stage Manager's side strip and the program never became the active app; a menu choice made then
   waits up to a second for the focus and is dropped. macOS 14+ activates an app only cooperatively. If
   the user's real click shows the same, have MacControl yield to the program
   (`NSApplication::yieldActivationToApplication` with the program's `NSRunningApplication`, from the
   launch completion in `crates/viewer/src/launch.rs`) and let the program call `activate()` itself,
   also for a bundled program (`crates/viewer/src/window/ui.rs`, `open`). Check with Stage Manager on.
3. **Checks that need the real second Mac** (tell the user first; do not contact it yourself):
   `window-check.sh --deliver` for the gap between the last check and the delivery (12-16 ms at the
   median on the VM under load, unknown on hardware), Vietnamese Telex through the host's input method,
   the Dock entry and badge and the ⌘Tab name, Standby and a lock with a window open, a signature with
   the real certificate and Gatekeeper with the nested app.
4. If the user asks for it: show keyboard shortcuts in the title-bar menus without letting AppKit act on
   them twice (they already reach the app as keys), and several windows at once (P4 in the task;
   `MAX_OPEN_WINDOWS` is 1).

## How to work and verify

- Unit tests, lint and format as in `AGENTS.md`. Window program end-to-end:
  `cargo build -p macremote-viewer && cargo test -p macremote-e2e -- --ignored --test-threads=1 hw_the_program_of_a_window`.
- The lab (sibling `vnet` workspace, see its README): the guest is at 192.0.2.2, STUN at
  `203.0.113.1:3479,203.0.113.2:3479`. Starting the lab and the VM is the user's (sudo).
  ```bash
  export PATH="$HOME/Workspace/vnet/maccontrol:$PATH" MACREMOTE_PEER=USER@192.0.2.2
  scripts/deploy-host.sh --stun 203.0.113.1:3479,203.0.113.2:3479 --verbose
  scripts/bundle-viewer.sh
  build/MacControl.app/Contents/MacOS/macremote-viewer --peer "$MACREMOTE_PEER" --stun 203.0.113.1:3479,203.0.113.2:3479
  ```
  `~/Workspace/vnet/maccontrol/gui.sh USER 'command'` runs a command in the guest's desktop session
  (needed for `window-check.sh`, with `TEST_WINDOWS` pointing at a copy of
  `target/release/examples/test_windows`). The host log: `ssh … tail ~/Library/Logs/MacRemoteHost.log`.
- The guest's host keeps Screen Recording and Accessibility across deploys signed with the same identity.
  If they are missing, or the guest's screen is locked, ask the user.

## Authority

- Deploy to the guest and restart its host without asking. Never type a password, grant a permission or
  approve a dialog there or anywhere; ask the user.
- Driving the GUI on this Mac: prefer the accessibility tree; take screenshots only for what the tree
  cannot show. Stop only programs you started.
- Commit and push only when the user asks. No PR without the user's go-ahead.

## Done when

The user has tried menus, zoom and opening a window with real clicks and what they found is fixed or
recorded as a known limit; the design, the log and "Current status" in `AGENTS.md` say where things
stand; checks that need the real second Mac are listed as such, run only with the user.
