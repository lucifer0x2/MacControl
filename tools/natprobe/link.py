"""One forwarded TCP connection: a socket, a stream and, optionally, TLS."""
import socket
import threading
import time

from . import arq, secure

READ = 16384  # bytes per TCP read when encrypting (one TLS record)


class Link:
    def __init__(self, emit, chunk, context=None, server_side=False, tcp=None):
        self.stream = arq.Stream(emit, time.monotonic)
        self.tcp = tcp
        self.channel = secure.Channel(context, server_side) if context else None
        self._chunk = chunk
        self._tx = threading.Lock()  # keeps TLS output in order on the stream
        self._early = b""  # plaintext that arrived with the end of the handshake

    def open(self):
        """Accepting side: announce the connection and start the handshake."""
        self.stream.send(b"")
        if self.channel:
            self.channel.begin()
            self._flush()

    def handshake(self):
        """Dialling side: finish TLS before anything touches the target."""
        while self.channel and not self.channel.established:
            data = self.stream.read()
            if data is None:
                raise arq.StreamClosed()
            self._early += self.channel.feed(data)
            self._flush()

    def pump_in(self, count):
        """TCP -> stream, until the TCP side stops sending."""
        while True:
            data = self.tcp.recv(READ if self.channel else self._chunk)
            if not data:
                break
            count("in", len(data))
            if self.channel:
                self.channel.write(data)
                self._flush()
            else:
                self.stream.send(data)
        if self.channel:
            self.channel.wait()  # a client may stop sending before the handshake ends
            self.channel.close_write()
            self._flush()
        self.stream.send(b"", arq.FIN)

    def pump_out(self, count):
        """Stream -> TCP, until the peer stops sending."""
        data = self._early
        while True:
            if data:
                self.tcp.sendall(data)
                count("out", len(data))
            data = self.stream.read()
            if data is None:
                break
            if self.channel:
                data = self.channel.feed(data)
                self._flush()
        if self.channel and not self.channel.closed:
            raise arq.StreamClosed()  # cut short: the peer never said it was done
        try:
            self.tcp.shutdown(socket.SHUT_WR)
        except OSError:
            pass  # already closed by the reaper: the connection ended cleanly

    def abort(self):
        self.stream.abort()
        if self.channel:
            self.channel.fail()

    def close(self):
        if self.tcp is not None:
            for step in (lambda: self.tcp.shutdown(socket.SHUT_RDWR), self.tcp.close):
                try:
                    step()
                except OSError:
                    pass

    def _flush(self):
        """Put whatever TLS wants to say onto the stream."""
        with self._tx:
            data = self.channel.take()
            for start in range(0, len(data), self._chunk):
                self.stream.send(data[start:start + self._chunk])
