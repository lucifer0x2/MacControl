# Rejected approaches

Reviving one of these needs the user's approval. Evidence is in `docs/screenshare-plan.md`.

| Approach | Why it was dropped | Section |
| --- | --- | --- |
| VNC / the built-in Screen Sharing protocol | The user chose an own protocol with HEVC and adaptive resolution. | Goal |
| Plain STUN hole punch alone | One NAT gives each destination a new random port, so the port STUN reports is not the one to send to. STUN still supplies the addresses and the NAT type for the birthday punch. | Network path |
| Python tunnel (`natprobe forward`) as the transport | Used 99% of a core and collapsed to seconds of delay while the host was encoding; hid the backlog in TCP buffers. Kept for experiments only. | First runs on the real host |
| quinn's own pacing | Releases bursts and depends on timers that fire late on macOS; the path drops bursts. Replaced by our pacer on a real-time thread. | The two things that had to be checked about quinn |
| Cubic or BBR as the default controller | BBR lost 5.1% and Cubic had the worse p99 on this path, one run each. Still selectable with `--cc` for measurements. | The two things that had to be checked about quinn |
| p95 frame delay as the congestion signal | Single late frames are normal; the stream walked down to 720p on a good path. The median is used. | First runs on the real host |
| Normal (not low-latency) HEVC rate control | Ignores the average bitrate on hard content and offers no long-term references. | Spike outcomes |
| The clipboard's text on the ordered stream, or beside it with a low priority only | 1 MB held up input for its whole way, 0.9 s at 10 Mbps. With priority alone it still fills the send window that all streams share. | Clipboard |
| Locking the host by posting Control-Command-Q | Depends on the keyboard layout and on the user not having changed the shortcut. `SACLockScreenImmediate` is private, but what counts is whether the screen is then locked. | Standby and Resume |
| Opening the path again when it is lost during standby | Wakes the host's display and shows its screen while nobody is there. | Standby and Resume |
| Reading the display's size inside the running host, also with a reconfiguration callback and a run loop | `CGDisplayCopyDisplayMode` returns nothing for a display that appeared after the process started. | Tailscale sign-in and sleeping displays |
