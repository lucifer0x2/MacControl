# MacControl — working rules for agents

Loaded into every session (Codex, Claude Code): rules, current status and references only.
Active log: `docs/agents/LOG.md`. Rejected approaches: `docs/REJECTED-APPROACHES.md`.

MacControl is a Mac-to-Mac remote desktop in Rust over a direct UDP path. The app the user opens is
`MacControl.app`. `MacRemoteHost.app`, the crates, binaries, bundle identifiers (`dev.macremote.*`) and
`MACREMOTE_*` variables still carry the earlier name MacRemote. Do not rename them in passing: macOS ties
the Screen Recording and Accessibility grants to the bundle identifier and the signing certificate.

## Working rules

- Read `PLAN.md` before implementing; it holds requirements, acceptance criteria and open decisions.
- Packaged tasks live in `tasks/` (created with the first handoff); read them before defining new
  work. Each file is a complete handoff: goal, scope, workspace/branch, AC, how to verify, expected
  outputs, authority.
- Codex: one fresh implementation session per task; the main session coordinates and accepts;
  workers do not delegate further; do not change model/effort; wait for the handoff before reviewing
  worker changes. Claude Code uses subagents under the same rules. In a single session, apply the
  same scope and AC directly.
- Search with `rg`, excluding `target/` and `build/`. Edit with the client's edit/patch tool.
- Verify exactly the affected area; record the command and observed result. Never claim a pass you
  did not run. Say which checks need the real pair of Macs and were not run.
- Keep other contributors' changes intact. Commit and push only when asked.
- Before adding a dependency or major design, read `docs/REJECTED-APPROACHES.md`; reviving a rejected
  approach needs user approval.

## Commands

| Purpose | Command |
| --- | --- |
| Unit tests | `cargo test --workspace` |
| Tests that need a real Mac (encoder, timing) | `cargo test --workspace -- --ignored hw_` |
| Lint and format | `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all -- --check` |
| Python tunnel tests | `cd tools && /usr/bin/python3 -m unittest tests.test_tunnel` |
| Run the viewer | `scripts/run-viewer.sh` |
| Bundle and sign the host; the whole app | `scripts/bundle-host.sh`; `scripts/bundle-viewer.sh` |
| Build a release | `scripts/build-release.sh`, see `docs/releasing.md` |
| Deploy the host / read its log | `scripts/deploy-host.sh`, `scripts/host-log.sh -f` |
| Measure on the real path | `scripts/pathtest.sh`, `scripts/measure-video.sh LABEL` |

Scripts that reach the host Mac need `MACREMOTE_PEER=user@host`; there is no default.
`MACREMOTE_SIGN_IDENTITY` names the code signing identity (default `Local Code Signing`).

## Safety on real machines

- Never type the user's password, and never grant Screen Recording or Accessibility; ask the user.
- Deploying restarts the host and ends a running session. Tell the user before that, and before
  locking or unlocking a Mac's screen.
- The host must not listen on a network port. Signalling goes over ssh to a Unix socket with
  directory mode 0700; certificates and tokens are made per session and never stored or logged.

## Repository hygiene

- English for committed content.
- The project is licensed `MIT OR Apache-2.0`. New dependencies must be permissive (MIT, Apache-2.0,
  BSD, ISC, Zlib or the like); no GPL, LGPL or code copied from elsewhere without its notice.
- No secrets, credentials, personal data, real IP addresses, machine names, user names or home
  paths in tracked files. Use `user@host`, `~` and the documentation ranges (192.0.2.0/24,
  198.51.100.0/24, 203.0.113.0/24). Machine notes go in untracked `CLAUDE.local.md`.
- Measurement output holds public addresses: keep it in ignored `results/` or `build/`, and put only
  the conclusions and the command to repeat it in tracked docs.
- Try the clipboard with `MACREMOTE_PASTEBOARD=<name>`, which replaces the user's own.
- Tests use synthetic fixtures and temporary directories; never touch real user data or services you
  did not start.

## Architecture

- `crates/proto`: messages, framing, frame assembly; pure logic, no macOS code.
- `crates/clipboard`: the Mac's clipboard for both sides. Text only; its content is never logged.
- `crates/transport`: STUN, punch, signalling, QUIC, pacing. `crates/host`: capture, encode, input.
  `crates/viewer`: window, decode, input. Host and viewer depend on proto, clipboard and transport,
  never on each other: the viewer runs the host's command line (`this_mac.rs`). Clipboard takes its
  size limit from proto.
- `crates/e2e`: tests only, runs the real host session against the real viewer; the one crate that depends on both.
- `tools/natprobe` is the Python reference for raw-path experiments; no Rust code or script in
  `scripts/` depends on it.
- Survey responsibilities and public interfaces before changing a feature; keep modules focused with
  small, explicit public APIs. Pure logic (`adapt.rs`, `sendq.rs`, proto) keeps unit tests.
- Source files: aim for 100–200 lines, consider splitting above 250, avoid more than 350 hand-written
  lines. Do not create abstractions only to hit a line count; report files left above the mark.
- Refactors preserve behavior and public APIs, update imports and tests, and avoid dependency cycles.

## Log and memory

- Keep this file ≤120 lines / ≤10 KB; check `wc -l -c AGENTS.md` before ending a session.
- "Current status" stays ~10 lines and is replaced, not appended.
- Append dated entries to `docs/agents/LOG.md` (`### <task> — YYYY-MM-DD`) at assignment, result,
  blocker and stop points; link reports instead of copying them.
- Around 300 log lines, delete closed entries after moving dropped approaches to
  `docs/REJECTED-APPROACHES.md`.
- Memory outside the repo holds only pointers and durable facts.

## Current status — 2026-12-14

- M1 (logged-in, locked Mac; HEVC; adaptive resolution) was accepted by the user on 2026-12-03.
- The Rust transport (M2a) is in use. Video as datagrams (M2b) and a stream per frame (M2c) are
  built and off by default; M2c is recommended as the default, the decision is open.
- The host is turned on and off with `macremote-host on|off|status` or the switch in the viewer's form.
- Standby (M2d) met its criteria on the real pair on 2026-12-15, in a trial of the user's, and is on `main`. What was not
  tried is under "Not checked" in the plan.
- Clipboard: send, get, automatic (off by default). Protocol 5: a viewer still talks to older hosts,
  without what they lack, but an older viewer refuses a new host, so update both Macs.
- v0.2.0 is released, still as MacRemote; the app is called MacControl since. Releases are built and signed on
  the user's Mac and uploaded with `gh` for now: the workflow `.github/workflows/release.yml` gets no macOS runner from GitHub and has never finished.
- Remote windows are pushed on `feat/remote-windows` with title-bar menus, scrolling gestures and the review's six
  fixes; no PR yet. Next, and what was found at the stop: `tasks/remote-windows-next.md`.
- Not started: login window (M3); lid closed, audio, several displays (M4).

## References

| Path | Read when |
| --- | --- |
| `README.md` | For what the project is and is not; keep its table true when a feature changes. |
| `PLAN.md` | Before any implementation. |
| `docs/screenshare-plan.md` | For the design, measurements and what was not verified, by section. |
| `docs/remote-windows.md` | Before touching views, the local window program or input into windows. |
| `docs/releasing.md` | Before changing the workflow, the packaging or the version. |
| `docs/agents/LOG.md` | At session start (open entries) and at every log write. |
| `docs/REJECTED-APPROACHES.md` | Before adding a dependency or major design. |
