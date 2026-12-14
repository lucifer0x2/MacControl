"""TCP source that behaves like a screen-sharing server: one frame per tick."""
import os, random, socket, struct, sys, time
MBPS, FPS, SECONDS, PORT = float(sys.argv[1]), 60, int(sys.argv[2]), 5998
server = socket.create_server(("127.0.0.1", PORT))
server.settimeout(120)
conn, _ = server.accept()
conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
rng, blob = random.Random(1), os.urandom(1 << 20)
frame_bytes, start = MBPS * 1e6 / 8 / FPS, time.monotonic()
for frame in range(SECONDS * FPS):
    due = start + frame / FPS
    while time.monotonic() < due:
        time.sleep(0)
    scale = 6.0 if frame % (FPS * 10) == FPS * 5 else rng.uniform(0.6, 1.4)
    size = int(frame_bytes * scale)
    # stamp with the time the frame was due, so waiting on a slow tunnel counts as delay
    conn.sendall(struct.pack("!IQI", frame, int(due * 1e6), size) + blob[:size])
conn.shutdown(socket.SHUT_WR)
while conn.recv(65536):
    pass
