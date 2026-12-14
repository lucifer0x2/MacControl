"""TLS for one tunnelled connection, run over in-memory buffers.

Both ends hold the same throwaway certificate and key, handed to the peer
over the ssh control channel, and each accepts nothing but that certificate.
So the forwarded bytes are encrypted, and neither end talks to a stranger.
"""
import os
import ssl
import subprocess
import tempfile
import threading
from pathlib import Path

HANDSHAKE_TIMEOUT = 15.0
CIPHERS = "ECDHE+AESGCM:ECDHE+CHACHA20"
_OLD_PROTOCOLS = ssl.OP_NO_SSLv3 | ssl.OP_NO_TLSv1 | ssl.OP_NO_TLSv1_1


def new_identity():
    """A fresh self-signed certificate and its private key, as PEM text."""
    with tempfile.TemporaryDirectory() as folder:
        key, cert = os.path.join(folder, "key.pem"), os.path.join(folder, "cert.pem")
        subprocess.run(
            ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
             "-subj", "/CN=natprobe", "-keyout", key, "-out", cert],
            check=True, capture_output=True,
        )
        return {"cert": Path(cert).read_text(), "key": Path(key).read_text()}


def context(identity, server_side):
    """An SSL context that presents ``identity`` and trusts only ``identity``."""
    made = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER if server_side else ssl.PROTOCOL_TLS_CLIENT)
    made.options |= _OLD_PROTOCOLS
    made.set_ciphers(CIPHERS)
    made.check_hostname = False  # the pinned certificate is the identity
    made.verify_mode = ssl.CERT_REQUIRED
    made.load_verify_locations(cadata=identity["cert"])
    with tempfile.TemporaryDirectory() as folder:  # a key can only be loaded from a file
        path = os.path.join(folder, "identity.pem")
        with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as handle:
            handle.write(identity["key"] + identity["cert"])
        made.load_cert_chain(path)
    return made


class Channel:
    """One TLS session; the caller moves its bytes to and from the peer."""

    def __init__(self, context, server_side):
        self._incoming, self._outgoing = ssl.MemoryBIO(), ssl.MemoryBIO()
        self._tls = context.wrap_bio(self._incoming, self._outgoing, server_side=server_side)
        self._lock = threading.Lock()
        self._settled = threading.Event()  # handshake finished or given up
        self.established = self.closed = self.failed = False

    def begin(self):
        """Client side: produce the first handshake message."""
        with self._lock:
            self._advance()

    def feed(self, data):
        """Take bytes from the peer; returns the plaintext they carried."""
        chunks = []
        with self._lock:
            self._incoming.write(data)
            self._advance()
            while self.established and not self.closed:
                try:
                    chunk = self._tls.read(65536)
                except ssl.SSLWantReadError:
                    break
                except ssl.SSLZeroReturnError:
                    chunk = b""
                if chunk:
                    chunks.append(chunk)
                else:
                    self.closed = True  # the peer has said it is done sending
        return b"".join(chunks)

    def wait(self):
        """Block until the handshake has finished; raise if it never does."""
        if not self._settled.wait(HANDSHAKE_TIMEOUT) or self.failed:
            raise OSError("no secure channel")

    def write(self, data):
        """Encrypt ``data``; blocks until the handshake has finished."""
        self.wait()
        view = memoryview(data)
        with self._lock:
            while view:
                view = view[self._tls.write(view):]

    def take(self):
        """Bytes waiting to be sent to the peer."""
        with self._lock:
            return self._outgoing.read()

    def close_write(self):
        """Tell the peer nothing more will be sent."""
        with self._lock:
            try:
                self._tls.unwrap()
            except ssl.SSLError:
                pass  # the notice is queued; the peer's own may still be on its way

    def fail(self):
        self.failed = True
        self._settled.set()

    def describe(self):
        if not self.established:
            return "handshake"
        return f"{self._tls.version()} {self._tls.cipher()[0]}"

    def _advance(self):
        if self.established:
            return
        try:
            self._tls.do_handshake()
        except ssl.SSLWantReadError:
            return
        self.established = True
        self._settled.set()
