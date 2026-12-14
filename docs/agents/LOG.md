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
