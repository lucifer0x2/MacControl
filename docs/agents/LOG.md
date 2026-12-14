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
