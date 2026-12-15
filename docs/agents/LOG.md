# Agent log

### The app is called MacControl — 2026-12-15

- On the user's request, on `feat/maccontrol-name`: the app's file, window, menus, messages, the release zip and its title.
  Kept: `MacRemoteHost.app` with its path and log, the bundle identifiers, programs, crates, variables and the folder of
  the recent hosts. macOS shows the host by its file name, whatever its `Info.plist` says, so the texts that send the user
  to "MacRemote Host" in System Settings stay too.
- Checks: 264 unit tests, clippy and format; the signed app was opened with a home folder of its own, where Dock, window
  and menu say MacControl. `docs/images/main-window.png` is new, `connected.jpg` still shows the old name.
- The version goes to 0.2.1, for a release under the new name: built on the user's Mac once the branch is merged.

### Remote windows, P0 to P3, local run — 2026-12-15

- Assigned by the user for a run without the other Mac: implement [the task](../../tasks/remote-windows.md) through P3 with
  a team of subagents on `feat/remote-windows`, nothing committed. Design in [remote-windows.md](../remote-windows.md).
- This Mac's screen is locked too and the shell has neither Screen Recording nor Accessibility, so capture, focus and input
  into real windows can only be tried as far as that allows.
- Baseline before any change: 264 unit tests and the 3 hardware encoder tests pass.
- Result: P0 to P3 are built: views in signalling and protocol (Hello 6, legacy sessions stay 5), the host session with any
  number of views, the viewer with the Desktop switch and the picker, the local window program, window input, and
  `crates/e2e`. Two reviews in two rounds; what they found is fixed, each with a regression test.
- Checks on the final tree, from an empty target folder: 822 tests by default, 3 hardware encoder tests and 54 end-to-end
  tests with hardware HEVC pass; clippy and format clean. An ad-hoc signed app verifies with `--strict --deep`.
- Stopped at the usage limit. Not run: the release-build measurements (`measures.rs`), the long typing test in
  `crates/e2e/tests/together/typing.rs` against the final tree, and a third review of the last typing fixes.
- Blocked: signing with the real certificate waits for a keychain dialog, so nothing ran with the host's permissions.
- Open: everything under "Not checked" in [remote-windows.md](../remote-windows.md), first `window-check.sh`.

### Remote windows committed and pushed — 2026-12-15

- On the user's request the work on `feat/remote-windows` is committed and pushed, without a PR. The code is the tree of
  the final check above; two older stashes on other branches were left alone, as their content is already in the docs.
- Checks: format and clippy clean. 8 timing tests failed here (7 in `macremote-host --lib`, one in `crates/e2e`), each over its time
  limit: this session's processes got late timers, a 20 ms sleep took about 135 ms,
  while the screen was locked. Run them again on an unlocked Mac before a PR.

### Local NAT simulation with Tart — 2026-12-15

- Research tools for a private network between this Mac and a Tart guest that can reproduce the
  [measured NAT behavior](../screenshare-plan.md). No changes to the running VM or host networking.
