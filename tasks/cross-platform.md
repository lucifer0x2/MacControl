# M5 — Windows and Linux support

Planned. Extend MacControl to Windows and Linux as both viewer and host. Keep the
native Mac apps working throughout. The first end-to-end target is a Windows viewer
controlling an existing Mac host without requiring a host upgrade.

## Workspace and scope

Use the MacControl workspace and a feature branch for the phase being implemented.
Deliver each phase separately. Start with a single display, hardware HEVC and a
logged-in desktop. Record the OS versions, GPU support and desktop environments
tested. Treat unattended access to locked Windows and Linux desktops, login screens
and additional codecs as separate decisions.

## Phases and acceptance criteria

1. **Shared Rust code.** Keep framing, session logic, adaptation, frame recovery,
   QUIC, STUN and birthday punch shared. Isolate Mach timing, socket polling,
   local signalling and platform APIs as each port needs them. Test the shared
   code on all three systems and rerun Mac-to-Mac checks before moving on.
2. **Windows viewer → Mac host.** Connect over SSH and the direct UDP path to a
   protocol 4 Mac host. Decode and display HEVC, change the resolution ceiling,
   send keyboard and pointer input, exchange clipboard text and reconnect.
   Test modifier translation against the existing macOS keycodes on the wire.
3. **Mac viewer → Windows host.** Implement capture, hardware encoding, input,
   clipboard and host lifecycle controls. Verify that turning the host off ends
   the session and keeps it off after login. Report unavailable permissions clearly.
4. **Windows viewer → Windows host.** Verify a complete session without a Mac
   at either end. Package and test both roles on a clean Windows installation.
5. **Linux viewer.** Verify display, input, clipboard and reconnect against both
   existing hosts. Document the supported display server and decoder backends.
6. **Linux host.** Test capture and control on X11 and Wayland separately.
   Exercise permission grants, denial and revocation with the supported desktop
   environments. Verify all three viewers against the Linux host and package both roles.

## Platform matrix

Cells show the phase that verifies each pairing. Update the matrix with results as
each phase ships. Cross-compilation alone does not demonstrate interoperability.

| Viewer / Host | macOS | Windows | Linux |
| --- | --- | --- | --- |
| macOS | 1 and regression checks | 3 | 6 |
| Windows | 2 | 4 | 6 |
| Linux | 5 | 5 | 6 |

## Verification

- Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo fmt --all -- --check` on macOS. Add native CI builds and tests for
  the supported targets on Windows and Linux as each role becomes available.
- For each pairing, use two machines across NAT. Verify direct video, resolution
  adaptation under load, keyboard shortcuts, pointer coordinates, clipboard in
  both directions, disconnect and reconnect. Use synthetic data and isolated
  clipboards. Check that no input or clipboard work leaks into another session.
- Compare time to first frame, sustained frame rate and frame delay with the Mac
  baseline on the same path. Test [Standby and Resume](standby.md) when both peers
  support it. Verify that unavailable features remain disabled with older peers.

## Deliverables and authority

Deliver the platform code, regression tests, build and packaging instructions,
CI coverage and a verified support matrix in the user documentation. Record
untested combinations and known limitations. Preserve per-session authentication,
SSH signalling and local-only host control without adding a public listener.
Keep existing Mac bundle identifiers and signing behavior. Follow `AGENTS.md` for
dependencies, machine access and deployment. Commit and push only when asked.
