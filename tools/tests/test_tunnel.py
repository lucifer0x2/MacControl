"""Loopback check: TCP through the tunnel over a UDP pair that drops packets.

Run from the tools directory:  python3 -m unittest tests.test_tunnel -v
"""
import os
import random
import socket
import threading
import time
import unittest

from natprobe import secure, tunnel


class Lossy:
    """A UDP socket that silently drops a share of what it is asked to send."""

    def __init__(self, sock, rate, seed, wire=None):
        self._sock, self._rate, self._rng, self._wire = sock, rate, random.Random(seed), wire

    def sendto(self, data, addr):
        if self._wire is not None:
            self._wire.append(data)  # what an eavesdropper would see
        if self._rng.random() >= self._rate:
            self._sock.sendto(data, addr)


def _udp():
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.bind(("127.0.0.1", 0))
    return sock


def _receive_into(sock, endpoint):
    def loop():
        while True:
            data, addr = sock.recvfrom(2048)
            endpoint.on_packet(data, addr)
    threading.Thread(target=loop, daemon=True).start()


def _echo(conn, greeting=b""):
    conn.sendall(greeting)
    while True:
        data = conn.recv(65536)
        if not data:
            break
        conn.sendall(data)
    conn.close()


def _echo_server(seen=None, greeting=b""):
    server = socket.create_server(("127.0.0.1", 0))

    def loop():
        while True:
            conn, _ = server.accept()
            if seen is not None:
                seen.append(conn.getpeername())
            threading.Thread(target=_echo, args=(conn, greeting), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    return server.getsockname()[1]


def _free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def _echo_through(port, blob):
    """Send ``blob`` to the echo server via ``port`` and return what comes back."""
    client = socket.create_connection(("127.0.0.1", port))

    def send():
        client.sendall(blob)
        client.shutdown(socket.SHUT_WR)
    threading.Thread(target=send, daemon=True).start()
    parts = []
    while True:
        data = client.recv(65536)
        if not data:
            break
        parts.append(data)
    client.close()
    return b"".join(parts)


class TunnelTest(unittest.TestCase):
    def _tunnel(self, loss, near_id=None, far_id=None, wire=None, seen=None, greeting=b""):
        near_udp, far_udp, listen = _udp(), _udp(), _free_port()
        far = tunnel.Tunnel(Lossy(far_udp, loss, 2, wire), near_udp.getsockname(),
                            target=("127.0.0.1", _echo_server(seen, greeting)), identity=far_id)
        near = tunnel.Tunnel(Lossy(near_udp, loss, 1, wire), far_udp.getsockname(),
                             listen=listen, identity=near_id)
        _receive_into(near_udp, near)
        _receive_into(far_udp, far)
        return listen, near, far

    def _roundtrip(self, loss, size, **options):
        listen, near, far = self._tunnel(loss, **options)
        blob = os.urandom(size)
        started = time.monotonic()
        back = _echo_through(listen, blob)
        seconds = time.monotonic() - started
        self.assertEqual(len(back), len(blob))
        self.assertEqual(back, blob)
        totals = near.stats()["totals"]
        print(f"\n    {'tls' if near.stats()['encrypted'] else 'plain'} "
              f"loss {loss:.0%}: {size * 8 / seconds / 1e6:.1f} Mbps each way, "
              f"near sent {totals['sent']} resent {totals['resent']} "
              f"timeouts {totals['timeouts']}", end="")
        return near, far

    def test_clean_path(self):
        self._roundtrip(0.0, 8_000_000)

    def test_light_loss(self):
        self._roundtrip(0.01, 4_000_000)

    def test_heavy_loss(self):
        self._roundtrip(0.10, 1_000_000)

    def test_connections_are_closed_and_forgotten(self):
        near, far = self._roundtrip(0.02, 200_000)
        time.sleep(1.0)
        self.assertEqual(near.stats()["connections"], 0)
        self.assertEqual(far.stats()["connections"], 0)

    def test_client_that_stops_sending_at_once_still_hears_the_server(self):
        listen, _, _ = self._tunnel(0.0, greeting=b"RFB 003.889\n")
        self.assertEqual(_echo_through(listen, b""), b"RFB 003.889\n")

    def test_parallel_connections(self):
        listen, _, _ = self._tunnel(0.02)
        blobs = [os.urandom(300_000) for _ in range(4)]
        results = [None] * len(blobs)

        def work(index):
            results[index] = _echo_through(listen, blobs[index])
        workers = [threading.Thread(target=work, args=(index,)) for index in range(len(blobs))]
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join(60)
        self.assertEqual(results, blobs)

    def test_refused_target_closes_the_client(self):
        near_udp, far_udp, listen = _udp(), _udp(), _free_port()
        far = tunnel.Tunnel(far_udp, near_udp.getsockname(), target=("127.0.0.1", _free_port()))
        near = tunnel.Tunnel(near_udp, far_udp.getsockname(), listen=listen)
        _receive_into(near_udp, near)
        _receive_into(far_udp, far)
        client = socket.create_connection(("127.0.0.1", listen))
        client.settimeout(5)
        try:
            self.assertEqual(client.recv(16), b"")
        except ConnectionError:
            pass  # a reset is an equally clear answer
        finally:
            client.close()


class EncryptedTunnelTest(TunnelTest):
    """Every plain test again with TLS, plus what only TLS promises."""

    identity = None

    def _tunnel(self, loss, **options):
        cls = type(self)
        cls.identity = cls.identity or secure.new_identity()
        options.setdefault("near_id", cls.identity)
        options.setdefault("far_id", cls.identity)
        return super()._tunnel(loss, **options)

    def _refused(self, **options):
        seen = []
        listen, _, _ = super()._tunnel(0.0, seen=seen, **options)
        client = socket.create_connection(("127.0.0.1", listen))
        client.settimeout(secure.HANDSHAKE_TIMEOUT + 5)
        client.sendall(b"hello")
        try:
            self.assertEqual(client.recv(16), b"")
        except ConnectionError:
            pass
        finally:
            client.close()
        self.assertEqual(seen, [], "the target must not be dialled for a stranger")

    def test_wire_carries_no_plaintext(self):
        wire, marker = [], os.urandom(48)
        listen, near, _ = self._tunnel(0.0, wire=wire)
        self.assertEqual(_echo_through(listen, marker * 50), marker * 50)
        self.assertNotIn(marker, b"".join(wire))
        self.assertTrue(near.stats()["encrypted"])

    def test_plain_wire_would_show_it(self):
        wire, marker = [], os.urandom(48)
        listen, _, _ = TunnelTest._tunnel(self, 0.0, wire=wire)
        self.assertEqual(_echo_through(listen, marker * 50), marker * 50)
        self.assertIn(marker, b"".join(wire))  # proves the check above can fail

    def test_negotiates_tls12_aead(self):
        listen, near, _ = self._tunnel(0.0)
        client = socket.create_connection(("127.0.0.1", listen))
        client.sendall(b"ping")
        self.assertEqual(client.recv(4), b"ping")
        described = near.stats()["tls"]
        client.close()
        self.assertEqual(len(described), 1)
        self.assertRegex(described[0], r"^TLSv1\.[23] .*(GCM|CHACHA20)")

    def test_other_identity_is_refused(self):
        self._refused(near_id=secure.new_identity(), far_id=self.identity or secure.new_identity())

    def test_unencrypted_peer_is_refused(self):
        self._refused(near_id=None, far_id=secure.new_identity())


if __name__ == "__main__":
    unittest.main()
