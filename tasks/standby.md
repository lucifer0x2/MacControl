# M2d — Standby and Resume

Done: built on 2026-12-14, tried on the real pair by 2026-12-15. Design and results:
"Standby and Resume" in `docs/screenshare-plan.md`. Keep the authenticated direct connection while the user takes a break.
The user can lock the host, turn off both displays and resume without a new birthday punch.

## Scope

Work in the MacControl workspace on the feature branch assigned at implementation time.
Start with the viewer controls and network session, host session and power assertions,
and protocol messages. Reuse the existing QUIC keep-alive.

- Offer Pause, Resume and Disconnect. Let the user choose to lock the host on pause.
  Show the actual lock state and report a failed lock request.
- In Standby, let both displays sleep while preventing idle system sleep on both Macs.
  Stop capture, encoding and video feedback. Clear the viewer image, release held keys
  and buttons, and suspend remote input and clipboard transfers in both directions.
  Discard pending work so it cannot replay on resume.
- On Resume, wake the host display, refresh its size and restart capture with a fresh
  video configuration and keyframe. Leave a locked host locked for the user to unlock.
- On disconnect, host shutdown or transport loss, release power assertions and
  report the connection state accurately. A new connection counts as a reconnect.
- Enable Standby only when both peers support it. Preserve existing connections to
  older supported hosts. Keep ordinary lock-screen control available during active use.

Full system sleep, lid closure and network changes may require reconnection.
Open options include automatic pause on viewer lock or minimize and a standby time limit.

## Acceptance and verification

1. Test repeated Pause and Resume, delayed messages, lock failure, unsupported peers,
   disconnect during Standby and transport loss. Use synthetic input and a private
   pasteboard. Check that no paused input, clipboard data or stale frames cross the boundary.
2. Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`
   and `cargo fmt --all -- --check`.
3. On two Macs across NAT, connect once, pause with the host locked and leave both
   displays off for at least five minutes. Confirm that video stops and keep-alives
   continue. Wake the viewer and resume. Verify the same QUIC connection delivers the
   lock screen with no new SSH signalling, STUN, birthday punch or QUIC handshake.
4. Let the user unlock the host and verify input and video. Repeat the cycle, then
   disconnect from Standby and verify both Macs return to their normal sleep policies.
   Measure idle traffic and time to first fresh frame. Report any untested cases.

## Deliverables and authority

Deliver the implementation, regression tests, updated user documentation and verification
results. Follow `AGENTS.md` for real-machine checks. Notify the user before deployment
or screen locking, and leave passwords and permission grants to the user. Commit or push
only when asked.
