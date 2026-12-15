# Agent log

### Project initialization — 2026-12-14

- Source, scripts, tools and the design document were brought over from the earlier MacRemote
  checkout without its git history and without its measurement logs, which hold public addresses.
- Machine names, user names, home paths and addresses were replaced with placeholders. Scripts that
  reach the host Mac now require `MACREMOTE_PEER`; the old default named a real machine.
- Added `AGENTS.md`, `CLAUDE.md`, `PLAN.md`, `docs/REJECTED-APPROACHES.md` and this log, from the
  init-project template. File-size limits follow the stricter user-wide rule.
- Open: the decisions listed in `PLAN.md`.
- Checked after the move: 172 Rust unit tests pass (2 hardware tests not run), clippy and the format
  check are clean. Nothing was run on the real pair of Macs from this checkout.

### Tailscale sign-in and sleeping displays — 2026-12-14

- Done: the viewer opens the browser when Tailscale SSH wants a sign-in and waits for it; the host
  reads the display's size in a fresh process and follows a change of the main display. Design,
  evidence and what was not checked: section of the same name in `docs/screenshare-plan.md`.
- Checks: 180 unit tests pass (2 hardware tests not run), clippy and format clean; real-pair runs as
  described there. The new host is installed on one of the two Macs only.
- Open: install host and viewer on the other Mac; a real Tailscale check; a display change during a
  session.

### Clipboard, switch for this Mac, release workflow — 2026-12-14

- Done on `feat/clipboard-host-switch-release`: clipboard (send, get, automatic), the switch in the
  form, `MacRemote.app` with the host inside, release scripts and workflow. Sections "Clipboard" and
  "The switch for this Mac" in `docs/screenshare-plan.md`, and `docs/releasing.md`.
- Checks: 194 unit tests pass (2 hardware tests not run), clippy and format clean; window and real
  pair as described there; the workflow's steps run locally, signing with a throwaway certificate.
- Open: the repository is not on GitHub, so the workflow itself has never run; the signing secrets;
  install the new version on both Macs together (protocol 3).

### README and licenses for open source — 2026-12-14

- Added `README.md`, `LICENSE-MIT`, `LICENSE-APACHE` (the text from apache.org, unchanged) and the
  `license` field in every crate. All 95 libraries that ship have permissive licenses.
- The released app did not carry the notices of those libraries; done in the next entry.

### Fixes after a review of the branch — 2026-12-14

- All nine findings held. Clipboard: a read belongs to its connection, marks and change count are
  checked again after it, 1 MB limit on receipt, every Get has its own answer. Switch for this Mac: a
  leftover host and a failed query are no longer shown as off; own staging directory for the install.
  Release: license notices in both apps. Rust 1.88 is the minimum, as `time` and `rcgen` need it.
- Checks: 203 unit tests pass (2 hardware tests not run), clippy and format clean, 19 Python tunnel
  tests pass; a release built and signed ad hoc from a copy of the tree, signature and notices checked.
- Not checked: the real pair of Macs, a macOS paste prompt while changing hosts, the form with a
  leftover host, a build with Rust 1.88 itself, GitHub Actions.

### Follow-up logic and performance review — 2026-12-14

- Review the working tree after the fixes, focusing on session changes, clipboard work,
  the host switch and interactive latency. Keep experiments in a temporary copy.
- `cargo test --locked --offline -p macremote-viewer -p macremote-proto clipboard` passed 7 tests.
  `cargo test --locked --offline -p macremote-viewer this_mac` passed 6 and the same command
  with `host_switch` passed 2.
- In the copy, `cargo test --offline --locked -p macremote-viewer review_ -- --test-threads=1`
  reproduced all three failures twice with synthetic inputs. An automatic read sent after sync
  was disabled, an old queued write ran after switching hosts, and the decoder confirmed an old
  frame to the next host. No production edits. Real paste prompts, hardware and latency on a pair
  of Macs were not tested.

### README: network, security, comparison, pictures — 2026-12-14

- README: network requirements, security on public networks with a warning, the direct path compared
  with Tailscale's relay, two pictures in `docs/images`. Method and all figures: "Direct path and
  Tailscale compared" in `docs/screenshare-plan.md`; raw logs in ignored `results/`.
- `pathtest --stun` and `tools/natprobe/stunserver.py` measure a path inside a VPN. `pathtest` now reports
  the median round trip instead of the last one.
- Open: the controlled Mac stays unlocked after a session; the README warns of it.

### Fixes after the follow-up review — 2026-12-14

- All seven findings held; what was done and measured is in "What one session leaves to the next, and
  what holds up what" and "Clipboard" in `docs/screenshare-plan.md`. Two more of the same kind were
  fixed: a text from the host taken by itself after sync was switched off, and Disconnect lost in the
  moment a connection comes up. The clipboard has its own way through QUIC now: protocol 4.
