"""Run every scenario in order and print a readable report."""
from . import scenarios


def _say(text=""):
    print(text, flush=True)


def _describe_mapping(name, result):
    _say(f"[{name}] public IP {result['public_ip']}, mapping: {result['kind']}")
    for row in result["rows"]:
        _say(f"    one socket -> {row['server']:<28} mapped port {row['mapped'][1]}")
    pairs = ", ".join(
        f"{entry['port']}->{entry['mapped'][1] if entry['mapped'] else '?'}"
        for entry in result["fresh"]
    )
    _say(f"    fresh sockets (local->public): {pairs}")


def run_all(local, peer, sockets, probes, port_range):
    report = {"mapping": {}, "filtering": {}}

    _say("== 1. NAT mapping behaviour ==")
    for ep in (local, peer):
        report["mapping"][ep.name] = scenarios.mapping(ep)
        _describe_mapping(ep.name, report["mapping"][ep.name])
    maps = report["mapping"]

    _say("\n== 2. NAT filtering behaviour ==")
    for rx, tx in ((local, peer), (peer, local)):
        if maps[rx.name]["easy"]:
            verdict = scenarios.filtering(rx, tx, maps[tx.name]["public_ip"])
        else:
            verdict = "not testable (mapping depends on destination)"
        report["filtering"][rx.name] = verdict
        _say(f"[{rx.name}] inbound filtering: {verdict}")

    _say("\n== 3. Simultaneous hole punch ==")
    report["punch"] = scenarios.punch(local, peer)
    _say(f"result: {'DIRECT PATH OK' if report['punch']['ok'] else 'failed'}")
    _say(f"    STUN-mapped: {report['punch']['mapped']}")
    _say(f"    packets seen from: {report['punch']['seen_from']}")
    if report["punch"]["rtt_ms"] is not None:
        _say(f"    direct RTT: {report['punch']['rtt_ms']} ms")

    hard = [ep for ep in (local, peer) if not maps[ep.name]["easy"]]
    if report["punch"]["ok"] or len(hard) != 1:
        if len(hard) == 2:
            _say("\nBoth sides have destination-dependent mapping: no birthday test.")
        return report

    easy = peer if hard[0] is local else local
    _say(f"\n== 4. Birthday punch (hard side: {hard[0].name}) ==")
    report["birthday"] = scenarios.birthday(
        hard[0], easy, maps[hard[0].name]["public_ip"], sockets, probes, port_range
    )
    outcome = report["birthday"]
    _say(f"result: {'DIRECT PATH OK' if outcome['ok'] else 'failed'}")
    _say(
        f"    {outcome['sockets']} sockets, {outcome['probes']} probes, "
        f"{outcome['hits']} hits in {outcome['seconds']} s"
    )
    if outcome["ok"]:
        _say(f"    pair: {outcome['hard_public']} <-> {outcome['easy_mapped']}")
        _say(f"    direct RTT: {outcome['rtt_ms']} ms")
    return report
