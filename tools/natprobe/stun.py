"""Minimal STUN (RFC 5389) binding client helpers. IPv4 only."""
import os
import socket
import struct

MAGIC_COOKIE = 0x2112A442
BINDING_REQUEST = 0x0001
BINDING_SUCCESS = 0x0101
ATTR_MAPPED = 0x0001
ATTR_XOR_MAPPED = 0x0020

# Distinct IPs, plus hosts on two ports so that address-dependent and
# address+port-dependent mapping can be told apart. Two such pairs, because
# some ISPs drop UDP to port 53. Append only: scenarios.py picks by index.
DEFAULT_SERVERS = [
    "stun.l.google.com:19302",
    "stun1.l.google.com:19302",
    "stun.cloudflare.com:3478",
    "stun.cloudflare.com:53",
    "global.stun.twilio.com:3478",
    "stun.l.google.com:3478",
]


def resolve(server):
    """Resolve 'host:port' to an IPv4 (ip, port) tuple."""
    host, _, port = server.rpartition(":")
    info = socket.getaddrinfo(host, int(port), socket.AF_INET, socket.SOCK_DGRAM)
    return info[0][4]


def build_request():
    """Return (transaction_id, packet) for a binding request."""
    txid = os.urandom(12)
    return txid, struct.pack("!HHI", BINDING_REQUEST, 0, MAGIC_COOKIE) + txid


def is_stun(data):
    return (
        len(data) >= 20
        and data[0] < 4
        and data[4:8] == struct.pack("!I", MAGIC_COOKIE)
    )


def parse_response(data):
    """Return (transaction_id, (ip, port)) for a binding success, else None."""
    msg_type, length = struct.unpack("!HH", data[:4])
    if msg_type != BINDING_SUCCESS:
        return None
    txid = data[8:20]
    pos, end = 20, min(len(data), 20 + length)
    fallback = None
    while pos + 4 <= end:
        atype, alen = struct.unpack("!HH", data[pos:pos + 4])
        value = data[pos + 4:pos + 4 + alen]
        if alen >= 8 and value[1] == 1:  # IPv4 family
            if atype == ATTR_XOR_MAPPED:
                port = struct.unpack("!H", value[2:4])[0] ^ (MAGIC_COOKIE >> 16)
                raw = struct.unpack("!I", value[4:8])[0] ^ MAGIC_COOKIE
                return txid, (socket.inet_ntoa(struct.pack("!I", raw)), port)
            if atype == ATTR_MAPPED:
                port = struct.unpack("!H", value[2:4])[0]
                fallback = (socket.inet_ntoa(value[4:8]), port)
        pos += 4 + alen + (-alen % 4)
    return (txid, fallback) if fallback else None
