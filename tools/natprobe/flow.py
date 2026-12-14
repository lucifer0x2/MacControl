"""Video-like UDP traffic: a paced sender and receiver-side statistics.

The sender emits one "frame" per tick, split into fixed-size packets that
are spread over the first half of the frame interval, with a larger frame
every ten seconds to mimic a scene change. Clocks on the two machines are
not synchronised, so delay is reported relative to a rolling minimum.
"""
import random
import struct
import threading
import time

MAGIC = b"MRD1"
# magic, stream, seq, frame, index in frame, packets in frame, send time (us)
HEADER = struct.Struct("!4sIIIHHQ")
PACKET_BYTES = 1200
SCENE_CHANGE_SCALE = 6.0
BASELINE_WINDOW = 5.0  # seconds
LATE_MS = 50.0
HIST_BINS = 1000  # 1 ms bins; the last bin collects everything slower

_PAD = bytes(PACKET_BYTES - HEADER.size)


def _wait_until(deadline):
    # Yield-spin instead of sleeping: a process started over ssh gets its
    # timers stretched by macOS (a 2 ms sleep was measured at 13 ms), which
    # would turn every frame into a late burst. Costs one busy core.
    while time.monotonic() < deadline:
        time.sleep(0)


class FlowSender(threading.Thread):
    def __init__(self, sock, dest, stream, mbps, fps, seconds):
        super().__init__(daemon=True)
        self._sock, self._dest, self._stream = sock, tuple(dest), stream
        self._fps, self._seconds = fps, seconds
        self._frame_bytes = mbps * 1e6 / 8 / fps
        self.stats = {"packets": 0, "bytes": 0, "frames": 0, "errors": 0,
                      "max_late_ms": 0.0, "done": False}

    def run(self):
        rng = random.Random(self._stream)
        interval = 1.0 / self._fps
        stats, seq, start = self.stats, 0, time.monotonic()
        for frame in range(int(self._seconds * self._fps)):
            due = start + frame * interval
            _wait_until(due)
            late = (time.monotonic() - due) * 1000
            if late > stats["max_late_ms"]:
                stats["max_late_ms"] = round(late, 1)
            scene_change = frame % (self._fps * 10) == self._fps * 5
            scale = SCENE_CHANGE_SCALE if scene_change else rng.uniform(0.6, 1.4)
            count = max(1, round(self._frame_bytes * scale / PACKET_BYTES))
            spacing = interval * 0.5 / count
            for index in range(count):
                _wait_until(due + index * spacing)
                packet = HEADER.pack(MAGIC, self._stream, seq, frame, index, count,
                                     time.monotonic_ns() // 1000) + _PAD
                try:
                    self._sock.sendto(packet, self._dest)
                    stats["packets"] += 1
                    stats["bytes"] += len(packet)
                except OSError:
                    stats["errors"] += 1
                seq += 1
            stats["frames"] += 1
        stats["done"] = True


class FlowReceiver:
    def __init__(self, now):
        self._lock = threading.Lock()
        self._first = self._last = self._window_start = now
        self._cur_min = self._prev_min = float("inf")
        self._packets = self._bytes = self._reordered = 0
        self._max_seq = -1
        self._hist = [0] * (HIST_BINS + 1)
        self._frames = {}    # frame -> [received, expected, worst queue ms]
        self._timeline = {}  # second -> [received, highest seq so far]

    def on_packet(self, size, seq, frame, count, send_us, now):
        delay = now * 1000 - send_us / 1000  # ms, with an unknown clock offset
        with self._lock:
            if now - self._window_start > BASELINE_WINDOW:
                self._prev_min, self._cur_min, self._window_start = self._cur_min, delay, now
            elif delay < self._cur_min:
                self._cur_min = delay
            queue_ms = delay - min(self._cur_min, self._prev_min)
            self._hist[min(int(queue_ms), HIST_BINS)] += 1
            self._packets += 1
            self._bytes += size
            self._last = now
            if seq > self._max_seq:
                self._max_seq = seq
            else:
                self._reordered += 1
            record = self._frames.setdefault(frame, [0, count, 0.0])
            record[0] += 1
            record[2] = max(record[2], queue_ms)
            second = self._timeline.setdefault(int(now - self._first), [0, 0])
            second[0] += 1
            second[1] = self._max_seq

    def _percentile(self, hist, fraction):
        target, running = fraction * sum(hist), 0
        for ms, hits in enumerate(hist):
            running += hits
            if running >= target:
                return ms
        return HIST_BINS

    def summary(self):
        with self._lock:
            hist = list(self._hist)
            frames = [list(record) for record in self._frames.values()]
            timeline = sorted((sec, list(entry)) for sec, entry in self._timeline.items())
            out = {"packets": self._packets, "bytes": self._bytes,
                   "reordered": self._reordered,
                   "seconds": round(self._last - self._first, 2)}
        complete = [record for record in frames if record[0] >= record[1]]
        loss_seconds, worst, previous, per_second = 0, 0.0, -1, []
        for second, (received, max_seq) in timeline:
            expected, previous = max_seq - previous, max_seq
            per_second.append([second, received, expected])
            if expected > received:
                loss_seconds += 1
                worst = max(worst, 100.0 * (expected - received) / expected)
        out.update(
            frames_complete=len(complete),
            frames_late=sum(1 for record in complete if record[2] > LATE_MS),
            queue_ms={"p50": self._percentile(hist, 0.50), "p95": self._percentile(hist, 0.95),
                      "p99": self._percentile(hist, 0.99), "max": max(
                          (ms for ms, hits in enumerate(hist) if hits), default=0)},
            loss_seconds=loss_seconds,
            worst_second_loss_pct=round(worst, 1),
            timeline=per_second,  # [second, packets received, packets expected]
        )
        return out


class FlowTable:
    """All flows of one agent, keyed by stream id."""

    def __init__(self):
        self._senders = {}
        self._receivers = {}

    def start(self, sock, dest, stream, mbps, fps, seconds):
        self._senders[stream] = FlowSender(sock, dest, stream, mbps, fps, seconds)
        self._senders[stream].start()

    def status(self, stream):
        return dict(self._senders[stream].stats)

    def stats(self, stream):
        receiver = self._receivers.get(stream)
        return receiver.summary() if receiver else None

    def on_packet(self, data, now):
        _, stream, seq, frame, _, count, send_us = HEADER.unpack_from(data)
        receiver = self._receivers.get(stream)
        if receiver is None:
            receiver = self._receivers[stream] = FlowReceiver(now)
        receiver.on_packet(len(data), seq, frame, count, send_us, now)