- Checks: 221 unit tests pass (2 hardware tests not run), clippy and format clean. Undoing each of nine
  parts of the fixes in a copy makes a test fail. The viewer's network code ran against a stand-in host over
  loopback, also one of version 3.
- The new host is installed on the other Mac and was tried from here: video to it, and everything about
  the clipboard against a temporary second host, removed since. Figures in the same section.
- Not checked: a macOS paste prompt, Paste in an app on an unlocked host, the window.
- Open: the host on this Mac is still the old one. A second host was found running on the other Mac and
  left alone; see the next entry.

### One host per socket — 2026-12-14

- A host started by opening MacRemoteHost.app took the signalling socket from the one launchd runs, and
  `off` did not stop it. Fixed with a lock next to the socket; design under "On the host Mac" in
  `docs/screenshare-plan.md`.
- Checks: 227 unit tests pass (2 hardware tests not run), clippy and format clean. Signed hosts on a private
  socket on one Mac: the second one started by hand ended, the one in the agent's role took the place of the
  first within 0.1 s, `status` named the right one.
- Installed on the other Mac and tried there with the app opened by hand: while on, it ends at once; while
  off, `status` says that a host still runs, `off` stops it, and `on` takes its place. A viewer connected
  afterwards. The second host found there earlier still runs, out of reach.
- Not checked: "Quit & Reopen" itself, and `off` while a viewer is connected to a host opened by hand.

### On GitHub — 2026-12-14

- The branch and `main` were pushed to a public repository. `main` does not have the release workflow yet, so
  nothing has been released. The name and the pictures on the lock screen in `docs/images` are covered.
- Open: merging the branch into `main` starts the first release run; the signing secrets have to be there first.

### The first release run on GitHub — 2026-12-14

- Merging into `main` started it. It stopped at "Test": `a_precise_thread_wakes_close_to_its_deadline` judged the
  worst of 40 wake-ups, and the virtual machine woke one 820 us late. It is now `hw_`, ignored by default, and judges
  the median; the old limit of 250 us could also pass without the real-time policy.
- Two more tests could fail by chance. `a_held_wait_outlasts_its_time_limit_but_not_the_hold` had 80 ms to spare.
  `what_is_written_to_the_stream_meanwhile_does_not_wait_for_it` dropped its reader before the end of the last part,
  which the writer can take for a refusal. The app keeps its reader for the whole session; only tests changed.
- Checks: each fixed test fails when what it covers is taken out, or the old one fails every time when its race is
  forced, in a copy. The workflow's steps from "Test" to the zip pass in a copy, signed ad hoc.
- Open: the run on GitHub. The viewer's tests and all steps after "Test" have never run there. A push to `main`
  starts the workflow only when `Cargo.toml` changes, so the version goes to 0.1.1 with this. Merging publishes
  v0.1.1, signed ad hoc unless the two signing secrets are set before.

### Standby and Resume (M2d) — 2026-12-14

- Built on `feat/standby` from `tasks/standby.md`: Pause, Pause and Lock Host, Resume and Disconnect in the title
  bar, protocol 5. Design, measurements and what was not checked: "Standby and Resume" in
  `docs/screenshare-plan.md`. Nothing is committed or deployed.
- Also fixed: a host that was given up after a failed attempt was tried again every three seconds
  (`Target::holds`). Keys still held are now let go at the end of a session too.
- Checks: 255 unit tests and the 6 hardware tests of host and viewer pass, the new ones also 10 times each with every
  core busy; clippy and format clean. Host and viewer ran against each other over loopback with drawn pictures,
  also for 310 s of standby, and with the host stopped and killed in the pause.
- Open: steps 3 and 4 on the real pair, after installing on both Macs. Locking the screen was never tried: tell the
  user before. Pausing by itself and a time limit are in the open decisions of `PLAN.md`.
- The release run for 0.1.1 on `main` failed without starting: GitHub had no macOS runner for it.

### Standby on the real pair: blocked by the signing certificate — 2026-12-14

- The user approved installing and the trial. Nothing was installed: the hosts on both Macs are signed with
  `Local Code Signing`, and neither Mac has that identity in its keychains. With any other certificate macOS drops Screen
  Recording and Accessibility, and the other Mac could not be controlled until somebody allows them there.
- Done: the new viewer, unsigned from `target/release`, connected to the installed version 4 host over the direct path.
  Figures in `docs/screenshare-plan.md`, "Standby and Resume".
- Next: the user imports the certificate with its key, or decides to change it and allows both permissions again at both
  Macs. Then `scripts/bundle-viewer.sh`, `scripts/deploy-host.sh` and steps 3 and 4.

### Fixes after the review of standby — 2026-12-14

