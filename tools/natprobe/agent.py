"""UDP agent: owns sockets, answers probes, and records what it receives.

One agent runs on each machine. Every public method is an RPC operation
(see rpc.py), so arguments and return values must be JSON-serialisable.
"""
import json
import resource
import select
import socket
import threading
import time

from . import flow, stun, tunnel

PROBE = b"MRP1"
ACK = b"MRA1"
MAX_SOCKETS = 900  # select() cannot watch file descriptors >= 1024
RECEIVE_BUFFER = 4 * 1024 * 1024
DRAIN_LIMIT = 64  # packets read from one socket per wake-up


class UdpAgent:
    def __init__(self):
        soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
        want = 4096 if hard == resource.RLIM_INFINITY else min(4096, hard)
        if soft < want:
            resource.setrlimit(resource.RLIMIT_NOFILE, (want, hard))
        self._socks = {}
        self._next_sid = 1
        self._lock = threading.Lock()
        self._stun = {}
        self._events = []
        self._flows = flow.FlowTable()
        self._tunnel = None
        threading.Thread(target=self._rx_loop, daemon=True).start()

    # ---- RPC operations -------------------------------------------------

    def open(self, count=1, port=0):
        """Open UDP sockets; returns [{'sid', 'port'}]."""
        out = []
        for _ in range(count):
            if len(self._socks) >= MAX_SOCKETS:
                raise RuntimeError("socket limit reached")
            sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            try:
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, RECEIVE_BUFFER)
            except OSError:
                pass  # keep the system default
            sock.bind(("0.0.0.0", port))
            with self._lock:
                sid = self._next_sid
                self._next_sid += 1
                self._socks[sid] = sock
            out.append({"sid": sid, "port": sock.getsockname()[1]})
        return out

    def stun(self, sid, servers=None, timeout=0.6, tries=3):
        """Query servers one by one from a single socket, in order."""
        sock = self._socks[sid]
        out = []
        for server in servers or stun.DEFAULT_SERVERS:
            try:
                dest = stun.resolve(server)
            except OSError:
                out.append({"server": server, "mapped": None, "error": "resolve"})
                continue
            mapped = None
            for _ in range(tries):
                txid, packet = stun.build_request()
                sock.sendto(packet, dest)
                mapped = self._wait_stun([txid], timeout).get(txid)
                if mapped:
                    break
            out.append({"server": server, "dest": list(dest), "mapped": mapped})
        return out

    def stun_each(self, sids, server, timeout=1.5):
        """Query one server from many sockets; returns per-socket mappings."""
        dest = stun.resolve(server)
        pending = {}
        for sid in sids:
            txid, packet = stun.build_request()
            self._socks[sid].sendto(packet, dest)
            pending[sid] = txid
        found = self._wait_stun(list(pending.values()), timeout)
        return [
            {
                "sid": sid,
                "port": self._socks[sid].getsockname()[1],
                "mapped": found.get(txid),
            }
            for sid, txid in pending.items()
        ]

    def send(self, sids, dests, tag="", repeat=1, gap=0.0):
        """Send probe packets from each socket to each destination.

        ``gap`` is the average spacing in seconds; packets go out in small
        bursts because short sleeps are far coarser than requested.
        """
        sent = 0
        slot = 0
        started = time.monotonic()
        for _ in range(repeat):
            for sid in sids:
                sock = self._socks[sid]
                for ip, port in dests:
                    body = {"tag": tag, "sid": sid, "ts": time.monotonic()}
                    try:
                        sock.sendto(PROBE + json.dumps(body).encode(), (ip, port))
                        sent += 1
                    except OSError:
                        pass
                    slot += 1
                    ahead = started + slot * gap - time.monotonic()
                    if ahead > 0.005:
                        time.sleep(ahead)
        return sent

    def events(self):
        """Everything received so far (probes and acks)."""
        with self._lock:
            return list(self._events)

    def flow_send(self, sid, dest, stream, mbps, fps=60, seconds=10):
        """Start a background video-like flow; poll flow_status for the end."""
        self._flows.start(self._socks[sid], dest, stream, mbps, fps, seconds)
        return True

    def flow_status(self, stream):
        return self._flows.status(stream)

    def flow_stats(self, stream):
        """Receiver-side statistics for a flow, or None if nothing arrived."""
        return self._flows.stats(stream)

    def tunnel_start(self, sid, dest, listen=None, target=None, identity=None):
        """Carry TCP over an open path: accept on ``listen`` or dial ``target``."""
        self._tunnel = tunnel.Tunnel(self._socks[sid], dest, listen, target, identity)
        return True

    def tunnel_stats(self):
        return self._tunnel.stats()

    def close(self, keep=None):
        """Close every socket except the ones listed in ``keep``."""
        keep = set(keep or [])
        with self._lock:
            closing = {sid: sock for sid, sock in self._socks.items() if sid not in keep}
            self._socks = {sid: sock for sid, sock in self._socks.items() if sid in keep}
        for sock in closing.values():
            sock.close()
        return len(closing)

    # ---- internals ------------------------------------------------------

    def _wait_stun(self, txids, timeout):
        deadline = time.monotonic() + timeout
        while True:
            with self._lock:
                found = {t: self._stun[t] for t in txids if t in self._stun}
            if len(found) == len(txids) or time.monotonic() >= deadline:
                return found
            time.sleep(0.01)

    def _rx_loop(self):
        while True:
            with self._lock:
                by_sock = {sock: sid for sid, sock in self._socks.items()}
            if not by_sock:
                time.sleep(0.02)
                continue
            try:
                ready, _, _ = select.select(list(by_sock), [], [], 0.05)
            except (OSError, ValueError):  # a socket was closed meanwhile
                continue
            for sock in ready:
                for _ in range(DRAIN_LIMIT):
                    try:
                        data, addr = sock.recvfrom(2048, socket.MSG_DONTWAIT)
                    except OSError:  # drained, or closed meanwhile
                        break
                    self._handle(by_sock[sock], sock, data, addr)

    def _handle(self, sid, sock, data, addr):
        now = time.monotonic()
        if data[:4] == flow.MAGIC:
            self._flows.on_packet(data, now)
            return
        if data[:4] == tunnel.MAGIC:
            if self._tunnel:
                self._tunnel.on_packet(data, addr)
            return
        if stun.is_stun(data):
            parsed = stun.parse_response(data)
            if parsed:
                with self._lock:
                    self._stun[parsed[0]] = list(parsed[1])
            return
        kind = {PROBE: "probe", ACK: "ack"}.get(data[:4])
        if kind is None:
            return
        try:
            body = json.loads(data[4:].decode())
        except ValueError:
            body = {}
        event = {
            "kind": kind,
            "sid": sid,
            "from": list(addr),
            "tag": body.get("tag"),
            "peer_sid": body.get("sid"),
        }
        if kind == "ack" and isinstance(body.get("ts"), float):
            event["rtt_ms"] = round((now - body["ts"]) * 1000, 1)
        with self._lock:
            self._events.append(event)
        if kind == "probe":
            try:
                sock.sendto(ACK + data[4:], addr)
            except OSError:
                pass
