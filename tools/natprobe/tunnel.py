"""Carry TCP connections over one punched UDP socket pair.

The listening side accepts TCP connections and opens a stream for each; the
other side dials a fixed target for every new stream. With an identity (see
secure.py) every connection runs inside TLS and the target is dialled only
after the other end has proved it holds the same identity. Without one,
whoever can see the UDP path sees the forwarded bytes.
"""
import socket
import struct
import threading
import time

from . import arq, secure
from .link import Link

MAGIC = b"MRT1"
HEADER = struct.Struct("!4sIBIIH")  # magic, connection, kind, seq, ack, window
PING, PONG = 5, 6
CHUNK = 1200 - HEADER.size
TICK = 0.01
KEEPALIVE = 2.0
_STAMP = struct.Struct("!d")


class Tunnel:
    def __init__(self, sock, peer, listen=None, target=None, identity=None):
        """``listen``: local TCP port to accept on; ``target``: (host, port) to dial."""
        self._sock, self._peer = sock, tuple(peer)
        self._target = tuple(target) if target else None
        self._context = secure.context(identity, bool(target)) if identity else None
        self._lock = threading.Lock()
        self._links, self._next_conn = {}, 1
        self._retired = {}  # connection id -> True if it ended cleanly
        self._bytes = {"in": 0, "out": 0}  # TCP bytes into / out of the tunnel
        self._past = {"sent": 0, "resent": 0, "timeouts": 0, "duplicates": 0}
        self._last_rx = time.monotonic()
        self._ping_ms = None
        if listen:
            server = socket.create_server(("127.0.0.1", listen))
            threading.Thread(target=self._accept, args=(server,), daemon=True).start()
        threading.Thread(target=self._timer, daemon=True).start()

    def on_packet(self, data, addr):
        if tuple(addr) != self._peer or len(data) < HEADER.size:
            return
        _, conn, kind, seq, ack, window = HEADER.unpack_from(data)
        payload = data[HEADER.size:]
        self._last_rx = time.monotonic()
        if kind == PING:
            self._emit(0, PONG, 0, 0, 0, payload)
        elif kind == PONG:
            if len(payload) == _STAMP.size:
                self._ping_ms = round((self._last_rx - _STAMP.unpack(payload)[0]) * 1000, 1)
        else:
            link = self._links.get(conn) or self._unknown(conn, kind, seq)
            if link is not None:
                link.stream.on_packet(kind, seq, ack, window, payload)

    def stats(self):
        links = list(self._links.values())
        totals = dict(self._past)
        streams = [link.stream.snapshot() for link in links]
        for snapshot in streams:
            for key in totals:
                totals[key] += snapshot[key]
        return {
            "connections": len(links), "bytes": dict(self._bytes), "totals": totals,
            "streams": streams, "ping_ms": self._ping_ms,
            "silent_s": round(time.monotonic() - self._last_rx, 1),
            "tls": sorted({link.channel.describe() for link in links if link.channel}),
            "encrypted": self._context is not None,
        }

    # ---- internals ------------------------------------------------------

    def _emit(self, conn, kind, seq, ack, window, payload):
        try:
            self._sock.sendto(HEADER.pack(MAGIC, conn, kind, seq, ack, window) + payload, self._peer)
        except OSError:
            pass  # counts as a lost packet; the stream resends

    def _count(self, key, size):
        self._bytes[key] += size

    def _unknown(self, conn, kind, seq):
        """A packet for a connection that is not open: open it or answer it."""
        carries = kind in (arq.DATA, arq.FIN)
        if self._retired.get(conn):  # ended cleanly, so everything had arrived
            if carries:
                self._emit(conn, arq.ACK, 0, seq + 1, arq.RECEIVE_WINDOW, b"")
        elif carries and self._target and conn not in self._retired:
            link = self._add(conn, None)
            threading.Thread(target=self._dial, args=(conn, link), daemon=True).start()
            return link
        elif kind != arq.RST:
            self._emit(conn, arq.RST, 0, 0, 0, b"")  # stop the sender retrying
        return None

    def _add(self, conn, tcp):
        link = Link(lambda *packet: self._emit(conn, *packet), CHUNK,
                    self._context, bool(self._target), tcp)
        with self._lock:
            self._links[conn] = link
        return link

    def _accept(self, server):
        while True:
            tcp, _ = server.accept()
            with self._lock:
                conn, self._next_conn = self._next_conn, self._next_conn + 1
            link = self._add(conn, tcp)
            try:
                link.open()
            except (OSError, arq.StreamClosed):
                self._drop(conn, link)
                continue
            self._start(conn, link)

    def _dial(self, conn, link):
        try:
            link.handshake()
            link.tcp = socket.create_connection(self._target, timeout=5)
            link.tcp.settimeout(None)
        except (OSError, arq.StreamClosed):
            self._drop(conn, link)
            return
        if link.stream.reset:  # given up while dialling
            link.tcp.close()
            return
        self._start(conn, link)

    def _start(self, conn, link):
        link.tcp.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        for pump in (link.pump_in, link.pump_out):
            threading.Thread(target=self._run, args=(conn, link, pump), daemon=True).start()

    def _run(self, conn, link, pump):
        try:
            pump(self._count)
        except (OSError, arq.StreamClosed):
            self._drop(conn, link)

    def _drop(self, conn, link):
        """Abort one connection and tell the other side."""
        if not link.stream.reset:
            link.abort()
            self._emit(conn, arq.RST, 0, 0, 0, b"")

    def _reap(self, conn, link):
        with self._lock:
            self._links.pop(conn, None)
            self._retired[conn] = not link.stream.reset
            for key in self._past:
                self._past[key] += link.stream.counters[key]
        link.close()

    def _timer(self):
        next_ping = 0.0
        while True:
            time.sleep(TICK)
            for conn, link in list(self._links.items()):
                link.stream.tick()
                if link.stream.finished:
                    self._reap(conn, link)
            now = time.monotonic()
            if now >= next_ping:  # keeps the NAT mappings alive and measures RTT
                next_ping = now + KEEPALIVE
                self._emit(0, PING, 0, 0, 0, _STAMP.pack(now))
