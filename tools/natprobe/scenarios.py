"""NAT traversal experiments run between two endpoints.

Each function takes endpoints exposing ``name`` and ``call(op, **args)``
(see rpc.py) and returns a JSON-serialisable result.
"""
import random
import time

from . import stun

PRIMARY = stun.DEFAULT_SERVERS[0]
BACKUP = stun.DEFAULT_SERVERS[2]


def _open(ep, count=1):
    return [entry["sid"] for entry in ep.call("open", count=count)]


def _mapped(ep, sid):
    for row in ep.call("stun", sid=sid, servers=[PRIMARY, BACKUP]):
        if row.get("mapped"):
            return row["mapped"]
    raise RuntimeError(f"{ep.name}: no STUN response")


def _events(ep, tag, kind=None, sid=None):
    return [
        event
        for event in ep.call("events")
        if event["tag"] == tag
        and (kind is None or event["kind"] == kind)
        and (sid is None or event["sid"] == sid)
    ]


def _best_rtt(events):
    values = [event["rtt_ms"] for event in events if "rtt_ms" in event]
    return min(values) if values else None


def mapping(ep):
    """Classify how the NAT picks a public port for one local socket."""
    sid = _open(ep)[0]
    rows = [row for row in ep.call("stun", sid=sid) if row.get("mapped")]
    if not rows:
        raise RuntimeError(f"{ep.name}: no STUN response")
    endpoints = {tuple(row["mapped"]) for row in rows}
    dest_ports, mapped_ports = {}, {}  # both keyed by destination IP
    for row in rows:
        dest_ports.setdefault(row["dest"][0], set()).add(row["dest"][1])
        mapped_ports.setdefault(row["dest"][0], set()).add(row["mapped"][1])
    if len(endpoints) == 1:
        kind = "endpoint-independent"
    elif any(len(ports) > 1 for ports in mapped_ports.values()):
        kind = "address+port-dependent"
    elif any(len(ports) > 1 for ports in dest_ports.values()):
        kind = "address-dependent"
    else:  # no server answered on two ports, so the two cannot be told apart
        kind = "destination-dependent (port dependence untested)"
    fresh = ep.call("stun_each", sids=_open(ep, 6), server=PRIMARY)
    return {
        "kind": kind,
        "easy": kind == "endpoint-independent",
        "public_ip": rows[0]["mapped"][0],
        "rows": rows,
        "fresh": fresh,
    }


def filtering(rx, tx, tx_public_ip):
    """Classify which inbound packets the NAT in front of ``rx`` lets in.

    Only meaningful when rx has endpoint-independent mapping.
    """
    rx_sid, tx_sid = _open(rx)[0], _open(tx)[0]
    rx_mapped = _mapped(rx, rx_sid)

    def reaches(tag):
        tx.call("send", sids=[tx_sid], dests=[rx_mapped], tag=tag, repeat=3, gap=0.1)
        time.sleep(0.8)
        return bool(_events(rx, tag, kind="probe", sid=rx_sid))

    if reaches("filter-unsolicited"):
        return "endpoint-independent"
    # Open the peer's address (but not its port) and try again.
    decoy = [tx_public_ip, random.randint(20000, 60000)]
    rx.call("send", sids=[rx_sid], dests=[decoy], tag="filter-open", repeat=2)
    if reaches("filter-address"):
        return "address-dependent"
    return "address+port-dependent"


def punch(a, b, rounds=5):
    """Classic simultaneous hole punch using STUN-learned addresses."""
    sid_a, sid_b = _open(a)[0], _open(b)[0]
    mapped_a, mapped_b = _mapped(a, sid_a), _mapped(b, sid_b)
    for _ in range(rounds):
        a.call("send", sids=[sid_a], dests=[mapped_b], tag="punch")
        b.call("send", sids=[sid_b], dests=[mapped_a], tag="punch")
        time.sleep(0.2)
    time.sleep(0.5)
    seen_a = _events(a, "punch", sid=sid_a)
    seen_b = _events(b, "punch", sid=sid_b)
    return {
        "ok": bool(seen_a and seen_b),
        "sids": {a.name: sid_a, b.name: sid_b},
        "mapped": {a.name: mapped_a, b.name: mapped_b},
        "seen_from": {
            a.name: sorted({tuple(event["from"]) for event in seen_a}),
            b.name: sorted({tuple(event["from"]) for event in seen_b}),
        },
        "rtt_ms": _best_rtt(seen_a + seen_b),
    }


def birthday(hard, easy, hard_ip, sockets=256, probes=2048, port_range=(1024, 65535)):
    """Punch through a destination-dependent NAT by guessing its ports.

    The hard side opens many sockets towards the easy side's fixed public
    address; the easy side probes random ports on the hard side's IP until
    one probe lands on a port the hard NAT has mapped.
    """
    easy_sid = _open(easy)[0]
    easy_mapped = _mapped(easy, easy_sid)
    hard_sids = _open(hard, sockets)
    hard.call("send", sids=hard_sids, dests=[easy_mapped], tag="bday-open", repeat=2)

    low, high = port_range
    ports = random.sample(range(low, high + 1), min(probes, high - low + 1))
    started = time.monotonic()
    easy.call(
        "send",
        sids=[easy_sid],
        dests=[[hard_ip, port] for port in ports],
        tag="bday-probe",
        gap=0.002,
    )
    time.sleep(1.0)
    elapsed = round(time.monotonic() - started, 1)

    hits = _events(hard, "bday-probe", kind="probe")
    result = {
        "ok": False,
        "sockets": sockets,
        "probes": len(ports),
        "hits": len(hits),
        "seconds": elapsed,
        "easy_mapped": easy_mapped,
    }
    if not hits:
        return result
    # Confirm the pair works in both directions and measure the direct RTT.
    hit_sid = hits[0]["sid"]
    hard.call("send", sids=[hit_sid], dests=[easy_mapped], tag="bday-confirm", repeat=5, gap=0.05)
    time.sleep(0.8)
    confirmed = _events(easy, "bday-confirm", kind="probe", sid=easy_sid)
    acks = _events(hard, "bday-confirm", kind="ack", sid=hit_sid)
    result.update(
        ok=bool(confirmed and acks),
        hard_sid=hit_sid,
        easy_sid=easy_sid,
        hard_public=confirmed[0]["from"] if confirmed else None,
        rtt_ms=_best_rtt(acks),
    )
    return result
