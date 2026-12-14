"""A STUN server for one network, to measure a path other than the punched one.

    python3 -m natprobe.stunserver ADDRESS PORT PORT

Run it on an address inside a VPN and give both ports to `pathtest --stun`: both
ends then learn their addresses inside the VPN and connect there, with the same
transport and the same traffic as on the direct path.
"""

import selectors
import socket
import struct
import sys

from .stun import ATTR_XOR_MAPPED, BINDING_REQUEST, BINDING_SUCCESS, MAGIC_COOKIE, is_stun


def answer(request, source):
    """The binding success that tells `source` its own address, or None."""
    if not is_stun(request) or struct.unpack("!H", request[:2])[0] != BINDING_REQUEST:
        return None
    ip, port = source
    raw = struct.unpack("!I", socket.inet_aton(ip))[0] ^ MAGIC_COOKIE
    attribute = struct.pack("!HHBBHI", ATTR_XOR_MAPPED, 8, 0, 1, port ^ (MAGIC_COOKIE >> 16), raw)
    return struct.pack("!HHI", BINDING_SUCCESS, len(attribute), MAGIC_COOKIE) + request[8:20] + attribute


def serve(address, ports):
    selector = selectors.DefaultSelector()
    for port in ports:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.bind((address, port))
        selector.register(sock, selectors.EVENT_READ)
    while True:
        for key, _ in selector.select():
            request, source = key.fileobj.recvfrom(1500)
            reply = answer(request, source)
            if reply:
                key.fileobj.sendto(reply, source)


if __name__ == "__main__":
    serve(sys.argv[1], [int(port) for port in sys.argv[2:]])