- `tart --version` and `tart run --help` confirmed 2.42.0 supports host-only networking and an
  inherited Ethernet socket. [Tailscale vnet](https://pkg.go.dev/tailscale.com/tstest/natlab/vnet)
  models both NATs and local STUN. Connecting the physical Mac and carrying SSH still need setup.
  Source review confirmed `pathtest --stun` configures both peers. No VM, NAT or real-pair test run.

### Verify the NATLab installation — 2026-12-15

- Retry the Go installation in a temporary directory and check the CLI and macOS socket support.
  The stock v1.106.5 CLI enables blending by default and starts an HTTP proxy on all interfaces
  on port 8080 even with blending off. Avoid starting it as-is for an isolated lab.
- With Go 1.27.4, `go install tailscale.com/cmd/vnet@v1.106.5`, `vnet -help` and
  `go test -mod=readonly ./tstest/natlab/vnet -run '^TestProtocolUnixDgram$' -count=1 -v`
  in the downloaded module succeeded. No VM or end-to-end punch test.
- A temporary `go run` check of `stun.ParseBindingRequest` rejected a synthetic 20-byte MacControl
  request with `ErrWrongSoftware` and accepted the Tailscale request. An inline Python check of
  `natprobe.stunserver.answer` returned the correct address for the same fixture. Use separate
  virtual STUN endpoints outside both NATs on ports other than vnet's intercepted UDP 3478.

### Set up the separate vnet lab — 2026-12-15

- Implement the isolated Tart network in the sibling vnet workspace. Keep the app unchanged and
  reuse its STUN responder. See the vnet workspace log for setup and verification.
- Installed and verified the lab with its offline fixtures. In MacControl,
  `cargo build --release --locked --offline -p macremote-transport --bin macremote-pathtest`
  succeeded. Tart listed no local guest, so the VM, SSH, actual Rust punch and QUIC run remain
  unverified. The lab targets pathtest, with no GUI STUN configuration changes.

### Check the running Tart guest — 2026-12-15

- Check whether the guest is ready for the private STUN and birthday test. Outside the sandbox,
  `tart list --source local` showed a running guest without the lab attachment. `route -n get`
  showed all four destinations on the physical interface. The pathtest guard stopped before
  sending traffic. Switching requires a new boot through the launcher and interactive sudo.

### Live Tart network check — 2026-12-15

- After the user restarted the guest, verify the lab routes, STUN and real transport.
  All four routes use the same utun and Tart has the inherited socket. An inline Python
  `natprobe.stun` check from one viewer socket received matching mappings from both virtual
  servers. Guest SSH initially refused the connection and `tart exec` could not reach its agent.
- After the user enabled Remote Login and signed in at the local Terminal prompt, the sibling
  lab's `./pathtest.sh GUEST_USERNAME` reported independent viewer and dependent guest mappings.
  The 256-socket birthday punch found a different guest port from the STUN result. Connected
  in 0.5 s, 600/600 synthetic frames in 20 s, no QUIC packet loss. One local run only.
  The GUI, physical pair, packet capture and teardown were not tested.

### Remote windows on the Tart guest — 2026-12-15

- Assigned by the user: continue remote windows, testing on the Tart guest behind the vnet lab, and tell
  the user when a check needs the real MacBook Pro. Machine rules are in untracked `CLAUDE.local.md`.
- Built for the lab: `--stun HOST:PORT,HOST:PORT` for host and viewer (both need it; two servers at
  least), and in the sibling lab `maccontrol/ssh` and `maccontrol/gui.sh` (see its README).
- Built: the title of an open window follows the host's (`WindowTitle`, read once a second); a
  headless window probe, `macremote-viewer --headless S --no-desktop --window NAME [--keys N]
  [--toggles N]`, which reports the first picture, clicks and types, toggles Desktop and fails on a
  restarted window or a late Desktop frame. `window-check.sh` takes a prebuilt `TEST_WINDOWS`.
- Fixed: `crates/e2e` found the window program only in Cargo's old layout; Cargo 1.100 puts tests in
  `target/debug/build/<crate>/<hash>/out`. Pruned closed entries from this log.
- Checks on this Mac, unlocked: 827 unit tests, the 54 `hw_` end-to-end tests (before the probe),
  clippy and format pass. The 8 timing tests that failed while the screen was locked pass. Both
  apps bundled and signed with the usual certificate.
- The user copied the key and granted both permissions in the guest. Deployed there with `--stun`.
  Results and their limits: "On a virtual Mac behind two NATs" in [remote-windows.md](../remote-windows.md).
  `window-check.sh` now gives each window its own `Mac` (a shared one could not tell a minimised
  window from a closed one), keeps the test apps' logs (`KEEP_LOGS`) and takes `STEAL_MS`/`THIEF_MS`.
- Found: under load a key reaches whoever takes the focus between the last check and the delivery,
  12-16 ms at the median in the guest. Known gap, now measured there; the real Mac's is not.
- Two timing tests of the host (`failures::what_is_said_about_one_view…`, `one_picture::the_display…`)
  failed once right after clippy and passed in three full runs and alone; the message was not kept.
- The GUI viewer on this Mac against the guest (`macremote-viewer --peer … --stun …`): Desktop at
  3360x1890, the picker listed the guest's windows, Open started the window program with the
  document's title and renamed its menu; Desktop and the window ran side by side on one connection.
  With Stage Manager on, the new window landed in the side strip as a thumbnail, after an Open pressed
  through Accessibility; whether a real click brings it forward is for the user to see.
- The user's notes from that trial: black corners and two title bars, a zoomed window that shrank back
  to the other screen's size, and no menus of the app. Decided by the user: keep the corners and title
  bars as they are; put the app's menus into the window's title bar.
- Built: `ListMenus`/`Menus`/`PressMenu`/`MenuPressed` (see "The app's menus" in
  [remote-windows.md](../remote-windows.md)), read and chosen through Accessibility on the host, shown as
  pull-downs in the local window's title bar; a resize the host carries out only in part keeps the size here.
- Checks: 838 unit tests (new: proto codec, host hands and session, viewer fit and paths), the two
  `hw_the_program_of_a_window` end-to-end tests, clippy and format. On the guest: TextEdit's File, Edit,
  Format, View, Window and Help appeared with their items, enabled states and submenus. Choosing an item
  could not be shown from here: a click through Accessibility gives the window program no focus, as
  macOS lets an app come forward only for the user's own click; for the user to try.
- Stopped at the user's request for a handoff: [tasks/remote-windows-next.md](../../tasks/remote-windows-next.md).
  The user's trial of the menus with real clicks is pending; nothing is committed.

### Remote windows: scrolling and a window behind others — 2026-12-15

- Assigned by the user after their trial on the Tart guest (screen recording, not kept): System Settings
  scrolled back and forth, and a window that was not in front took no input.
- Found with a probe signed as the host in the guest (scratch only, removed): `AXRaise` is unsupported
  for System Settings' window and the host stopped there, so raising failed as "Ambiguous" for every
  start of the view and every press; phase-less pixel scrolls also moved System Settings' other pane.
- Built: `access::raise` goes on to `AXFrontmost` when `AXRaise` is unsupported. `WindowEvent::Scroll`
  carries a `ScrollPhase`; the viewer sends AppKit's gesture and leaves out its momentum, which the
  host's Mac adds itself; the host posts the phase, begins a gesture whose start was refused, ends it
  as a release and cancels it on let-go; scrolling that begins raises a covered window like a press.
  The headless probe takes `--scroll X,Y,N`. Details: "Scrolling and raising on the virtual Mac" in
  [remote-windows.md](../remote-windows.md).
- Checks: 850 unit tests, clippy and format. Deployed to the guest: System Settings behind Finder came
  forward when the probe opened it, a 30-step gesture scrolled the sidebar only. All 54 `hw_`
  end-to-end tests pass (`cargo test -p macremote-e2e -- --ignored --test-threads=1 hw_`). Not tried: the user's own trackpad on the new build, Desktop's scrolling (still
  without gestures), the real second Mac.

### Review of `feat/remote-windows` — 2026-12-15

- Assigned by the user: a review (pasted, not kept) found two P1 and four P2 problems. Each was checked
  against the code and reproduced by a test first; all six were real.
- Fixed: the last question before a key is where keys go (`Desktop::keys_go_to`, the system's focused
  element and its window, or a menu); the pointer's last question uses a fresh window order where the
  window server cannot say. The focus-theft test now fails on any event astray before the last
  question (139 before, 0 after; about 155 still in the gap after it). Desktop in a views session takes
  the size of a `Hello` while it runs. The maximum resolution waits until the budget has the view. The
  wait for a window's first picture counts from before the capture starts. Closing a view ends its
  queued and running work only (`typing/life.rs`, `Wanted::while_open`). `Gate::reset` forgets held
  buttons. Summary under "Review of the branch" in [remote-windows.md](../remote-windows.md).
- Checks: 858 unit tests, all 54 `hw_` end-to-end tests, clippy and format. Deployed to the guest
  and bundled the viewer here, both from the same tree. The guest's screen was locked: the new
  key check is not yet tried against real apps' Accessibility. The reviewer's 10 clipboard failures
  (NSPasteboard NULL in their sandbox) did not occur here.

### Dev hosts turned off and removed — 2026-12-15

- At the user's request: `macremote-host off` on the guest and on this Mac (no viewer was connected on
  either), then every copy of `dev.macremote.host` outside the viewer bundle unregistered from Launch
  Services and removed (the guest's installed host, a stale registration of a scratch probe there, this
  Mac's installed 0.1.1, `build/MacRemoteHost.app`, `build/previous-host`, an old `build/MacRemote.app`).
  Copies not built in this session went to the Trash. Host logs were kept; permissions were not touched.
- The user wanted the test build kept: redeployed to the guest from the same tree, with both grants
  still in place after the removal; its code hash is that of the host in `build/MacControl.app`, the
  viewer kept here. The deploy's own `build/MacRemoteHost.app` was removed again. This Mac's host stays off.
- Then, for the user to use MacControl on the guest as a user would: `build/MacControl.app` copied to the
  guest's `/Applications`, and its carried host put in `~/Applications` byte for byte (the deployed one
  differed in its signature, which the app takes for another host), on with the lab's `--stun`. The
  app's switch turns the host on without options: off and on there, it loses the lab's STUN servers.

### Physical peer unreachable — 2026-12-15

- Diagnose loss of connectivity without changing either Mac. `tailscale status --json` showed
  the peer offline. DNS matched that peer and `route -n get` showed separate Tailscale and lab
  interfaces. `tailscale netcheck` confirmed local UDP and relay reachability.
- `tailscale ping --c=2 --timeout=3s host` timed out twice, as did a TCP connection to SSH.
  The peer's power, network and service state could not be inspected remotely.
- On this Mac the test viewer went from `build/MacControl.app` to `/Applications/MacControl.app` (the build
  copy removed, so that one is registered). This Mac's host stays off.

### Stopped at the user's request — 2026-12-15

- Found last, not fixed: the picker on the guest listed Terminal's title-bar buttons (a 66 × 20 window
  of its own on macOS 26, titled "Window"), and System Settings was missing from a list taken while the
  guest's display changed size (Refresh not tried yet). Open items and the machines' state are in
  [tasks/remote-windows-next.md](../../tasks/remote-windows-next.md). Committed and pushed at the stop.