- All eight findings held and are fixed; what follows from them is in "Standby and Resume", "Design", in
  `docs/screenshare-plan.md`. The protocol is unchanged. Also closed: the outbox and the pause now end together on
  disconnect, and a capture that starts too late is stopped.
- Checks: 264 unit tests and the 6 hardware tests of host and viewer pass, the new ones also 10 times with every core
  busy; clippy and format clean. Undoing each fix but the one for the cursor in a copy makes a test fail.
- Host and viewer then ran against each other over loopback, the real window included: everything in the second table of
  "What was checked" there, the cursor too, which no unit test covers. No further fault was found.
- Open: steps 3 and 4 on the real pair. Nothing is committed or deployed.

### The signing certificate is there — 2026-12-14

- The user had imported `Local Code Signing` with its key; it is in the System keychain. `security find-identity -v` hides
  it, as macOS does not trust a self-signed certificate by itself: look without `-v`. `codesign` takes it all the same.
- Checks: both apps bundled and signed into `build/`; the new host meets the designated requirement of the host
  installed on this Mac, which is what macOS ties both permissions to. Nothing is installed.
- Next: with the user's go-ahead `scripts/deploy-host.sh`, then steps 3 and 4 of `tasks/standby.md`.

### Standby on the real pair — 2026-12-14

- With the user's go-ahead `scripts/deploy-host.sh` put the new host on the other Mac. Both permissions were kept. The host
  before it is in ignored `build/previous-host/`.
- Step 3 of `tasks/standby.md` ran with the host locked already, three pauses up to 966 s: the host's display was off for
  15 min 42 s, Resume brought a picture in half a second on the same connection. Figures in `docs/screenshare-plan.md`,
  "What was checked". This Mac's display stayed on, as the user was working at it.
- Found: a viewer that connects while another one is served, paused or not, waits 15 s and gets "no answer from the other
  side". The user ran into it. Offered: the host says at once that it is busy.
- Step 4 followed in the user's own viewer: they unlocked the host, used Pause and Lock Host, which locked it for real, and
  unlocked it again after Resume. Keys around a pause and Disconnect from standby were then tried through the same window,
  in the background, and read back from the other Mac's event counters. All held; no fault was found.
- The user then paused for 1532 s with the host locked and both displays asleep, which was the last criterion in `PLAN.md`,
  found it working and asked for the commit and the push.
- Not tried: dragging with the new host, and keys held at a pause on the real pair.

### Version 0.2.0 — 2026-12-15

- `feat/standby` raises the version to 0.2.0, as an older viewer refuses a host with protocol 5. The user set both signing
  secrets. Merging the branch starts the release run and publishes v0.2.0.
- Open: no run has got past "Test" on GitHub, so importing the certificate, the build and publishing are untried there.
  *Run workflow* on the branch tries all but the publishing. If GitHub has no macOS runner again, start the run anew.

### v0.2.0 released from the user's Mac — 2026-12-15

- The user merged `feat/standby` and asked for a build on this Mac, as the run on GitHub waits for a macOS runner again.
  `scripts/build-release.sh` on the same tree as `main`, then `gh release create`; steps in `docs/releasing.md`.
- Checks: the zip downloaded from the release has the right checksum and signature; the host in it meets the designated
  requirement of the installed ones; neither program names the builder's home or user.

### The app is called MacControl — 2026-12-15

- On the user's request, on `feat/maccontrol-name`: the app's file, window, menus, messages, the release zip and its title.
  Kept: `MacRemoteHost.app` with its path and log, the bundle identifiers, programs, crates, variables and the folder of
  the recent hosts. macOS shows the host by its file name, whatever its `Info.plist` says, so the texts that send the user
  to "MacRemote Host" in System Settings stay too.
- Checks: 264 unit tests, clippy and format; the signed app was opened with a home folder of its own, where Dock, window
  and menu say MacControl. `docs/images/main-window.png` is new, `connected.jpg` still shows the old name.
- The version goes to 0.2.1, for a release under the new name: built on the user's Mac once the branch is merged.

### The app's icon on main — 2026-12-15

- On the user's request, on `feat/app-icon` from `main`: `scripts/viewer/MacControl.icns` as drawn on
  `feat/remote-windows`, named in the viewer's `Info.plist` and copied in by `scripts/bundle-viewer.sh`. The drawing
  code stays on that branch, as it shares its module with the icons of remote windows. The version is 0.2.1 already.
- Checks: `scripts/bundle-viewer.sh`; the app has the icon, byte for byte the one of `feat/remote-windows`, version
  0.2.1, and a valid signature. Not looked at in Finder or the Dock.

### Version 0.2.2 — 2026-12-15

- v0.2.1 was released on 2026-12-14 from `main` before the icon reached it (#5). The user chose a new version for the
  release with the icon rather than a new zip under 0.2.1: `feat/version-0.2.2` raises it, to be built on the user's
  Mac once merged.
