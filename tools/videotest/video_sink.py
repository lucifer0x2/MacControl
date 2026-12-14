"""Read frames from the tunnel and report throughput and frame delay per 10 s."""
import socket, struct, sys, time
client = socket.create_connection(("127.0.0.1", int(sys.argv[1])))
client.settimeout(60)
def exactly(count):
    parts = []
    while count:
        data = client.recv(min(count, 1 << 16))
        if not data:
            return None
        parts.append(data); count -= len(data)
    return b"".join(parts)
rows, start = [], time.monotonic()
while True:
    head = exactly(16)
    if head is None:
        break
    frame, due_us, size = struct.unpack("!IQI", head)
    if exactly(size) is None:
        break
    now = time.monotonic()
    rows.append((now - start, now * 1000 - due_us / 1000, size))
base = min(delay for _, delay, _ in rows)  # clocks differ; the fastest frame is the zero point
print(f"frames {len(rows)}, {sum(s for _, _, s in rows) * 8 / rows[-1][0] / 1e6:.1f} Mbps overall")
for window in range(0, int(rows[-1][0]) + 1, 10):
    part = [(d - base, s) for t, d, s in rows if window <= t < window + 10]
    if not part:
        continue
    delays = sorted(d for d, _ in part)
    pick = lambda q: delays[min(len(delays) - 1, int(q * len(delays)))]
    late = sum(1 for d in delays if d > 100)
    print(f"  {window:>3}-{window + 10:<3}s {sum(s for _, s in part) * 8 / 10 / 1e6:5.1f} Mbps | "
          f"frame delay p50 {pick(.5):6.0f} p95 {pick(.95):6.0f} max {delays[-1]:6.0f} ms | "
          f"frames >100 ms late: {late}/{len(part)}")
